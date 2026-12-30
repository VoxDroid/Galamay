//! Programs connected to the tool server, as the core sees them.
//!
//! A program is a chat without a tab. It has a tab number below zero, which
//! no browser tab has and the extension cannot name, and a chat id with a
//! `:` in it, which the extension cannot report. Its calls are batches of one
//! in a task of their own, planned, approved, run, stopped and undone by the
//! same code as a chat's; only where the results go differs: they answer the
//! program's request instead of being typed into a page.

use std::collections::VecDeque;

use galamay_protocol::{Call, CallId};
use serde_json::{Map, Value};
use tokio::sync::watch;

use super::*;
use crate::chatctl::PROGRAM_CHAT;
use crate::toolserver::{
    ProgramInfo, Switches, TOOL_SERVER_CALLS, TOOL_SERVER_IDLE, TOOL_SERVER_SESSIONS,
};

/// Most answered calls a connection keeps for `galamay_wait`.
const ANSWERS_KEPT: usize = 32;

const STOPPED: &str = "Not run: the user stopped this work in Galamay.";
const ENDED: &str = "The user stopped this connection's work in Galamay, so nothing more runs on it. To go on, the program has to connect again.";
const STEPS: &str = "The task reached 40 steps; after Continue the count starts again.";
const STEPS_CARRIED: &str =
    "40 steps were reached, counting those of programs connected in the last 30 minutes.";
const STEPS_AT_ONCE: &str = "Paused at once: programs on the tool server made 40 calls in the last 30 minutes without your Continue, and connecting again does not start a new count.";
const STEPS_ANSWER: &str = "Not run: Galamay's limit of 40 calls is reached and this work is paused; connecting again does not lift it. Ask the user to press Continue for it in Galamay, then send the call again.";
const CANCELLED: &str = "Not run: the program cancelled this call.";
const CANCELLED_CARD: &str = "Cancelled by the program before it ran.";

/// How long the steps of an ended connection count for new ones.
const STEPS_WINDOW: Duration = Duration::from_secs(30 * 60);
/// Most connections opened within [`OPEN_WINDOW`].
const OPENS: usize = 10;
const OPEN_WINDOW: Duration = Duration::from_secs(10 * 60);

/// What holds for all connections together, so that connecting again escapes
/// none of it.
#[derive(Default)]
pub(super) struct Limits {
    /// The oldest token generation still taken.
    generation: u64,
    /// When each step was made that ended connections made since the user's
    /// last Continue.
    steps: VecDeque<Duration>,
    /// When the latest connections were opened.
    opened: VecDeque<Duration>,
}

/// What became of a new connection.
#[derive(Debug)]
pub(crate) enum Opened {
    Session(String),
    /// Five are connected.
    Full,
    /// Ten were opened within ten minutes.
    TooSoon {
        wait_secs: u64,
    },
    /// The token it passed with is no longer the token.
    OldToken,
}

/// What a call came to.
#[derive(Debug, Clone)]
pub(crate) struct Answer {
    /// The text a chat would get: masked and capped.
    pub(crate) text: String,
    /// It was refused or it failed.
    pub(crate) failed: bool,
}

/// What became of a call or a wait when it reached the core.
#[derive(Debug)]
pub(crate) enum Started {
    /// The connection has ended.
    NoSession,
    /// Nothing was started; the sentence says why.
    Refused(String),
    /// The call and where its answer appears.
    Call {
        id: String,
        answer: watch::Receiver<Option<Answer>>,
    },
}

/// What the tool server and the app ask about connected programs. None of
/// them decides an approval or changes a setting.
pub(crate) enum ProgramRequest {
    /// A new connection.
    Open {
        name: String,
        /// Of the token the request passed with.
        generation: u64,
        reply: oneshot::Sender<Opened>,
    },
    /// The connection sent a request: whether it is still there.
    Seen {
        session: String,
        reply: oneshot::Sender<bool>,
    },
    /// What decides the tools it is offered; also counts as a request.
    Switches {
        session: String,
        reply: oneshot::Sender<Option<Switches>>,
    },
    Call {
        generation: u64,
        session: String,
        /// The id of the request, by which the program may take it back.
        request: Value,
        tool: String,
        args: Map<String, Value>,
        reply: oneshot::Sender<Started>,
    },
    Wait {
        generation: u64,
        session: String,
        id: String,
        reply: oneshot::Sender<Started>,
    },
    /// What to answer for a call that is not finished.
    Pending {
        session: String,
        id: String,
        reply: oneshot::Sender<String>,
    },
    /// The program takes a request back.
    Cancel {
        session: String,
        request: Value,
        reply: oneshot::Sender<()>,
    },
    /// The program ends its connection.
    Close {
        session: String,
        reply: oneshot::Sender<bool>,
    },
    /// The server stops, or its token changed.
    CloseAll {
        why: &'static str,
        /// Requests of an older token generation are refused from here on.
        generation: u64,
        reply: oneshot::Sender<()>,
    },
    /// The connected programs, for the app.
    List {
        reply: oneshot::Sender<Vec<ProgramInfo>>,
    },
    /// The user disconnects one, named by its chat id.
    Disconnect {
        id: String,
        reply: oneshot::Sender<bool>,
    },
}

/// One connection.
pub(super) struct Program {
    tab: TabId,
    chat: String,
    connected_at: i64,
    used_at: i64,
    seen: Duration,
    task: Option<String>,
    queue: VecDeque<Call>,
    /// The call in the running batch.
    current: Option<String>,
    /// Every call still unanswered, and the latest answered ones.
    calls: VecDeque<Asked>,
    next_call: usize,
    /// When each of its steps was made, since the user's last Continue.
    steps: VecDeque<Duration>,
    /// Its task started with steps of other connections.
    carried: bool,
    /// It took back the call that runs.
    taken_back: bool,
}

/// A call of a connection.
struct Asked {
    id: String,
    answer: watch::Sender<Option<Answer>>,
    /// The id of its request, kept while the call is not finished.
    request: Option<Value>,
}

impl Program {
    fn finish(&mut self, id: &str, answer: Answer) {
        if let Some(c) = self.calls.iter_mut().find(|c| c.id == id) {
            c.request = None;
            if c.answer.borrow().is_none() {
                c.answer.send_replace(Some(answer));
            }
        }
        let answered = |c: &Asked| c.answer.borrow().is_some();
        while self.calls.iter().filter(|c| answered(c)).count() > ANSWERS_KEPT {
            let at = self.calls.iter().position(answered);
            at.into_iter().for_each(|at| {
                self.calls.remove(at);
            });
        }
    }

    fn unfinished(&self) -> usize {
        self.queue.len() + usize::from(self.current.is_some())
    }

    fn started(&self, id: &str) -> Option<Started> {
        self.calls
            .iter()
            .find(|c| c.id == id)
            .map(|c| Started::Call {
                id: c.id.clone(),
                answer: c.answer.subscribe(),
            })
    }
}

fn refused(text: &str) -> Answer {
    Answer {
        text: text.to_owned(),
        failed: true,
    }
}

impl Core {
    /// The mode that holds for a tab's task. Bypass is never in force for a
    /// program, for a chat that works on a question of another chat
    /// (section 13), nor for one whose last message Galamay sent by itself
    /// or for a program (section 12): it counts as Auto there.
    pub(super) fn mode_for(&self, tab: TabId) -> ApprovalMode {
        self.mode_in(tab, self.mode)
    }

    /// [`Core::mode_for`] as it would be with the mode `mode`.
    pub(super) fn mode_in(&self, tab: TabId, mode: ApprovalMode) -> ApprovalMode {
        if mode == ApprovalMode::Bypass
            && (tab < 0
                || self.alone(tab).is_some()
                || self.chats.lent_to(&self.chat_id_of(tab)).is_some())
        {
            ApprovalMode::Auto
        } else {
            mode
        }
    }

    pub(super) fn on_program(&mut self, request: ProgramRequest) {
        match request {
            ProgramRequest::Open {
                name,
                generation,
                reply,
            } => {
                let opened = if generation < self.program_limits.generation {
                    Opened::OldToken
                } else {
                    self.program_open(&name)
                };
                let _ = reply.send(opened);
            }
            ProgramRequest::Seen { session, reply } => {
                let _ = reply.send(self.program_seen(&session));
            }
            ProgramRequest::Switches { session, reply } => {
                let switches = self.program_seen(&session).then(|| Switches {
                    commands_on: self.commands_on,
                    web_on: self.shared.web.get().is_some_and(|w| w.settings().enabled),
                    mine: self.my_commands.list(),
                });
                let _ = reply.send(switches);
            }
            ProgramRequest::Call {
                generation,
                session,
                request,
                tool,
                args,
                reply,
            } => {
                let started = if generation < self.program_limits.generation {
                    Started::NoSession
                } else {
                    self.program_call(&session, request, tool, args)
                };
                let _ = reply.send(started);
            }
            ProgramRequest::Wait {
                generation,
                session,
                id,
                reply,
            } => {
                let current = generation >= self.program_limits.generation;
                let started = match self.programs.get(&session).filter(|_| current) {
                    None => Started::NoSession,
                    Some(p) => p.started(&id).unwrap_or_else(|| {
                        Started::Refused(
                            "There is no call with that id on this connection.".to_owned(),
                        )
                    }),
                };
                let _ = reply.send(started);
            }
            ProgramRequest::Pending { session, id, reply } => {
                let _ = reply.send(self.program_pending(&session, &id));
            }
            ProgramRequest::Cancel {
                session,
                request,
                reply,
            } => {
                self.program_cancel(&session, &request);
                let _ = reply.send(());
            }
            ProgramRequest::Close { session, reply } => {
                let there = self.programs.contains_key(&session);
                self.program_close(&session, "The program disconnected.");
                let _ = reply.send(there);
            }
            ProgramRequest::CloseAll {
                why,
                generation,
                reply,
            } => {
                let limits = &mut self.program_limits;
                limits.generation = limits.generation.max(generation);
                let all: Vec<String> = self.programs.keys().cloned().collect();
                for session in all {
                    self.program_close(&session, why);
                }
                // The user did this, to shut out whoever had the token: what
                // those programs used up is not held against the next ones.
                self.program_limits.steps.clear();
                self.program_limits.opened.clear();
                let _ = reply.send(());
            }
            ProgramRequest::List { reply } => {
                let mut list: Vec<ProgramInfo> = self
                    .programs
                    .values()
                    .map(|p| ProgramInfo {
                        id: p.chat.clone(),
                        chat: self.label_of(p.tab),
                        connected_at: p.connected_at,
                        last_used_at: p.used_at,
                        task: p.task.clone(),
                    })
                    .collect();
                list.sort_by(|a, b| (a.connected_at, &a.id).cmp(&(b.connected_at, &b.id)));
                let _ = reply.send(list);
            }
            ProgramRequest::Disconnect { id, reply } => {
                let session = self
                    .programs
                    .iter()
                    .find(|(_, p)| p.chat == id)
                    .map(|(s, _)| s.clone());
                if let Some(s) = &session {
                    self.program_close(s, "Disconnected by the user.");
                }
                let _ = reply.send(session.is_some());
            }
        }
    }

    fn program_open(&mut self, name: &str) -> Opened {
        if self.programs.len() >= TOOL_SERVER_SESSIONS {
            return Opened::Full;
        }
        let now = self.now();
        let opened = &mut self.program_limits.opened;
        opened.retain(|t| now.saturating_sub(*t) < OPEN_WINDOW);
        if let Some(first) = opened.front().filter(|_| opened.len() >= OPENS) {
            let wait_secs = (*first + OPEN_WINDOW).saturating_sub(now).as_secs() + 1;
            return Opened::TooSoon { wait_secs };
        }
        let mut raw = [0u8; 24];
        if crate::secure::fill_random_in(&self.shared.home, &mut raw).is_err() {
            return Opened::Full;
        }
        self.program_limits.opened.push_back(now);
        let session = crate::secure::hex(&raw[..16]);
        let chat = format!("{PROGRAM_CHAT}{}", crate::secure::hex(&raw[16..]));
        self.last_program_tab -= 1;
        let tab = self.last_program_tab;
        let mut t = Tab::new(AdapterState::Ready, chat.clone(), now);
        t.site = Some("program".to_owned());
        t.site_name = Some("Another program".to_owned());
        t.title = Some(format!("calls itself \"{name}\""));
        t.can_attach = false;
        t.last_user_message = Some(format!(
            "Work of another program that calls itself \"{name}\""
        ));
        self.tabs.insert(tab, t);
        let at = crate::taskstore::now_ms();
        self.programs.insert(
            session.clone(),
            Program {
                tab,
                chat,
                connected_at: at,
                used_at: at,
                seen: now,
                task: None,
                queue: VecDeque::new(),
                current: None,
                calls: VecDeque::new(),
                next_call: 1,
                steps: VecDeque::new(),
                carried: false,
                taken_back: false,
            },
        );
        self.shared.note(
            "tools",
            None,
            Some(tab),
            &format!("a program that calls itself \"{name}\" connected"),
        );
        self.shared.emit(EngineEvent::ProgramsChanged {});
        Opened::Session(session)
    }

    /// The steps a new task of a connection starts with: those made in the
    /// last half hour, since the user's last Continue, by connections that
    /// ended or that are paused and left open.
    fn program_steps_before(&mut self) -> u32 {
        let now = self.now();
        let recent = |t: &&Duration| now.saturating_sub(**t) < STEPS_WINDOW;
        self.program_limits.steps.retain(|t| recent(&t));
        let tasks = &self.tasks;
        let paused = self
            .programs
            .values()
            .filter(|p| {
                p.task
                    .as_ref()
                    .and_then(|t| tasks.get(t))
                    .is_some_and(|t| t.state == TaskState::Paused)
            })
            .flat_map(|p| p.steps.iter())
            .filter(recent)
            .count();
        let count = self.program_limits.steps.len() + paused;
        u32::try_from(count).map_or(MAX_STEPS, |c| c.min(MAX_STEPS))
    }

    /// The user pressed Continue for a program's task: the count of all of
    /// them starts again.
    pub(super) fn program_continued(&mut self) {
        self.program_limits.steps.clear();
        for p in self.programs.values_mut() {
            p.steps.clear();
            p.carried = false;
        }
    }

    /// Does `change` to the connection `session`, when it is still there.
    fn with_program(&mut self, session: &str, change: impl FnOnce(&mut Program)) {
        if let Some(p) = self.programs.get_mut(session) {
            change(p);
        }
    }

    /// Gives `answer` to the call of the connection that runs, if one does.
    fn answer_current(&mut self, session: &str, answer: Answer) {
        self.with_program(session, |p| {
            let current = p.current.take();
            current
                .into_iter()
                .for_each(|id| p.finish(&id, answer.clone()));
        });
    }

    /// The program takes back the call of the request `request`: one that has
    /// not started is withdrawn, one that runs is stopped.
    fn program_cancel(&mut self, session: &str, request: &Value) {
        let Some(p) = self.programs.get_mut(session) else {
            return;
        };
        let Some(id) = p
            .calls
            .iter()
            .find(|c| c.request.as_ref() == Some(request))
            .map(|c| c.id.clone())
        else {
            return;
        };
        let (tab, task) = (p.tab, p.task.clone());
        if let Some(at) = p.queue.iter().position(|c| c.id.as_str() == id) {
            p.queue.remove(at);
            p.finish(&id, refused(CANCELLED));
        } else if p.current.as_deref() == Some(id.as_str()) {
            let Some(task) = task else {
                return;
            };
            match self.tasks.get(&task).map(|t| t.phase) {
                Some(Phase::Planning | Phase::Approving) => {
                    self.mark_not_run(&task, CardStatus::Skipped, CANCELLED_CARD);
                    self.tasks.get_mut(&task).into_iter().for_each(|t| {
                        t.batch = None;
                        t.phase = Phase::Idle;
                    });
                    self.with_program(session, |p| {
                        p.current = None;
                        p.finish(&id, refused(CANCELLED));
                    });
                    self.set_state(&task, TaskState::Running, None);
                    self.program_next(session);
                }
                // It is answered when its batch ends. The batch holds this
                // one call, so the whole of it is told to stop: a command it
                // waits for ends too.
                Some(Phase::Running) => {
                    self.tasks
                        .get(&task)
                        .and_then(|t| t.batch.as_ref())
                        .into_iter()
                        .for_each(|b| {
                            b.stop.store(true, Ordering::SeqCst);
                            for c in &b.calls {
                                c.call_stop.store(true, Ordering::SeqCst);
                            }
                        });
                    self.with_program(session, |p| p.taken_back = true);
                }
                _ => return,
            }
        } else {
            return;
        }
        self.shared.note(
            "tools",
            None,
            Some(tab),
            "a connected program cancelled one of its calls",
        );
    }

    fn program_seen(&mut self, session: &str) -> bool {
        let now = self.now();
        let Some(p) = self.programs.get_mut(session) else {
            return false;
        };
        p.seen = now;
        p.used_at = crate::taskstore::now_ms();
        true
    }

    fn program_call(
        &mut self,
        session: &str,
        request: Value,
        tool: String,
        args: Map<String, Value>,
    ) -> Started {
        self.program_seen(session);
        let Some(p) = self.programs.get_mut(session) else {
            return Started::NoSession;
        };
        if let Some(task) = &p.task {
            match self.tasks.get(task) {
                Some(t) if t.state == TaskState::Paused => {
                    return Started::Refused(STEPS_ANSWER.to_owned());
                }
                Some(t) if !t.ended() => {}
                _ => return Started::Refused(ENDED.to_owned()),
            }
        }
        if p.unfinished() >= TOOL_SERVER_CALLS {
            return Started::Refused(format!(
                "Not run: {TOOL_SERVER_CALLS} calls of this program already wait or run. Wait for one with galamay_wait before you send another."
            ));
        }
        let call_id = CallId::for_position(p.next_call);
        let id = call_id.as_str().to_owned();
        p.next_call += 1;
        let (answer, waits) = watch::channel(None);
        p.calls.push_back(Asked {
            id: id.clone(),
            answer,
            request: Some(request),
        });
        p.queue.push_back(Call {
            id: call_id,
            tool,
            args,
        });
        self.program_next(session);
        Started::Call { id, answer: waits }
    }

    /// Starts the next waiting call, when none runs.
    fn program_next(&mut self, session: &str) {
        loop {
            let Some(p) = self.programs.get_mut(session) else {
                return;
            };
            if p.current.is_some() {
                return;
            }
            let Some(call) = p.queue.pop_front() else {
                return;
            };
            let id = call.id.as_str().to_owned();
            let (tab, task) = (p.tab, p.task.clone());
            let task = match task {
                Some(t) => t,
                None => {
                    let Some(t) = self.new_task(tab) else {
                        self.with_program(session, |p| {
                            p.finish(&id, refused("Not run: Galamay could not start a task."));
                        });
                        continue;
                    };
                    let before = self.program_steps_before();
                    self.with_program(session, |p| {
                        p.task = Some(t.clone());
                        p.carried = before > 0;
                    });
                    self.tasks
                        .get_mut(&t)
                        .into_iter()
                        .for_each(|task| task.steps = before);
                    if before >= MAX_STEPS {
                        self.pause(&t, STEPS_AT_ONCE.to_owned());
                    }
                    t
                }
            };
            let why = match self.tasks.get(&task) {
                Some(t) if t.state == TaskState::Paused => Some(STEPS_ANSWER),
                Some(t) if !t.ended() => None,
                _ => Some(ENDED),
            };
            if let Some(why) = why {
                self.with_program(session, |p| p.finish(&id, refused(why)));
                continue;
            }
            self.with_program(session, |p| p.current = Some(id.clone()));
            self.start_step(&task, vec![call]);
            // A step over the limit pauses the task and starts nothing.
            if self.tasks.get(&task).is_some_and(|t| t.batch.is_none()) {
                self.with_program(session, |p| {
                    p.current = None;
                    p.finish(&id, refused(STEPS_ANSWER));
                });
                continue;
            }
            let now = self.now();
            self.with_program(session, |p| p.steps.push_back(now));
            return;
        }
    }

    fn program_session(&self, tab: TabId) -> Option<String> {
        self.programs
            .iter()
            .find(|(_, p)| p.tab == tab)
            .map(|(s, _)| s.clone())
    }

    /// The batch of a program's task ended.
    pub(super) fn program_batch_done(&mut self, task_id: &str) {
        let session = self
            .tasks
            .get(task_id)
            .and_then(|t| self.program_session(t.tab));
        let taken_back = session
            .as_ref()
            .and_then(|s| self.programs.get_mut(s))
            .is_some_and(|p| std::mem::take(&mut p.taken_back));
        // A call stopped before it started has no outcome.
        let (status, why) = if self.tasks.get(task_id).is_some_and(Task::ended) {
            (CardStatus::Failed, "Not run, because the task ended.")
        } else if taken_back {
            (CardStatus::Skipped, CANCELLED_CARD)
        } else {
            (CardStatus::Skipped, "Stopped before it ran.")
        };
        self.mark_not_run(task_id, status, why);
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(batch) = task.batch.take() else {
            return;
        };
        task.phase = Phase::Idle;
        let results: Vec<(String, Outcome)> = batch
            .calls
            .into_iter()
            .filter_map(|c| Some((c.card_id, c.outcome?)))
            .collect();
        if let Some(session) = session.filter(|_| taken_back && results.is_empty()) {
            self.answer_current(&session, refused(CANCELLED));
        }
        self.program_results(task_id, &results);
    }

    /// Answers the program's request with what a chat would have been typed,
    /// then starts its next call.
    pub(super) fn program_results(&mut self, task_id: &str, results: &[(String, Outcome)]) {
        let body_chars = self.body_chars_of_task(task_id);
        let home = self.shared.ai_home.clone();
        let mask = self.safety.mask_secrets;
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let answer = match results.first() {
            Some((card, o)) => {
                let shown = mapping::shown_body(o, home.as_deref(), mask);
                let mut text = galamay_protocol::text::result_body_within(&shown, None, body_chars);
                task.typed.push((card.clone(), text.clone()));
                let n = task.typed.len();
                if n > MAX_TYPED_RESULTS {
                    task.typed.drain(..n - MAX_TYPED_RESULTS);
                }
                // What a chat would read before the results, such as why one
                // of the user's commands did not run.
                for note in task.notes.drain(..) {
                    text = format!("{note}\n{text}");
                }
                Answer {
                    text,
                    failed: !matches!(o.status, Status::Ok | Status::Running),
                }
            }
            None => refused(STOPPED),
        };
        let tab = task.tab;
        let pause = !task.ended() && task.steps >= MAX_STEPS;
        let Some(session) = self.program_session(tab) else {
            return;
        };
        self.answer_current(&session, answer);
        if pause {
            let carried = self.programs.get(&session).is_some_and(|p| p.carried);
            let why = if carried { STEPS_CARRIED } else { STEPS };
            self.pause(task_id, why.to_owned());
        }
        self.program_next(&session);
    }

    /// A program's task ended: the calls that will not run are answered. A
    /// call that runs now is answered when its batch ends.
    pub(super) fn program_task_ended(&mut self, tab: TabId, running: bool) {
        let Some(p) = self
            .program_session(tab)
            .and_then(|session| self.programs.get_mut(&session))
        else {
            return;
        };
        let mut gone: Vec<String> = p
            .queue
            .drain(..)
            .map(|c| c.id.as_str().to_owned())
            .collect();
        if !running {
            gone.extend(p.current.take());
        }
        for id in gone {
            p.finish(&id, refused(STOPPED));
        }
    }

    fn program_pending(&self, session: &str, id: &str) -> String {
        let Some(p) = self.programs.get(session) else {
            return "This connection has ended.".to_owned();
        };
        let approving = p
            .task
            .as_ref()
            .and_then(|t| self.tasks.get(t))
            .is_some_and(|t| t.phase == Phase::Approving);
        let what = match (p.current.as_deref() == Some(id), approving) {
            (true, true) => {
                "The user has not decided on this call in Galamay yet, so it has not run."
            }
            (true, false) => "This call is not finished yet; it is still running.",
            (false, true) => {
                "This call has not run: the user has not decided yet on an earlier call of this program in Galamay."
            }
            (false, false) => {
                "This call has not run yet: an earlier call of this program is still running."
            }
        };
        format!(
            "{what} Do not send it again: call galamay_wait with the id \"{id}\" to wait for its result."
        )
    }

    /// Ends a connection: its task ends, what waits for approval is
    /// withdrawn and its commands are stopped as for a stopped task.
    pub(super) fn program_close(&mut self, session: &str, why: &str) {
        let Some(p) = self.programs.get(session) else {
            return;
        };
        let (tab, chat, task, busy) = (p.tab, p.chat.clone(), p.task.clone(), p.unfinished() > 0);
        if let Some(task) = task {
            let busy = busy || self.procs.entries(&chat).iter().any(|e| e.running);
            self.procs.stop_task(&task);
            let state = if busy {
                TaskState::Stopped
            } else {
                TaskState::Done
            };
            self.end_task(&task, state, Some(why.to_owned()));
            // Once more: the batch may have started one before it was told.
            self.procs.stop_task(&task);
        }
        // The call that still ran ends with its batch, which finds no one to
        // tell.
        self.answer_current(
            session,
            refused("This connection ended before the call did."),
        );
        self.programs
            .remove(session)
            .into_iter()
            .for_each(|mut p| self.program_limits.steps.append(&mut p.steps));
        self.tabs.remove(&tab);
        self.release_chat(&chat);
        self.chats.forget(&chat);
        self.shared
            .note("tools", None, Some(tab), "a connected program is gone");
        self.shared.emit(EngineEvent::ProgramsChanged {});
    }

    /// Disconnects the programs that sent nothing for too long.
    pub(super) fn sweep_programs(&mut self) {
        let now = self.now();
        let idle: Vec<String> = self
            .programs
            .iter()
            .filter(|(_, p)| now.saturating_sub(p.seen) >= TOOL_SERVER_IDLE)
            .map(|(s, _)| s.clone())
            .collect();
        for session in idle {
            self.program_close(&session, "The program sent nothing for 30 minutes.");
        }
    }

    /// The extension never speaks for a program: a message that names a tab
    /// below zero or a program's task is refused.
    pub(super) fn of_a_program(&self, message: &ExtensionMessage) -> Option<ErrorCode> {
        use ExtensionMessage as M;
        let tab = match message {
            M::ChatReady { tab, .. }
            | M::ChatTitle { tab, .. }
            | M::ChatPage { tab, .. }
            | M::ChatClosed { tab }
            | M::UserMessage { tab, .. }
            | M::AssistantDone { tab, .. }
            | M::ProbeResult { tab, .. }
            | M::StopProcess { tab, .. } => Some(*tab),
            _ => None,
        };
        if tab.is_some_and(|t| t < 0) {
            return Some(ErrorCode::UnknownTab);
        }
        let task = match message {
            M::Decision { task, .. }
            | M::Resume { task }
            | M::StopCall { task, .. }
            | M::Stop { task }
            | M::Undo { task, .. }
            | M::GetAttachment { task, .. } => Some(task),
            _ => None,
        };
        let programs = |task: &String| {
            self.tasks.get(task).map(|t| t.tab).or_else(|| {
                self.shared
                    .task_store()
                    .all()
                    .into_iter()
                    .find(|r| &r.task == task)
                    .map(|r| r.tab)
            })
        };
        task.and_then(programs)
            .filter(|tab| *tab < 0)
            .map(|_| ErrorCode::UnknownTask)
    }
}

#[cfg(test)]
mod rest_tests;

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
const STEPS: &str =
    "The task reached 40 steps. Press Continue to let it go on; the count starts again.";
const STEPS_ANSWER: &str = "Not run: this connection reached Galamay's limit of 40 calls, and its work is paused. Ask the user to press Continue for it in Galamay, then send the call again.";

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
    /// A new connection; `None` when there is no room.
    Open {
        name: String,
        reply: oneshot::Sender<Option<String>>,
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
        session: String,
        tool: String,
        args: Map<String, Value>,
        reply: oneshot::Sender<Started>,
    },
    Wait {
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
    /// The program ends its connection.
    Close {
        session: String,
        reply: oneshot::Sender<bool>,
    },
    /// The server stops, or its token changed.
    CloseAll {
        why: &'static str,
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
    calls: VecDeque<(String, watch::Sender<Option<Answer>>)>,
    next_call: u64,
}

impl Program {
    fn finish(&mut self, id: &str, answer: Answer) {
        if let Some((_, tx)) = self.calls.iter().find(|(c, _)| c == id) {
            if tx.borrow().is_none() {
                tx.send_replace(Some(answer));
            }
        }
        let answered = |(_, tx): &(String, watch::Sender<Option<Answer>>)| tx.borrow().is_some();
        while self.calls.iter().filter(|c| answered(c)).count() > ANSWERS_KEPT {
            if let Some(at) = self.calls.iter().position(answered) {
                self.calls.remove(at);
            }
        }
    }

    fn unfinished(&self) -> usize {
        self.queue.len() + usize::from(self.current.is_some())
    }

    fn started(&self, id: &str) -> Option<Started> {
        self.calls
            .iter()
            .find(|(c, _)| c == id)
            .map(|(id, tx)| Started::Call {
                id: id.clone(),
                answer: tx.subscribe(),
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
    /// program: it counts as Auto there.
    pub(super) fn mode_for(&self, tab: TabId) -> ApprovalMode {
        if tab < 0 && self.mode == ApprovalMode::Bypass {
            ApprovalMode::Auto
        } else {
            self.mode
        }
    }

    pub(super) fn on_program(&mut self, request: ProgramRequest) {
        match request {
            ProgramRequest::Open { name, reply } => {
                let _ = reply.send(self.program_open(&name));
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
                session,
                tool,
                args,
                reply,
            } => {
                let _ = reply.send(self.program_call(&session, tool, args));
            }
            ProgramRequest::Wait { session, id, reply } => {
                let started = match self.programs.get(&session) {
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
            ProgramRequest::Close { session, reply } => {
                let there = self.programs.contains_key(&session);
                self.program_close(&session, "The program disconnected.");
                let _ = reply.send(there);
            }
            ProgramRequest::CloseAll { why, reply } => {
                let all: Vec<String> = self.programs.keys().cloned().collect();
                for session in all {
                    self.program_close(&session, why);
                }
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

    fn program_open(&mut self, name: &str) -> Option<String> {
        if self.programs.len() >= TOOL_SERVER_SESSIONS {
            return None;
        }
        let mut raw = [0u8; 24];
        crate::secure::fill_random(&mut raw).ok()?;
        let session = crate::secure::hex(&raw[..16]);
        let chat = format!("{PROGRAM_CHAT}{}", crate::secure::hex(&raw[16..]));
        self.last_program_tab -= 1;
        let tab = self.last_program_tab;
        let now = self.now();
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
            },
        );
        self.shared.note(
            "tools",
            None,
            Some(tab),
            &format!("a program that calls itself \"{name}\" connected"),
        );
        self.shared.emit(EngineEvent::ProgramsChanged {});
        Some(session)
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

    fn program_call(&mut self, session: &str, tool: String, args: Map<String, Value>) -> Started {
        if !self.program_seen(session) {
            return Started::NoSession;
        }
        let Some(p) = self.programs.get(session) else {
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
        let Some(p) = self.programs.get_mut(session) else {
            return Started::NoSession;
        };
        let id = format!("c{}", p.next_call);
        let Ok(call_id) = CallId::new(&id) else {
            return Started::Refused("The call could not be numbered.".to_owned());
        };
        p.next_call += 1;
        p.calls.push_back((id.clone(), watch::channel(None).0));
        p.queue.push_back(Call {
            id: call_id,
            tool,
            args,
        });
        let started = p.started(&id);
        self.program_next(session);
        started.unwrap_or(Started::NoSession)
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
                        if let Some(p) = self.programs.get_mut(session) {
                            p.finish(&id, refused("Not run: Galamay could not start a task."));
                        }
                        continue;
                    };
                    if let Some(p) = self.programs.get_mut(session) {
                        p.task = Some(t.clone());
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
                if let Some(p) = self.programs.get_mut(session) {
                    p.finish(&id, refused(why));
                }
                continue;
            }
            if let Some(p) = self.programs.get_mut(session) {
                p.current = Some(id.clone());
            }
            self.start_step(&task, vec![call]);
            // A step over the limit pauses the task and starts nothing.
            if self.tasks.get(&task).is_some_and(|t| t.batch.is_none()) {
                if let Some(p) = self.programs.get_mut(session) {
                    p.current = None;
                    p.finish(&id, refused(STEPS_ANSWER));
                }
                continue;
            }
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
        if self.tasks.get(task_id).is_some_and(Task::ended) {
            self.mark_not_run(
                task_id,
                CardStatus::Failed,
                "Not run, because the task ended.",
            );
        }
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
        if let Some(p) = self.programs.get_mut(&session) {
            if let Some(id) = p.current.take() {
                p.finish(&id, answer);
            }
        }
        if pause {
            self.pause(task_id, STEPS.to_owned());
        }
        self.program_next(&session);
    }

    /// A program's task ended: the calls that will not run are answered. A
    /// call that runs now is answered when its batch ends.
    pub(super) fn program_task_ended(&mut self, tab: TabId, running: bool) {
        let Some(session) = self.program_session(tab) else {
            return;
        };
        let Some(p) = self.programs.get_mut(&session) else {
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
        if let Some(mut p) = self.programs.remove(session) {
            // The call that still ran ends with its batch, which finds no
            // one to tell.
            if let Some(id) = p.current.take() {
                p.finish(&id, refused("This connection ended before the call did."));
            }
        }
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
            | M::ProbeResult { tab, .. } => Some(*tab),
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

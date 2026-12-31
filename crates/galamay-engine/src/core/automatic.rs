//! The messages Galamay sends by itself (section 12): the user's scheduled
//! messages, and word of background processes that ended while the user was
//! away.
//!
//! Both go out as a control client's message does (section 10): only into a
//! chat that is there and free, and under limits of their own. Whatever the
//! approval mode, the answer runs as in Auto at most until the user writes
//! in the chat again (see [`Core::mode_in`]). Only the desktop app makes a schedule or switches the updates on; no
//! tool, no message of the extension and nothing of the control server
//! reaches the calls below.

use std::time::Instant;

use galamay_protocol::text::INSTRUCTIONS_START;
use galamay_protocol::wire::MAX_SAY_CHARS;

use super::*;
use crate::chatctl::PROGRAM_CHAT;
use crate::procs::EndedProc;
use crate::schedule::{
    Due, LastRun, MAX_FAILURES, MAX_SCHEDULES, Progress, RunResult, ScheduleDraft, ScheduleInfo,
    WAIT_MS, When, check_words,
};
use crate::unattended::{Away, MAX_IN_A_ROW, Schedule, Store};

/// The first line of each such message. The page reports it back as a
/// message of the chat, and it is told from the user's own by this line.
const SCHEDULED_LINE: &str =
    "Galamay sent this message at a time the user set. The user may be away.";
const RUN_NOW_LINE: &str = "Galamay sent this scheduled message now because the user asked for it.";
const ENDED_LINE: &str =
    "Galamay sent this by itself because a background process ended. The user may be away.";

/// How long ended processes are gathered into one message.
const GATHER: Duration = Duration::from_secs(30);
/// What a page answers when it did not send the text, at whatever step.
const NOT_PRESSED: [&str; 5] = [
    "not_inserted",
    "pasted_as_attachment",
    "composer_changed",
    "send_button_unavailable",
    "chat_changed",
];

/// How long a chat whose page said it is busy is left alone. The page says
/// so too while the message box holds the user's draft.
const BUSY_HOLD: Duration = Duration::from_secs(30);
/// Texts of control clients kept, to know their echoes.
const OTHERS_MAX: usize = 32;

/// The most processes one message names; the rest are counted.
const MAX_NAMED: usize = 10;

/// The message about ended processes, each as its id and how it ended.
/// Nothing in it is a word the AI chose.
fn ended_text(ends: &[(&str, &str)]) -> String {
    let mut text = ENDED_LINE.to_owned();
    for (id, how) in ends.iter().take(MAX_NAMED) {
        text.push_str(&format!("\n{id} {how}."));
    }
    if ends.len() > MAX_NAMED {
        text.push_str(&format!("\nand {} more.", ends.len() - MAX_NAMED));
    }
    text.push_str("\nRead the output with proc.read.");
    text
}

/// The page's answers that come before anything is typed. After any other
/// something may stand in the chat, so the message counts.
const BEFORE_TYPING: [&str; 10] = [
    "unknown_tab",
    "tab_not_available",
    CHAT_BUSY,
    "adapter_stopped",
    "composer_not_found",
    "provider_signed_out",
    "provider_message_cap",
    "provider_captcha",
    "provider_needs_user",
    "provider_error",
];

const OLD_EXTENSION: &str =
    "the extension is too old for this, so update the Galamay extension in the browser";
const NO_CHAT_PAGE: &str = "a connected program has no chat to type into";
const NOT_KNOWN: &str =
    "It is not known whether the message went. Look in the chat before sending it again.";
/// Why Galamay before 0.5 missed a time of a schedule in Bypass. It sent
/// nothing by itself in that mode, and three misses paused a schedule.
const OLD_BYPASS: &str = "the approval mode is Bypass, and Galamay sends nothing by itself in it";
const MAY_GO_ON: &str =
    "the approval mode was Bypass; Galamay sends in Bypass now, so press Resume to go on";
/// The name of the task a control client's message begins.
const OTHERS_GOAL: &str = "Message from another program";
const NOT_RUNNING: &str = "Galamay was not running, or the computer slept, at that time";
const NOT_KEPT: &str = "the record of it could not be saved";

/// The desktop app's calls.
pub(crate) enum Request {
    Get {
        reply: oneshot::Sender<Unattended>,
    },
    /// How many ticks have run, for tests.
    Ticks {
        reply: oneshot::Sender<u64>,
    },
    Save {
        draft: ScheduleDraft,
        reply: oneshot::Sender<Result<String, EngineError>>,
    },
    Remove {
        id: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    Pause {
        id: String,
        paused: bool,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    /// Answered when the page has said what became of the message.
    RunNow {
        id: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    SetAway {
        chat: String,
        on: bool,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    /// One of the two switches of section 13: `takes` for taking work, else
    /// for asking.
    SetHelp {
        chat: String,
        takes: bool,
        on: bool,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
}

/// The schedules and the chats with process updates, as the desktop app
/// reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Unattended {
    /// The scheduled messages, in the order they were made.
    pub schedules: Vec<ScheduleInfo>,
    /// The chats whose ended processes the AI is told of.
    pub away: Vec<AwayChat>,
    /// A schedule has been saved before, so the app need not say again what
    /// chat sites make of such messages.
    pub told: bool,
    /// The extension connected cannot take messages Galamay sends by itself:
    /// it must be updated.
    pub update_extension: bool,
    /// The chats that may ask other chats or take work from them (section
    /// 13).
    pub helpers: Vec<HelpChat>,
    /// A chat has been let take work before, so the app need not say again
    /// where the text goes.
    pub takes_told: bool,
}

/// A chat with one of the switches of section 13 on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HelpChat {
    /// The chat.
    pub chat: String,
    /// The short name Galamay made for it.
    pub name: String,
    /// It may ask other chats.
    pub may_ask: bool,
    /// It takes work from other chats.
    pub takes: bool,
}

/// A chat whose ended processes the AI is told of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AwayChat {
    /// The chat.
    pub chat: String,
    /// It has had its five updates in a row and waits for the user.
    pub resting: bool,
}

#[derive(Default)]
pub(crate) struct Auto {
    pub(super) store: Store,
    /// Messages sent whose answer from the page is not in yet.
    flights: Vec<Flight>,
    /// Why each schedule that is due has not gone yet.
    waiting: HashMap<String, String>,
    /// Ended processes that wait to be told, by the number of the run.
    ends: HashMap<u64, Noticed>,
    /// Runs that were told, or given up on.
    finished: HashSet<u64>,
    /// When each chat's updates were switched on, so an earlier end is not
    /// told.
    on_since: HashMap<String, Instant>,
    /// How often each schedule was saved or paused since the start.
    revisions: HashMap<String, u64>,
    /// Chats whose page said it is busy, and until when they are left alone.
    held: HashMap<String, Duration>,
    /// Texts sent for control clients: their echo is not the user writing.
    others: VecDeque<Typed>,
    ticks: u64,
}

impl Auto {
    pub(crate) fn new(store: Store) -> Self {
        Auto {
            store,
            ..Auto::default()
        }
    }

    fn sent_for_another(&mut self, typed: Typed) {
        if self.others.len() >= OTHERS_MAX {
            self.others.pop_front();
        }
        self.others.push_back(typed);
    }
}

/// A text typed for a control client, and what it changed in the record.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Typed {
    tab: TabId,
    chat: String,
    words: String,
    /// What the chat was marked with before, to put back when nothing was
    /// typed. `None` once another text went to the chat: then it stays.
    was: Option<Option<String>>,
}

/// An ended process that waits to be told.
#[derive(Debug, Clone)]
pub(super) struct Noticed {
    end: EndedProc,
    /// When it was first seen here: the engine's clock and the time of day.
    /// A sleep may move only the second.
    at: Duration,
    wall: i64,
}

impl Noticed {
    fn age(&self, now: Duration, wall: i64) -> Duration {
        let slept = Duration::from_millis(u64::try_from(wall - self.wall).unwrap_or(0));
        now.saturating_sub(self.at).max(slept)
    }
}

struct Flight {
    what: What,
    tab: TabId,
    chat: String,
    /// The task the journal row goes under.
    task: String,
    /// When it was counted for the limits.
    at: i64,
    /// The mark it left on the chat (`alone`), and the one that was there
    /// before, to put back when nothing was typed.
    mark: (String, Option<String>),
    /// What it types, to know the page's report of it.
    text: String,
    /// The page said it typed it.
    heard: bool,
    /// The user wrote in the chat before the page had said so.
    spoke: bool,
    /// An earlier message to the chat was not confirmed either.
    earlier: bool,
    /// The `say` that carries it; none when the app refused it at once.
    say: Option<String>,
    /// What the page answered instead of sending it.
    code: Option<String>,
    answer: oneshot::Receiver<Result<SayOutcome, EngineError>>,
}

pub(super) enum What {
    /// A schedule's own time; `before` is how far it had got, and
    /// `revision` how often it had been changed then.
    Schedule {
        id: String,
        before: Progress,
        revision: u64,
    },
    /// "Run now".
    Now {
        id: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    /// Ended processes.
    Ended { told: Vec<Noticed> },
    /// A question of another chat (section 13): its id, the asking chat's
    /// short name, and what an earlier question had left on the chat.
    Ask {
        id: String,
        from: String,
        was: Option<crate::chatctl::Lent>,
    },
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `heard` is the page's report of `sent`, a text of a control
/// client. A text that starts with the instruction block is reported without
/// it, so what stands at the end of such a text counts too.
fn echoes(sent: &str, heard: &str) -> bool {
    sent == heard
        || (!heard.is_empty()
            && sent.starts_with(&squeeze(INSTRUCTIONS_START))
            && sent
                .strip_suffix(heard)
                .is_some_and(|before| before.ends_with(' ')))
}

fn refused(why: impl Into<String>) -> EngineError {
    EngineError::Refused(why.into())
}

fn not_saved(why: impl std::fmt::Display) -> EngineError {
    refused(format!("Not saved: {why}."))
}

fn gone() -> EngineError {
    refused("That schedule is not there any more.")
}

/// How a chat is named in a notice.
fn chat_name(label: &ChatLabel) -> String {
    match (&label.title, &label.site_name) {
        (Some(t), _) => format!("\"{}\"", clip(t, 60)),
        // Only the name: it fits into the sentence in every language.
        (None, Some(s)) => s.clone(),
        (None, None) => "a chat".to_owned(),
    }
}

impl Core {
    pub(super) fn wall(&self) -> i64 {
        self.shared.clock.wall_ms()
    }

    pub(super) fn changed(&self) {
        self.shared.emit(EngineEvent::UnattendedChanged {});
    }

    /// Tells the user that something was not sent.
    fn tell(&self, tab: Option<TabId>, what: String) {
        self.shared.note("control", None, tab, &what);
        self.shared.emit(EngineEvent::UnattendedNotice { what });
    }

    pub(super) fn keep(&mut self) {
        if let Err(why) = self.auto.store.save() {
            self.shared.emit(EngineEvent::Warning { message: why });
        }
    }

    /// Changes the record for the user, or leaves it as it was.
    pub(super) fn change<T>(
        &mut self,
        f: impl FnOnce(&mut crate::unattended::Saved) -> Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let before = self.auto.store.data.clone();
        let out = f(&mut self.auto.store.data)
            .and_then(|out| self.auto.store.save().map(|()| out).map_err(not_saved));
        match &out {
            Ok(_) => self.changed(),
            Err(_) => self.auto.store.data = before,
        }
        out
    }

    fn revision(&self, id: &str) -> u64 {
        self.auto.revisions.get(id).copied().unwrap_or_default()
    }

    /// Notes what a page answered to a `say` of Galamay's own.
    pub(super) fn page_answered(&mut self, id: &str, ok: bool, error: Option<&str>) {
        let Some(f) = self
            .auto
            .flights
            .iter_mut()
            .find(|f| f.say.as_deref() == Some(id))
        else {
            return;
        };
        f.code = error.map(str::to_owned);
        if ok {
            f.heard = true;
            let chat = f.chat.clone();
            self.confirmed(&chat);
        }
    }

    /// The page reports a message it typed for Galamay in the chat of `tab`.
    fn say_seen(&mut self, tab: TabId, text: &str) {
        let chat = self.chat_id_of(tab);
        let words = squeeze(text);
        for f in self.auto.flights.iter_mut().filter(|f| f.chat == chat) {
            if f.text == words {
                f.heard = true;
            } else {
                // An earlier one, drawn late.
                f.earlier = false;
            }
        }
        self.confirmed(&chat);
    }

    /// Whether a `say` to `chat` left something on it: it counts as one
    /// Galamay wrote into, or a message to it may still go in.
    pub(super) fn has_say_mark(&self, chat: &str) -> bool {
        let data = &self.auto.store.data;
        data.alone.contains_key(chat) || data.unconfirmed.contains(chat)
    }

    /// The conversation `left` goes by `chat` now: what a `say` to it set,
    /// and one on its way, go with it.
    pub(super) fn carry_say(&mut self, left: &str, chat: &str) {
        for f in self.auto.flights.iter_mut().filter(|f| f.chat == left) {
            chat.clone_into(&mut f.chat);
        }
        let data = &mut self.auto.store.data;
        let mark = data.alone.get(left).cloned();
        if let Some(mark) = &mark {
            data.alone.insert(chat.to_owned(), mark.clone());
        }
        let out = data.unconfirmed.contains(left);
        if out {
            data.unconfirmed.insert(chat.to_owned());
        }
        if mark.is_some() || out {
            self.keep();
        }
        if self.is_stopped(left) {
            self.hold_chat(chat);
        }
    }

    /// Whether a message to `chat` is on its way, and not yet seen there.
    fn flying(&self, chat: &str) -> bool {
        self.auto.flights.iter().any(|f| f.chat == chat && !f.heard)
    }

    /// Nothing typed for `chat` is waited for any more, unless a message
    /// still on its way says otherwise.
    fn confirmed(&mut self, chat: &str) {
        let out = self.flying(chat);
        if !out && self.auto.store.data.unconfirmed.remove(chat) {
            self.keep();
        }
    }

    /// The user wrote in `chat`. Whether a message of Galamay's may still go
    /// in after theirs, so that what it set on the chat stays.
    fn still_out(&mut self, chat: &str) -> bool {
        if !self.auto.store.data.unconfirmed.contains(chat) {
            return false;
        }
        let mut flying = false;
        for f in self
            .auto
            .flights
            .iter_mut()
            .filter(|f| f.chat == chat && !f.heard)
        {
            f.spoke = true;
            flying = true;
        }
        // Never heard of again: this message keeps what it set, the user's
        // next one does not.
        if !flying {
            self.auto.store.data.unconfirmed.remove(chat);
            self.keep();
        }
        true
    }

    fn schedule(&self, id: &str) -> Option<&Schedule> {
        self.auto.store.data.schedules.iter().find(|s| s.id == id)
    }

    fn schedule_mut(&mut self, id: &str) -> Option<&mut Schedule> {
        self.auto
            .store
            .data
            .schedules
            .iter_mut()
            .find(|s| s.id == id)
    }

    /// The tabs that show the chat now.
    pub(super) fn tabs_of<'a>(&'a self, chat: &'a str) -> impl Iterator<Item = (TabId, &'a Tab)> {
        self.tabs
            .iter()
            .filter(move |(_, t)| !t.closed && t.chat == chat)
            .map(|(id, t)| (*id, t))
    }

    // ---- the user's messages ----------------------------------------------

    /// Notes a message the page reports as the chat's. Whether Galamay sent
    /// it by itself: the page says which one it typed for that (`own`), as
    /// the user may copy its words. Anything else that no control client sent
    /// is the user writing.
    pub(super) fn heard_user_message(&mut self, tab: TabId, text: &str, own: bool) -> bool {
        let chat = self.chat_id_of(tab);
        if own {
            // A message the user arranged is a new request, once it is in the
            // chat; an update after a process ended is not.
            if !squeeze(text).starts_with(ENDED_LINE) {
                self.free_chat(&chat);
            }
            self.say_seen(tab, text);
            self.question_heard(tab);
            return true;
        }
        self.free_chat(&chat);
        let words = squeeze(text);
        // In the chat it was typed into, which may have got its address since,
        // or in the tab; the same words in another chat are the user's.
        if let Some(i) = self
            .auto
            .others
            .iter()
            .position(|t| (t.tab == tab || t.chat == chat) && echoes(&t.words, &words))
        {
            self.auto.others.remove(i);
            // It arrived as typed, so the user's next message is theirs.
            if !self.flying(&chat) && self.auto.store.data.unconfirmed.remove(&chat) {
                self.keep();
            }
            self.question_interrupted(tab, false, false);
            return false;
        }
        let held = self.still_out(&chat);
        if !held && self.auto.store.data.alone.remove(&chat).is_some() {
            self.keep();
        }
        self.user_answered(tab);
        self.question_interrupted(tab, true, !held);
        false
    }

    /// The user stopped the work in `chat`: no reply there starts a task
    /// until there is a new request (section 9, "Stop"). Kept in the record,
    /// so it holds in every tab of the chat and after a restart.
    pub(super) fn hold_chat(&mut self, chat: &str) {
        if self.auto.store.data.stopped.insert(chat.to_owned()) {
            self.keep();
        }
    }

    /// A new request stands in `chat`.
    fn free_chat(&mut self, chat: &str) {
        if self.auto.store.data.stopped.remove(chat) {
            self.keep();
        }
    }

    /// Whether the user stopped the work in `chat` and asked for nothing since.
    pub(super) fn is_stopped(&self, chat: &str) -> bool {
        self.auto.store.data.stopped.contains(chat)
    }

    /// The name for a task of `tab` that answers a message of Galamay's own,
    /// when the user has not written there since.
    pub(super) fn alone(&self, tab: TabId) -> Option<&str> {
        let chat = &self.tabs.get(&tab)?.chat;
        self.auto.store.data.alone.get(chat).map(String::as_str)
    }

    /// The user wrote in the chat of `tab` or answered an approval there, so
    /// its updates start a new row.
    pub(super) fn user_answered(&mut self, tab: TabId) {
        let chat = self.chat_id_of(tab);
        if let Some(a) = self.auto.store.data.away.get_mut(&chat)
            && a.in_a_row > 0
        {
            a.in_a_row = 0;
            self.keep();
            self.changed();
        }
    }

    /// A message a control client types into the chat of `tab`. It is told
    /// from the user's own, and the chat counts as one Galamay wrote into,
    /// until the user writes there. Written to the record first; `None` when
    /// that could not be done, and nothing may then be sent.
    pub(super) fn typed_for_another(&mut self, tab: TabId, text: &str) -> Option<Typed> {
        let chat = self.chat_id_of(tab);
        let before = self.auto.store.data.clone();
        let alone = &mut self.auto.store.data.alone;
        let was = alone.insert(chat.clone(), OTHERS_GOAL.to_owned());
        // As for a message of Galamay's own: if the page shows it as other
        // words than were typed, those are not the user writing.
        self.auto.store.data.unconfirmed.insert(chat.clone());
        if self.auto.store.save().is_err() {
            self.auto.store.data = before;
            return None;
        }
        // An earlier one that turns out not typed no longer decides.
        for t in self.auto.others.iter_mut().filter(|t| t.chat == chat) {
            t.was = None;
        }
        let typed = Typed {
            tab,
            chat,
            words: squeeze(text),
            was: Some(was),
        };
        self.auto.sent_for_another(typed.clone());
        Some(typed)
    }

    /// The page's answer to a control client's message: when it says for
    /// certain that nothing went in, nothing of it is waited for, and what
    /// the user writes next is theirs.
    pub(super) fn answered_for_another(&mut self, typed: &Typed, code: Option<&str>) {
        match code {
            Some(c) if BEFORE_TYPING.contains(&c) => self.not_typed_for_another(typed),
            // It stood in the message box, so the chat stays marked.
            Some(c) if NOT_PRESSED.contains(&c) => self.not_waited_for(&typed.chat),
            _ => {}
        }
    }

    /// Nothing of `typed` went anywhere: the chat is as it was before.
    pub(super) fn not_typed_for_another(&mut self, typed: &Typed) {
        let same = |t: &Typed| (t.tab, &t.chat, &t.words) == (typed.tab, &typed.chat, &typed.words);
        let entry = self.auto.others.iter().rposition(same);
        let was = entry
            .and_then(|i| self.auto.others.remove(i))
            .and_then(|t| t.was);
        let alone = &mut self.auto.store.data.alone;
        if let Some(was) = was
            && alone.get(&typed.chat).is_some_and(|g| g == OTHERS_GOAL)
        {
            match was {
                Some(goal) => alone.insert(typed.chat.clone(), goal),
                None => alone.remove(&typed.chat),
            };
            self.keep();
        }
        self.not_waited_for(&typed.chat);
    }

    fn not_waited_for(&mut self, chat: &str) {
        let another = |s: &PendingSay| s.typed.as_ref().is_some_and(|t| t.chat == chat);
        if !self.flying(chat)
            && !self.says.values().any(another)
            && self.auto.store.data.unconfirmed.remove(chat)
        {
            self.keep();
        }
    }

    /// The schedules that Galamay before 0.5 paused because it sent nothing
    /// in Bypass stay paused, since nobody asked for them now, and say that
    /// they can go on.
    pub(super) fn explain_missed_in_bypass(&mut self) {
        let mut said = false;
        for s in &mut self.auto.store.data.schedules {
            let last = s.last.as_mut().filter(|_| s.paused);
            if let Some(why) = last.and_then(|l| l.why.as_mut())
                && why == OLD_BYPASS
            {
                MAY_GO_ON.clone_into(why);
                said = true;
            }
        }
        if said {
            // Not saved, it is said again at the next start.
            self.keep();
        }
    }

    // ---- the desktop app ----------------------------------------------------

    pub(super) fn on_auto(&mut self, request: Request) {
        match request {
            Request::Get { reply } => {
                let _ = reply.send(self.unattended_view());
            }
            Request::Ticks { reply } => {
                let _ = reply.send(self.auto.ticks);
            }
            Request::Save { draft, reply } => {
                let r = self.save_schedule(draft);
                if let Ok(id) = &r {
                    *self.auto.revisions.entry(id.clone()).or_default() += 1;
                }
                let _ = reply.send(r);
            }
            Request::Remove { id, reply } => {
                self.auto.waiting.remove(&id);
                let r = self.change(|d| {
                    let before = d.schedules.len();
                    d.schedules.retain(|s| s.id != id);
                    (d.schedules.len() < before).then_some(()).ok_or_else(gone)
                });
                let _ = reply.send(r);
            }
            Request::Pause { id, paused, reply } => {
                let r = self.pause_schedule(&id, paused);
                if r.is_ok() {
                    *self.auto.revisions.entry(id).or_default() += 1;
                }
                let _ = reply.send(r);
            }
            Request::RunNow { id, reply } => self.run_now(id, reply),
            Request::SetAway { chat, on, reply } => {
                let r = self.set_away(chat, on);
                let _ = reply.send(r);
            }
            Request::SetHelp {
                chat,
                takes,
                on,
                reply,
            } => {
                let r = self.set_chat_switch(chat, takes, on);
                let _ = reply.send(r);
            }
        }
    }

    fn unattended_view(&self) -> Unattended {
        let now = self.wall();
        let zone = self.shared.clock.time_zone();
        let data = &self.auto.store.data;
        let schedules = data
            .schedules
            .iter()
            .map(|s| {
                let site = s.chat.site.clone().unwrap_or_default();
                let open = self
                    .tabs_of(&s.chat.chat)
                    .find(|(_, t)| t.present && t.site.clone().unwrap_or_default() == site)
                    .map(|(id, _)| self.label_of(id));
                ScheduleInfo {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    text: s.text.clone(),
                    prompt: s.prompt.clone(),
                    chat_open: open.is_some(),
                    chat: open.unwrap_or_else(|| s.chat.clone()),
                    when: s.when.clone(),
                    paused: s.paused,
                    failures: s.failures,
                    next: (!s.paused)
                        .then(|| s.when.next_after(&s.progress, &zone, now))
                        .flatten(),
                    waiting: self.auto.waiting.get(&s.id).cloned(),
                    last: s.last.clone(),
                }
            })
            .collect();
        Unattended {
            schedules,
            away: data
                .away
                .iter()
                .map(|(chat, a)| AwayChat {
                    chat: chat.clone(),
                    resting: a.in_a_row >= MAX_IN_A_ROW,
                })
                .collect(),
            told: data.told,
            update_extension: self.session.as_ref().is_some_and(|s| !s.say_now),
            helpers: data
                .names
                .iter()
                .map(|(chat, n)| HelpChat {
                    chat: chat.clone(),
                    name: format!("chat-{n}"),
                    may_ask: data.may_ask.contains(chat),
                    takes: data.takes.contains(chat),
                })
                .collect(),
            takes_told: data.takes_told,
        }
    }

    fn save_schedule(&mut self, draft: ScheduleDraft) -> Result<String, EngineError> {
        let now = self.wall();
        let zone = self.shared.clock.time_zone();
        let name = draft.name.trim().to_owned();
        let text = draft.text.map(|t| t.replace("\r\n", "\n"));
        if text.is_some() == draft.prompt.is_some() {
            return Err(not_saved("give it either a message or a saved prompt"));
        }
        check_words(&name, text.as_deref()).map_err(not_saved)?;
        draft.when.check().map_err(not_saved)?;
        if draft.chat.starts_with(PROGRAM_CHAT) {
            return Err(not_saved(NO_CHAT_PAGE));
        }
        if let Some(p) = &draft.prompt
            && !self.prompts.list().iter().any(|x| x.name == *p)
        {
            return Err(not_saved(format!("there is no saved prompt \"{p}\"")));
        }
        let old = match &draft.id {
            Some(id) => Some(self.schedule(id).cloned().ok_or_else(gone)?),
            None => None,
        };
        let chat = self
            .tabs_of(&draft.chat)
            .find(|(_, t)| t.site.clone().unwrap_or_default() == draft.site)
            .map(|(id, _)| self.label_of(id))
            .or_else(|| self.chats.kept_label(&draft.chat))
            .or_else(|| old.as_ref().map(|s| s.chat.clone()))
            .filter(|c| c.chat == draft.chat && c.site.clone().unwrap_or_default() == draft.site)
            .ok_or_else(|| not_saved("that chat is not one Galamay knows; open it first"))?;
        let same_time = old.as_ref().is_some_and(|s| s.when == draft.when);
        let progress = match &old {
            Some(s) if same_time => s.progress.clone(),
            _ => {
                let progress = draft.when.start(now);
                if matches!(draft.when, When::Once { .. })
                    && draft
                        .when
                        .next_after(&progress, &zone, now)
                        .is_none_or(|at| at <= now)
                {
                    return Err(not_saved("that time has passed"));
                }
                progress
            }
        };
        let when = draft.when;
        let prompt = draft.prompt;
        let id = self.change(move |d| {
            let id = match &old {
                Some(s) => s.id.clone(),
                None => {
                    if d.schedules.len() >= MAX_SCHEDULES {
                        return Err(not_saved(format!(
                            "there are {MAX_SCHEDULES} schedules already"
                        )));
                    }
                    // A number from the file may be any: the next one
                    // that is free.
                    loop {
                        d.last_id = d.last_id.wrapping_add(1);
                        let id = format!("s{}", d.last_id);
                        if !d.schedules.iter().any(|s| s.id == id) {
                            break id;
                        }
                    }
                }
            };
            let new = Schedule {
                id: id.clone(),
                name,
                text,
                prompt,
                chat,
                when,
                progress,
                paused: old.as_ref().is_some_and(|s| s.paused),
                failures: old.as_ref().map_or(0, |s| s.failures),
                last: old.and_then(|s| s.last),
            };
            match d.schedules.iter_mut().find(|s| s.id == id) {
                Some(s) => *s = new,
                None => d.schedules.push(new),
            }
            d.told = true;
            Ok(id)
        })?;
        self.auto.waiting.remove(&id);
        Ok(id)
    }

    fn pause_schedule(&mut self, id: &str, paused: bool) -> Result<(), EngineError> {
        let now = self.wall();
        let zone = self.shared.clock.time_zone();
        self.auto.waiting.remove(id);
        self.change(|d| {
            let s = d
                .schedules
                .iter_mut()
                .find(|s| s.id == id)
                .ok_or_else(gone)?;
            if s.paused && !paused {
                // Going on starts from now: nothing that fell in the pause is
                // sent.
                s.failures = 0;
                let start = s.when.start(now);
                s.progress.since = start.since;
                s.progress.next = start.next;
                if matches!(s.when, When::Once { .. })
                    && s.when
                        .next_after(&s.progress, &zone, now)
                        .is_some_and(|at| at <= now)
                {
                    s.progress.done = true;
                }
            }
            s.paused = paused;
            Ok(())
        })
    }

    fn set_away(&mut self, chat: String, on: bool) -> Result<(), EngineError> {
        if on && chat.starts_with(PROGRAM_CHAT) {
            return Err(not_saved(NO_CHAT_PAGE));
        }
        if on && !self.chats.has_record(&chat) && self.tabs_of(&chat).next().is_none() {
            return Err(not_saved("that chat is not in the list any more"));
        }
        let was_on = self.auto.store.data.away.contains_key(&chat);
        let key = chat.clone();
        self.change(move |d| {
            if on {
                d.away.entry(key).or_default();
            } else {
                d.away.remove(&key);
            }
            Ok(())
        })?;
        if on && !was_on {
            self.auto.on_since.insert(chat, Instant::now());
        } else if !on {
            self.auto.on_since.remove(&chat);
            self.auto.ends.retain(|_, n| n.end.chat != chat);
        }
        Ok(())
    }

    // ---- sending -------------------------------------------------------------

    /// The tab of the chat that a message may go into now, or why none.
    pub(super) fn free_tab(
        &self,
        site: Option<&str>,
        chat: &str,
        wall: i64,
    ) -> Result<TabId, String> {
        match &self.session {
            None => return Err("the extension is not connected".into()),
            Some(s) if !s.say_now => return Err(OLD_EXTENSION.into()),
            Some(_) => {}
        }
        let mut tabs: Vec<(TabId, &Tab)> = self
            .tabs_of(chat)
            .filter(|(_, t)| site.is_none_or(|s| t.site.as_deref().unwrap_or_default() == s))
            .collect();
        // One chat may be open in more than one tab: what holds in any of
        // them holds for the chat.
        for (_, t) in &tabs {
            if t.present && t.state == AdapterState::Busy {
                return Err("the AI was still writing in the chat".into());
            }
            let task = t.open_task.as_ref().and_then(|x| self.tasks.get(x));
            match task.map(|x| (x.state, x.phase)) {
                None | Some((TaskState::Running, Phase::Idle)) => {}
                Some((TaskState::Paused, _)) => return Err("a task in the chat is paused".into()),
                Some((_, Phase::Approving)) => {
                    return Err("calls in the chat wait for your approval".into());
                }
                Some(_) => return Err("a task was working in the chat".into()),
            }
        }
        tabs.retain(|(_, t)| t.present);
        if tabs.is_empty() {
            return Err("the chat is not open".into());
        }
        // A tab in front before one in the background, which some sites are
        // slow in.
        tabs.sort_by_key(|(id, t)| (t.hidden, *id));
        let Some((id, _)) = tabs.iter().find(|(_, t)| t.state == AdapterState::Ready) else {
            return Err("the chat was not ready".into());
        };
        if self.auto.flights.iter().any(|f| f.chat == chat) {
            return Err("a message is on its way into the chat".into());
        }
        if self.helpers.busy_for_another(chat) {
            return Err("the chat is working for another chat".into());
        }
        if self.auto.held.get(chat).is_some_and(|u| *u > self.now()) {
            return Err("the chat was busy, or its message box held a draft".into());
        }
        match self.auto.store.limit(chat, wall) {
            Some(limit) => Err(limit.into()),
            None => Ok(*id),
        }
    }

    /// The message of a schedule, with `line` before it.
    fn words_of_schedule(&self, s: &Schedule, line: &str) -> Result<String, String> {
        let body = match (&s.text, &s.prompt) {
            (Some(text), _) => text.clone(),
            (None, Some(name)) => self
                .prompts
                .list()
                .iter()
                .find(|p| p.name == *name)
                // The place for words typed after the prompt's name stays
                // empty.
                .map(|p| p.text.replace("{input}", "").trim_end().to_owned())
                .ok_or_else(|| format!("the saved prompt \"{name}\" is not there any more"))?,
            (None, None) => return Err("it has no message".into()),
        };
        if body.trim().is_empty() {
            return Err("its message is empty".into());
        }
        let text = format!("{line}\n{body}");
        if text.chars().count() > MAX_SAY_CHARS {
            return Err("its message is too long for a chat".into());
        }
        Ok(text)
    }

    /// Counts a message and types it. The record is written first, so that a
    /// restart cannot send it again; when it cannot be written, nothing goes.
    pub(super) fn dispatch(
        &mut self,
        tab: TabId,
        text: String,
        who: &'static str,
        what: What,
        keep_first: impl FnOnce(&mut crate::unattended::Saved),
    ) -> Result<(), What> {
        let at = self.wall();
        let chat = self.chat_id_of(tab);
        // Said before the words go: the reply may come after a restart.
        let goal = match &what {
            What::Schedule { id, .. } | What::Now { id, .. } => format!(
                "Scheduled message: {}",
                self.schedule(id).map_or("", |s| s.name.as_str())
            ),
            What::Ended { .. } => "Update after a process ended".to_owned(),
            What::Ask { from, .. } => format!("Question from {from}"),
        };
        let before = self.auto.store.data.clone();
        keep_first(&mut self.auto.store.data);
        self.auto.store.count(&chat, at);
        let earlier = !self.auto.store.data.unconfirmed.insert(chat.clone());
        let was = self
            .auto
            .store
            .data
            .alone
            .insert(chat.clone(), goal.clone());
        if self.auto.store.save().is_err() {
            self.auto.store.data = before;
            return Err(what);
        }
        let task = self
            .tabs
            .get(&tab)
            .and_then(|t| t.open_task.clone())
            .unwrap_or_else(|| "control".to_owned());
        let (tx, rx) = oneshot::channel();
        let words = squeeze(&text);
        // Typed at once or not at all: what was checked here holds now.
        let say = self.start_say(tab, text, Some(&chat), who, true, tx);
        self.auto.flights.push(Flight {
            what,
            tab,
            chat,
            task,
            at,
            mark: (goal, was),
            text: words,
            heard: false,
            spoke: false,
            earlier,
            say,
            code: None,
            answer: rx,
        });
        Ok(())
    }

    fn run_now(&mut self, id: String, reply: oneshot::Sender<Result<(), EngineError>>) {
        let not_sent = |why: &str| refused(format!("Not sent: {why}."));
        let Some(s) = self.schedule(&id).cloned() else {
            let _ = reply.send(Err(gone()));
            return;
        };
        let tab = self.free_tab(
            Some(s.chat.site.as_deref().unwrap_or_default()),
            &s.chat.chat,
            self.wall(),
        );
        match tab.and_then(|tab| Ok((tab, self.words_of_schedule(&s, RUN_NOW_LINE)?))) {
            Err(why) => {
                let _ = reply.send(Err(not_sent(&why)));
            }
            Ok((tab, text)) => {
                let what = What::Now { id, reply };
                if let Err(What::Now { reply, .. }) =
                    self.dispatch(tab, text, "a schedule", what, |_| {})
                {
                    let _ = reply.send(Err(not_sent(NOT_KEPT)));
                }
            }
        }
    }

    // ---- the tick -----------------------------------------------------------

    pub(super) fn automatic_tick(&mut self) {
        self.take_answers();
        self.helper_tick();
        self.tick_ended();
        self.tick_schedules();
        self.auto.ticks += 1;
    }

    fn tick_schedules(&mut self) {
        if self.auto.store.data.schedules.is_empty() {
            return;
        }
        let now = self.wall();
        let zone = self.shared.clock.time_zone();
        // Each is looked at before any is dealt with: what is done about one
        // changes no other.
        let seen: Vec<(Schedule, bool, Option<Due>)> = self
            .auto
            .store
            .data
            .schedules
            .iter_mut()
            .filter(|s| !s.paused)
            .map(|s| {
                let moved = s.when.follow_clock(&mut s.progress, &zone, now);
                let due = s.when.due(&s.progress, &zone, now);
                (s.clone(), moved, due)
            })
            .collect();
        for (s, moved, due) in seen {
            let id = s.id.clone();
            if moved {
                self.keep();
                self.changed();
            }
            let Some(due) = due else {
                self.auto.waiting.remove(&id);
                continue;
            };
            let in_flight = self
                .auto
                .flights
                .iter()
                .any(|f| matches!(&f.what, What::Schedule { id: other, .. } if *other == id));
            if in_flight {
                continue;
            }
            if now - due.at > WAIT_MS {
                let why = self
                    .auto
                    .waiting
                    .remove(&id)
                    .unwrap_or_else(|| NOT_RUNNING.to_owned());
                self.not_run(&id, Some(due), RunResult::Missed, why);
                continue;
            }
            let site = s.chat.site.clone().unwrap_or_default();
            let tab = match self.free_tab(Some(&site), &s.chat.chat, now) {
                Ok(tab) => tab,
                Err(why) => {
                    self.wait_for(&id, why);
                    continue;
                }
            };
            let text = match self.words_of_schedule(&s, SCHEDULED_LINE) {
                Ok(text) => text,
                Err(why) => {
                    self.auto.waiting.remove(&id);
                    self.not_run(&id, Some(due), RunResult::Failed, why);
                    continue;
                }
            };
            let what = What::Schedule {
                id: id.clone(),
                before: s.progress.clone(),
                revision: self.revision(&id),
            };
            let key = id.clone();
            let sent = self.dispatch(tab, text, "a schedule", what, move |d| {
                d.schedules
                    .iter_mut()
                    .filter(|s| s.id == key)
                    .for_each(|s| s.when.dealt_with(&mut s.progress, due));
            });
            match sent {
                Ok(()) => {
                    self.auto.waiting.remove(&id);
                    self.changed();
                }
                Err(_) => self.wait_for(&id, NOT_KEPT.to_owned()),
            }
        }
    }

    fn wait_for(&mut self, id: &str, why: String) {
        if self.auto.waiting.get(id) != Some(&why) {
            self.auto.waiting.insert(id.to_owned(), why);
            self.changed();
        }
    }

    /// A time of a schedule that passed without the message going out, or
    /// with its sending failing. Three in a row pause it.
    fn not_run(&mut self, id: &str, due: Option<Due>, result: RunResult, why: String) {
        let at = self.wall();
        let Some(s) = self.schedule_mut(id) else {
            return;
        };
        if let Some(due) = due {
            s.when.dealt_with(&mut s.progress, due);
        }
        s.failures = s.failures.saturating_add(1);
        let pause = s.failures >= MAX_FAILURES && !s.paused;
        s.paused |= pause;
        s.last = Some(LastRun {
            at,
            result,
            why: Some(why.clone()),
        });
        let mut what = match result {
            RunResult::Missed => format!("The scheduled message \"{}\" was missed: {why}.", s.name),
            _ => format!("The scheduled message \"{}\" failed: {why}.", s.name),
        };
        if pause {
            what.push_str(" It is paused after three in a row.");
        }
        self.keep();
        self.tell(None, what);
        self.changed();
    }

    fn journal_row(&mut self, task: String, tool: &'static str, summary: &'static str) {
        let node = self.node.clone();
        self.jobs.spawn_blocking(move || {
            let _ = node.record_note(&task, tool, summary);
        });
    }

    fn take_answers(&mut self) {
        let mut i = 0;
        while i < self.auto.flights.len() {
            let answer = match self.auto.flights[i].answer.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Ok(answer) => answer,
                Err(oneshot::error::TryRecvError::Closed) => {
                    Err(EngineError::NoAnswer("the answer was lost".into()))
                }
            };
            let flight = self.auto.flights.remove(i);
            self.answered(flight, answer);
        }
    }

    fn answered(&mut self, flight: Flight, answer: Result<SayOutcome, EngineError>) {
        let Flight {
            what,
            tab,
            chat,
            task,
            at,
            mark: (goal, was),
            say,
            code,
            heard,
            spoke,
            earlier,
            ..
        } = flight;
        let code = code.as_deref();
        // The page typed it and did not see it sent, left while typing, or
        // did not answer.
        let unknown = matches!(answer, Err(EngineError::NoAnswer(_)))
            || matches!(code, Some("not_sent" | PAGE_LEFT_DURING_SEND));
        let untyped = say.is_none() || code.is_some_and(|c| BEFORE_TYPING.contains(&c));
        let busy = code == Some(CHAT_BUSY)
            || say.is_none()
                && matches!(&answer, Err(EngineError::Refused(w)) if w.contains(CHAT_BUSY));
        // Whether the page said for certain that nothing went in.
        let not_typed =
            !heard && !unknown && (untyped || code.is_some_and(|c| NOT_PRESSED.contains(&c)));
        if untyped && !unknown {
            self.auto.store.uncount(&chat, at);
            // Nothing went: the chat is as it was, unless the user has
            // written there since.
            let alone = &mut self.auto.store.data.alone;
            if !spoke && alone.get(&chat) == Some(&goal) {
                match was {
                    Some(was) => alone.insert(chat.clone(), was),
                    None => alone.remove(&chat),
                };
            }
        }
        let typed = heard || matches!(answer, Ok(SayOutcome::Sent));
        let out = self.flying(&chat);
        // Nothing is waited for any more. Where it is not known whether the
        // text went in, the user's first message keeps what it set.
        if !out && (typed || not_typed && !earlier || spoke) {
            self.auto.store.data.unconfirmed.remove(&chat);
        }
        // The user wrote while it was on its way, and nothing went in: what
        // they wrote gives the chat back.
        if spoke && not_typed && !out && !earlier {
            self.auto.store.data.alone.remove(&chat);
            self.give_chat_back(&chat);
        }
        self.keep();
        if answer.is_ok() || unknown {
            let (tool, summary) = match (&what, unknown) {
                (What::Ended { .. }, false) => ("away.say", "Sent because a process ended"),
                (What::Ended { .. }, true) => (
                    "away.say",
                    "Sent because a process ended; not known whether it went",
                ),
                (What::Schedule { .. }, false) => ("schedule.say", "Sent by a schedule"),
                (What::Schedule { .. }, true) => (
                    "schedule.say",
                    "Sent by a schedule; not known whether it went",
                ),
                (What::Now { .. }, false) => ("schedule.say", "Sent with Run now"),
                (What::Now { .. }, true) => (
                    "schedule.say",
                    "Sent with Run now; not known whether it went",
                ),
                (What::Ask { .. }, false) => ("chat.say", "A question of another chat was typed"),
                (What::Ask { .. }, true) => (
                    "chat.say",
                    "A question of another chat; not known whether it went",
                ),
            };
            self.journal_row(task, tool, summary);
        }
        let answer = if unknown {
            Err(EngineError::NoAnswer(NOT_KNOWN.into()))
        } else {
            answer
        };
        let why = match &answer {
            Ok(SayOutcome::TabHidden) => {
                Some("the tab is in the background, so the site shows it later".to_owned())
            }
            Ok(SayOutcome::Sent) => None,
            Err(EngineError::NoAnswer(_)) => {
                Some("it is not known whether it was sent; look in the chat".to_owned())
            }
            Err(e) => Some(e.to_string().trim_end_matches('.').to_owned()),
        };
        if busy {
            self.auto.held.insert(chat.clone(), self.now() + BUSY_HOLD);
        }
        match what {
            What::Schedule {
                id,
                before,
                revision,
            } => {
                if busy {
                    // Nothing was typed: the time is still due, unless the
                    // schedule was changed meanwhile.
                    if self.revision(&id) == revision
                        && let Some(s) = self.schedule_mut(&id)
                    {
                        s.progress = before;
                    }
                    self.keep();
                } else if answer.is_ok() {
                    self.ran(&id, at, why);
                } else {
                    let why = why.unwrap_or_default();
                    self.not_run(&id, None, RunResult::Failed, why);
                }
            }
            What::Now { id, reply } => {
                if answer.is_ok() {
                    self.ran(&id, at, why);
                } else {
                    self.keep();
                }
                let _ = reply.send(answer.map(|_| ()));
            }
            What::Ask { id, was, .. } => {
                self.keep();
                let failed = answer.is_err().then(|| why.unwrap_or_default());
                self.question_typed(&id, &chat, was, untyped && !unknown, busy, failed);
            }
            What::Ended { told } => {
                if busy {
                    if let Some(a) = self.auto.store.data.away.get_mut(&chat) {
                        a.in_a_row = a.in_a_row.saturating_sub(1);
                    }
                    for n in told {
                        self.auto.ends.insert(n.end.n, n);
                    }
                } else {
                    for n in &told {
                        self.auto.finished.insert(n.end.n);
                        if answer.is_ok() {
                            self.procs.end_told(n.end.n);
                        }
                    }
                    let label = self.label_of(tab);
                    if answer.is_err() {
                        let was = if unknown {
                            "may not have been"
                        } else {
                            "was not"
                        };
                        self.tell(
                            Some(tab),
                            format!(
                                "The AI in {} {was} told that a process ended: {}.",
                                chat_name(&label),
                                why.unwrap_or_default()
                            ),
                        );
                    } else if self
                        .auto
                        .store
                        .data
                        .away
                        .get(&chat)
                        .is_some_and(|a| a.in_a_row >= MAX_IN_A_ROW)
                    {
                        self.tell(
                            Some(tab),
                            format!(
                                "The AI in {} was told of ended processes {MAX_IN_A_ROW} times in a row. Galamay tells it no more until you write in that chat or answer an approval there.",
                                chat_name(&label)
                            ),
                        );
                    }
                }
                self.keep();
                self.changed();
            }
        }
    }

    /// A message of a schedule that went out.
    fn ran(&mut self, id: &str, at: i64, why: Option<String>) {
        if let Some(s) = self.schedule_mut(id) {
            s.failures = 0;
            s.last = Some(LastRun {
                at,
                result: RunResult::Sent,
                why,
            });
        }
        self.keep();
        self.changed();
    }

    // ---- ended processes -----------------------------------------------------

    fn tick_ended(&mut self) {
        if self.auto.store.data.away.is_empty() {
            self.auto.ends.clear();
            return;
        }
        // A chat that left the list takes its switch with it. After a
        // restart only the chats with settings of their own are in the list
        // until their tabs are back.
        let gone: Vec<String> = self
            .auto
            .store
            .data
            .away
            .keys()
            .filter(|chat| !self.chats.has_record(chat) && self.tabs_of(chat).next().is_none())
            .cloned()
            .collect();
        if !gone.is_empty() {
            for chat in &gone {
                self.auto.store.data.away.remove(chat);
                self.auto.on_since.remove(chat);
            }
            self.keep();
            self.changed();
        }
        let now = self.now();
        let wall = self.wall();
        let ended = self.procs.ended_by_themselves();
        for end in &ended {
            let on = self.auto.store.data.away.contains_key(&end.chat)
                && self
                    .auto
                    .on_since
                    .get(&end.chat)
                    .is_none_or(|since| end.at >= *since)
                && !self.auto.finished.contains(&end.n)
                && !self.in_flight(end.n);
            if on {
                self.auto.ends.entry(end.n).or_insert_with(|| Noticed {
                    end: end.clone(),
                    at: now,
                    wall,
                });
            }
        }
        // What a result has told the AI meanwhile is not sent.
        let procs = self.procs.clone();
        let away = &self.auto.store.data.away;
        self.auto
            .ends
            .retain(|n, x| away.contains_key(&x.end.chat) && procs.end_untold(*n));
        let mut chats: Vec<String> = self
            .auto
            .ends
            .values()
            .map(|x| x.end.chat.clone())
            .collect();
        chats.sort();
        chats.dedup();
        for chat in chats {
            self.tell_of_ends(&chat, now, wall);
        }
    }

    fn in_flight(&self, n: u64) -> bool {
        self.auto
            .flights
            .iter()
            .any(|f| matches!(&f.what, What::Ended { told } if told.iter().any(|x| x.end.n == n)))
    }

    /// The ended processes of `chat` that wait, the first first.
    fn ends_of(&self, chat: &str) -> Vec<Noticed> {
        let mut all: Vec<Noticed> = self
            .auto
            .ends
            .values()
            .filter(|x| x.end.chat == chat)
            .cloned()
            .collect();
        all.sort_by_key(|x| x.end.n);
        all
    }

    /// Gives up on `ends` and says so.
    fn drop_ends(&mut self, chat: &str, ends: &[Noticed], why: &str) {
        for x in ends {
            self.auto.ends.remove(&x.end.n);
            self.auto.finished.insert(x.end.n);
        }
        let mut ids: Vec<&str> = ends
            .iter()
            .take(MAX_NAMED)
            .map(|x| x.end.id.as_str())
            .collect();
        let more = format!("{} more", ends.len().saturating_sub(MAX_NAMED));
        if ends.len() > MAX_NAMED {
            ids.push(&more);
        }
        let tab = self.tabs_of(chat).map(|(id, _)| id).min();
        let label = tab.map_or_else(
            || self.chats.kept_label(chat).unwrap_or_default(),
            |t| self.label_of(t),
        );
        self.tell(
            tab,
            format!(
                "The AI in {} was not told that {} ended: {why}.",
                chat_name(&label),
                ids.join(", ")
            ),
        );
    }

    fn tell_of_ends(&mut self, chat: &str, now: Duration, wall: i64) {
        let all = self.ends_of(chat);
        let resting = self
            .auto
            .store
            .data
            .away
            .get(chat)
            .is_some_and(|a| a.in_a_row >= MAX_IN_A_ROW);
        let free = if resting {
            Err(format!(
                "it was told {MAX_IN_A_ROW} times in a row without a word from you"
            ))
        } else {
            self.free_tab(None, chat, wall)
        };
        let limit = Duration::from_millis(u64::try_from(WAIT_MS).unwrap_or_default());
        let (late, waiting): (Vec<Noticed>, Vec<Noticed>) =
            all.into_iter().partition(|x| x.age(now, wall) > limit);
        if !late.is_empty() {
            let why = match &free {
                Err(why) => why.clone(),
                Ok(_) => NOT_RUNNING.to_owned(),
            };
            self.drop_ends(chat, &late, &why);
        }
        let Ok(tab) = free else {
            return;
        };
        if !waiting.iter().any(|x| x.age(now, wall) >= GATHER) {
            return;
        }
        let named: Vec<(&str, &str)> = waiting
            .iter()
            .map(|x| (x.end.id.as_str(), x.end.how.as_str()))
            .collect();
        let text = ended_text(&named);
        for x in &waiting {
            self.auto.ends.remove(&x.end.n);
        }
        let key = chat.to_owned();
        let what = What::Ended { told: waiting };
        let sent = self.dispatch(tab, text, "a process update", what, move |d| {
            let a: &mut Away = d.away.entry(key).or_default();
            a.in_a_row = a.in_a_row.saturating_add(1);
        });
        if let Err(What::Ended { told }) = sent {
            for x in told {
                self.auto.ends.insert(x.end.n, x);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod flights;
    mod open;

    use super::*;

    #[test]
    fn a_control_say_with_the_block_in_front_is_also_heard_without_it() {
        let block = format!("{INSTRUCTIONS_START}\nTools.\n[/galamay instructions]");
        let sent = squeeze(&format!("{block}\n\nRun the  tests."));
        assert!(echoes(&sent, &sent));
        assert!(echoes(&sent, "Run the tests."));
        assert!(!echoes(&sent, ""));
        assert!(!echoes(&sent, "ests."));
        assert!(!echoes(&sent, "Run the tests"));
        // Without the block in front only the whole text is the echo.
        assert!(!echoes("Please run the tests.", "the tests."));
    }

    #[test]
    fn at_most_ten_processes_are_named_in_one_message() {
        let ids: Vec<String> = (1..=13).map(|n| format!("p{n}")).collect();
        let all: Vec<(&str, &str)> = ids.iter().map(|id| (id.as_str(), "ended")).collect();
        let ten = ended_text(&all[..10]);
        assert!(
            ten.contains("\np10 ended.") && !ten.contains("more"),
            "{ten}"
        );
        let text = ended_text(&all);
        assert!(text.contains("\np10 ended.\nand 3 more."), "{text}");
        assert!(!text.contains("p11"), "{text}");
    }
}

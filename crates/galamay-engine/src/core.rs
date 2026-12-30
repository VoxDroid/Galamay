//! The harness (sections 4, 5 and 9): chat tabs, tasks and their steps.
//!
//! The core is one task that owns all harness state. Connections, the
//! public API and node jobs talk to it with messages, so its state never
//! needs a lock. Node work (plan, execute, undo) runs on blocking threads
//! and reports back with messages tagged by task and batch number; a report
//! for a batch that was cancelled meanwhile is ignored.
//!
//! A batch runs one call at a time, so `stop` can keep further calls from
//! starting while the call already running finishes. A gate shared by every
//! batch and undo keeps the node to one batch at a time across all tabs
//! (section 9, "One at a time").

mod programs;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use galamay_node::{
    Approval, JournalEntry, Node, NodeError, Outcome, Planned, ProcCall, Remember as NodeRemember,
    Request, ScreenTarget, Status, StepStatus, UndoReport, Verdict, parse_screen_target,
    reads_only, skipped_outcome,
};
use galamay_protocol::parse::{Call, ParseOutcome, parse_reply};
use galamay_protocol::text::{format_error_message, reply_too_large_message};
use galamay_protocol::wire::{
    Activity, ActivityKind, AdapterState, ApprovalMode, CallPreview, Card, CardProgress,
    CardStatus, ChatLabel, DecidedCall, DetailKind, EngineMessage, Envelope, ErrorCode,
    ExtensionMessage, MAX_REPLY_CHARS, MessageId, Oversize, PathStyle, Remember, Risk, SiteMode,
    TabId, TaskState, WireMessage as _, utf16_len,
};
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;

use crate::callstore::{CallStore, Key};
use crate::chatctl::{Ceiling, ChatControls, ChatGuard, PlanReply};
use crate::config::{
    DELIVERY_TIMEOUT, MAX_FORMAT_ERRORS, MAX_GOAL_CHARS, MAX_STEPS, TAB_RETURN_TIMEOUT,
};
use crate::error::EngineError;
use crate::events::{EngineEvent, ModeSource};
use crate::frames;
use crate::mapping::{self, clip};
use crate::modestore::ModeStore;
use crate::procs::{Procs, RunContext, Waited};
use crate::secure::{new_task_id, sha256};
use crate::shared::{KILL_REPLACED, KILL_SLOW, Kill, Outbound, Shared};
use crate::sites::SiteSettings;
use galamay_protocol::access::AccessLevel;
pub(crate) use programs::{Answer, Opened, ProgramRequest, Started};

mod automatic;
pub(crate) use automatic::{Auto, Request as AutoRequest};
pub use automatic::{AwayChat, HelpChat, Unattended};

mod helper;
pub(crate) use helper::{ChatCall, Helpers};

/// The delivery error after which the engine never sends again (section 9).
pub const PAGE_LEFT_DURING_SEND: &str = "page_left_during_send";
/// Delivery error: the site turned the text into an attachment, which the
/// extension removed; nothing was sent. Final: never sent again (section 9).
pub const PASTED_AS_ATTACHMENT: &str = "pasted_as_attachment";
/// Delivery error: the tab went on to another conversation before the text
/// was sent, so it was not (section 9). Final.
pub const CHAT_CHANGED: &str = "chat_changed";
/// Delivery error: the extension could not write its send record, so it
/// typed nothing. Sent once more (section 9).
pub const NOT_RECORDED: &str = "not_recorded";
/// Delivery error: no way of inserting put the text into the composer as
/// text; nothing was sent. Sent once more (section 9).
pub const NOT_INSERTED: &str = "not_inserted";

/// The `delivery` error of a `say` that the page took but could not show yet
/// because its tab is in the background: the message is in the chat, and it
/// is not sent again (section 3, `delivery`).
pub const TAKEN_TAB_HIDDEN: &str = "taken_tab_hidden";

/// Most tabs remembered; closed tabs without a task are forgotten first.
const MAX_TABS: usize = 256;
/// Most ended tasks kept in memory (for card updates and undo).
const MAX_ENDED_TASKS: usize = 200;
/// Most ended tasks named right after `welcome` (section 3, "After
/// welcome"), the most recently changed first.
const MAX_SYNC_ENDED: usize = 100;
/// Most cards kept per task.
const MAX_CARDS: usize = 2000;

/// A task that is not ended, as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveTask {
    /// Task id.
    pub task: String,
    /// The chat tab.
    pub tab: TabId,
    /// Current state.
    pub state: TaskState,
    /// Why, when paused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The user's request that started it.
    pub goal: String,
    /// Steps since the start or the last resume.
    pub steps: u32,
    /// The chat it came from: site and title.
    pub chat: ChatLabel,
    /// What Galamay is doing for it now.
    pub activity: Activity,
    /// What tools may run in its chat now: the chat's access level, or read
    /// only while plan mode is on (section 7, "Access level per chat").
    pub access: AccessLevel,
    /// Whether plan mode is on in its chat.
    pub plan: bool,
}

/// Calls of one task waiting for the user's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingApproval {
    /// Task id.
    pub task: String,
    /// The chat tab.
    pub tab: TabId,
    /// The calls not decided yet.
    pub calls: Vec<CallPreview>,
    /// What the user wrote last in the chat, when it is not the request that
    /// started the task: what these calls are for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// The chat it came from: site and title.
    pub chat: ChatLabel,
    /// What tools may run in that chat now. A call above it is refused
    /// whatever is decided here.
    pub access: AccessLevel,
    /// Whether plan mode is on in that chat.
    pub plan: bool,
    /// For each of `calls`, what the approval may offer to remember in the
    /// Auto allow-list (section 6, "Auto allow-list"): nothing for a call
    /// that is not a command, a dangerous command, or a program the AI
    /// could replace.
    pub offers: Vec<galamay_node::allow::Offers>,
    /// For each of `calls`, whether it needs an answer every time, so that
    /// it cannot be allowed for the rest of the task (section 7 item 7).
    pub every_time: Vec<bool>,
    /// For each of `calls`, how many later changes of its batch do not run
    /// because it is denied (section 9, "Batch order"), decided ones and
    /// ones the mode allowed included.
    pub later: Vec<usize>,
    /// The other chat whose question these calls answer (section 13).
    pub asked_by: Option<String>,
}

/// The engine's state, as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineStatus {
    /// The link's port.
    pub port: u16,
    /// Whether the extension has a session open.
    pub connected: bool,
    /// The extension's version, when connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ext_version: Option<String>,
    /// The paired extension's origin, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paired_origin: Option<String>,
    /// What is known of the paired extension: its name, browser, version,
    /// when it paired and when it last connected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pairing: Option<crate::pairing::PairingDetails>,
    /// The kind of browser whose extension was refused a moment ago because
    /// this one is paired.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_browser: Option<crate::events::BrowserFamily>,
    /// Whether a pairing code is active.
    pub pairing_open: bool,
    /// The lock after several wrong codes, while there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pairing_lock: Option<crate::pairlock::PairingLockStatus>,
    /// Tasks that are not ended.
    pub open_tasks: usize,
    /// How this system writes paths, as in `welcome.path_style`.
    pub path_style: PathStyle,
    /// The approval mode in force (section 7, "Approval modes").
    pub mode: ApprovalMode,
    /// The access level of a chat that has none of its own (section 7,
    /// "Access level per chat").
    pub default_access: AccessLevel,
    /// How many chats are in plan mode.
    pub plans_on: usize,
}

/// How to answer an undo.
pub(crate) enum UndoReply {
    Wire(MessageId),
    Api(oneshot::Sender<Result<UndoReport, EngineError>>),
}

pub(crate) enum Api {
    Decide {
        task: String,
        calls: Vec<DecidedCall>,
        allow: bool,
        remember: Remember,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    StopTask {
        task: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    Resume {
        task: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    StopCall {
        task: String,
        call_id: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    Undo {
        task: String,
        step: Option<u32>,
        reply: oneshot::Sender<Result<UndoReport, EngineError>>,
    },
    ScopesChanged {
        instructions: String,
        commands_on: bool,
    },
    SetAttachmentSettings {
        settings: crate::attach::AttachmentSettings,
    },
    /// The language the app's window shows; the extension's pages follow it.
    SetLanguage { language: Option<String> },
    /// The user's saved prompts changed.
    PromptsChanged,
    /// The user's own commands changed: the open chats are told.
    MyCommandsChanged,
    SetSafetySettings {
        settings: crate::safety::SafetySettings,
    },
    /// The user's result sizes for the sites changed.
    SetSiteSettings { settings: SiteSettings },
    /// The access level or plan switch of a chat (`Some`), or the default
    /// level (`None`), changed: calls that wait are looked at again.
    AccessChanged { chat: Option<String> },
    /// The chats with a tab, as the desktop app lists them.
    OpenChats {
        reply: oneshot::Sender<Vec<ChatLabel>>,
    },
    /// The user made a rule from a command waiting for approval ("Always
    /// allow ...").
    AllowAlways {
        task: String,
        call: DecidedCall,
        any_args: bool,
        reply: oneshot::Sender<Result<galamay_node::allow::CommandRule, EngineError>>,
    },
    /// The user removed a rule: what it let go ahead is asked again.
    RulesChanged,
    /// The "Extra tools" switches changed.
    ExtraToolsChanged {
        settings: galamay_protocol::extras::ExtraTools,
    },
    /// The windows the user can choose from for `screen.capture`.
    ListWindows {
        reply: oneshot::Sender<Result<Vec<crate::extras::WindowChoice>, EngineError>>,
    },
    /// The user chose a window for a waiting `screen.capture` call.
    ChooseWindow {
        task: String,
        call_id: String,
        window: u32,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    ProbeChat {
        tab: TabId,
        /// Whether to ask the page adapter for its trace too.
        trace: bool,
        reply: oneshot::Sender<Result<crate::probe::ProbeAnswer, EngineError>>,
    },
    LiveTasks {
        reply: oneshot::Sender<Vec<LiveTask>>,
    },
    TaskCards {
        task: String,
        reply: oneshot::Sender<Result<Vec<Card>, EngineError>>,
    },
    /// The cards of a task and the results as typed into the chat, by card
    /// id (the control server).
    TaskResults {
        task: String,
        reply: oneshot::Sender<Result<TaskResults, EngineError>>,
    },
    /// Every chat tab reported (the control server).
    Chats {
        reply: oneshot::Sender<Vec<ChatInfo>>,
    },
    /// The desktop app's calls about scheduled messages and process updates.
    Auto(AutoRequest),
    /// Type a message into a chat as the user's own (the control server,
    /// and "Tell the AI" in the desktop app).
    Say {
        tab: TabId,
        text: String,
        /// The conversation the tab must still show; `None` for any.
        chat: Option<String>,
        /// Whether the user asked for it in the desktop app.
        by_user: bool,
        reply: oneshot::Sender<Result<SayOutcome, EngineError>>,
    },
    /// Ask a chat's page to press its mode switch (the control server).
    SetPageMode {
        tab: TabId,
        mode: SiteMode,
        /// The user's setting lets it happen in a chat with messages.
        any_chat: bool,
        reply: oneshot::Sender<Result<SiteMode, EngineError>>,
    },
    Approvals {
        reply: oneshot::Sender<Vec<PendingApproval>>,
    },
    Status {
        reply: oneshot::Sender<EngineStatus>,
    },
    TodoLists {
        reply: oneshot::Sender<Vec<crate::todo::TodoList>>,
    },
    WatchList {
        reply: oneshot::Sender<Vec<crate::watch::WatchInfo>>,
    },
    WatchStop {
        id: String,
        reply: oneshot::Sender<Result<(), EngineError>>,
    },
    Mode {
        reply: oneshot::Sender<ApprovalMode>,
    },
    SetMode {
        mode: ApprovalMode,
        reply: oneshot::Sender<Result<ApprovalMode, EngineError>>,
    },
    WouldRun {
        mode: ApprovalMode,
        reply: oneshot::Sender<usize>,
    },
    /// Programs connected to the tool server.
    Program(ProgramRequest),
    CloseAll {
        why: Kill,
        reply: oneshot::Sender<()>,
    },
}

/// Messages to the core from connections and the API.
pub(crate) enum CoreMsg {
    SessionOpened {
        conn: u64,
        tx: mpsc::Sender<Outbound>,
        ext_version: String,
        say_now: bool,
    },
    ConnClosed {
        conn: u64,
    },
    Frame {
        conn: u64,
        env: Envelope<ExtensionMessage>,
    },
    Api(Api),
    Shutdown {
        done: oneshot::Sender<()>,
    },
}

/// Reports from node jobs (unbounded: a job must never wait on the core).
pub(crate) enum JobMsg {
    Planned {
        task: String,
        batch: u64,
        result: Result<Vec<Planned>, String>,
        /// The pictures taken for its `screen.capture` calls, once they are.
        pictures: Option<Pictures>,
    },
    CallStarted {
        task: String,
        batch: u64,
        index: usize,
    },
    CallFinished {
        task: String,
        batch: u64,
        index: usize,
        outcome: Outcome,
    },
    BatchDone {
        task: String,
        batch: u64,
    },
    UndoFinished {
        task: String,
        known: bool,
        result: Result<(UndoReport, Vec<JournalEntry>), NodeError>,
        reply: UndoReply,
    },
    /// A batch's `chat.*` call (section 13).
    Chat(Box<ChatCall>),
    /// A batch's `todo.write` replaced the task's list.
    TodoWritten {
        task: String,
    },
    /// The AI turned plan mode on in this chat.
    PlanEntered {
        chat: String,
    },
    /// A process of this chat started, changed state or ended.
    ProcessesChanged {
        chat: String,
    },
    /// A command ended; its card, if its call has finished, gets the
    /// ending (section 3, `Card`).
    ProcessEnded {
        task: String,
        card_id: String,
    },
    /// A running command's wait or limit changed: its card shows when its
    /// time is up.
    ProcEnds {
        task: String,
        card_id: String,
        ends_at: Option<i64>,
    },
    /// A running server call was sent (with its time limit) or reported
    /// progress.
    CallProgress {
        task: String,
        batch: u64,
        index: usize,
        limit_secs: Option<u64>,
        progress: Option<CardProgress>,
    },
}

#[derive(Debug)]
struct Tab {
    state: AdapterState,
    /// Reported with `chat_ready` on the current session.
    present: bool,
    closed: bool,
    /// When the connection was lost while this tab had an open task.
    lost_since: Option<Duration>,
    /// The conversation shown in the tab (`chat` of `chat_ready`).
    chat: String,
    /// The provider's id and name, and the chat's title, as the extension
    /// last said.
    site: Option<String>,
    site_name: Option<String>,
    title: Option<String>,
    /// Whether the tab is in the background, from `chat_page`.
    hidden: bool,
    /// The site's mode, from `chat_page`.
    mode: Option<SiteMode>,
    /// The chosen model's name, from `chat_page`; the last one the page
    /// showed.
    model: Option<String>,
    last_user_message: Option<String>,
    /// When the user's last message arrived, in milliseconds since 1970.
    last_user_at: Option<i64>,
    /// The last AI reply that ended complete, cut to
    /// [`MAX_CHAT_READ_CHARS`], and when it arrived.
    last_assistant: Option<String>,
    last_assistant_at: Option<i64>,
    /// Whether the site has a way to attach files (`chat_ready.can_attach`;
    /// taken as yes when the extension did not say).
    can_attach: bool,
    open_task: Option<String>,
    touched: Duration,
}

/// Most characters of a chat's last messages that the engine keeps for the
/// control server.
pub(crate) const MAX_CHAT_READ_CHARS: usize = 20_000;
/// Most typed results kept per task for the control server.
const MAX_TYPED_RESULTS: usize = 200;

/// A task's cards and the results as typed into the chat, by card id.
pub(crate) type TaskResults = (Vec<Card>, Vec<(String, String)>);

/// A chat tab as the control server reads it.
#[derive(Debug, Clone)]
pub(crate) struct ChatInfo {
    pub tab: TabId,
    pub chat: String,
    pub site: Option<String>,
    pub site_name: Option<String>,
    pub title: Option<String>,
    pub state: AdapterState,
    pub present: bool,
    /// The tab is in the background (`chat_page`).
    pub hidden: bool,
    /// The site's mode (`chat_page`).
    pub mode: Option<SiteMode>,
    /// The chosen model's name (`chat_page`).
    pub model: Option<String>,
    /// The task that is live in this tab.
    pub task: Option<String>,
    pub last_user: Option<(String, i64)>,
    pub last_assistant: Option<(String, i64)>,
}

/// What a `say` came to once the page answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SayOutcome {
    /// The page saw the message sent.
    Sent,
    /// The page took the message but could not show it yet, because the tab
    /// is in the background. It is in the chat; it is not sent again.
    TabHidden,
}

/// A chat tab as the desktop app reads it: no message text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatView {
    /// The browser tab.
    pub tab: TabId,
    /// The chat: site and title.
    pub chat: ChatLabel,
    /// The page's state, as the chip words it.
    pub state: AdapterState,
    /// Whether the tab is reported on the extension's session now.
    pub present: bool,
    /// Whether the tab is in the background.
    pub hidden: bool,
    /// The site's mode (Gemini: `chat` or `task`), when it has modes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<SiteMode>,
    /// Whether a task is open in this chat.
    pub task_live: bool,
}

impl From<ChatInfo> for ChatView {
    fn from(c: ChatInfo) -> Self {
        ChatView {
            tab: c.tab,
            chat: ChatLabel {
                chat: c.chat,
                site: c.site,
                site_name: c.site_name,
                title: c.title,
                model: c.model,
            },
            state: c.state,
            present: c.present,
            hidden: c.hidden,
            mode: c.mode,
            task_live: c.task.is_some(),
        }
    }
}

impl Tab {
    fn new(state: AdapterState, chat: String, now: Duration) -> Self {
        Self {
            state,
            chat,
            site: None,
            site_name: None,
            title: None,
            present: false,
            closed: false,
            lost_since: None,
            hidden: false,
            mode: None,
            model: None,
            last_user_message: None,
            last_user_at: None,
            last_assistant: None,
            last_assistant_at: None,
            can_attach: true,
            open_task: None,
            touched: now,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Waiting for the AI's next reply.
    Idle,
    /// The node is planning the batch.
    Planning,
    /// Waiting for decisions.
    Approving,
    /// The batch is running.
    Running,
    /// A `send_text` waits for its `delivery`.
    Delivering,
}

#[derive(Debug)]
struct BatchCall {
    call: Call,
    card_id: String,
    plan: Option<Planned>,
    preview: Option<CallPreview>,
    /// The engine refuses to run it (its preview could not be shown).
    refused: Option<String>,
    offered: bool,
    decision: Option<(bool, Remember)>,
    /// The approval mode that made the decision, when the user did not; a
    /// lowering takes it back while the batch has not started running.
    by_mode: Option<ApprovalMode>,
    /// The rule of the Auto allow-list that let a command go ahead, as its
    /// id and its words; only with `by_mode` Auto.
    by_rule: Option<(String, String)>,
    outcome: Option<Outcome>,
    /// The user stopped this call only (`stop_call`).
    call_stop: Arc<AtomicBool>,
}

/// Whether an approval of this call can only be for this once: it does not
/// create something, moves a whole folder, or asks every time.
fn every_time(c: &BatchCall) -> bool {
    c.preview.as_ref().is_some_and(|p| p.risk != Risk::Write)
        || c.plan
            .as_ref()
            .is_some_and(|p| p.moves_folder || p.always_asks)
}

/// How many changes after `calls[at]` do not run because it is denied. After
/// a change that does not run, the changes after it are skipped whatever is
/// answered, so none is counted past one that is blocked or denied already,
/// and none at all behind one.
fn later_changes(calls: &[BatchCall], at: usize) -> usize {
    let changes = |c: &BatchCall| !reads_only(&c.call.tool);
    let stops = |c: &BatchCall| {
        changes(c) && (c.refused.is_some() || matches!(c.decision, Some((false, _))))
    };
    let (before, rest) = calls.split_at(at);
    let Some((denied, after)) = rest.split_first() else {
        return 0;
    };
    if !changes(denied) || before.iter().any(stops) {
        return 0;
    }
    after
        .iter()
        .take_while(|c| !stops(c))
        .filter(|c| changes(c))
        .count()
}

#[derive(Debug)]
struct Batch {
    no: u64,
    calls: Vec<BatchCall>,
    user_spoke: bool,
    /// The user sent a message in the chat while the calls ran: the results
    /// say they belong to the calls made before it.
    user_spoke_running: bool,
    stop: Arc<AtomicBool>,
}

#[derive(Debug)]
struct PendingSend {
    seq: u64,
    /// Not sent again before this time, after the chat was not free.
    retry_at: Option<Duration>,
    text: String,
    /// Files sent with the text (section 3, "Attachments").
    attachments: Vec<galamay_protocol::wire::Attachment>,
    /// What to send instead, once, when the site cannot take the files: the
    /// same results in full as text. Set only when long results were
    /// turned into files.
    inline: Option<(String, Vec<galamay_protocol::wire::Attachment>)>,
    /// Ids of every attempt, for matching `delivery`.
    ids: Vec<String>,
    /// The id of the latest attempt; failures of older attempts do not
    /// count.
    latest: Option<String>,
    /// When the latest attempt went out; `None` while held.
    sent_at: Option<Duration>,
    failures: u32,
}

#[derive(Debug)]
struct Task {
    id: String,
    tab: TabId,
    goal: String,
    /// The chat it came from, with the title as last known.
    chat: ChatLabel,
    /// Calls of a reply that came while a step was in progress: they run
    /// as the next step, never alongside (section 9, "The user speaks").
    queued: Option<Vec<Call>>,
    /// Sentences for the AI, put at the end of the next message Galamay
    /// types.
    notes: Vec<String>,
    /// Results held back while queued calls run, typed with theirs.
    carry: Option<(String, Vec<galamay_protocol::wire::Attachment>)>,
    /// The user spoke after the latest results were queued for typing, so
    /// the AI's next reply is not taken as proof they arrived.
    spoke_since_send: bool,
    /// What Galamay is doing for it, as last reported.
    activity: Option<Activity>,
    /// Results that could not be typed when the task paused, with nothing
    /// sent: Continue types them again.
    held: Option<(String, Vec<galamay_protocol::wire::Attachment>)>,
    state: TaskState,
    reason: Option<String>,
    phase: Phase,
    batch: Option<Batch>,
    next_batch: u64,
    /// Steps toward the limit; reset on resume.
    steps: u32,
    /// Steps ever, for card ids.
    step_no: u32,
    format_errors: u32,
    seq: u64,
    send: Option<PendingSend>,
    pause_after_send: Option<String>,
    cards: Vec<Card>,
    /// Journal step to card id.
    step_cards: HashMap<u32, String>,
    /// What each finished call's result looked like as typed into the chat,
    /// by card id (for the control server), the newest last.
    typed: Vec<(String, String)>,
}

impl Task {
    fn ended(&self) -> bool {
        matches!(
            self.state,
            TaskState::Done | TaskState::Stopped | TaskState::Failed
        )
    }

    fn card_mut(&mut self, id: &str) -> Option<&mut Card> {
        self.cards.iter_mut().find(|c| c.id == id)
    }
}

struct Session {
    conn: u64,
    tx: mpsc::Sender<Outbound>,
    ext_version: String,
    /// The extension types a `say` with `now` at once or not at all; one
    /// that does not gets no message Galamay sends by itself.
    say_now: bool,
}

/// Who a `say` of the control server is from, in the log.
const BY_CONTROL: &str = "a control client";
const STEP_LIMIT_REASON: &str = "The task reached 40 steps. Send a message in the chat to let it go on; the count starts again.";
const FORMAT_LIMIT_REASON: &str = "The AI sent two replies in a row that Galamay could not read (malformed tool calls, or replies too large). Send a message in the chat to let it go on.";
/// Why a task ended by the user's own act.
const STOPPED_REASON: &str =
    "Stopped by the user. Nothing runs in this chat until the user sends a message there.";
const UNDONE_REASON: &str = "Stopped, because the user asked to undo it. Nothing runs in this chat until the user sends a message there.";
const PAGE_LEFT_REASON: &str = "The page reloaded or closed while Galamay was typing, so its message may or may not be in the chat. Check the chat, then send a message to let the task go on.";
const ATTACHMENT_REASON: &str = "The chat site turned Galamay's message into an attached file instead of text, so Galamay removed it and nothing was sent; the AI has not seen it. Send a message in the chat to let the task go on.";
const CHAT_CHANGED_REASON: &str = "The tab showed another chat before Galamay's message was sent, so nothing was sent; the AI has not seen it. Go back to the chat and send a message there to let the task go on.";
const NOT_RECORDED_REASON: &str = "The Galamay extension could not record its message before typing it, so nothing was typed into the chat; the AI has not seen it. Send a message in the chat to let the task go on.";
const NOT_INSERTED_REASON: &str = "Galamay could not put its message into the chat's message box as text, so nothing was sent; the AI has not seen it. Send a message in the chat to let the task go on.";
/// The first line of results whose calls ran while the user sent a message.
pub const BEFORE_USER_LINE: &str = "Results of the calls you made before the user's last message:";
/// The line after results held back while the AI's later calls ran.
const QUEUED_LINE: &str =
    "The calls of your later reply, sent while these ran, ran next. Their results follow.";
/// The `delivery` error that says the chat was not free; never counted.
pub const CHAT_BUSY: &str = "chat_busy";
/// How every `delivery` error over files ends (section 9, "Delivery").
const ATTACH_FAILED_END: &str = " Nothing was attached or sent.";
/// After this many tries over the same files the results go without them.
const ATTACH_TRIES: u32 = 2;
/// Most files the AI may have attached to one message (`fs.attach` and
/// images it reads), whatever the user's other settings.
const AI_FILES_PER_MESSAGE: usize = 4;
/// A result with a longer body than this goes as a file when the user turned
/// "long results as a file" on.
const LONG_RESULT_CHARS: usize = 3_000;
/// Failed deliveries (other than `chat_busy`) before the task pauses.
const MAX_SEND_FAILURES: u32 = 6;
const NEW_CHAT_REASON: &str = "A new conversation started in this chat tab.";
const TAB_LOST_REASON: &str = "The chat tab did not come back within 10 minutes after the connection to the extension was lost.";

pub(crate) struct Core {
    shared: Arc<Shared>,
    node: Arc<Node>,
    gate: Arc<Mutex<()>>,
    rx: mpsc::Receiver<CoreMsg>,
    job_tx: mpsc::UnboundedSender<JobMsg>,
    job_rx: mpsc::UnboundedReceiver<JobMsg>,
    jobs: JoinSet<()>,
    tick: Duration,
    session: Option<Session>,
    tabs: HashMap<TabId, Tab>,
    tasks: HashMap<String, Task>,
    /// The programs connected to the tool server, by session.
    programs: BTreeMap<String, programs::Program>,
    /// The tab number of the last program; they count down from zero.
    last_program_tab: TabId,
    /// What holds for all connected programs together.
    program_limits: programs::Limits,
    ended: VecDeque<String>,
    send_ids: HashMap<String, String>,
    instructions: String,
    /// Section 4, "Running a call at most once": every reply handled and
    /// every call accepted, kept on disk across restarts.
    calls: CallStore,
    /// The approval mode in force (section 7, "Approval modes").
    mode: ApprovalMode,
    /// Where the mode is kept across a restart.
    modes: ModeStore,
    /// The AI's processes (section 6, "Commands").
    procs: Procs,
    /// Whether commands are on for some granted folder.
    commands_on: bool,
    /// When process logs were last swept.
    last_sweep: std::time::Instant,
    mcp: crate::mcp::Mcp,
    attach: crate::attach::AttachStore,
    attach_settings: crate::attach::AttachmentSettings,
    /// The language the app's window shows, for the extension's pages only.
    language: Option<String>,
    prompts: crate::prompts::Prompts,
    /// The user's own commands.
    my_commands: crate::mycommands::MyCommands,
    /// The user's hooks.
    hooks: Arc<crate::hooks::HookRunner>,
    safety: crate::safety::SafetySettings,
    todos: crate::todo::Todos,
    /// The access level and plan switch of each chat.
    chats: ChatControls,
    /// The size of a result for each site.
    sites: SiteSettings,
    /// The user's Auto allow-list (section 6, "Auto allow-list").
    rules: crate::rules::CommandRules,
    /// The AI's watches on files and folders.
    watches: crate::watch::Watches,
    /// When the watches last looked.
    last_watch_poll: std::time::Instant,
    /// The extra tools the engine runs, and what is held for their
    /// approvals.
    extras: crate::extras::ExtraState,
    /// Probes sent and not yet answered, by the id of the `probe`.
    probes: HashMap<String, PendingProbe>,
    /// `say` messages sent and not yet answered, by the id of the `say`.
    says: HashMap<String, PendingSay>,
    /// `set_page_mode` messages sent and not yet answered, by id.
    mode_asks: HashMap<String, PendingMode>,
    /// The messages Galamay sends by itself (section 12).
    auto: Auto,
    /// The work handed from one chat to another (section 13).
    helpers: Helpers,
}

/// A `say` waiting for its `delivery`.
struct PendingSay {
    tab: TabId,
    /// Who sent it, for the log.
    who: &'static str,
    /// What a control client's message left in the record.
    typed: Option<automatic::Typed>,
    sent: Duration,
    reply: oneshot::Sender<Result<SayOutcome, EngineError>>,
}

/// A `set_page_mode` waiting for its `page_mode_result`.
struct PendingMode {
    tab: TabId,
    mode: SiteMode,
    sent: Duration,
    reply: oneshot::Sender<Result<SiteMode, EngineError>>,
}

/// A `probe` waiting for its `probe_result`.
struct PendingProbe {
    tab: TabId,
    sent: Duration,
    /// Whether the caller asked for the trace.
    trace: bool,
    reply: oneshot::Sender<Result<crate::probe::ProbeAnswer, EngineError>>,
}

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        shared: Arc<Shared>,
        node: Arc<Node>,
        rx: mpsc::Receiver<CoreMsg>,
        tick: Duration,
        instructions: String,
        calls: CallStore,
        (modes, mode): (ModeStore, ApprovalMode),
        (procs, commands_on): (Procs, bool),
        (mcp, attach, (attach_settings, safety), todos): (
            crate::mcp::Mcp,
            crate::attach::AttachStore,
            (
                crate::attach::AttachmentSettings,
                crate::safety::SafetySettings,
            ),
            crate::todo::Todos,
        ),
    ) -> Self {
        let (job_tx, job_rx) = mpsc::unbounded_channel();
        procs.set_job_tx(job_tx.clone());
        let watches = crate::watch::Watches::new(node.clone());
        Self {
            shared,
            node,
            gate: Arc::new(Mutex::new(())),
            rx,
            job_tx,
            job_rx,
            jobs: JoinSet::new(),
            tick,
            session: None,
            tabs: HashMap::new(),
            tasks: HashMap::new(),
            programs: BTreeMap::new(),
            last_program_tab: 0,
            program_limits: programs::Limits::default(),
            ended: VecDeque::new(),
            send_ids: HashMap::new(),
            instructions,
            calls,
            mode,
            modes,
            procs,
            commands_on,
            last_sweep: std::time::Instant::now(),
            mcp,
            attach,
            attach_settings,
            language: None,
            prompts: crate::prompts::Prompts::none(&crate::prompts::PROMPTS),
            my_commands: crate::mycommands::MyCommands::none(&crate::mycommands::COMMANDS),
            hooks: Arc::new(crate::hooks::HookRunner::none()),
            safety,
            todos,
            chats: ChatControls::in_memory(),
            sites: SiteSettings::default(),
            rules: crate::rules::CommandRules::empty(),
            watches,
            last_watch_poll: std::time::Instant::now(),
            extras: crate::extras::ExtraState::new(crate::extras::ExtraBackends::unavailable()),
            probes: HashMap::new(),
            says: HashMap::new(),
            mode_asks: HashMap::new(),
            auto: Auto::default(),
            helpers: Helpers::default(),
        }
    }

    /// Gives the core the user's per-chat access levels and per-site result
    /// sizes (the engine keeps both and changes them on the user's word).
    pub(crate) fn with_controls(mut self, chats: ChatControls, sites: SiteSettings) -> Self {
        self.chats = chats;
        self.sites = sites;
        self
    }

    /// What is kept for the messages Galamay sends by itself.
    pub(crate) fn with_automatic(mut self, auto: Auto) -> Self {
        self.auto = auto;
        self
    }

    /// The user's hooks.
    pub(crate) fn with_hooks(mut self, hooks: Arc<crate::hooks::HookRunner>) -> Self {
        self.hooks = hooks;
        self
    }

    /// The user's own commands.
    pub(crate) fn with_my_commands(mut self, list: crate::mycommands::MyCommands) -> Self {
        self.my_commands = list;
        self
    }

    /// The user's saved prompts.
    pub(crate) fn with_prompts(mut self, prompts: crate::prompts::Prompts) -> Self {
        self.prompts = prompts;
        self
    }

    pub(crate) fn with_rules(mut self, rules: crate::rules::CommandRules) -> Self {
        self.rules = rules;
        self
    }

    /// Gives the engine its extra tools' backends.
    pub(crate) fn with_extras(mut self, extras: crate::extras::ExtraState) -> Self {
        self.extras = extras;
        self
    }

    pub(crate) async fn run(mut self) {
        self.explain_missed_in_bypass();
        let mut interval = tokio::time::interval(self.tick.max(Duration::from_millis(1)));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let done = loop {
            tokio::select! {
                msg = self.rx.recv() => match msg {
                    None => break None,
                    Some(CoreMsg::Shutdown { done }) => break Some(done),
                    Some(m) => {
                        self.handle(m);
                        self.report_activities();
                    }
                },
                Some(job) = self.job_rx.recv() => self.on_job(job),
                _ = interval.tick() => {
                    self.housekeeping();
                    self.report_activities();
                }
            }
        };
        // The AI's processes stop, or are left running as the setting says,
        // before the batches waiting on them are stopped.
        self.watches.stop_all();
        let procs = self.procs.clone();
        let _ = tokio::task::spawn_blocking(move || procs.shutdown()).await;
        // Let running batches stop between calls, and wait for every node
        // job, so the node is free when the engine reports it has stopped.
        for t in self.tasks.values() {
            if let Some(b) = &t.batch {
                b.stop.store(true, Ordering::SeqCst);
            }
        }
        while self.jobs.join_next().await.is_some() {}
        // An orderly stop: open tasks are recorded as stopped (section 9,
        // "Engine restart").
        self.shared.task_store().close_open();
        if let Some(done) = done {
            let _ = done.send(());
        }
    }

    fn now(&self) -> Duration {
        self.shared.now()
    }

    // ------------------------------------------------------------------
    // Sending

    /// Sends a message to the open session. Returns its id, or `None` when
    /// no session is open or the message could not be queued.
    fn send(&mut self, message: EngineMessage) -> Option<String> {
        self.session.as_ref()?;
        let (id, text) = self.encode(message)?;
        self.push(Outbound::Text(text)).then_some(id)
    }

    /// Gives a message its id and encodes it. `None` for a frame over the
    /// limit, which section 3, "Frame size", rules out.
    fn encode(&self, message: EngineMessage) -> Option<(String, String)> {
        // Nothing of a program's chat ever goes to the extension.
        if tab_of(&message).is_some_and(|tab| tab < 0) {
            return None;
        }
        let kind = message.type_name();
        self.shared.msg_id().and_then(|id| {
            match frames::encode_checked(Envelope::new(id.clone(), message)) {
                Ok(text) => Some((id.as_str().to_owned(), text)),
                Err(len) => {
                    self.shared.emit(EngineEvent::Warning {
                        message: frames::too_large_warning(kind, len),
                    });
                    None
                }
            }
        })
    }

    /// Queues frames for the open session. A session whose queue is full
    /// does not read: it is dropped, and the extension reconnects.
    fn push(&mut self, out: Outbound) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        if session.tx.try_send(out).is_err() {
            let conn = session.conn;
            self.shared.conns().kill(conn, KILL_SLOW);
            self.on_session_lost();
            return false;
        }
        true
    }

    fn reply_error(&mut self, re: &MessageId, code: ErrorCode, message: impl Into<String>) {
        self.shared.note_refused(code);
        let _ = self.send(EngineMessage::Error {
            re: Some(re.clone()),
            code,
            message: message.into(),
            cause: None,
        });
    }

    fn send_cards(&mut self, task_id: &str, ids: &[String]) {
        let Some(task) = self.tasks.get(task_id) else {
            return;
        };
        let tab = task.tab;
        let cards: Vec<Card> = ids
            .iter()
            .filter_map(|id| task.cards.iter().find(|c| &c.id == id).cloned())
            .collect();
        if cards.is_empty() {
            return;
        }
        self.shared.emit(EngineEvent::Cards {
            task: task_id.to_owned(),
            tab,
            cards: cards.clone(),
        });
        for message in frames::card_messages(tab, task_id, &cards) {
            let _ = self.send(message);
        }
    }

    fn set_state(&mut self, task_id: &str, state: TaskState, reason: Option<String>) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let was = task.state;
        if was == state && task.reason == reason {
            return;
        }
        task.state = state;
        task.reason = reason.clone();
        let (tab, goal, chat) = (task.tab, task.goal.clone(), task.chat.clone());
        self.record_task(task_id, tab, &goal, state, reason.as_deref(), Some(&chat));
        let name = crate::control::snake(&state);
        let (kind, text) = match (state, reason.as_deref()) {
            (TaskState::Paused, Some(r)) => {
                ("pause", format!("task {task_id} on tab {tab} paused: {r}"))
            }
            (_, Some(r)) => (
                "task",
                format!("task {task_id} on tab {tab} is now {name}: {r}"),
            ),
            (_, None) => ("task", format!("task {task_id} on tab {tab} is now {name}")),
        };
        self.shared.note(kind, Some(task_id), Some(tab), &text);
        if was == TaskState::WaitingApproval && state != TaskState::WaitingApproval {
            self.shared.emit(EngineEvent::ApprovalClosed {
                task: task_id.to_owned(),
            });
        }
        self.shared.emit(EngineEvent::Task {
            task: task_id.to_owned(),
            tab,
            state,
            reason: reason.clone(),
            goal,
            chat,
        });
        let activity = self.tasks.get(task_id).map(|t| self.activity_of(t));
        self.tasks
            .get_mut(task_id)
            .into_iter()
            .for_each(|t| t.activity.clone_from(&activity));
        let _ = self.send(EngineMessage::TaskState {
            tab,
            task: task_id.to_owned(),
            state,
            by_user: is_users_stop(reason.as_deref()),
            reason,
            activity,
            todo: None,
        });
    }

    /// Writes a task's goal and state to the task record (section 9,
    /// "Engine restart").
    fn record_task(
        &self,
        task_id: &str,
        tab: TabId,
        goal: &str,
        state: TaskState,
        reason: Option<&str>,
        chat: Option<&ChatLabel>,
    ) {
        let warning = self
            .shared
            .task_store()
            .record(task_id, tab, goal, state, reason, chat);
        if let Some(message) = warning {
            self.shared.emit(EngineEvent::Warning { message });
        }
    }

    fn undecided_previews(task: &Task) -> Vec<CallPreview> {
        task.batch
            .as_ref()
            .map(|b| {
                b.calls
                    .iter()
                    .filter(|c| c.offered && c.decision.is_none())
                    .filter_map(|c| c.preview.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// For each of [`Self::undecided_previews`], whether it needs an answer
    /// every time and how many later changes a denial of it holds back.
    fn undecided_facts(task: &Task) -> (Vec<bool>, Vec<usize>) {
        task.batch
            .as_ref()
            .map(|b| {
                b.calls
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.offered && c.decision.is_none() && c.preview.is_some())
                    .map(|(at, c)| (every_time(c), later_changes(&b.calls, at)))
                    .unzip()
            })
            .unwrap_or_default()
    }

    /// What each of [`Self::undecided_previews`] may offer to remember.
    fn undecided_offers(task: &Task) -> Vec<galamay_node::allow::Offers> {
        task.batch
            .as_ref()
            .map(|b| {
                b.calls
                    .iter()
                    .filter(|c| c.offered && c.decision.is_none() && c.preview.is_some())
                    .map(|c| {
                        c.plan
                            .as_ref()
                            .and_then(|p| p.run.as_ref())
                            .map(galamay_node::allow::offers)
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Makes a rule of the Auto allow-list from a command waiting for the
    /// user's answer, for the user's own click. The call must be waiting
    /// with the preview the user saw (the token), and the rule is made from
    /// what the plan found, never from text the AI wrote. The call itself is
    /// decided apart, by the user's `decide`.
    fn allow_always(
        &mut self,
        task_id: &str,
        call: &DecidedCall,
        any_args: bool,
    ) -> Result<galamay_node::allow::CommandRule, EngineError> {
        let Some(task) = self.tasks.get(task_id) else {
            return Err(EngineError::UnknownTask(quoted(task_id, 64)));
        };
        let waiting = task
            .batch
            .as_ref()
            .and_then(|b| {
                b.calls.iter().find(|c| {
                    c.call.id.as_str() == call.call_id
                        && c.offered
                        && c.decision.is_none()
                        && c.refused.is_none()
                })
            })
            .ok_or_else(|| {
                EngineError::Refused(
                    "That command is not waiting for an answer any more, so no rule was made."
                        .into(),
                )
            })?;
        if waiting.preview.as_ref().map(|p| p.preview) != Some(call.preview) {
            return Err(EngineError::Refused(
                "That command changed after you saw it, so no rule was made.".into(),
            ));
        }
        let facts = waiting
            .plan
            .as_ref()
            .and_then(|p| p.run.as_ref())
            .ok_or_else(|| EngineError::Refused("That call is not a command.".into()))?;
        let scope = if any_args {
            galamay_node::allow::RuleScope::Any
        } else {
            galamay_node::allow::RuleScope::Exact
        };
        let draft = galamay_node::allow::draft_from(facts, scope).map_err(EngineError::Refused)?;
        let rule = self
            .rules
            .add(&draft, crate::engine::now_secs())
            .map_err(EngineError::Refused)?;
        self.shared.note(
            "approval",
            Some(task_id),
            Some(task.tab),
            &format!("rule {} added to the Auto allow-list by the user", rule.id),
        );
        Ok(rule)
    }

    fn send_approval(&mut self, task_id: &str) {
        let Some(task) = self.tasks.get(task_id) else {
            return;
        };
        let calls = Self::undecided_previews(task);
        if calls.is_empty() {
            return;
        }
        let tab = task.tab;
        let ceiling = self.ceiling_of_tab(tab);
        self.shared.note(
            "approval",
            Some(task_id),
            Some(tab),
            &format!(
                "approval asked for {} call{} of task {task_id}",
                calls.len(),
                if calls.len() == 1 { "" } else { "s" }
            ),
        );
        self.shared.emit(EngineEvent::ApprovalPending {
            task: task_id.to_owned(),
            tab,
            calls: calls.clone(),
            chat: task.chat.clone(),
            access: ceiling.access,
            plan: ceiling.plan,
        });
        // One message, or numbered parts sent one right after another when
        // the calls do not fit one frame (section 3, "Frame size").
        // What only the desktop app may see (a clipboard's text, a picture
        // of the screen) never goes to the extension.
        let for_extension: Vec<CallPreview> = calls
            .iter()
            .map(|c| CallPreview {
                extra: None,
                ..c.clone()
            })
            .collect();
        for message in
            frames::approval_messages_for(tab, task_id, &for_extension, Some(ceiling.access))
        {
            if self.send(message).is_none() {
                break;
            }
        }
    }

    // ------------------------------------------------------------------
    // Delivery of text into the chat

    fn queue_send(&mut self, task_id: &str, text: String) {
        self.queue_send_with(task_id, text, Vec::new());
    }

    fn queue_send_with(
        &mut self,
        task_id: &str,
        text: String,
        attachments: Vec<galamay_protocol::wire::Attachment>,
    ) {
        self.queue_send_full(task_id, text, attachments, None);
    }

    fn queue_send_full(
        &mut self,
        task_id: &str,
        text: String,
        attachments: Vec<galamay_protocol::wire::Attachment>,
        mut inline: Option<(String, Vec<galamay_protocol::wire::Attachment>)>,
    ) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let (mut text, mut attachments) = (text, attachments);
        if let Some((before, mut files)) = task.carry.take() {
            text = format!("{before}\n\n{text}");
            files.append(&mut attachments);
            attachments = files;
            // The text of the earlier results is not kept in full.
            inline = None;
        }
        if !task.notes.is_empty() {
            text = format!("{text}\n\n{}", task.notes.join("\n"));
            task.notes.clear();
        }
        task.spoke_since_send = false;
        task.seq += 1;
        task.send = Some(PendingSend {
            seq: task.seq,
            retry_at: None,
            text,
            attachments,
            inline,
            ids: Vec::new(),
            latest: None,
            sent_at: None,
            failures: 0,
        });
        task.phase = Phase::Delivering;
        self.flush_send(task_id);
    }

    /// Sends a held `send_text` if the tab can take it now: a session is
    /// open, the tab was reported on it, and its adapter is `ready` or
    /// `busy` (section 9, "Adapter state").
    fn flush_send(&mut self, task_id: &str) {
        let Some(task) = self.tasks.get(task_id) else {
            return;
        };
        let Some(send) = &task.send else {
            return;
        };
        if send.sent_at.is_some() || self.session.is_none() {
            return;
        }
        if send.retry_at.is_some_and(|at| self.now() < at) {
            return;
        }
        let tab_ok = self.tabs.get(&task.tab).is_some_and(|t| {
            t.present && matches!(t.state, AdapterState::Ready | AdapterState::Busy)
        });
        if !tab_ok {
            return;
        }
        let msg = EngineMessage::SendText {
            tab: task.tab,
            task: task_id.to_owned(),
            seq: send.seq,
            text: send.text.clone(),
            attachments: send.attachments.clone(),
            chat: Some(task.chat.chat.clone()).filter(|c| !c.is_empty()),
        };
        let Some(id) = self.send(msg) else {
            return;
        };
        let now = self.now();
        self.tasks
            .get_mut(task_id)
            .and_then(|t| t.send.as_mut())
            .into_iter()
            .for_each(|send| {
                send.ids.push(id.clone());
                send.latest = Some(id.clone());
                send.sent_at = Some(now);
                self.send_ids.insert(id.clone(), task_id.to_owned());
            });
    }

    fn drop_send(&mut self, task_id: &str) {
        if let Some(send) = self.tasks.get_mut(task_id).and_then(|t| t.send.take()) {
            for id in send.ids {
                self.send_ids.remove(&id);
            }
        }
    }

    /// The pending text reached the chat.
    fn send_delivered(&mut self, task_id: &str) {
        self.drop_send(task_id);
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        if task.ended() {
            return;
        }
        task.phase = Phase::Idle;
        if let Some(reason) = task.pause_after_send.take() {
            self.pause(task_id, reason);
            return;
        }
        self.start_queued(task_id);
    }

    /// The latest attempt failed (`ok: false` or no answer in time).
    fn send_failed(&mut self, task_id: &str, error: &str) {
        let now = self.now();
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(send) = task.send.as_mut() else {
            return;
        };
        // The site could not take the files that stood for long results:
        // the same results go as text instead, once.
        if error.ends_with(ATTACH_FAILED_END) {
            if let Some((text, files)) = send.inline.take() {
                send.text = text;
                send.attachments = files;
                send.sent_at = None;
                send.latest = None;
                send.retry_at = None;
                self.flush_send(task_id);
                return;
            }
        }
        // Final errors: sending the same text again would not help (section
        // 9, "Delivery").
        let final_reason = match error {
            PAGE_LEFT_DURING_SEND => Some(PAGE_LEFT_REASON),
            PASTED_AS_ATTACHMENT => Some(ATTACHMENT_REASON),
            CHAT_CHANGED => Some(CHAT_CHANGED_REASON),
            _ => None,
        };
        if let Some(reason) = final_reason {
            // Nothing was sent when the site took the text as a file, or when
            // the chat changed first, so Continue can type it again; after a
            // page left mid-send it may have been, so it is not kept.
            if error != PAGE_LEFT_DURING_SEND {
                task.held = Some((send.text.clone(), send.attachments.clone()));
            }
            self.drop_send(task_id);
            self.pause(task_id, reason.to_owned());
            return;
        }
        // The chat was not free (the AI still writing): never counted, sent
        // again once it is (section 9, "Delivery").
        if error == CHAT_BUSY {
            send.sent_at = None;
            send.latest = None;
            send.retry_at = Some(now + Duration::from_secs(2));
            return;
        }
        send.failures += 1;
        // The site takes none of the files the AI asked for: the results go
        // without them, and say so, instead of ending the task.
        if error.ends_with(ATTACH_FAILED_END)
            && send.failures >= ATTACH_TRIES
            && !send.attachments.is_empty()
        {
            let files = std::mem::take(&mut send.attachments);
            send.text = without_files(&send.text, &files);
            send.failures = 0;
            send.sent_at = None;
            send.latest = None;
            send.retry_at = None;
            self.flush_send(task_id);
            return;
        }
        if send.failures >= MAX_SEND_FAILURES {
            task.held = Some((send.text.clone(), send.attachments.clone()));
            self.drop_send(task_id);
            let reason = match error {
                NOT_RECORDED => NOT_RECORDED_REASON.to_owned(),
                NOT_INSERTED => NOT_INSERTED_REASON.to_owned(),
                // The extension's words, shown as section 7 item 11 says.
                other => format!(
                    "Galamay could not type its message into the chat ({}). Check the chat, then send a message to let the task go on.",
                    quoted(other, 200)
                ),
            };
            self.pause(task_id, reason);
            return;
        }
        // Send the same text once more, with the same seq, a little later
        // each time.
        send.sent_at = None;
        send.latest = None;
        // The first time at once, then a little later each time.
        let wait = (5 * u64::from(send.failures - 1)).min(30);
        send.retry_at = (wait > 0).then(|| now + Duration::from_secs(wait));
        self.flush_send(task_id);
    }

    fn on_delivery(&mut self, re: &MessageId, ok: bool, error: Option<String>) {
        if let Some(say) = self.says.remove(re.as_str()) {
            self.page_answered(re.as_str(), ok, error.as_deref());
            if let Some(typed) = &say.typed {
                self.answered_for_another(typed, error.as_deref());
            }
            self.say_answered(say, ok, error);
            return;
        }
        let Some(task_id) = self.send_ids.get(re.as_str()).cloned() else {
            return; // late or unknown: nothing waits for it
        };
        if let Some(task) = self.tasks.get(&task_id) {
            let attempt = task
                .send
                .as_ref()
                .and_then(|s| s.ids.iter().position(|i| i == re.as_str()))
                .map_or(0, |p| p + 1);
            let text = if ok {
                format!("delivery {attempt} to tab {} succeeded", task.tab)
            } else {
                format!(
                    "delivery {attempt} to tab {} failed: {}",
                    task.tab,
                    quoted(error.as_deref().unwrap_or("no reason given"), 120)
                )
            };
            self.shared
                .note("delivery", Some(&task_id), Some(task.tab), &text);
        }
        let latest = self
            .tasks
            .get(&task_id)
            .and_then(|t| t.send.as_ref())
            .and_then(|s| s.latest.clone());
        if ok {
            self.send_delivered(&task_id);
        } else if latest.as_deref() == Some(re.as_str()) {
            let error = error.unwrap_or_else(|| "no reason given".to_owned());
            self.send_failed(&task_id, &error);
        }
    }

    // ------------------------------------------------------------------
    // Task lifecycle

    fn pause(&mut self, task_id: &str, reason: String) {
        self.question_task_over(task_id, "was paused");
        self.drop_send(task_id);
        if let Some(task) = self.tasks.get_mut(task_id) {
            if task.ended() {
                return;
            }
            task.phase = Phase::Idle;
            task.pause_after_send = None;
        }
        self.set_state(task_id, TaskState::Paused, Some(reason));
    }

    /// Marks every call of the batch that has no outcome as not run.
    fn mark_not_run(&mut self, task_id: &str, status: CardStatus, why: &str) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(batch) = task.batch.as_ref() else {
            return;
        };
        let ids: Vec<String> = batch
            .calls
            .iter()
            .filter(|c| c.outcome.is_none())
            .map(|c| c.card_id.clone())
            .collect();
        for id in &ids {
            if let Some(card) = task.card_mut(id) {
                if card.status != CardStatus::Blocked {
                    card.status = status;
                    card.detail = mapping::text_detail(DetailKind::Text, why);
                }
            }
        }
        self.send_cards(task_id, &ids);
    }

    fn end_task(&mut self, task_id: &str, state: TaskState, reason: Option<String>) {
        let Some((phase, tab, chat)) = self
            .tasks
            .get(task_id)
            .filter(|t| !t.ended())
            .map(|t| (t.phase, t.tab, t.chat.chat.clone()))
        else {
            return;
        };
        let how = match state {
            TaskState::Stopped => "was stopped",
            TaskState::Failed => "failed",
            _ => "ended",
        };
        // It ends questions only: the task and its batch stay as they are.
        self.question_task_over(task_id, how);
        self.tasks
            .get(task_id)
            .and_then(|t| t.batch.as_ref())
            .into_iter()
            .for_each(|b| b.stop.store(true, Ordering::SeqCst));
        match phase {
            Phase::Planning | Phase::Approving => {
                self.mark_not_run(
                    task_id,
                    CardStatus::Failed,
                    "Not run, because the task ended.",
                );
                self.tasks
                    .get_mut(task_id)
                    .into_iter()
                    .for_each(|t| t.batch = None);
            }
            // A running call finishes; the batch's end marks the rest.
            Phase::Running => {}
            Phase::Idle | Phase::Delivering => {}
        }
        self.watches.stop_task(task_id);
        self.drop_send(task_id);
        if phase != Phase::Running {
            self.extras.forget_task(task_id);
        }
        self.tasks.get_mut(task_id).into_iter().for_each(|t| {
            t.pause_after_send = None;
            if phase != Phase::Running {
                t.phase = Phase::Idle;
            }
        });
        let by_user = is_users_stop(reason.as_deref());
        self.set_state(task_id, state, reason);
        self.tabs
            .get_mut(&tab)
            .filter(|t| t.open_task.as_deref() == Some(task_id))
            .into_iter()
            .for_each(|t| t.open_task = None);
        // A connected program has no conversation; it is held by its connection.
        if by_user && tab >= 0 {
            self.hold_chat(&chat);
        }
        if tab < 0 {
            self.program_task_ended(tab, phase == Phase::Running);
        }
        self.ended.push_back(task_id.to_owned());
        while let Some(old) = (self.ended.len() > MAX_ENDED_TASKS)
            .then(|| self.ended.pop_front())
            .flatten()
        {
            // Keep a task whose batch still runs; it is dropped later.
            if self.tasks.get(&old).is_some_and(|t| t.batch.is_some()) {
                self.ended.push_back(old);
                break;
            }
            self.tasks.remove(&old);
        }
    }

    fn new_task(&mut self, tab_id: TabId) -> Option<String> {
        let id = match new_task_id(&self.shared.home) {
            Ok(id) => id,
            Err(e) => {
                self.shared.emit(EngineEvent::Warning {
                    message: format!("A task could not be started: {e}"),
                });
                return None;
            }
        };
        // Named for Galamay's own message when the reply answers one, or
        // for the question of another chat this one works on.
        let lent = self
            .chats
            .lent_to(&self.chat_id_of(tab_id))
            .map(|l| format!("Question from {}", l.from));
        let own = self.alone(tab_id).map(str::to_owned).or(lent);
        let goal = own
            .as_deref()
            .or_else(|| self.tabs.get(&tab_id)?.last_user_message.as_deref())
            .map(|m| clip_plain(m, MAX_GOAL_CHARS))
            .unwrap_or_default();
        let chat = self.label_of(tab_id);
        let _ = self.node.set_task_chat(&id, chat.clone());
        self.tasks.insert(
            id.clone(),
            Task {
                id: id.clone(),
                tab: tab_id,
                goal: goal.clone(),
                chat: chat.clone(),
                queued: None,
                notes: Vec::new(),
                carry: None,
                spoke_since_send: false,
                activity: None,
                held: None,
                state: TaskState::Running,
                reason: None,
                phase: Phase::Idle,
                batch: None,
                next_batch: 1,
                steps: 0,
                step_no: 0,
                format_errors: 0,
                seq: 0,
                send: None,
                pause_after_send: None,
                cards: Vec::new(),
                step_cards: HashMap::new(),
                typed: Vec::new(),
            },
        );
        if let Some(t) = self.tabs.get_mut(&tab_id) {
            t.open_task = Some(id.clone());
        }
        if own.is_some() {
            let _ = self.node.set_tainted(&id);
        }
        self.record_task(&id, tab_id, &goal, TaskState::Running, None, Some(&chat));
        self.shared.emit(EngineEvent::Task {
            task: id.clone(),
            tab: tab_id,
            state: TaskState::Running,
            reason: None,
            goal,
            chat,
        });
        let _ = self.send(EngineMessage::TaskState {
            tab: tab_id,
            task: id.clone(),
            state: TaskState::Running,
            reason: None,
            by_user: false,
            activity: None,
            todo: None,
        });
        Some(id)
    }

    /// The open task of a tab that can take a new step now, starting a new
    /// task if there is none. `None` (with an event) when the reply must be
    /// left alone.
    fn task_for_reply(&mut self, tab_id: TabId, turn: u64, re: &MessageId) -> Option<String> {
        // What the AI was still writing when the user pressed Stop, or wrote
        // again without being asked, in whatever tab shows the conversation.
        if self.is_stopped(&self.chat_id_of(tab_id)) {
            self.shared.emit(EngineEvent::ReplyIgnored {
                tab: tab_id,
                turn,
                reason: STOPPED_REASON.into(),
            });
            return None;
        }
        let open = self.tabs.get(&tab_id).and_then(|t| t.open_task.clone());
        let Some(task_id) = open else {
            return self.new_task(tab_id);
        };
        let (state, phase) = match self.tasks.get(&task_id) {
            Some(t) => (t.state, t.phase),
            None => return self.new_task(tab_id),
        };
        if state == TaskState::Paused {
            self.shared.emit(EngineEvent::ReplyIgnored {
                tab: tab_id,
                turn,
                reason:
                    "The task is paused; nothing runs until the user sends a message in the chat."
                        .into(),
            });
            return None;
        }
        if phase != Phase::Idle {
            self.shared.emit(EngineEvent::ReplyIgnored {
                tab: tab_id,
                turn,
                reason: "A step of this task is still in progress.".into(),
            });
            self.reply_error(
                re,
                ErrorCode::Busy,
                "A step of this task is still in progress; this reply was not acted on.",
            );
            return None;
        }
        Some(task_id)
    }

    /// The tab's open task, when a step of it is in progress (not idle,
    /// not paused, not ended).
    fn busy_task(&self, tab_id: TabId) -> Option<String> {
        let id = self.tabs.get(&tab_id)?.open_task.clone()?;
        let t = self.tasks.get(&id)?;
        (!t.ended() && t.state != TaskState::Paused && t.phase != Phase::Idle).then_some(id)
    }

    /// Runs calls that waited for the step before them, now that the task
    /// is idle.
    fn start_queued(&mut self, task_id: &str) {
        let Some(t) = self.tasks.get_mut(task_id) else {
            return;
        };
        if t.ended() || t.phase != Phase::Idle || t.state == TaskState::Paused {
            return;
        }
        if let Some(calls) = t.queued.take() {
            self.start_step(task_id, calls);
        }
    }

    fn on_assistant_done(
        &mut self,
        re: &MessageId,
        tab_id: TabId,
        chat: &str,
        turn: u64,
        reply: Result<&str, Oversize>,
        complete: bool,
    ) {
        // A text over the limit is handled as if the extension had sent
        // `oversize` (section 3, "Reply size").
        let reply = match reply {
            Ok(text) if utf16_len(text) > MAX_REPLY_CHARS => Err(Oversize {
                chars: utf16_len(text),
                limit: MAX_REPLY_CHARS,
            }),
            other => other,
        };
        let now = self.now();
        let Some(tab) = self.tabs.get_mut(&tab_id).filter(|t| !t.closed) else {
            self.reply_error(
                re,
                ErrorCode::UnknownTab,
                "This tab has not been reported with chat_ready.",
            );
            return;
        };
        if tab.chat != chat {
            self.shared.emit(EngineEvent::ReplyIgnored {
                tab: tab_id,
                turn,
                reason: "The reply is from another conversation than the one the tab shows.".into(),
            });
            self.reply_error(
                re,
                ErrorCode::BadMessage,
                "This reply's chat is not the conversation reported for this tab with chat_ready; it was not acted on.",
            );
            return;
        }
        tab.touched = now;
        tab.lost_since = None;
        if let (true, Ok(text)) = (complete, reply) {
            tab.last_assistant = Some(text.chars().take(MAX_CHAT_READ_CHARS).collect());
            tab.last_assistant_at = Some(crate::taskstore::now_ms());
        }
        let chat = chat.to_owned();
        let digest = match reply {
            Ok(text) => sha256(text.as_bytes()),
            Err(o) => sha256(format!("oversize {} {}", o.chars, o.limit).as_bytes()),
        };
        let open = tab.open_task.clone();
        let reply_key = Key::reply(&chat, turn, &digest, complete);
        if self.calls.any_seen(std::slice::from_ref(&reply_key)) {
            self.shared.emit(EngineEvent::ReplyIgnored {
                tab: tab_id,
                turn,
                reason: "The same reply was reported again.".into(),
            });
            return;
        }
        // A reply while results wait for their delivery means they reached
        // the chat: the AI answered them.
        // Unless the user spoke since: then this reply may answer the user,
        // and the results wait for the chat to be free.
        if let Some(task_id) = open {
            match self.tasks.get_mut(&task_id) {
                Some(t) if t.phase == Phase::Delivering && !t.spoke_since_send => {
                    self.send_delivered(&task_id);
                }
                Some(t) if t.phase == Phase::Delivering => {
                    // The chat is free now: try the held results again.
                    t.send.iter_mut().for_each(|s| s.retry_at = None);
                    self.flush_send(&task_id);
                }
                _ => {}
            }
        }
        // A reply while a step of the open task is in progress answers the
        // user's message, not the results: it never ends, pauses or
        // refuses the task (section 9, "The user speaks").
        let busy = self.busy_task(tab_id);
        // Nobody may have read what this answers; calls queued behind a
        // running step count too.
        if (self.alone(tab_id).is_some() || self.chats.lent_to(&chat).is_some())
            && let Some(id) = self.tabs.get(&tab_id).and_then(|t| t.open_task.as_deref())
        {
            let _ = self.node.set_tainted(id);
        }

        let text = match reply {
            Ok(text) => text,
            Err(o) => {
                if self.record_reply(re, tab_id, turn, &[reply_key]) {
                    self.on_reply_too_large(re, tab_id, turn, o);
                }
                return;
            }
        };
        let outcome = parse_reply(text, complete);

        match outcome {
            ParseOutcome::None => {
                if !self.record_reply(re, tab_id, turn, &[reply_key]) {
                    return;
                }
                if busy.is_some() {
                    return;
                }
                // What ends the work on a question is its answer.
                self.question_reply(tab_id, text, complete);
                let open = self.tabs.get(&tab_id).and_then(|t| t.open_task.clone());
                if let Some(task_id) = open {
                    self.end_task(&task_id, TaskState::Done, None);
                }
            }
            ParseOutcome::Malformed(why) => {
                if !self.record_reply(re, tab_id, turn, &[reply_key]) {
                    return;
                }
                if let Some(task_id) = busy {
                    self.tasks.get_mut(&task_id).into_iter().for_each(|t| {
                        t.notes.push(format!(
                            "Your reply of turn {turn}, written while earlier calls ran, had a call block Galamay could not read, so none of it ran: {}",
                            quoted(&why.to_string(), 300)
                        ));
                    });
                    return;
                }
                let Some(task_id) = self.task_for_reply(tab_id, turn, re) else {
                    return;
                };
                self.count_format_error(&task_id);
                self.queue_send(&task_id, format_error_message(&why));
            }
            ParseOutcome::Calls(batch) => {
                let calls: Vec<Key> = batch
                    .calls
                    .iter()
                    .map(|c| Key::call(&chat, turn, c.id.as_str()))
                    .collect();
                if self.calls.any_seen(&calls) {
                    // Remembered all the same, so this reply is ignored
                    // quietly when it comes again.
                    let _ = self.calls.record(&[reply_key]);
                    self.shared.emit(EngineEvent::ReplyIgnored {
                        tab: tab_id,
                        turn,
                        reason:
                            "Calls of this turn were already accepted; each call runs at most once."
                                .into(),
                    });
                    // A different reply than the one handled (the same one
                    // was caught above): the user would otherwise see nothing
                    // happen (section 3, `turn_used`).
                    self.reply_error(
                        re,
                        ErrorCode::TurnUsed,
                        format!(
                            "Galamay already acted on the calls of turn {turn} in this chat, so this different reply for the same turn (regenerated or edited) was not acted on; none of its calls ran. Send a new message in the chat to go on."
                        ),
                    );
                    return;
                }
                let mut keys = calls;
                keys.push(reply_key);
                if !self.record_reply(re, tab_id, turn, &keys) {
                    return;
                }
                if let Some(task_id) = busy {
                    self.queue_calls(&task_id, tab_id, turn, batch.calls);
                    return;
                }
                let Some(task_id) = self.task_for_reply(tab_id, turn, re) else {
                    return;
                };
                self.start_step(&task_id, batch.calls);
            }
        }
    }

    /// Calls the AI sent while a step of the task was still going wait for
    /// it to end; only one block of them does.
    fn queue_calls(&mut self, task_id: &str, tab_id: TabId, turn: u64, calls: Vec<Call>) {
        let Some(t) = self.tasks.get_mut(task_id) else {
            return;
        };
        if t.queued.is_none() {
            t.queued = Some(calls);
            return;
        }
        let ids: Vec<&str> = calls.iter().map(|c| c.id.as_str()).collect();
        t.notes.push(format!(
            "The calls of your reply of turn {turn} ({}) did not run: another call block was already waiting to run after the calls in progress. Send them again if they are still needed.",
            quoted(&ids.join(", "), 300)
        ));
        self.shared.emit(EngineEvent::ReplyIgnored {
            tab: tab_id,
            turn,
            reason: "A call block was already waiting to run; the AI is told.".into(),
        });
    }

    /// Records a reply's keys (the reply, and its calls if any) on disk
    /// before the engine acts on it, so it never acts twice, even after a
    /// restart (section 4, "Running a call at most once"). `false`, with a
    /// warning and an `internal` answer, when they could not be written: the
    /// reply is then not acted on.
    fn record_reply(&mut self, re: &MessageId, tab_id: TabId, turn: u64, keys: &[Key]) -> bool {
        let Err(why) = self.calls.record(keys) else {
            return true;
        };
        self.shared.emit(EngineEvent::Warning {
            message: format!("A reply from the AI was not acted on: {why}."),
        });
        self.shared.emit(EngineEvent::ReplyIgnored {
            tab: tab_id,
            turn,
            reason: "Galamay could not record the reply on disk, so it did not act on it.".into(),
        });
        self.reply_error(
            re,
            ErrorCode::Internal,
            "Galamay could not record this reply on disk, so it did not act on it; none of its calls ran.",
        );
        false
    }

    /// A reply too large to read (section 3, "Reply size"): nothing of it
    /// runs; the AI is told with the "reply too large" message of section 5,
    /// which counts as a format error.
    fn on_reply_too_large(&mut self, re: &MessageId, tab_id: TabId, turn: u64, o: Oversize) {
        self.shared.emit(EngineEvent::ReplyTooLarge {
            tab: tab_id,
            turn,
            chars: o.chars,
            limit: MAX_REPLY_CHARS,
        });
        let Some(task_id) = self.task_for_reply(tab_id, turn, re) else {
            return;
        };
        self.count_format_error(&task_id);
        // The engine states its own limit, whatever the extension sent.
        self.queue_send(&task_id, reply_too_large_message(o.chars, MAX_REPLY_CHARS));
    }

    /// A reply of the task could not be used; after two in a row the task
    /// pauses once the AI has been told.
    fn count_format_error(&mut self, task_id: &str) {
        self.tasks.get_mut(task_id).into_iter().for_each(|task| {
            task.format_errors += 1;
            if task.format_errors >= MAX_FORMAT_ERRORS {
                task.pause_after_send = Some(FORMAT_LIMIT_REASON.to_owned());
            }
        });
    }

    fn start_step(&mut self, task_id: &str, mut calls: Vec<Call>) {
        // A call of one of the user's own commands is the `proc.run` it
        // stands for from here on.
        let mine = self.my_commands.list();
        let refused: Vec<String> = calls
            .iter_mut()
            .filter_map(|c| crate::mycommands::resolve(&mine, c))
            .collect();
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        if task.steps >= MAX_STEPS {
            self.pause(task_id, STEP_LIMIT_REASON.to_owned());
            return;
        }
        task.steps += 1;
        task.step_no += 1;
        task.format_errors = 0;
        task.notes.extend(refused);
        let no = task.next_batch;
        task.next_batch += 1;
        let step = task.step_no;
        let mut batch_calls = Vec::with_capacity(calls.len());
        let mut card_ids = Vec::with_capacity(calls.len());
        for call in calls {
            let card_id = format!("{}:{}:{}", task.id, step, call.id.as_str());
            task.cards.push(mapping::new_card(card_id.clone(), &call));
            card_ids.push(card_id.clone());
            batch_calls.push(BatchCall {
                call,
                card_id,
                plan: None,
                preview: None,
                refused: None,
                offered: false,
                by_mode: None,
                by_rule: None,
                decision: None,
                outcome: None,
                call_stop: Arc::new(AtomicBool::new(false)),
            });
        }
        if task.cards.len() > MAX_CARDS {
            let extra = task.cards.len() - MAX_CARDS;
            task.cards.drain(..extra);
        }
        let requests: Vec<Request> = batch_calls.iter().map(|c| request_of(&c.call)).collect();
        // A restart is planned as the command it will run (section 6,
        // `proc.restart`).
        let chat = self
            .tabs
            .get(&task.tab)
            .map(|t| t.chat.clone())
            .unwrap_or_default();
        let (requests, restarts) = restart_requests(&self.procs, &chat, requests);
        task.batch = Some(Batch {
            no,
            calls: batch_calls,
            user_spoke: false,
            user_spoke_running: false,
            stop: Arc::new(AtomicBool::new(false)),
        });
        task.phase = Phase::Planning;
        // A tool of a server that failed: it is tried again now.
        for r in &requests {
            self.mcp.wanted(&r.tool);
        }
        let state = task.state;
        if state != TaskState::Running {
            self.set_state(task_id, TaskState::Running, None);
        }
        self.send_cards(task_id, &card_ids);

        let node = self.node.clone();
        let tx = self.job_tx.clone();
        let task_name = task_id.to_owned();
        self.jobs.spawn_blocking(move || {
            let result = node
                .plan(&task_name, &requests)
                .map(|mut plans| {
                    apply_restarts(&mut plans, &restarts);
                    plans
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(JobMsg::Planned {
                task: task_name,
                batch: no,
                result,
                pictures: None,
            });
        });
    }

    /// A batch was planned. When the screen is to be captured, the pictures
    /// are taken first, away from this loop, and the plan comes here a second
    /// time with them: a program that takes them can be slow, and every other
    /// chat would wait for it.
    fn on_planned(
        &mut self,
        task_id: &str,
        no: u64,
        result: Result<Vec<Planned>, String>,
        pictures: Option<Pictures>,
    ) {
        let mode = self
            .tasks
            .get(task_id)
            .map_or(self.mode, |t| self.mode_for(t.tab));
        // A call that asks here says why although the mode is Bypass.
        let capped = self.tasks.get(task_id).and_then(|t| self.why_capped(t.tab));
        let ceiling = self
            .tasks
            .get(task_id)
            .map(|t| self.ceiling_of_tab(t.tab))
            .unwrap_or_else(|| Ceiling {
                access: AccessLevel::ReadOnly,
                plan: false,
                off: Default::default(),
                lent: false,
            });
        // Section 13: the approval of a question names the chat it goes to,
        // and that of a call asked for by another chat says so.
        let mut result = result;
        if pictures.is_none()
            && let Ok(plans) = &mut result
            && let Some(t) = self.tasks.get(task_id)
            && let Some(batch) = t.batch.as_ref().filter(|b| b.no == no)
        {
            let lent = self.chats.lent_to(&self.chat_id_of(t.tab));
            for (p, c) in plans.iter_mut().zip(&batch.calls) {
                if p.verdict == Verdict::NeedsApproval && c.call.tool == "chat.ask" {
                    self.show_question(t.tab, p, &c.call);
                }
                if p.verdict == Verdict::NeedsApproval
                    && let Some(lent) = &lent
                {
                    p.reason = format!("Asked by {}. {}", lent.from, p.reason);
                }
            }
        }
        let Some(task) = self.tasks.get_mut(task_id) else {
            self.extras.forget_task(task_id);
            return;
        };
        if task.ended() || task.phase != Phase::Planning {
            if pictures.is_some() {
                self.extras.forget_task(task_id);
            }
            return;
        }
        let Some(batch) = task.batch.as_mut().filter(|b| b.no == no) else {
            return;
        };
        let plans = match result {
            Ok(p)
                if p.len() == batch.calls.len()
                    && p.iter()
                        .zip(&batch.calls)
                        .all(|(p, c)| p.call_id == c.call.id.as_str()) =>
            {
                p
            }
            Ok(_) => {
                self.fail_batch(task_id, "the plan did not match the calls");
                return;
            }
            Err(e) => {
                self.fail_batch(task_id, &e);
                return;
            }
        };
        let ai_attachments = self.attach_settings.ai_attachments;
        if pictures.is_none() {
            let wanted = captures(&batch.calls, &plans, &ceiling);
            if !wanted.is_empty() {
                let extras = self.extras.clone();
                let tx = self.job_tx.clone();
                let task = task_id.to_owned();
                self.jobs.spawn_blocking(move || {
                    let pictures = wanted
                        .into_iter()
                        .map(|(card, call)| {
                            let p = extra_preview(&extras, ai_attachments, &card, &call);
                            (card, p)
                        })
                        .collect();
                    let _ = tx.send(JobMsg::Planned {
                        task,
                        batch: no,
                        result: Ok(plans),
                        pictures: Some(pictures),
                    });
                });
                return;
            }
        }
        let mut pictures = pictures.unwrap_or_default();
        // Section 7, "Access level per chat": a call above what the chat
        // may do is blocked here, as any call the node blocked, whatever
        // the approval mode says. It is looked at again when the batch runs.
        let mut plans = plans;
        for (p, c) in plans.iter_mut().zip(&batch.calls) {
            if p.verdict != Verdict::Blocked
                && !ceiling.allows(
                    &c.call.tool,
                    &serde_json::Value::Object(c.call.args.clone()),
                )
            {
                p.verdict = Verdict::Blocked;
                p.reason = ceiling.refusal(&c.call.tool);
            }
        }
        // The first change blocked at planning: the changes after it are
        // not offered and will be skipped; reads are not held back.
        let mut blocked_before: Option<String> = None;
        let mut card_ids = Vec::new();
        let mut any_offered = false;
        let user_spoke = batch.user_spoke;
        let extras = self.extras.clone();
        let mut allowed_by_mode = 0usize;
        let rules = self.rules.clone();
        for (c, mut p) in batch.calls.iter_mut().zip(plans) {
            let mut card_update: Option<(CardStatus, Option<String>)> = None;
            let mut by_mode = false;
            let change = !reads_only(&c.call.tool);
            if let (Some(first), true) = (&blocked_before, change) {
                if p.verdict == Verdict::NeedsApproval {
                    card_update = Some((
                        CardStatus::Waiting,
                        Some(format!(
                            "Not offered for approval: call {} earlier in this batch is blocked, so this change will be skipped.",
                            clip(first, 64)
                        )),
                    ));
                }
            } else {
                match p.verdict {
                    // What was blocked when the batch was planned stays not
                    // run (section 9), even if it would be allowed by the
                    // time the batch runs; the calls after it are skipped.
                    Verdict::Blocked => {
                        c.refused = Some(p.reason.clone());
                        // A change after a blocked one is taken above, so
                        // this one is the first.
                        if change {
                            blocked_before = Some(c.call.id.as_str().to_owned());
                        }
                    }
                    Verdict::NeedsApproval => {
                        match pictures
                            .remove(&c.card_id)
                            .unwrap_or_else(|| {
                                extra_preview(&extras, ai_attachments, &c.card_id, &c.call)
                            })
                            .map(|extra| mapping::preview_with(&p, &c.card_id, extra))
                        {
                            Err(why) => {
                                card_update = Some((CardStatus::Blocked, Some(why.clone())));
                                c.refused = Some(why);
                                // A change that could not be shown holds
                                // back the changes after it.
                                let held = change.then_some(c.call.id.as_str().to_owned());
                                blocked_before = blocked_before.take().or(held);
                            }
                            Ok(Some(mut pv)) => {
                                // Section 7, "Approval modes": a call the mode
                                // allows is decided as allowed, once, as if the
                                // user had allowed it; it runs with every check
                                // of an approved call.
                                by_mode = mode_allows(mode, &pv, &p);
                                let rule = if by_mode {
                                    None
                                } else {
                                    auto_rule(mode, &p, &rules)
                                };
                                by_mode = by_mode || rule.is_some();
                                // Said only where Bypass would have run it.
                                if let Some(why) = capped
                                    && !by_mode
                                    && mode_allows(ApprovalMode::Bypass, &pv, &p)
                                {
                                    mapping::say_why_capped(why, &c.card_id, &mut p, &mut pv);
                                }
                                c.preview = Some(pv);
                                c.offered = true;
                                if by_mode {
                                    c.decision = Some((true, Remember::Once));
                                    c.by_mode = Some(mode);
                                    c.by_rule = rule.map(|r| (r.id.clone(), r.describe()));
                                    allowed_by_mode += 1;
                                } else {
                                    any_offered = true;
                                }
                            }
                            Ok(None) => {
                                let why = "Galamay could not show this call for approval as it would run, so it was not run.".to_owned();
                                card_update = Some((CardStatus::Blocked, Some(why.clone())));
                                c.refused = Some(why);
                                if change {
                                    blocked_before = Some(c.call.id.as_str().to_owned());
                                }
                            }
                        }
                    }
                    Verdict::Allowed => {}
                }
            }
            card_ids.push(c.card_id.clone());
            let card_id = c.card_id.clone();
            let plan = c.plan.insert(p);
            if let Some(card) = task.cards.iter_mut().find(|x| x.id == card_id) {
                mapping::apply_plan(card, plan);
                if by_mode {
                    mapping::allow_by_mode(card, mode);
                }
                if let Some((status, why)) = card_update {
                    card.status = status;
                    let kind = if status == CardStatus::Blocked {
                        DetailKind::Error
                    } else {
                        DetailKind::Text
                    };
                    card.detail = why.and_then(|w| mapping::text_detail(kind, &w));
                }
            }
        }
        if allowed_by_mode > 0 {
            let tab = self.tasks.get(task_id).map(|t| t.tab);
            self.shared.note(
                "approval",
                Some(task_id),
                tab,
                &format!(
                    "{allowed_by_mode} call{} of task {task_id} allowed by mode ({})",
                    if allowed_by_mode == 1 { "" } else { "s" },
                    mode.label()
                ),
            );
        }
        self.send_cards(task_id, &card_ids);
        // The user spoke before the batch started running (section 9, "The
        // user speaks"): nothing of it runs, whatever the approval mode
        // decided or left to ask.
        if user_spoke {
            self.cancel_for_user(task_id);
            return;
        }
        if any_offered {
            // The list the AI put before its changes is shown while they
            // wait for an answer.
            self.write_planned_todo(task_id);
            self.tasks
                .get_mut(task_id)
                .into_iter()
                .for_each(|t| t.phase = Phase::Approving);
            self.set_state(task_id, TaskState::WaitingApproval, None);
            self.send_approval(task_id);
        } else {
            self.start_run(task_id);
        }
    }

    /// Keeps and sends the task list of each `todo.write` that comes before
    /// the first change of the planned batch. It changes nothing on the
    /// computer, and the batch writes it once more when it runs.
    fn write_planned_todo(&mut self, task_id: &str) {
        let todos = &self.todos;
        let written: Vec<String> = self
            .tasks
            .get(task_id)
            .into_iter()
            .flat_map(|task| {
                let chat = self.chat_id_of(task.tab);
                task.batch
                    .iter()
                    .flat_map(|batch| &batch.calls)
                    .take_while(|c| reads_only(&c.call.tool))
                    .filter(|c| c.call.tool == TODO_WRITE)
                    .filter_map(move |c| {
                        let args = serde_json::Value::Object(c.call.args.clone());
                        let parsed = galamay_node::parse_proc_call(TODO_WRITE, &args);
                        // One that was blocked, as one that cannot be read
                        // is, writes nothing.
                        match (&c.refused, parsed) {
                            (None, Ok(ProcCall::TodoWrite { items, .. })) => {
                                Some(todos.write(&chat, task_id, &task.chat, items))
                            }
                            _ => None,
                        }
                    })
            })
            .collect();
        if !written.is_empty() {
            self.send_todo(task_id);
        }
    }

    /// Tells the extension the task's list: a `task_state` with its state as
    /// it stands and `todo`.
    fn send_todo(&mut self, task_id: &str) {
        let todo = self.todos.for_wire(task_id, self.safety.mask_secrets);
        self.tasks
            .get(task_id)
            .zip(todo)
            .map(|(task, todo)| EngineMessage::TaskState {
                tab: task.tab,
                task: task_id.to_owned(),
                state: task.state,
                reason: task.reason.clone(),
                by_user: false,
                activity: task.activity.clone(),
                todo: Some(todo),
            })
            .into_iter()
            .for_each(|message| {
                let _ = self.send(message);
            });
    }

    /// The node could not plan: nothing ran; the AI is told so.
    fn fail_batch(&mut self, task_id: &str, why: &str) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(batch) = task.batch.take() else {
            return;
        };
        let body = format!("Nothing was run: {}", clip(why, 500));
        let mut outcomes = Vec::new();
        let mut ids = Vec::new();
        for c in &batch.calls {
            let o = Outcome {
                call_id: c.call.id.as_str().to_owned(),
                tool: c.call.tool.clone(),
                status: Status::Error,
                body: body.clone(),
                step: None,
                skipped_after: None,
            };
            if let Some(card) = task.card_mut(&c.card_id) {
                mapping::apply_outcome(card, &o);
            }
            ids.push(c.card_id.clone());
            outcomes.push(o);
        }
        self.send_cards(task_id, &ids);
        if self.tasks.get(task_id).is_some_and(|t| t.tab < 0) {
            let results: Vec<(String, Outcome)> = ids.into_iter().zip(outcomes).collect();
            self.program_results(task_id, &results);
            return;
        }
        let preamble = self.results_preamble(task_id);
        let body_chars = self.body_chars_of_task(task_id);
        let text = mapping::results_text_sized(
            &outcomes,
            self.shared.ai_home.as_deref(),
            (&preamble.0, &preamble.1),
            self.safety.mask_secrets,
            body_chars,
        );
        self.queue_send(task_id, text);
    }

    /// The user spoke while calls waited for approval: nothing from the
    /// batch runs and no results are sent; the task stays open.
    fn cancel_for_user(&mut self, task_id: &str) {
        self.mark_not_run(
            task_id,
            CardStatus::Denied,
            "Not run: your message in the chat came before these calls ran, so they were cancelled.",
        );
        self.tasks.get_mut(task_id).into_iter().for_each(|t| {
            t.batch = None;
            t.phase = Phase::Idle;
        });
        self.set_state(task_id, TaskState::Running, None);
        self.start_queued(task_id);
    }

    /// Decides calls, each named with the preview token it was offered with
    /// (section 9, "Approval"). Every check passes before anything is
    /// decided: no call or a repeated call (`bad_message`), a call not
    /// waiting or a task with no approval open (`not_waiting`), or a token
    /// that differs from the offered one (`preview_mismatch`) decides
    /// nothing.
    ///
    /// When calls are left undecided, both surfaces are told which: the
    /// desktop app by [`EngineEvent::ApprovalPending`], the extension by an
    /// `approval` with only those calls and their unchanged previews, so
    /// neither keeps offering a call decided on the other.
    fn decide(
        &mut self,
        task_id: &str,
        calls: &[DecidedCall],
        allow: bool,
        remember: Remember,
    ) -> Result<(), Undecided> {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return Err(Undecided {
                code: ErrorCode::UnknownTask,
                error: EngineError::UnknownTask(quoted(task_id, 64)),
            });
        };
        if calls.is_empty() {
            return Err(Undecided::bad("The decision names no call."));
        }
        let mut seen = HashSet::new();
        if let Some(d) = calls.iter().find(|d| !seen.insert(d.call_id.as_str())) {
            return Err(Undecided::bad(format!(
                "The decision names call `{}` twice.",
                quoted(&d.call_id, 40)
            )));
        }
        if task.ended() {
            return Err(Undecided::not_waiting(
                "This task has ended; nothing was decided.",
            ));
        }
        let approving = task.phase == Phase::Approving;
        let Some(batch) = task.batch.as_mut().filter(|_| approving) else {
            return Err(Undecided::not_waiting(
                "No approval is open for this task; nothing was decided.",
            ));
        };
        let mut mismatch = None;
        let mut not_creating = None;
        for d in calls {
            let open = batch
                .calls
                .iter()
                .find(|c| c.call.id.as_str() == d.call_id && c.offered && c.decision.is_none());
            let Some(open) = open else {
                return Err(Undecided::not_waiting(format!(
                    "Call `{}` is no longer waiting for a decision (it was answered already, in the Galamay app or by the approval mode); nothing was decided.",
                    quoted(&d.call_id, 40)
                )));
            };
            let offered = open.preview.as_ref();
            if offered.map(|p| p.preview) != Some(d.preview) && mismatch.is_none() {
                mismatch = Some(d.call_id.clone());
            }
            if allow
                && offered
                    .and_then(|p| p.extra.as_ref())
                    .is_some_and(|x| x.choose_window)
            {
                return Err(Undecided::bad(format!(
                    "Call `{}` asks for a window, and none is chosen yet. Choose a window in the Galamay app first; nothing was decided.",
                    quoted(&d.call_id, 40)
                )));
            }
            if every_time(open) && not_creating.is_none() {
                not_creating = Some(d.call_id.clone());
            }
        }
        if let Some(call_id) = mismatch {
            return Err(Undecided {
                code: ErrorCode::PreviewMismatch,
                error: EngineError::PreviewMismatch {
                    call_id: quoted(&call_id, 40),
                },
            });
        }
        // Section 7 item 7: only calls that create something can be allowed
        // for the rest of the task. A denial remembers nothing.
        let remember = if allow { remember } else { Remember::Once };
        if let (Remember::Task, Some(call_id)) = (remember, not_creating) {
            return Err(Undecided::bad(format!(
                "Call `{}` deletes or replaces something, runs a command, calls a tool of a connected server or moves a whole folder, which needs an answer every time, so it cannot be allowed for the rest of the task; nothing was decided.",
                quoted(&call_id, 40)
            )));
        }
        let mut ids = Vec::new();
        for c in batch.calls.iter_mut() {
            if calls.iter().any(|d| d.call_id == c.call.id.as_str()) {
                c.decision = Some((allow, remember));
                ids.push(c.card_id.clone());
            }
        }
        let tab_no = task.tab;
        self.shared.note(
            "approval",
            Some(task_id),
            Some(tab_no),
            &format!(
                "{} call{} of task {task_id} {} by user",
                ids.len(),
                if ids.len() == 1 { "" } else { "s" },
                if allow { "allowed" } else { "denied" }
            ),
        );
        for id in &ids {
            if let Some(card) = task.card_mut(id) {
                if allow {
                    card.status = CardStatus::Waiting;
                    card.detail = mapping::text_detail(DetailKind::Text, "Approved.");
                } else {
                    card.status = CardStatus::Denied;
                    card.detail = mapping::text_detail(DetailKind::Text, "You denied this call.");
                }
            }
        }
        self.after_decisions(task_id, &ids);
        self.user_answered(tab_no);
        Ok(())
    }

    /// The first of `calls` that only the desktop app may allow (a clipboard
    /// read, a screenshot), if any.
    fn app_only_call(&self, task_id: &str, calls: &[DecidedCall]) -> Option<String> {
        let batch = self.tasks.get(task_id)?.batch.as_ref()?;
        calls
            .iter()
            .find(|d| {
                batch.calls.iter().any(|c| {
                    c.call.id.as_str() == d.call_id
                        && galamay_protocol::extras::app_only(&c.call.tool)
                })
            })
            .map(|d| d.call_id.clone())
    }

    /// The user chose `window` for the waiting `screen.capture` call
    /// `call_id`: its picture is taken now and the approval is offered again
    /// with it (the preview, and so its token, changes).
    fn choose_window(
        &mut self,
        task_id: &str,
        call_id: &str,
        window: u32,
    ) -> Result<(), EngineError> {
        let extras = self.extras.clone();
        let Some(task) = self.tasks.get_mut(task_id) else {
            return Err(EngineError::UnknownTask(quoted(task_id, 64)));
        };
        let waiting = task.phase == Phase::Approving;
        let Some(batch) = task.batch.as_mut().filter(|_| waiting) else {
            return Err(EngineError::Refused(
                "No approval is open for this task.".into(),
            ));
        };
        let Some(c) = batch.calls.iter_mut().find(|c| {
            c.call.id.as_str() == call_id
                && c.offered
                && c.decision.is_none()
                && c.call.tool == "screen.capture"
        }) else {
            return Err(EngineError::Refused(
                "That call is not a waiting request for a picture of a window.".into(),
            ));
        };
        // What the call asks for, not what is shown: once a window was
        // chosen the preview holds a picture, as one of a screen does.
        let target = c.call.args.get("target").and_then(|t| t.as_str());
        if target.map(parse_screen_target) != Some(Ok(ScreenTarget::Window)) {
            return Err(EngineError::Refused(
                "That call asked for a screen, not a window.".into(),
            ));
        }
        let extra = extras
            .choose_window(&c.card_id, window)
            .map_err(EngineError::Refused)?;
        let Some(pv) = c
            .plan
            .as_ref()
            .and_then(|plan| mapping::preview_with(plan, &c.card_id, Some(extra)))
        else {
            return Err(EngineError::Refused(
                "The preview could not be made.".into(),
            ));
        };
        c.preview = Some(pv);
        self.send_approval(task_id);
        Ok(())
    }

    /// After calls of an open approval were decided: their cards go out,
    /// then either the batch runs (every call decided) or both surfaces
    /// learn which calls still wait (section 9, "Approval").
    fn after_decisions(&mut self, task_id: &str, ids: &[String]) {
        let all_decided = self
            .tasks
            .get(task_id)
            .and_then(|t| t.batch.as_ref())
            .is_some_and(|b| b.calls.iter().all(|c| !c.offered || c.decision.is_some()));
        self.send_cards(task_id, ids);
        if all_decided {
            self.set_state(task_id, TaskState::Running, None);
            self.start_run(task_id);
        } else {
            // Whichever surface decided, the other learns what is left.
            self.send_approval(task_id);
        }
    }

    /// Changes the approval mode (section 7, "Approval modes"). `re` is the
    /// extension's `set_mode` being answered, if any. Who may change it to
    /// what is checked by the caller.
    ///
    /// The change is one message to the core, as a decision is, so each
    /// call is decided by exactly one of them, whichever came first: a
    /// raise decides as allowed only the calls still waiting, and a call it
    /// decided can no longer be decided by the user (`not_waiting`). A
    /// lowering takes back the mode's own decisions in batches that have not
    /// started running ([`Core::take_back_by_mode`]); the user's decisions
    /// and calls already running stay as they are.
    fn set_mode(
        &mut self,
        mode: ApprovalMode,
        by: ModeSource,
        re: Option<&MessageId>,
    ) -> Result<(), EngineError> {
        if mode > self.mode {
            if let Err(why) = self.modes.store(mode, by == ModeSource::App) {
                return Err(EngineError::Refused(format!(
                    "The approval mode could not be saved ({why}), so it was not changed; it is still {}.",
                    self.mode.label()
                )));
            }
            self.apply_mode(mode, by, re, None);
        } else {
            self.keep_or_lower_mode(mode, by, re);
        }
        Ok(())
    }

    /// The same for a mode that is no higher than the one in force, which
    /// cannot be refused: a lower mode only asks more.
    fn keep_or_lower_mode(&mut self, mode: ApprovalMode, by: ModeSource, re: Option<&MessageId>) {
        let by_app = by == ModeSource::App;
        if mode == self.mode {
            // Nothing changes, but a record that does not say what this
            // choice keeps (one that was unusable at start, say) is written
            // now, so its warning does not come back at every start.
            if let Err(why) = self.modes.store(mode, by_app) {
                self.shared.emit(EngineEvent::Warning {
                    message: format!(
                        "The approval mode is {}, but it could not be saved ({why}). After a restart Galamay starts in Manual.",
                        mode.label()
                    ),
                });
            }
            if let Some(re) = re {
                let _ = self.send(EngineMessage::Mode {
                    re: Some(re.clone()),
                    mode,
                });
            }
            return;
        }
        let mut note = None;
        if let Err(why) = self.modes.store(mode, by_app) {
            // A lower mode only asks more, so it takes effect anyway; a
            // restart must not come back in the higher mode.
            note = Some(match self.modes.forget() {
                Ok(()) => format!(
                    "The approval mode is now {}, but it could not be saved ({why}). After a restart Galamay starts in Manual.",
                    mode.label()
                ),
                Err(e) => format!(
                    "The approval mode is now {}, but it could not be saved ({why}), and the old record could not be removed ({e}). After a restart Galamay may start in {}; check the mode then.",
                    mode.label(),
                    self.modes
                        .on_restart()
                        .map_or("another mode", ApprovalMode::label)
                ),
            });
        }
        self.apply_mode(mode, by, re, note);
    }

    /// Takes `mode` into use once it is on record, and decides the calls
    /// that wait by it.
    fn apply_mode(
        &mut self,
        mode: ApprovalMode,
        by: ModeSource,
        re: Option<&MessageId>,
        note: Option<String>,
    ) {
        let previous = self.mode;
        self.mode = mode;
        self.shared
            .emit(EngineEvent::ModeChanged { mode, previous, by });
        if let Some(message) = note {
            self.shared.emit(EngineEvent::Warning { message });
        }
        let _ = self.send(EngineMessage::Mode {
            re: re.cloned(),
            mode,
        });
        if mode > previous {
            if mode == ApprovalMode::Bypass {
                self.explain_capped();
            }
            self.allow_waiting_by_mode();
        } else {
            self.take_back_by_mode();
        }
    }

    /// After the mode was lowered: in each batch still waiting for
    /// approval, a call the old mode decided is decided again under the new
    /// one. One the new mode still allows stays allowed and its card names
    /// the new mode; any other is offered again: its card goes back to
    /// `needs_approval` without `allowed_by_mode`, then the approval is sent
    /// again with it (section 7, "Approval modes"). A batch that started
    /// running is not touched.
    fn take_back_by_mode(&mut self) {
        let rules = self.rules.clone();
        let below = self.mode < ApprovalMode::Bypass;
        for (task_id, tab) in self.approving_tasks() {
            let mode = self.mode_for(tab);
            let (again, ids) = self
                .tasks
                .get_mut(&task_id)
                .map(|task| {
                    let (mut again, mut ids) = decide_again(task, mode, &rules);
                    if below {
                        let unsaid = unexplain_waiting(task);
                        again |= !unsaid.is_empty();
                        ids.extend(unsaid);
                    }
                    (again, ids)
                })
                .unwrap_or_default();
            if ids.is_empty() {
                continue;
            }
            self.send_cards(&task_id, &ids);
            if again {
                self.send_approval(&task_id);
            }
        }
    }

    /// After the mode was raised to Bypass: a call that waits in a chat
    /// where it does not count, and still has to wait, now says why.
    fn explain_capped(&mut self) {
        let rules = self.rules.clone();
        for (task_id, tab) in self.approving_tasks() {
            let Some(why) = self.why_capped(tab) else {
                continue;
            };
            let mode = self.mode_for(tab);
            let ids = self
                .tasks
                .get_mut(&task_id)
                .map(|task| explain_waiting(task, mode, why, &rules))
                .unwrap_or_default();
            if !ids.is_empty() {
                self.send_cards(&task_id, &ids);
                self.send_approval(&task_id);
            }
        }
    }

    /// Why a task of `tab` asks as in Auto although the mode is Bypass, if it
    /// does.
    fn why_capped(&self, tab: TabId) -> Option<&'static str> {
        if self.mode != ApprovalMode::Bypass || self.mode_for(tab) == ApprovalMode::Bypass {
            return None;
        }
        // A connected program has no page tab.
        Some(if tab < 0 {
            mapping::PROGRAM_WHY
        } else {
            mapping::CAPPED_WHY
        })
    }

    /// The tasks with an approval open, in id order.
    fn approving_tasks(&self) -> Vec<(String, TabId)> {
        let mut waiting: Vec<(String, TabId)> = self
            .tasks
            .values()
            .filter(|t| !t.ended() && t.phase == Phase::Approving)
            .map(|t| (t.id.clone(), t.tab))
            .collect();
        waiting.sort();
        waiting
    }

    /// The chat a tab shows (empty before the page has told it).
    fn chat_id_of(&self, tab: TabId) -> String {
        self.tabs
            .get(&tab)
            .map(|t| t.chat.clone())
            .unwrap_or_default()
    }

    /// What may run in the chat a tab shows now (section 7, "Access level per
    /// chat"): the chat's level, or read only in plan mode.
    fn ceiling_of_tab(&self, tab: TabId) -> Ceiling {
        // A program that is gone keeps nothing but reading.
        if tab < 0 && !self.tabs.contains_key(&tab) {
            return Ceiling {
                access: AccessLevel::ReadOnly,
                plan: false,
                off: Default::default(),
                lent: false,
            };
        }
        self.chats.ceiling_of(&self.chat_id_of(tab))
    }

    /// The size of a result body for the site of a tab (section 5, "Result
    /// size per site").
    fn body_chars_of_tab(&self, tab: TabId) -> usize {
        self.sites
            .size_for(self.tabs.get(&tab).and_then(|t| t.site.as_deref()))
    }

    /// The size of a result body for the site of the chat a task belongs to.
    fn body_chars_of_task(&self, task_id: &str) -> usize {
        self.tasks
            .get(task_id)
            .map_or(galamay_protocol::text::MAX_BODY_CHARS, |t| {
                self.body_chars_of_tab(t.tab)
            })
    }

    /// The user lowered a chat's level or turned plan mode on: each call
    /// still waiting for approval that is now above the limit is refused (it
    /// is no longer offered), and what is left is sent again. A batch that
    /// started running looks at the limit again before each call.
    fn enforce_access(&mut self) {
        for (task_id, tab) in self.approving_tasks() {
            let ceiling = self.ceiling_of_tab(tab);
            let ids = self
                .tasks
                .get_mut(&task_id)
                .map(|task| refuse_above(task, &ceiling))
                .unwrap_or_default();
            if !ids.is_empty() {
                self.after_decisions(&task_id, &ids);
            }
        }
    }

    /// Sends the instruction block to the tabs showing `chat`, with the line
    /// about plan mode where it is on.
    fn send_instructions_to_chat(&mut self, chat: &str) {
        if chat.is_empty() {
            return;
        }
        let tabs: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.present && !t.closed && t.chat == chat)
            .map(|(id, _)| *id)
            .collect();
        for tab in tabs {
            self.send_instructions(tab);
        }
    }

    /// Sends every open chat page its instruction block.
    fn send_instructions_to_all(&mut self) {
        let tabs: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.present)
            .map(|(id, _)| *id)
            .collect();
        for tab in tabs {
            self.send_instructions(tab);
        }
    }

    /// Sends a tab its instruction block, the folder notes and what the user
    /// lets its chat do.
    fn send_instructions(&mut self, tab: TabId) {
        let text = self.instructions_for_tab(tab);
        let notes = self.notes_section();
        let limits = Some(self.chats.limits_of(&self.chat_id_of(tab)));
        let _ = self.send(EngineMessage::Instructions {
            tab,
            text,
            notes,
            limits,
        });
    }

    /// The instruction block for a tab: the engine's, with one more line
    /// while plan mode is on in the tab's chat.
    fn instructions_for_tab(&self, tab: TabId) -> String {
        let limit = self.ceiling_of_tab(tab);
        let mut text =
            galamay_protocol::text::without_groups(&self.chat_instructions(tab), limit.off);
        if let Some(t) = self.tabs.get(&tab) {
            text = crate::roles::with_words(&text, &self.chats.words_of(&t.chat));
            if let Some(line) = t.site.as_deref().and_then(crate::sites::instruction_line) {
                text = galamay_protocol::text::with_line(&text, line);
            }
        }
        if !limit.plan && self.may_hand_out_work(tab) {
            text = galamay_protocol::text::with_chat_tools(&text);
        }
        if limit.plan {
            galamay_protocol::text::with_plan_mode_line(&text)
        } else {
            text
        }
    }

    /// How many calls waiting for approval now `mode` would let run without
    /// asking: what a raise to it would decide. Changes nothing; the answer
    /// can be out of date a moment later, and nothing relies on it.
    fn would_run(&self, mode: ApprovalMode) -> usize {
        self.approving_tasks()
            .iter()
            .map(|(id, tab)| {
                let mode = self.mode_in(*tab, mode);
                self.tasks
                    .get(id)
                    .and_then(|t| t.batch.as_ref())
                    .into_iter()
                    .flat_map(|b| &b.calls)
                    .filter(|c| mode_decides(mode, c, &self.rules).is_some())
                    .count()
            })
            .sum()
    }

    /// After the mode was raised: each call still waiting that the new mode
    /// allows is decided as allowed, once, as if the user had allowed it.
    fn allow_waiting_by_mode(&mut self) {
        let rules = self.rules.clone();
        for (task_id, tab) in self.approving_tasks() {
            let mode = self.mode_for(tab);
            let ids = self
                .tasks
                .get_mut(&task_id)
                .map(|task| allow_waiting(task, mode, &rules))
                .unwrap_or_default();
            if ids.is_empty() {
                continue;
            }
            self.shared.note(
                "approval",
                Some(&task_id),
                Some(tab),
                &format!(
                    "{} call{} of task {task_id} allowed by mode ({})",
                    ids.len(),
                    if ids.len() == 1 { "" } else { "s" },
                    mode.label()
                ),
            );
            self.after_decisions(&task_id, &ids);
        }
    }

    fn start_run(&mut self, task_id: &str) {
        let chats = self.chats.view();
        let clock_now = self.now();
        self.tasks
            .get_mut(task_id)
            .filter(|t| t.batch.is_some())
            .into_iter()
            .for_each(|t| t.phase = Phase::Running);
        let Some((task, batch)) = self
            .tasks
            .get(task_id)
            .and_then(|t| Some((t, t.batch.as_ref()?)))
        else {
            return;
        };
        let ceiling = self.ceiling_of_tab(task.tab);
        let body_chars = self.body_chars_of_tab(task.tab);
        let no = batch.no;
        let stop = batch.stop.clone();
        // Section 7, "Access level per chat": the limit is looked at again
        // as the batch starts, as the user may have lowered it since the
        // calls were planned or approved.
        let refusals: Vec<Option<String>> = batch
            .calls
            .iter()
            .map(|c| {
                c.refused.clone().or_else(|| {
                    (!ceiling.allows(
                        &c.call.tool,
                        &serde_json::Value::Object(c.call.args.clone()),
                    ))
                    .then(|| ceiling.refusal(&c.call.tool))
                })
            })
            .collect();
        let items: Vec<(Request, Option<String>)> = batch
            .calls
            .iter()
            .zip(refusals)
            .map(|(c, why)| (request_of(&c.call), why))
            .collect();
        let plans: Vec<Option<&Planned>> = batch.calls.iter().map(|c| c.plan.as_ref()).collect();
        let refused: Vec<bool> = items.iter().map(|(_, why)| why.is_some()).collect();
        let groups = run_groups(&plans, &refused);
        let approvals: Vec<Approval> = batch
            .calls
            .iter()
            .filter_map(|c| {
                let (allow, remember) = c.decision?;
                Some(Approval {
                    call_id: c.call.id.as_str().to_owned(),
                    allow,
                    remember: match remember {
                        Remember::Once => NodeRemember::Once,
                        Remember::Task => NodeRemember::Task,
                    },
                    mode: c.by_mode.map(|m| m.as_str().to_owned()),
                    rule: c.by_mode.and(c.by_rule.clone()),
                })
            })
            .collect();
        let site = self
            .tabs
            .get(&task.tab)
            .and_then(|t| t.site_name.clone().or_else(|| t.site.clone()))
            .unwrap_or_else(|| "The chat site".to_owned());
        // What the user's hooks are told of the batch, as the AI sent it.
        let told: Vec<(Call, Option<Planned>, Arc<AtomicBool>)> = batch
            .calls
            .iter()
            .map(|c| (c.call.clone(), c.plan.clone(), c.call_stop.clone()))
            .collect();
        let hook_stop = stop.clone();
        let ctx = ProcCtx {
            hooks: self.hooks.clone(),
            workstyle: self.shared.workstyle.clone(),
            mask_secrets: self.safety.mask_secrets,
            todos: self.todos.clone(),
            watches: self.watches.clone(),
            now: clock_now,
            procs: self.procs.clone(),
            mcp: self.mcp.clone(),
            web: self.shared.web.get().cloned(),
            attach: self.attach.clone(),
            extras: self.extras.clone(),
            ai_attachments: self.attach_settings.ai_attachments,
            can_attach: self.tabs.get(&task.tab).is_none_or(|t| t.can_attach),
            site_name: site,
            chat: self
                .tabs
                .get(&task.tab)
                .map(|t| t.chat.clone())
                .unwrap_or_default(),
            label: task.chat.clone(),
            tab: task.tab,
            cards: batch.calls.iter().map(|c| c.card_id.clone()).collect(),
            call_stops: batch.calls.iter().map(|c| c.call_stop.clone()).collect(),
            batch: no,
            tx: self.job_tx.clone(),
            chats,
        };
        let node = self.node.clone();
        let gate = self.gate.clone();
        let tx = self.job_tx.clone();
        let task_name = task_id.to_owned();
        self.jobs.spawn_blocking(move || {
            ctx.hooks
                .begin(&task_name, hook_batch(&node, &ctx, told, hook_stop));
            // Section 5, "Result size per site": every result of this batch
            // is made to fit the size of the chat's site.
            galamay_node::with_result_limit(body_chars, || {
                run_batch(
                    &node, &gate, &ctx, &task_name, no, &items, &groups, &approvals, &stop, &tx,
                );
            });
            ctx.hooks.end(&task_name);
            let _ = tx.send(JobMsg::BatchDone {
                task: task_name,
                batch: no,
            });
        });
    }

    fn on_call_started(&mut self, task_id: &str, no: u64, index: usize) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(c) = task
            .batch
            .as_ref()
            .filter(|b| b.no == no)
            .and_then(|b| b.calls.get(index))
        else {
            return;
        };
        let id = c.card_id.clone();
        if let Some(card) = task.card_mut(&id) {
            card.status = CardStatus::Running;
            card.detail = None;
            card.started_at = Some(crate::taskstore::now_ms());
        }
        self.send_cards(task_id, &[id]);
    }

    /// The time left of a command changed: its card, if its call is still
    /// running, shows the moment it ends.
    fn on_proc_ends(&mut self, task_id: &str, card_id: &str, ends_at: Option<i64>) {
        let Some(card) = self
            .tasks
            .get_mut(task_id)
            .and_then(|t| t.card_mut(card_id))
            .filter(|c| c.status == CardStatus::Running)
        else {
            return;
        };
        if card.ends_at == ends_at {
            return;
        }
        card.ends_at = ends_at;
        self.send_cards(task_id, &[card_id.to_owned()]);
    }

    /// A background command ended after its call finished: its card says
    /// how, in one more `cards` update.
    fn on_process_ended(&mut self, task_id: &str, card_id: &str) {
        let Some(text) = self.procs.card_text(card_id) else {
            return;
        };
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(card) = task.card_mut(card_id) else {
            return;
        };
        // While the call runs, its outcome sets the detail.
        if card.status == CardStatus::Running {
            return;
        }
        let kind = card.detail.as_ref().map_or(DetailKind::Text, |d| d.kind);
        card.detail = mapping::text_detail(kind, &text);
        self.send_cards(task_id, &[card_id.to_string()]);
    }

    fn on_call_finished(&mut self, task_id: &str, no: u64, index: usize, outcome: Outcome) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(c) = task
            .batch
            .as_mut()
            .filter(|b| b.no == no)
            .and_then(|b| b.calls.get_mut(index))
        else {
            return;
        };
        let id = c.card_id.clone();
        if let Some(step) = outcome.step {
            task.step_cards.insert(step, id.clone());
            if task.step_cards.len() > MAX_CARDS {
                let oldest = task.step_cards.keys().min().copied();
                oldest.into_iter().for_each(|k| {
                    task.step_cards.remove(&k);
                });
            }
        }
        c.outcome = Some(outcome.clone());
        // A command's card says how it ended, then its last output.
        let ending = matches!(
            outcome.tool.as_str(),
            "proc.run" | "proc.restart" | "proc.shell"
        )
        .then(|| self.procs.card_text(&id))
        .flatten();
        if let Some(card) = task.card_mut(&id) {
            mapping::apply_outcome(card, &outcome);
            if let Some(t) = ending {
                let kind = if outcome.status == Status::Error {
                    DetailKind::Error
                } else {
                    DetailKind::Text
                };
                card.detail = mapping::text_detail(kind, &t);
            }
        }
        self.send_cards(task_id, &[id]);
    }

    fn on_batch_done(&mut self, task_id: &str, no: u64) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(batch) = task.batch.take_if(|b| b.no == no) else {
            return;
        };
        self.extras.forget_task(task_id);
        if task.tab < 0 {
            task.batch = Some(batch);
            self.program_batch_done(task_id);
            return;
        }
        if task.ended() {
            task.batch = Some(batch);
            self.mark_not_run(
                task_id,
                CardStatus::Failed,
                "Not run, because the task ended.",
            );
            self.tasks.get_mut(task_id).into_iter().for_each(|t| {
                t.batch = None;
                t.phase = Phase::Idle;
            });
            return;
        }
        let cards: Vec<String> = batch.calls.iter().map(|c| c.card_id.clone()).collect();
        let outcomes: Vec<Outcome> = batch
            .calls
            .iter()
            .filter_map(|c| c.outcome.clone())
            .collect();
        if outcomes.len() != batch.calls.len() {
            // Only a stop leaves calls without outcome, and a stop ends the
            // task; nothing to send.
            task.phase = Phase::Idle;
            return;
        }
        if task.steps >= MAX_STEPS {
            task.pause_after_send = Some(STEP_LIMIT_REASON.to_owned());
        }
        let spoke = batch.user_spoke_running;
        let preamble = self.results_preamble(task_id);
        let body_chars = self.body_chars_of_task(task_id);
        // Long results may go as files (the user's setting); `shown` is
        // what the AI is told, `outcomes` the results in full.
        let (shown, converted) = self.long_results_to_files(task_id, &cards, &outcomes);
        let mut text = mapping::results_text_sized(
            &shown,
            self.shared.ai_home.as_deref(),
            (&preamble.0, &preamble.1),
            self.safety.mask_secrets,
            body_chars,
        );
        let mut inline = (!converted.is_empty()).then(|| {
            mapping::results_text_sized(
                &outcomes,
                self.shared.ai_home.as_deref(),
                (&preamble.0, &preamble.1),
                self.safety.mask_secrets,
                body_chars,
            )
        });
        if spoke {
            text = format!("{BEFORE_USER_LINE}\n\n{text}");
            inline = inline.map(|t| format!("{BEFORE_USER_LINE}\n\n{t}"));
        }
        // What each result looked like as typed, for the control server.
        let home = self.shared.ai_home.as_deref();
        let typed: Vec<(String, String)> = batch
            .calls
            .iter()
            .zip(&shown)
            .map(|(c, o)| {
                let shown = mapping::shown_body(o, home, self.safety.mask_secrets);
                (
                    c.card_id.clone(),
                    galamay_protocol::text::result_body_within(&shown, None, body_chars),
                )
            })
            .collect();
        self.tasks.get_mut(task_id).into_iter().for_each(|t| {
            t.typed.extend_from_slice(&typed);
            let over = t.typed.len().saturating_sub(MAX_TYPED_RESULTS);
            t.typed.drain(..over);
        });
        let ids: Vec<&str> = cards.iter().map(String::as_str).collect();
        let attachments = self.attach.for_calls(task_id, &ids);
        let inline = inline.map(|t| {
            let files = attachments
                .iter()
                .filter(|a| !converted.contains(&a.name))
                .cloned()
                .collect();
            (t, files)
        });
        // Calls the AI sent while these ran go next; both results are
        // typed together once they end.
        if let Some(t) = self.tasks.get_mut(task_id).filter(|t| t.queued.is_some()) {
            t.carry = Some((format!("{text}\n\n{QUEUED_LINE}"), attachments));
            t.phase = Phase::Idle;
            self.start_queued(task_id);
            return;
        }
        self.queue_send_full(task_id, text, attachments, inline);
    }

    /// The user's notes of the granted folders for the start of a new chat,
    /// as the block the extension puts once with the first instructions
    /// (section 6, "Folder notes"): `None` when the user turned it off or no
    /// folder has notes. Secrets are masked as in any result.
    fn notes_section(&self) -> Option<String> {
        if !self.safety.notes_in_new_chats {
            return None;
        }
        let mut notes = self.node.folder_notes();
        if self.safety.mask_secrets {
            for (_, text) in &mut notes {
                if let Some(m) =
                    crate::mask::mask_for_chat(text, true, galamay_protocol::text::MAX_BODY_CHARS)
                {
                    *text = m;
                }
            }
        }
        crate::notes::notes_block(&notes)
    }

    /// With "long results as a file" on, a result whose text is longer than
    /// [`LONG_RESULT_CHARS`] is attached as a text file and its place in the
    /// message holds a short summary instead (what it is, its size, the
    /// first lines). Returns the results as the AI will be told them and the
    /// names of the files made. Nothing changes when the setting is off, the
    /// site has no way to attach, the file is too big or the message is
    /// full: the result stays in the message.
    fn long_results_to_files(
        &self,
        task_id: &str,
        cards: &[String],
        outcomes: &[Outcome],
    ) -> (Vec<Outcome>, Vec<String>) {
        let mut out = outcomes.to_vec();
        let mut names = Vec::new();
        let can = self
            .tasks
            .get(task_id)
            .and_then(|t| self.tabs.get(&t.tab))
            .is_none_or(|t| t.can_attach);
        if !self.attach_settings.long_results_as_file || !can {
            return (out, names);
        }
        let home = self.shared.ai_home.as_deref();
        let ids: Vec<&str> = cards.iter().map(String::as_str).collect();
        for ((i, o), slot) in outcomes.iter().enumerate().zip(out.iter_mut()) {
            if matches!(o.status, Status::Blocked) {
                continue;
            }
            let full = mapping::shown_body(o, home, self.safety.mask_secrets);
            let chars = full.chars().count();
            if chars <= LONG_RESULT_CHARS
                || self.attach.count_for(task_id, &ids) >= galamay_protocol::wire::MAX_ATTACHMENTS
            {
                continue;
            }
            let stem = format!("{}-result", o.tool.replace('.', "-"));
            let bytes = full.len() as u64;
            let Ok(a) = self.attach.add(
                task_id,
                cards.get(i).map_or("", String::as_str),
                crate::attach::NewFile {
                    stem,
                    mime: "text/plain".into(),
                    ext: Some("txt".into()),
                    bytes: full.clone().into_bytes(),
                },
            ) else {
                continue;
            };
            let first: String = full.lines().take(6).collect::<Vec<_>>().join("\n");
            let first: String = first.chars().take(600).collect();
            slot.body = format!(
                "The result of {} is long ({chars} characters, {}). All of it is attached to this message as {}; read it there. The first lines:\n{first}",
                o.tool,
                crate::attach::size_words(bytes),
                a.name
            );
            names.push(a.name);
        }
        (out, names)
    }

    fn on_user_message(&mut self, re: &MessageId, tab_id: TabId, text: String, own: bool) {
        let now = self.now();
        let by_galamay = self.heard_user_message(tab_id, &text, own);
        let Some(tab) = self.tabs.get_mut(&tab_id).filter(|t| !t.closed) else {
            self.reply_error(
                re,
                ErrorCode::UnknownTab,
                "This tab has not been reported with chat_ready.",
            );
            return;
        };
        tab.touched = now;
        tab.lost_since = None;
        // Galamay's own words are not the user's last message.
        if !by_galamay {
            tab.last_user_message = Some(text);
            tab.last_user_at = Some(crate::taskstore::now_ms());
        }
        let Some(task_id) = tab.open_task.clone() else {
            return;
        };
        let Some(task) = self.tasks.get_mut(&task_id) else {
            return;
        };
        // A message Galamay sent by itself is not the user's act in any
        // phase: it closes no approval, moves no command and lets no task go
        // on. Results on their way are not taken for answered by the reply to
        // it.
        if by_galamay {
            if task.phase == Phase::Delivering {
                task.spoke_since_send = true;
            }
            return;
        }
        if task.state == TaskState::Paused {
            task.steps = 0;
            task.format_errors = 0;
            task.phase = Phase::Idle;
            task.held = None;
            self.set_state(&task_id, TaskState::Running, None);
            return;
        }
        match task.phase {
            Phase::Approving => self.cancel_for_user(&task_id),
            Phase::Planning => task.batch.iter_mut().for_each(|b| b.user_spoke = true),
            // A command waiting in the foreground goes on in the background,
            // so the step ends and the AI hears of the message. Nothing
            // else is interrupted: the results still go to the chat, saying
            // they belong to the calls made before this message.
            Phase::Running => {
                task.batch
                    .iter_mut()
                    .for_each(|b| b.user_spoke_running = true);
                self.procs.to_background_task(&task_id);
                self.stop_waiting(&task_id);
            }
            Phase::Delivering => task.spoke_since_send = true,
            Phase::Idle => {}
        }
    }

    fn on_chat_ready(
        &mut self,
        tab_id: TabId,
        chat: String,
        state: AdapterState,
        site: &str,
        no_id: Option<bool>,
    ) {
        let now = self.now();
        let tab = self
            .tabs
            .entry(tab_id)
            .or_insert_with(|| Tab::new(state, chat.clone(), now));
        tab.state = state;
        tab.present = true;
        tab.closed = false;
        tab.lost_since = None;
        tab.touched = now;
        if tab.chat != chat {
            // A new conversation in this tab (section 3, `chat_ready`): the
            // open task ends, and with it any approval it waits for.
            let left = std::mem::replace(&mut tab.chat, chat);
            tab.mode = None;
            tab.model = None;
            tab.hidden = false;
            tab.last_assistant = None;
            tab.last_assistant_at = None;
            let open = tab.open_task.clone();
            self.question_chat_changed(tab_id, &left, no_id);
            if let Some(task_id) = open {
                self.end_task(&task_id, TaskState::Stopped, Some(NEW_CHAT_REASON.into()));
            }
            self.release_chat(&left);
        }
        // The tab's task, its cards and any waiting approval went out right
        // after `welcome` (`sync_session`); nothing is sent again here.
        let open = self.tabs.get(&tab_id).and_then(|t| t.open_task.clone());
        // The instructions may hold a line for this site.
        self.tabs
            .get_mut(&tab_id)
            .into_iter()
            .for_each(|t| t.site = Some(site.to_owned()));
        if state == AdapterState::Ready {
            self.send_instructions(tab_id);
        }
        let chat = self.tabs.get(&tab_id).map(|t| t.chat.clone());
        chat.into_iter()
            .for_each(|chat| self.send_processes(&chat, true));
        if let Some(task_id) = &open {
            self.flush_send(task_id);
        }
        self.evict_tabs();
        self.shared.emit(EngineEvent::ChatsChanged {});
    }

    /// The instruction block for the chat the tab shows: the block every
    /// chat gets, with the user's instruction files and the list of skills
    /// in a block of their own before its last line.
    fn chat_instructions(&self, tab: TabId) -> String {
        let chat = self
            .tabs
            .get(&tab)
            .map(|t| t.chat.clone())
            .unwrap_or_default();
        self.shared.workstyle.text_for_chat(
            &self.instructions,
            &chat,
            &self.label_of(tab),
            self.safety.mask_secrets,
            &format!(
                "{}{}",
                if self.commands_on {
                    crate::mycommands::block(&self.my_commands.list())
                } else {
                    String::new()
                },
                if self.hooks.may_refuse() {
                    crate::hooks::INSTRUCTION_LINE
                } else {
                    ""
                },
            ),
        )
    }

    /// Which chat the tab shows, as people read it.
    fn label_of(&self, tab: TabId) -> ChatLabel {
        match self.tabs.get(&tab) {
            Some(t) => ChatLabel {
                chat: t.chat.clone(),
                site: t.site.clone(),
                site_name: t.site_name.clone(),
                title: t.title.clone(),
                model: t.model.clone(),
            },
            None => ChatLabel::default(),
        }
    }

    /// Records the tab's site and title from `chat_ready` or `chat_title`,
    /// and carries them to its open task and the task's later journal rows.
    fn set_chat_label(
        &mut self,
        tab_id: TabId,
        site: Option<String>,
        site_name: Option<String>,
        title: Option<String>,
    ) {
        let Some(tab) = self.tabs.get_mut(&tab_id) else {
            return;
        };
        tab.site = site;
        tab.site_name = site_name;
        tab.title = title.filter(|t| !t.trim().is_empty());
        self.shared.emit(EngineEvent::ChatsChanged {});
        self.carry_label(tab_id);
    }

    /// Carries what is known of the tab's chat to its open task and the
    /// task's later journal rows.
    fn carry_label(&mut self, tab_id: TabId) {
        let label = self.label_of(tab_id);
        let Some(task_id) = self.tabs.get(&tab_id).and_then(|t| t.open_task.clone()) else {
            return;
        };
        let Some(task) = self.tasks.get_mut(&task_id) else {
            return;
        };
        if task.chat == label {
            return;
        }
        task.chat = label.clone();
        let _ = self.node.set_task_chat(&task_id, label.clone());
        let (tab, goal, state, reason) =
            (task.tab, task.goal.clone(), task.state, task.reason.clone());
        self.record_task(&task_id, tab, &goal, state, reason.as_deref(), Some(&label));
        self.shared.emit(EngineEvent::Task {
            task: task_id,
            tab,
            state,
            reason,
            goal,
            chat: label,
        });
    }

    /// What every results message starts with: the local time, when the
    /// setting gives it, and the chat's process news (section 5).
    fn results_preamble(&self, task_id: &str) -> (String, String) {
        let settings = self.procs.settings();
        let time = if self.commands_on
            && settings.local_time == crate::procs::LocalTime::WhileCommandsOn
        {
            crate::procs::local_time_line()
        } else {
            String::new()
        };
        let chat = self
            .tasks
            .get(task_id)
            .and_then(|t| self.tabs.get(&t.tab))
            .map(|t| t.chat.clone());
        let news = chat.and_then(|c| self.procs.news(&c)).unwrap_or_default();
        (time, news)
    }

    /// Sends the chat's processes to each tab showing it (`processes`).
    /// `only_if_any`: nothing goes out for a chat without processes.
    fn send_processes(&mut self, chat: &str, only_if_any: bool) {
        if chat.is_empty() || (only_if_any && !self.procs.has_processes(chat)) {
            return;
        }
        let tabs: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.present && !t.closed && t.chat == chat)
            .map(|(id, _)| *id)
            .collect();
        let list = self.procs.entries(chat);
        for tab in tabs {
            let _ = self.send(EngineMessage::Processes {
                tab,
                chat: chat.to_owned(),
                list: list.clone(),
            });
        }
    }

    /// Right after `welcome`: makes the extension's view of tasks the
    /// engine's, without being asked (section 3, "After welcome"). A
    /// `task_state` for every open task and for the most recently changed
    /// ended ones (at most [`MAX_SYNC_ENDED`]), whether this run of the
    /// engine ran them or the task record remembers them from an earlier
    /// run; the cards of each task this run holds, and the approval of each
    /// task still waiting for one, all its parts; then `synced`. Only
    /// messages go out: nothing is run, decided or sent to the chat again.
    fn sync_session(&mut self) {
        let mut listed: Vec<(String, TabId, TaskState, Option<String>)> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for t in self.tasks.values().filter(|t| !t.ended()) {
            seen.insert(t.id.clone());
            if t.tab < 0 {
                continue;
            }
            listed.push((t.id.clone(), t.tab, t.state, t.reason.clone()));
        }
        // The task record holds this run's tasks and earlier runs', newest
        // first; this run's own state of a task wins over the record.
        let mut known = self.shared.task_store().all();
        known.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.task.cmp(&a.task)));
        let mut ended = 0usize;
        let from_memory = self
            .ended
            .iter()
            .rev()
            .filter_map(|id| self.tasks.get(id))
            .map(|t| (t.id.clone(), t.tab, t.state, t.reason.clone()));
        let from_record = known.into_iter().map(|r| match self.tasks.get(&r.task) {
            Some(t) => (t.id.clone(), t.tab, t.state, t.reason.clone()),
            None => (r.task, r.tab, r.state, r.reason),
        });
        let rest: Vec<_> = from_record.chain(from_memory).collect();
        for (id, tab, state, reason) in rest {
            if tab < 0 || seen.contains(&id) {
                continue;
            }
            let open = matches!(
                state,
                TaskState::Running | TaskState::WaitingApproval | TaskState::Paused
            );
            if !open {
                if ended >= MAX_SYNC_ENDED {
                    continue;
                }
                ended += 1;
            }
            seen.insert(id.clone());
            listed.push((id, tab, state, reason));
        }
        let count = listed.len() as u64;
        // The mode first, so the approvals that follow are read with it.
        let mut out = vec![
            EngineMessage::Mode {
                re: None,
                mode: self.mode,
            },
            self.settings_message(),
        ];
        for (id, tab, state, reason) in listed {
            let activity = self.tasks.get(&id).map(|t| self.activity_of(t));
            out.push(EngineMessage::TaskState {
                tab,
                task: id.clone(),
                state,
                reason,
                by_user: false,
                activity,
                todo: self.todos.for_wire(&id, self.safety.mask_secrets),
            });
            let Some(task) = self.tasks.get(&id) else {
                continue;
            };
            out.extend(frames::card_messages(tab, &id, &task.cards));
            if task.phase == Phase::Approving {
                let calls = Self::undecided_previews(task);
                if !calls.is_empty() {
                    let access = Some(self.ceiling_of_tab(tab).access);
                    out.extend(frames::approval_messages_for(tab, &id, &calls, access));
                }
            }
        }
        out.push(EngineMessage::Synced { tasks: count });
        // All of it takes one place in the send queue, however many frames
        // it is: the history may be far larger than the queue, and a
        // session must not be dropped as slow before it could read it.
        let frames: Vec<String> = out
            .into_iter()
            .filter_map(|m| self.encode(m).map(|(_, text)| text))
            .collect();
        let _ = self.push(Outbound::Batch(frames));
    }

    fn evict_tabs(&mut self) {
        if self.tabs.len() <= MAX_TABS {
            return;
        }
        let mut idle: Vec<(Duration, TabId)> = self
            .tabs
            .iter()
            .filter(|(id, t)| **id >= 0 && t.open_task.is_none() && !t.present)
            .map(|(id, t)| (t.touched, *id))
            .collect();
        idle.sort();
        let extra = self.tabs.len() - MAX_TABS;
        for (_, id) in idle.into_iter().take(extra) {
            let gone = self.tabs.remove(&id);
            gone.into_iter().for_each(|t| self.release_chat(&t.chat));
        }
    }

    /// A chat that no tab shows any more: the node forgets which files the
    /// chat last saw (section 6, "Files that changed since the AI read
    /// them").
    fn release_chat(&self, chat: &str) {
        if !chat.is_empty() && !self.tabs.values().any(|t| t.chat == chat) {
            self.node.forget_chat(chat);
        }
    }

    fn on_chat_closed(&mut self, re: &MessageId, tab_id: TabId) {
        let Some(tab) = self.tabs.get_mut(&tab_id).filter(|t| !t.closed) else {
            self.reply_error(
                re,
                ErrorCode::UnknownTab,
                "This tab has not been reported with chat_ready.",
            );
            return;
        };
        tab.closed = true;
        tab.present = false;
        tab.hidden = false;
        tab.lost_since = None;
        let open = tab.open_task.clone();
        self.question_tab_gone(tab_id);
        if let Some(task_id) = open {
            self.end_task(
                &task_id,
                TaskState::Stopped,
                Some("The chat tab was closed.".into()),
            );
        }
        self.shared.emit(EngineEvent::ChatsChanged {});
    }

    /// Stops one running call of a connected server: it is cancelled, the
    /// task goes on and the AI reads in the call's result that the user
    /// stopped it. Other calls are refused (a command has `proc.stop`).
    fn stop_call(&mut self, task_id: &str, call_id: &str) -> Result<(), EngineError> {
        let Some(task) = self.tasks.get(task_id) else {
            return Err(EngineError::UnknownTask(quoted(task_id, 64)));
        };
        let call = task
            .batch
            .as_ref()
            .filter(|_| task.phase == Phase::Running)
            .and_then(|b| b.calls.iter().find(|c| c.call.id.as_str() == call_id))
            .filter(|c| c.outcome.is_none())
            .filter(|c| {
                c.call
                    .tool
                    .starts_with(galamay_protocol::tools::SERVER_TOOL_PREFIX)
            });
        let Some(c) = call else {
            return Err(EngineError::Refused(format!(
                "the call `{}` is not a running call of a connected server",
                quoted(call_id, 64)
            )));
        };
        c.call_stop.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Continue on a paused task: it goes on as after a user message, and
    /// results held back are typed again.
    fn resume_task(&mut self, task_id: &str) -> Result<(), EngineError> {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return Err(EngineError::UnknownTask(quoted(task_id, 64)));
        };
        if task.ended() || task.state != TaskState::Paused {
            return Err(EngineError::Refused("the task is not paused".into()));
        }
        task.steps = 0;
        task.format_errors = 0;
        task.phase = Phase::Idle;
        let held = task.held.take();
        if task.tab < 0 {
            self.program_continued();
        }
        self.set_state(task_id, TaskState::Running, None);
        if let Some((text, files)) = held {
            self.queue_send_with(task_id, text, files);
        }
        Ok(())
    }

    /// Updates a running call's card with its time limit or progress.
    fn on_call_progress(
        &mut self,
        task_id: &str,
        no: u64,
        index: usize,
        limit_secs: Option<u64>,
        progress: Option<CardProgress>,
    ) {
        let Some(task) = self.tasks.get_mut(task_id) else {
            return;
        };
        let Some(id) = task
            .batch
            .as_ref()
            .filter(|b| b.no == no)
            .and_then(|b| b.calls.get(index))
            .filter(|c| c.outcome.is_none())
            .map(|c| c.card_id.clone())
        else {
            return;
        };
        let Some(card) = task.card_mut(&id) else {
            return;
        };
        if let Some(secs) = limit_secs {
            let secs = i64::try_from(secs).unwrap_or(i64::MAX / 2_000);
            card.ends_at =
                Some(crate::taskstore::now_ms().saturating_add(secs.saturating_mul(1000)));
        }
        if progress.is_some() {
            card.progress = progress;
        }
        self.send_cards(task_id, &[id]);
    }

    /// The settings the extension shows or follows, as they are now.
    fn settings_message(&self) -> EngineMessage {
        EngineMessage::Settings {
            long_results_as_file: self.attach_settings.long_results_as_file,
            ai_attachments: self.attach_settings.ai_attachments,
            prompts: self.prompts.list(),
            language: self.language.clone(),
        }
    }

    /// What Galamay is doing for `t` now, in plain words.
    fn activity_of(&self, t: &Task) -> Activity {
        let a = |kind, text: String| Activity {
            kind,
            text,
            why: None,
        };
        if t.ended() {
            return a(
                ActivityKind::Ended,
                t.reason.clone().unwrap_or_else(|| "The task ended.".into()),
            );
        }
        if t.state == TaskState::Paused {
            let why = t.reason.clone().unwrap_or_else(|| "Paused.".into());
            let what = if t.tab < 0 {
                "Press Continue to let the program go on."
            } else if t.held.is_some() {
                "Press Continue to type the results again, or send a message in the chat."
            } else {
                "Press Continue, or send a message in the chat, to let the task go on."
            };
            return a(ActivityKind::Paused, format!("{why} {what}"));
        }
        let queued = if t.queued.is_some() {
            " Calls from the AI's later reply run after these."
        } else {
            ""
        };
        let activity = match t.phase {
            Phase::Planning => a(ActivityKind::Planning, "Checking the AI's calls.".into()),
            Phase::Approving => {
                a(ActivityKind::WaitingApproval, "Waiting for your approval.".into())
            }
            Phase::Running => {
                let (k, m, summary) = t.batch.as_ref().map_or((0, 0, String::new()), |b| {
                    let m = b.calls.len();
                    let k = b
                        .calls
                        .iter()
                        .filter(|c| c.outcome.is_some())
                        .count()
                        .min(m.saturating_sub(1));
                    let summary = b
                        .calls
                        .get(k)
                        .and_then(|c| t.cards.iter().find(|card| card.id == c.card_id))
                        .map(|card| card.summary.clone())
                        .unwrap_or_default();
                    (k + 1, m, summary)
                });
                a(
                    ActivityKind::Running,
                    format!("Running call {} of {m}: {summary}.{queued}", k.min(m)),
                )
            }
            Phase::Delivering => match t.send.as_ref() {
                Some(s) if s.sent_at.is_some() => {
                    a(ActivityKind::TypingResults, "Typing the results into the chat.".into())
                }
                Some(s) if s.failures > 0 => a(
                    ActivityKind::WaitingForChat,
                    "The last try to type the results did not work; Galamay tries again shortly."
                        .into(),
                ),
                _ => a(
                    ActivityKind::WaitingForChat,
                    "The results wait until the chat is free: the AI may still be writing, or a file you attached may still be in the message box. Galamay types them then."
                        .into(),
                ),
            },
            Phase::Idle if t.tab < 0 => a(
                ActivityKind::WaitingForAi,
                "Waiting for the program's next call.".into(),
            ),
            Phase::Idle => a(ActivityKind::WaitingForAi, "Waiting for the AI's reply.".into()),
        };
        activity.with_tab_hidden(self.tabs.get(&t.tab).is_some_and(|tab| tab.hidden))
    }

    /// Tells both surfaces when what Galamay does for a task changed.
    fn report_activities(&mut self) {
        let mut changed = Vec::new();
        for t in self.tasks.values() {
            if t.ended()
                && t.activity
                    .as_ref()
                    .is_some_and(|a| a.kind == ActivityKind::Ended)
            {
                continue;
            }
            let now = self.activity_of(t);
            if t.activity.as_ref() != Some(&now) {
                changed.push((t.id.clone(), t.tab, t.state, t.reason.clone(), now));
            }
        }
        for (id, tab, state, reason, activity) in changed {
            self.tasks
                .get_mut(&id)
                .into_iter()
                .for_each(|t| t.activity = Some(activity.clone()));
            self.shared.note(
                "activity",
                Some(&id),
                Some(tab),
                &format!(
                    "task {id} is {}: {}",
                    crate::control::snake(&activity.kind),
                    activity.text
                ),
            );
            self.shared.emit(EngineEvent::Activity {
                task: id.clone(),
                tab,
                activity: activity.clone(),
            });
            let _ = self.send(EngineMessage::TaskState {
                tab,
                task: id,
                state,
                reason,
                by_user: false,
                activity: Some(activity),
                todo: None,
            });
        }
    }

    fn stop_task(&mut self, task_id: &str) -> Result<(), EngineError> {
        let Some(task) = self.tasks.get(task_id) else {
            return Err(EngineError::UnknownTask(quoted(task_id, 64)));
        };
        if !task.ended() {
            self.procs.stop_task(task_id);
            self.end_task(task_id, TaskState::Stopped, Some(STOPPED_REASON.into()));
            // Once more: the batch may have started one before it was told.
            self.procs.stop_task(task_id);
        } else if task.tab >= 0 {
            // It ended while the Stop was on its way. The user meant the work
            // in that chat; a message there since came after the Stop.
            let chat = task.chat.chat.clone();
            if !self
                .tasks
                .values()
                .any(|t| t.chat.chat == chat && !t.ended())
            {
                self.hold_chat(&chat);
            }
        }
        Ok(())
    }

    fn start_undo(&mut self, task_id: String, step: Option<u32>, reply: UndoReply) {
        let known = self.tasks.contains_key(&task_id);
        // Undo stops the task's commands first; what they changed is not
        // undone (the report says so for each).
        self.procs.stop_task(&task_id);
        if self.tasks.get(&task_id).is_some_and(|t| !t.ended()) {
            self.end_task(&task_id, TaskState::Stopped, Some(UNDONE_REASON.into()));
        }
        // Once more: the batch may have started one before it was told.
        self.procs.stop_task(&task_id);
        let node = self.node.clone();
        let gate = self.gate.clone();
        let tx = self.job_tx.clone();
        self.jobs.spawn_blocking(move || {
            let _gate = gate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let result = node
                .undo(&task_id, step)
                .and_then(|r| node.journal(&task_id).map(|journal| (r, journal)));
            let _ = tx.send(JobMsg::UndoFinished {
                task: task_id,
                known,
                result,
                reply,
            });
        });
    }

    fn on_undo_finished(
        &mut self,
        task_id: &str,
        known: bool,
        result: Result<(UndoReport, Vec<JournalEntry>), NodeError>,
        reply: UndoReply,
    ) {
        let outcome: Result<UndoReport, EngineError> = match result {
            Ok((report, journal)) => {
                let mut ids = Vec::new();
                if let Some(task) = self.tasks.get_mut(task_id) {
                    for row in journal.iter().filter(|r| r.status == StepStatus::Undone) {
                        let Some(card_id) = task.step_cards.get(&row.step).cloned() else {
                            continue;
                        };
                        if let Some(card) = task.card_mut(&card_id) {
                            if card.status != CardStatus::Undone {
                                card.status = CardStatus::Undone;
                                ids.push(card_id);
                            }
                        }
                    }
                }
                self.send_cards(task_id, &ids);
                Ok(report)
            }
            Err(NodeError::UnknownTask(_)) if known => Ok(UndoReport {
                task: task_id.to_owned(),
                restored: 0,
                failed: Vec::new(),
            }),
            Err(NodeError::UnknownTask(_)) => Err(EngineError::UnknownTask(quoted(task_id, 64))),
            Err(NodeError::Invalid(m)) => Err(EngineError::Refused(m)),
            Err(e) => Err(EngineError::Node(e)),
        };
        if let Ok(report) = &outcome {
            self.shared.emit(EngineEvent::UndoReport {
                task: report.task.clone(),
                restored: report.restored,
                failed: report.failed.clone(),
            });
        }
        match reply {
            UndoReply::Api(tx) => {
                let _ = tx.send(outcome);
            }
            UndoReply::Wire(re) => match outcome {
                Ok(report) => {
                    // At most 100 failures, shortened; the rest counted
                    // (section 3, "Frame size").
                    let (failed, more_failed) = frames::undo_failures(report.failed);
                    let _ = self.send(EngineMessage::UndoReport {
                        re,
                        task: report.task,
                        restored: u64::from(report.restored),
                        failed,
                        more_failed,
                    });
                }
                Err(e) => {
                    let code = match &e {
                        EngineError::UnknownTask(_) => ErrorCode::UnknownTask,
                        EngineError::Refused(_) => ErrorCode::BadMessage,
                        _ => ErrorCode::Internal,
                    };
                    self.reply_error(&re, code, e.to_string());
                }
            },
        }
    }

    // ------------------------------------------------------------------
    // Sessions

    fn on_session_lost(&mut self) {
        if self.session.take().is_none() {
            return;
        }
        self.changed();
        self.shared
            .note("link", None, None, "the extension disconnected");
        self.expire_probes(
            true,
            "The extension disconnected before it answered the probe.",
        );
        self.expire_says(true);
        self.expire_mode_asks(true);
        // Nothing of a chat page is known any more; the sites the extension
        // listed were for that session.
        self.shared.set_sites(Vec::new());
        let now = self.now();
        for (id, tab) in &mut self.tabs {
            tab.present = false;
            tab.hidden = false;
            // A program has no tab to come back to.
            if *id >= 0 && tab.open_task.is_some() && tab.lost_since.is_none() {
                tab.lost_since = Some(now);
            }
        }
        // Text sent without an answer is held and sent again, with the same
        // seq, once the tab is back; the extension never types a seq twice.
        for task in self.tasks.values_mut() {
            if let Some(send) = task.send.as_mut() {
                send.sent_at = None;
                send.latest = None;
            }
        }
        self.shared.emit(EngineEvent::Connection {
            connected: false,
            ext_version: None,
        });
        self.shared.emit(EngineEvent::ChatsChanged {});
    }

    fn handle(&mut self, msg: CoreMsg) {
        match msg {
            CoreMsg::SessionOpened {
                conn,
                tx,
                ext_version,
                say_now,
            } => {
                if let Some(old) = self.session.as_ref().map(|s| s.conn) {
                    if old != conn {
                        self.shared.conns().kill(old, KILL_REPLACED);
                    }
                    self.on_session_lost();
                }
                self.session = Some(Session {
                    conn,
                    tx,
                    ext_version: ext_version.clone(),
                    say_now,
                });
                // The app says when the extension must be updated.
                self.changed();
                self.shared.note(
                    "link",
                    None,
                    None,
                    &format!(
                        "the extension connected (version {})",
                        quoted(&ext_version, 40)
                    ),
                );
                self.shared.emit(EngineEvent::Connection {
                    connected: true,
                    ext_version: Some(ext_version),
                });
                self.sync_session();
            }
            CoreMsg::ConnClosed { conn } => {
                if self.session.as_ref().is_some_and(|s| s.conn == conn) {
                    self.on_session_lost();
                }
            }
            CoreMsg::Frame { conn, env } => {
                if self.session.as_ref().is_some_and(|s| s.conn == conn) {
                    self.on_frame(env);
                }
            }
            CoreMsg::Api(api) => self.on_api(api),
            CoreMsg::Shutdown { done } => {
                let _ = done.send(());
            }
        }
    }

    fn on_frame(&mut self, env: Envelope<ExtensionMessage>) {
        let re = env.id;
        if let Some(code) = self.of_a_program(&env.message) {
            self.reply_error(&re, code, "The extension has no such tab or task.");
            return;
        }
        match env.message {
            ExtensionMessage::ChatReady {
                tab,
                chat,
                state,
                provider,
                provider_name,
                title,
                can_attach,
                no_id,
            } => {
                self.on_chat_ready(tab, chat, state, &provider, no_id);
                self.tabs
                    .get_mut(&tab)
                    .into_iter()
                    .for_each(|t| t.can_attach = can_attach.unwrap_or(true));
                self.set_chat_label(tab, Some(provider), provider_name, title);
            }
            ExtensionMessage::ChatTitle { tab, chat, title } => {
                if self.tabs.get(&tab).is_some_and(|t| t.chat == chat) {
                    let (site, name) = self
                        .tabs
                        .get(&tab)
                        .map(|t| (t.site.clone(), t.site_name.clone()))
                        .unwrap_or_default();
                    self.set_chat_label(tab, site, name, Some(title));
                }
            }
            ExtensionMessage::ChatPage {
                tab,
                chat,
                hidden,
                mode,
                model,
            } => self.on_chat_page(tab, &chat, hidden, mode, model),
            ExtensionMessage::Sites { sites } => self.on_sites(sites),
            ExtensionMessage::PageModeResult {
                re: target,
                ok,
                mode,
                error,
            } => self.on_page_mode_result(&target, ok, mode, error),
            ExtensionMessage::ChatClosed { tab } => self.on_chat_closed(&re, tab),
            ExtensionMessage::UserMessage { tab, text, own } => {
                self.on_user_message(&re, tab, text, own);
            }
            ExtensionMessage::AssistantDone {
                tab,
                chat,
                turn,
                text,
                oversize,
                complete,
            } => {
                // `decode` guarantees exactly one of the two.
                let reply = match (&text, oversize) {
                    (Some(t), _) => Ok(t.as_str()),
                    (None, Some(o)) => Err(o),
                    (None, None) => return,
                };
                self.on_assistant_done(&re, tab, &chat, turn.get(), reply, complete);
            }
            ExtensionMessage::Delivery {
                re: target,
                ok,
                error,
            } => {
                self.on_delivery(&target, ok, error);
            }
            ExtensionMessage::Decision {
                task,
                calls,
                allow,
                remember,
            } => {
                if allow {
                    if let Some(call_id) = self.app_only_call(&task, &calls) {
                        self.reply_error(
                            &re,
                            ErrorCode::NotWaiting,
                            format!(
                                "Call `{}` shows what only the Galamay app may see, so it can be allowed only in the Galamay app. Nothing was decided.",
                                quoted(&call_id, 40)
                            ),
                        );
                        return;
                    }
                }
                if let Err(u) = self.decide(&task, &calls, allow, remember) {
                    self.reply_error(&re, u.code, u.error.to_string());
                }
            }
            ExtensionMessage::Resume { task } => {
                if let Err(e) = self.resume_task(&task) {
                    let code = match e {
                        EngineError::UnknownTask(_) => ErrorCode::UnknownTask,
                        _ => ErrorCode::NotWaiting,
                    };
                    self.reply_error(&re, code, e.to_string());
                }
            }
            ExtensionMessage::StopCall { task, call_id } => {
                if let Err(e) = self.stop_call(&task, &call_id) {
                    let code = match e {
                        EngineError::UnknownTask(_) => ErrorCode::UnknownTask,
                        _ => ErrorCode::NotWaiting,
                    };
                    self.reply_error(&re, code, e.to_string());
                }
            }
            ExtensionMessage::StopProcess { tab, process } => {
                let chat = self
                    .tabs
                    .get(&tab)
                    // A closed tab is never present.
                    .filter(|t| t.present)
                    .map(|t| t.chat.clone());
                let Some(chat) = chat else {
                    self.reply_error(&re, ErrorCode::UnknownTab, "That chat is not open.");
                    return;
                };
                if let Err(why) = self.procs.stop_in_chat(&process, &chat) {
                    self.reply_error(&re, ErrorCode::NotWaiting, why);
                }
            }
            ExtensionMessage::Stop { task } => {
                if let Err(e) = self.stop_task(&task) {
                    self.reply_error(&re, ErrorCode::UnknownTask, e.to_string());
                }
            }
            ExtensionMessage::Undo { task, step } => {
                let step = match step.map(u32::try_from) {
                    None => None,
                    Some(Ok(s)) => Some(s),
                    Some(Err(_)) => {
                        self.reply_error(
                            &re,
                            ErrorCode::BadMessage,
                            "There is no step with that number.",
                        );
                        return;
                    }
                };
                self.start_undo(task, step, UndoReply::Wire(re));
            }
            ExtensionMessage::GetAttachment {
                task,
                attachment,
                offset,
            } => match self.attach.part(&task, &attachment, offset) {
                Some((data, last)) => {
                    let _ = self.send(EngineMessage::AttachmentPart {
                        re: re.clone(),
                        task,
                        attachment,
                        offset,
                        data,
                        last,
                    });
                }
                None => self.reply_error(
                    &re,
                    ErrorCode::UnknownAttachment,
                    "Galamay no longer holds that file, or the offset is not the start of a part.",
                ),
            },
            ExtensionMessage::SetMode { mode } => {
                // The extension may only lower the mode (section 7,
                // "Approval modes"); asking for the mode in force is
                // answered with it.
                if mode > self.mode {
                    let message = format!(
                        "Only the Galamay app can raise the approval mode; the extension can only lower it toward Manual. The mode is still {}.",
                        self.mode.label()
                    );
                    self.reply_error(&re, ErrorCode::ModeRefused, message);
                } else {
                    self.keep_or_lower_mode(mode, ModeSource::Extension, Some(&re));
                }
            }
            ExtensionMessage::ProbeResult {
                re: target,
                tab,
                provider,
                ok,
                checks,
                busy,
                composer_chars,
                trace,
            } => self.on_probe_result(
                target.as_str(),
                tab,
                provider,
                (ok, checks, busy, composer_chars),
                trace,
            ),
            // Answered by the connection itself.
            ExtensionMessage::ClientInfo { .. }
            | ExtensionMessage::Pair { .. }
            | ExtensionMessage::PairShare { .. }
            | ExtensionMessage::PairConfirm { .. }
            | ExtensionMessage::Hello { .. }
            | ExtensionMessage::Prove { .. }
            | ExtensionMessage::Ping {} => {}
        }
    }

    /// Asks a tab's page what the extension finds on it.
    fn start_probe(
        &mut self,
        tab: TabId,
        trace: bool,
        reply: oneshot::Sender<Result<crate::probe::ProbeAnswer, EngineError>>,
    ) {
        if tab < 0 || !self.tabs.get(&tab).is_some_and(|t| !t.closed) {
            let _ = reply.send(Err(EngineError::UnknownTab(tab)));
            return;
        }
        let sent = self.now();
        match self.send(EngineMessage::Probe { tab, trace }) {
            Some(id) => {
                self.probes.insert(
                    id,
                    PendingProbe {
                        tab,
                        sent,
                        trace,
                        reply,
                    },
                );
            }
            None => {
                let _ = reply.send(Err(EngineError::NoAnswer(
                    "The extension is not connected, so the chat could not be probed.".into(),
                )));
            }
        }
    }

    fn on_probe_result(
        &mut self,
        target: &str,
        tab: TabId,
        provider: String,
        (ok, checks, busy, composer_chars): (
            bool,
            Vec<galamay_protocol::wire::ProbeCheck>,
            bool,
            u32,
        ),
        trace: Vec<galamay_protocol::wire::ProbeTraceEntry>,
    ) {
        // An answer to nothing asked (or asked too long ago) is dropped.
        let now = self.now();
        let Entry::Occupied(asked) = self.probes.entry(target.to_owned()) else {
            return;
        };
        if asked.get().tab != tab {
            return;
        }
        let p = asked.remove();
        let took = now.saturating_sub(p.sent);
        let report = crate::probe::ProbeReport {
            tab,
            provider,
            ok,
            checks,
            busy,
            composer_chars,
            took_ms: u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            at_ms: crate::taskstore::now_ms(),
        };
        self.shared.set_probe(report.clone());
        self.shared.note(
            "probe",
            None,
            Some(tab),
            &format!(
                "probe of tab {tab} ({}): {}, {} of {} checks found something",
                quoted(&report.provider, 40),
                if report.ok { "ok" } else { "not ok" },
                report.checks.iter().filter(|c| c.found > 0).count(),
                report.checks.len()
            ),
        );
        self.shared.emit(EngineEvent::ProbeReport {
            report: report.clone(),
        });
        // The trace goes to the caller that asked, and nowhere else. A trace
        // nobody asked for is dropped.
        let trace = if p.trace { trace } else { Vec::new() };
        let _ = p
            .reply
            .send(Ok(crate::probe::ProbeAnswer { report, trace }));
    }

    /// Ends every probe that has waited too long, or all of them.
    fn expire_probes(&mut self, all: bool, why: &str) {
        let now = self.now();
        let due: Vec<(String, PendingProbe)> = self
            .probes
            .extract_if(|_, p| all || now.saturating_sub(p.sent) >= crate::probe::PROBE_TIMEOUT)
            .collect();
        for (_, p) in due {
            self.shared.note(
                "probe",
                None,
                Some(p.tab),
                &format!("probe of tab {} got no answer", p.tab),
            );
            let _ = p.reply.send(Err(EngineError::NoAnswer(why.to_owned())));
        }
    }

    /// Ends every `say` that waited too long, or all of them.
    fn expire_says(&mut self, all: bool) {
        let now = self.now();
        let due: Vec<(String, PendingSay)> = self
            .says
            .extract_if(|_, s| all || now.saturating_sub(s.sent) >= DELIVERY_TIMEOUT)
            .collect();
        for (_, s) in due {
            self.shared.note(
                "control",
                None,
                Some(s.tab),
                &format!("the message {} sent to tab {} got no answer", s.who, s.tab),
            );
            let _ = s.reply.send(Err(EngineError::NoAnswer(
                "The extension did not answer, so it is not known whether the message was sent. Look at the chat before sending again."
                    .into(),
            )));
        }
    }

    /// Why a control client may not act on the chat of `tab` now: no
    /// session, an unknown tab, a chat that is busy or not ready, or a task
    /// that a message or a press would disturb. `nothing` finishes the
    /// sentence ("nothing was sent"). A message into a chat where a task
    /// works would reach the task as the user speaking: it would cancel
    /// calls waiting for approval, end a command's wait or let a paused task
    /// go on. A control client does none of that: it acts only while no task
    /// is open, or the open one waits for the AI's next reply.
    fn control_blocked(&self, tab: TabId, nothing: &str, what: &str) -> Option<EngineError> {
        let refused = |why: String| Some(EngineError::Refused(why));
        if self.session.is_none() {
            return refused(format!("The extension is not connected, so {nothing}."));
        }
        let Some(t) = self.tabs.get(&tab).filter(|t| t.present && !t.closed) else {
            return Some(EngineError::UnknownTab(tab));
        };
        match t.state {
            AdapterState::Ready => {}
            AdapterState::Busy => {
                return refused(format!(
                    "The chat is busy (chat_busy): the AI is still writing in this chat, so {nothing}. Try again when it has finished."
                ));
            }
            other => {
                return refused(format!(
                    "The chat is not ready ({}), so {nothing}.",
                    crate::control::snake(&other)
                ));
            }
        }
        let busy_task = t
            .open_task
            .as_ref()
            .and_then(|id| self.tasks.get(id))
            .filter(|task| !(task.state == TaskState::Running && task.phase == Phase::Idle));
        if let Some(task) = busy_task {
            let why = match (task.state, task.phase) {
                (TaskState::Paused, _) => {
                    format!(
                        "A task in this chat is paused; a {what} would disturb it, and only the user lets it go on."
                    )
                }
                (_, Phase::Approving) => {
                    format!(
                        "Calls in this chat wait for the user's approval; a {what} would disturb them."
                    )
                }
                _ => format!("A task is working in this chat; a {what} would interrupt it."),
            };
            let mut letters = nothing.chars();
            let first = letters.next().map(|c| c.to_ascii_uppercase());
            let nothing: String = first.into_iter().chain(letters).collect();
            return refused(format!("{why} {nothing}."));
        }
        None
    }

    /// Types a message into a chat as the user's own, for the control
    /// server. Nothing is sent when the chat is busy, not ready or typing
    /// results.
    /// Sends a `say` and returns its id; none when it was refused here, so
    /// nothing left the app.
    fn start_say(
        &mut self,
        tab: TabId,
        text: String,
        chat: Option<&str>,
        who: &'static str,
        now: bool,
        reply: oneshot::Sender<Result<SayOutcome, EngineError>>,
    ) -> Option<String> {
        if let Some(e) = self.control_blocked(tab, "nothing was sent", "message") {
            let _ = reply.send(Err(e));
            return None;
        }
        if chat.is_some_and(|c| self.tabs.get(&tab).is_none_or(|t| t.chat != c)) {
            let _ = reply.send(Err(EngineError::Refused(
                "The browser tab shows another chat now, so nothing was sent. Open the chat it belongs to and try again."
                    .into(),
            )));
            return None;
        }
        let mut typed = None;
        if who == BY_CONTROL {
            typed = self.typed_for_another(tab, &text);
            if typed.is_none() {
                let _ = reply.send(Err(EngineError::Refused(
                    "Galamay could not save its record of the message, so nothing was sent.".into(),
                )));
                return None;
            }
        }
        let chars = text.chars().count();
        let sent = self.now();
        match self.send(EngineMessage::Say {
            tab,
            text,
            chat: chat.map(str::to_owned),
            now,
        }) {
            Some(id) => {
                self.shared.note(
                    "control",
                    None,
                    Some(tab),
                    &format!("{who} sent {chars} characters into the chat of tab {tab}"),
                );
                self.says.insert(
                    id.clone(),
                    PendingSay {
                        tab,
                        who,
                        typed,
                        sent,
                        reply,
                    },
                );
                Some(id)
            }
            None => {
                if let Some(typed) = typed {
                    self.not_typed_for_another(&typed);
                }
                let _ = reply.send(Err(EngineError::Refused(
                    "Galamay could not queue the message for the extension, so nothing was sent."
                        .into(),
                )));
                None
            }
        }
    }

    /// Asks a chat's page to press the site's mode switch, for the control
    /// server. Only a chat that is free for a control client (see
    /// `control_blocked`); the page checks the rest.
    fn start_page_mode(
        &mut self,
        tab: TabId,
        mode: SiteMode,
        any_chat: bool,
        reply: oneshot::Sender<Result<SiteMode, EngineError>>,
    ) {
        if let Some(e) = self.control_blocked(tab, "the mode was not changed", "mode switch") {
            let _ = reply.send(Err(e));
            return;
        }
        let sent = self.now();
        match self.send(EngineMessage::SetPageMode {
            tab,
            mode,
            any_chat,
        }) {
            Some(id) => {
                self.shared.note(
                    "control",
                    None,
                    Some(tab),
                    &format!(
                        "a control client asked the chat of tab {tab} to switch to {}",
                        mode.as_str()
                    ),
                );
                self.mode_asks.insert(
                    id,
                    PendingMode {
                        tab,
                        mode,
                        sent,
                        reply,
                    },
                );
            }
            None => {
                let _ = reply.send(Err(EngineError::Refused(
                    "Galamay could not queue the request for the extension, so the mode was not changed."
                        .into(),
                )));
            }
        }
    }

    fn on_page_mode_result(
        &mut self,
        target: &MessageId,
        ok: bool,
        mode: Option<SiteMode>,
        error: Option<String>,
    ) {
        let Some(ask) = self.mode_asks.remove(target.as_str()) else {
            return;
        };
        let tab = ask.tab;
        // What the page reported is what the app shows from now on.
        if let Some(m) = mode {
            if let Some(t) = self.tabs.get_mut(&tab) {
                if t.mode != Some(m) {
                    t.mode = Some(m);
                    self.shared.emit(EngineEvent::ChatsChanged {});
                }
            }
        }
        if ok && mode.is_none_or(|m| m == ask.mode) {
            self.shared.note(
                "control",
                None,
                Some(tab),
                &format!("the chat of tab {tab} is in {} mode", ask.mode.as_str()),
            );
            let _ = ask.reply.send(Ok(ask.mode));
            return;
        }
        let why = error.unwrap_or_else(|| {
            format!(
                "The page did not show {} mode after the switch was pressed.",
                ask.mode.as_str()
            )
        });
        self.shared.note(
            "control",
            None,
            Some(tab),
            &format!(
                "the chat of tab {tab} did not switch to {}: {}",
                ask.mode.as_str(),
                quoted(&why, 120)
            ),
        );
        let _ = ask.reply.send(Err(EngineError::Refused(format!(
            "The mode was not changed: {why}"
        ))));
    }

    /// Ends every mode request that waited too long, or all of them.
    fn expire_mode_asks(&mut self, all: bool) {
        let now = self.now();
        let due: Vec<(String, PendingMode)> = self
            .mode_asks
            .extract_if(|_, m| all || now.saturating_sub(m.sent) >= DELIVERY_TIMEOUT)
            .collect();
        for (_, m) in due {
            let _ = m.reply.send(Err(EngineError::NoAnswer(
                "The extension did not answer, so it is not known whether the mode changed. Look at the chat page."
                    .into(),
            )));
        }
    }

    fn on_chat_page(
        &mut self,
        tab_id: TabId,
        chat: &str,
        hidden: bool,
        mode: Option<SiteMode>,
        model: Option<String>,
    ) {
        let Some(tab) = self
            .tabs
            .get_mut(&tab_id)
            .filter(|t| t.chat == chat && !t.closed)
        else {
            return;
        };
        // A report without a name says nothing about it: the last one stands.
        let model = model.filter(|m| tab.model.as_ref() != Some(m));
        if tab.hidden == hidden && tab.mode == mode && model.is_none() {
            return;
        }
        tab.hidden = hidden;
        tab.mode = mode;
        let changed = model.map(|to| (tab.model.replace(to.clone()), to));
        self.shared.emit(EngineEvent::ChatsChanged {});
        if let Some((from, to)) = changed {
            self.carry_label(tab_id);
            if let Some(from) = from {
                self.model_changed(tab_id, &from, &to);
            }
        }
    }

    /// The page shows another model than before. For a task that runs, the
    /// app is told, and with the user's setting the task pauses: at once when
    /// no step is in progress, else once the step's results are in the chat.
    fn model_changed(&mut self, tab_id: TabId, from: &str, to: &str) {
        let Some(task_id) = self.tabs.get(&tab_id).and_then(|t| t.open_task.clone()) else {
            return;
        };
        let Some(phase) = self
            .tasks
            .get(&task_id)
            .filter(|t| !t.ended() && t.state != TaskState::Paused)
            .map(|t| t.phase)
        else {
            return;
        };
        let words = format!("The model changed from {from} to {to}.");
        self.shared.note(
            "task",
            Some(&task_id),
            Some(tab_id),
            &format!("task {task_id} on tab {tab_id}: {words}"),
        );
        self.shared.emit(EngineEvent::Warning {
            message: words.clone(),
        });
        if !self.safety.pause_on_model_change {
            return;
        }
        if phase == Phase::Idle {
            self.pause(&task_id, words);
        } else {
            self.tasks
                .get_mut(&task_id)
                .into_iter()
                .for_each(|t| t.pause_after_send = Some(words.clone()));
        }
    }

    fn on_sites(&mut self, sites: Vec<galamay_protocol::wire::SiteEntry>) {
        let mut seen = std::collections::HashSet::new();
        let sites: Vec<_> = sites
            .into_iter()
            .filter(|s| seen.insert(s.id.clone()))
            .collect();
        self.shared.set_sites(sites);
        self.shared.emit(EngineEvent::ChatsChanged {});
    }

    fn say_answered(&mut self, say: PendingSay, ok: bool, error: Option<String>) {
        let (tab, who) = (say.tab, say.who);
        if ok {
            self.shared.note(
                "control",
                None,
                Some(tab),
                &format!("the message {who} sent to tab {tab} was typed and sent"),
            );
            let _ = say.reply.send(Ok(SayOutcome::Sent));
            return;
        }
        let error = error.unwrap_or_else(|| "no reason given".to_owned());
        if error == TAKEN_TAB_HIDDEN {
            // The page took the message and cannot show it while its tab is
            // in the background. It is in the chat, and goes out once: the
            // page does not type it again, and neither does anyone else.
            self.shared.note(
                "control",
                None,
                Some(tab),
                &format!(
                    "the message {who} sent to tab {tab} is in the chat; the tab is in the background, so the page shows it later"
                ),
            );
            let _ = say.reply.send(Ok(SayOutcome::TabHidden));
            return;
        }
        self.shared.note(
            "control",
            None,
            Some(tab),
            &format!(
                "the message {who} sent to tab {tab} was not sent: {}",
                quoted(&error, 120)
            ),
        );
        let why = if error == CHAT_BUSY {
            "The chat is busy (chat_busy): the AI is still writing in this chat, so nothing was sent. Try again when it has finished.".to_owned()
        } else {
            format!(
                "The extension could not send the message ({}), so nothing was sent.",
                quoted(&error, 120)
            )
        };
        let _ = say.reply.send(Err(EngineError::Refused(why)));
    }

    fn on_api(&mut self, api: Api) {
        match api {
            Api::Decide {
                task,
                calls,
                allow,
                remember,
                reply,
            } => {
                let r = self.decide(&task, &calls, allow, remember);
                let _ = reply.send(r.map_err(|u| u.error));
            }
            Api::StopTask { task, reply } => {
                let r = self.stop_task(&task);
                let _ = reply.send(r);
            }
            Api::Resume { task, reply } => {
                let r = self.resume_task(&task);
                let _ = reply.send(r);
            }
            Api::StopCall {
                task,
                call_id,
                reply,
            } => {
                let r = self.stop_call(&task, &call_id);
                let _ = reply.send(r);
            }
            Api::Undo { task, step, reply } => {
                self.start_undo(task, step, UndoReply::Api(reply));
            }
            Api::SetSafetySettings { settings } => {
                self.safety = settings;
            }
            Api::SetSiteSettings { settings } => {
                self.sites = settings;
            }
            Api::AccessChanged { chat } => {
                self.enforce_access();
                match chat {
                    Some(chat) => self.send_instructions_to_chat(&chat),
                    // The default level holds in every chat without its own.
                    None => {
                        let chats: std::collections::BTreeSet<String> =
                            self.tabs.values().map(|t| t.chat.clone()).collect();
                        for chat in chats {
                            self.send_instructions_to_chat(&chat);
                        }
                    }
                }
            }
            Api::OpenChats { reply } => {
                let mut v: Vec<(TabId, ChatLabel)> = self
                    .tabs
                    .iter()
                    .filter(|(_, t)| !t.closed && !t.chat.is_empty())
                    .map(|(id, _)| (*id, self.label_of(*id)))
                    .collect();
                v.sort_by_key(|(id, _)| *id);
                let _ = reply.send(v.into_iter().map(|(_, l)| l).collect());
            }
            Api::AllowAlways {
                task,
                call,
                any_args,
                reply,
            } => {
                let r = self.allow_always(&task, &call, any_args);
                let _ = reply.send(r);
            }
            Api::RulesChanged => self.take_back_by_mode(),
            Api::ExtraToolsChanged { settings } => {
                if !settings.clipboard && !settings.screen {
                    self.extras.forget_all();
                }
            }
            Api::ListWindows { reply } => {
                let r = self.extras.windows().map_err(|e| {
                    EngineError::Refused(format!("Galamay could not list the windows: {e}."))
                });
                let _ = reply.send(r);
            }
            Api::ChooseWindow {
                task,
                call_id,
                window,
                reply,
            } => {
                let r = self.choose_window(&task, &call_id, window);
                let _ = reply.send(r);
            }
            Api::ProbeChat { tab, trace, reply } => self.start_probe(tab, trace, reply),
            Api::SetAttachmentSettings { settings } => {
                self.attach_settings = settings;
                if self.session.is_some() {
                    let _ = self.send(self.settings_message());
                }
            }
            Api::PromptsChanged => {
                if self.session.is_some() {
                    let _ = self.send(self.settings_message());
                }
            }
            Api::SetLanguage { language } => {
                if self.language != language {
                    self.language = language;
                    if self.session.is_some() {
                        let _ = self.send(self.settings_message());
                    }
                }
            }
            Api::ScopesChanged {
                instructions,
                commands_on,
            } => {
                self.instructions = instructions;
                self.commands_on = commands_on;
                self.send_instructions_to_all();
            }
            Api::MyCommandsChanged => {
                if self.commands_on {
                    self.send_instructions_to_all();
                }
            }
            Api::TaskCards { task, reply } => {
                let r = self
                    .tasks
                    .get(&task)
                    .map(|t| t.cards.clone())
                    .ok_or_else(|| EngineError::UnknownTask(quoted(&task, 64)));
                let _ = reply.send(r);
            }
            Api::TaskResults { task, reply } => {
                let r = self
                    .tasks
                    .get(&task)
                    .map(|t| (t.cards.clone(), t.typed.clone()))
                    .ok_or_else(|| EngineError::UnknownTask(quoted(&task, 64)));
                let _ = reply.send(r);
            }
            Api::Chats { reply } => {
                // Browser tabs only; connected programs are not chats one
                // can send into.
                let mut v: Vec<ChatInfo> = self
                    .tabs
                    .iter()
                    .filter(|(id, t)| **id >= 0 && !t.closed)
                    .map(|(id, t)| ChatInfo {
                        tab: *id,
                        chat: t.chat.clone(),
                        site: t.site.clone(),
                        site_name: t.site_name.clone(),
                        title: t.title.clone(),
                        model: t.model.clone(),
                        state: t.state,
                        present: t.present,
                        hidden: t.hidden,
                        mode: t.mode,
                        task: t.open_task.clone(),
                        last_user: t.last_user_message.clone().zip(t.last_user_at).map(
                            |(text, at)| (text.chars().take(MAX_CHAT_READ_CHARS).collect(), at),
                        ),
                        last_assistant: t.last_assistant.clone().zip(t.last_assistant_at),
                    })
                    .collect();
                v.sort_by_key(|c| c.tab);
                let _ = reply.send(v);
            }
            Api::Say {
                tab,
                text,
                chat,
                by_user,
                reply,
            } => {
                let who = if by_user { "the user" } else { BY_CONTROL };
                self.start_say(tab, text, chat.as_deref(), who, false, reply);
            }
            Api::Auto(request) => self.on_auto(request),
            Api::SetPageMode {
                tab,
                mode,
                any_chat,
                reply,
            } => self.start_page_mode(tab, mode, any_chat, reply),
            Api::LiveTasks { reply } => {
                let mut v: Vec<LiveTask> = self
                    .tasks
                    .values()
                    .filter(|t| !t.ended())
                    .map(|t| LiveTask {
                        task: t.id.clone(),
                        tab: t.tab,
                        state: t.state,
                        reason: t.reason.clone(),
                        goal: t.goal.clone(),
                        steps: t.steps,
                        chat: t.chat.clone(),
                        activity: self.activity_of(t),
                        access: self.ceiling_of_tab(t.tab).access,
                        plan: self.ceiling_of_tab(t.tab).plan,
                    })
                    .collect();
                v.sort_by(|a, b| a.task.cmp(&b.task));
                let _ = reply.send(v);
            }
            Api::Approvals { reply } => {
                let mut v: Vec<PendingApproval> = self
                    .tasks
                    .values()
                    .filter(|t| !t.ended() && t.phase == Phase::Approving)
                    .map(|t| (t, Self::undecided_facts(t)))
                    .map(|(t, (every_time, later))| PendingApproval {
                        every_time,
                        later,
                        task: t.id.clone(),
                        tab: t.tab,
                        calls: Self::undecided_previews(t),
                        // After a message of Galamay's own, nobody asked.
                        asked: self
                            .tabs
                            .get(&t.tab)
                            .filter(|_| {
                                self.alone(t.tab).is_none() && self.asked_by(t.tab).is_none()
                            })
                            .and_then(|tab| tab.last_user_message.as_deref())
                            .map(|m| clip_plain(m, MAX_GOAL_CHARS))
                            .filter(|m| !m.trim().is_empty() && *m != t.goal),
                        offers: Self::undecided_offers(t),
                        asked_by: self.asked_by(t.tab),
                        chat: t.chat.clone(),
                        access: self.ceiling_of_tab(t.tab).access,
                        plan: self.ceiling_of_tab(t.tab).plan,
                    })
                    .collect();
                v.sort_by(|a, b| a.task.cmp(&b.task));
                let _ = reply.send(v);
            }
            Api::TodoLists { reply } => {
                let _ = reply.send(self.todos.lists());
            }
            Api::WatchList { reply } => {
                let _ = reply.send(self.watches.list(self.now()));
            }
            Api::WatchStop { id, reply } => {
                let r = self.watches.user_stop(&id).map_err(EngineError::Refused);
                let _ = reply.send(r);
            }
            Api::Status { reply } => {
                let now = self.now();
                let (paired_origin, pairing_open, pairing, pairing_lock) = {
                    let mut p = self.shared.pairing();
                    (
                        p.paired_origin().map(str::to_owned),
                        p.is_open(now),
                        p.details(),
                        p.lock_status(now),
                    )
                };
                let _ = reply.send(EngineStatus {
                    port: self.shared.port,
                    connected: self.session.is_some(),
                    ext_version: self.session.as_ref().map(|s| s.ext_version.clone()),
                    paired_origin,
                    pairing,
                    other_browser: self.shared.other_browser(),
                    pairing_open,
                    pairing_lock,
                    open_tasks: self.tasks.values().filter(|t| !t.ended()).count(),
                    path_style: PathStyle::native(),
                    mode: self.mode,
                    default_access: self.chats.default_level(),
                    plans_on: self.chats.plans_on(),
                });
            }
            Api::Mode { reply } => {
                let _ = reply.send(self.mode);
            }
            Api::WouldRun { mode, reply } => {
                let _ = reply.send(self.would_run(mode));
            }
            Api::SetMode { mode, reply } => {
                let r = self.set_mode(mode, ModeSource::App, None);
                let _ = reply.send(r.map(|()| self.mode));
            }
            Api::Program(request) => self.on_program(request),
            Api::CloseAll { why, reply } => {
                self.shared.conns().kill_all(why);
                self.on_session_lost();
                let _ = reply.send(());
            }
        }
    }

    fn on_job(&mut self, job: JobMsg) {
        match job {
            JobMsg::Chat(call) => self.on_chat_call(*call),
            JobMsg::TodoWritten { task } => self.send_todo(&task),
            JobMsg::PlanEntered { chat } => {
                self.send_instructions_to_chat(&chat);
                self.enforce_access();
            }
            JobMsg::Planned {
                task,
                batch,
                result,
                pictures,
            } => self.on_planned(&task, batch, result, pictures),
            JobMsg::CallStarted { task, batch, index } => {
                self.on_call_started(&task, batch, index);
            }
            JobMsg::CallFinished {
                task,
                batch,
                index,
                outcome,
            } => self.on_call_finished(&task, batch, index, outcome),
            JobMsg::BatchDone { task, batch } => self.on_batch_done(&task, batch),
            JobMsg::UndoFinished {
                task,
                known,
                result,
                reply,
            } => self.on_undo_finished(&task, known, result, reply),
            JobMsg::ProcessesChanged { chat } => self.send_processes(&chat, false),
            JobMsg::ProcessEnded { task, card_id } => self.on_process_ended(&task, &card_id),
            JobMsg::ProcEnds {
                task,
                card_id,
                ends_at,
            } => self.on_proc_ends(&task, &card_id, ends_at),
            JobMsg::CallProgress {
                task,
                batch,
                index,
                limit_secs,
                progress,
            } => self.on_call_progress(&task, batch, index, limit_secs, progress),
        }
        self.report_activities();
    }

    fn housekeeping(&mut self) {
        let now = self.now();
        while self.jobs.try_join_next().is_some() {}
        if self.last_sweep.elapsed() >= std::time::Duration::from_secs(3600) {
            self.last_sweep = std::time::Instant::now();
            let procs = self.procs.clone();
            self.jobs.spawn_blocking(move || procs.sweep_logs());
        }
        if self.last_watch_poll.elapsed() >= crate::watch::WATCH_POLL_EVERY {
            self.last_watch_poll = std::time::Instant::now();
            let watches = self.watches.clone();
            self.jobs.spawn_blocking(move || watches.poll(now));
        }
        self.sweep_programs();
        self.shared.pairing().expire(now);
        self.shared.report_pairing_ends();
        self.expire_probes(
            false,
            "The extension did not answer the probe within 5 seconds.",
        );
        let mut lost = Vec::new();
        let mut late = Vec::new();
        let mut due = Vec::new();
        for task in self.tasks.values().filter(|t| !t.ended()) {
            let tab_lost = self
                .tabs
                .get(&task.tab)
                .and_then(|t| t.lost_since)
                .is_some_and(|since| now.saturating_sub(since) >= TAB_RETURN_TIMEOUT);
            if tab_lost {
                lost.push(task.id.clone());
                continue;
            }
            // While the AI writes (`busy`), the extension holds the text:
            // waiting is not a failure.
            let tab_busy = self
                .tabs
                .get(&task.tab)
                .is_some_and(|t| t.state == AdapterState::Busy);
            if !tab_busy
                && task
                    .send
                    .as_ref()
                    .and_then(|s| s.sent_at)
                    .is_some_and(|at| now.saturating_sub(at) >= DELIVERY_TIMEOUT)
            {
                late.push(task.id.clone());
            }
            if task
                .send
                .as_ref()
                .is_some_and(|s| s.sent_at.is_none() && s.retry_at.is_some_and(|at| now >= at))
            {
                due.push(task.id.clone());
            }
        }
        for id in due {
            self.flush_send(&id);
        }
        for id in lost {
            self.end_task(&id, TaskState::Failed, Some(TAB_LOST_REASON.into()));
        }
        for id in late {
            self.tasks.get(&id).into_iter().for_each(|task| {
                let attempt = task.send.as_ref().map_or(0, |s| s.ids.len());
                self.shared.note(
                    "delivery",
                    Some(&id),
                    Some(task.tab),
                    &format!(
                        "delivery {attempt} to tab {} failed: no answer within 30 seconds",
                        task.tab
                    ),
                );
            });
            self.send_failed(&id, "no delivery answer within 30 seconds");
        }
        self.expire_says(false);
        self.expire_mode_asks(false);
        self.automatic_tick();
    }
}

/// The tab a message to the extension is about, when it names one.
fn tab_of(message: &EngineMessage) -> Option<TabId> {
    use EngineMessage as M;
    match message {
        M::Instructions { tab, .. }
        | M::SendText { tab, .. }
        | M::Cards { tab, .. }
        | M::Approval { tab, .. }
        | M::TaskState { tab, .. }
        | M::Processes { tab, .. }
        | M::Probe { tab, .. }
        | M::Say { tab, .. }
        | M::SetPageMode { tab, .. } => Some(*tab),
        M::PairChallenge { .. }
        | M::PairReply { .. }
        | M::Paired { .. }
        | M::Challenge { .. }
        | M::Welcome { .. }
        | M::Synced { .. }
        | M::UndoReport { .. }
        | M::Mode { .. }
        | M::Pong { .. }
        | M::AttachmentPart { .. }
        | M::Settings { .. }
        | M::Error { .. } => None,
    }
}

/// The calls of `task` that the old mode decided, decided again under
/// `mode`, with their cards. Returns whether any of them is offered again,
/// and the ids of the cards that changed.
fn decide_again(
    task: &mut Task,
    mode: ApprovalMode,
    rules: &crate::rules::CommandRules,
) -> (bool, Vec<String>) {
    let mut back = Vec::new();
    let mut kept = Vec::new();
    let calls = task.batch.iter_mut().flat_map(|b| &mut b.calls);
    for c in calls.filter(|c| c.by_mode.is_some()) {
        let (still, rule) = match (&c.preview, &c.plan) {
            (Some(pv), Some(p)) => {
                let by_mode = mode_allows(mode, pv, p);
                let rule = if by_mode {
                    None
                } else {
                    auto_rule(mode, p, rules)
                };
                (by_mode || rule.is_some(), rule)
            }
            _ => (false, None),
        };
        if still {
            c.by_mode = Some(mode);
            c.by_rule = rule.map(|r| (r.id.clone(), r.describe()));
            kept.push(c.card_id.clone());
        } else {
            c.decision = None;
            c.by_mode = None;
            c.by_rule = None;
            back.push((c.card_id.clone(), c.plan.clone()));
        }
    }
    for id in &kept {
        if let Some(card) = task.card_mut(id) {
            mapping::allow_by_mode(card, mode);
        }
    }
    for (id, plan) in &back {
        if let Some(card) = task.card_mut(id) {
            plan.iter().for_each(|plan| mapping::apply_plan(card, plan));
            card.allowed_by_mode = None;
        }
    }
    let again = !back.is_empty();
    let ids = back.into_iter().map(|(id, _)| id).chain(kept).collect();
    (again, ids)
}

/// Refuses each call of `task` still waiting that is above `ceiling`, and
/// returns the ids of their cards.
fn refuse_above(task: &mut Task, ceiling: &Ceiling) -> Vec<String> {
    let mut ids = Vec::new();
    let mut whys = Vec::new();
    for c in task.batch.iter_mut().flat_map(|b| &mut b.calls) {
        if c.offered
            && c.decision.is_none()
            && !ceiling.allows(
                &c.call.tool,
                &serde_json::Value::Object(c.call.args.clone()),
            )
        {
            let why = ceiling.refusal(&c.call.tool);
            c.refused = Some(why.clone());
            c.decision = Some((false, Remember::Once));
            ids.push(c.card_id.clone());
            whys.push(why);
        }
    }
    for (id, why) in ids.iter().zip(&whys) {
        if let Some(card) = task.card_mut(id) {
            card.status = CardStatus::Blocked;
            card.detail = mapping::text_detail(DetailKind::Error, why);
        }
    }
    ids
}

/// Decides as allowed each call of `task` still waiting that `mode` lets
/// run, and returns the ids of their cards.
fn allow_waiting(
    task: &mut Task,
    mode: ApprovalMode,
    rules: &crate::rules::CommandRules,
) -> Vec<String> {
    let mut ids = Vec::new();
    for c in task.batch.iter_mut().flat_map(|b| &mut b.calls) {
        let Some(rule) = mode_decides(mode, c, rules) else {
            continue;
        };
        c.decision = Some((true, Remember::Once));
        c.by_mode = Some(mode);
        c.by_rule = rule.map(|r| (r.id.clone(), r.describe()));
        ids.push(c.card_id.clone());
    }
    for id in &ids {
        if let Some(card) = task.card_mut(id) {
            mapping::allow_by_mode(card, mode);
        }
    }
    ids
}

/// Adds to each call of `task` that `mode` leaves waiting why it waits
/// although the mode is Bypass, and returns the ids of the cards that changed.
fn explain_waiting(
    task: &mut Task,
    mode: ApprovalMode,
    why: &str,
    rules: &crate::rules::CommandRules,
) -> Vec<String> {
    let mut changed = Vec::new();
    for c in task.batch.iter_mut().flat_map(|b| &mut b.calls) {
        let waits = c.offered && c.decision.is_none() && mode_decides(mode, c, rules).is_none();
        // As when the batch was offered: only where Bypass would have run it.
        if let (true, Some(pv), Some(p)) = (waits, &mut c.preview, &mut c.plan)
            && mode_allows(ApprovalMode::Bypass, pv, p)
        {
            mapping::say_why_capped(why, &c.card_id, p, pv);
            changed.push((c.card_id.clone(), p.clone()));
        }
    }
    for (id, plan) in &changed {
        task.card_mut(id)
            .into_iter()
            .for_each(|card| mapping::apply_plan(card, plan));
    }
    changed.into_iter().map(|(id, _)| id).collect()
}

/// Takes the words of [`explain_waiting`] back out of each call of `task`
/// that still waits, which are not true once the mode is below Bypass, and
/// returns the ids of the cards that changed. A call already answered keeps
/// the preview its answer names.
fn unexplain_waiting(task: &mut Task) -> Vec<String> {
    let mut changed = Vec::new();
    for c in task.batch.iter_mut().flat_map(|b| &mut b.calls) {
        let waits = c.offered && c.decision.is_none();
        if let (true, Some(pv), Some(p)) = (waits, &mut c.preview, &mut c.plan)
            && mapping::unsay_why_capped(&c.card_id, p, pv)
        {
            changed.push((c.card_id.clone(), p.clone()));
        }
    }
    for (id, plan) in &changed {
        task.card_mut(id)
            .into_iter()
            .for_each(|card| mapping::apply_plan(card, plan));
    }
    changed.into_iter().map(|(id, _)| id).collect()
}

/// Whether raising the mode to `mode` decides `c` as allowed: a call offered
/// for approval, not decided and not refused, whose preview's risk and
/// plan's taint the mode allows. The raise and [`Core::would_run`] both use
/// it, so the count the app shows is what a raise does.
///
/// The answer is `None` when it does not, `Some(None)` when the mode allows
/// it and `Some(Some(rule))` when only a rule of the Auto allow-list does.
fn mode_decides(
    mode: ApprovalMode,
    c: &BatchCall,
    rules: &crate::rules::CommandRules,
) -> Option<Option<galamay_node::allow::CommandRule>> {
    if !c.offered || c.decision.is_some() || c.refused.is_some() {
        return None;
    }
    let (Some(pv), Some(p)) = (&c.preview, &c.plan) else {
        return None;
    };
    if mode_allows(mode, pv, p) {
        return Some(None);
    }
    auto_rule(mode, p, rules).map(Some)
}

/// The rule of the Auto allow-list that lets this command go ahead without
/// asking, if there is one: only in Auto mode, only for a command that is
/// not classed dangerous and whose plan matches a rule (section 6, "Auto
/// allow-list"). The other modes never look at the rules; Bypass needs
/// none.
fn auto_rule(
    mode: ApprovalMode,
    plan: &Planned,
    rules: &crate::rules::CommandRules,
) -> Option<galamay_node::allow::CommandRule> {
    if mode != ApprovalMode::Auto
        || plan.verdict != Verdict::NeedsApproval
        || plan.kind != Some(galamay_node::Kind::Run)
        || plan.always_asks
        || plan.tainted && plan.auto_run.is_some()
        || is_dangerous_command(plan)
    {
        return None;
    }
    plan.run.as_ref().and_then(|f| rules.find(f))
}

/// Whether `mode` lets a call that needs approval go ahead without asking
/// (section 7, "Approval modes"): by its preview's risk and its plan's
/// taint, where moving a whole folder counts as a delete, and where, in a
/// tainted task, only Bypass lets a change into an auto-run place go ahead.
fn mode_allows(mode: ApprovalMode, preview: &CallPreview, plan: &Planned) -> bool {
    // The clipboard and screen tools ask in every mode, Bypass included
    // (section 6, "Extra tools"), and so does a command that erases a disk,
    // destroys restore points or boot data, or deletes a drive, the home
    // folder or a system folder (section 6, "Commands").
    if galamay_protocol::extras::asks_always(&plan.tool) || plan.critical {
        return false;
    }
    if (plan.always_asks || plan.tainted && plan.auto_run.is_some()) && mode != ApprovalMode::Bypass
    {
        return false;
    }
    // A dangerous command always asks, whatever else would allow it.
    if is_dangerous_command(plan) && mode != ApprovalMode::Bypass {
        return false;
    }
    // A tool server set to Allow, or a web host the user allowed: Auto mode
    // lets the call go ahead, and no stricter mode does.
    if plan.auto_allow && mode == ApprovalMode::Auto {
        return true;
    }
    let risk = if plan.moves_folder {
        Risk::Delete
    } else {
        preview.risk
    };
    mode.allows(risk, plan.tainted)
}

/// Whether the plan is a command classed dangerous.
fn is_dangerous_command(plan: &Planned) -> bool {
    plan.command
        .as_ref()
        .is_some_and(|c| c.class == Some(galamay_protocol::wire::CommandClass::Dangerous))
}

fn request_of(call: &Call) -> Request {
    Request::new(
        call.id.as_str(),
        call.tool.clone(),
        serde_json::Value::Object(call.args.clone()),
    )
}

/// What the user's hooks are told of a batch that is about to run.
fn hook_batch(
    node: &Node,
    ctx: &ProcCtx,
    told: Vec<(Call, Option<Planned>, Arc<AtomicBool>)>,
    stop: Arc<AtomicBool>,
) -> crate::hooks::Batch {
    let scopes = node.scopes().ok();
    let mut calls = HashMap::new();
    let mut call_stops = HashMap::new();
    for (call, plan, call_stop) in told {
        let id = call.id.as_str().to_owned();
        call_stops.insert(id.clone(), call_stop);
        let paths = crate::hooks::paths_of(plan.as_ref(), &call);
        let folder = scopes
            .as_deref()
            .and_then(|s| crate::hooks::folder_of(s, &paths));
        calls.insert(
            id,
            crate::hooks::CallFacts {
                tool: call.tool,
                args: call.args,
                paths,
                folder,
            },
        );
    }
    let (chats, chat) = (ctx.chats.clone(), ctx.chat.clone());
    crate::hooks::Batch {
        site: ctx.site_name.clone(),
        scopes,
        calls,
        stop,
        call_stops,
        still_allowed: Box::new(move |tool, args| {
            let ceiling = chats.ceiling_of(&chat);
            (!ceiling.allows(tool, args)).then(|| ceiling.refusal(tool))
        }),
    }
}

/// Cuts to `max` characters without adding anything (the goal is the
/// user's own text).
fn clip_plain(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Why a decision decided nothing: the code of the `error` that answers a
/// `decision` (section 3, "Error codes"), and the error the desktop app
/// gets from [`crate::Engine::decide`].
struct Undecided {
    code: ErrorCode,
    error: EngineError,
}

impl Undecided {
    /// A decision that no state could make valid.
    fn bad(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::BadMessage,
            error: EngineError::Refused(message.into()),
        }
    }

    /// A decision overtaken by the task: what it names was decided already,
    /// on either surface, or its approval closed.
    fn not_waiting(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::NotWaiting,
            error: EngineError::Refused(message.into()),
        }
    }
}

/// Something the peer sent, quoted in an error: cut to `max` characters,
/// then written as shown text (section 7 item 11).
fn quoted(s: &str, max: usize) -> String {
    galamay_protocol::text::shown(&clip(s, max))
}

/// The paths a call's preview stamps (section 7 item 12): what it
/// overwrites, moves away or deletes.
fn stamped_paths(plan: &Planned) -> impl Iterator<Item = &str> {
    plan.effects.iter().filter_map(|e| match e.op.as_str() {
        "overwrite" => e.to.as_deref(),
        "move" | "delete" => e.from.as_deref(),
        _ => None,
    })
}

/// How the calls of a batch are handed to the node. Most calls go one at a
/// time, so a stop takes effect between calls. A call that changes a file an
/// earlier call of the same batch overwrote must run in the same
/// `Node::execute` as that earlier call: the node lets such a file differ
/// from its preview only within one `execute`. A range never spans a call
/// the engine refuses (the calls after it are skipped anyway).
fn run_groups(plans: &[Option<&Planned>], refused: &[bool]) -> Vec<Range<usize>> {
    let n = plans.len();
    let mut reach: Vec<usize> = (0..n).collect();
    for j in 0..n {
        let Some(pj) = plans[j].filter(|_| !refused[j]) else {
            continue;
        };
        for p in stamped_paths(pj) {
            for i in (0..j).rev() {
                if refused[i] {
                    break;
                }
                let overwrote = plans[i].is_some_and(|pi| {
                    pi.effects
                        .iter()
                        .any(|e| e.op == "overwrite" && e.to.as_deref() == Some(p))
                });
                if overwrote {
                    reach[i] = reach[i].max(j);
                    break;
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start < n {
        let mut end = reach[start];
        let mut k = start;
        while k <= end {
            end = end.max(reach[k]);
            k += 1;
        }
        out.push(start..end + 1);
        start = end + 1;
    }
    out
}

fn error_outcome(req: &Request, body: String) -> Outcome {
    Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status: Status::Error,
        body,
        step: None,
        skipped_after: None,
    }
}

/// Why a call may not run now: its task or itself was stopped, or the chat's
/// level no longer allows it.
fn halted(ctx: &ProcCtx, stop: &AtomicBool, index: usize, req: &Request) -> Option<String> {
    let call_stopped = ctx
        .call_stops
        .get(index)
        .is_some_and(|s| s.load(Ordering::SeqCst));
    if stop.load(Ordering::SeqCst) || call_stopped {
        return Some(crate::hooks::STOPPED.into());
    }
    let live = ctx.chats.ceiling_of(&ctx.chat);
    (!live.allows(&req.tool, &req.args)).then(|| live.refusal(&req.tool))
}

/// The outcome of a call that [`halted`] does not let run.
fn halted_outcome(req: &Request, why: String, step: Option<u32>) -> Outcome {
    Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status: Status::Blocked,
        body: why,
        step,
        skipped_after: None,
    }
}

fn hold(gate: &Mutex<()>) -> std::sync::MutexGuard<'_, ()> {
    gate.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Takes the gate for one call. The wait for it can be long, as the hooks of
/// another chat's call may hold it, so what stops a call is looked at once the
/// gate is held. Every call that runs goes through this or through the same
/// look at each call of a group.
fn take_gate<'a>(
    gate: &'a Mutex<()>,
    ctx: &ProcCtx,
    stop: &AtomicBool,
    index: usize,
    req: &Request,
) -> Result<std::sync::MutexGuard<'a, ()>, Box<Outcome>> {
    let guard = hold(gate);
    match halted(ctx, stop, index, req) {
        None => Ok(guard),
        Some(why) => Err(Box::new(halted_outcome(req, why, None))),
    }
}

/// Runs the calls of one group in the node, under the gate. A call that may
/// not run any more is left out, with the changes after it; they come back as
/// outcomes of their own or, with none, as skipped.
#[allow(clippy::too_many_arguments)]
fn run_group(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    runs: &[usize],
    requests: &[Request],
    approvals: &[Approval],
    stop: &AtomicBool,
) -> Vec<(usize, Outcome)> {
    // The gate is held for one group, so a command that runs long does not
    // hold up the other tasks.
    let _gate = hold(gate);
    let mut out: Vec<(usize, Outcome)> = Vec::new();
    let mut may: Vec<(usize, Request)> = Vec::new();
    let mut refused_change = false;
    for (&index, req) in runs.iter().zip(requests) {
        let change = !reads_only(&req.tool);
        if change && refused_change {
            continue;
        }
        match halted(ctx, stop, index, req) {
            Some(why) => {
                refused_change |= change;
                out.push((index, halted_outcome(req, why, None)));
            }
            None => may.push((index, req.clone())),
        }
    }
    if may.is_empty() {
        return out;
    }
    let (indexes, requests): (Vec<usize>, Vec<Request>) = may.into_iter().unzip();
    let outcomes = node_outcomes(&requests, node.execute(task, &requests, approvals));
    out.extend(indexes.into_iter().zip(outcomes));
    out.sort_by_key(|(i, _)| *i);
    out
}

/// One outcome for each request: the node's, or an error that says why it
/// gave none.
fn node_outcomes(requests: &[Request], told: Result<Vec<Outcome>, NodeError>) -> Vec<Outcome> {
    let why = match told {
        Ok(v) if v.len() == requests.len() => return v,
        Ok(_) => "the node gave no result for this call.".to_owned(),
        Err(e) => e.to_string(),
    };
    requests
        .iter()
        .map(|r| error_outcome(r, format!("Nothing was run: {why}")))
        .collect()
}

/// The tool that replaces the task list.
const TODO_WRITE: &str = "todo.write";

/// The outcome of a call left out because call `failed` of its batch, a
/// change before it, did not succeed.
fn left_out_outcome(req: &Request, failed: &str) -> Outcome {
    let mut out = skipped_outcome(req, failed);
    if req.tool == TODO_WRITE {
        out.body = format!(
            "The task list was not changed, because call {} did not succeed. Send it again with what is really done.",
            quoted(failed, 32)
        );
    }
    out
}

/// Runs a batch on a blocking thread, one group of calls at a time (see
/// [`run_groups`]). Before each group the stop flag is checked: a stop lets
/// the running call finish and starts no further call. After a call that did
/// not succeed, the changes after it are skipped and the reads still run
/// (section 9).
#[allow(clippy::too_many_arguments)]
fn run_batch(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    no: u64,
    items: &[(Request, Option<String>)],
    groups: &[Range<usize>],
    approvals: &[Approval],
    stop: &AtomicBool,
    tx: &mpsc::UnboundedSender<JobMsg>,
) {
    // The first change of the batch that did not succeed: the changes after
    // it are skipped; reads still run (section 9).
    let mut failed: Option<String> = None;
    // The first change that did not happen, as one that only still runs
    // may yet. The task list is not written after it: it would mark done
    // what was not.
    let mut not_done: Option<String> = None;
    let finish = |index: usize, outcome: Outcome| {
        let _ = tx.send(JobMsg::CallFinished {
            task: task.to_owned(),
            batch: no,
            index,
            outcome,
        });
    };
    for group in groups {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Some((first, blocked)) = items.get(group.start) else {
            return;
        };
        if let Some(why) = blocked {
            let change = !reads_only(&first.tool);
            if change {
                not_done.get_or_insert_with(|| first.id.clone());
            }
            match (&failed, change) {
                (Some(id), true) => finish(group.start, skipped_outcome(first, id)),
                _ => {
                    if change {
                        failed = Some(first.id.clone());
                    }
                    finish(
                        group.start,
                        Outcome {
                            call_id: first.id.clone(),
                            tool: first.tool.clone(),
                            status: Status::Blocked,
                            body: why.clone(),
                            step: None,
                            skipped_after: None,
                        },
                    );
                }
            }
            continue;
        }
        // The chat's limit may have been lowered since the batch started
        // (section 7, "Access level per chat"): a call above it is not run.
        let live = ctx.chats.ceiling_of(&ctx.chat);
        let mut late: Vec<usize> = Vec::new();
        for i in group.clone() {
            let Some((req, _)) = items.get(i) else {
                continue;
            };
            if live.allows(&req.tool, &req.args) {
                continue;
            }
            late.push(i);
            let change = !reads_only(&req.tool);
            if change {
                not_done.get_or_insert_with(|| req.id.clone());
            }
            if change && failed.is_some() {
                finish(
                    i,
                    skipped_outcome(req, failed.as_deref().unwrap_or_default()),
                );
                continue;
            }
            if change {
                failed = Some(req.id.clone());
            }
            finish(
                i,
                Outcome {
                    call_id: req.id.clone(),
                    tool: req.tool.clone(),
                    status: Status::Blocked,
                    body: live.refusal(&req.tool),
                    step: None,
                    skipped_after: None,
                },
            );
        }
        // After a failed change, only the reads of a group run, and the
        // task list while no change before it is known not to have happened.
        let runs: Vec<usize> = group
            .clone()
            .filter(|i| !late.contains(i))
            .filter(|&i| {
                items.get(i).is_some_and(|(r, _)| {
                    if r.tool == TODO_WRITE {
                        not_done.is_none()
                    } else {
                        failed.is_none() || reads_only(&r.tool)
                    }
                })
            })
            .collect();
        // The node takes the calls of a group in one go and has no way to
        // run the task list: among other calls, the engine runs it below.
        let own = |r: &Request| group.len() > 1 && r.tool.starts_with("todo.");
        let (to_node, requests): (Vec<usize>, Vec<Request>) = runs
            .iter()
            .filter_map(|&i| items.get(i).map(|(r, _)| (i, r.clone())))
            .filter(|(_, r)| !own(r))
            .unzip();
        for &index in &runs {
            let _ = tx.send(JobMsg::CallStarted {
                task: task.to_owned(),
                batch: no,
                index,
            });
        }
        let proc_call = match requests.as_slice() {
            [r] if r.tool.starts_with("proc.")
                || r.tool.starts_with("todo.")
                || r.tool == "project.instructions"
                || r.tool.starts_with("skills.")
                || r.tool.starts_with("plan.")
                || r.tool.starts_with("fs.watch") =>
            {
                Some(r)
            }
            _ => None,
        };
        let server_call = match requests.as_slice() {
            [r] if r
                .tool
                .starts_with(galamay_protocol::tools::SERVER_TOOL_PREFIX)
                || galamay_node::web::is_web_tool(&r.tool) =>
            {
                Some(r)
            }
            _ => None,
        };
        let extra_call = match requests.as_slice() {
            [r] if galamay_protocol::extras::runs_in_engine(&r.tool) => Some(r),
            _ => None,
        };
        let chat_call = match requests.as_slice() {
            [r] if r.tool.starts_with("chat.") => Some(r),
            _ => None,
        };
        let from_node = !requests.is_empty()
            && chat_call.is_none()
            && server_call.is_none()
            && proc_call.is_none()
            && extra_call.is_none();
        let single = |o: Outcome| vec![(to_node[0], o)];
        let outcomes: Vec<(usize, Outcome)> = if requests.is_empty() {
            Vec::new()
        } else if let Some(r) = chat_call {
            single(run_chat_call(
                node, gate, ctx, task, to_node[0], r, approvals, stop,
            ))
        } else if let Some(r) = extra_call {
            single(run_extra_call(
                node, gate, ctx, task, to_node[0], r, approvals, stop,
            ))
        } else if let Some(r) = server_call {
            single(run_server_call(
                node, gate, ctx, task, to_node[0], r, approvals, stop,
            ))
        } else if let Some(r) = proc_call {
            single(run_proc_call(
                node, gate, ctx, task, to_node[0], r, approvals, stop,
            ))
        } else {
            run_group(node, gate, ctx, task, &to_node, &requests, approvals, stop)
        };
        let mut ran = outcomes.into_iter().peekable();
        for index in group.clone() {
            if late.contains(&index) {
                continue;
            }
            let Some((req, _)) = items.get(index) else {
                continue;
            };
            let mut outcome = match ran.next_if(|(i, _)| *i == index) {
                // The call ran: the user's hooks for after it look at what
                // came of it. Their words are added; the status is not
                // touched.
                Some((_, o)) if from_node => {
                    ctx.hooks
                        .after(node, task, attach_node_files(node, ctx, task, index, o))
                }
                Some((_, o)) => ctx.hooks.after(node, task, o),
                // The task list of a group, unless a change of the group
                // turned out not to have happened.
                None if own(req) && (req.tool != TODO_WRITE || not_done.is_none()) => {
                    let o = run_proc_call(node, gate, ctx, task, index, req, approvals, stop);
                    ctx.hooks.after(node, task, o)
                }
                // A call of the group with no outcome of its own was left
                // out because of a change before it.
                None => {
                    let cause = if req.tool == TODO_WRITE {
                        &not_done
                    } else {
                        &failed
                    };
                    left_out_outcome(req, cause.as_deref().unwrap_or_default())
                }
            };
            // A list written after a call that has not ended yet says so.
            if let Some(id) = failed
                .as_deref()
                .filter(|_| req.tool == TODO_WRITE && outcome.status == Status::Ok)
            {
                outcome.body = format!(
                    "Call {} still runs: mark its step done only once it has ended.\n{}",
                    quoted(id, 32),
                    outcome.body
                );
            }
            if outcome.status != Status::Ok && !reads_only(&outcome.tool) {
                failed.get_or_insert_with(|| outcome.call_id.clone());
                if outcome.status != Status::Running {
                    not_done.get_or_insert_with(|| outcome.call_id.clone());
                }
            }
            finish(index, outcome);
        }
    }
}

/// The results `text`, which went without `files` because the site took none
/// of them, with a line that says so.
fn without_files(text: &str, files: &[galamay_protocol::wire::Attachment]) -> String {
    let names: Vec<_> = files.iter().map(|f| f.name.as_str()).collect();
    let line = format!(
        "\n\nThis chat site did not take the attached files ({}), so they are not in this message and you have not seen them. A text file can be read with fs.read. If you need a picture, ask the user to add it to the chat.",
        names.join(", ")
    );
    let room = galamay_protocol::wire::MAX_SEND_TEXT_CHARS.saturating_sub(line.chars().count());
    text.chars().take(room).chain(line.chars()).collect()
}

/// Whether a task that ended for `reason` was ended by the user's Stop or Undo.
fn is_users_stop(reason: Option<&str>) -> bool {
    matches!(reason, Some(STOPPED_REASON | UNDONE_REASON))
}

/// Files a call of the node brought (an image it read, `fs.attach`) go into
/// the next message when the user lets the AI attach files, the site can
/// take them and the message has room. The body says what became of each.
/// A failed `fs.attach` is an error; a failed image attach leaves the read
/// itself done.
fn attach_node_files(
    node: &Node,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    mut o: Outcome,
) -> Outcome {
    let files = node.take_files(&o.call_id);
    if files.is_empty() || o.status != Status::Ok {
        return o;
    }
    let card = ctx.cards.get(index).cloned().unwrap_or_default();
    let ids: Vec<&str> = ctx.cards.iter().map(String::as_str).collect();
    let attach_tool = o.tool == "fs.attach";
    for f in files {
        // A connected program's results are text; nothing is kept to attach.
        if ctx.tab < 0 {
            o.body
                .push_str("\nThe image itself is not sent: a connected program gets text only.");
            break;
        }
        let refused = if !ctx.ai_attachments {
            Some("the user switched off attachments in Galamay".to_owned())
        } else if !ctx.can_attach {
            Some(format!(
                "{} has no way for Galamay to attach files",
                ctx.site_name
            ))
        } else if ctx.attach.count_for(task, &ids) >= AI_FILES_PER_MESSAGE {
            Some(format!(
                "at most {AI_FILES_PER_MESSAGE} files go with one message"
            ))
        } else {
            let file = crate::attach::NewFile {
                stem: f.stem,
                mime: f.mime,
                ext: f.ext,
                bytes: f.bytes,
            };
            ctx.attach
                .add(task, &card, file)
                .map(|a| {
                    o.body
                        .push_str(&format!("\nIt is attached to this message as {}.", a.name));
                })
                .err()
        };
        if let Some(why) = refused {
            if attach_tool {
                o.status = Status::Error;
                o.body = format!("It was not attached: {why}.");
            } else {
                o.body
                    .push_str(&format!("\nThe image was not attached to the chat: {why}."));
            }
        }
    }
    o
}

/// A command that started as its task was being stopped is stopped with it,
/// one that runs in the background too.
fn stop_if_told(ctx: &ProcCtx, stop: &AtomicBool, n: u64) {
    if stop.load(Ordering::SeqCst) {
        ctx.procs.stop_run(n);
    }
}

/// What a batch needs to run the process tools: the table, and where the
/// calls come from.
pub(crate) struct ProcCtx {
    /// The user's hooks.
    pub(crate) hooks: Arc<crate::hooks::HookRunner>,
    /// The user's instruction files and skills.
    pub(crate) workstyle: crate::workstyle::WorkStyle,
    /// Whether values that look like secrets are masked in what is read.
    pub(crate) mask_secrets: bool,
    pub(crate) todos: crate::todo::Todos,
    pub(crate) watches: crate::watch::Watches,
    /// The engine's clock when the batch started.
    pub(crate) now: Duration,
    pub(crate) procs: Procs,
    pub(crate) mcp: crate::mcp::Mcp,
    /// The web tools' runner.
    pub(crate) web: Option<crate::web::Web>,
    pub(crate) attach: crate::attach::AttachStore,
    /// The extra tools the engine runs.
    pub(crate) extras: crate::extras::ExtraState,
    /// "Let the AI attach files to the chat".
    pub(crate) ai_attachments: bool,
    /// Whether the chat's site has a way to attach files.
    pub(crate) can_attach: bool,
    /// The site's name for messages.
    pub(crate) site_name: String,
    pub(crate) chat: String,
    /// The chat as people read it, for processes and the task list.
    pub(crate) label: ChatLabel,
    pub(crate) tab: TabId,
    /// The card id of each call of the batch, by index.
    pub(crate) cards: Vec<String>,
    /// The stop of each call of the batch, by index (`stop_call`).
    pub(crate) call_stops: Vec<Arc<AtomicBool>>,
    /// The batch's number.
    pub(crate) batch: u64,
    /// For progress of running calls.
    pub(crate) tx: mpsc::UnboundedSender<JobMsg>,
    /// What the AI's calls may do with the chat's access level and plan
    /// mode: read the limit, enter plan mode, send a plan.
    pub(crate) chats: ChatGuard,
}

/// What [`extra_preview`] gave for each `screen.capture` call of a batch, by
/// the id of its card.
type Pictures = HashMap<String, Result<Option<galamay_protocol::wire::ExtraPreview>, String>>;

/// The `screen.capture` calls of a planned batch that are going to be
/// offered, with their card ids: not one the plan or the chat's limit
/// blocks, nor one after a blocked change.
fn captures(calls: &[BatchCall], plans: &[Planned], ceiling: &Ceiling) -> Vec<(String, Call)> {
    let mut wanted = Vec::new();
    for (c, p) in calls.iter().zip(plans) {
        let blocked = p.verdict == Verdict::Blocked
            || !ceiling.allows(
                &c.call.tool,
                &serde_json::Value::Object(c.call.args.clone()),
            );
        if blocked && !reads_only(&c.call.tool) {
            break;
        }
        if !blocked && p.verdict == Verdict::NeedsApproval && c.call.tool == "screen.capture" {
            wanted.push((c.card_id.clone(), c.call.clone()));
        }
    }
    wanted
}

/// What the desktop app shows of a clipboard or screen call beyond text,
/// fixed before the call is offered; `Err` is why it cannot be offered.
fn extra_preview(
    extras: &crate::extras::ExtraState,
    ai_attachments: bool,
    card: &str,
    call: &Call,
) -> Result<Option<galamay_protocol::wire::ExtraPreview>, String> {
    if !galamay_protocol::extras::is_extra_tool(&call.tool) {
        return Ok(None);
    }
    if call.tool == "screen.capture" && !ai_attachments {
        return Err("A picture is attached to the chat, and attachments are switched off in Galamay's settings, so nothing was offered. The user can switch them on.".to_owned());
    }
    extras.prepare(card, &call.tool, &call.args)
}

/// Holds `file` for the message with the results and says so at the end of
/// `body`; `false` when it cannot be attached, with why.
fn attach_picture(
    attach: &crate::attach::AttachStore,
    task: &str,
    card: &str,
    file: crate::attach::NewFile,
    body: &mut String,
) -> bool {
    let added = attach.add(task, card, file);
    let said = match &added {
        Ok(a) => format!(" It is attached to this message as {}.", a.name),
        Err(why) => format!(" It could not be attached: {why}."),
    };
    body.push_str(&said);
    added.is_ok()
}

/// Runs one call of an extra tool the engine runs (`sys.info`, the
/// clipboard, the screen): through the node (the switch, approval, the check
/// against its preview, the journal), then the work, which gives back what
/// the user was shown. A picture is attached to the chat.
#[allow(clippy::too_many_arguments)]
fn run_extra_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
) -> Outcome {
    let started = match take_gate(gate, ctx, stop, index, req) {
        Ok(_gate) => node.execute_extra(task, req, approvals),
        Err(o) => return *o,
    };
    let (outcome, start) = match started {
        Ok(v) => v,
        Err(e) => return error_outcome(req, format!("Nothing was run: {e}")),
    };
    let Some(start) = start else {
        return outcome;
    };
    let card = ctx.cards.get(index).cloned().unwrap_or_default();
    // Folders a program is never taken from: every granted folder.
    let skip: Vec<std::path::PathBuf> = node
        .scopes()
        .unwrap_or_default()
        .into_iter()
        .map(|s| std::path::PathBuf::from(s.path))
        .collect();
    if let Some(why) = halted(ctx, stop, index, req) {
        let _ = node.external_ended(task, start.step, false, &why);
        return halted_outcome(req, why, outcome.step);
    }
    let out = ctx.extras.run(&card, &start.tool, &start.arguments, &skip);
    let mut body = out.body;
    let mut ok = out.ok;
    if let Some(f) = out.file {
        ok &= attach_picture(&ctx.attach, task, &card, f, &mut body);
    }
    let note = if ok { "answered" } else { body.as_str() };
    let _ = node.external_ended(task, start.step, ok, note);
    Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status: if ok { Status::Ok } else { Status::Error },
        body,
        step: outcome.step,
        skipped_after: None,
    }
}

/// Runs one call of a connected server's tool: through the node (approval,
/// journal, taint), then sends it without the gate and waits for the
/// answer. Files in the answer are attached when the user lets the AI
/// attach files.
#[allow(clippy::too_many_arguments)]
fn run_server_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
) -> Outcome {
    let started = match take_gate(gate, ctx, stop, index, req) {
        Ok(_gate) => node.execute_external(task, req, approvals),
        Err(o) => return *o,
    };
    let (outcome, start) = match started {
        Ok(v) => v,
        Err(e) => return error_outcome(req, format!("Nothing was sent: {e}")),
    };
    let Some(start) = start else {
        return outcome;
    };
    if let Some(why) = halted(ctx, stop, index, req) {
        let _ = node.external_ended(task, start.step, false, &why);
        return halted_outcome(req, why, outcome.step);
    }
    let never = AtomicBool::new(false);
    let call_stop = ctx.call_stops.get(index).map_or(&never, |s| s.as_ref());
    let report = |limit_secs: Option<u64>, progress: Option<CardProgress>| {
        let _ = ctx.tx.send(JobMsg::CallProgress {
            task: task.to_owned(),
            batch: ctx.batch,
            index,
            limit_secs,
            progress,
        });
    };
    let watch = crate::mcp::CallWatch {
        task_stop: stop,
        call_stop,
        report: &report,
        mask_secrets: ctx.mask_secrets,
    };
    let out = if galamay_node::web::is_web_tool(&req.tool) {
        // The call runs from the request itself: the journal and the
        // approval hold the masked form.
        match &ctx.web {
            Some(w) => {
                let r = w.call(&req.tool, &req.args, &[stop, call_stop]);
                crate::mcp::CallOutput {
                    ok: r.ok,
                    text: r.text,
                    files: Vec::new(),
                }
            }
            None => crate::mcp::CallOutput {
                ok: false,
                text: "Nothing was sent: the web tools are not running.".into(),
                files: Vec::new(),
            },
        }
    } else {
        ctx.mcp
            .call(&start.server, &start.tool, start.arguments.clone(), &watch)
    };
    let note = if out.ok {
        "answered"
    } else {
        out.text.as_str()
    };
    let _ = node.external_ended(task, start.step, out.ok, note);
    let mut body = out.text;
    let card = ctx.cards.get(index).cloned().unwrap_or_default();
    for f in out.files {
        let what = format!(
            "{}, {}",
            f.mime,
            crate::attach::size_words(f.bytes.len() as u64)
        );
        if !ctx.ai_attachments {
            body.push_str(&format!(
                "\nThe server also returned a file ({what}). It was not attached: the user switched off attachments in Galamay."
            ));
            continue;
        }
        match ctx.attach.add(task, &card, f) {
            Ok(a) => body.push_str(&format!(
                "\nThe server also returned a file ({what}); it is attached to this message as {}.",
                a.name
            )),
            Err(why) => body.push_str(&format!(
                "\nThe server also returned a file ({what}). It was not attached: {why}."
            )),
        }
    }
    Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status: if out.ok { Status::Ok } else { Status::Error },
        body,
        step: outcome.step,
        skipped_after: None,
    }
}

/// What the plan of a call the engine completed (`proc.restart`,
/// `proc.shell`, `proc.write`) needs afterwards.
#[derive(Debug, Clone)]
enum Restart {
    /// Not a restart.
    No,
    /// Planned as the `proc.run` of this process.
    Of(String),
    /// Planned as the `proc.run` of a terminal's shell.
    Line,
    /// Cannot be restarted, run or typed, and why.
    Refused(String),
}

/// Turns each valid `proc.restart` and `proc.shell` of a batch into the
/// `proc.run` the node plans, from what Galamay kept of the process or the
/// terminal, and gives each `proc.write` the process it types into; one that
/// cannot be done stays as it is and is blocked, with the reason.
fn restart_requests(
    procs: &Procs,
    chat: &str,
    requests: Vec<Request>,
) -> (Vec<Request>, Vec<Restart>) {
    let mut marks = Vec::with_capacity(requests.len());
    let mut lines: Vec<String> = Vec::new();
    let out = requests
        .into_iter()
        .map(|r| {
            if r.tool == "proc.shell" {
                let Ok(ProcCall::Shell(call)) = galamay_node::parse_proc_call(&r.tool, &r.args)
                else {
                    marks.push(Restart::No);
                    return r;
                };
                // The second line would start where the first one ends, which
                // nobody knows yet, so nobody could approve it.
                if lines.contains(&call.terminal) {
                    marks.push(Restart::Refused(format!(
                        "One reply may hold one line for the terminal {}: where the next one starts is known only when this one has ended. Join them with ; or send the next one after the results.",
                        call.terminal
                    )));
                    return r;
                }
                lines.push(call.terminal.clone());
                return match procs.terminals().request(chat, &call, &r.id) {
                    Ok(q) => {
                        marks.push(Restart::Line);
                        q
                    }
                    Err(why) => {
                        marks.push(Restart::Refused(why));
                        r
                    }
                };
            }
            if r.tool == "proc.write" {
                let Ok(ProcCall::Write { id, .. }) =
                    galamay_node::parse_proc_call(&r.tool, &r.args)
                else {
                    marks.push(Restart::No);
                    return r;
                };
                return match procs.input_request(&id, chat, r.clone()) {
                    Ok((q, _)) => {
                        marks.push(Restart::No);
                        q
                    }
                    Err(why) => {
                        marks.push(Restart::Refused(why));
                        r
                    }
                };
            }
            if r.tool != "proc.restart" {
                marks.push(Restart::No);
                return r;
            }
            // A call whose arguments are wrong is left to the node to say so.
            let Ok(ProcCall::Restart { id }) = galamay_node::parse_proc_call(&r.tool, &r.args)
            else {
                marks.push(Restart::No);
                return r;
            };
            match procs.restart_request(&id, Some(chat), &r.id) {
                Ok(q) => {
                    marks.push(Restart::Of(id));
                    q
                }
                Err(why) => {
                    marks.push(Restart::Refused(why));
                    r
                }
            }
        })
        .collect();
    (out, marks)
}

/// Shows the plan of a restart as one: its tool and summary say so, and the
/// reason a restart was refused is the real one.
fn apply_restarts(plans: &mut [Planned], marks: &[Restart]) {
    for (p, m) in plans.iter_mut().zip(marks) {
        match m {
            Restart::No => {}
            Restart::Line => p.tool = "proc.shell".into(),
            Restart::Of(id) => {
                let rest = p
                    .summary
                    .strip_prefix("Run ")
                    .unwrap_or(&p.summary)
                    .to_string();
                p.tool = "proc.restart".into();
                p.summary = clip(
                    &format!("Restart {id}: {rest}"),
                    crate::mapping::MAX_SUMMARY_CHARS,
                );
            }
            Restart::Refused(why) => {
                if p.verdict == Verdict::Blocked {
                    p.reason = clip(why, crate::mapping::MAX_SUMMARY_CHARS);
                }
            }
        }
    }
}

/// Runs one call of `proc.restart`: the node checks and journals it as the
/// `proc.run` it is, the old process is stopped, and the same process starts
/// again.
#[allow(clippy::too_many_arguments)]
fn restart_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
    id: &str,
) -> Outcome {
    let done = |status: Status, body: String, step: Option<u32>| Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
    };
    let run = match ctx.procs.restart_request(id, Some(&ctx.chat), &req.id) {
        Ok(r) => r,
        Err(why) => return done(Status::Blocked, format!("Nothing was run: {why}"), None),
    };
    let started = match take_gate(gate, ctx, stop, index, req) {
        Ok(_gate) => node.execute_run(task, &run, approvals),
        Err(o) => return *o,
    };
    let (outcome, start) = match started {
        Ok(v) => v,
        Err(e) => return error_outcome(req, format!("Nothing was run: {e}")),
    };
    let Some(start) = start else {
        return Outcome {
            tool: req.tool.clone(),
            ..outcome
        };
    };
    let rc = RunContext {
        chat: ctx.chat.clone(),
        label: ctx.label.clone(),
        tab: ctx.tab,
        card_id: ctx.cards.get(index).cloned().unwrap_or_default(),
        shell: None,
    };
    // Stopping the old process is a change too.
    if let Some(why) = halted(ctx, stop, index, req) {
        let _ = node.run_not_started(task, start.step, &why);
        return done(Status::Blocked, why, outcome.step);
    }
    let n = match ctx
        .procs
        .stop_for_restart(id, false)
        .and_then(|()| ctx.procs.restart(id, &start, &rc))
    {
        Ok(n) => n,
        Err(why) => {
            let _ = node.run_not_started(task, start.step, &why);
            return done(
                Status::Error,
                format!("The process could not be restarted: {why}"),
                outcome.step,
            );
        }
    };
    stop_if_told(ctx, stop, n);
    let waited = ctx
        .procs
        .wait_run(n, start.until.as_deref(), start.wait_secs, false, stop);
    let (ok, body) = ctx.procs.run_result(n, None);
    let status = match waited {
        Waited::Running => Status::Ok,
        Waited::Ended if ok => Status::Ok,
        Waited::Ended => Status::Error,
    };
    done(status, body, outcome.step)
}

/// Runs one call of `proc.shell`: the node checks and journals it as the
/// `proc.run` of its shell, which starts where the terminal's last line
/// ended.
#[allow(clippy::too_many_arguments)]
fn shell_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
    call: &galamay_node::ShellCall,
) -> Outcome {
    let done = |status: Status, body: String, step: Option<u32>| Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
    };
    let terminals = ctx.procs.terminals();
    let run = match terminals.request(&ctx.chat, call, &req.id) {
        Ok(r) => r,
        Err(why) => return done(Status::Blocked, format!("Nothing was run: {why}"), None),
    };
    let started = match take_gate(gate, ctx, stop, index, req) {
        Ok(_gate) => node.execute_run(task, &run, approvals),
        Err(o) => return *o,
    };
    let (outcome, start) = match started {
        Ok(v) => v,
        Err(e) => return error_outcome(req, format!("Nothing was run: {e}")),
    };
    let Some(start) = start else {
        return Outcome {
            tool: req.tool.clone(),
            ..outcome
        };
    };
    if let Some(why) = halted(ctx, stop, index, req) {
        let _ = node.run_not_started(task, start.step, &why);
        return done(Status::Blocked, why, outcome.step);
    }
    let shell = run
        .args
        .get("program")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let begun = ctx.procs.state_file().and_then(|state| {
        let rc = RunContext {
            chat: ctx.chat.clone(),
            label: ctx.label.clone(),
            tab: ctx.tab,
            card_id: ctx.cards.get(index).cloned().unwrap_or_default(),
            shell: Some(terminals.start(&ctx.chat, call, shell, state)),
        };
        ctx.procs.start(&start, &rc)
    });
    let n = match begun {
        Ok(n) => n,
        Err(why) => {
            let _ = node.run_not_started(task, start.step, &why);
            return done(
                Status::Error,
                format!("The line could not start: {why}"),
                outcome.step,
            );
        }
    };
    stop_if_told(ctx, stop, n);
    let waited = ctx.procs.wait_run(n, None, None, start.stop_at_limit, stop);
    let (ok, body) = ctx.procs.run_result(n, None);
    let status = match waited {
        Waited::Running => Status::Running,
        Waited::Ended if ok => Status::Ok,
        Waited::Ended => Status::Error,
    };
    let at = terminals.describe(&ctx.chat, &call.terminal);
    done(status, format!("{at}{body}"), outcome.step)
}

/// What one `proc.write` call asks to have typed, and how long to read.
struct Typing {
    id: String,
    text: String,
    enter: bool,
    end: bool,
    wait_secs: Option<u64>,
    until: Option<String>,
}

/// Runs one call of `proc.write`: the node checks and journals it, then the
/// text goes to the process and its answer comes back.
#[allow(clippy::too_many_arguments)]
fn write_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
    typing: Typing,
) -> Outcome {
    let done = |status: Status, body: String, step: Option<u32>| Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
    };
    let Typing {
        id,
        text,
        enter,
        end,
        wait_secs,
        until,
    } = typing;
    let (full, instance) = match ctx.procs.input_request(&id, &ctx.chat, req.clone()) {
        Ok(r) => r,
        Err(why) => return done(Status::Blocked, format!("Nothing was typed: {why}"), None),
    };
    let started = match take_gate(gate, ctx, stop, index, req) {
        Ok(_gate) => node.execute_input(task, &full, approvals),
        Err(o) => return *o,
    };
    let (outcome, start) = match started {
        Ok(v) => v,
        Err(e) => return error_outcome(req, format!("Nothing was typed: {e}")),
    };
    let Some(start) = start else {
        return outcome;
    };
    if let Some(why) = halted(ctx, stop, index, req) {
        let _ = node.external_ended(task, start.step, false, &why);
        return done(Status::Blocked, why, outcome.step);
    }
    let typed = ctx.procs.type_text(
        instance,
        &text,
        enter,
        end,
        wait_secs,
        until.as_deref(),
        stop,
    );
    let (ok, note) = match &typed {
        Ok(()) => (true, "typed"),
        Err(why) => (false, why.as_str()),
    };
    let _ = node.external_ended(task, start.step, ok, note);
    let read = ctx.procs.ai_read(
        &id,
        &ctx.chat,
        &galamay_node::ReadForm::New,
        0,
        None,
        stop,
        None,
    );
    let output = read
        .map(|(body, _)| body)
        .unwrap_or_else(std::convert::identity);
    match typed {
        Ok(()) => done(Status::Ok, output, outcome.step),
        Err(why) => done(Status::Error, format!("{why}\n\n{output}"), outcome.step),
    }
}

/// A watch that started as its task was being stopped ends with it.
fn drop_watches_if_told(ctx: &ProcCtx, stop: &AtomicBool, task: &str) {
    if stop.load(Ordering::SeqCst) {
        ctx.watches.stop_task(task);
    }
}

/// Runs one watch call (`fs.watch`, `fs.watch.read`, `fs.watch.stop`). The
/// node plans it (a read of the path, so the grants apply); the engine keeps
/// the watch and checks the path again when it starts.
fn run_watch_call(
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    stop: &AtomicBool,
    done: impl Fn(Status, String, Option<u32>) -> Outcome,
) -> Outcome {
    use galamay_node::WatchCall;
    let call = match galamay_node::parse_watch_call(&req.tool, &req.args) {
        Ok(c) => c,
        Err(why) => return done(Status::Error, why, None),
    };
    let result = match call {
        WatchCall::Start { path, recursive } => {
            let _gate = match take_gate(gate, ctx, stop, index, req) {
                Ok(g) => g,
                Err(o) => return *o,
            };
            let started = ctx
                .watches
                .start(ctx.now, &ctx.chat, &ctx.label, task, &path, recursive);
            drop_watches_if_told(ctx, stop, task);
            started
        }
        WatchCall::Read { id } => ctx.watches.read(ctx.now, &ctx.chat, &id),
        WatchCall::Stop { id } => ctx.watches.stop(&ctx.chat, &id),
    };
    match result {
        Ok(body) => done(Status::Ok, body, None),
        Err(why) => done(Status::Error, why, None),
    }
}

/// Waits for the engine's answer to a `chat.*` call; `None` when the task
/// was stopped or the engine is closing. A stopped call still gets a moment
/// for the engine to say what became of it.
fn hear<T>(mut reply: oneshot::Receiver<T>, stop: &AtomicBool) -> Option<T> {
    let mut after_stop = 0;
    loop {
        match reply.try_recv() {
            Ok(v) => return Some(v),
            Err(oneshot::error::TryRecvError::Closed) => return None,
            Err(oneshot::error::TryRecvError::Empty) => {}
        }
        if stop.load(Ordering::SeqCst) {
            after_stop += 1;
            if after_stop > 20 {
                return None;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Runs one `chat.*` call (section 13). The engine holds what they need; the
/// node keeps the approval and the journal row of `chat.ask`.
#[allow(clippy::too_many_arguments)]
fn run_chat_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
) -> Outcome {
    let done = |status: Status, body: String, step: Option<u32>| Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
    };
    let text = |name: &str| {
        req.args
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let send = |call: ChatCall| {
        let _ = ctx.tx.send(JobMsg::Chat(Box::new(call)));
    };
    const LOST: &str = "Galamay did not get an answer; it may be closing.";
    if req.tool == "chat.ask" {
        let started = match take_gate(gate, ctx, stop, index, req) {
            Ok(_gate) => node.execute_extra(task, req, approvals),
            Err(o) => return *o,
        };
        let (outcome, start) = match started {
            Ok(v) => v,
            Err(e) => return error_outcome(req, format!("Nothing was sent: {e}")),
        };
        let Some(start) = start else {
            return outcome;
        };
        if let Some(why) = halted(ctx, stop, index, req) {
            let _ = node.external_ended(task, start.step, false, &why);
            return done(Status::Blocked, why, outcome.step);
        }
        let (reply, answer) = oneshot::channel();
        send(ChatCall::Ask {
            task: task.to_owned(),
            chat: ctx.chat.clone(),
            to: text("to"),
            text: text("text"),
            reply,
        });
        let sent = hear(answer, stop)
            .unwrap_or_else(|| Err("It is not known whether the question was sent.".into()));
        let note = match &sent {
            Ok(_) => "the question was sent",
            Err(why) => why,
        };
        let _ = node.external_ended(task, start.step, sent.is_ok(), note);
        return match sent {
            Ok(body) => done(Status::Ok, body, outcome.step),
            Err(why) => done(Status::Error, why, outcome.step),
        };
    }
    if let Some(why) = halted(ctx, stop, index, req) {
        return halted_outcome(req, why, None);
    }
    if req.tool == "chat.list" {
        let (reply, answer) = oneshot::channel();
        send(ChatCall::List {
            chat: ctx.chat.clone(),
            reply,
        });
        return match hear(answer, stop) {
            Some(Ok(body)) => {
                // Page titles are content from outside.
                let _ = node.set_tainted(task);
                done(Status::Ok, body, None)
            }
            Some(Err(why)) => done(Status::Error, why, None),
            None => done(Status::Error, LOST.into(), None),
        };
    }
    let (reply, answer) = oneshot::channel();
    send(ChatCall::Answer {
        task: task.to_owned(),
        chat: ctx.chat.clone(),
        id: text("id"),
        wait_secs: req
            .args
            .get("wait_secs")
            .and_then(serde_json::Value::as_u64),
        reply,
    });
    match hear(answer, stop) {
        Some(Ok(told)) => {
            if told.answer && node.set_tainted(task).is_err() {
                return done(
                    Status::Error,
                    "Galamay could not record that another AI's words were read, so it does not give them.".into(),
                    None,
                );
            }
            done(Status::Ok, told.body, None)
        }
        Some(Err(why)) => done(Status::Error, why, None),
        None => done(Status::Error, LOST.into(), None),
    }
}

/// Runs one `proc.*` call: `proc.run` through the node (journal, approval
/// and the checks of section 6), then starts and waits for the command
/// without the gate; the other three on the chat's own processes.
#[allow(clippy::too_many_arguments)]
fn run_proc_call(
    node: &Node,
    gate: &Mutex<()>,
    ctx: &ProcCtx,
    task: &str,
    index: usize,
    req: &Request,
    approvals: &[Approval],
    stop: &AtomicBool,
) -> Outcome {
    let done = |status: Status, body: String, step: Option<u32>| Outcome {
        call_id: req.id.clone(),
        tool: req.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
    };
    if req.tool.starts_with("fs.watch") {
        return run_watch_call(gate, ctx, task, index, req, stop, done);
    }
    if req.tool == "proc.run" {
        let started = match take_gate(gate, ctx, stop, index, req) {
            Ok(_gate) => node.execute_run(task, req, approvals),
            Err(o) => return *o,
        };
        let (outcome, start) = match started {
            Ok(v) => v,
            Err(e) => return error_outcome(req, format!("Nothing was run: {e}")),
        };
        let Some(start) = start else {
            return outcome;
        };
        let rc = RunContext {
            chat: ctx.chat.clone(),
            label: ctx.label.clone(),
            tab: ctx.tab,
            card_id: ctx.cards.get(index).cloned().unwrap_or_default(),
            shell: None,
        };
        if let Some(why) = halted(ctx, stop, index, req) {
            let _ = node.run_not_started(task, start.step, &why);
            return done(Status::Blocked, why, outcome.step);
        }
        let n = match ctx.procs.start(&start, &rc) {
            Ok(n) => n,
            Err(why) => {
                return done(
                    Status::Error,
                    format!("The command could not start: {why}"),
                    outcome.step,
                );
            }
        };
        stop_if_told(ctx, stop, n);
        let first_wait = if start.background {
            start.wait_secs
        } else {
            None
        };
        let waited = ctx.procs.wait_run(
            n,
            start.until.as_deref(),
            first_wait,
            start.stop_at_limit,
            stop,
        );
        let (ok, body) = ctx.procs.run_result(n, None);
        let status = match waited {
            Waited::Running if start.background => Status::Ok,
            Waited::Running => Status::Running,
            Waited::Ended if ok => Status::Ok,
            Waited::Ended => Status::Error,
        };
        return done(status, body, outcome.step);
    }
    let call = match galamay_node::parse_proc_call(&req.tool, &req.args) {
        Ok(c) => c,
        // What was to be typed is not told of.
        Err(why) => {
            let why = if req.tool == "proc.write" {
                "Nothing was typed.".to_owned()
            } else {
                why
            };
            return done(Status::Error, why, None);
        }
    };
    match call {
        ProcCall::Restart { id } => {
            restart_call(node, gate, ctx, task, index, req, approvals, stop, &id)
        }
        ProcCall::Shell(call) => {
            shell_call(node, gate, ctx, task, index, req, approvals, stop, &call)
        }
        ProcCall::Write {
            id,
            text,
            enter,
            end,
            wait_secs,
            until,
        } => {
            let typing = Typing {
                id,
                text,
                enter,
                end,
                wait_secs,
                until,
            };
            write_call(node, gate, ctx, task, index, req, approvals, stop, typing)
        }
        ProcCall::List => done(Status::Ok, ctx.procs.ai_list(&ctx.chat, None), None),
        ProcCall::Ports { stop } => match ctx.procs.ai_ports(&ctx.chat, stop, None) {
            Ok(body) => done(Status::Ok, body, None),
            Err(why) => done(Status::Blocked, why, None),
        },
        ProcCall::TodoWrite { items, note } => {
            let mut body = ctx.todos.write(&ctx.chat, task, &ctx.label, items);
            if let Some(note) = note {
                body = format!("{note}\n{body}");
            }
            // An engine that is stopping hears nothing more.
            let _ = ctx.tx.send(JobMsg::TodoWritten {
                task: task.to_owned(),
            });
            done(Status::Ok, body, None)
        }
        ProcCall::TodoRead => done(Status::Ok, ctx.todos.read(&ctx.chat), None),
        ProcCall::ProjectInstructions { path } => {
            match ctx
                .workstyle
                .project_instructions(node, path.as_deref(), ctx.mask_secrets)
            {
                Ok((body, content)) => {
                    // The text of a file is content from outside: the calls
                    // after it are planned as tainted (section 7 item 8).
                    if content {
                        let _ = node.set_tainted(task);
                    }
                    done(Status::Ok, body, None)
                }
                Err(why) => done(Status::Error, why, None),
            }
        }
        ProcCall::SkillsList => done(Status::Ok, ctx.workstyle.skills_list(node), None),
        ProcCall::SkillsRead { name } => match ctx.workstyle.skills_read(node, &name) {
            Ok(body) => {
                let _ = node.set_tainted(task);
                done(Status::Ok, body, None)
            }
            Err(why) => done(Status::Error, why, None),
        },
        ProcCall::PlanEnter => match ctx.chats.enter_plan(&ctx.chat, &ctx.label) {
            PlanReply::Text(body) => {
                // The chat's instructions now carry the plan mode line.
                let _ = ctx.tx.send(JobMsg::PlanEntered {
                    chat: ctx.chat.clone(),
                });
                done(Status::Ok, body, None)
            }
            PlanReply::Fail(why) => done(Status::Error, why, None),
        },
        ProcCall::PlanSubmit { text } => {
            let call_stop = ctx.call_stops.get(index);
            let mut stops: Vec<&AtomicBool> = vec![stop];
            stops.extend(call_stop.map(|s| s.as_ref()));
            match ctx.chats.submit_plan(&ctx.chat, &ctx.label, &text, &stops) {
                PlanReply::Text(body) => done(Status::Ok, body, None),
                PlanReply::Fail(why) => done(Status::Error, why, None),
            }
        }
        ProcCall::Stop { id } => match ctx.procs.ai_stop(&id, &ctx.chat, None) {
            Ok(body) => done(Status::Ok, body, None),
            Err(why) => done(Status::Error, why, None),
        },
        ProcCall::Read {
            id,
            form,
            wait_secs,
            until,
        } => match ctx.procs.ai_read(
            &id,
            &ctx.chat,
            &form,
            wait_secs,
            until.as_deref(),
            stop,
            None,
        ) {
            Ok((body, output)) => {
                // Output of a command is content from outside: the calls
                // after it are planned as tainted (section 7 item 8).
                if output {
                    let _ = node.set_tainted(task);
                }
                done(Status::Ok, body, None)
            }
            Err(why) => done(Status::Error, why, None),
        },
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    mod edges;
    mod edges2;
    mod edges3;
    mod guards;
    mod handlers;
    mod jobs;
    mod programs;
    pub(super) mod rig;
    mod runner;

    use super::*;
    use galamay_node::{Effect as NodeEffect, Kind, Verdict};

    pub(super) fn plan(effects: &[(&str, Option<&str>, Option<&str>)]) -> Planned {
        Planned {
            call_id: "c".into(),
            tool: "fs.write".into(),
            verdict: Verdict::NeedsApproval,
            reason: String::new(),
            kind: Some(Kind::Write),
            reversible: true,
            summary: String::new(),
            effects: effects
                .iter()
                .map(|(op, from, to)| NodeEffect {
                    op: (*op).into(),
                    from: from.map(Into::into),
                    to: to.map(Into::into),
                })
                .collect(),
            contents: None,
            tainted: false,
            moves_folder: false,
            always_asks: false,
            critical: false,
            auto_allow: false,
            auto_run: None,
            content: None,
            command: None,
            external: None,
            run: None,
        }
    }

    /// The clipboard and screen tools ask in every mode, and neither the
    /// user's allow-list, a tool server or web host set to Allow, nor the
    /// chat's access level changes that (section 6, "Extra tools").
    #[test]
    fn the_clipboard_and_screen_tools_ask_whatever_else_would_allow_them() {
        use galamay_protocol::wire::Bytes32;
        let rules = crate::rules::CommandRules::empty();
        for tool in ["clipboard.read", "clipboard.write", "screen.capture"] {
            for auto_allow in [false, true] {
                for always_asks in [false, true] {
                    let mut p = plan(&[]);
                    p.tool = tool.into();
                    p.kind = Some(Kind::External);
                    p.auto_allow = auto_allow;
                    p.always_asks = always_asks;
                    let pv = CallPreview {
                        call_id: "c".into(),
                        tool: tool.into(),
                        summary: String::new(),
                        risk: Risk::External,
                        reversible: false,
                        reason: String::new(),
                        effects: Vec::new(),
                        preview: Bytes32::new([0; 32]),
                        contents: None,
                        content: None,
                        command: None,
                        external: None,
                        extra: None,
                    };
                    for mode in [
                        ApprovalMode::Manual,
                        ApprovalMode::AcceptEdits,
                        ApprovalMode::Auto,
                        ApprovalMode::Bypass,
                    ] {
                        assert!(
                            !mode_allows(mode, &pv, &p),
                            "{tool} in {mode:?} (auto_allow {auto_allow}, always_asks {always_asks})"
                        );
                        assert!(auto_rule(mode, &p, &rules).is_none(), "{tool} {mode:?}");
                    }
                }
            }
        }
        // The access level cannot lower the bar either: these tools need
        // Full, and a lower level refuses them before they are planned.
        for tool in ["clipboard.read", "clipboard.write", "screen.capture"] {
            assert_eq!(
                galamay_protocol::access::required_level(tool),
                galamay_protocol::access::AccessLevel::Full
            );
        }
    }

    #[test]
    fn calls_run_one_at_a_time_by_default() {
        let a = plan(&[("mkdir", None, Some("C:/d"))]);
        let b = plan(&[("move", Some("C:/f"), Some("C:/d/f"))]);
        let g = run_groups(&[Some(&a), Some(&b), None], &[false, false, false]);
        assert_eq!(g, vec![0..1, 1..2, 2..3]);
    }

    #[test]
    fn a_call_on_a_file_overwritten_earlier_in_the_batch_runs_with_it() {
        let w = plan(&[("overwrite", None, Some("C:/f"))]);
        let m = plan(&[("mkdir", None, Some("C:/d"))]);
        let mv = plan(&[("move", Some("C:/f"), Some("C:/d/f"))]);
        let other = plan(&[("delete", Some("C:/g"), None)]);
        let g = run_groups(
            &[Some(&other), Some(&w), Some(&m), Some(&mv), Some(&other)],
            &[false; 5],
        );
        assert_eq!(g, vec![0..1, 1..4, 4..5]);
    }

    #[test]
    fn a_group_never_spans_a_refused_call() {
        let w = plan(&[("overwrite", None, Some("C:/f"))]);
        let d = plan(&[("delete", Some("C:/f"), None)]);
        let g = run_groups(&[Some(&w), None, Some(&d)], &[false, true, false]);
        assert_eq!(g, vec![0..1, 1..2, 2..3]);
        let g = run_groups(&[Some(&w), Some(&d)], &[false, true]);
        assert_eq!(g, vec![0..1, 1..2]);
    }
}

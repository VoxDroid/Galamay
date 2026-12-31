//! Events for the desktop app (and `galamayd`).
//!
//! Subscribe with [`crate::Engine::subscribe`]. Events are broadcast: a
//! subscriber that falls far behind misses the oldest ones and is told so by
//! the channel (`RecvError::Lagged`); the list and status calls of
//! [`crate::Engine`] always give the current state.

use galamay_node::{RecoveryReport, UndoFailure};
use galamay_protocol::wire::{ApprovalMode, CallPreview, Card, TabId, TaskState};
use serde::Serialize;

/// The kind of browser an extension's origin belongs to. Chrome, Edge, Brave
/// and the others built on Chromium cannot be told apart by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserFamily {
    /// `chrome-extension://`.
    Chromium,
    /// `moz-extension://`.
    Firefox,
}

/// Something the UI may want to show. Serialized with an `event` tag, as
/// `galamayd` prints it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
#[non_exhaustive]
pub enum EngineEvent {
    /// The AI started a command (section 6, "Commands").
    ProcessStarted {
        /// The process.
        info: Box<crate::procs::ProcessInfo>,
    },
    /// A process wrote output; at most four of these a second in all.
    /// [`crate::Engine::process_output`] reads the lines.
    ProcessOutput {
        /// The process, such as `p3`.
        id: String,
        /// Its lines so far.
        lines: u64,
    },
    /// A process changed: it moved to the background, its limit changed,
    /// or it ended.
    ProcessChanged {
        /// The process as it is now.
        info: Box<crate::procs::ProcessInfo>,
    },
    /// A background process failed: it exited with another code than 0,
    /// or was stopped for too much output.
    ProcessNotice {
        /// The process.
        id: String,
        /// What it is called: its program and id, such as `npm run dev
        /// (p1)`. `what` starts with it, so the window needs it no second
        /// time.
        #[serde(skip)]
        name: String,
        /// What happened, in plain words.
        what: String,
    },
    /// A connected server changed: it connected, failed, or its tools
    /// changed. Read the new state with `Engine::mcp_servers`.
    ServersChanged {},
    /// The chat tabs the extension reported, or the sites it listed,
    /// changed: a tab opened, closed, changed state, title, mode or
    /// visibility, or the session opened or closed. Read them with
    /// `Engine::chats` and `Engine::sites`.
    ChatsChanged {},
    /// A program connected to the tool server, or one is gone. Read them
    /// with `Engine::connected_programs`.
    ProgramsChanged {},
    /// The link server listens on this port.
    Listening {
        /// The port.
        port: u16,
    },
    /// The node found interrupted steps when it opened its journal. The
    /// user may want to undo these tasks.
    Recovered {
        /// What recovery found.
        report: RecoveryReport,
    },
    /// The extension answered a site probe (section 3, `probe_result`).
    ProbeReport {
        /// What it found.
        report: crate::probe::ProbeReport,
    },
    /// The extension's session opened or closed.
    Connection {
        /// Whether a session is open now.
        connected: bool,
        /// The extension's version, when connected.
        #[serde(skip_serializing_if = "Option::is_none")]
        ext_version: Option<String>,
    },
    /// An extension of another browser than the paired one asked to connect
    /// and was refused. Sent when the first of a row of tries comes, not for
    /// each; [`crate::EngineStatus::other_browser`] has it for a while.
    OtherBrowser {
        /// Which kind of browser.
        browser: BrowserFamily,
    },
    /// Pairing started; the code was returned to the caller.
    PairingOpened {
        /// Seconds the code stays valid.
        expires_in_secs: u64,
    },
    /// The pairing code is no longer usable. Sent once per code, at the
    /// moment it ends; from then on `pairing_open` in the status is false.
    PairingClosed {
        /// Why, in plain language.
        reason: String,
        /// Why, for the app to word itself.
        cause: PairingClosedCause,
    },
    /// Several wrong codes locked pairing: no code can be made or used until
    /// the lock ends or the user ends it in the app. From then on the status
    /// has `pairing_lock`.
    PairingLocked {
        /// Seconds the lock lasts.
        remaining_secs: u64,
    },
    /// The user ended the lock early in the app.
    PairingUnlocked,
    /// An extension paired: the session exchange confirmed the new key and
    /// it is stored. Comes right before `pairing_closed` (cause `paired`).
    Paired {
        /// Its origin.
        origin: String,
    },
    /// The pairing was removed.
    Unpaired,
    /// A task started or changed state.
    Task {
        /// The task.
        task: String,
        /// Its chat tab.
        tab: TabId,
        /// The new state.
        state: TaskState,
        /// Why, when there is a reason.
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// The user's request that started it.
        goal: String,
        /// The chat it came from: site and title.
        chat: galamay_protocol::wire::ChatLabel,
    },
    /// What Galamay is doing for a task changed (section 3,
    /// `task_state.activity`).
    Activity {
        /// The task.
        task: String,
        /// Its chat tab.
        tab: TabId,
        /// What it is doing now.
        activity: galamay_protocol::wire::Activity,
    },
    /// Cards of a task were created or changed.
    Cards {
        /// The task.
        task: String,
        /// Its chat tab.
        tab: TabId,
        /// The changed cards.
        cards: Vec<Card>,
    },
    /// Calls wait for the user's approval. Answer with
    /// [`crate::Engine::decide`] or in the extension. Sent again, with only
    /// the calls still waiting, after every decision (from either) that
    /// leaves some undecided; it replaces the one before for that task.
    ApprovalPending {
        /// The task.
        task: String,
        /// Its chat tab.
        tab: TabId,
        /// The calls still waiting for a decision.
        calls: Vec<CallPreview>,
        /// The chat it came from: site and title.
        chat: galamay_protocol::wire::ChatLabel,
        /// What tools may run in that chat now. A call above it is refused
        /// whatever is decided.
        access: galamay_protocol::access::AccessLevel,
        /// Whether plan mode is on in that chat.
        plan: bool,
    },
    /// The task no longer waits for approval (decided, cancelled by the
    /// user's message, or ended).
    ApprovalClosed {
        /// The task.
        task: String,
    },
    /// An undo finished.
    UndoReport {
        /// The task.
        task: String,
        /// Steps reversed.
        restored: u32,
        /// Steps not reversed, and why.
        failed: Vec<UndoFailure>,
    },
    /// A reply from the AI was not acted on.
    ReplyIgnored {
        /// The chat tab.
        tab: TabId,
        /// The reply's turn.
        turn: u64,
        /// Why.
        reason: String,
    },
    /// A reply from the AI was too large to read (section 3, "Reply size").
    /// Nothing of it ran; the AI was told, and it counts as a format error
    /// of the tab's task.
    ReplyTooLarge {
        /// The chat tab.
        tab: TabId,
        /// The reply's turn.
        turn: u64,
        /// The reply's length in UTF-16 code units.
        chars: u64,
        /// The limit.
        limit: u64,
    },
    /// The approval mode changed (section 7, "Approval modes"). The mode
    /// in force is also in [`crate::EngineStatus`] and
    /// [`crate::Engine::mode`].
    ModeChanged {
        /// The mode now in force.
        mode: ApprovalMode,
        /// The mode before.
        previous: ApprovalMode,
        /// Who changed it.
        by: ModeSource,
    },
    /// The access level or plan switch of a chat changed (section 7,
    /// "Access level per chat" and "Plan mode"). Only the user's choices in
    /// the desktop app and the AI's `plan.enter` cause it.
    AccessChanged {
        /// The chat's id.
        chat: String,
        /// What tools may run in it now: its level, or read only in plan
        /// mode.
        access: galamay_protocol::access::AccessLevel,
        /// Whether plan mode is on.
        plan: bool,
    },
    /// The level of a chat that has none of its own changed.
    DefaultAccessChanged {
        /// The new default level.
        access: galamay_protocol::access::AccessLevel,
    },
    /// The AI sent a plan and waits for the user to approve or reject it.
    /// Answer with [`crate::Engine::answer_plan`].
    PlanSubmitted {
        /// The chat: site and title.
        chat: galamay_protocol::wire::ChatLabel,
        /// Which plan of the chat this is.
        seq: u64,
        /// The plan.
        text: String,
    },
    /// A plan is no longer waiting: answered, taken back, replaced by a
    /// newer one, or its task stopped.
    PlanClosed {
        /// The chat's id.
        chat: String,
        /// Which plan it was.
        seq: u64,
        /// Whether the user approved it.
        approved: bool,
    },
    /// The schedules, or the chats whose ended processes the AI is told of,
    /// changed (section 12). Read them with `Engine::unattended`.
    UnattendedChanged {},
    /// A message Galamay should have sent by itself was not sent, or it
    /// stopped sending them somewhere.
    UnattendedNotice {
        /// What happened, in plain words.
        what: String,
    },
    /// Something the user should know that is not an error of a request.
    Warning {
        /// Plain-language text.
        message: String,
    },
}

/// Who changed the approval mode (`by` of [`EngineEvent::ModeChanged`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeSource {
    /// The desktop app, through [`crate::Engine::set_mode`] (or `galamayd`).
    App,
    /// The extension, with `set_mode`; it can only lower the mode.
    Extension,
}

/// Why a pairing code ended (`cause` of [`EngineEvent::PairingClosed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PairingClosedCause {
    /// An extension paired with it.
    Paired,
    /// All five of its attempts failed: wrong tags, refused shares, or
    /// exchanges that ended before a right tag.
    Attempts,
    /// Its 120 seconds ran out.
    Expired,
    /// Pairing was started again, which made a new code.
    Replaced,
    /// The user cancelled pairing.
    Cancelled,
    /// The right tag arrived, but the pairing record could not be written.
    Error,
    /// The right tag arrived, but the extension did not confirm the new key
    /// with the session exchange on the same connection: the connection
    /// ended, the session proof was wrong, or 10 seconds passed. The
    /// earlier pairing, if any, stays in force.
    Unfinished,
    /// Several wrong codes locked pairing, which ended the code.
    Locked,
}

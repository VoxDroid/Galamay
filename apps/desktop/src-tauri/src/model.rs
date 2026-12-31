//! What the commands send to the window. Field names are snake_case JSON,
//! mirrored by `src/lib/types.ts`.

use galamay_engine::{
    Access, Activity, ApprovalMode, Card, ChatLabel, ControlEndpoint, EngineEvent, JournalEntry,
    PairingDetails, PathStyle, PendingApproval, ProbeReport, RecoveryReport, Remember, Risk,
    SafetySettings, TabId, TaskState, TodoCount, TodoList, UndoReport, WatchInfo,
};
use galamay_engine::{AccessLevel, ChatAccess, PendingPlan, SiteSize};
use serde::{Deserialize, Serialize};

use crate::store::{CloseWindow, FirstSetup, Look};

/// Why the engine could not start, sorted so the window can say what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    /// Every port from 47615 to 47624 is taken.
    Ports,
    /// Another running copy holds the data folder.
    InUse,
    /// The data folder could not be created, opened or written.
    DataFolder,
    /// The journal database could not be opened.
    Journal,
    /// Anything else.
    Other,
}

/// The engine's life, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineView {
    /// Starting (or restarting after "Try again").
    Starting,
    /// Running and serving the extension.
    Running,
    /// It could not start.
    Failed {
        /// What kind of problem.
        kind: FailureKind,
        /// What to do, in plain language.
        message: String,
        /// The engine's own words, for the "details" line.
        detail: String,
    },
    /// Stopped because the app is quitting.
    Stopped,
}

/// The pairing code on screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairingView {
    /// Six digits.
    pub code: String,
    /// Milliseconds the code stays valid, from now.
    pub expires_in_ms: u64,
    /// The full lifetime of a code, for the time bar.
    pub lifetime_ms: u64,
}

/// The connection and pairing state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatusView {
    /// The port the link listens on.
    pub port: u16,
    /// Whether the extension has a session open.
    pub connected: bool,
    /// The extension's version, when connected.
    pub ext_version: Option<String>,
    /// The paired extension's origin, when paired.
    pub paired_origin: Option<String>,
    /// What is known of the paired extension: the name the user gave it, its
    /// browser, its version, when it paired and when it last connected.
    pub paired: Option<PairingDetails>,
    /// The kind of browser whose extension was refused a moment ago because another one is paired.
    pub other_browser: Option<galamay_engine::BrowserFamily>,
    /// The code on screen, while pairing.
    pub pairing: Option<PairingView>,
    /// The pairing lock after several wrong codes, while there is one.
    pub pairing_lock: Option<galamay_engine::PairingLockStatus>,
    /// Tasks that are not ended.
    pub open_tasks: usize,
    /// The approval mode in force.
    pub mode: ApprovalMode,
    /// The access level of a chat that has none of its own (protocol
    /// section 7, "Access level per chat").
    pub default_access: AccessLevel,
    /// How many chats are in plan mode.
    pub plans_on: usize,
}

/// A granted folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScopeView {
    /// The folder's real location, as the engine records it.
    pub path: String,
    /// Read only or read and write.
    pub access: Access,
    /// When it was granted, seconds since 1970.
    pub added_at: i64,
    /// Whether the folder is still there.
    pub exists: bool,
    /// Whether the AI may run commands in it.
    pub commands: bool,
}

/// A task's state in the history, including states the engine itself does
/// not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryState {
    /// Calls are running.
    Running,
    /// Waiting for the user's approval.
    WaitingApproval,
    /// Paused; the user is asked.
    Paused,
    /// Finished.
    Done,
    /// Stopped by the user.
    Stopped,
    /// Failed.
    Failed,
    /// The journal has it but the engine's task record does not (a task
    /// from before the record began, or one the record no longer keeps).
    Unknown,
}

impl From<TaskState> for HistoryState {
    fn from(s: TaskState) -> Self {
        match s {
            TaskState::Running => HistoryState::Running,
            TaskState::WaitingApproval => HistoryState::WaitingApproval,
            TaskState::Paused => HistoryState::Paused,
            TaskState::Done => HistoryState::Done,
            TaskState::Stopped => HistoryState::Stopped,
            TaskState::Failed => HistoryState::Failed,
        }
    }
}

/// One task in the history list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryRow {
    /// Task id.
    pub task: String,
    /// The user's request, when known.
    pub goal: Option<String>,
    /// Its state.
    pub state: HistoryState,
    /// Why, when there is a reason.
    pub reason: Option<String>,
    /// When it started, seconds since 1970.
    pub started_at: i64,
    /// Whether it is still open.
    pub live: bool,
    /// Journal rows.
    pub steps: u32,
    /// Rows that changed something and can be undone.
    pub done: u32,
    /// Rows that were undone.
    pub undone: u32,
    /// Steps that can still be undone.
    pub undoable: u32,
    /// How far the AI's own task list of this task is, when it wrote one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todo: Option<TodoCount>,
    /// Whether file content was shown to the AI in this task.
    pub tainted: bool,
    /// Whether recovery found an interrupted step in it at start.
    pub recovered: bool,
    /// The chat it came from (site and title), when the engine knows.
    pub chat: Option<ChatLabel>,
    /// The chat's browser tab, when the engine knows.
    pub tab: Option<TabId>,
    /// What Galamay is doing for it now, while it is open.
    pub activity: Option<Activity>,
}

/// Everything the window needs at once.
#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    /// The engine's life.
    pub engine: EngineView,
    /// The data folder.
    pub data_dir: String,
    /// The app's version.
    pub app_version: String,
    /// Connection and pairing, while the engine runs.
    pub status: Option<StatusView>,
    /// Granted folders.
    pub scopes: Vec<ScopeView>,
    /// Calls waiting for approval.
    pub approvals: Vec<PendingApproval>,
    /// Tasks, newest first.
    pub history: Vec<HistoryRow>,
    /// What recovery found at start.
    pub recovery: RecoveryReport,
    /// Warnings from the start.
    pub warnings: Vec<String>,
    /// What closing the window does.
    pub close_window: CloseWindow,
    /// Whether Windows starts Galamay when the user signs in.
    pub start_at_login: bool,
    /// Whether Galamay then starts in the tray.
    pub start_in_tray: bool,
    /// Whether a Windows notification says, while the window is hidden, how
    /// many changes wait for an answer.
    pub notify_when_hidden: bool,
    /// How the window looks.
    pub look: Look,
    /// Whether Galamay looks for updates by itself.
    pub look_for_updates: bool,
    /// What a new copy set up by itself when its first browser paired: null
    /// on a copy used before, and once seen.
    pub first_setup: Option<FirstSetup>,
    /// A copy set up before 0.5 still asks: offer once to let it work without
    /// asking (`take_open_defaults`, `dismiss_open_offer`).
    pub open_offer: bool,
    /// The folder a browser loads the extension from, kept up to date by the
    /// app; null in a build that carries no extension.
    pub extension_folder: Option<String>,
    /// Why that folder could not be written, when it could not.
    pub extension_problem: Option<String>,
    /// The AI's processes, while the engine runs.
    pub processes: Vec<galamay_engine::ProcessInfo>,
    /// The process settings, while the engine runs.
    pub process_settings: Option<galamay_engine::ProcessSettings>,
    /// The attachment settings, while the engine runs.
    pub attachment_settings: Option<galamay_engine::AttachmentSettings>,
    /// The safety settings, while the engine runs.
    pub safety_settings: Option<SafetySettings>,
    /// The rules of the Auto allow-list, while the engine runs.
    pub command_rules: Vec<galamay_engine::CommandRule>,
    /// The extra tools' switches, while the engine runs.
    pub extra_tools: Option<galamay_engine::ExtraTools>,
    /// The control server: whether it is on, whether it may send messages
    /// into chats, and where it is with its token while it runs.
    pub control: Option<ControlStatus>,
    /// The tool server for other programs, while the engine runs.
    pub tool_server: Option<ToolServerView>,
    /// The newest site check of each chat tab of the history that has one.
    /// Later reports come as events.
    pub probes: Vec<ProbeReport>,
    /// The AI's task list of each chat, the one written last first.
    pub todo_lists: Vec<TodoList>,
    /// What each chat was given at its start from the user's instruction
    /// files and skills, the newest chat first.
    pub instruction_uses: Vec<galamay_engine::ChatInstructions>,
    /// The settings for instruction files and skills, while the engine runs.
    pub workstyle_settings: Option<galamay_engine::WorkStyleSettings>,
    /// The AI's running watches on files and folders, the newest first.
    pub watches: Vec<WatchInfo>,
    /// The cards of the calls running now, by task, with when each started,
    /// when Galamay stops waiting and its progress: for a window that opens
    /// or reloads while calls run. Later changes come as card events.
    pub running_calls: std::collections::HashMap<String, Vec<Card>>,
    /// How the engine's system writes paths, from the engine. Display only;
    /// paths sent to the engine are never rewritten.
    pub path_style: PathStyle,
    /// Each chat with a tab, or with a level or plan switch of its own, and
    /// what may run in it, while the engine runs.
    pub chat_access: Vec<ChatAccess>,
    /// Plans the AI sent that wait for the user's answer.
    pub pending_plans: Vec<PendingPlan>,
    /// The size of a result for each site, while the engine runs.
    pub site_sizes: Vec<SiteSize>,
}

/// The tool server as the window shows it, with the programs connected to
/// it. Its token is not here: the window asks for it only when the user
/// presses Show or Copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolServerView {
    /// Whether it is on, its address, and why it does not run.
    #[serde(flatten)]
    pub status: galamay_engine::ToolServerStatus,
    /// The programs connected now, the one connected first at the top.
    pub programs: Vec<galamay_engine::ProgramInfo>,
}

/// The control server as the window shows it. The token is the secret that
/// a local program needs; the window shows it only when the user asks, and
/// never writes it anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ControlStatus {
    /// Whether the server runs.
    pub enabled: bool,
    /// Whether a program may type a message into a chat. Never on while the
    /// server is off.
    pub allow_send: bool,
    /// Whether an agent may switch a site's Chat and Task mode in a chat that
    /// has messages. Meaningful only while the server runs.
    pub allow_mode_switch: bool,
    /// Where the server is and its token; `None` while it is off.
    pub endpoint: Option<ControlEndpoint>,
}

/// A decision the user made on calls they were shown.
#[derive(Debug, Clone, Deserialize)]
pub struct DecideInput {
    /// The task.
    pub task: String,
    /// The calls as they were shown, each with the preview token of the
    /// approval on screen. The engine decides nothing if any token is not
    /// the one of the call waiting now.
    pub calls: Vec<ShownCall>,
    /// Allow or deny.
    pub allow: bool,
    /// For this call only, or for the tool for the rest of the task.
    pub remember: Remember,
}

/// One call the user answered, as it was on screen. The window sends the
/// whole preview; only these fields are read.
#[derive(Debug, Clone, Deserialize)]
pub struct ShownCall {
    /// The call id.
    pub call_id: String,
    /// The preview token of the approval that was shown.
    pub preview: String,
    /// The risk that was shown.
    pub risk: Risk,
    /// What it changes, as shown; only each effect's `op` is read.
    #[serde(default)]
    pub effects: Vec<serde_json::Value>,
    /// What a folder it moves or deletes holds, when shown.
    #[serde(default)]
    pub contents: Option<serde_json::Value>,
}

impl ShownCall {
    /// Whether it moves a whole folder: a move whose preview lists what the
    /// folder holds. Such a move asks every time, like a delete.
    pub fn moves_folder(&self) -> bool {
        self.contents.is_some()
            && self
                .effects
                .iter()
                .any(|e| e.get("op").and_then(|o| o.as_str()) == Some("move"))
    }
}

/// The result of an undo, with the task's journal after it.
#[derive(Debug, Clone, Serialize)]
pub struct UndoOutcome {
    /// What was restored and what was not.
    pub report: UndoReport,
    /// The task's steps after the undo.
    pub journal: Vec<JournalEntry>,
}

/// Something for the window. Serialized with a `kind` tag.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiEvent {
    /// An engine event, as the engine serializes it.
    Engine {
        /// The event.
        event: EngineEvent,
    },
    /// Events were missed; reload everything.
    Resync,
    /// The engine started, failed or stopped.
    EngineState {
        /// Its life now.
        engine: EngineView,
    },
    /// The user closed the window and Settings says to ask what to do.
    CloseRequested,
    /// The user clicked the notification that changes wait for an answer:
    /// the window opens Approvals.
    ShowApprovals,
    /// The user clicked a notification about a process: the window opens
    /// Processes, at that process.
    ShowProcesses {
        /// The process, when the notification is about one.
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// The user clicked a notification about a message Galamay did not send
    /// by itself: the window opens Scheduled messages.
    ShowSchedules,
    /// The user clicked a notification that a task ended or paused: the
    /// window opens Home.
    ShowHome,
    /// The user dropped something on the window: the full path of the first
    /// item. Nothing was read of it and nothing is granted.
    Dropped {
        /// The path, not yet checked.
        path: String,
    },
    /// The user asked to quit while the AI's processes run: the window asks
    /// first.
    QuitRequested,
    /// Looking for, downloading or installing an update went on.
    Update {
        /// Where it stands.
        update: crate::updates::UpdateView,
    },
}

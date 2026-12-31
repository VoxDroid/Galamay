//! The command layer: everything the window can ask for, on top of a real
//! [`Engine`], with no dependency on Tauri so it can be tested on its own.
//!
//! The engine lives in a slot behind a read-write lock. Commands hold the
//! read side while they talk to the engine; quitting takes the write side,
//! so it waits for commands in flight and then stops the engine cleanly.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Instant;

use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, Bytes32, Card, CardStatus, CommandRule,
    ControlSettings, DecidedCall, Engine, EngineConfig, EngineError, EngineEvent, EngineStatus,
    JournalEntry, LiveTask, McpConfig, NodeError, NodeOptions, OutputPage, PAIRING_CODE_TTL,
    PROCESS_LOG_FOLDER, PathStyle, PendingApproval, ProbeReport, ProcessInfo, ProcessSettings,
    RecoveryReport, Remember, Risk, RuleDraft, SafetySettings, ScopeRemoval, ServerStatus,
    SignInPlan, TabId, TaskState, TaskSummary, TodoList, WatchInfo,
};
use galamay_engine::{AccessLevel, ChatAccess, PendingPlan, SiteSize, ToolGroup};
use galamay_engine::{ChatInstructions, SkillInfo, USER_FILE_MAX_CHARS, WorkStyleSettings};
use galamay_engine::{ExtraBackends, ExtraTools, WindowChoice};
use tokio::sync::{RwLock, RwLockReadGuard, broadcast};

use crate::detect;
use crate::error::AppError;
use crate::extension_copy::{self, ExtensionCopy};
use crate::model::{
    ControlStatus, DecideInput, EngineView, FailureKind, HistoryRow, HistoryState, PairingView,
    ScopeView, Snapshot, StatusView, ToolServerView, UiEvent, UndoOutcome,
};
use crate::notify::NativeWords;
use crate::store::{CloseWindow, FirstSetup, Look, PrefsFile};
use crate::validate;
use crate::validate::MAX_PATH_CHARS;

/// The user's hooks, and the file of a list that could not be read.
#[derive(Debug, Clone, serde::Serialize)]
pub struct HookList {
    pub hooks: Vec<galamay_engine::SavedHook>,
    pub lost: Option<String>,
}

/// How the app starts its engine.
#[derive(Debug, Clone, Default)]
pub struct CoreOptions {
    /// The port; `None` scans 47615 to 47624 as the protocol says. Tests use
    /// `Some(0)`.
    pub port: Option<u16>,
    /// Options for the node, such as the home folder for `~`.
    pub node_options: NodeOptions,
    /// Says whether Galamay runs with administrator rights instead of
    /// checking (for tests); `None` checks the real thing.
    pub elevated: Option<bool>,
    /// Where the extra tools reach the clipboard, the screens and the
    /// machine. `None` reaches nothing (tests); the app sets the real ones.
    pub extras: Option<ExtraBackends>,
    /// The desktop shows no tray icon (some Linux desktops), so nothing
    /// hides there without the user knowing how to get back.
    pub no_tray: bool,
    /// What a new copy may set up by itself once its first browser pairs;
    /// `None` sets up nothing (tests, a build of a developer, a data folder
    /// that was given).
    pub first_run: Option<FirstRun>,
    /// The approval mode of a data folder never used before. `Manual`
    /// (tests); the app sets `Bypass`.
    pub first_mode: ApprovalMode,
    /// Where the packages put the browser extension; `None` copies nothing.
    pub extension_source: Option<PathBuf>,
}

/// What a new copy may set up by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    /// The user's home folder, where the folder `Galamay` is made.
    pub home: PathBuf,
    /// Whether it may start with the computer: not a portable copy.
    pub at_sign_in: bool,
}

enum Slot {
    Starting,
    Running(Box<Engine>),
    Failed {
        kind: FailureKind,
        message: String,
        detail: String,
    },
    Stopped,
}

impl Slot {
    fn view(&self) -> EngineView {
        match self {
            Slot::Starting => EngineView::Starting,
            Slot::Running(_) => EngineView::Running,
            Slot::Failed {
                kind,
                message,
                detail,
            } => EngineView::Failed {
                kind: *kind,
                message: message.clone(),
                detail: detail.clone(),
            },
            Slot::Stopped => EngineView::Stopped,
        }
    }
}

struct ActivePairing {
    code: String,
    deadline: Instant,
}

/// Removes a task from the set of undos in flight when dropped.
struct UndoGuard<'a> {
    set: &'a Mutex<HashSet<String>>,
    task: String,
}

impl Drop for UndoGuard<'_> {
    fn drop(&mut self) {
        lock(self.set).remove(&self.task);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The history rows, newest first: by the time the task started, to the
/// millisecond the engine records, and tasks that started in the same
/// millisecond by task id, the greater first (the engine's own order). The
/// rows show the start in seconds, so the order is decided before that
/// rounding: two tasks started in the same second keep the order they
/// started in.
fn history_rows(
    mut tasks: Vec<TaskSummary>,
    live: &[LiveTask],
    recovered: &HashSet<String>,
) -> Vec<HistoryRow> {
    tasks.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    let live: HashMap<&str, &LiveTask> = live.iter().map(|l| (l.task.as_str(), l)).collect();
    tasks
        .iter()
        .map(|t| {
            let mut row = history_row(t, recovered.contains(&t.id));
            // An open task's state may have moved on since the list was
            // read; the live one is newer.
            if let Some(l) = live.get(t.id.as_str()) {
                row.live = true;
                row.state = HistoryState::from(l.state);
                row.reason = l.reason.clone();
                // The live label has the chat's title as it is now.
                if !l.chat.chat.is_empty() {
                    row.chat = Some(l.chat.clone());
                }
                row.tab = Some(l.tab);
                row.activity = Some(l.activity.clone());
            }
            row
        })
        .collect()
}

/// A history row from what the engine lists about a task.
fn history_row(t: &TaskSummary, recovered: bool) -> HistoryRow {
    let journal = t.journal.as_ref();
    HistoryRow {
        task: t.id.clone(),
        goal: Some(t.goal.clone()).filter(|g| !g.trim().is_empty()),
        state: t.state.map_or(HistoryState::Unknown, HistoryState::from),
        reason: t.reason.clone().filter(|r| !r.trim().is_empty()),
        // The record counts milliseconds, the window shows seconds.
        started_at: t.started_at.div_euclid(1000),
        live: false,
        steps: journal.map_or(0, |j| j.steps),
        done: journal.map_or(0, |j| j.done),
        undone: journal.map_or(0, |j| j.undone),
        undoable: journal.map_or(0, |j| j.undoable),
        todo: t.todo,
        tainted: journal.is_some_and(|j| j.tainted),
        recovered,
        chat: t.chat.clone().filter(|c| !c.chat.is_empty()),
        tab: t.tab,
        activity: None,
    }
}

/// Sorts a start failure and words it for the user.
pub fn describe_start_failure(e: &EngineError, data_dir: &Path) -> (FailureKind, String) {
    let shown = data_dir.display();
    match e {
        EngineError::NoPort => (
            FailureKind::Ports,
            "Galamay could not open its connection for the browser extension, because ports 47615 to 47624 on this computer are all in use by other programs. Close the program that uses them, or restart the computer, then press Try again.".into(),
        ),
        EngineError::Bind { port, .. } => (
            FailureKind::Ports,
            format!(
                "Galamay could not open its connection for the browser extension on port {port}, because another program uses it. Close that program, then press Try again."
            ),
        ),
        EngineError::Node(NodeError::InUse(_)) => (
            FailureKind::InUse,
            format!(
                "Another copy of Galamay is already using its data folder ({shown}). Close the other copy, then press Try again."
            ),
        ),
        EngineError::Node(NodeError::DataDir { .. }) | EngineError::Io(_) => (
            FailureKind::DataFolder,
            format!(
                "Galamay could not use its data folder ({shown}). Check that the folder exists, is not read-only and that the disk is not full, then press Try again."
            ),
        ),
        EngineError::Node(NodeError::Database(_)) => (
            FailureKind::Journal,
            format!(
                "Galamay could not open its journal, the record it keeps so changes can be undone. It is in {shown}. Check that the disk is not full and that no other program has the file open, then press Try again."
            ),
        ),
        _ => (
            FailureKind::Other,
            "Galamay's engine could not start. Press Try again. If it keeps failing, restart the computer.".into(),
        ),
    }
}

/// The app's state around one engine.
pub struct AppCore {
    data_dir: PathBuf,
    opts: CoreOptions,
    slot: RwLock<Slot>,
    prefs: Mutex<PrefsFile>,
    /// The language the window shows and its words for the tray, once it
    /// said so.
    shown_language: Mutex<Option<(String, Option<NativeWords>)>>,
    pairing: Mutex<Option<ActivePairing>>,
    decide_gate: tokio::sync::Mutex<()>,
    undoing: Mutex<HashSet<String>>,
    unpairing: AtomicBool,
    quitting: AtomicBool,
    /// Whether the tray's menu has "Stop everything" now.
    tray_stop: AtomicBool,
    /// The extension's folder in the data folder, as the last start left it.
    extension: Mutex<ExtensionCopy>,
    events: broadcast::Sender<UiEvent>,
}

impl std::fmt::Debug for AppCore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppCore")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

impl AppCore {
    /// The app around a data folder. Nothing starts until [`AppCore::start`].
    pub fn new(data_dir: impl Into<PathBuf>, opts: CoreOptions) -> Arc<Self> {
        let data_dir = data_dir.into();
        let (events, _) = broadcast::channel(1024);
        let mut prefs = PrefsFile::open(&data_dir);
        if opts.no_tray {
            prefs.ask_in_a_new_copy();
        }
        Arc::new(Self {
            prefs: Mutex::new(prefs),
            shown_language: Mutex::new(None),
            data_dir,
            opts,
            slot: RwLock::new(Slot::Starting),
            pairing: Mutex::new(None),
            decide_gate: tokio::sync::Mutex::new(()),
            undoing: Mutex::new(HashSet::new()),
            unpairing: AtomicBool::new(false),
            quitting: AtomicBool::new(false),
            tray_stop: AtomicBool::new(false),
            extension: Mutex::default(),
            events,
        })
    }

    /// The data folder.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// A new receiver of the events for the window.
    pub fn subscribe(&self) -> broadcast::Receiver<UiEvent> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, e: UiEvent) {
        let _ = self.events.send(e);
    }

    /// Starts the engine, or does nothing if it runs. On failure the reason
    /// is kept for [`AppCore::engine_view`] and returned.
    pub async fn start(self: &Arc<Self>) -> Result<(), AppError> {
        if self.quitting.load(Ordering::SeqCst) {
            return Err(AppError::engine_down());
        }
        let mut slot = self.slot.write().await;
        if matches!(*slot, Slot::Running(_)) {
            return Ok(());
        }
        *slot = Slot::Starting;
        self.emit(UiEvent::EngineState {
            engine: EngineView::Starting,
        });
        // The file may have been unreadable before the folder was fixed.
        lock(&self.prefs).look_again(&self.data_dir);
        let mut cfg = EngineConfig::new(&self.data_dir);
        cfg.port = self.opts.port;
        cfg.node_options = self.opts.node_options.clone();
        cfg.elevated = self.opts.elevated;
        cfg.first_mode = self.opts.first_mode;
        if let Some(extras) = &self.opts.extras {
            cfg.extras = extras.clone();
        }
        cfg.app_version = env!("CARGO_PKG_VERSION").to_owned();
        // Before the engine listens, so that its first `welcome` is true.
        cfg.extension_version = self.copy_extension().await;
        let result = match Engine::start(cfg).await {
            Ok(engine) => {
                self.keep_old_bypass(&engine).await;
                let language = lock(&self.shown_language).as_ref().map(|(c, _)| c.clone());
                if language.is_some() {
                    let _ = engine.set_language(language).await;
                }
                let rx = engine.subscribe();
                tokio::spawn(forward(Arc::downgrade(self), rx));
                *slot = Slot::Running(Box::new(engine));
                Ok(())
            }
            Err(e) => {
                let (kind, message) = describe_start_failure(&e, &self.data_dir);
                let detail = e.to_string();
                *slot = Slot::Failed {
                    kind,
                    message: message.clone(),
                    detail,
                };
                Err(AppError::EngineDown(message))
            }
        };
        // A new copy's data folder is there only now.
        lock(&self.prefs).write_if_missing();
        self.emit(UiEvent::EngineState {
            engine: slot.view(),
        });
        result
    }

    /// Puts the packaged extension into the data folder and returns the
    /// version that lies there. What fails is kept for the window.
    async fn copy_extension(&self) -> Option<String> {
        let source = self.opts.extension_source.clone()?;
        let data_dir = self.data_dir.clone();
        let done = tokio::task::spawn_blocking(move || extension_copy::sync(&source, &data_dir));
        // The task ends early only if it panicked: then there is no copy.
        let copy = done.await.unwrap_or_default();
        let version = copy.version.clone();
        *lock(&self.extension) = copy;
        version
    }

    /// The folder to load in a browser, when there is one.
    pub fn extension_folder(&self) -> Result<PathBuf, AppError> {
        lock(&self.extension)
            .folder
            .clone()
            .filter(|f| std::fs::symlink_metadata(f).is_ok_and(|m| m.is_dir()))
            .ok_or_else(|| AppError::Failed("The browser extension's folder is not there.".into()))
    }

    /// Stops the engine and waits until its data folder is released. Safe to
    /// call more than once.
    pub async fn shutdown(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        let mut slot = self.slot.write().await;
        let old = std::mem::replace(&mut *slot, Slot::Stopped);
        if let Slot::Running(engine) = old {
            engine.stop().await;
        }
        *lock(&self.pairing) = None;
        self.emit(UiEvent::EngineState {
            engine: EngineView::Stopped,
        });
    }

    /// Whether the engine runs or is starting, without waiting. While the
    /// slot is busy (starting or stopping) the answer is yes.
    pub fn engine_may_be_running(&self) -> bool {
        match self.slot.try_read() {
            Ok(s) => matches!(*s, Slot::Running(_) | Slot::Starting),
            Err(_) => true,
        }
    }

    /// The engine's life.
    pub async fn engine_view(&self) -> EngineView {
        self.slot.read().await.view()
    }

    pub(crate) async fn engine(&self) -> Result<RwLockReadGuard<'_, Engine>, AppError> {
        let guard = self.slot.read().await;
        RwLockReadGuard::try_map(guard, |s| match s {
            Slot::Running(e) => Some(&**e),
            _ => None,
        })
        .map_err(|_| AppError::engine_down())
    }

    /// Keeps the pairing code on screen in step with an engine event.
    fn on_engine_event(&self, ev: &EngineEvent) {
        if matches!(
            ev,
            EngineEvent::Paired { .. } | EngineEvent::PairingClosed { .. }
        ) {
            *lock(&self.pairing) = None;
        }
    }

    // ------------------------------------------------------------------
    // Reading

    /// Connection and pairing.
    pub async fn status(&self) -> Result<StatusView, AppError> {
        let engine = self.engine().await?;
        let status = engine.status().await;
        status.map(|s| self.status_view(s)).map_err(Into::into)
    }

    /// The engine's status as the window shows it, with the pairing code
    /// while it is still the one on screen.
    fn status_view(&self, s: EngineStatus) -> StatusView {
        let pairing = {
            let mut p = lock(&self.pairing);
            let now = Instant::now();
            let live = p
                .as_ref()
                .is_some_and(|a| s.pairing_open && a.deadline > now);
            if !live {
                *p = None;
            }
            p.as_ref().map(|a| PairingView {
                code: a.code.clone(),
                expires_in_ms: u64::try_from(a.deadline.saturating_duration_since(now).as_millis())
                    .unwrap_or(u64::MAX),
                lifetime_ms: u64::try_from(PAIRING_CODE_TTL.as_millis()).unwrap_or(u64::MAX),
            })
        };
        StatusView {
            port: s.port,
            connected: s.connected,
            ext_version: s.ext_version,
            paired_origin: s.paired_origin,
            paired: s.pairing,
            other_browser: s.other_browser,
            pairing,
            pairing_lock: s.pairing_lock,
            open_tasks: s.open_tasks,
            mode: s.mode,
            default_access: s.default_access,
            plans_on: s.plans_on,
        }
    }

    /// Granted folders, each with whether it is still there.
    pub async fn scopes(&self) -> Result<Vec<ScopeView>, AppError> {
        let engine = self.engine().await?;
        let scopes = engine.scopes().await;
        tokio::task::spawn_blocking(move || {
            scopes.map(|scopes| {
                scopes
                    .into_iter()
                    .map(|s| ScopeView {
                        exists: Path::new(&s.path).is_dir(),
                        path: s.path,
                        access: s.access,
                        added_at: s.added_at,
                        commands: s.commands,
                    })
                    .collect::<Vec<_>>()
            })
        })
        .await
        .ok()
        .ok_or(AppError::Failed(
            "The folder list could not be read.".into(),
        ))
        .and_then(|views| views.map_err(Into::into))
    }

    /// Calls waiting for approval.
    pub async fn approvals(&self) -> Result<Vec<PendingApproval>, AppError> {
        let engine = self.engine().await?;
        engine.pending_approvals().await.map_err(Into::into)
    }

    /// Every task the engine knows, newest first: its goal, state and
    /// reason from the engine's task record, its steps from the journal.
    pub async fn history(&self) -> Result<Vec<HistoryRow>, AppError> {
        let engine = self.engine().await?;
        let tasks = engine.tasks().await;
        let live = engine.live_tasks().await;
        let recovered: HashSet<String> = engine.recovery().tasks().into_iter().collect();
        drop(engine);
        tasks
            .and_then(|tasks| live.map(|live| history_rows(tasks, &live, &recovered)))
            .map_err(Into::into)
    }

    /// One task's steps.
    pub async fn journal(&self, task: &str) -> Result<Vec<JournalEntry>, AppError> {
        let task = validate::task_id(task)?;
        let engine = self.engine().await?;
        journal_of(engine.journal(task).await)
    }

    /// What recovery found at start.
    pub async fn recovery(&self) -> RecoveryReport {
        match self.engine().await {
            Ok(e) => e.recovery().clone(),
            Err(_) => RecoveryReport::default(),
        }
    }

    /// Everything at once.
    pub async fn snapshot(&self) -> Snapshot {
        let engine = self.engine_view().await;
        let running = engine == EngineView::Running;
        let extension = lock(&self.extension).clone();
        let (warnings, recovery, path_style) = match self.engine().await {
            Ok(e) => (
                e.start_warnings().to_vec(),
                e.recovery().clone(),
                e.path_style(),
            ),
            // Before the engine runs nothing shows a path from it; the
            // engine would report the style of this same system.
            Err(_) => (Vec::new(), RecoveryReport::default(), PathStyle::native()),
        };
        let history = if running {
            self.history().await.unwrap_or_default()
        } else {
            Vec::new()
        };
        let probes = self
            .last_probes(&history.iter().filter_map(|h| h.tab).collect::<Vec<_>>())
            .await;
        Snapshot {
            engine,
            data_dir: self.data_dir.display().to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            status: if running {
                self.status().await.ok()
            } else {
                None
            },
            scopes: if running {
                self.scopes().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            approvals: if running {
                self.approvals().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            history,
            probes,
            processes: if running {
                self.processes().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            process_settings: if running {
                self.process_settings().await.ok()
            } else {
                None
            },
            attachment_settings: if running {
                self.attachment_settings().await.ok()
            } else {
                None
            },
            safety_settings: if running {
                self.safety_settings().await.ok()
            } else {
                None
            },
            command_rules: if running {
                self.command_rules().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            extra_tools: if running {
                self.extra_tools().await.ok()
            } else {
                None
            },
            control: if running {
                self.control_status().await.ok()
            } else {
                None
            },
            tool_server: if running {
                self.tool_server().await.ok()
            } else {
                None
            },
            todo_lists: if running {
                self.todo_lists().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            instruction_uses: if running {
                self.instruction_uses().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            workstyle_settings: if running {
                self.workstyle_settings().await.ok()
            } else {
                None
            },
            watches: if running {
                self.watches().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            running_calls: if running {
                self.running_calls().await.unwrap_or_default()
            } else {
                HashMap::new()
            },
            recovery,
            warnings,
            close_window: self.close_window(),
            start_in_tray: self.start_in_tray(),
            notify_when_hidden: self.notify_when_hidden(),
            look: self.look(),
            look_for_updates: self.look_for_updates(),
            first_setup: self.first_setup(),
            open_offer: running && !lock(&self.prefs).prefs.open_offered,
            extension_folder: extension.folder.map(|f| f.display().to_string()),
            extension_problem: extension.problem.then(|| extension_copy::PROBLEM.into()),
            // Filled in by the command, which can ask Windows.
            start_at_login: false,
            path_style,
            chat_access: if running {
                self.chat_access().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            pending_plans: if running {
                self.pending_plans().await.unwrap_or_default()
            } else {
                Vec::new()
            },
            site_sizes: if running {
                self.site_sizes().await.unwrap_or_default()
            } else {
                Vec::new()
            },
        }
    }

    // ------------------------------------------------------------------
    // Pairing

    /// Opens a new pairing code (voiding any earlier one).
    pub async fn start_pairing(&self) -> Result<PairingView, AppError> {
        let engine = self.engine().await?;
        let code = engine.start_pairing()?;
        let view = PairingView {
            code: code.code.clone(),
            expires_in_ms: u64::try_from(code.expires_in.as_millis()).unwrap_or(u64::MAX),
            lifetime_ms: u64::try_from(PAIRING_CODE_TTL.as_millis()).unwrap_or(u64::MAX),
        };
        *lock(&self.pairing) = Some(ActivePairing {
            code: code.code,
            deadline: Instant::now() + code.expires_in,
        });
        Ok(view)
    }

    /// Voids the pairing code. Returns whether one was active.
    pub async fn cancel_pairing(&self) -> Result<bool, AppError> {
        let engine = self.engine().await?;
        *lock(&self.pairing) = None;
        Ok(engine.cancel_pairing())
    }

    /// Ends a pairing lock early. Returns whether one was running. Only the
    /// user in this window reaches it.
    pub async fn unlock_pairing(&self) -> Result<bool, AppError> {
        let engine = self.engine().await?;
        Ok(engine.unlock_pairing())
    }

    /// Forgets the paired extension. A second call while one runs is refused.
    pub async fn unpair(&self) -> Result<bool, AppError> {
        if self.unpairing.swap(true, Ordering::SeqCst) {
            return Err(AppError::Busy("Unpairing is already in progress.".into()));
        }
        let result = async {
            let engine = self.engine().await?;
            engine.unpair().await.map_err(Into::into)
        }
        .await;
        self.unpairing.store(false, Ordering::SeqCst);
        result
    }

    /// Gives the pairing the name the user typed, or with `None` or a blank
    /// name takes the name away. Returns the name now in force.
    pub async fn rename_pairing(&self, name: Option<&str>) -> Result<Option<String>, AppError> {
        let name = validate::pairing_name(name)?;
        let engine = self.engine().await?;
        engine
            .rename_pairing(name)
            .map_err(AppError::from)
            .and_then(|named| {
                if named {
                    Ok(name.map(str::to_owned))
                } else {
                    Err(AppError::Changed(
                        "No browser is paired any more, so there is nothing to name.".into(),
                    ))
                }
            })
    }

    // ------------------------------------------------------------------
    // Folders

    /// Grants a folder.
    pub async fn add_folder(&self, path: &str, access: Access) -> Result<ScopeView, AppError> {
        let path = validate::folder_path(path)?;
        let engine = self.engine().await?;
        // A folder that has a grant keeps what was chosen for it, so picking or
        // dropping it again changes neither its access nor its commands; one
        // that was moved is listed where it is now.
        let listed = engine.listed_scope(&path).await;
        let access = listed.map_or(access, |s| s.access);
        let s = engine.add_scope(&path, access).await?;
        self.note_grant();
        Ok(ScopeView {
            exists: true,
            path: s.path,
            access: s.access,
            added_at: s.added_at,
            commands: s.commands,
        })
    }

    async fn listed(&self, engine: &Engine, path: &str) -> Result<(), AppError> {
        let scopes = engine.scopes().await.map_err(AppError::from);
        scopes.and_then(|scopes| {
            if scopes.iter().any(|s| s.path == path) {
                Ok(())
            } else {
                Err(AppError::Changed(
                    "This folder is no longer in the list. It may have been removed already."
                        .into(),
                ))
            }
        })
    }

    /// Changes a granted folder between read only and read and write.
    pub async fn set_folder_access(
        &self,
        path: &str,
        access: Access,
    ) -> Result<ScopeView, AppError> {
        let engine = self.listed_there(path).await?;
        let added = engine.add_scope(path, access).await;
        added
            .map(|s| ScopeView {
                exists: true,
                path: s.path,
                access: s.access,
                added_at: s.added_at,
                commands: s.commands,
            })
            .map_err(Into::into)
    }

    /// Makes a granted folder read and write with commands on or off, in one
    /// step: nothing else is ever in force in between.
    pub async fn set_folder_write(
        &self,
        path: &str,
        commands: bool,
    ) -> Result<ScopeView, AppError> {
        let engine = self.listed_there(path).await?;
        let s = engine.set_scope_write(path, commands).await?;
        Ok(ScopeView {
            exists: true,
            path: s.path,
            access: s.access,
            added_at: s.added_at,
            commands: s.commands,
        })
    }

    /// The engine, once `path` is a folder of the list that is still there.
    async fn listed_there(&self, path: &str) -> Result<RwLockReadGuard<'_, Engine>, AppError> {
        let engine = self.engine().await?;
        self.listed(&engine, path).await?;
        // The folder that stands there now has to be the listed one, and not
        // a link to another folder of the list.
        let there = engine.listed_scope(path).await;
        if there.is_none_or(|s| s.path != path) {
            return Err(AppError::Refused(
                "This folder is no longer there, so its access cannot be changed. Remove it from the list, or put the folder back and try again.".into(),
            ));
        }
        Ok(engine)
    }

    /// What removing a granted folder would change, in plain words, for the
    /// question before it. Changes nothing.
    pub async fn folder_removal(&self, path: &str) -> Result<ScopeRemoval, AppError> {
        let engine = self.engine().await?;
        self.listed(&engine, path).await?;
        engine.scope_removal(path).await.map_err(Into::into)
    }

    /// Removes a granted folder and says what is true now. `changes` is
    /// empty when the path named no grant.
    pub async fn remove_folder(&self, path: &str) -> Result<ScopeRemoval, AppError> {
        let engine = self.engine().await?;
        self.listed(&engine, path).await?;
        engine
            .remove_scope_report(path)
            .await
            .inspect(|_| self.forget_folder_made(path))
            .map_err(Into::into)
    }

    // ------------------------------------------------------------------
    // Approvals, tasks, undo

    /// Applies the user's decision to the calls that were on screen. Each
    /// call carries the preview token of the approval the user saw; if any
    /// is not the token of the call waiting now (withdrawn, replaced or
    /// changed in the meantime) the engine decides nothing.
    pub async fn decide(&self, input: DecideInput) -> Result<(), AppError> {
        let task = validate::task_id(&input.task)?.to_owned();
        let ids = validate::call_ids(input.calls.iter().map(|c| c.call_id.as_str()))?;
        let calls = ids
            .into_iter()
            .zip(&input.calls)
            .map(|(call_id, shown)| {
                Bytes32::parse(&shown.preview)
                    .map(|preview| DecidedCall { call_id, preview })
                    .ok_or_else(|| {
                        AppError::Invalid("The request on screen is not complete.".into())
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let remember = if input.allow {
            input.remember
        } else {
            Remember::Once
        };
        if remember == Remember::Task
            && input
                .calls
                .iter()
                .any(|c| c.risk != Risk::Write || c.moves_folder())
        {
            return Err(AppError::Invalid(
                "Deleting, replacing a file and moving a folder always need your answer each time, so they cannot be allowed for the whole task.".into(),
            ));
        }
        let Ok(_gate) = self.decide_gate.try_lock() else {
            return Err(AppError::Busy(
                "Your previous answer is still being sent.".into(),
            ));
        };
        let engine = self.engine().await?;
        engine
            .decide(&task, calls, input.allow, remember)
            .await
            .map_err(decision_refused)
    }

    // ------------------------------------------------------------------
    // Access level per chat, plan mode and the size of a result per site
    // (protocol sections 7 and 5). Set here and nowhere else: the user's
    // choices.

    /// Every chat with a tab or with a level or plan switch of its own.
    pub async fn chat_access(&self) -> Result<Vec<ChatAccess>, AppError> {
        self.engine().await?.chat_access().await.map_err(Into::into)
    }

    /// The plans the AI sent that wait for an answer.
    pub async fn pending_plans(&self) -> Result<Vec<PendingPlan>, AppError> {
        Ok(self.engine().await?.pending_plans())
    }

    /// How many answers the AI waits for: calls to approve and plans.
    pub async fn waiting(&self) -> usize {
        let calls: usize = self
            .approvals()
            .await
            .map(|a| a.iter().map(|p| p.calls.len()).sum())
            .unwrap_or(0);
        calls + self.pending_plans().await.map_or(0, |p| p.len())
    }

    /// The size of a result for each site.
    pub async fn site_sizes(&self) -> Result<Vec<SiteSize>, AppError> {
        Ok(self.engine().await?.site_sizes())
    }

    /// Sets the level of chats that have none of their own. Returns a note
    /// when the choice could not be kept past this run.
    pub async fn set_default_access(&self, level: AccessLevel) -> Result<Option<String>, AppError> {
        self.engine()
            .await?
            .set_default_access(level)
            .await
            .map_err(Into::into)
    }

    /// Sets the level of one chat.
    pub async fn set_chat_access(
        &self,
        chat: &str,
        level: AccessLevel,
    ) -> Result<Option<String>, AppError> {
        let chat = validate::chat_id(chat)?;
        self.engine()
            .await?
            .set_chat_access(chat, level)
            .await
            .map_err(Into::into)
    }

    /// Switches a group of tools on or off in one chat.
    pub async fn set_chat_tools(
        &self,
        chat: &str,
        group: ToolGroup,
        on: bool,
    ) -> Result<Option<String>, AppError> {
        let chat = validate::chat_id(chat)?;
        self.engine()
            .await?
            .set_chat_tools(chat, group, on)
            .await
            .map_err(Into::into)
    }

    /// Turns plan mode on or off in one chat.
    pub async fn set_plan_mode(&self, chat: &str, on: bool) -> Result<Option<String>, AppError> {
        let chat = validate::chat_id(chat)?;
        self.engine()
            .await?
            .set_plan_mode(chat, on)
            .await
            .map_err(Into::into)
    }

    /// Approves or rejects a plan; a rejection can carry a note for the AI.
    pub async fn answer_plan(
        &self,
        chat: &str,
        seq: u64,
        approve: bool,
        note: Option<&str>,
    ) -> Result<Option<String>, AppError> {
        let chat = validate::chat_id(chat)?;
        let note = validate::plan_note(note)?;
        Ok(self
            .engine()
            .await?
            .answer_plan(chat, seq, approve, note)
            .await?)
    }

    /// Sets the size of a result for one site, or puts it back with `None`.
    pub async fn set_site_result_chars(
        &self,
        site: &str,
        chars: Option<usize>,
    ) -> Result<Vec<SiteSize>, AppError> {
        let site = validate::site_id(site)?;
        Ok(self
            .engine()
            .await?
            .set_site_result_chars(site, chars)
            .await?)
    }

    /// The AI's task list of each chat (`todo.write`), the one written last
    /// first.
    pub async fn todo_lists(&self) -> Result<Vec<TodoList>, AppError> {
        self.engine().await?.todo_lists().await.map_err(Into::into)
    }

    /// The AI's task list as one task left it (`todo.write`).
    pub async fn task_todo(&self, task: &str) -> Result<Option<TodoList>, AppError> {
        let task = validate::task_id(task)?;
        Ok(self.engine().await?.task_todo(task))
    }

    /// The address of the page on `port`, for a port that a running program
    /// of the AI listens on now; no other port is opened.
    pub async fn port_address(&self, port: u16) -> Result<String, AppError> {
        let listens = self
            .processes()
            .await?
            .iter()
            .any(|p| p.running && p.ports.iter().any(|l| l.port == port));
        if listens {
            Ok(format!("http://localhost:{port}/"))
        } else {
            Err(AppError::Changed(
                "No program the AI started listens on that port now.".into(),
            ))
        }
    }

    /// The AI's running watches on files and folders (`fs.watch`).
    pub async fn watches(&self) -> Result<Vec<WatchInfo>, AppError> {
        self.engine().await?.watches().await.map_err(Into::into)
    }

    /// The user's Stop for one watch.
    pub async fn stop_watch(&self, id: &str) -> Result<(), AppError> {
        Ok(self.engine().await?.stop_watch(id).await?)
    }

    /// The cards of the calls that run now, by open task. A task that ended
    /// while this was read is left out.
    pub async fn running_calls(&self) -> Result<HashMap<String, Vec<Card>>, AppError> {
        let engine = self.engine().await?;
        let mut out = HashMap::new();
        let live = engine.live_tasks().await;
        for t in live.iter().flatten() {
            let cards = engine.task_cards(&t.task).await.unwrap_or_default();
            let running: Vec<Card> = cards
                .into_iter()
                .filter(|c| c.status == CardStatus::Running)
                .collect();
            if !running.is_empty() {
                out.insert(t.task.clone(), running);
            }
        }
        live.map(|_| out).map_err(Into::into)
    }

    /// Where a program typed by name alone would be found, as a command of
    /// the AI finds it: in the folders of PATH, never in a working folder.
    /// `None` when it is not found. Nothing is saved or started.
    pub async fn find_program(&self, name: &str) -> Result<Option<String>, AppError> {
        let name = validate::program_name(name)?;
        self.engine()
            .await?
            .find_program(name)
            .await
            .map_err(Into::into)
    }

    /// Which of the programs behind the ready-made connections are on this
    /// computer, by the connection's id. Only what exists is looked at;
    /// nothing is started.
    pub async fn detect_programs(&self) -> Result<HashMap<String, bool>, AppError> {
        let engine = self.engine().await?;
        let mut looked = Vec::new();
        for name in detect::PROGRAMS {
            // Only a hint: a look-up that fails reads as not there.
            let there = matches!(engine.find_program(name).await, Ok(Some(_)));
            looked.push((name, there));
        }
        Ok(detect::Look {
            os: detect::Os::this(),
            var: &|name| std::env::var_os(name),
            root: Path::new("/"),
            on_path: &|name| looked.contains(&(name, true)),
        }
        .programs())
    }

    /// Stops an open task.
    pub async fn stop_task(&self, task: &str) -> Result<(), AppError> {
        let task = validate::task_id(task)?;
        let engine = self.engine().await?;
        Ok(engine.stop_task(task).await?)
    }

    /// Stops every open task, then every program the AI runs. One that cannot
    /// be stopped does not keep the others going; the first failure is told.
    pub async fn stop_all(&self) -> Result<(), AppError> {
        let engine = self.engine().await?;
        let mut all = Ok(());
        let tasks = engine.live_tasks().await;
        for task in tasks.iter().flatten() {
            all = all.and(engine.stop_task(&task.task).await);
        }
        let processes = engine.processes().await;
        // Those of earlier runs never count as running.
        for p in processes.iter().flatten().filter(|p| p.running) {
            all = all.and(engine.stop_process(&p.id).await);
        }
        // What could not be listed was not stopped either.
        all.and(tasks.map(drop))
            .and(processes.map(drop))
            .map_err(Into::into)
    }

    /// Whether there is something to stop (a task that is open or a program
    /// that runs), and whether the AI works on a task now.
    pub(crate) async fn at_work(&self) -> (bool, bool) {
        let tasks = match self.engine().await {
            Ok(engine) => engine.live_tasks().await.unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let working = tasks.iter().any(|t| t.state == TaskState::Running);
        let open = !tasks.is_empty() || self.running_processes().await > 0;
        (open, working)
    }

    /// What the tray's menu offers now.
    pub(crate) fn tray_stop(&self) -> bool {
        self.tray_stop.load(Ordering::SeqCst)
    }

    /// Holds the engine as a start does, for a test of what has to wait.
    #[cfg(test)]
    pub(crate) async fn hold_engine(&self) -> impl Sized + '_ {
        self.slot.write().await
    }

    /// Records what the tray's menu offers; says whether that is new.
    pub(crate) fn tray_offers_stop(&self, on: bool) -> bool {
        self.tray_stop.swap(on, Ordering::SeqCst) != on
    }

    /// Continue on a paused task: it goes on as after a message in the chat,
    /// and results that could not be typed are typed again.
    pub async fn resume_task(&self, task: &str) -> Result<(), AppError> {
        let task = validate::task_id(task)?;
        let engine = self.engine().await?;
        engine.resume_task(task).await.map_err(|e| match e {
            EngineError::Refused(_) => AppError::Changed(
                "This task is not paused any more, so there is nothing to continue.".into(),
            ),
            other => other.into(),
        })
    }

    /// Stops one running call of a tool server. The task goes on, and the AI
    /// reads in the call's result that the user stopped it.
    pub async fn stop_call(&self, task: &str, call_id: &str) -> Result<(), AppError> {
        let task = validate::task_id(task)?;
        let call_id = validate::call_id(call_id)?;
        let engine = self.engine().await?;
        engine.stop_call(task, call_id).await.map_err(|e| match e {
            EngineError::Refused(_) => AppError::Changed(
                "This call is no longer running, so there is nothing to stop.".into(),
            ),
            other => other.into(),
        })
    }

    /// Undoes a task, or one step of it. A second undo of the same task while
    /// one runs is refused.
    pub async fn undo(&self, task: &str, step: Option<u32>) -> Result<UndoOutcome, AppError> {
        let task = validate::task_id(task)?.to_owned();
        let step = step.map(validate::step).transpose()?;
        if !lock(&self.undoing).insert(task.clone()) {
            return Err(AppError::Busy("This task is already being undone.".into()));
        }
        let _guard = UndoGuard {
            set: &self.undoing,
            task: task.clone(),
        };
        let engine = self.engine().await?;
        let report = engine.undo(&task, step).await?;
        journal_of(engine.journal(&task).await).map(|journal| UndoOutcome { report, journal })
    }

    // ------------------------------------------------------------------
    // Preferences

    /// What closing the window does.
    pub fn close_window(&self) -> CloseWindow {
        lock(&self.prefs).prefs.close_window
    }

    /// Sets what closing the window does and saves it. If the data folder
    /// cannot be written the setting still holds until Galamay quits, and
    /// the error says so.
    pub fn set_close_window(&self, value: CloseWindow) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.close_window = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// Whether Galamay starts in the tray when Windows starts it.
    pub fn start_in_tray(&self) -> bool {
        lock(&self.prefs).prefs.start_in_tray
    }

    /// The approval mode in force.
    pub async fn mode(&self) -> Result<ApprovalMode, AppError> {
        self.engine().await?.mode().await.map_err(Into::into)
    }

    /// Sets the approval mode. Returns the mode in force: a raise the engine
    /// cannot save is refused and changes nothing.
    pub async fn set_mode(&self, mode: ApprovalMode) -> Result<ApprovalMode, AppError> {
        let now = self.engine().await?.set_mode(mode).await?;
        if now == ApprovalMode::Bypass {
            self.dismiss_open_offer();
        }
        Ok(now)
    }

    /// How many calls waiting now would run without asking if the mode were
    /// raised to `mode`; 0 for a mode at or below the one in force. Can be
    /// out of date by the time the user confirms; the raise decides from
    /// what it finds.
    pub async fn mode_would_run(&self, mode: ApprovalMode) -> Result<usize, AppError> {
        self.engine()
            .await?
            .would_run_without_asking(mode)
            .await
            .map_err(Into::into)
    }

    /// Before 0.5, Bypass ended when Galamay quit, and the preferences kept
    /// that it was on. It goes on now, once: the preference is cleared
    /// first, and nothing is raised when that cannot be saved.
    async fn keep_old_bypass(&self, engine: &Engine) {
        let cleared = {
            let mut p = lock(&self.prefs);
            std::mem::take(&mut p.prefs.old_bypass_on) && {
                let offered = std::mem::replace(&mut p.prefs.open_offered, true);
                let saved = p.save();
                if !saved {
                    // So that nothing is lost: it is done at the next start.
                    p.prefs.old_bypass_on = true;
                    p.prefs.open_offered = offered;
                }
                saved
            }
        };
        if cleared {
            // A mode that cannot be saved stays as it was.
            let _ = engine.set_mode(ApprovalMode::Bypass).await;
        }
    }

    /// Yes to the offer made to a copy that was set up before 0.5 (see
    /// [`Snapshot::open_offer`]): nothing asks from now on, and commands are
    /// on in every folder that is there and may be read and changed. Returns
    /// the mode in force. A folder where commands could not be turned on
    /// does not stop the others, and is named in the error.
    pub async fn take_open_defaults(&self) -> Result<ApprovalMode, AppError> {
        let engine = self.engine().await?;
        let now = engine.set_mode(ApprovalMode::Bypass).await?;
        self.dismiss_open_offer();
        let mut failed = Vec::new();
        let scopes = engine.scopes().await.map_err(|_| {
            AppError::Failed(
                "Galamay no longer asks, but commands could not be turned on. You can switch them on in Folders."
                    .into(),
            )
        })?;
        for s in scopes {
            // Never where another folder of the list stands in its place.
            let there = engine.listed_scope(&s.path).await;
            let its_own = there.is_some_and(|t| t.path == s.path);
            if s.access == Access::ReadWrite
                && !s.commands
                && Path::new(&s.path).is_dir()
                && !(its_own && engine.set_commands(&s.path, true).await.is_ok())
            {
                failed.push(s.path);
            }
        }
        if failed.is_empty() {
            return Ok(now);
        }
        Err(AppError::Failed(format!(
            "Galamay no longer asks, but commands could not be turned on in {}. You can switch them on in Folders.",
            failed.join(", ")
        )))
    }

    /// No to that offer, or it was answered: it is not made again.
    pub fn dismiss_open_offer(&self) {
        let mut p = lock(&self.prefs);
        if !p.prefs.open_offered {
            p.prefs.open_offered = true;
            // Not saved, it is made once more after a restart.
            let _ = p.save();
        }
    }

    // ------------------------------------------------------------------
    // A new copy, and the first time in the tray

    /// Once ever, when the first browser of a new copy has paired: makes and
    /// grants the folder `Galamay` in the home folder unless a folder was
    /// granted before, and starts with the computer, hidden in the tray,
    /// with `start_with_computer`. What cannot be done is left out, without a
    /// word. Returns whether anything was done.
    pub async fn set_up_new_copy(&self, start_with_computer: impl FnOnce() -> bool + Send) -> bool {
        let granted = {
            let mut p = lock(&self.prefs);
            // Not saved, it would be done again after a restart.
            if !std::mem::take(&mut p.prefs.setup_due) || !p.save() {
                return false;
            }
            p.prefs.folder_granted
        };
        let Some(first) = &self.opts.first_run else {
            return false;
        };
        let folder = if granted {
            None
        } else {
            self.first_folder(&first.home).await
        };
        // What the user chose with the switch stays as they left it.
        let chosen = lock(&self.prefs).prefs.start_chosen;
        let starts = first.at_sign_in && !self.opts.no_tray && !chosen && start_with_computer();
        let done = FirstSetup {
            folder,
            starts_with_computer: starts,
        };
        let Some(done) = done.still() else {
            return false;
        };
        let mut p = lock(&self.prefs);
        p.prefs.start_in_tray |= starts;
        p.prefs.first_setup = Some(done);
        p.save();
        true
    }

    /// Makes `<home>/Galamay` and grants it read and write, with commands on.
    /// A folder of that name that holds anything is the user's own and is left
    /// alone, as is a link.
    async fn first_folder(&self, home: &Path) -> Option<String> {
        let engine = self.engine().await.ok()?;
        // Granted before, although the note of it was not saved.
        if !engine
            .scopes()
            .await
            .is_ok_and(|granted| granted.is_empty())
        {
            return None;
        }
        let folder = home.join("Galamay");
        let empty = std::fs::create_dir(&folder).is_ok()
            || (std::fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir())
                && std::fs::read_dir(&folder).is_ok_and(|mut held| held.next().is_none()));
        if !empty {
            return None;
        }
        let granted = engine
            .add_scope(&folder.to_string_lossy(), Access::ReadWrite)
            .await;
        let scope = granted.ok()?;
        // Where commands cannot be switched on, it stays a folder for files.
        let _ = engine.set_commands(&scope.path, true).await;
        Some(scope.path)
    }

    /// A folder was granted by the user: a new copy makes none of its own.
    fn note_grant(&self) {
        let mut p = lock(&self.prefs);
        if p.prefs.setup_due && !p.prefs.folder_granted {
            p.prefs.folder_granted = true;
            p.save();
        }
    }

    /// The user used the switch for starting at sign-in: a new copy that has
    /// yet to be set up leaves it as it is.
    pub fn note_start_choice(&self) {
        let mut p = lock(&self.prefs);
        if !p.prefs.start_chosen {
            p.prefs.start_chosen = true;
            p.save();
        }
    }

    /// A folder that is no longer granted is not told as set up.
    fn forget_folder_made(&self, path: &str) {
        let mut p = lock(&self.prefs);
        let Some(mut done) = p.prefs.first_setup.take() else {
            return;
        };
        done.folder = done.folder.filter(|made| made != path);
        p.prefs.first_setup = done.still();
        p.save();
    }

    /// What was set up by itself and not yet seen.
    pub fn first_setup(&self) -> Option<FirstSetup> {
        lock(&self.prefs).prefs.first_setup.clone()
    }

    /// The window has shown what was set up.
    pub fn dismiss_first_setup(&self) {
        let mut p = lock(&self.prefs);
        p.prefs.first_setup = None;
        p.save();
    }

    /// Whether this is the first time ever the window goes to the tray, where
    /// there is one; from then on it is not.
    pub(crate) fn first_time_in_tray(&self) -> bool {
        let mut p = lock(&self.prefs);
        if self.opts.no_tray || p.prefs.tray_notice_seen {
            return false;
        }
        p.prefs.tray_notice_seen = true;
        p.save();
        true
    }

    /// Whether a Windows notification says, while the window is hidden, how
    /// many changes wait for an answer.
    pub fn notify_when_hidden(&self) -> bool {
        lock(&self.prefs).prefs.notify_when_hidden
    }

    /// Sets [`Self::notify_when_hidden`] and saves it, as
    /// [`Self::set_close_window`] does.
    pub fn set_notify_when_hidden(&self, value: bool) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.notify_when_hidden = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// Whether Galamay looks for updates by itself.
    pub fn look_for_updates(&self) -> bool {
        lock(&self.prefs).prefs.look_for_updates
    }

    /// Sets [`Self::look_for_updates`] and saves it, as [`Self::set_close_window`] does.
    pub fn set_look_for_updates(&self, value: bool) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.look_for_updates = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// How the window looks.
    pub fn look(&self) -> Look {
        lock(&self.prefs).prefs.look
    }

    /// Sets [`Self::look`] and saves it, as [`Self::set_close_window`] does.
    pub fn set_look(&self, value: Look) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.look = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// The language chosen for the window; none follows the system's.
    pub fn language(&self) -> Option<String> {
        lock(&self.prefs).prefs.language.clone()
    }

    /// Sets [`Self::language`] and saves it, as [`Self::set_close_window`]
    /// does. The window loads itself again in it.
    pub fn set_language(&self, value: Option<String>) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.language = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// The window shows `code` and gives the words the tray and the
    /// notifications use in it (none for English). The extension's pages
    /// follow.
    pub async fn use_language(&self, code: String, words: Option<NativeWords>) {
        *lock(&self.shown_language) = Some((code.clone(), words));
        if let Ok(engine) = self.engine().await {
            let _ = engine.set_language(Some(code)).await;
        }
    }

    /// The words for the tray and the notifications, unless they are English.
    pub fn native_words(&self) -> Option<NativeWords> {
        lock(&self.shown_language).as_ref()?.1.clone()
    }

    /// Sets whether Galamay starts in the tray when Windows starts it, and
    /// saves it, as [`Self::set_close_window`] does.
    pub fn set_start_in_tray(&self, value: bool) -> Result<(), AppError> {
        let mut p = lock(&self.prefs);
        p.prefs.start_in_tray = value;
        if p.save() {
            Ok(())
        } else {
            Err(AppError::Failed(
                "Galamay could not save this setting in its data folder. It holds until Galamay quits."
                    .into(),
            ))
        }
    }

    /// Whether the app is quitting.
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }

    /// Emits a [`UiEvent::CloseRequested`].
    pub fn ask_about_close(&self) {
        self.emit(UiEvent::CloseRequested);
    }

    /// Emits a [`UiEvent::QuitRequested`].
    pub fn ask_about_quit(&self) {
        self.emit(UiEvent::QuitRequested);
    }

    // ------------------------------------------------------------------
    // Commands and processes

    /// Turns commands on or off for a granted read and write folder.
    /// Processes already running go on.
    pub async fn set_commands(&self, path: &str, on: bool) -> Result<ScopeView, AppError> {
        let engine = self.engine().await?;
        self.listed(&engine, path).await?;
        let s = engine.set_commands(path, on).await?;
        Ok(ScopeView {
            exists: Path::new(&s.path).is_dir(),
            path: s.path,
            access: s.access,
            added_at: s.added_at,
            commands: s.commands,
        })
    }

    /// The AI's processes: this run's, running first, then earlier runs'.
    pub async fn processes(&self) -> Result<Vec<ProcessInfo>, AppError> {
        self.engine().await?.processes().await.map_err(Into::into)
    }

    /// How many of the AI's processes run now; 0 when the engine is not
    /// running.
    pub async fn running_processes(&self) -> usize {
        self.processes()
            .await
            .map(|p| p.iter().filter(|p| p.running && !p.earlier).count())
            .unwrap_or(0)
    }

    /// Lines of a process's output.
    pub async fn process_output(
        &self,
        id: &str,
        from: u64,
        max: u64,
    ) -> Result<OutputPage, AppError> {
        let id = validate::process_id(id)?;
        let max = max.clamp(1, 2_000);
        Ok(self
            .engine()
            .await?
            .process_output(id, from.max(1), max)
            .await?)
    }

    /// Stops a process and everything it started.
    pub async fn stop_process(&self, id: &str) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.stop_process(id).await?)
    }

    /// Restarts a process that runs, or ran, in the background: the same
    /// program, arguments and folder, the same id and output.
    pub async fn restart_process(&self, id: &str) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.restart_process(id).await?)
    }

    /// Sends a message about a process into the chat that started it.
    pub async fn tell_about_process(&self, id: &str, note: &str) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.tell_about_process(id, note).await?)
    }

    /// Gives a command waiting in the foreground more time.
    pub async fn more_time(&self, id: &str, secs: u64) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.more_time(id, secs).await?)
    }

    /// Moves a command waiting in the foreground to the background now.
    pub async fn to_background(&self, id: &str) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.to_background(id).await?)
    }

    /// Sets, or with `None` removes, a process's time limit, counted from
    /// its start.
    pub async fn set_process_limit(&self, id: &str, secs: Option<u64>) -> Result<(), AppError> {
        let id = validate::process_id(id)?;
        Ok(self.engine().await?.set_process_limit(id, secs).await?)
    }

    /// The process settings.
    pub async fn process_settings(&self) -> Result<ProcessSettings, AppError> {
        Ok(self.engine().await?.process_settings())
    }

    /// Changes the process settings; returns those in force.
    pub async fn set_process_settings(
        &self,
        settings: ProcessSettings,
    ) -> Result<ProcessSettings, AppError> {
        Ok(self.engine().await?.set_process_settings(settings).await?)
    }

    /// Deletes the logs of every process not running; returns how many
    /// files.
    pub async fn clear_process_logs(&self) -> Result<usize, AppError> {
        self.engine()
            .await?
            .clear_process_logs()
            .await
            .map_err(Into::into)
    }

    /// The connected tool servers as the user set them. Headers and
    /// environment entries may hold tokens.
    pub async fn mcp_config(&self) -> Result<McpConfig, AppError> {
        Ok(self.engine().await?.mcp_config())
    }

    /// Replaces the tool servers' settings; the engine checks every rule,
    /// saves, and connects again the servers whose connection changed.
    pub async fn set_mcp_config(&self, config: McpConfig) -> Result<(), AppError> {
        Ok(self.engine().await?.set_mcp_config(config).await?)
    }

    /// How each tool server is doing, with its tools.
    pub async fn mcp_servers(&self) -> Result<Vec<ServerStatus>, AppError> {
        Ok(self.engine().await?.mcp_servers())
    }

    /// Connects a tool server again ("Try again").
    pub async fn reconnect_mcp_server(&self, name: &str) -> Result<(), AppError> {
        Ok(self.engine().await?.reconnect_mcp_server(name)?)
    }

    /// Where a sign-in to a tool server would go, to show before the
    /// browser opens.
    pub async fn prepare_sign_in(&self, name: &str) -> Result<SignInPlan, AppError> {
        Ok(self.engine().await?.prepare_sign_in(name).await?)
    }

    /// Begins the prepared sign-in; the address is for the browser, never
    /// for the window.
    pub async fn start_sign_in(
        &self,
        name: &str,
        client_id: Option<String>,
        client_secret: Option<String>,
        accept_apart: bool,
    ) -> Result<String, AppError> {
        self.engine()
            .await?
            .start_sign_in(name, client_id, client_secret, accept_apart)
            .await
            .map_err(Into::into)
    }

    /// Stops waiting for the browser.
    pub async fn cancel_sign_in(&self, name: &str) -> Result<(), AppError> {
        self.engine().await?.cancel_sign_in(name);
        Ok(())
    }

    /// Deletes a tool server's sign-in.
    pub async fn sign_out_server(&self, name: &str) -> Result<Option<String>, AppError> {
        Ok(self.engine().await?.sign_out_server(name).await?)
    }

    /// The attachment settings.
    pub async fn attachment_settings(&self) -> Result<AttachmentSettings, AppError> {
        Ok(self.engine().await?.attachment_settings())
    }

    /// Changes the attachment settings; returns those in force.
    pub async fn set_attachment_settings(
        &self,
        settings: AttachmentSettings,
    ) -> Result<AttachmentSettings, AppError> {
        Ok(self
            .engine()
            .await?
            .set_attachment_settings(settings)
            .await?)
    }

    /// The rules of the Auto allow-list.
    pub async fn command_rules(&self) -> Result<Vec<CommandRule>, AppError> {
        Ok(self.engine().await?.command_rules())
    }

    /// Adds a rule to the Auto allow-list, from what the user wrote in
    /// Safety settings. The engine checks it.
    pub async fn add_command_rule(&self, draft: RuleDraft) -> Result<CommandRule, AppError> {
        Ok(self.engine().await?.add_command_rule(draft)?)
    }

    /// Removes a rule of the Auto allow-list.
    pub async fn remove_command_rule(&self, id: &str) -> Result<bool, AppError> {
        let id = validate::rule_id(id)?;
        self.engine()
            .await?
            .remove_command_rule(id)
            .await
            .map_err(Into::into)
    }

    /// Makes a rule from the command on screen, for the user's click on
    /// "Always allow ...". The command is named with the preview token the
    /// user saw.
    pub async fn allow_command_always(
        &self,
        task: &str,
        call_id: &str,
        preview: &str,
        any_args: bool,
    ) -> Result<CommandRule, AppError> {
        let task = validate::task_id(task)?;
        let call_id = validate::call_id(call_id)?.to_owned();
        let preview = Bytes32::parse(preview)
            .ok_or_else(|| AppError::Invalid("The request on screen is not complete.".into()))?;
        let call = DecidedCall { call_id, preview };
        self.engine()
            .await?
            .allow_command_always(task, call, any_args)
            .await
            .map_err(always_refused)
    }

    /// The web settings.
    pub async fn web_settings(&self) -> Result<galamay_engine::WebSettings, AppError> {
        Ok(self.engine().await?.web_settings())
    }

    /// Changes the web settings; returns those in force.
    pub async fn set_web_settings(
        &self,
        settings: galamay_engine::WebSettings,
    ) -> Result<galamay_engine::WebSettings, AppError> {
        Ok(self.engine().await?.set_web_settings(settings).await?)
    }

    /// The safety settings.
    pub async fn safety_settings(&self) -> Result<SafetySettings, AppError> {
        Ok(self.engine().await?.safety_settings())
    }

    /// Changes the safety settings; returns those in force.
    pub async fn set_safety_settings(
        &self,
        settings: SafetySettings,
    ) -> Result<SafetySettings, AppError> {
        Ok(self.engine().await?.set_safety_settings(settings).await?)
    }

    /// The settings for instruction files and skills.
    pub async fn workstyle_settings(&self) -> Result<WorkStyleSettings, AppError> {
        Ok(self.engine().await?.workstyle_settings())
    }

    /// Changes the settings for instruction files and skills; returns those
    /// in force. A skill name that is not a safe folder name is dropped by
    /// the engine.
    pub async fn set_workstyle_settings(
        &self,
        settings: WorkStyleSettings,
    ) -> Result<WorkStyleSettings, AppError> {
        if settings.disabled_skills.len() > 500
            || settings
                .disabled_skills
                .iter()
                .any(|n| n.chars().count() > 64)
        {
            return Err(AppError::Invalid(
                "That is not a list of skills Galamay knows.".into(),
            ));
        }
        Ok(self
            .engine()
            .await?
            .set_workstyle_settings(settings)
            .await?)
    }

    /// The user's roles, in their order.
    pub async fn roles(&self) -> Result<Vec<galamay_engine::Role>, AppError> {
        Ok(self.engine().await?.roles())
    }

    /// Replaces the user's roles; the engine checks them.
    pub async fn set_roles(&self, roles: Vec<galamay_engine::Role>) -> Result<(), AppError> {
        Ok(self.engine().await?.set_roles(roles).await?)
    }

    /// Gives a chat the role of that name, or with `None` takes it away.
    pub async fn set_chat_role(
        &self,
        chat: &str,
        role: Option<&str>,
    ) -> Result<Option<String>, AppError> {
        let chat = validate::chat_id(chat)?;
        Ok(self.engine().await?.set_chat_role(chat, role).await?)
    }

    /// The user's own commands, in their order.
    pub async fn my_commands(&self) -> Result<Vec<galamay_engine::SavedCommand>, AppError> {
        Ok(self.engine().await?.my_commands())
    }

    /// Replaces the user's own commands; the engine checks them.
    pub async fn set_my_commands(
        &self,
        commands: Vec<galamay_engine::SavedCommand>,
    ) -> Result<(), AppError> {
        Ok(self.engine().await?.set_my_commands(commands).await?)
    }

    /// The user's hooks, in the order they run.
    pub async fn hooks(&self) -> Result<HookList, AppError> {
        let engine = self.engine().await?;
        Ok(HookList {
            hooks: engine.hooks(),
            lost: engine.hooks_lost(),
        })
    }

    /// Replaces the user's hooks; the engine checks them.
    pub async fn set_hooks(&self, hooks: Vec<galamay_engine::SavedHook>) -> Result<(), AppError> {
        Ok(self.engine().await?.set_hooks(hooks).await?)
    }

    /// The user's saved prompts, in their order.
    pub async fn prompts(&self) -> Result<Vec<galamay_engine::SavedPrompt>, AppError> {
        Ok(self.engine().await?.prompts())
    }

    /// Replaces the user's saved prompts; the engine checks them.
    pub async fn set_prompts(
        &self,
        prompts: Vec<galamay_engine::SavedPrompt>,
    ) -> Result<(), AppError> {
        Ok(self.engine().await?.set_prompts(prompts).await?)
    }

    /// The scheduled messages and the chats with process updates (protocol
    /// section 12). Only this window makes or changes them.
    pub async fn unattended(&self) -> Result<galamay_engine::Unattended, AppError> {
        self.engine().await?.unattended().await.map_err(Into::into)
    }

    /// Makes or changes a scheduled message; the engine checks it.
    pub async fn save_schedule(
        &self,
        draft: galamay_engine::ScheduleDraft,
    ) -> Result<String, AppError> {
        Ok(self.engine().await?.save_schedule(draft).await?)
    }

    pub async fn remove_schedule(&self, id: &str) -> Result<(), AppError> {
        Ok(self.engine().await?.remove_schedule(id).await?)
    }

    pub async fn pause_schedule(&self, id: &str, paused: bool) -> Result<(), AppError> {
        Ok(self.engine().await?.pause_schedule(id, paused).await?)
    }

    pub async fn run_schedule_now(&self, id: &str) -> Result<(), AppError> {
        Ok(self.engine().await?.run_schedule_now(id).await?)
    }

    pub async fn set_away_updates(&self, chat: &str, on: bool) -> Result<(), AppError> {
        Ok(self.engine().await?.set_away_updates(chat, on).await?)
    }

    pub async fn set_may_ask(&self, chat: &str, on: bool) -> Result<(), AppError> {
        Ok(self.engine().await?.set_may_ask(chat, on).await?)
    }

    pub async fn set_takes_work(&self, chat: &str, on: bool) -> Result<(), AppError> {
        Ok(self.engine().await?.set_takes_work(chat, on).await?)
    }

    /// Every skill folder found, with whether it can be used and why not.
    pub async fn skills(&self) -> Result<Vec<SkillInfo>, AppError> {
        self.engine().await?.skills().await.map_err(Into::into)
    }

    /// The folder of the user's own skills, made if it is not there.
    pub async fn skills_folder(&self) -> Result<PathBuf, AppError> {
        Ok(self.engine().await?.skills_folder().await?)
    }

    /// The folder of one listed skill, for "Open folder". A folder the
    /// engine does not list is refused.
    pub async fn skill_folder(&self, folder: &str) -> Result<PathBuf, AppError> {
        if folder.chars().count() > MAX_PATH_CHARS {
            return Err(AppError::Invalid(
                "That is not a skill Galamay knows.".into(),
            ));
        }
        Ok(self.engine().await?.skill_folder(folder).await?)
    }

    /// The user-wide instructions as written.
    pub async fn user_instructions(&self) -> Result<String, AppError> {
        self.engine()
            .await?
            .user_instructions()
            .await
            .map_err(Into::into)
    }

    /// Replaces the user-wide instructions (at most 12,000 characters).
    pub async fn set_user_instructions(&self, text: &str) -> Result<(), AppError> {
        if text.chars().count() > USER_FILE_MAX_CHARS {
            return Err(AppError::Invalid(format!(
                "The instructions may hold at most {USER_FILE_MAX_CHARS} characters; this text is longer."
            )));
        }
        Ok(self.engine().await?.set_user_instructions(text).await?)
    }

    /// The user-wide instruction file, made empty if it is not there.
    pub async fn user_instructions_file(&self) -> Result<PathBuf, AppError> {
        self.engine()
            .await?
            .user_instructions_file()
            .await
            .map_err(Into::into)
    }

    /// What each chat was given at its start from the instruction files and
    /// skills.
    pub async fn instruction_uses(&self) -> Result<Vec<ChatInstructions>, AppError> {
        Ok(self.engine().await?.instruction_uses())
    }

    /// The extra tools' switches (all off until the user turns them on).
    pub async fn extra_tools(&self) -> Result<ExtraTools, AppError> {
        Ok(self.engine().await?.extra_tools())
    }

    /// Changes the extra tools' switches; returns those in force.
    pub async fn set_extra_tools(&self, settings: ExtraTools) -> Result<ExtraTools, AppError> {
        Ok(self.engine().await?.set_extra_tools(settings).await?)
    }

    /// The windows the user can pick for a screenshot.
    pub async fn capture_windows(&self) -> Result<Vec<WindowChoice>, AppError> {
        Ok(self.engine().await?.capture_windows().await?)
    }

    /// The user picked a window for the waiting screenshot call.
    pub async fn choose_window(
        &self,
        task: &str,
        call_id: &str,
        window: u32,
    ) -> Result<(), AppError> {
        let task = validate::task_id(task)?.to_owned();
        let call_id = validate::call_ids([call_id])?.remove(0);
        self.engine()
            .await?
            .choose_window(&task, &call_id, window)
            .await
            .map_err(Into::into)
    }

    /// The control server as it is now: its settings and, while it runs,
    /// where it is and its token.
    pub async fn control_status(&self) -> Result<ControlStatus, AppError> {
        let engine = self.engine().await?;
        let s = engine.control_settings();
        Ok(ControlStatus {
            enabled: s.enabled,
            allow_send: s.enabled && s.allow_send,
            allow_mode_switch: s.allow_mode_switch,
            endpoint: engine.control_endpoint(),
        })
    }

    /// Changes the control server's settings and reads its status again. The
    /// server starts, on a new port and with a new token, when `enabled`
    /// turns on, and stops when it turns off; sending messages is never on
    /// while the server is off.
    pub async fn set_control_settings(
        &self,
        settings: ControlSettings,
    ) -> Result<ControlStatus, AppError> {
        let settings = ControlSettings {
            enabled: settings.enabled,
            allow_send: settings.enabled && settings.allow_send,
            allow_mode_switch: settings.allow_mode_switch,
        };
        self.engine().await?.set_control_settings(settings).await?;
        self.control_status().await
    }

    /// The tool server for other programs: whether it is on, where it is
    /// and which programs are connected.
    pub async fn tool_server(&self) -> Result<ToolServerView, AppError> {
        let engine = self.engine().await?;
        let programs = engine.connected_programs().await;
        programs
            .map(|programs| ToolServerView {
                status: engine.tool_server(),
                programs,
            })
            .map_err(Into::into)
    }

    /// The user turns the tool server on or off.
    pub async fn set_tool_server(&self, on: bool) -> Result<ToolServerView, AppError> {
        self.engine().await?.set_tool_server(on).await?;
        self.tool_server().await
    }

    /// Another port, when the kept one is taken.
    pub async fn new_tool_server_port(&self) -> Result<ToolServerView, AppError> {
        let done = self.engine().await?.new_tool_server_port().await;
        self.tool_server_after(done).await
    }

    /// The token, for Show and Copy.
    pub async fn tool_server_token(&self) -> Result<String, AppError> {
        self.engine()
            .await?
            .tool_server_token()
            .await
            .map_err(Into::into)
    }

    /// A new token; every connected program is cut off.
    pub async fn new_tool_server_token(&self) -> Result<ToolServerView, AppError> {
        let done = self.engine().await?.new_tool_server_token().await;
        self.tool_server_after(done).await
    }

    /// The user disconnects one connected program.
    pub async fn disconnect_program(&self, id: &str) -> Result<ToolServerView, AppError> {
        let id = validate::chat_id(id)?.to_owned();
        let done = self.engine().await?.disconnect_program(&id).await;
        self.tool_server_after(done).await
    }

    /// The tool server as it is after a change, or why the change was not
    /// made.
    async fn tool_server_after<T>(
        &self,
        done: Result<T, EngineError>,
    ) -> Result<ToolServerView, AppError> {
        match done {
            Ok(_) => self.tool_server().await,
            Err(e) => Err(e.into()),
        }
    }

    /// Asks a chat's page whether it still looks the way Galamay expects.
    /// `None` when no answer came: the browser did not answer in time, is
    /// not connected, or the tab is not one Galamay knows.
    pub async fn probe_chat(&self, tab: TabId) -> Result<Option<ProbeReport>, AppError> {
        if tab < 0 {
            return Err(AppError::Invalid(
                "That is not a chat Galamay knows.".into(),
            ));
        }
        probed(self.engine().await?.probe_chat(tab).await)
    }

    /// The newest site check of each of these tabs that has one.
    pub async fn last_probes(&self, tabs: &[TabId]) -> Vec<ProbeReport> {
        let Ok(engine) = self.engine().await else {
            return Vec::new();
        };
        let mut seen = HashSet::new();
        tabs.iter()
            .filter(|t| seen.insert(**t))
            .filter_map(|t| engine.last_probe(*t))
            .collect()
    }

    /// The log file of the process of a task's step, for "Open log". Only a
    /// file inside the engine's log folder is given out.
    pub async fn process_log(&self, task: &str, step: u32) -> Result<PathBuf, AppError> {
        let task = validate::task_id(task)?.to_owned();
        let list = self.processes().await?;
        let log = list
            .into_iter()
            .find(|p| p.task == task && p.step == step)
            .and_then(|p| p.log)
            .ok_or_else(|| AppError::Refused("This process has no log.".into()))?;
        let folder = self.data_dir.join(PROCESS_LOG_FOLDER);
        let checked = tokio::task::spawn_blocking(move || file_inside(Path::new(&log), &folder))
            .await
            .ok()
            .flatten();
        checked
            .ok_or_else(|| AppError::Refused("The log of this process is no longer there.".into()))
    }
}

/// Where `file` really is, when that is a file inside `folder`.
fn file_inside(file: &Path, folder: &Path) -> Option<PathBuf> {
    let file = std::fs::canonicalize(file).ok()?;
    let inside = std::fs::canonicalize(folder).is_ok_and(|f| file.starts_with(f));
    (inside && file.is_file()).then_some(file)
}

/// A task's journal; a task that never changed a file has none yet.
fn journal_of(read: Result<Vec<JournalEntry>, EngineError>) -> Result<Vec<JournalEntry>, AppError> {
    match read {
        Ok(journal) => Ok(journal),
        Err(EngineError::Node(NodeError::UnknownTask(_))) => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// Why a decision on the calls on screen was not taken.
fn decision_refused(e: EngineError) -> AppError {
    match e {
        EngineError::PreviewMismatch { .. } => AppError::request_changed(),
        EngineError::Refused(_) | EngineError::UnknownTask(_) => AppError::approval_changed(),
        other => other.into(),
    }
}

/// Why a command was not set to be allowed from now on.
fn always_refused(e: EngineError) -> AppError {
    match e {
        EngineError::PreviewMismatch { .. } => AppError::request_changed(),
        other => other.into(),
    }
}

/// What a chat's page answered; a page that did not answer, and a tab that
/// is gone, have nothing to report.
fn probed(answer: Result<ProbeReport, EngineError>) -> Result<Option<ProbeReport>, AppError> {
    match answer {
        Ok(report) => Ok(Some(report)),
        Err(EngineError::NoAnswer(_) | EngineError::UnknownTab(_)) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Forwards engine events to the window.
async fn forward(core: Weak<AppCore>, mut rx: broadcast::Receiver<EngineEvent>) {
    loop {
        match rx.recv().await {
            Ok(ev) => {
                let Some(core) = core.upgrade() else { return };
                core.on_engine_event(&ev);
                core.emit(UiEvent::Engine { event: ev });
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                let Some(core) = core.upgrade() else { return };
                core.emit(UiEvent::Resync);
            }
            Err(broadcast::error::RecvError::Closed) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use galamay_engine::TaskState;

    #[test]
    fn only_a_file_inside_the_log_folder_is_given_out() {
        let logs = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let own = logs.path().join("p1.log");
        let outside = other.path().join("p1.log");
        for file in [&own, &outside] {
            std::fs::write(file, "text").unwrap();
        }
        assert_eq!(
            file_inside(&own, logs.path()),
            Some(std::fs::canonicalize(&own).unwrap())
        );
        // A real file, but somewhere else, also when the name goes up and out.
        assert_eq!(file_inside(&outside, logs.path()), None);
        let up = logs
            .path()
            .join("..")
            .join(other.path().file_name().unwrap())
            .join("p1.log");
        assert_eq!(file_inside(&up, logs.path()), None);
        // Inside, but not a file; and nothing at all.
        std::fs::create_dir(logs.path().join("folder")).unwrap();
        assert_eq!(file_inside(&logs.path().join("folder"), logs.path()), None);
        assert_eq!(
            file_inside(&logs.path().join("gone.log"), logs.path()),
            None
        );
        assert_eq!(file_inside(&own, &logs.path().join("no-folder")), None);
    }

    fn task(id: &str, started_at: i64) -> TaskSummary {
        TaskSummary {
            id: id.into(),
            goal: format!("goal {id}"),
            state: Some(TaskState::Done),
            reason: None,
            tab: None,
            chat: None,
            started_at,
            updated_at: Some(started_at),
            journal: None,
            todo: None,
        }
    }

    fn order(tasks: Vec<TaskSummary>) -> Vec<String> {
        history_rows(tasks, &[], &HashSet::new())
            .into_iter()
            .map(|r| r.task)
            .collect()
    }

    #[test]
    fn two_tasks_started_in_the_same_second_keep_the_order_they_started_in() {
        // Rounded to the second they tie, and an order by id from there
        // would put "a", the older, first: ids are random, so that order
        // changed from run to run.
        let older = task("a", 1_700_000_000_100);
        let newer = task("b", 1_700_000_000_900);
        assert_eq!(order(vec![older.clone(), newer.clone()]), ["b", "a"]);
        assert_eq!(order(vec![newer, older]), ["b", "a"]);
    }

    #[test]
    fn newest_start_comes_first_and_a_tie_goes_by_id() {
        let tasks = vec![
            task("c", 1_000),
            task("a", 5_000),
            task("e", 3_000),
            task("d", 3_000),
            task("b", 9_000),
        ];
        let want = ["b", "a", "e", "d", "c"];
        assert_eq!(order(tasks.clone()), want);
        let mut reversed = tasks;
        reversed.reverse();
        assert_eq!(order(reversed), want);
    }

    #[test]
    fn rows_show_the_start_in_seconds() {
        let rows = history_rows(vec![task("a", 1_700_000_000_900)], &[], &HashSet::new());
        assert_eq!(rows[0].started_at, 1_700_000_000);
    }

    fn live(id: &str, chat: &str) -> LiveTask {
        LiveTask {
            task: id.into(),
            tab: 7,
            state: TaskState::Paused,
            reason: Some("waiting for you".into()),
            goal: "goal".into(),
            steps: 1,
            chat: galamay_engine::ChatLabel {
                chat: chat.into(),
                ..Default::default()
            },
            activity: galamay_engine::Activity {
                kind: galamay_engine::ActivityKind::Running,
                text: "Working.".into(),
                why: None,
            },
            access: AccessLevel::Full,
            plan: false,
        }
    }

    #[test]
    fn a_live_task_brings_its_newer_state_and_an_empty_chat_takes_none_away() {
        let mut recorded = task("a", 1_000);
        recorded.chat = Some(galamay_engine::ChatLabel {
            chat: "kept".into(),
            ..Default::default()
        });
        let row = |label: &str| {
            history_rows(vec![recorded.clone()], &[live("a", label)], &HashSet::new()).remove(0)
        };
        let unnamed = row("");
        assert!(unnamed.live);
        assert_eq!(unnamed.state, HistoryState::Paused);
        assert_eq!(unnamed.reason.as_deref(), Some("waiting for you"));
        assert_eq!(unnamed.tab, Some(7));
        assert_eq!(unnamed.chat.unwrap().chat, "kept");
        assert_eq!(row("now").chat.unwrap().chat, "now");
    }

    #[tokio::test]
    async fn closing_the_window_waits_while_the_engine_is_starting_or_stopping() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), CoreOptions::default());
        let slot = core.slot.write().await;
        assert!(core.engine_may_be_running());
        drop(slot);
    }

    #[tokio::test]
    async fn a_window_that_fell_behind_is_told_to_read_everything_again() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), CoreOptions::default());
        let mut seen = core.subscribe();
        let (tx, rx) = broadcast::channel(2);
        for _ in 0..5 {
            tx.send(EngineEvent::ChatsChanged {}).unwrap();
        }
        drop(tx);
        forward(Arc::downgrade(&core), rx).await;
        assert!(matches!(seen.try_recv(), Ok(UiEvent::Resync)));
        for _ in 0..2 {
            assert!(matches!(seen.try_recv(), Ok(UiEvent::Engine { .. })));
        }
        assert!(seen.try_recv().is_err());
    }

    /// The forwarding ends with the app, with events still coming.
    #[tokio::test]
    async fn events_after_the_app_is_gone_end_the_forwarding() {
        let data = tempfile::tempdir().unwrap();
        let gone = Arc::downgrade(&AppCore::new(data.path(), CoreOptions::default()));
        for behind in [false, true] {
            let (tx, rx) = broadcast::channel(1);
            tx.send(EngineEvent::ChatsChanged {}).unwrap();
            if behind {
                tx.send(EngineEvent::ChatsChanged {}).unwrap();
            }
            // The sender stays, so only the missing app can end it.
            forward(gone.clone(), rx).await;
            drop(tx);
        }
    }

    fn told<T: std::fmt::Debug>(answer: Result<T, AppError>) -> AppError {
        answer.unwrap_err()
    }

    #[test]
    fn a_task_that_never_changed_a_file_has_an_empty_journal_and_no_other_failure_does() {
        let unknown = EngineError::Node(NodeError::UnknownTask("t1".into()));
        assert_eq!(journal_of(Err(unknown)), Ok(Vec::new()));
        assert_eq!(journal_of(Ok(Vec::new())), Ok(Vec::new()));
        let stopped = told(journal_of(Err(EngineError::Stopped)));
        assert_eq!(stopped, AppError::engine_down());
    }

    #[test]
    fn a_refused_decision_says_whether_the_request_changed_or_is_gone() {
        let changed = || EngineError::PreviewMismatch {
            call_id: "c1".into(),
        };
        assert_eq!(decision_refused(changed()), AppError::request_changed());
        for gone in [
            EngineError::Refused("no".into()),
            EngineError::UnknownTask("t1".into()),
        ] {
            assert_eq!(decision_refused(gone), AppError::approval_changed());
        }
        assert_eq!(
            decision_refused(EngineError::Stopped),
            AppError::engine_down()
        );
        // Allowing a command from now on keeps the engine's own reason.
        assert_eq!(always_refused(changed()), AppError::request_changed());
        assert_eq!(
            always_refused(EngineError::Refused("not a command".into())),
            AppError::Refused("Not a command.".into())
        );
    }

    #[test]
    fn a_page_that_is_silent_or_gone_has_nothing_to_report_and_a_stop_is_told() {
        for quiet in [
            EngineError::NoAnswer("late".into()),
            EngineError::UnknownTab(3),
        ] {
            assert_eq!(probed(Err(quiet)), Ok(None));
        }
        let stopped = told(probed(Err(EngineError::Stopped)));
        assert_eq!(stopped, AppError::engine_down());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_to_the_tool_server_that_was_not_made_is_told_and_no_view_given() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), CoreOptions::default());
        let refused: Result<(), _> = Err(EngineError::Refused("the port is taken".into()));
        assert_eq!(
            told(core.tool_server_after(refused).await),
            AppError::Refused("The port is taken.".into())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn before_the_engine_runs_the_running_calls_and_control_server_are_not_known() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), CoreOptions::default());
        assert_eq!(told(core.running_calls().await), AppError::engine_down());
        assert_eq!(told(core.control_status().await), AppError::engine_down());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_code_whose_time_is_over_is_not_shown_again() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), crate::fakes::options());
        core.start().await.unwrap();
        // A code the engine takes no longer is not shown, whatever its time.
        *lock(&core.pairing) = Some(ActivePairing {
            code: "123456".into(),
            deadline: Instant::now() + std::time::Duration::from_secs(60),
        });
        assert!(core.status().await.unwrap().pairing.is_none());
        core.start_pairing().await.unwrap();
        assert!(core.status().await.unwrap().pairing.is_some());
        // The engine has not closed the pairing yet, and the time is over.
        lock(&core.pairing).as_mut().unwrap().deadline = Instant::now();
        assert!(core.status().await.unwrap().pairing.is_none());
        assert!(lock(&core.pairing).is_none());
        core.shutdown().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_answer_to_no_waiting_call_is_refused() {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), crate::fakes::options());
        core.start().await.unwrap();
        // A window picked for a screenshot nobody asked for.
        assert!(core.choose_window("t1", "c1", 1).await.is_err());
        // "Always allow" for a call whose name cannot be one.
        let bad = core
            .allow_command_always("t1", "not a call", &"A".repeat(43), false)
            .await;
        assert!(matches!(bad, Err(AppError::Invalid(_))), "{bad:?}");
        core.shutdown().await;
    }
}

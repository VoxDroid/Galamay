//! The Tauri commands: thin wrappers over [`AppCore`]. Each one is listed in
//! `build.rs` and granted in `capabilities/main.json`; the window can call
//! nothing else. Arguments keep their snake_case names on the JavaScript side.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, CommandRule, ControlSettings, JournalEntry,
    McpConfig, OutputPage, PendingApproval, ProbeReport, ProcessInfo, ProcessSettings, RuleDraft,
    SafetySettings, ScopeRemoval, ServerStatus, SignInPlan, TodoList, WatchInfo,
};
use galamay_engine::{AccessLevel, ChatAccess, PendingPlan, SiteSize, ToolGroup};
use galamay_engine::{ChatInstructions, SkillInfo, WorkStyleSettings};
use serde::Deserialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager as _, Runtime, State};
use tauri_plugin_dialog::FilePath;
use tokio::sync::oneshot;

use crate::autostart::Autostart;
use crate::core::AppCore;
use crate::error::AppError;
use crate::model::{
    ControlStatus, DecideInput, EngineView, HistoryRow, PairingView, ScopeView, Snapshot,
    StatusView, ToolServerView, UiEvent, UndoOutcome,
};
use crate::notify::NativeWords;
use crate::opener;
use crate::shell;
use crate::store::{CloseWindow, Look};
use crate::system::{self, DesktopWindow, System};
use crate::updates::{self, UpdateView, Updates};
use crate::validate::{self, MAX_PATH_CHARS};

type Core<'a> = State<'a, Arc<AppCore>>;

/// Where events for the window go: the channel the window opened last.
#[derive(Default)]
pub struct Hub {
    channel: Mutex<Option<Channel<UiEvent>>>,
    pub(crate) picking: AtomicBool,
}

impl Hub {
    /// Sends an event to the window, if one is listening.
    pub fn send(&self, e: UiEvent) {
        let ch = self
            .channel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(ch) = ch {
            let _ = ch.send(e);
        }
    }

    /// Whether a window is listening.
    pub fn has_listener(&self) -> bool {
        self.channel
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

fn path_len_ok(path: &str) -> Result<(), AppError> {
    if path.chars().count() > MAX_PATH_CHARS {
        return Err(AppError::Invalid(
            "That folder location is too long.".into(),
        ));
    }
    Ok(())
}

/// Opens the event stream for the window and shows the window, which stays
/// hidden until its page has loaded so it never flashes blank.
#[tauri::command(rename_all = "snake_case")]
pub fn subscribe<R: Runtime>(app: AppHandle<R>, hub: State<'_, Hub>, on_event: Channel<UiEvent>) {
    *hub.channel.lock().unwrap_or_else(PoisonError::into_inner) = Some(on_event);
    shell::page_ready(&app);
}

#[tauri::command(rename_all = "snake_case")]
pub async fn snapshot(
    core: Core<'_>,
    autostart: State<'_, Autostart>,
) -> Result<Snapshot, AppError> {
    let mut s = core.snapshot().await;
    s.start_at_login = autostart.is_on();
    // Told as set up only while it is still so.
    s.first_setup = s.first_setup.and_then(|mut done| {
        done.starts_with_computer &= s.start_at_login;
        done.still()
    });
    Ok(s)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn status(core: Core<'_>) -> Result<StatusView, AppError> {
    core.status().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn scopes(core: Core<'_>) -> Result<Vec<ScopeView>, AppError> {
    core.scopes().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn approvals(core: Core<'_>) -> Result<Vec<PendingApproval>, AppError> {
    core.approvals().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn history(core: Core<'_>) -> Result<Vec<HistoryRow>, AppError> {
    core.history().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn journal(core: Core<'_>, task: String) -> Result<Vec<JournalEntry>, AppError> {
    core.journal(&task).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn start_pairing(core: Core<'_>) -> Result<PairingView, AppError> {
    core.start_pairing().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_pairing(core: Core<'_>) -> Result<bool, AppError> {
    core.cancel_pairing().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn unlock_pairing(core: Core<'_>) -> Result<bool, AppError> {
    core.unlock_pairing().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn unpair(core: Core<'_>) -> Result<bool, AppError> {
    core.unpair().await
}

/// Gives the pairing a name the user chose, or with no name takes it away.
/// Returns the name now in force.
#[tauri::command(rename_all = "snake_case")]
pub async fn rename_pairing(
    core: Core<'_>,
    name: Option<String>,
) -> Result<Option<String>, AppError> {
    core.rename_pairing(name.as_deref()).await
}

/// The AI's task list of each chat.
#[tauri::command(rename_all = "snake_case")]
pub async fn todo_lists(core: Core<'_>) -> Result<Vec<TodoList>, AppError> {
    core.todo_lists().await
}

/// The AI's running watches on files and folders.
#[tauri::command(rename_all = "snake_case")]
pub async fn watches(core: Core<'_>) -> Result<Vec<WatchInfo>, AppError> {
    core.watches().await
}

/// Stops one of the AI's watches.
#[tauri::command(rename_all = "snake_case")]
pub async fn stop_watch(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.stop_watch(&id).await
}

/// Opens the system folder picker. Returns the chosen folder, or nothing if
/// the user cancelled. It grants nothing: the window asks how much access
/// to give and then calls [`add_folder`].
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_folder<R: Runtime>(
    app: AppHandle<R>,
    hub: State<'_, Hub>,
) -> Result<Option<String>, AppError> {
    if hub.picking.swap(true, Ordering::SeqCst) {
        return Err(AppError::Busy("The folder picker is already open.".into()));
    }
    let (tx, rx) = oneshot::channel();
    let picker = app.state::<System<R>>().pick_folder;
    picker(
        &app,
        Box::new(move |p| {
            let _ = tx.send(p);
        }),
    );
    let picked = rx.await;
    hub.picking.store(false, Ordering::SeqCst);
    let Ok(Some(path)) = picked else {
        return Ok(None);
    };
    folder_text(path).map(Some)
}

/// The chosen folder as the window shows it and sends it back.
fn folder_text(path: FilePath) -> Result<String, AppError> {
    let path = path
        .into_path()
        .map_err(|_| AppError::Invalid("That location cannot be used as a folder.".into()))?;
    let Some(s) = path.to_str() else {
        return Err(AppError::Invalid(
            "Galamay cannot use this folder because its name is not valid text.".into(),
        ));
    };
    Ok(s.replace('\\', "/"))
}

#[tauri::command(rename_all = "snake_case")]
pub async fn add_folder(
    core: Core<'_>,
    path: String,
    access: Access,
) -> Result<ScopeView, AppError> {
    path_len_ok(&path)?;
    core.add_folder(&path, access).await
}

/// Changes a folder between read only and read and write. With `commands`, a
/// change to read and write sets them in the same step.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_folder_access(
    core: Core<'_>,
    path: String,
    access: Access,
    commands: Option<bool>,
) -> Result<ScopeView, AppError> {
    path_len_ok(&path)?;
    match commands {
        Some(commands) if access == Access::ReadWrite => {
            core.set_folder_write(&path, commands).await
        }
        _ => core.set_folder_access(&path, access).await,
    }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_folder(core: Core<'_>, path: String) -> Result<ScopeRemoval, AppError> {
    path_len_ok(&path)?;
    core.remove_folder(&path).await
}

/// What removing a granted folder would change, for the question before it.
#[tauri::command(rename_all = "snake_case")]
pub async fn folder_removal(core: Core<'_>, path: String) -> Result<ScopeRemoval, AppError> {
    path_len_ok(&path)?;
    core.folder_removal(&path).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn decide(core: Core<'_>, input: DecideInput) -> Result<(), AppError> {
    core.decide(input).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn undo(
    core: Core<'_>,
    task: String,
    step: Option<u32>,
) -> Result<UndoOutcome, AppError> {
    core.undo(&task, step).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn stop_task(core: Core<'_>, task: String) -> Result<(), AppError> {
    core.stop_task(&task).await
}

/// Stops every open task and every program of the AI.
#[tauri::command(rename_all = "snake_case")]
pub async fn stop_all(core: Core<'_>) -> Result<(), AppError> {
    core.stop_all().await
}

/// The AI's task list as one task left it.
#[tauri::command(rename_all = "snake_case")]
pub async fn task_todo(core: Core<'_>, task: String) -> Result<Option<TodoList>, AppError> {
    core.task_todo(&task).await
}

/// Where a program typed by name alone is, for the Tool servers form. The
/// window shows the path for the user to accept; nothing is saved here.
#[tauri::command(rename_all = "snake_case")]
pub async fn find_program(core: Core<'_>, name: String) -> Result<Option<String>, AppError> {
    core.find_program(&name).await
}

/// Which of the ready-made connections' programs are on this computer, for
/// the Tools page to sort by.
#[tauri::command(rename_all = "snake_case")]
pub async fn detect_programs(core: Core<'_>) -> Result<HashMap<String, bool>, AppError> {
    core.detect_programs().await
}

/// Continue on a paused task.
#[tauri::command(rename_all = "snake_case")]
pub async fn resume_task(core: Core<'_>, task: String) -> Result<(), AppError> {
    core.resume_task(&task).await
}

/// Stops one running call of a tool server; the task goes on.
#[tauri::command(rename_all = "snake_case")]
pub async fn stop_call(core: Core<'_>, task: String, call_id: String) -> Result<(), AppError> {
    core.stop_call(&task, &call_id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn retry_start(core: Core<'_>) -> Result<EngineView, AppError> {
    let core = core.inner().clone();
    let _ = core.start().await;
    Ok(core.engine_view().await)
}

/// What the user chose when asked about closing the window. Cancel never
/// reaches the app: the question just goes away.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseChoice {
    /// Hide the window; the engine keeps running in the tray.
    Hide,
    /// Quit Galamay.
    Quit,
}

/// Carries out the answer to the close question. With `remember`, the
/// answer becomes what closing the window does from now on; if it cannot be
/// saved, the window is still hidden or Galamay still quits.
#[tauri::command(rename_all = "snake_case")]
pub fn answer_close<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    choice: CloseChoice,
    remember: bool,
) {
    if remember {
        let _ = core.set_close_window(match choice {
            CloseChoice::Hide => CloseWindow::Tray,
            CloseChoice::Quit => CloseWindow::Quit,
        });
    }
    match choice {
        CloseChoice::Hide => shell::to_tray(&app),
        CloseChoice::Quit => shell::request_quit(&app),
    }
}

/// Sets what closing the window does (the Settings screen).
#[tauri::command(rename_all = "snake_case")]
pub fn set_close_window(core: Core<'_>, value: CloseWindow) -> Result<(), AppError> {
    core.set_close_window(value)
}

/// Turns starting at sign-in on or off. Returns whether it is on now.
#[tauri::command(rename_all = "snake_case")]
pub fn set_start_at_login(
    core: Core<'_>,
    autostart: State<'_, Autostart>,
    on: bool,
) -> Result<bool, AppError> {
    // A new copy does not turn it on after the user has said.
    core.note_start_choice();
    autostart.set(on)
}

/// Sets whether Galamay starts in the tray when Windows starts it.
#[tauri::command(rename_all = "snake_case")]
pub fn set_start_in_tray(core: Core<'_>, value: bool) -> Result<(), AppError> {
    core.set_start_in_tray(value)
}

/// Sets how the window looks (the Look page).
#[tauri::command(rename_all = "snake_case")]
pub fn set_look(core: Core<'_>, value: Look) -> Result<(), AppError> {
    core.set_look(value)
}

/// The language chosen for the window; null follows the system's.
#[tauri::command(rename_all = "snake_case")]
pub fn language(core: Core<'_>) -> Option<String> {
    core.language()
}

/// Sets the language of the window; null follows the system's.
#[tauri::command(rename_all = "snake_case")]
pub fn set_language(core: Core<'_>, value: Option<String>) -> Result<(), AppError> {
    if let Some(v) = &value {
        validate::language(v)?;
    }
    core.set_language(value)
}

/// The language the window shows now, with its words for the tray and the
/// notifications; without words they are English.
#[tauri::command(rename_all = "snake_case")]
pub async fn use_language<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    code: String,
    words: Option<NativeWords>,
) -> Result<(), AppError> {
    validate::language(&code)?;
    if let Some(w) = &words {
        w.check()?;
    }
    core.use_language(code, words).await;
    crate::shell::tray_words(&app).await;
    Ok(())
}

/// Where an update stands.
#[tauri::command(rename_all = "snake_case")]
pub fn update_state(updates: State<'_, Updates>) -> UpdateView {
    updates.view()
}

/// Asks GitHub now whether a newer version exists.
#[tauri::command(rename_all = "snake_case")]
pub async fn look_for_update<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> Result<(), AppError> {
    updates::look(&app, &core, false).await
}

/// Installs the update the user was shown. It closes Galamay.
#[tauri::command(rename_all = "snake_case")]
pub async fn install_update<R: Runtime>(
    app: AppHandle<R>,
    version: String,
) -> Result<(), AppError> {
    updates::install(&app, &version).await
}

/// Sets whether Galamay looks for updates by itself.
#[tauri::command(rename_all = "snake_case")]
pub fn set_look_for_updates(core: Core<'_>, value: bool) -> Result<(), AppError> {
    core.set_look_for_updates(value)
}

/// What the window's own title bar can ask for.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowAction {
    /// Down to the taskbar.
    Minimize,
    /// Fill the screen, or go back to the size before.
    Maximize,
    /// Close, exactly as Alt+F4 does: the choice about the tray still holds.
    Close,
    /// Follow the pointer while its button is held.
    Drag,
}

/// The buttons and the empty part of the window's own title bar. Returns
/// whether the window now fills the screen.
#[tauri::command(rename_all = "snake_case")]
pub fn window_control<R: Runtime>(
    window: tauri::WebviewWindow<R>,
    action: WindowAction,
) -> Result<bool, AppError> {
    window
        .is_maximized()
        .and_then(|full| {
            let fills = full != matches!(action, WindowAction::Maximize);
            act(&window, step(action, full)).map(|()| fills)
        })
        .map_err(refused)
}

/// What the user is told when the system will not do it.
fn refused(e: tauri::Error) -> AppError {
    AppError::Failed(format!("The system refused: {e}"))
}

/// What is done to the window for a button of its title bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Minimize,
    Maximize,
    Unmaximize,
    Close,
    Drag,
}

/// `full`: the window fills the screen now.
fn step(action: WindowAction, full: bool) -> Step {
    match action {
        WindowAction::Minimize => Step::Minimize,
        WindowAction::Maximize if full => Step::Unmaximize,
        WindowAction::Maximize => Step::Maximize,
        WindowAction::Close => Step::Close,
        WindowAction::Drag => Step::Drag,
    }
}

fn act(window: &impl DesktopWindow, step: Step) -> tauri::Result<()> {
    match step {
        Step::Minimize => window.minimize(),
        Step::Maximize => window.maximize(),
        Step::Unmaximize => window.unmaximize(),
        Step::Close => window.close(),
        Step::Drag => window.start_dragging(),
    }
}

/// Sets the engine's approval mode. Returns the mode in force.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_mode(core: Core<'_>, mode: ApprovalMode) -> Result<ApprovalMode, AppError> {
    core.set_mode(mode).await
}

/// How many waiting calls a raise to `mode` would let run without asking.
#[tauri::command(rename_all = "snake_case")]
pub async fn mode_would_run(core: Core<'_>, mode: ApprovalMode) -> Result<usize, AppError> {
    core.mode_would_run(mode).await
}

/// Yes to the offer to stop asking, with commands on where the AI may write.
/// Returns the mode in force.
#[tauri::command(rename_all = "snake_case")]
pub async fn take_open_defaults(core: Core<'_>) -> Result<ApprovalMode, AppError> {
    core.take_open_defaults().await
}

/// No to that offer.
#[tauri::command(rename_all = "snake_case")]
pub fn dismiss_open_offer(core: Core<'_>) {
    core.dismiss_open_offer();
}

/// The window has shown what a new copy set up by itself.
#[tauri::command(rename_all = "snake_case")]
pub fn dismiss_first_setup(core: Core<'_>) {
    core.dismiss_first_setup();
}

/// Sets whether a Windows notification says, while the window is hidden,
/// how many changes wait for an answer.
#[tauri::command(rename_all = "snake_case")]
pub fn set_notify_when_hidden(core: Core<'_>, value: bool) -> Result<(), AppError> {
    core.set_notify_when_hidden(value)
}

/// Quits. Unless `confirmed`, the window is asked first when the AI's
/// processes run.
#[tauri::command(rename_all = "snake_case")]
pub fn quit_app<R: Runtime>(app: AppHandle<R>, confirmed: Option<bool>) {
    if confirmed == Some(true) {
        shell::quit(&app);
    } else {
        shell::request_quit(&app);
    }
}

/// Turns commands on or off for a granted read and write folder.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_commands(core: Core<'_>, path: String, on: bool) -> Result<ScopeView, AppError> {
    path_len_ok(&path)?;
    core.set_commands(&path, on).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn processes(core: Core<'_>) -> Result<Vec<ProcessInfo>, AppError> {
    core.processes().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn process_output(
    core: Core<'_>,
    id: String,
    from: u64,
    max: u64,
) -> Result<OutputPage, AppError> {
    core.process_output(&id, from, max).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn stop_process(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.stop_process(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn restart_process(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.restart_process(&id).await
}

/// Opens the page one of the AI's programs serves. The window names a port
/// only; Galamay makes the address.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_port<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    port: u16,
) -> Result<(), AppError> {
    let address = core.port_address(port).await?;
    opener::open_address(&address).and_then(|cmd| system::start_program(&app, cmd, "the page"))
}

/// Sends a message about a process into the chat that started it.
#[tauri::command]
pub async fn tell_about_process(core: Core<'_>, id: String, note: String) -> Result<(), AppError> {
    core.tell_about_process(&id, &note).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn more_time(core: Core<'_>, id: String, secs: u64) -> Result<(), AppError> {
    core.more_time(&id, secs).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn to_background(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.to_background(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_process_limit(
    core: Core<'_>,
    id: String,
    secs: Option<u64>,
) -> Result<(), AppError> {
    core.set_process_limit(&id, secs).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_process_settings(
    core: Core<'_>,
    settings: ProcessSettings,
) -> Result<ProcessSettings, AppError> {
    core.set_process_settings(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn clear_process_logs(core: Core<'_>) -> Result<usize, AppError> {
    core.clear_process_logs().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn mcp_config(core: Core<'_>) -> Result<McpConfig, AppError> {
    core.mcp_config().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_mcp_config(core: Core<'_>, config: McpConfig) -> Result<(), AppError> {
    core.set_mcp_config(config).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn mcp_servers(core: Core<'_>) -> Result<Vec<ServerStatus>, AppError> {
    core.mcp_servers().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn reconnect_mcp_server(core: Core<'_>, name: String) -> Result<(), AppError> {
    core.reconnect_mcp_server(&name).await
}

/// Finds out where a tool server signs in. Nothing opens yet: the window
/// shows the host first.
#[tauri::command(rename_all = "snake_case")]
pub async fn prepare_sign_in(core: Core<'_>, name: String) -> Result<SignInPlan, AppError> {
    core.prepare_sign_in(&name).await
}

/// Opens the sign-in that was shown in the browser. The address does not go
/// to the window.
#[tauri::command(rename_all = "snake_case")]
pub async fn start_sign_in<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    name: String,
    client_id: Option<String>,
    client_secret: Option<String>,
    accept_apart: bool,
) -> Result<(), AppError> {
    let address = core
        .start_sign_in(&name, client_id, client_secret, accept_apart)
        .await?;
    open_sign_in(&app, &core, &name, &address).await
}

/// Opens the sign-in that has begun. When the browser cannot be opened, the
/// sign-in is not left waiting for it.
async fn open_sign_in<R: Runtime>(
    app: &AppHandle<R>,
    core: &AppCore,
    name: &str,
    address: &str,
) -> Result<(), AppError> {
    let opened =
        opener::open_address(address).and_then(|cmd| system::start_program(app, cmd, "the page"));
    if opened.is_err() {
        let _ = core.cancel_sign_in(name).await;
    }
    opened
}

#[tauri::command(rename_all = "snake_case")]
pub async fn cancel_sign_in(core: Core<'_>, name: String) -> Result<(), AppError> {
    core.cancel_sign_in(&name).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn sign_out_server(core: Core<'_>, name: String) -> Result<Option<String>, AppError> {
    core.sign_out_server(&name).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_attachment_settings(
    core: Core<'_>,
    settings: AttachmentSettings,
) -> Result<AttachmentSettings, AppError> {
    core.set_attachment_settings(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn web_settings(core: Core<'_>) -> Result<galamay_engine::WebSettings, AppError> {
    core.web_settings().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_web_settings(
    core: Core<'_>,
    settings: galamay_engine::WebSettings,
) -> Result<galamay_engine::WebSettings, AppError> {
    core.set_web_settings(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_safety_settings(
    core: Core<'_>,
    settings: SafetySettings,
) -> Result<SafetySettings, AppError> {
    core.set_safety_settings(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn command_rules(core: Core<'_>) -> Result<Vec<CommandRule>, AppError> {
    core.command_rules().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn add_command_rule(core: Core<'_>, draft: RuleDraft) -> Result<CommandRule, AppError> {
    core.add_command_rule(draft).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_command_rule(core: Core<'_>, id: String) -> Result<bool, AppError> {
    core.remove_command_rule(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn allow_command_always(
    core: Core<'_>,
    task: String,
    call_id: String,
    preview: String,
    any_args: bool,
) -> Result<CommandRule, AppError> {
    core.allow_command_always(&task, &call_id, &preview, any_args)
        .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_extra_tools(
    core: Core<'_>,
    settings: galamay_engine::ExtraTools,
) -> Result<galamay_engine::ExtraTools, AppError> {
    core.set_extra_tools(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn capture_windows(
    core: Core<'_>,
) -> Result<Vec<galamay_engine::WindowChoice>, AppError> {
    core.capture_windows().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn choose_window(
    core: Core<'_>,
    task: String,
    call_id: String,
    window: u32,
) -> Result<(), AppError> {
    core.choose_window(&task, &call_id, window).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_control_settings(
    core: Core<'_>,
    settings: ControlSettings,
) -> Result<ControlStatus, AppError> {
    core.set_control_settings(settings).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn tool_server(core: Core<'_>) -> Result<ToolServerView, AppError> {
    core.tool_server().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_tool_server(core: Core<'_>, on: bool) -> Result<ToolServerView, AppError> {
    core.set_tool_server(on).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn new_tool_server_port(core: Core<'_>) -> Result<ToolServerView, AppError> {
    core.new_tool_server_port().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn tool_server_token(core: Core<'_>) -> Result<String, AppError> {
    core.tool_server_token().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn new_tool_server_token(core: Core<'_>) -> Result<ToolServerView, AppError> {
    core.new_tool_server_token().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn disconnect_program(core: Core<'_>, id: String) -> Result<ToolServerView, AppError> {
    core.disconnect_program(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_workstyle_settings(
    core: Core<'_>,
    settings: WorkStyleSettings,
) -> Result<WorkStyleSettings, AppError> {
    core.set_workstyle_settings(settings).await
}

/// The user's roles, in their order.
#[tauri::command(rename_all = "snake_case")]
pub async fn roles(core: Core<'_>) -> Result<Vec<galamay_engine::Role>, AppError> {
    core.roles().await
}

/// Replaces the user's roles.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_roles(core: Core<'_>, roles: Vec<galamay_engine::Role>) -> Result<(), AppError> {
    core.set_roles(roles).await
}

/// Gives a chat a role, or takes it away.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_chat_role(
    core: Core<'_>,
    chat: String,
    role: Option<String>,
) -> Result<Option<String>, AppError> {
    core.set_chat_role(&chat, role.as_deref()).await
}

/// The user's own commands, in their order.
#[tauri::command]
pub async fn my_commands(core: Core<'_>) -> Result<Vec<galamay_engine::SavedCommand>, AppError> {
    core.my_commands().await
}

/// Replaces the user's own commands.
#[tauri::command]
pub async fn set_my_commands(
    core: Core<'_>,
    commands: Vec<galamay_engine::SavedCommand>,
) -> Result<(), AppError> {
    core.set_my_commands(commands).await
}

/// The user's hooks, in the order they run, and the file of lost ones.
#[tauri::command]
pub async fn hooks(core: Core<'_>) -> Result<crate::core::HookList, AppError> {
    core.hooks().await
}

/// Replaces the user's hooks.
#[tauri::command]
pub async fn set_hooks(
    core: Core<'_>,
    hooks: Vec<galamay_engine::SavedHook>,
) -> Result<(), AppError> {
    core.set_hooks(hooks).await
}

/// The user's saved prompts, in their order.
#[tauri::command(rename_all = "snake_case")]
pub async fn prompts(core: Core<'_>) -> Result<Vec<galamay_engine::SavedPrompt>, AppError> {
    core.prompts().await
}

/// Replaces the user's saved prompts.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_prompts(
    core: Core<'_>,
    prompts: Vec<galamay_engine::SavedPrompt>,
) -> Result<(), AppError> {
    core.set_prompts(prompts).await
}

/// The scheduled messages and the chats with process updates.
#[tauri::command(rename_all = "snake_case")]
pub async fn unattended(core: Core<'_>) -> Result<galamay_engine::Unattended, AppError> {
    core.unattended().await
}

/// Makes or changes a scheduled message.
#[tauri::command(rename_all = "snake_case")]
pub async fn save_schedule(
    core: Core<'_>,
    draft: galamay_engine::ScheduleDraft,
) -> Result<String, AppError> {
    core.save_schedule(draft).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn remove_schedule(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.remove_schedule(&id).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pause_schedule(core: Core<'_>, id: String, paused: bool) -> Result<(), AppError> {
    core.pause_schedule(&id, paused).await
}

/// Sends a scheduled message now.
#[tauri::command(rename_all = "snake_case")]
pub async fn run_schedule_now(core: Core<'_>, id: String) -> Result<(), AppError> {
    core.run_schedule_now(&id).await
}

/// Switches on or off telling the AI in a chat of ended processes.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_away_updates(core: Core<'_>, chat: String, on: bool) -> Result<(), AppError> {
    core.set_away_updates(&chat, on).await
}

/// Lets the AI in a chat ask other chats, or no longer.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_may_ask(core: Core<'_>, chat: String, on: bool) -> Result<(), AppError> {
    core.set_may_ask(&chat, on).await
}

/// Lets a chat take work from other chats, or no longer.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_takes_work(core: Core<'_>, chat: String, on: bool) -> Result<(), AppError> {
    core.set_takes_work(&chat, on).await
}

/// Every skill folder found, with whether it can be used and why not.
#[tauri::command(rename_all = "snake_case")]
pub async fn skills(core: Core<'_>) -> Result<Vec<SkillInfo>, AppError> {
    core.skills().await
}

/// Opens the folder of the user's own skills in Explorer, making it first.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_skills_folder<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> Result<(), AppError> {
    let folder = core.skills_folder().await?;
    open_folder(&app, &folder)
}

/// Opens the folder of one listed skill in Explorer.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_skill_folder<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    folder: String,
) -> Result<(), AppError> {
    let folder = core.skill_folder(&folder).await?;
    open_folder(&app, &folder)
}

fn open_folder<R: Runtime>(app: &AppHandle<R>, folder: &std::path::Path) -> Result<(), AppError> {
    let cmd = opener::open(std::env::consts::OS, folder);
    system::start_program(app, cmd, "the folder")
}

/// Opens the folder a browser loads the extension from. The path is the
/// app's own: the window passes none.
#[tauri::command(rename_all = "snake_case")]
pub fn open_extension_folder<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> Result<(), AppError> {
    open_folder(&app, &core.extension_folder()?)
}

/// The user-wide instructions as written.
#[tauri::command(rename_all = "snake_case")]
pub async fn user_instructions(core: Core<'_>) -> Result<String, AppError> {
    core.user_instructions().await
}

/// Replaces the user-wide instructions; empty text removes the file.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_user_instructions(core: Core<'_>, text: String) -> Result<(), AppError> {
    core.set_user_instructions(&text).await
}

/// Opens the user-wide instruction file in Notepad, making it first.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_user_instructions<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> Result<(), AppError> {
    let file = core.user_instructions_file().await?;
    let cmd = opener::open_text(std::env::consts::OS, &file);
    system::start_program(&app, cmd, "the file")
}

/// What each chat was given at its start from the instruction files and
/// skills.
#[tauri::command(rename_all = "snake_case")]
pub async fn instruction_uses(core: Core<'_>) -> Result<Vec<ChatInstructions>, AppError> {
    core.instruction_uses().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn chat_access(core: Core<'_>) -> Result<Vec<ChatAccess>, AppError> {
    core.chat_access().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pending_plans(core: Core<'_>) -> Result<Vec<PendingPlan>, AppError> {
    core.pending_plans().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn site_sizes(core: Core<'_>) -> Result<Vec<SiteSize>, AppError> {
    core.site_sizes().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_default_access(
    core: Core<'_>,
    level: AccessLevel,
) -> Result<Option<String>, AppError> {
    core.set_default_access(level).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_chat_access(
    core: Core<'_>,
    chat: String,
    level: AccessLevel,
) -> Result<Option<String>, AppError> {
    core.set_chat_access(&chat, level).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_chat_tools(
    core: Core<'_>,
    chat: String,
    group: ToolGroup,
    on: bool,
) -> Result<Option<String>, AppError> {
    core.set_chat_tools(&chat, group, on).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_plan_mode(
    core: Core<'_>,
    chat: String,
    on: bool,
) -> Result<Option<String>, AppError> {
    core.set_plan_mode(&chat, on).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn answer_plan(
    core: Core<'_>,
    chat: String,
    seq: u64,
    approve: bool,
    note: Option<String>,
) -> Result<Option<String>, AppError> {
    core.answer_plan(&chat, seq, approve, note.as_deref()).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn set_site_result_chars(
    core: Core<'_>,
    site: String,
    chars: Option<usize>,
) -> Result<Vec<SiteSize>, AppError> {
    core.set_site_result_chars(&site, chars).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn self_check(core: Core<'_>) -> Result<Vec<crate::selfcheck::CheckLine>, AppError> {
    core.self_check().await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn probe_chat(core: Core<'_>, tab: i64) -> Result<Option<ProbeReport>, AppError> {
    core.probe_chat(tab).await
}

/// The project's page, opened by About. Fixed here: the window cannot pass
/// an address.
pub const PROJECT_PAGE: &str = "https://github.com/VoxDroid/Galamay";

/// Opens the project's page in the default browser. Galamay itself makes no
/// network request.
#[tauri::command(rename_all = "snake_case")]
pub fn open_project_page<R: Runtime>(app: AppHandle<R>) -> Result<(), AppError> {
    open_page(&app, PROJECT_PAGE)
}

/// Opens the page of the newest release, where a portable copy gets its
/// next version.
#[tauri::command(rename_all = "snake_case")]
pub fn open_newest_release<R: Runtime>(app: AppHandle<R>) -> Result<(), AppError> {
    open_page(&app, &format!("{PROJECT_PAGE}/releases/latest"))
}

fn open_page<R: Runtime>(app: &AppHandle<R>, address: &str) -> Result<(), AppError> {
    let cmd = opener::open(std::env::consts::OS, address);
    system::start_program(app, cmd, "the page")
}

/// Opens a process's log in the program the system uses for text files. Only a
/// file in the engine's log folder is opened.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_process_log<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    task: String,
    step: u32,
) -> Result<(), AppError> {
    let file = core.process_log(&task, step).await?;
    let cmd = opener::open(std::env::consts::OS, &file);
    system::start_program(&app, cmd, "the log")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_reach_the_window_that_listens_and_go_nowhere_before_one_does() {
        let hub = Hub::default();
        assert!(!hub.has_listener());
        hub.send(UiEvent::Resync);

        let (tx, rx) = std::sync::mpsc::channel();
        *hub.channel.lock().unwrap() = Some(Channel::new(move |body| {
            tx.send(body.deserialize::<serde_json::Value>().unwrap())
                .unwrap();
            Ok(())
        }));
        assert!(hub.has_listener());
        hub.send(UiEvent::ShowApprovals);
        assert_eq!(
            rx.try_recv().unwrap(),
            serde_json::json!({"kind": "show_approvals"})
        );
        assert!(rx.try_recv().is_err(), "what was sent before is not kept");
    }

    #[test]
    fn each_button_of_the_title_bar_does_one_thing_to_the_window() {
        use WindowAction::{Close, Drag, Maximize, Minimize};
        for full in [false, true] {
            assert_eq!(step(Minimize, full), Step::Minimize);
            assert_eq!(step(Close, full), Step::Close);
            assert_eq!(step(Drag, full), Step::Drag);
        }
        assert_eq!(step(Maximize, false), Step::Maximize);
        assert_eq!(step(Maximize, true), Step::Unmaximize);
    }

    #[test]
    fn the_window_takes_each_step_and_a_refusal_is_told_in_words() {
        for (s, call) in [
            (Step::Minimize, "minimize"),
            (Step::Maximize, "maximize"),
            (Step::Unmaximize, "unmaximize"),
            (Step::Drag, "start_dragging"),
            (Step::Close, "close"),
        ] {
            let window = crate::fakes::Recorded::default();
            assert!(act(&window, s).is_ok(), "{s:?}");
            assert_eq!(window.calls(), [call], "{s:?}");
        }
        // And the window itself takes each of them.
        let m = crate::fakes::Mock::new();
        let view = m.window();
        for s in [
            Step::Minimize,
            Step::Maximize,
            Step::Unmaximize,
            Step::Drag,
            Step::Close,
        ] {
            assert!(act(&view, s).is_ok(), "{s:?}");
        }
        assert_eq!(
            refused(tauri::Error::FailedToReceiveMessage).to_string(),
            format!(
                "The system refused: {}",
                tauri::Error::FailedToReceiveMessage
            )
        );
    }

    #[test]
    fn a_folder_location_may_be_as_long_as_the_system_takes() {
        assert!(path_len_ok(&"a".repeat(MAX_PATH_CHARS)).is_ok());
        assert!(path_len_ok(&"a".repeat(MAX_PATH_CHARS + 1)).is_err());
    }
}

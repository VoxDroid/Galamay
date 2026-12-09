//! The app shell: the window, the tray icon, single instance, and quitting
//! with the engine stopped cleanly.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager as _, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::broadcast;

use crate::autostart::{self, AUTOSTART_FLAG, Autostart};
use crate::commands::{self, Hub};
use crate::core::{AppCore, CoreOptions};
use crate::model::{EngineView, UiEvent};
use crate::notify::{self, Notified};
use crate::store::CloseWindow;

/// The main window's label.
pub const MAIN: &str = "main";
const TRAY: &str = "galamay";
/// The environment variable that moves the data folder (used by the tests,
/// and by anyone who wants Galamay's data somewhere else).
pub const DATA_DIR_ENV: &str = "GALAMAY_DATA_DIR";
/// The command-line flag that does the same: `--data-dir=<folder>`.
pub const DATA_DIR_FLAG: &str = "--data-dir=";

/// The data folder when one was given: `--data-dir=`, then
/// `GALAMAY_DATA_DIR`.
fn given_data_dir() -> Option<PathBuf> {
    if let Some(p) = std::env::args().find_map(|a| a.strip_prefix(DATA_DIR_FLAG).map(PathBuf::from))
    {
        return Some(p);
    }
    std::env::var_os(DATA_DIR_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The data folder: `--data-dir=`, then `GALAMAY_DATA_DIR`, then the app's
/// local data folder.
fn data_dir(app: &AppHandle) -> PathBuf {
    if let Some(p) = given_data_dir() {
        return p;
    }
    match app.path().app_local_data_dir() {
        Ok(p) => p.join("engine"),
        // No profile folder at all: the engine reports the folder as unusable.
        Err(_) => PathBuf::from("galamay-data-folder-unavailable"),
    }
}

/// Set at start when Windows started Galamay and Settings says to start in
/// the tray: the page's first "show me" is then not obeyed.
#[derive(Default)]
pub struct StartHidden(AtomicBool);

/// The page has loaded and asks to be shown. It is, unless Galamay started
/// in the tray; then it stays hidden until the tray icon or a second start
/// opens it.
pub fn page_ready(app: &AppHandle) {
    if !app.state::<StartHidden>().0.swap(false, Ordering::SeqCst) {
        show_main(app);
    }
}

/// Shows, unminimizes and focuses the main window.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Hides the main window; the engine keeps running.
pub fn hide_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
    }
}

/// Quits: hides the window at once, stops the engine (letting a running
/// call finish and releasing the data folder), then exits.
pub fn quit(app: &AppHandle) {
    let core = app.state::<Arc<AppCore>>().inner().clone();
    if core.is_quitting() {
        return;
    }
    hide_main(app);
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = tray.set_visible(false);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        core.shutdown().await;
        app.exit(0);
    });
}

/// Quits, unless the AI's processes run and the window can ask first: then
/// the window is shown and asks (it quits with `quit_app(confirmed)`).
pub fn request_quit(app: &AppHandle) {
    let core = app.state::<Arc<AppCore>>().inner().clone();
    if core.is_quitting() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if core.running_processes().await > 0 && app.state::<Hub>().has_listener() {
            show_main(&app);
            core.ask_about_quit();
        } else {
            quit(&app);
        }
    });
}

/// Opens a file in the program Windows uses for its type, through
/// Explorer. Used for a process log the engine wrote.
pub fn open_file(file: &std::path::Path) -> Result<(), crate::error::AppError> {
    std::process::Command::new("explorer.exe")
        .arg(file)
        .spawn()
        .map(|_| ())
        .map_err(|_| crate::error::AppError::Failed("Windows could not open the log.".into()))
}

/// Only the app's own pages may load in the window.
fn allowed(url: &Url) -> bool {
    let app_page = url.scheme() == "tauri"
        || (matches!(url.scheme(), "http" | "https") && url.host_str() == Some("tauri.localhost"));
    let dev_page = cfg!(debug_assertions)
        && url.scheme() == "http"
        && url.host_str() == Some("localhost")
        && url.port() == Some(5179);
    app_page || dev_page
}

fn build_window(app: &AppHandle) -> tauri::Result<()> {
    WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Galamay")
        .inner_size(1040.0, 760.0)
        .min_inner_size(720.0, 560.0)
        .center()
        // Shown by the page once it has drawn, so it never flashes blank.
        .visible(false)
        .on_navigation(allowed)
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .build()?;
    // If the page never asks to be shown, show the window anyway, so a
    // broken page is visible rather than an invisible app. A page that did
    // ask (it subscribed) may since have been hidden in the tray on purpose,
    // and stays hidden.
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if let Some(w) = app.get_webview_window(MAIN)
            && !app.state::<Hub>().has_listener()
            && !w.is_visible().unwrap_or(true)
            && !app.state::<Arc<AppCore>>().is_quitting()
        {
            show_main(&app);
        }
    });
    Ok(())
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Galamay", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit Galamay", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&open, &sep, &quit_item])?;
    let icon = Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::with_id(TRAY)
        .icon(icon)
        .tooltip("Galamay")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "quit" => request_quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

/// Forwards the core's events to the window and keeps the tray tooltip
/// saying whether anything waits for the user.
async fn pump(app: AppHandle, core: Arc<AppCore>, mut rx: broadcast::Receiver<UiEvent>) {
    loop {
        let e = match rx.recv().await {
            Ok(e) => e,
            Err(broadcast::error::RecvError::Lagged(_)) => UiEvent::Resync,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let approvals_changed = matches!(
            &e,
            UiEvent::Engine { event } if matches!(
                event,
                galamay_engine::EngineEvent::ApprovalPending { .. }
                    | galamay_engine::EngineEvent::ApprovalClosed { .. }
            )
        );
        let mode_changed = if let UiEvent::Engine {
            event: galamay_engine::EngineEvent::ModeChanged { mode, .. },
        } = &e
        {
            core.note_mode(*mode);
            true
        } else {
            false
        };
        let running = matches!(
            &e,
            UiEvent::EngineState {
                engine: EngineView::Running
            }
        );
        let processes_changed = matches!(
            &e,
            UiEvent::Engine { event } if matches!(
                event,
                galamay_engine::EngineEvent::ProcessStarted { .. }
                    | galamay_engine::EngineEvent::ProcessChanged { .. }
            )
        );
        let notice = if let UiEvent::Engine {
            event: galamay_engine::EngineEvent::ProcessNotice { what, .. },
        } = &e
        {
            Some(what.clone())
        } else {
            None
        };
        // A start that failed needs the user, even when Galamay started in
        // the tray.
        let failed = matches!(
            &e,
            UiEvent::EngineState {
                engine: EngineView::Failed { .. }
            }
        );
        app.state::<Hub>().send(e);
        if failed {
            app.state::<StartHidden>().0.store(false, Ordering::SeqCst);
            show_main(&app);
        }
        if approvals_changed || mode_changed || running || processes_changed {
            let waiting: usize = core
                .approvals()
                .await
                .map(|a| a.iter().map(|p| p.calls.len()).sum())
                .unwrap_or(0);
            let procs = core.running_processes().await;
            if let Some(tray) = app.tray_by_id(TRAY) {
                let _ = tray.set_tooltip(Some(notify::tray_tip(
                    waiting,
                    core.mode().await.ok(),
                    procs,
                )));
            }
        }
        if let Some(what) = notice {
            let hidden = app
                .get_webview_window(MAIN)
                .is_some_and(|w| !w.is_visible().unwrap_or(true));
            if hidden && core.notify_when_hidden() {
                let shown = app.clone();
                notify::show_text(
                    &app.config().identifier,
                    notify::process_text(&what),
                    move || {
                        show_main(&shown);
                        shown.state::<Hub>().send(UiEvent::ShowProcesses);
                    },
                );
            }
        }
        if approvals_changed {
            let waiting: usize = core
                .approvals()
                .await
                .map(|a| a.iter().map(|p| p.calls.len()).sum())
                .unwrap_or(0);
            let hidden = app
                .get_webview_window(MAIN)
                .is_some_and(|w| !w.is_visible().unwrap_or(true));
            if notify::should_notify(
                &app.state::<Notified>().0,
                waiting,
                hidden,
                core.notify_when_hidden(),
            ) {
                let shown = app.clone();
                notify::show(&app.config().identifier, waiting, move || {
                    show_main(&shown);
                    shown.state::<Hub>().send(UiEvent::ShowApprovals);
                });
            }
            if waiting > 0
                && let Some(w) = app.get_webview_window(MAIN)
                && w.is_visible().unwrap_or(false)
                && !w.is_focused().unwrap_or(true)
            {
                let _ = w.request_user_attention(Some(tauri::UserAttentionType::Informational));
            }
        }
    }
}

fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    if window.label() != MAIN {
        return;
    }
    let app = window.app_handle();
    let core = app.state::<Arc<AppCore>>().inner().clone();
    if core.is_quitting() {
        return;
    }
    api.prevent_close();
    if !core.engine_may_be_running() {
        // Nothing runs in the background, so closing the window quits.
        quit(app);
        return;
    }
    match core.close_window() {
        CloseWindow::Quit => request_quit(app),
        // The question needs the page; without it the window is hidden.
        CloseWindow::Ask if app.state::<Hub>().has_listener() => {
            show_main(app);
            core.ask_about_close();
        }
        CloseWindow::Ask | CloseWindow::Tray => hide_main(app),
    }
}

/// Starts the app. Returns when the app exits.
pub fn run() {
    let built = tauri::Builder::default()
        // Must come first: a second launch only brings this window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage({
            let (name, args) = autostart::entry(given_data_dir().as_deref(), DATA_DIR_FLAG);
            Autostart::new(&name, &args)
        })
        .manage(Hub::default())
        .manage(Notified::default())
        .manage(StartHidden::default())
        .invoke_handler(tauri::generate_handler![
            commands::subscribe,
            commands::snapshot,
            commands::status,
            commands::scopes,
            commands::approvals,
            commands::history,
            commands::journal,
            commands::start_pairing,
            commands::cancel_pairing,
            commands::unpair,
            commands::pick_folder,
            commands::add_folder,
            commands::set_folder_access,
            commands::remove_folder,
            commands::decide,
            commands::undo,
            commands::stop_task,
            commands::retry_start,
            commands::answer_close,
            commands::set_close_window,
            commands::set_start_at_login,
            commands::set_start_in_tray,
            commands::set_notify_when_hidden,
            commands::set_mode,
            commands::mode_would_run,
            commands::folder_removal,
            commands::dismiss_bypass_ended,
            commands::quit_app,
            commands::set_commands,
            commands::processes,
            commands::process_output,
            commands::stop_process,
            commands::more_time,
            commands::to_background,
            commands::set_process_limit,
            commands::set_process_settings,
            commands::clear_process_logs,
            commands::open_process_log,
            commands::open_project_page,
            commands::mcp_config,
            commands::set_mcp_config,
            commands::mcp_servers,
            commands::reconnect_mcp_server,
            commands::set_attachment_settings,
            commands::rename_pairing,
            commands::todo_lists,
            commands::resume_task,
            commands::stop_call,
            commands::find_program,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let core = AppCore::new(data_dir(&handle), CoreOptions::default());
            if std::env::args().any(|a| a == AUTOSTART_FLAG) && core.start_in_tray() {
                handle
                    .state::<StartHidden>()
                    .0
                    .store(true, Ordering::SeqCst);
            }
            app.manage(core.clone());
            build_window(&handle)?;
            build_tray(&handle)?;
            let rx = core.subscribe();
            tauri::async_runtime::spawn(pump(handle.clone(), core.clone(), rx));
            tauri::async_runtime::spawn(async move {
                // A failure is kept in the core and shown by the window.
                let _ = core.start().await;
            });
            Ok(())
        })
        .on_window_event(on_window_event)
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(e) => {
            eprintln!("Galamay could not start its window: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            // Closing the last window does not quit; only Quit does.
            let quitting = app.state::<Arc<AppCore>>().is_quitting();
            if code.is_none() && !quitting {
                api.prevent_exit();
            }
        }
    });
}

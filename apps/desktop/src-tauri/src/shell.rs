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
    AppHandle, Manager as _, RunEvent, Runtime, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::broadcast;

use crate::autostart::{self, AUTOSTART_FLAG, Autostart};
use crate::commands::{self, Hub};
use crate::core::{AppCore, CoreOptions};
use crate::model::{EngineView, UiEvent};
use crate::notify::{self, NativeWords, Notified};
use crate::portable;
use crate::store::CloseWindow;
use crate::updates::{self, Updates};

/// The main window's label.
pub const MAIN: &str = "main";
const TRAY: &str = "galamay";
/// The environment variable that moves the data folder (used by the tests,
/// and by anyone who wants Galamay's data somewhere else).
pub const DATA_DIR_ENV: &str = "GALAMAY_DATA_DIR";
/// The command-line flag that does the same: `--data-dir=<folder>`.
pub const DATA_DIR_FLAG: &str = "--data-dir=";

/// Set by the window tests: the window is created far outside every monitor,
/// without taking the focus, out of the taskbar, and no tray icon is made, so
/// a test run never appears on the user's screen. It is honoured only with a
/// data folder that was given (as the tests always do), never in a normal
/// start, and only when its value is exactly `1`.
pub const OFFSCREEN_ENV: &str = "GALAMAY_TEST_OFFSCREEN";
/// Where such a window is put, in pixels on the virtual screen.
const OFFSCREEN_AT: f64 = -20_000.0;

pub(crate) fn offscreen() -> bool {
    offscreen_with(
        given_data_dir().is_some(),
        std::env::var_os(OFFSCREEN_ENV).as_deref(),
    )
}

fn offscreen_with(data_dir_given: bool, value: Option<&std::ffi::OsStr>) -> bool {
    data_dir_given && value.is_some_and(|v| v == "1")
}

#[cfg(test)]
mod offscreen_tests {
    use super::offscreen_with;
    use std::ffi::OsStr;

    #[test]
    fn the_test_switch_needs_a_given_data_folder_and_the_exact_value() {
        assert!(offscreen_with(true, Some(OsStr::new("1"))));
        assert!(!offscreen_with(false, Some(OsStr::new("1"))));
        assert!(!offscreen_with(true, None));
        assert!(!offscreen_with(true, Some(OsStr::new("0"))));
        assert!(!offscreen_with(true, Some(OsStr::new(""))));
        assert!(!offscreen_with(true, Some(OsStr::new("true"))));
    }
}

#[cfg(test)]
mod switch_tests {
    use super::*;

    const CHILD: &str = "GALAMAY_TEST_SHELL_CHILD";

    /// Does nothing in a usual run: the tests below start this test program
    /// again with a data folder given to it, which cannot be done to a
    /// running test.
    #[test]
    fn inside_a_process_with_a_data_folder() {
        let Ok(expect) = std::env::var(CHILD) else {
            return;
        };
        let (folder, off) = expect.split_once('|').unwrap();
        let folder = (!folder.is_empty()).then(|| PathBuf::from(folder));
        assert_eq!(given_data_dir(), folder);
        assert_eq!(offscreen(), off == "off");
        if off == "off" {
            // A test run shows no notification, so this returns at once.
            crate::notify::show_text("com.example.galamay.test", "1".into(), || {
                unreachable!("nothing was shown, so nothing was clicked")
            });
        }
    }

    /// Runs the test above with these variables and arguments.
    fn run(expect: &str, vars: &[(&str, &str)], args: &[&str]) {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "shell::switch_tests::inside_a_process_with_a_data_folder",
            "--exact",
        ])
        .env_remove(DATA_DIR_ENV)
        .env_remove(OFFSCREEN_ENV)
        .env(CHILD, expect)
        .envs(vars.iter().copied());
        if !args.is_empty() {
            cmd.arg("--").args(args);
        }
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
    }

    #[test]
    fn a_data_folder_is_taken_from_the_argument_and_then_from_the_variable() {
        run("from-variable|on", &[(DATA_DIR_ENV, "from-variable")], &[]);
        run(
            "from-argument|on",
            &[(DATA_DIR_ENV, "from-variable")],
            &["--data-dir=from-argument"],
        );
        // An empty variable gives none, and then the test switch is not
        // obeyed either.
        run("|on", &[(DATA_DIR_ENV, ""), (OFFSCREEN_ENV, "1")], &[]);
    }

    #[test]
    fn a_window_test_shows_nothing_on_the_screen() {
        run(
            "from-variable|off",
            &[(DATA_DIR_ENV, "from-variable"), (OFFSCREEN_ENV, "1")],
            &[],
        );
    }
}

#[cfg(test)]
mod page_tests {
    use super::allowed;

    #[test]
    fn only_the_apps_own_pages_load_in_the_window() {
        let ok = |u: &str| allowed(&tauri::Url::parse(u).unwrap());
        assert!(ok("tauri://localhost/index.html"));
        assert!(ok("http://tauri.localhost/index.html"));
        assert!(ok("https://tauri.localhost/"));
        for other in [
            "https://example.org/",
            "http://tauri.localhost.example.org/",
            "http://example.org/?tauri.localhost",
            "file:///C:/x.html",
            "data:text/html,x",
            "https://localhost:5179/",
            "http://localhost:5180/",
            "http://localhost/",
            "http://127.0.0.1:5179/",
            "ftp://tauri.localhost/",
        ] {
            assert!(!ok(other), "{other}");
        }
        // The page of a running `pnpm dev` loads in a debug build only.
        assert_eq!(ok("http://localhost:5179/"), cfg!(debug_assertions));
    }
}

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

/// The data folder: always its own folder for a portable copy, which keeps
/// the program guarded; else `--data-dir=`, then `GALAMAY_DATA_DIR`, then the
/// app's local data folder.
fn data_dir(app: &AppHandle) -> PathBuf {
    if let Some(p) = portable::folder().or_else(given_data_dir) {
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
pub fn page_ready<R: Runtime>(app: &AppHandle<R>) {
    if !app.state::<StartHidden>().0.swap(false, Ordering::SeqCst) {
        show_main(app);
    }
}

/// Shows, unminimizes and focuses the main window.
pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.show();
        let _ = w.unminimize();
        // A test run keeps the user's focus where it is.
        if !offscreen() {
            let _ = w.set_focus();
        }
    }
}

/// Hides the main window; the engine keeps running.
pub fn hide_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        let _ = w.hide();
    }
}

/// Quits: hides the window at once, stops the engine (letting a running
/// call finish and releasing the data folder), then exits.
pub fn quit<R: Runtime>(app: &AppHandle<R>) {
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
pub fn request_quit<R: Runtime>(app: &AppHandle<R>) {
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
    let builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Galamay")
        .inner_size(1120.0, 820.0)
        .min_inner_size(860.0, 600.0)
        // The page draws its own title bar; Windows still gives the window its
        // shadow, its edges to resize by, and its place in Win+arrow snapping.
        .decorations(false)
        .shadow(true)
        // Shown by the page once it has drawn, so it never flashes blank.
        .visible(false)
        .on_navigation(allowed)
        .on_new_window(|_, _| NewWindowResponse::Deny);
    let builder = if offscreen() {
        // Not hidden and not minimized: such a page may stop drawing, and the
        // tests take screenshots of it. (The window system drops a position
        // outside every monitor when it creates a window, so the window is
        // moved out below, before it is ever shown.)
        builder
            .focused(false)
            .focusable(false)
            .always_on_top(false)
            .skip_taskbar(true)
    } else {
        builder.center()
    };
    let builder = match portable::webview_folder() {
        Some(folder) => builder.data_directory(folder),
        None => builder,
    };
    let window = builder.build()?;
    if offscreen() {
        let _ = window.set_position(tauri::LogicalPosition::new(OFFSCREEN_AT, OFFSCREEN_AT));
    }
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

fn tray_menu<R: Runtime>(
    app: &AppHandle<R>,
    words: Option<&NativeWords>,
) -> tauri::Result<Menu<R>> {
    let (open, quit) = words.map_or(("Open Galamay", "Quit Galamay"), |w| (&w.open, &w.quit));
    let open = MenuItem::with_id(app, "open", open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    Menu::with_items(app, &[&open, &sep, &quit])
}

/// Puts the tray's menu and tooltip into the language the window shows.
pub async fn tray_words<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Arc<AppCore>>().inner().clone();
    if let Some(tray) = app.tray_by_id(TRAY) {
        if let Ok(menu) = tray_menu(app, core.native_words().as_ref()) {
            let _ = tray.set_menu(Some(menu));
        }
        tray_tip(&tray, &core).await;
    }
}

async fn tray_tip<R: Runtime>(tray: &tauri::tray::TrayIcon<R>, core: &AppCore) {
    let waiting = core.waiting().await;
    let running = core.running_processes().await;
    let mode = core.mode().await.ok();
    let words = core.native_words();
    let _ = tray.set_tooltip(Some(notify::tray_tip(
        waiting,
        mode,
        running,
        words.as_ref(),
    )));
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = tray_menu(app, None)?;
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

/// What an event asks of the app besides being told to the window.
#[derive(Debug, Default, PartialEq, Eq)]
struct Follow {
    /// Something waits for the user's answer now, or no longer does.
    approvals: bool,
    /// The tray's tooltip may say something else now.
    tip: bool,
    /// The start failed, which needs the user, even when Galamay started in
    /// the tray.
    failed: bool,
}

fn follow(e: &UiEvent) -> Follow {
    use galamay_engine::EngineEvent as E;
    let approvals = matches!(
        e,
        UiEvent::Engine {
            event: E::ApprovalPending { .. }
                | E::ApprovalClosed { .. }
                | E::PlanSubmitted { .. }
                | E::PlanClosed { .. }
        }
    );
    let tip = matches!(
        e,
        UiEvent::EngineState {
            engine: EngineView::Running
        } | UiEvent::Engine {
            event: E::ModeChanged { .. } | E::ProcessStarted { .. } | E::ProcessChanged { .. }
        }
    );
    let failed = matches!(
        e,
        UiEvent::EngineState {
            engine: EngineView::Failed { .. }
        }
    );
    Follow {
        approvals,
        tip: approvals || tip,
        failed,
    }
}

/// The notification an event brings while the window is hidden, and what a
/// click on it opens.
fn notice(e: &UiEvent, words: Option<&NativeWords>) -> Option<(String, UiEvent)> {
    match e {
        UiEvent::Engine {
            event: galamay_engine::EngineEvent::ProcessNotice { what, .. },
        } => Some((notify::process_text(what, words), UiEvent::ShowProcesses)),
        UiEvent::Engine {
            event: galamay_engine::EngineEvent::UnattendedNotice { what },
        } => Some((
            words.map_or_else(|| what.clone(), |w| w.schedule.clone()),
            UiEvent::ShowSchedules,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod follow_tests {
    use super::*;
    use galamay_engine::EngineEvent as E;
    use serde_json::json;

    fn event(event: E) -> UiEvent {
        UiEvent::Engine { event }
    }

    fn closed() -> UiEvent {
        event(E::ApprovalClosed { task: "t".into() })
    }

    fn mode() -> UiEvent {
        let (mode, by) = (
            galamay_engine::ApprovalMode::AcceptEdits,
            galamay_engine::ModeSource::App,
        );
        let previous = galamay_engine::ApprovalMode::Manual;
        event(E::ModeChanged { mode, previous, by })
    }

    #[test]
    fn what_waits_for_the_user_is_counted_again_and_the_tooltip_follows() {
        let (chat, seq) = ("c".to_owned(), 1);
        for e in [
            closed(),
            event(E::PlanClosed {
                chat,
                seq,
                approved: true,
            }),
        ] {
            let want = Follow {
                approvals: true,
                tip: true,
                failed: false,
            };
            assert_eq!(follow(&e), want, "{e:?}");
        }
        let running = UiEvent::EngineState {
            engine: EngineView::Running,
        };
        for e in [mode(), running] {
            let want = Follow {
                tip: true,
                ..Follow::default()
            };
            assert_eq!(follow(&e), want, "{e:?}");
        }
    }

    #[test]
    fn a_failed_start_asks_for_the_window_and_the_rest_for_nothing() {
        let failed: UiEvent = UiEvent::EngineState {
            engine: EngineView::Failed {
                kind: crate::model::FailureKind::DataFolder,
                message: "no".into(),
                detail: String::new(),
            },
        };
        assert!(follow(&failed).failed);
        let stopped = UiEvent::EngineState {
            engine: EngineView::Stopped,
        };
        for e in [stopped, UiEvent::Resync, event(E::ServersChanged {})] {
            assert_eq!(follow(&e), Follow::default(), "{e:?}");
            assert_eq!(notice(&e, None).map(|n| n.0), None);
        }
    }

    #[test]
    fn a_notice_opens_the_screen_it_is_about_and_speaks_the_windows_language() {
        let words = crate::notify::tests::words();
        let what = "It ended.".to_owned();
        let process = event(E::ProcessNotice {
            id: "p1".into(),
            what: what.clone(),
        });
        let schedule = event(E::UnattendedNotice { what });
        for (e, english, german, opens) in [
            (
                process,
                "A process started by the AI: It ended.",
                "Neues",
                "show_processes",
            ),
            (schedule, "It ended.", "Plan", "show_schedules"),
        ] {
            let (text, open) = notice(&e, None).unwrap();
            assert_eq!(text, english);
            assert_eq!(json!(open)["kind"], opens);
            assert_eq!(notice(&e, Some(&words)).unwrap().0, german);
        }
    }

    #[test]
    fn closing_the_window_does_what_settings_says_while_the_engine_runs() {
        use CloseWindow::{Ask, Quit, Tray};
        for setting in [Ask, Quit, Tray] {
            for listener in [true, false] {
                assert_eq!(on_close(false, setting, listener), OnClose::Quit);
            }
        }
        for listener in [true, false] {
            assert_eq!(on_close(true, Quit, listener), OnClose::RequestQuit);
            assert_eq!(on_close(true, Tray, listener), OnClose::Hide);
        }
        assert_eq!(on_close(true, Ask, true), OnClose::Ask);
        // No page that could ask.
        assert_eq!(on_close(true, Ask, false), OnClose::Hide);
    }
}

/// Forwards the core's events to the window and keeps the tray tooltip
/// saying whether anything waits for the user.
pub(crate) async fn pump<R: Runtime>(
    app: AppHandle<R>,
    core: Arc<AppCore>,
    mut rx: broadcast::Receiver<UiEvent>,
) {
    loop {
        let e = match rx.recv().await {
            Ok(e) => e,
            Err(broadcast::error::RecvError::Lagged(_)) => UiEvent::Resync,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        if let UiEvent::Engine {
            event: galamay_engine::EngineEvent::ModeChanged { mode, .. },
        } = &e
        {
            core.note_mode(*mode);
        }
        let follow = follow(&e);
        let notice = notice(&e, core.native_words().as_ref());
        app.state::<Hub>().send(e);
        if follow.failed {
            app.state::<StartHidden>().0.store(false, Ordering::SeqCst);
            show_main(&app);
        }
        if follow.tip
            && let Some(tray) = app.tray_by_id(TRAY)
        {
            tray_tip(&tray, &core).await;
        }
        if let Some((text, open)) = notice {
            let hidden = app
                .get_webview_window(MAIN)
                .is_some_and(|w| !w.is_visible().unwrap_or(true));
            if hidden && core.notify_when_hidden() {
                let shown = app.clone();
                notify::show_text(&app.config().identifier, text, move || {
                    show_main(&shown);
                    shown.state::<Hub>().send(open.clone());
                });
            }
        }
        if follow.approvals {
            let waiting = core.waiting().await;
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
                let text = notify::text(waiting, core.native_words().as_ref());
                notify::show_text(&app.config().identifier, text, move || {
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

/// What closing the window does.
#[derive(Debug, PartialEq, Eq)]
enum OnClose {
    /// Quit at once.
    Quit,
    /// Quit, or ask first when the AI's processes run.
    RequestQuit,
    /// Ask the user in the window.
    Ask,
    /// Hide the window; the engine keeps running.
    Hide,
}

/// `engine`: the engine may be running. `listener`: the page is there.
fn on_close(engine: bool, setting: CloseWindow, listener: bool) -> OnClose {
    match setting {
        // Nothing runs in the background, so closing the window quits.
        _ if !engine => OnClose::Quit,
        CloseWindow::Quit => OnClose::RequestQuit,
        // The question needs the page; without it the window is hidden.
        CloseWindow::Ask if listener => OnClose::Ask,
        CloseWindow::Ask | CloseWindow::Tray => OnClose::Hide,
    }
}

/// The user closed the window.
pub(crate) fn close_main<R: Runtime>(app: &AppHandle<R>, core: &AppCore) {
    let listener = app.state::<Hub>().has_listener();
    match on_close(core.engine_may_be_running(), core.close_window(), listener) {
        OnClose::Quit => quit(app),
        OnClose::RequestQuit => request_quit(app),
        OnClose::Ask => {
            show_main(app);
            core.ask_about_close();
        }
        OnClose::Hide => hide_main(app),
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
    close_main(app, &core);
}

/// Starts the app. Returns when the app exits.
pub fn run() {
    let context = tauri::generate_context!();
    let has_updates = updates::set_up(context.config());
    let mut builder = tauri::Builder::default()
        // Must come first: a second launch only brings this window forward.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_dialog::init());
    if has_updates {
        // Used from Rust only: the window has no permission for it.
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    let built = builder
        .manage(Updates::new(has_updates))
        .manage({
            let (name, args) = autostart::entry(
                portable::folder().or_else(given_data_dir).as_deref(),
                DATA_DIR_FLAG,
            );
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
            commands::unlock_pairing,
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
            commands::set_look,
            commands::language,
            commands::set_language,
            commands::use_language,
            commands::window_control,
            commands::update_state,
            commands::look_for_update,
            commands::install_update,
            commands::set_look_for_updates,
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
            commands::restart_process,
            commands::tell_about_process,
            commands::more_time,
            commands::to_background,
            commands::set_process_limit,
            commands::set_process_settings,
            commands::clear_process_logs,
            commands::open_process_log,
            commands::open_project_page,
            commands::open_newest_release,
            commands::mcp_config,
            commands::set_mcp_config,
            commands::mcp_servers,
            commands::reconnect_mcp_server,
            commands::prepare_sign_in,
            commands::start_sign_in,
            commands::cancel_sign_in,
            commands::sign_out_server,
            commands::set_attachment_settings,
            commands::web_settings,
            commands::set_web_settings,
            commands::set_safety_settings,
            commands::set_extra_tools,
            commands::capture_windows,
            commands::choose_window,
            commands::set_control_settings,
            commands::tool_server,
            commands::set_tool_server,
            commands::new_tool_server_port,
            commands::tool_server_token,
            commands::new_tool_server_token,
            commands::disconnect_program,
            commands::chat_access,
            commands::pending_plans,
            commands::site_sizes,
            commands::set_default_access,
            commands::set_chat_access,
            commands::set_chat_tools,
            commands::set_plan_mode,
            commands::answer_plan,
            commands::set_site_result_chars,
            commands::self_check,
            commands::probe_chat,
            crate::sites::sites_overview,
            crate::sites::open_site,
            commands::rename_pairing,
            commands::todo_lists,
            commands::resume_task,
            commands::stop_call,
            commands::find_program,
            commands::command_rules,
            commands::add_command_rule,
            commands::remove_command_rule,
            commands::allow_command_always,
            commands::set_workstyle_settings,
            commands::roles,
            commands::set_roles,
            commands::set_chat_role,
            commands::my_commands,
            commands::set_my_commands,
            commands::hooks,
            commands::set_hooks,
            commands::prompts,
            commands::set_prompts,
            commands::unattended,
            commands::save_schedule,
            commands::remove_schedule,
            commands::pause_schedule,
            commands::run_schedule_now,
            commands::set_away_updates,
            commands::set_may_ask,
            commands::set_takes_work,
            commands::skills,
            commands::open_skills_folder,
            commands::open_skill_folder,
            commands::user_instructions,
            commands::set_user_instructions,
            commands::open_user_instructions,
            commands::instruction_uses,
            commands::watches,
            commands::stop_watch,
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            let core = AppCore::new(
                data_dir(&handle),
                CoreOptions {
                    extras: Some(galamay_engine::ExtraBackends::system()),
                    ..CoreOptions::default()
                },
            );
            if std::env::args().any(|a| a == AUTOSTART_FLAG) && core.start_in_tray() {
                handle
                    .state::<StartHidden>()
                    .0
                    .store(true, Ordering::SeqCst);
            }
            app.manage(core.clone());
            build_window(&handle)?;
            if !offscreen() {
                build_tray(&handle)?;
            }
            let rx = core.subscribe();
            tauri::async_runtime::spawn(updates::keep_looking(handle.clone()));
            tauri::async_runtime::spawn(pump(handle.clone(), core.clone(), rx));
            tauri::async_runtime::spawn(async move {
                // A failure is kept in the core and shown by the window.
                let _ = core.start().await;
            });
            Ok(())
        })
        .on_window_event(on_window_event)
        .build(context);
    let app = match built {
        Ok(app) => app,
        Err(e) => {
            eprintln!("Galamay could not start its window: {e}");
            std::process::exit(1);
        }
    };
    app.run(|app, event| {
        // A click on the Dock icon while the window is closed.
        #[cfg(target_os = "macos")]
        if let RunEvent::Reopen { .. } = event {
            show_main(app);
        }
        #[cfg(target_os = "linux")]
        if matches!(event, RunEvent::Exit) {
            updates::on_exit(app);
        }
        if let RunEvent::ExitRequested { api, code, .. } = event {
            // Closing the last window does not quit; only Quit does.
            let quitting = app.state::<Arc<AppCore>>().is_quitting();
            if code.is_none() && !quitting {
                api.prevent_exit();
            }
        }
    });
}

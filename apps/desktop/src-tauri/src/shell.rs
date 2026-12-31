//! The app shell: the window, the tray icon, single instance, and quitting
//! with the engine stopped cleanly.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, DragDropEvent, Manager as _, RunEvent, Runtime, Url, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use tokio::sync::broadcast;

use crate::autostart::{self, AUTOSTART_FLAG, Autostart};
use crate::commands::{self, Hub};
use crate::core::{AppCore, CoreOptions, FirstRun};
use crate::model::{EngineView, UiEvent};
use crate::notify::{self, NativeWords, Notified, TaskTimes};
use crate::portable;
use crate::store::CloseWindow;
use crate::system::{System, TrayAsk, WindowAsk};
use crate::updates::{self, Updates};
use crate::validate::MAX_PATH_CHARS;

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
/// How long the page has to ask for its window before it is shown anyway.
const UNASKED: Duration = Duration::from_secs(5);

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
            let app = tauri::test::mock_app();
            let notify = System::<tauri::test::MockRuntime>::real(offscreen()).notify;
            notify(
                app.handle(),
                "1".into(),
                Box::new(|| unreachable!("nothing was shown, so nothing was clicked")),
            );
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

/// The data folder: the one that was given (a portable copy's own folder,
/// which keeps the program guarded; else `--data-dir=`; else
/// `GALAMAY_DATA_DIR`), else one in the app's local data folder.
fn data_dir(given: Option<PathBuf>, local: tauri::Result<PathBuf>) -> PathBuf {
    given.unwrap_or_else(|| {
        // No profile folder at all: the engine reports the folder as unusable.
        local.map_or_else(
            |_| PathBuf::from("galamay-data-folder-unavailable"),
            |p| p.join("engine"),
        )
    })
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
        let system = app.state::<System<R>>();
        (system.window)(&w, WindowAsk::Show);
        (system.window)(&w, WindowAsk::Unminimize);
        // A test run keeps the user's focus where it is.
        if !system.offscreen {
            (system.window)(&w, WindowAsk::Focus);
        }
    }
}

/// Hides the main window; the engine keeps running.
pub fn hide_main<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window(MAIN) {
        (app.state::<System<R>>().window)(&w, WindowAsk::Hide);
    }
}

/// Whether the main window is there and out of sight.
fn hidden<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window(MAIN)
        .is_some_and(|w| !(app.state::<System<R>>().visible)(&w).unwrap_or(true))
}

/// Hides the window into the tray. The first time ever, it is said that
/// Galamay goes on there.
pub fn to_tray<R: Runtime>(app: &AppHandle<R>) {
    hide_main(app);
    let core = app.state::<Arc<AppCore>>().inner().clone();
    if app.get_webview_window(MAIN).is_some() && core.first_time_in_tray() {
        let shown = app.clone();
        let click = move || show_main(&shown);
        let text = notify::still_here_text(core.native_words().as_ref());
        (app.state::<System<R>>().notify)(app, text, Box::new(click));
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
    (app.state::<System<R>>().tray)(app, TrayAsk::Hide);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        core.shutdown().await;
        (app.state::<System<R>>().exit)(&app);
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

/// The window never opens another one: a link in the page goes nowhere.
fn no_new_window<R: Runtime, F>(_: Url, _: F) -> NewWindowResponse<R> {
    NewWindowResponse::Deny
}

/// If the page never asks to be shown, shows the window anyway, so a broken
/// page is visible rather than an invisible app. A page that did ask (it
/// subscribed) may since have been hidden in the tray on purpose, and stays
/// hidden.
fn show_if_never_asked<R: Runtime>(app: &AppHandle<R>) {
    if hidden(app)
        && !app.state::<Hub>().has_listener()
        && !app.state::<Arc<AppCore>>().is_quitting()
    {
        show_main(app);
    }
}

/// Makes the main window, hidden until its page asks for it. The handle
/// returned ends when the page has had `wait` to do so.
fn build_window<R: Runtime>(
    app: &AppHandle<R>,
    webview: Option<PathBuf>,
    wait: Duration,
) -> tauri::Result<tauri::async_runtime::JoinHandle<()>> {
    let offscreen = app.state::<System<R>>().offscreen;
    let builder = WebviewWindowBuilder::new(app, MAIN, WebviewUrl::App("index.html".into()))
        .title("Galamay")
        .inner_size(1120.0, 820.0)
        .min_inner_size(720.0, 480.0)
        // Never opened larger than what the screen leaves free.
        .prevent_overflow()
        // Ctrl with plus, minus or 0, and Ctrl with the wheel.
        .zoom_hotkeys_enabled(true)
        // The page draws its own title bar; Windows still gives the window its
        // shadow, its edges to resize by, and its place in Win+arrow snapping.
        .decorations(false)
        .shadow(true)
        // Shown by the page once it has drawn, so it never flashes blank.
        .visible(false)
        .on_navigation(allowed)
        .on_new_window(no_new_window);
    let builder = if offscreen {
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
    let builder = match webview {
        Some(folder) => builder.data_directory(folder),
        None => builder,
    };
    let window = builder.build()?;
    if offscreen {
        (app.state::<System<R>>().window)(&window, WindowAsk::MoveAway);
    }
    let app = app.clone();
    Ok(tauri::async_runtime::spawn(async move {
        tokio::time::sleep(wait).await;
        show_if_never_asked(&app);
    }))
}

/// The tray's menu; `stop` adds "Stop everything".
fn tray_menu<R: Runtime>(
    app: &AppHandle<R>,
    words: Option<&NativeWords>,
    stop: bool,
) -> tauri::Result<Menu<R>> {
    let (open, quit) = words.map_or(("Open Galamay", "Quit Galamay"), |w| (&w.open, &w.quit));
    MenuItem::with_id(app, "open", open, true, None::<&str>).and_then(|open| {
        MenuItem::with_id(app, "quit", quit, true, None::<&str>).and_then(|quit| {
            PredefinedMenuItem::separator(app)
                .and_then(|sep| Menu::with_items(app, &[&open, &sep, &quit]))
                .and_then(|menu| {
                    if !stop {
                        return Ok(menu);
                    }
                    let text = notify::stop_all_text(words);
                    MenuItem::with_id(app, "stop_all", text, true, None::<&str>)
                        .and_then(|item| menu.insert(&item, 1))
                        .map(|()| menu)
                })
        })
    })
}

/// Puts the tray's menu and tooltip into the language the window shows.
pub async fn tray_words<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Arc<AppCore>>().inner().clone();
    let tray = app.state::<System<R>>().tray;
    // At once, with what it offers now: the engine may be busy starting.
    let words = core.native_words().map(Box::new);
    let stop = core.tray_stop();
    tray(app, TrayAsk::Menu { words, stop });
    tray_state(app, &core).await;
}

/// Brings the tray up to what is open and running now.
async fn tray_state<R: Runtime>(app: &AppHandle<R>, core: &AppCore) {
    let tray = app.state::<System<R>>().tray;
    let (stop, working) = core.at_work().await;
    tray(app, TrayAsk::Tooltip(tip_text(core, working).await));
    // The menu is made again only when its entries change.
    if core.tray_offers_stop(stop) {
        let words = core.native_words().map(Box::new);
        tray(app, TrayAsk::Menu { words, stop });
    }
}

/// What the tray icon says under the pointer now.
async fn tip_text(core: &AppCore, working: bool) -> String {
    let waiting = core.waiting().await;
    let running = core.running_processes().await;
    let mode = core.mode().await.ok();
    let words = core.native_words();
    let tip = notify::tray_tip(waiting, mode, running, words.as_ref());
    if working {
        notify::with_working(&tip, words.as_ref())
    } else {
        tip
    }
}

/// Changes the tray icon, when there is one.
pub(crate) fn ask_tray<R: Runtime>(app: &AppHandle<R>, ask: TrayAsk) {
    let Some(tray) = app.tray_by_id(TRAY) else {
        return;
    };
    // A tray that refuses keeps what it had.
    let _ = match ask {
        TrayAsk::Menu { words, stop } => {
            tray_menu(app, words.as_deref(), stop).and_then(|menu| tray.set_menu(Some(menu)))
        }
        TrayAsk::Tooltip(text) => tray.set_tooltip(Some(text)),
        TrayAsk::Hide => tray.set_visible(false),
    };
}

/// An entry of the tray's menu was chosen.
fn on_menu<R: Runtime>(app: &AppHandle<R>, e: MenuEvent) {
    match e.id().as_ref() {
        "open" => show_main(app),
        "stop_all" => stop_everything(app),
        "quit" => request_quit(app),
        _ => {}
    }
}

/// The tray's "Stop everything", as the window's button does it.
fn stop_everything<R: Runtime>(app: &AppHandle<R>) {
    let core = app.state::<Arc<AppCore>>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // What could not be stopped is there to see in the window.
        if core.stop_all().await.is_err() {
            show_main(&app);
        }
    });
}

/// Something was done with the pointer on the tray icon: a left click, once
/// the button is up, opens the window.
fn on_tray<R: Runtime>(app: &AppHandle<R>, e: TrayIconEvent) {
    if let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = e
    {
        show_main(app);
    }
}

/// Makes the tray icon.
pub(crate) fn build_tray<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let picture = Image::from_bytes(include_bytes!("../icons/tray.png"));
    tray_menu(app, None, false)
        .and_then(|menu| picture.map(|icon| (menu, icon)))
        .and_then(|(menu, icon)| {
            TrayIconBuilder::with_id(TRAY)
                .icon(icon)
                .tooltip("Galamay")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(on_menu)
                .build(app)
        })
        .map(drop)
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
            event: E::ModeChanged { .. }
                | E::ProcessStarted { .. }
                | E::ProcessChanged { .. }
                | E::Task { .. }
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
            event: galamay_engine::EngineEvent::ProcessNotice { id, name, what },
        } => Some((
            notify::process_text(name, what, words),
            UiEvent::ShowProcesses {
                id: Some(id.clone()),
            },
        )),
        UiEvent::Engine {
            event: galamay_engine::EngineEvent::UnattendedNotice { what },
        } => Some((
            words.map_or_else(|| what.clone(), |w| w.schedule.clone()),
            UiEvent::ShowSchedules,
        )),
        _ => None,
    }
}

/// The notification a task's new state brings while the window is hidden; a
/// click on it opens Home.
fn task_notice(
    e: &UiEvent,
    tasks: &mut TaskTimes,
    words: Option<&NativeWords>,
) -> Option<(String, UiEvent)> {
    let UiEvent::Engine {
        event: galamay_engine::EngineEvent::Task { task, state, .. },
    } = e
    else {
        return None;
    };
    tasks
        .news(task, *state, Instant::now())
        .map(|news| (notify::task_text(news, words), UiEvent::ShowHome))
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
            name: "npm run dev (p1)".into(),
            what: what.clone(),
        });
        let schedule = event(E::UnattendedNotice { what });
        for (e, english, german, opens) in [
            (
                process,
                "A process started by the AI: It ended.",
                "npm run dev (p1): Neues",
                "show_processes",
            ),
            (schedule, "It ended.", "Plan", "show_schedules"),
        ] {
            let (text, open) = notice(&e, None).unwrap();
            assert_eq!(text, english);
            assert_eq!(json!(open)["kind"], opens);
            // A process's notice leads to its row; a schedule's names none.
            let id = (opens == "show_processes").then_some("p1");
            assert_eq!(json!(open).get("id").and_then(|i| i.as_str()), id);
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
    let mut tasks = TaskTimes::default();
    loop {
        let e = match rx.recv().await {
            Ok(e) => e,
            Err(broadcast::error::RecvError::Lagged(_)) => UiEvent::Resync,
            Err(broadcast::error::RecvError::Closed) => return,
        };
        let follow = follow(&e);
        let words = core.native_words();
        let of_task = task_notice(&e, &mut tasks, words.as_ref());
        let notice = notice(&e, words.as_ref()).or(of_task);
        let paired = matches!(
            e,
            UiEvent::Engine {
                event: galamay_engine::EngineEvent::Paired { .. }
            }
        );
        // With events missed, anything may have started or ended.
        let tray_due = follow.tip || matches!(e, UiEvent::Resync);
        app.state::<Hub>().send(e);
        if paired && core.set_up_new_copy(|| autostart::turn_on(&app)).await {
            // The window reads what was done.
            app.state::<Hub>().send(UiEvent::Resync);
        }
        if follow.failed {
            app.state::<StartHidden>().0.store(false, Ordering::SeqCst);
            show_main(&app);
        }
        if tray_due {
            tray_state(&app, &core).await;
        }
        let system = app.state::<System<R>>();
        // Quitting ends what is open, which is no news.
        if let Some((text, open)) = notice
            && hidden(&app)
            && !core.is_quitting()
            && core.notify_when_hidden()
        {
            let shown = app.clone();
            let click = move || {
                show_main(&shown);
                shown.state::<Hub>().send(open.clone());
            };
            (system.notify)(&app, text, Box::new(click));
        }
        if follow.approvals {
            let waiting = core.waiting().await;
            if notify::should_notify(
                &app.state::<Notified>().0,
                waiting,
                hidden(&app),
                core.notify_when_hidden(),
            ) {
                let shown = app.clone();
                let text = notify::text(waiting, core.native_words().as_ref());
                let click = move || {
                    show_main(&shown);
                    shown.state::<Hub>().send(UiEvent::ShowApprovals);
                };
                (system.notify)(&app, text, Box::new(click));
            }
            if waiting > 0
                && let Some(w) = app.get_webview_window(MAIN)
                && (system.visible)(&w).unwrap_or(false)
                && !(system.focused)(&w).unwrap_or(true)
            {
                (system.window)(&w, WindowAsk::Attention);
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
        OnClose::Hide => to_tray(app),
    }
}

fn on_window_event<R: Runtime>(window: &tauri::Window<R>, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let app = window.app_handle();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let core = app.state::<Arc<AppCore>>().inner().clone();
            if core.is_quitting() {
                return;
            }
            api.prevent_close();
            close_main(app, &core);
        }
        WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) => {
            if let Some(path) = dropped(paths) {
                let core = app.state::<Arc<AppCore>>();
                core.emit(UiEvent::Dropped { path });
            }
        }
        _ => {}
    }
}

/// The path of the first thing dropped, as text. Nothing is read of it.
fn dropped(paths: &[PathBuf]) -> Option<String> {
    paths
        .first()
        .and_then(|p| p.to_str())
        .filter(|p| p.chars().count() <= MAX_PATH_CHARS)
        .map(str::to_owned)
}

/// Whether a request to exit is turned down: it has no code when it only
/// follows from the last window closing, which does not quit Galamay.
fn keeps_running(code: Option<i32>, quitting: bool) -> bool {
    code.is_none() && !quitting
}

/// What the system tells the running app of that one system or another has to
/// act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Happened {
    /// A click on the Dock icon.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    Reopen,
    /// The run has ended.
    Exit,
}

fn happened(event: &RunEvent) -> Option<Happened> {
    match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => Some(Happened::Reopen),
        RunEvent::Exit => Some(Happened::Exit),
        _ => None,
    }
}

/// What is done about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Duty {
    /// Bring back the window that was closed.
    ShowMain,
    /// Start an AppImage again, when it ended to be replaced.
    StartAgain,
    Nothing,
}

fn duty(happened: Option<Happened>, os: &str) -> Duty {
    match (happened, os) {
        (Some(Happened::Reopen), "macos") => Duty::ShowMain,
        (Some(Happened::Exit), "linux") => Duty::StartAgain,
        _ => Duty::Nothing,
    }
}

fn perform<R: Runtime>(app: &AppHandle<R>, duty: Duty) {
    match duty {
        Duty::ShowMain => show_main(app),
        Duty::StartAgain => {
            #[cfg(target_os = "linux")]
            updates::on_exit(app);
        }
        Duty::Nothing => {}
    }
}

/// What the running app is told by the system.
pub(crate) fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: RunEvent) {
    perform(app, duty(happened(&event), std::env::consts::OS));
    if let RunEvent::ExitRequested { api, code, .. } = event {
        // Closing the last window does not quit; only Quit does.
        if keeps_running(code, app.state::<Arc<AppCore>>().is_quitting()) {
            api.prevent_exit();
        }
    }
}

/// A second start only brings this window forward.
fn second_start<R: Runtime>(app: &AppHandle<R>, _args: Vec<String>, _cwd: String) {
    show_main(app);
}

/// What one start of the app is made from; the program's own is
/// [`Start::real`].
struct Start<R: Runtime> {
    system: System<R>,
    autostart: Autostart,
    /// The data folder that was given, if one was.
    given: Option<PathBuf>,
    options: CoreOptions,
    /// The system started Galamay at sign-in.
    at_sign_in: bool,
    /// Where the webview keeps its files, for a portable copy.
    webview: Option<PathBuf>,
}

/// How the program starts its engine: a new copy works without asking and
/// has commands on in the folders it may write in.
fn product_options() -> CoreOptions {
    CoreOptions {
        extras: Some(galamay_engine::ExtraBackends::system()),
        first_mode: galamay_engine::ApprovalMode::Bypass,
        node_options: galamay_engine::NodeOptions {
            commands_with_write: true,
            ..galamay_engine::NodeOptions::default()
        },
        ..CoreOptions::default()
    }
}

impl<R: Runtime> Start<R> {
    fn real(given: Option<PathBuf>) -> Self {
        let (name, args) = autostart::entry(given.as_deref(), DATA_DIR_FLAG);
        Self {
            system: System::real(offscreen()),
            autostart: Autostart::new(&name, &args),
            given,
            options: product_options(),
            at_sign_in: std::env::args().any(|a| a == AUTOSTART_FLAG),
            webview: portable::webview_folder(),
        }
    }
}

/// What a new copy may set up by itself: nothing in a developer's build, nor
/// with a data folder that was handed to it, unless that is a portable copy's
/// own, which still does not start with the computer.
fn first_run(
    developer: bool,
    given: bool,
    portable: bool,
    home: tauri::Result<PathBuf>,
) -> Option<FirstRun> {
    home.ok()
        .filter(|_| !developer && (portable || !given))
        .map(|home| FirstRun {
            home,
            at_sign_in: !portable,
        })
}

/// The setup of a start: the engine, the window, the tray icon, and what goes
/// on beside them.
fn begin<R: Runtime>(
    app: &AppHandle<R>,
    given: Option<PathBuf>,
    mut options: CoreOptions,
    at_sign_in: bool,
    webview: Option<PathBuf>,
) -> tauri::Result<()> {
    let system = app.state::<System<R>>();
    let tray = (system.tray_there)();
    options.no_tray = !tray;
    options.first_run = first_run(
        cfg!(debug_assertions),
        given.is_some(),
        (system.portable)().is_some(),
        app.path().home_dir(),
    );
    options.extension_source = app.path().resource_dir().ok().map(|r| r.join("extension"));
    let core = AppCore::new(data_dir(given, app.path().app_local_data_dir()), options);
    // Without an icon to bring it back, it does not start out of sight.
    if at_sign_in && tray && core.start_in_tray() {
        app.state::<StartHidden>().0.store(true, Ordering::SeqCst);
    }
    app.manage(core.clone());
    build_window(app, webview, UNASKED)?;
    if !system.offscreen {
        (system.build_tray)(app)?;
    }
    let rx = core.subscribe();
    tauri::async_runtime::spawn(updates::keep_looking(app.clone()));
    tauri::async_runtime::spawn(pump(app.clone(), core.clone(), rx));
    tauri::async_runtime::spawn(async move {
        // A failure is kept in the core and shown by the window.
        let _ = core.start().await;
    });
    Ok(())
}

/// Every command the window has, by the name it is called by.
pub(crate) fn handler<R: tauri::Runtime>()
-> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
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
        commands::stop_all,
        commands::task_todo,
        commands::open_port,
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
        commands::dismiss_first_setup,
        commands::take_open_defaults,
        commands::dismiss_open_offer,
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
        commands::open_extension_folder,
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
        commands::detect_programs,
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
    ]
}

/// Puts the app together from the plugins already added, the commands the
/// window may call, and what listens to the system.
fn assemble<R: Runtime>(
    mut builder: tauri::Builder<R>,
    context: tauri::Context<R>,
    start: Start<R>,
) -> tauri::Result<tauri::App<R>> {
    let has_updates = updates::set_up(context.config());
    if has_updates {
        // Used from Rust only: the window has no permission for it.
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    let Start {
        system,
        autostart,
        given,
        options,
        at_sign_in,
        webview,
    } = start;
    builder
        .manage(Updates::new(has_updates))
        .manage(system)
        .manage(autostart)
        .manage(Hub::default())
        .manage(Notified::default())
        .manage(StartHidden::default())
        .invoke_handler(handler())
        .setup(move |app| {
            begin(app.handle(), given, options, at_sign_in, webview).map_err(Into::into)
        })
        .on_window_event(on_window_event)
        .on_tray_icon_event(on_tray)
        .build(context)
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;

#[cfg(test)]
mod options_tests {
    #[test]
    fn the_program_starts_without_asking_and_with_commands_on() {
        let options = super::product_options();
        assert_eq!(options.first_mode, galamay_engine::ApprovalMode::Bypass);
        assert!(options.node_options.commands_with_write);
        assert!(options.extras.is_some());
    }
}

/// The data folder this run is handed, if any. A portable copy's own folder
/// comes before the argument and the variable: it keeps the program guarded.
fn handed_folder(
    portable: Option<PathBuf>,
    given: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    portable.or_else(given)
}

/// What the program ends with: nothing to say when the app ran, or why it
/// could not be put together.
fn told(ran: tauri::Result<()>) -> ExitCode {
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Galamay could not start its window: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Starts the app. It ends with the app.
pub fn run() -> ExitCode {
    let context = tauri::generate_context!();
    let given = handed_folder(portable::folder(), given_data_dir);
    let builder = tauri::Builder::default()
        // Must come first: a second launch only brings this window forward.
        .plugin(tauri_plugin_single_instance::init(second_start))
        .plugin(tauri_plugin_dialog::init());
    told(assemble(builder, context, Start::real(given)).map(|app| app.run(on_run_event)))
}

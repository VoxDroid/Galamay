//! The shell on the mock runtime: what the user's clicks, the tray, the
//! system and the engine's events make the app do. The calls to the system
//! only write down what was asked (see `fakes`).

use std::path::Path;
use std::sync::atomic::Ordering;

use serde_json::json;
use tauri::menu::MenuId;
use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::tray::TrayIconId;
use tokio::sync::broadcast;

use super::*;
use crate::common::{self, Env};
use crate::fakes::{self, Asked, Fakes, Mock, options, until};
use crate::model::{DecideInput, ShownCall};

#[path = "shell_next_tests.rs"]
mod next;

fn show() -> Vec<Asked> {
    [WindowAsk::Show, WindowAsk::Unminimize, WindowAsk::Focus]
        .map(Asked::Window)
        .to_vec()
}

fn hide() -> Asked {
    Asked::Window(WindowAsk::Hide)
}

fn running(m: &Mock) {
    tauri::async_runtime::block_on(m.core.start()).unwrap();
}

#[test]
fn the_data_folder_is_the_one_given_and_else_one_of_the_apps_own() {
    let given = PathBuf::from("given");
    let local = || Ok(PathBuf::from("local"));
    assert_eq!(data_dir(Some(given.clone()), local()), given);
    assert_eq!(data_dir(None, local()), Path::new("local").join("engine"));
    // With no profile folder the engine is given a name it reports as
    // unusable, rather than some other folder.
    assert_eq!(
        data_dir(None, Err(tauri::Error::FailedToReceiveMessage)),
        PathBuf::from("galamay-data-folder-unavailable")
    );
}

#[test]
fn showing_and_hiding_ask_the_window_and_without_one_ask_nothing() {
    let m = Mock::new();
    let app = m.app.handle();
    show_main(app);
    hide_main(app);
    assert!(!hidden(app), "there is nothing to be hidden");
    assert_eq!(m.fakes.take(), []);
    let _view = m.window();
    show_main(app);
    assert_eq!(m.fakes.take(), show());
    second_start(app, vec!["galamay".into()], String::new());
    assert_eq!(m.fakes.take(), show());
    hide_main(app);
    assert_eq!(m.fakes.take(), [hide()]);
    for (visible, want) in [(Some(false), true), (Some(true), false), (None, false)] {
        m.fakes.answers().visible = visible;
        assert_eq!(hidden(app), want, "{visible:?}");
    }
}

#[test]
fn a_test_window_is_shown_without_taking_the_focus() {
    let fakes = Fakes::default();
    let app = mock_builder()
        .manage(fakes.clone())
        .manage(System {
            offscreen: true,
            ..fakes::system::<MockRuntime>()
        })
        .build(mock_context(noop_assets()))
        .unwrap();
    let handle = tauri::async_runtime::block_on(async {
        build_window(app.handle(), Some(PathBuf::from("webview")), Duration::ZERO)
    })
    .unwrap();
    // It is moved out before it is ever shown.
    assert_eq!(fakes.asked(), [Asked::Window(WindowAsk::MoveAway)]);
    app.manage(Hub::default());
    // The app records a new installation in its data folder.
    let data = tempfile::tempdir().unwrap();
    app.manage(AppCore::new(data.path(), options()));
    tauri::async_runtime::block_on(handle).unwrap();
    fakes.take();
    show_main(app.handle());
    assert_eq!(
        fakes.asked(),
        [WindowAsk::Show, WindowAsk::Unminimize].map(Asked::Window)
    );
}

#[test]
fn the_page_is_shown_when_it_asks_unless_galamay_started_in_the_tray() {
    let m = Mock::new();
    let app = m.app.handle();
    let _view = m.window();
    app.state::<StartHidden>().0.store(true, Ordering::SeqCst);
    page_ready(app);
    assert_eq!(m.fakes.take(), [], "it stays in the tray");
    // A page that asks again, after a reload, is shown.
    page_ready(app);
    assert_eq!(m.fakes.take(), show());
}

#[test]
fn a_window_the_page_never_asks_for_is_shown_after_a_while() {
    // Whether the system says it is visible, a page listens, Galamay quits.
    for (visible, listening, quitting, shown) in [
        (Some(false), false, false, true),
        (Some(true), false, false, false),
        (None, false, false, false),
        (Some(false), true, false, false),
        (Some(false), false, true, false),
    ] {
        let m = Mock::new();
        m.fakes.answers().visible = visible;
        if quitting {
            tauri::async_runtime::block_on(m.core.shutdown());
        }
        let app = m.app.handle();
        // The page listens before there is a window, so that the wait cannot
        // end before it does. It is told to stay hidden, or listening alone
        // would show it.
        if listening {
            let channel = tauri::ipc::Channel::<UiEvent>::new(|_| Ok(()));
            app.state::<StartHidden>().0.store(true, Ordering::SeqCst);
            commands::subscribe(app.clone(), app.state(), channel);
        }
        let waiting = tauri::async_runtime::block_on(async {
            build_window(app, None, Duration::from_millis(20))
        })
        .unwrap();
        tauri::async_runtime::block_on(waiting).unwrap();
        let want = if shown { show() } else { vec![] };
        assert_eq!(m.fakes.take(), want, "{visible:?} {listening} {quitting}");
    }
}

#[test]
fn a_second_window_of_the_same_name_is_not_made() {
    let m = Mock::new();
    let _view = m.window();
    let again = tauri::async_runtime::block_on(async {
        build_window(m.app.handle(), None, Duration::ZERO)
    });
    assert!(again.is_err());
}

#[test]
fn a_link_in_the_page_opens_no_window() {
    let url = Url::parse("https://example.org/").unwrap();
    assert!(matches!(
        no_new_window::<MockRuntime, ()>(url, ()),
        NewWindowResponse::Deny
    ));
}

#[test]
fn the_tray_menu_opens_and_quits() {
    let m = Mock::new();
    running(&m);
    let app = m.app.handle();
    let _view = m.window();
    let choose = |id: &str| {
        on_menu(
            app,
            MenuEvent {
                id: MenuId::new(id),
            },
        );
    };
    choose("open");
    assert_eq!(m.fakes.take(), show());
    choose("something else");
    assert_eq!(m.fakes.take(), []);
    assert!(!m.core.is_quitting());
    choose("quit");
    assert!(until(|| m.fakes.asked().contains(&Asked::Exit)));
    assert!(m.core.is_quitting());
    assert!(!m.core.engine_may_be_running(), "stopped before the exit");
    assert_eq!(
        m.fakes.take(),
        [hide(), Asked::Tray(TrayAsk::Hide), Asked::Exit]
    );
    // Asked again while it quits: nothing more happens.
    choose("quit");
    quit(app);
    assert_eq!(m.fakes.take(), []);
}

#[test]
fn a_left_click_on_the_tray_icon_opens_the_window_once_the_button_is_up() {
    let m = Mock::new();
    let app = m.app.handle();
    let _view = m.window();
    let click = |button, button_state| {
        on_tray(
            app,
            TrayIconEvent::Click {
                id: TrayIconId::new(TRAY),
                position: tauri::PhysicalPosition::new(0.0, 0.0),
                rect: tauri::Rect::default(),
                button,
                button_state,
            },
        );
        m.fakes.take()
    };
    assert_eq!(click(MouseButton::Left, MouseButtonState::Up), show());
    assert_eq!(click(MouseButton::Left, MouseButtonState::Down), []);
    assert_eq!(click(MouseButton::Right, MouseButtonState::Up), []);
    on_tray(
        app,
        TrayIconEvent::Leave {
            id: TrayIconId::new(TRAY),
            position: tauri::PhysicalPosition::new(0.0, 0.0),
            rect: tauri::Rect::default(),
        },
    );
    assert_eq!(m.fakes.take(), []);
}

/// The menu is a list in memory until a tray icon holds it; elsewhere than on
/// Windows it needs the desktop's own library on the main thread.
#[cfg(windows)]
#[test]
fn the_tray_menu_is_in_the_windows_language() {
    use tauri::menu::MenuItemKind;
    let m = Mock::new();
    let entries = |words: Option<&NativeWords>| {
        tray_menu(m.app.handle(), words, false)
            .unwrap()
            .items()
            .unwrap()
            .iter()
            .map(|item| match item {
                MenuItemKind::MenuItem(i) => (i.id().0.clone(), i.text().unwrap()),
                _ => (String::new(), String::new()),
            })
            .collect::<Vec<_>>()
    };
    let entry = |id: &str, text: &str| (id.to_owned(), text.to_owned());
    assert_eq!(
        entries(None),
        [
            entry("open", "Open Galamay"),
            entry("", ""),
            entry("quit", "Quit Galamay")
        ]
    );
    let words = crate::notify::tests::words();
    assert_eq!(
        entries(Some(&words)),
        [
            entry("open", &words.open),
            entry("", ""),
            entry("quit", &words.quit)
        ]
    );
}

#[test]
fn without_a_tray_icon_nothing_is_made_of_what_is_asked_of_it() {
    let m = Mock::new();
    for ask in [
        TrayAsk::Menu {
            words: None,
            stop: false,
        },
        TrayAsk::Tooltip("Galamay".into()),
        TrayAsk::Hide,
    ] {
        ask_tray(m.app.handle(), ask);
    }
    assert!(m.app.tray_by_id(TRAY).is_none());
}

/// Makes a real tray icon, so only on a machine that is thrown away.
#[test]
#[ignore = "real desktop"]
fn the_tray_icon_is_made_on_a_real_desktop_and_takes_words_and_a_tooltip() -> Result<(), String> {
    if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() != Ok("1") {
        return Err("needs GALAMAY_REAL_DESKTOP=1".into());
    }
    let m = Mock::new();
    let app = m.app.handle();
    build_tray(app).map_err(|e| e.to_string())?;
    let words = Some(Box::new(crate::notify::tests::words()));
    ask_tray(app, TrayAsk::Menu { words, stop: true });
    ask_tray(app, TrayAsk::Tooltip("Galamay".into()));
    ask_tray(app, TrayAsk::Hide);
    assert!(app.tray_by_id(TRAY).is_some());
    Ok(())
}

#[test]
fn the_tray_follows_the_language_of_the_window() {
    let m = Mock::new();
    running(&m);
    let words = crate::notify::tests::words();
    tauri::async_runtime::block_on(async {
        m.core.use_language("de".into(), Some(words.clone())).await;
        tray_words(m.app.handle()).await;
    });
    let asked = m.fakes.take();
    let menu = TrayAsk::Menu {
        words: Some(Box::new(words.clone())),
        stop: false,
    };
    assert_eq!(asked[0], Asked::Tray(menu));
    let tip = notify::tray_tip(
        0,
        Some(galamay_engine::ApprovalMode::Manual),
        0,
        Some(&words),
    );
    assert_eq!(asked[1], Asked::Tray(TrayAsk::Tooltip(tip)));
}

/// Runs the pump over these events and returns once it has taken them all.
fn pumped(m: &Mock, events: Vec<UiEvent>) {
    let (tx, rx) = broadcast::channel(events.len() + 1);
    for e in events {
        tx.send(e).unwrap();
    }
    drop(tx);
    tauri::async_runtime::block_on(pump(m.app.handle().clone(), m.core.clone(), rx));
}

fn notice_of_a_process() -> UiEvent {
    UiEvent::Engine {
        event: galamay_engine::EngineEvent::ProcessNotice {
            id: "p1".into(),
            name: "p1".into(),
            what: "It ended.".into(),
        },
    }
}

#[test]
fn a_notice_is_shown_only_while_the_window_is_hidden_and_the_user_lets_it() {
    let m = Mock::new();
    let told = m.listen();
    let _view = m.window();
    let shown = |m: &Mock| {
        m.fakes
            .take()
            .into_iter()
            .filter(|a| matches!(a, Asked::Notify(_)))
            .count()
    };
    m.fakes.answers().visible = Some(true);
    pumped(&m, vec![notice_of_a_process()]);
    assert_eq!(shown(&m), 0, "the window shows it itself");
    m.fakes.answers().visible = Some(false);
    m.core.set_notify_when_hidden(false).unwrap();
    pumped(&m, vec![notice_of_a_process()]);
    assert_eq!(shown(&m), 0);
    m.core.set_notify_when_hidden(true).unwrap();
    pumped(&m, vec![notice_of_a_process()]);
    assert_eq!(
        m.fakes.take(),
        [Asked::Notify(
            "A process started by the AI: It ended.".into()
        )]
    );
    // A click on it opens the window at the processes.
    told.lock().unwrap().clear();
    m.fakes.click(0);
    assert_eq!(m.fakes.take(), show());
    assert_eq!(*told.lock().unwrap(), ["show_processes"]);
}

#[test]
fn a_change_of_mode_is_noted_and_the_tooltip_says_it() {
    let m = Mock::new();
    running(&m);
    let changed = UiEvent::Engine {
        event: galamay_engine::EngineEvent::ModeChanged {
            mode: galamay_engine::ApprovalMode::Bypass,
            previous: galamay_engine::ApprovalMode::Manual,
            by: galamay_engine::ModeSource::App,
        },
    };
    pumped(&m, vec![changed]);
    assert!(
        matches!(
            m.fakes.take().as_slice(),
            [Asked::Tray(TrayAsk::Tooltip(_))]
        ),
        "only the tooltip is asked about"
    );
}

#[test]
fn a_start_that_failed_brings_the_window_even_from_the_tray() {
    let m = Mock::new();
    let _view = m.window();
    m.app.state::<StartHidden>().0.store(true, Ordering::SeqCst);
    let failed = UiEvent::EngineState {
        engine: EngineView::Failed {
            kind: crate::model::FailureKind::DataFolder,
            message: "no".into(),
            detail: String::new(),
        },
    };
    pumped(&m, vec![failed]);
    assert_eq!(m.fakes.take(), show());
    assert!(!m.app.state::<StartHidden>().0.load(Ordering::SeqCst));
}

/// What a waiting request makes the app do, with the window as the system
/// reports it.
#[test]
fn a_waiting_request_is_said_once_when_hidden_and_flashes_the_window_when_behind() {
    let mut env = tauri::async_runtime::block_on(Env::new());
    let client = tauri::async_runtime::block_on(async {
        env.grant(galamay_engine::Access::ReadWrite).await;
        let mut c = env.session().await;
        c.chat_ready(1).await;
        c.user(1, "Write it").await;
        let call = json!({"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}});
        c.calls(1, 1, json!([call])).await;
        env.pending_task().await;
        c
    });
    // With no window at all there is nothing to flash.
    let bare = Mock::over(env.core.clone());
    pumped(
        &bare,
        vec![UiEvent::Engine {
            event: galamay_engine::EngineEvent::ApprovalClosed { task: "t".into() },
        }],
    );
    let asked = bare.fakes.take();
    assert!(
        !asked.contains(&Asked::Window(WindowAsk::Attention)),
        "{asked:?}"
    );
    let m = Mock::over(env.core.clone());
    let told = m.listen();
    let _view = m.window();
    let approvals = || {
        vec![UiEvent::Engine {
            event: galamay_engine::EngineEvent::ApprovalClosed { task: "t".into() },
        }]
    };
    let without_tooltip = |m: &Mock| {
        let mut asked = m.fakes.take();
        assert!(matches!(asked.remove(0), Asked::Tray(TrayAsk::Tooltip(_))));
        asked
    };

    // Hidden: one notification with the count.
    m.fakes.answers().visible = Some(false);
    pumped(&m, approvals());
    let text = notify::text(1, None);
    assert_eq!(without_tooltip(&m), [Asked::Notify(text)]);
    pumped(&m, approvals());
    assert_eq!(without_tooltip(&m), [], "not said twice");
    // On screen with the keyboard: the window shows it itself.
    m.fakes.answers().visible = Some(true);
    m.fakes.answers().focused = Some(true);
    pumped(&m, approvals());
    assert_eq!(without_tooltip(&m), []);
    // Behind another program: the taskbar flashes.
    m.fakes.answers().focused = Some(false);
    pumped(&m, approvals());
    assert_eq!(without_tooltip(&m), [Asked::Window(WindowAsk::Attention)]);
    // A system that will not say is not flashed at.
    m.fakes.answers().focused = None;
    pumped(&m, approvals());
    assert_eq!(without_tooltip(&m), []);
    // A click on the notification opens the window at the requests.
    told.lock().unwrap().clear();
    m.fakes.click(0);
    assert_eq!(m.fakes.take(), show());
    assert_eq!(*told.lock().unwrap(), ["show_approvals"]);
    tauri::async_runtime::block_on(async {
        env.core.shutdown().await;
        client.close().await;
    });
}

/// The user's yes to the one request that waits, as the window sends it.
async fn allow_the_waiting_call(env: &Env) {
    let pending = env.core.approvals().await.unwrap().remove(0);
    let call = &pending.calls[0];
    env.core
        .decide(DecideInput {
            task: pending.task.clone(),
            calls: vec![ShownCall {
                call_id: call.call_id.clone(),
                preview: call.preview.to_text(),
                risk: call.risk,
                effects: Vec::new(),
                contents: None,
            }],
            allow: true,
            remember: galamay_engine::Remember::Once,
        })
        .await
        .unwrap();
}

/// A folder where commands are on, with one of the AI's commands running.
fn with_a_running_command() -> (Env, common::Client) {
    tauri::async_runtime::block_on(async {
        let mut env = Env::new().await;
        env.grant(galamay_engine::Access::ReadWrite).await;
        env.core.set_commands(&env.dir(), true).await.unwrap();
        let mut c = env.session().await;
        c.chat_ready(1).await;
        c.user(1, "Run it").await;
        let (program, args) = if cfg!(windows) {
            ("cmd", vec!["/c", "ping -n 60 127.0.0.1 >nul"])
        } else {
            ("sh", vec!["-c", "sleep 60"])
        };
        let call = json!({"id": "r", "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 1
        }});
        c.calls(1, 1, json!([call])).await;
        env.pending_task().await;
        allow_the_waiting_call(&env).await;
        tokio::time::timeout(common::WAIT, async {
            while env.core.running_processes().await == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the command runs");
        // Its result has come back, so it is past being started.
        c.deliver_next(1).await;
        (env, c)
    })
}

#[test]
fn quitting_while_the_ais_commands_run_is_asked_in_the_window_first() {
    let (env, _client) = with_a_running_command();
    let m = Mock::over(env.core.clone());
    let told = m.listen();
    let _view = m.window();
    let mut events = env.core.subscribe();
    request_quit(m.app.handle());
    tauri::async_runtime::block_on(async {
        loop {
            if let UiEvent::QuitRequested = events.recv().await.unwrap() {
                break;
            }
        }
    });
    assert_eq!(m.fakes.take(), show());
    assert!(!env.core.is_quitting());
    drop(told);
    // With no page to ask in, it quits and ends what runs.
    let m = Mock::over(env.core.clone());
    request_quit(m.app.handle());
    assert!(until(|| m.fakes.asked().contains(&Asked::Exit)));
    assert!(env.core.is_quitting());
}

#[test]
fn the_programs_own_start_uses_the_given_folder_and_reaches_the_real_machine() {
    let given = tempfile::tempdir().unwrap();
    let start = Start::<MockRuntime>::real(Some(given.path().to_owned()));
    assert_eq!(start.given.as_deref(), Some(given.path()));
    assert!(!start.system.offscreen);
    assert!(!start.at_sign_in);
    assert_eq!(start.webview, None);
    // The port the protocol says, the rights the process really has, and the
    // clipboard and screens of this computer. It is only looked at here.
    assert!(start.options.port.is_none() && start.options.elevated.is_none());
    assert!(start.options.extras.is_some());
    // Its own sign-in entry, not the one of the usual data folder.
    assert!(!start.autostart.is_on());
}

/// An app as `assemble` puts it together, over a folder of its own.
fn assembled(
    fakes: &Fakes,
    context: tauri::Context<MockRuntime>,
    data: &Path,
) -> tauri::App<MockRuntime> {
    let start = Start {
        system: fakes::system(),
        autostart: Autostart::new("Galamay (no entry has this name)", &[]),
        given: Some(data.to_owned()),
        options: options(),
        at_sign_in: false,
        webview: None,
    };
    assemble(mock_builder().manage(fakes.clone()), context, start).unwrap()
}

#[test]
fn the_updater_is_there_only_in_a_build_with_its_key() {
    let data = tempfile::tempdir().unwrap();
    let fakes = Fakes::default();
    let app = assembled(&fakes, mock_context(noop_assets()), data.path());
    assert_eq!(
        app.state::<Updates>().view(),
        crate::updates::UpdateView::NotSetUp
    );
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        json!({"pubkey": "a key", "endpoints": []}),
    );
    let app = assembled(&fakes, context, data.path());
    assert_ne!(
        app.state::<Updates>().view(),
        crate::updates::UpdateView::NotSetUp
    );
    // Nothing is set up before the app runs.
    assert!(app.try_state::<Arc<AppCore>>().is_none());
}

/// An app with what `begin` finds in its state.
fn before_setup(fakes: &Fakes, offscreen: bool) -> tauri::App<MockRuntime> {
    before_setup_on(
        fakes,
        System {
            offscreen,
            ..fakes::system::<MockRuntime>()
        },
    )
}

fn before_setup_on(fakes: &Fakes, system: System<MockRuntime>) -> tauri::App<MockRuntime> {
    mock_builder()
        .manage(fakes.clone())
        .manage(system)
        .manage(Hub::default())
        .manage(Updates::new(false))
        .manage(Notified::default())
        .manage(StartHidden::default())
        .build(mock_context(noop_assets()))
        .unwrap()
}

fn set_up(app: &tauri::App<MockRuntime>, data: &Path, at_sign_in: bool) -> tauri::Result<()> {
    tauri::async_runtime::block_on(async {
        begin(
            app.handle(),
            Some(data.to_owned()),
            options(),
            at_sign_in,
            None,
        )
    })
}

#[test]
fn a_start_makes_the_window_and_the_tray_icon_and_starts_the_engine() {
    let data = tempfile::tempdir().unwrap();
    let fakes = Fakes::default();
    let app = before_setup(&fakes, false);
    set_up(&app, data.path(), true).unwrap();
    assert_eq!(fakes.asked()[0], Asked::BuildTray);
    assert!(app.get_webview_window(MAIN).is_some());
    let core = app.state::<Arc<AppCore>>().inner().clone();
    assert!(until(|| {
        tauri::async_runtime::block_on(core.engine_view()) == EngineView::Running
    }));
    // Started at sign-in, but Settings does not say to stay in the tray.
    assert!(!app.state::<StartHidden>().0.load(Ordering::SeqCst));
    core.set_start_in_tray(true).unwrap();
    tauri::async_runtime::block_on(core.shutdown());

    for (at_sign_in, hidden) in [(true, true), (false, false)] {
        let app = before_setup(&fakes, true);
        fakes.take();
        set_up(&app, data.path(), at_sign_in).unwrap();
        assert_eq!(
            app.state::<StartHidden>().0.load(Ordering::SeqCst),
            hidden,
            "{at_sign_in}"
        );
        // A test run has no tray icon.
        assert!(!fakes.asked().contains(&Asked::BuildTray));
        tauri::async_runtime::block_on(app.state::<Arc<AppCore>>().shutdown());
    }

    // Where no icon would show, it does not start out of sight.
    let system = System {
        offscreen: true,
        tray_there: || false,
        ..fakes::system::<MockRuntime>()
    };
    let app = before_setup_on(&fakes, system);
    set_up(&app, data.path(), true).unwrap();
    assert!(!app.state::<StartHidden>().0.load(Ordering::SeqCst));
    tauri::async_runtime::block_on(app.state::<Arc<AppCore>>().shutdown());
}

#[test]
fn a_start_that_cannot_make_its_window_or_tray_icon_fails() {
    let data = tempfile::tempdir().unwrap();
    let fakes = Fakes::default();
    let app = before_setup(&fakes, false);
    fakes.answers().tray_fails = true;
    assert!(set_up(&app, data.path(), false).is_err());
    let app = before_setup(&fakes, false);
    let _taken = tauri::WebviewWindowBuilder::new(&app, MAIN, WebviewUrl::default())
        .build()
        .unwrap();
    assert!(set_up(&app, data.path(), false).is_err());
}

#[test]
fn only_the_last_windows_closing_is_turned_down_and_only_until_galamay_quits() {
    assert!(keeps_running(None, false));
    assert!(!keeps_running(None, true));
    // An exit that was asked for carries a code and is never stopped.
    assert!(!keeps_running(Some(0), false));
}

#[test]
fn once_galamay_is_quitting_a_request_to_close_the_window_closes_it() {
    let data = tempfile::tempdir().unwrap();
    let fakes = Fakes::default();
    let app = assembled(&fakes, mock_context(noop_assets()), data.path());
    let handle = app.handle().clone();
    let driver = std::thread::spawn(move || {
        assert!(until(|| handle.get_webview_window(MAIN).is_some()));
        let core = handle.state::<Arc<AppCore>>().inner().clone();
        assert!(until(|| core.engine_may_be_running()));
        tauri::async_runtime::block_on(core.shutdown());
        handle.get_webview_window(MAIN).unwrap().close().unwrap();
    });
    let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = exits.clone();
    app.run(move |app, event| {
        match &event {
            RunEvent::WindowEvent { label, event, .. } => {
                let window = app.get_webview_window(label).unwrap();
                on_window_event(&window.as_ref().window(), event);
            }
            RunEvent::Exit => seen.lock().unwrap().push("exit"),
            _ => {}
        }
        on_run_event(app, event);
    });
    driver.join().unwrap();
    // It closed, which left no window, which ended the app.
    assert_eq!(*exits.lock().unwrap(), ["exit"]);
    assert!(!fakes.asked().contains(&hide()));
}

/// The whole app run on the mock runtime, driven from a second thread as the
/// system drives the real one: closing, quitting and what the run says.
#[test]
fn the_app_stays_in_the_tray_when_its_windows_are_gone_and_ends_on_quit() {
    let data = tempfile::tempdir().unwrap();
    let fakes = Fakes::default();
    let app = assembled(&fakes, mock_context(noop_assets()), data.path());
    let handle = app.handle().clone();
    let record = fakes.clone();
    let driver = std::thread::spawn(move || {
        assert!(until(|| handle.get_webview_window(MAIN).is_some()));
        let window = |label: &'static str| {
            let h = handle.clone();
            handle
                .run_on_main_thread(move || {
                    tauri::WebviewWindowBuilder::new(&h, label, WebviewUrl::default())
                        .build()
                        .unwrap();
                })
                .unwrap();
            assert!(until(|| handle.get_webview_window(label).is_some()));
            handle.get_webview_window(label).unwrap()
        };
        let main = handle.get_webview_window(MAIN).unwrap();
        let core = handle.state::<Arc<AppCore>>().inner().clone();
        assert!(until(|| core.engine_may_be_running()));
        // Closing the main window is answered by Galamay: here it hides it.
        main.close().unwrap();
        assert!(until(|| record.asked().contains(&hide())));
        // Another window closes as usual.
        window("other").close().unwrap();
        // With the last window gone, Galamay goes on.
        main.destroy().unwrap();
        let alive = std::sync::mpsc::channel();
        handle
            .run_on_main_thread(move || alive.0.send(()).unwrap())
            .unwrap();
        alive
            .1
            .recv_timeout(Duration::from_secs(20))
            .expect("the app still runs");
        // Once it quits, the next last window ends it.
        tauri::async_runtime::block_on(core.shutdown());
        window("again").destroy().unwrap();
    });
    let exits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = exits.clone();
    app.run(move |app, event| {
        match &event {
            // The mock runtime does not call the builder's listener itself.
            RunEvent::WindowEvent { label, event, .. } => {
                let window = app.get_webview_window(label).unwrap();
                on_window_event(&window.as_ref().window(), event);
                // And again for an event that is not a request to close.
                on_window_event(&window.as_ref().window(), &WindowEvent::Focused(true));
            }
            RunEvent::ExitRequested { .. } => seen.lock().unwrap().push("asked"),
            RunEvent::Exit => seen.lock().unwrap().push("exit"),
            _ => {}
        }
        on_run_event(app, event);
    });
    driver.join().unwrap();
    assert_eq!(*exits.lock().unwrap(), ["asked", "asked", "exit"]);
}

#[test]
fn a_portable_copys_folder_comes_before_any_that_is_given() {
    let own = || Some(PathBuf::from("beside-the-program"));
    let given = || Some(PathBuf::from("from-the-argument"));
    assert_eq!(handed_folder(own(), given), own());
    assert_eq!(handed_folder(own(), || None), own());
    assert_eq!(handed_folder(None, given), given());
    assert_eq!(handed_folder(None, || None), None);
}

/// The window in memory never calls what listens to window events, and there
/// is no tray to click, so what is registered is read from the source.
#[test]
fn the_app_listens_to_its_window_and_to_the_tray() {
    let source = include_str!("shell.rs");
    let assemble = source.split("fn assemble<").nth(1).unwrap();
    let body = assemble.split("\n}").next().unwrap();
    for registered in [
        ".on_window_event(on_window_event)",
        ".on_tray_icon_event(on_tray)",
    ] {
        assert!(
            body.lines().any(|line| line.trim() == registered),
            "{registered}"
        );
    }
}

#[test]
fn each_system_is_given_only_its_own_duty() {
    use Happened::{Exit, Reopen};
    for os in ["windows", "linux", "macos"] {
        let reopened = if os == "macos" {
            Duty::ShowMain
        } else {
            Duty::Nothing
        };
        let ended = if os == "linux" {
            Duty::StartAgain
        } else {
            Duty::Nothing
        };
        assert_eq!(duty(Some(Reopen), os), reopened, "{os}");
        assert_eq!(duty(Some(Exit), os), ended, "{os}");
        assert_eq!(duty(None, os), Duty::Nothing, "{os}");
    }
    assert_eq!(happened(&RunEvent::Exit), Some(Exit));
    assert_eq!(happened(&RunEvent::Ready), None);
}

#[test]
fn a_duty_to_show_the_window_brings_it_back() {
    let m = Mock::new();
    let _view = m.window();
    let app = m.app.handle();
    perform(app, Duty::Nothing);
    perform(app, Duty::StartAgain);
    assert_eq!(m.fakes.take(), []);
    perform(app, Duty::ShowMain);
    assert_eq!(m.fakes.take(), show());
}

#[test]
fn a_start_that_fails_ends_with_an_error() {
    // An exit code has no comparison of its own.
    let same = |a: ExitCode, b: ExitCode| format!("{a:?}") == format!("{b:?}");
    assert!(same(told(Ok(())), ExitCode::SUCCESS));
    assert!(same(
        told(Err(tauri::Error::WindowNotFound)),
        ExitCode::FAILURE
    ));
}

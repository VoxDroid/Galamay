//! Stop everything in the tray, the first time in the tray, the news of
//! tasks, what is dropped on the window, its size, and what a new copy sets
//! up when its first browser pairs.

use galamay_engine::{ModeSource, TaskState};
use galamay_protocol::wire::ChatLabel;
use tauri::{DragDropEvent, PhysicalPosition};

use super::*;
use crate::core::FirstRun;

fn choose(app: &AppHandle<MockRuntime>, id: &str) {
    on_menu(
        app,
        MenuEvent {
            id: MenuId::new(id),
        },
    );
}

fn menus(asked: &[Asked]) -> Vec<bool> {
    asked
        .iter()
        .filter_map(|a| match a {
            Asked::Tray(TrayAsk::Menu { stop, .. }) => Some(*stop),
            _ => None,
        })
        .collect()
}

fn tips(asked: &[Asked]) -> Vec<String> {
    asked
        .iter()
        .filter_map(|a| match a {
            Asked::Tray(TrayAsk::Tooltip(tip)) => Some(tip.clone()),
            _ => None,
        })
        .collect()
}

fn state_of(task: &str, state: TaskState) -> UiEvent {
    UiEvent::Engine {
        event: galamay_engine::EngineEvent::Task {
            task: task.to_owned(),
            tab: 1,
            state,
            reason: None,
            goal: "Something private in C:/secret".into(),
            chat: ChatLabel::default(),
        },
    }
}

#[test]
fn the_tray_stops_every_task_and_program_and_offers_it_only_while_there_is_one() {
    let (env, _client) = with_a_running_command();
    let m = Mock::over(env.core.clone());
    let app = m.app.handle();
    let _view = m.window();
    pumped(&m, vec![state_of("t", TaskState::Running)]);
    let asked = m.fakes.take();
    assert_eq!(menus(&asked), [true]);
    assert!(
        tips(&asked)[0].ends_with(". 1 program running. The AI is working"),
        "{asked:?}"
    );
    // The same again: the menu is not made anew.
    pumped(&m, vec![state_of("t", TaskState::Running)]);
    assert_eq!(menus(&m.fakes.take()), Vec::<bool>::new());

    choose(app, "stop_all");
    assert!(until(|| tauri::async_runtime::block_on(async {
        env.core.running_processes().await == 0 && env.core.at_work().await == (false, false)
    })));
    assert_eq!(m.fakes.take(), [], "nothing failed, so no window comes");
    // Events that were missed bring the tray up to date too.
    pumped(&m, vec![UiEvent::Resync]);
    let asked = m.fakes.take();
    assert_eq!(menus(&asked), [false]);
    assert!(!tips(&asked)[0].contains("working"), "{asked:?}");
    tauri::async_runtime::block_on(env.core.shutdown());
}

#[test]
fn stop_everything_with_nothing_to_stop_it_with_shows_the_window() {
    let m = Mock::new();
    let app = m.app.handle();
    let _view = m.window();
    choose(app, "stop_all");
    assert!(until(|| m.fakes.asked() == show()));
    // And the tray offers nothing while no engine runs.
    tauri::async_runtime::block_on(tray_words(app));
    assert_eq!(menus(&m.fakes.asked()), [false]);
}

#[test]
fn the_menu_is_in_the_windows_language_while_the_engine_is_still_busy() {
    let m = Mock::new();
    let words = crate::notify::tests::words();
    tauri::async_runtime::block_on(m.core.use_language("de".into(), Some(words.clone())));
    let held = tauri::async_runtime::block_on(m.core.hold_engine());
    let app = m.app.handle().clone();
    let done = tauri::async_runtime::spawn(async move { tray_words(&app).await });
    let menu = TrayAsk::Menu {
        words: Some(Box::new(words)),
        stop: false,
    };
    assert!(until(|| m.fakes.asked() == [Asked::Tray(menu.clone())]));
    drop(held);
    tauri::async_runtime::block_on(done).unwrap();
}

/// The menu is a list in memory until a tray icon holds it; elsewhere than on
/// Windows it needs the desktop's own library on the main thread.
#[cfg(windows)]
#[test]
fn the_menu_has_stop_everything_above_quit_in_the_windows_language() {
    use tauri::menu::MenuItemKind;
    let m = Mock::new();
    let entries = |words: Option<&NativeWords>| {
        tray_menu(m.app.handle(), words, true)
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
    let ids: Vec<_> = entries(None).into_iter().map(|e| e.0).collect();
    assert_eq!(ids, ["open", "stop_all", "", "quit"]);
    assert_eq!(entries(None)[1].1, "Stop everything");
    let words = crate::notify::tests::words();
    assert_eq!(entries(Some(&words))[1].1, words.stop_all);
}

#[test]
fn the_first_time_in_the_tray_it_is_said_once_that_galamay_goes_on() {
    let m = Mock::new();
    let app = m.app.handle();
    // With no window nothing goes to the tray.
    to_tray(app);
    assert_eq!(m.fakes.take(), []);
    let _view = m.window();
    // It is about where the window went, not news: said with the switch off.
    m.core.set_notify_when_hidden(false).unwrap();
    to_tray(app);
    let said = "Galamay is still running here. Quit it from this icon.";
    assert_eq!(m.fakes.take(), [hide(), Asked::Notify(said.into())]);
    m.fakes.click(0);
    assert_eq!(m.fakes.take(), show());
    to_tray(app);
    assert_eq!(m.fakes.take(), [hide()], "once ever");
}

#[test]
fn a_new_copy_closes_into_the_tray_and_without_one_it_asks() {
    for (no_tray, setting, want) in [
        (false, CloseWindow::Tray, OnClose::Hide),
        (true, CloseWindow::Ask, OnClose::Ask),
    ] {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(
            data.path(),
            CoreOptions {
                no_tray,
                ..options()
            },
        );
        assert_eq!(core.close_window(), setting);
        assert_eq!(on_close(true, core.close_window(), true), want);
        // Without a tray nothing is said of one.
        let m = Mock::over(core);
        let _view = m.window();
        to_tray(m.app.handle());
        assert_eq!(m.fakes.take().len(), if no_tray { 1 } else { 2 });
    }
}

#[test]
fn a_task_that_paused_is_told_while_the_window_is_hidden_and_a_click_opens_home() {
    let m = Mock::new();
    let told = m.listen();
    let _view = m.window();
    let notified = |m: &Mock| {
        m.fakes
            .take()
            .into_iter()
            .filter(|a| matches!(a, Asked::Notify(_)))
            .collect::<Vec<_>>()
    };
    m.fakes.answers().visible = Some(true);
    pumped(&m, vec![state_of("a", TaskState::Paused)]);
    assert_eq!(notified(&m), [], "the window shows it itself");
    m.fakes.answers().visible = Some(false);
    m.core.set_notify_when_hidden(false).unwrap();
    pumped(&m, vec![state_of("a", TaskState::Paused)]);
    assert_eq!(notified(&m), []);
    m.core.set_notify_when_hidden(true).unwrap();
    // A short task that ended is no news; one that paused is.
    pumped(
        &m,
        vec![
            state_of("b", TaskState::Running),
            state_of("b", TaskState::Done),
            state_of("c", TaskState::Running),
            state_of("c", TaskState::Paused),
        ],
    );
    let text = "A task of the AI is paused. Open Galamay to see why.";
    assert_eq!(notified(&m), [Asked::Notify(text.into())]);
    told.lock().unwrap().clear();
    m.fakes.click(0);
    assert_eq!(m.fakes.take(), show());
    assert_eq!(*told.lock().unwrap(), ["show_home"]);
    // Events that are not about a task say nothing of one.
    let other = UiEvent::Engine {
        event: galamay_engine::EngineEvent::ModeChanged {
            mode: galamay_engine::ApprovalMode::Manual,
            previous: galamay_engine::ApprovalMode::Auto,
            by: ModeSource::App,
        },
    };
    assert!(task_notice(&other, &mut TaskTimes::default(), None).is_none());
    assert!(task_notice(&UiEvent::Resync, &mut TaskTimes::default(), None).is_none());
    // What quitting ends is not told.
    tauri::async_runtime::block_on(m.core.shutdown());
    pumped(&m, vec![state_of("d", TaskState::Paused)]);
    assert_eq!(notified(&m), []);
}

fn drop_of(paths: &[&str]) -> WindowEvent {
    WindowEvent::DragDrop(DragDropEvent::Drop {
        paths: paths.iter().map(PathBuf::from).collect(),
        position: PhysicalPosition::new(1.0, 1.0),
    })
}

#[test]
fn what_is_dropped_on_the_window_is_told_by_its_first_path() {
    let m = Mock::new();
    let view = m.window();
    let other = tauri::WebviewWindowBuilder::new(&m.app, "other", WebviewUrl::default())
        .build()
        .unwrap();
    let mut events = m.core.subscribe();
    let window = view.as_ref().window();
    // Another window's drop, a drag that only passes, and nothing at all.
    on_window_event(&other.as_ref().window(), &drop_of(&["/elsewhere"]));
    on_window_event(&window, &WindowEvent::DragDrop(DragDropEvent::Leave));
    on_window_event(&window, &drop_of(&[]));
    assert!(events.try_recv().is_err());
    on_window_event(&window, &drop_of(&["/home/me/project", "/home/me/second"]));
    let Ok(UiEvent::Dropped { path }) = events.try_recv() else {
        panic!("nothing was told");
    };
    assert_eq!(path, "/home/me/project");
    assert!(events.try_recv().is_err(), "the first item only");
    let long = "a".repeat(MAX_PATH_CHARS + 1);
    assert_eq!(dropped(&[PathBuf::from(&long)]), None);
    assert_eq!(
        dropped(&[PathBuf::from(&long[1..])]).as_deref(),
        Some(&long[1..])
    );
}

/// The window in memory has no size and no screen, so what it is made with is
/// read from the source.
#[test]
fn the_window_fits_the_screen_and_takes_the_zoom_keys() {
    let source = include_str!("shell.rs");
    let body = source.split("fn build_window<").nth(1).unwrap();
    let body = body.split("\n}").next().unwrap();
    for made_with in [
        ".inner_size(1120.0, 820.0)",
        ".min_inner_size(720.0, 480.0)",
        ".prevent_overflow()",
        ".zoom_hotkeys_enabled(true)",
    ] {
        assert!(
            body.lines().any(|line| line.trim() == made_with),
            "{made_with}"
        );
    }
    // The zoom keys of Linux and macOS are the page's, which needs this.
    assert!(
        include_str!("../capabilities/main.json").contains("core:webview:allow-set-webview-zoom")
    );
}

#[test]
fn only_an_installed_or_portable_copy_of_a_release_sets_itself_up() {
    let home = || Ok(PathBuf::from("home"));
    let run = |at_sign_in| {
        Some(FirstRun {
            home: PathBuf::from("home"),
            at_sign_in,
        })
    };
    // Installed; portable, which is handed its own folder; and the rest.
    assert_eq!(first_run(false, false, false, home()), run(true));
    assert_eq!(first_run(false, true, true, home()), run(false));
    assert_eq!(first_run(false, true, false, home()), None);
    assert_eq!(first_run(true, false, false, home()), None);
    assert_eq!(first_run(true, true, true, home()), None);
    assert_eq!(
        first_run(
            false,
            false,
            false,
            Err(tauri::Error::FailedToReceiveMessage)
        ),
        None
    );
}

#[test]
fn the_first_pairing_of_a_new_copy_is_set_up_once_and_the_window_reads_it() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let core = AppCore::new(
        data.path(),
        CoreOptions {
            first_run: Some(FirstRun {
                home: home.path().to_owned(),
                at_sign_in: true,
            }),
            ..options()
        },
    );
    tauri::async_runtime::block_on(core.start()).unwrap();
    let m = Mock::over(core);
    let told = m.listen();
    let paired = || {
        vec![UiEvent::Engine {
            event: galamay_engine::EngineEvent::Paired {
                origin: common::ORIGIN.into(),
            },
        }]
    };
    pumped(&m, paired());
    assert_eq!(*told.lock().unwrap(), ["engine", "resync"]);
    assert!(home.path().join("Galamay").is_dir());
    let done = m.core.first_setup().unwrap();
    assert!(done.folder.is_some());
    // This app has no entry to start with the computer by.
    assert!(!done.starts_with_computer);
    told.lock().unwrap().clear();
    pumped(&m, paired());
    assert_eq!(*told.lock().unwrap(), ["engine"], "once ever");
    // The window says it was seen.
    commands::dismiss_first_setup(m.app.state());
    assert_eq!(m.core.first_setup(), None);
}

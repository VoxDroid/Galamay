//! Stand-ins for the calls to the system, for tests: each writes down what was
//! asked and answers as the test set it. Nothing is shown, started or ended.

use std::cell::RefCell;
#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::{Manager, Runtime};
use tauri_plugin_dialog::FilePath;
use tempfile::TempDir;

use crate::commands::Hub;
use crate::core::{AppCore, CoreOptions};
use crate::error::AppError;
use crate::model::UiEvent;
use crate::notify::Notified;
use crate::shell::StartHidden;
use crate::system::{DesktopWindow, Opened, System, TrayAsk, WindowAsk};
use crate::updates::Updates;

/// One thing asked of the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Window(WindowAsk),
    Tray(TrayAsk),
    BuildTray,
    Notify(String),
    PickFolder,
    /// The program with its arguments, and the name an error would give.
    Start(Vec<String>, String),
    /// The version and what was downloaded for it.
    Install(String, Vec<u8>),
    Exit,
    Restart,
}

/// What the system answers.
#[derive(Default)]
pub struct Answers {
    pub visible: Option<bool>,
    pub focused: Option<bool>,
    /// What the folder picker answers; `None` closes it without a word.
    pub picks: Option<Option<FilePath>>,
    pub start_fails: bool,
    pub installs: bool,
    pub tray_fails: bool,
    /// Ending the app takes its main window away, so that a run of it ends.
    pub exit_closes: bool,
    /// The AppImage this program says it was started from.
    #[cfg(target_os = "linux")]
    pub appimage: Option<OsString>,
}

#[derive(Default)]
struct Inner {
    asked: Mutex<Vec<Asked>>,
    clicks: Mutex<Vec<Opened>>,
    answers: Mutex<Answers>,
}

/// The record of one app, kept in its state.
#[derive(Clone, Default)]
pub struct Fakes(Arc<Inner>);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Fakes {
    fn note(&self, asked: Asked) {
        lock(&self.0.asked).push(asked);
    }

    /// Everything asked so far.
    pub fn asked(&self) -> Vec<Asked> {
        lock(&self.0.asked).clone()
    }

    /// Everything asked so far, which is then forgotten.
    pub fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut lock(&self.0.asked))
    }

    pub fn answers(&self) -> MutexGuard<'_, Answers> {
        lock(&self.0.answers)
    }

    /// Clicks the notification shown `n`th, from nought.
    pub fn click(&self, n: usize) {
        (lock(&self.0.clicks)[n])();
    }
}

fn of<R: Runtime>(m: &impl Manager<R>) -> Fakes {
    m.state::<Fakes>().inner().clone()
}

fn parts(cmd: &Command) -> Vec<String> {
    std::iter::once(cmd.get_program())
        .chain(cmd.get_args())
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// The calls that only write down what was asked, in the [`Fakes`] the app
/// keeps.
pub fn system<R: Runtime>() -> System<R> {
    System {
        offscreen: false,
        window: |w, ask| of(w).note(Asked::Window(ask)),
        visible: |w| of(w).answers().visible,
        focused: |w| of(w).answers().focused,
        build_tray: |app| {
            let fakes = of(app);
            fakes.note(Asked::BuildTray);
            let fails = fakes.answers().tray_fails;
            if fails {
                return Err(tauri::Error::FailedToReceiveMessage);
            }
            Ok(())
        },
        tray: |app, ask| of(app).note(Asked::Tray(ask)),
        tray_there: || true,
        notify: |app, body, opened| {
            let fakes = of(app);
            lock(&fakes.0.clicks).push(opened);
            fakes.note(Asked::Notify(body));
        },
        pick_folder: |app, picked| {
            let fakes = of(app);
            fakes.note(Asked::PickFolder);
            let answer = fakes.answers().picks.clone();
            if let Some(answer) = answer {
                picked(answer);
            }
        },
        start: |app, cmd, name| {
            let fakes = of(app);
            fakes.note(Asked::Start(parts(&cmd), name.to_owned()));
            if fakes.answers().start_fails {
                return Err(AppError::Failed(format!("Galamay could not open {name}.")));
            }
            Ok(())
        },
        install: |app, update, bytes| {
            let fakes = of(app);
            fakes.note(Asked::Install(update.version.clone(), bytes));
            fakes.answers().installs
        },
        exit: |app| {
            let fakes = of(app);
            fakes.note(Asked::Exit);
            if fakes.answers().exit_closes
                && let Some(w) = app.get_webview_window(crate::shell::MAIN)
            {
                let _ = w.destroy();
            }
        },
        restart: |app| of(app).note(Asked::Restart),
        // Not portable, unless a test sets another.
        portable: || None,
        // Never the AppImage the tests may be run from: that one would be
        // started when a run of a test app ends.
        #[cfg(target_os = "linux")]
        env: |app| {
            let mut env = tauri::Env::default();
            env.appimage = of(app).answers().appimage.clone();
            env
        },
    }
}

/// The folder a portable copy of a test says it is in.
pub fn portable_folder() -> Option<PathBuf> {
    Some(PathBuf::from("a-portable-copy"))
}

/// A window that only writes down which of its calls were made.
#[derive(Default)]
pub struct Recorded(RefCell<Vec<&'static str>>);

impl Recorded {
    pub fn calls(&self) -> Vec<&'static str> {
        self.0.borrow().clone()
    }

    fn note(&self, call: &'static str) -> tauri::Result<()> {
        self.0.borrow_mut().push(call);
        Ok(())
    }
}

impl DesktopWindow for Recorded {
    fn show(&self) -> tauri::Result<()> {
        self.note("show")
    }
    fn unminimize(&self) -> tauri::Result<()> {
        self.note("unminimize")
    }
    fn set_focus(&self) -> tauri::Result<()> {
        self.note("set_focus")
    }
    fn hide(&self) -> tauri::Result<()> {
        self.note("hide")
    }
    fn flash(&self) -> tauri::Result<()> {
        self.note("flash")
    }
    fn move_away(&self) -> tauri::Result<()> {
        self.note("move_away")
    }
    fn minimize(&self) -> tauri::Result<()> {
        self.note("minimize")
    }
    fn maximize(&self) -> tauri::Result<()> {
        self.note("maximize")
    }
    fn unmaximize(&self) -> tauri::Result<()> {
        self.note("unmaximize")
    }
    fn start_dragging(&self) -> tauri::Result<()> {
        self.note("start_dragging")
    }
    fn close(&self) -> tauri::Result<()> {
        self.note("close")
    }
}

/// Waits for something another task does.
pub fn until(done: impl Fn() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

/// Options for an engine of a test: any free port, never the real machine.
pub fn options() -> CoreOptions {
    CoreOptions {
        port: Some(0),
        elevated: Some(false),
        ..CoreOptions::default()
    }
}

/// An app on the mock runtime with what the shell keeps in its state.
pub struct Mock {
    pub app: tauri::App<MockRuntime>,
    pub core: Arc<AppCore>,
    pub fakes: Fakes,
    _data: Option<TempDir>,
}

impl Mock {
    /// Over an engine that has not started, with no window.
    pub fn new() -> Mock {
        Mock::with(mock_context(noop_assets()))
    }

    pub fn with(context: tauri::Context<MockRuntime>) -> Mock {
        let data = tempfile::tempdir().unwrap();
        let core = AppCore::new(data.path(), options());
        Mock::build(context, core, Some(data))
    }

    /// Over an engine a test already has, which keeps its own data folder.
    pub fn over(core: Arc<AppCore>) -> Mock {
        Mock::build(mock_context(noop_assets()), core, None)
    }

    fn build(
        context: tauri::Context<MockRuntime>,
        core: Arc<AppCore>,
        data: Option<TempDir>,
    ) -> Mock {
        let fakes = Fakes::default();
        let app = mock_builder()
            .manage(core.clone())
            .manage(fakes.clone())
            .manage(system::<MockRuntime>())
            .manage(Hub::default())
            .manage(Updates::new(false))
            .manage(Notified::default())
            .manage(StartHidden::default())
            .build(context)
            .unwrap();
        Mock {
            app,
            core,
            fakes,
            _data: data,
        }
    }

    pub fn window(&self) -> tauri::WebviewWindow<MockRuntime> {
        tauri::WebviewWindowBuilder::new(&self.app, "main", tauri::WebviewUrl::default())
            .build()
            .unwrap()
    }

    /// Listens as the page does; returns the kind of each event it was told.
    pub fn listen(&self) -> Arc<Mutex<Vec<String>>> {
        let told = Arc::new(Mutex::new(Vec::new()));
        let seen = told.clone();
        let channel = tauri::ipc::Channel::<UiEvent>::new(move |body| {
            let e: serde_json::Value = body.deserialize().unwrap();
            lock(&seen).push(e["kind"].as_str().unwrap().to_owned());
            Ok(())
        });
        crate::commands::subscribe(self.app.handle().clone(), self.app.state(), channel);
        told
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        tauri::async_runtime::block_on(self.core.shutdown());
    }
}

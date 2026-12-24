//! The last calls to the system: those that put something on the screen, start
//! another program, ask the user for a folder or end Galamay. Everything that
//! decides whether to make such a call, and with what, is elsewhere. The
//! program has one set, [`System::real`], in place before the window exists
//! and out of the window's reach; tests give their own, which only write down
//! what was asked.

use std::process::Command;

use tauri::{AppHandle, Manager as _, Runtime, UserAttentionType, WebviewWindow};
use tauri_plugin_dialog::{DialogExt as _, FilePath};
use tauri_plugin_updater::Update;

use crate::error::AppError;
use crate::notify::{self, NativeWords};
use crate::{opener, shell};

/// What is asked of the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAsk {
    /// Make it visible.
    Show,
    /// Up from the taskbar.
    Unminimize,
    /// Give it the keyboard.
    Focus,
    /// Out of sight; Galamay goes on.
    Hide,
    /// Flash in the taskbar.
    Attention,
    /// Far outside every monitor, for a test run.
    MoveAway,
}

/// What is asked of the tray icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAsk {
    /// The menu in these words, or in English.
    Menu(Option<NativeWords>),
    /// What it says under the pointer.
    Tooltip(String),
    /// Take it away.
    Hide,
}

/// Called with the folder the user chose, or with nothing.
pub type Picked = Box<dyn FnOnce(Option<FilePath>) + Send>;
/// Called when a notification is clicked.
pub type Opened = Box<dyn Fn() + Send>;

/// Where a test window is put, in pixels on the virtual screen.
const AWAY: f64 = -20_000.0;

/// The calls themselves.
pub struct System<R: Runtime> {
    /// A test run: its window is never on the screen and never takes the
    /// focus.
    pub offscreen: bool,
    pub window: fn(&WebviewWindow<R>, WindowAsk),
    /// Whether the window is on screen, when the system says.
    pub visible: fn(&WebviewWindow<R>) -> Option<bool>,
    /// Whether it has the keyboard, when the system says.
    pub focused: fn(&WebviewWindow<R>) -> Option<bool>,
    pub build_tray: fn(&AppHandle<R>) -> tauri::Result<()>,
    pub tray: fn(&AppHandle<R>, TrayAsk),
    pub notify: fn(&AppHandle<R>, String, Opened),
    pub pick_folder: fn(&AppHandle<R>, Picked),
    /// Starts another program; the name says in an error what did not open.
    pub start: fn(&AppHandle<R>, Command, &str) -> Result<(), AppError>,
    /// Hands a downloaded update to its installer. On Windows it returns only
    /// when that failed.
    pub install: fn(&AppHandle<R>, &Update, Vec<u8>) -> bool,
    pub exit: fn(&AppHandle<R>),
    pub restart: fn(&AppHandle<R>),
}

impl<R: Runtime> System<R> {
    /// The program's own.
    pub fn real(offscreen: bool) -> Self {
        Self {
            offscreen,
            window,
            visible,
            focused,
            build_tray: shell::build_tray,
            tray: shell::ask_tray,
            notify: show_notification,
            pick_folder,
            start,
            install,
            exit,
            restart,
        }
    }
}

fn window<R: Runtime>(w: &WebviewWindow<R>, ask: WindowAsk) {
    // A window the system no longer has is nothing to tell the user.
    let _ = match ask {
        WindowAsk::Show => w.show(),
        WindowAsk::Unminimize => w.unminimize(),
        WindowAsk::Focus => w.set_focus(),
        WindowAsk::Hide => w.hide(),
        WindowAsk::Attention => w.request_user_attention(Some(UserAttentionType::Informational)),
        WindowAsk::MoveAway => w.set_position(tauri::LogicalPosition::new(AWAY, AWAY)),
    };
}

fn visible<R: Runtime>(w: &WebviewWindow<R>) -> Option<bool> {
    w.is_visible().ok()
}

fn focused<R: Runtime>(w: &WebviewWindow<R>) -> Option<bool> {
    w.is_focused().ok()
}

fn show_notification<R: Runtime>(app: &AppHandle<R>, body: String, opened: Opened) {
    notify::show_text(&app.config().identifier, body, opened);
}

fn pick_folder<R: Runtime>(app: &AppHandle<R>, picked: Picked) {
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Choose a folder to grant to Galamay");
    if let Some(w) = app.get_webview_window(shell::MAIN) {
        dialog = dialog.set_parent(&w);
    }
    dialog.pick_folder(picked);
}

fn start<R: Runtime>(_: &AppHandle<R>, cmd: Command, name: &str) -> Result<(), AppError> {
    opener::start(cmd, name)
}

fn install<R: Runtime>(_: &AppHandle<R>, update: &Update, bytes: Vec<u8>) -> bool {
    update.install(bytes).is_ok()
}

fn exit<R: Runtime>(app: &AppHandle<R>) {
    app.exit(0);
}

fn restart<R: Runtime>(app: &AppHandle<R>) {
    app.restart();
}

/// Starts another program through the app's own [`System`].
pub fn start_program<R: Runtime>(
    app: &AppHandle<R>,
    cmd: Command,
    name: &str,
) -> Result<(), AppError> {
    (app.state::<System<R>>().start)(app, cmd, name)
}

/// The program's own calls, on a window that exists in memory only. Those that
/// would show something, end the program or start it again are not made here.
#[cfg(test)]
mod tests {
    use tauri::test::MockRuntime;

    use super::*;
    use crate::fakes::Mock;

    #[test]
    fn the_windows_calls_reach_a_window_and_say_what_it_says() {
        let m = Mock::new();
        let w = m.window();
        let system = System::<MockRuntime>::real(false);
        assert!(!system.offscreen);
        assert!(System::<MockRuntime>::real(true).offscreen);
        for ask in [
            WindowAsk::Show,
            WindowAsk::Unminimize,
            WindowAsk::Focus,
            WindowAsk::Hide,
            WindowAsk::Attention,
            WindowAsk::MoveAway,
        ] {
            (system.window)(&w, ask);
        }
        // The window in memory is always visible and never has the keyboard.
        assert_eq!((system.visible)(&w), Some(true));
        assert_eq!((system.focused)(&w), Some(false));
    }

    #[test]
    fn a_program_is_started_and_one_that_is_missing_is_told() {
        let m = Mock::new();
        let start = System::<MockRuntime>::real(false).start;
        // This test program, asked only to name its tests: it opens nothing.
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--list", "no-test-has-this-name"]);
        assert!(start(m.app.handle(), cmd, "the page").is_ok());
        let missing = Command::new("galamay-test-no-such-program");
        let why = start(m.app.handle(), missing, "the log").unwrap_err();
        assert!(why.to_string().contains("could not open the log"), "{why}");
    }
}

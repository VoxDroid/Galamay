//! The last calls to the system: those that put something on the screen, start
//! another program, ask the user for a folder or end Galamay. Everything that
//! decides whether to make such a call, and with what, is elsewhere. The
//! program has one set, [`System::real`], in place before the window exists
//! and out of the window's reach; tests give their own, which only write down
//! what was asked. The two facts about this copy that decide how it is
//! replaced by a new one are asked here too.

use std::path::PathBuf;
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

/// The calls Galamay makes on its window, under the window's own names.
pub(crate) trait DesktopWindow {
    fn show(&self) -> tauri::Result<()>;
    fn unminimize(&self) -> tauri::Result<()>;
    fn set_focus(&self) -> tauri::Result<()>;
    fn hide(&self) -> tauri::Result<()>;
    fn flash(&self) -> tauri::Result<()>;
    fn move_away(&self) -> tauri::Result<()>;
    fn minimize(&self) -> tauri::Result<()>;
    fn maximize(&self) -> tauri::Result<()>;
    fn unmaximize(&self) -> tauri::Result<()>;
    fn start_dragging(&self) -> tauri::Result<()>;
    fn close(&self) -> tauri::Result<()>;
}

impl<R: Runtime> DesktopWindow for WebviewWindow<R> {
    fn show(&self) -> tauri::Result<()> {
        WebviewWindow::show(self)
    }
    fn unminimize(&self) -> tauri::Result<()> {
        WebviewWindow::unminimize(self)
    }
    fn set_focus(&self) -> tauri::Result<()> {
        WebviewWindow::set_focus(self)
    }
    fn hide(&self) -> tauri::Result<()> {
        WebviewWindow::hide(self)
    }
    fn flash(&self) -> tauri::Result<()> {
        self.request_user_attention(Some(UserAttentionType::Informational))
    }
    fn move_away(&self) -> tauri::Result<()> {
        self.set_position(tauri::LogicalPosition::new(AWAY, AWAY))
    }
    fn minimize(&self) -> tauri::Result<()> {
        WebviewWindow::minimize(self)
    }
    fn maximize(&self) -> tauri::Result<()> {
        WebviewWindow::maximize(self)
    }
    fn unmaximize(&self) -> tauri::Result<()> {
        WebviewWindow::unmaximize(self)
    }
    fn start_dragging(&self) -> tauri::Result<()> {
        WebviewWindow::start_dragging(self)
    }
    fn close(&self) -> tauri::Result<()> {
        WebviewWindow::close(self)
    }
}

/// What is asked of the tray icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAsk {
    /// The menu in these words, or in English, with "Stop everything" while
    /// there is something to stop.
    Menu {
        words: Option<Box<NativeWords>>,
        stop: bool,
    },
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
    /// Whether a tray icon would be seen on this desktop.
    pub tray_there: fn() -> bool,
    pub notify: fn(&AppHandle<R>, String, Opened),
    pub pick_folder: fn(&AppHandle<R>, Picked),
    /// Starts another program; the name says in an error what did not open.
    pub start: fn(&AppHandle<R>, Command, &str) -> Result<(), AppError>,
    /// Hands a downloaded update to its installer. On Windows it returns only
    /// when that failed.
    pub install: fn(&AppHandle<R>, &Update, Vec<u8>) -> bool,
    pub exit: fn(&AppHandle<R>),
    pub restart: fn(&AppHandle<R>),
    /// The folder of a portable copy, when this one is portable.
    pub portable: fn() -> Option<PathBuf>,
    /// What the program was started with and from.
    #[cfg(target_os = "linux")]
    pub env: fn(&AppHandle<R>) -> tauri::Env,
}

impl<R: Runtime> System<R> {
    /// The program's own.
    pub fn real(offscreen: bool) -> Self {
        Self {
            offscreen,
            window: |w, ask| window(w, ask),
            visible,
            focused,
            build_tray: shell::build_tray,
            tray: shell::ask_tray,
            tray_there: crate::traycheck::there,
            notify: show_notification,
            pick_folder,
            start,
            install,
            exit,
            restart,
            portable: crate::portable::folder,
            #[cfg(target_os = "linux")]
            env: |app| app.env(),
        }
    }
}

fn window(w: &impl DesktopWindow, ask: WindowAsk) {
    // A window the system no longer has is nothing to tell the user.
    let _ = match ask {
        WindowAsk::Show => w.show(),
        WindowAsk::Unminimize => w.unminimize(),
        WindowAsk::Focus => w.set_focus(),
        WindowAsk::Hide => w.hide(),
        WindowAsk::Attention => w.flash(),
        WindowAsk::MoveAway => w.move_away(),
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
/// show something or end the program are made on a machine that is thrown away.
#[cfg(test)]
mod tests {
    use tauri::test::MockRuntime;

    use super::*;
    use crate::fakes::{Mock, Recorded};

    #[test]
    fn each_thing_asked_of_the_window_is_the_call_of_that_name() {
        for (ask, call) in [
            (WindowAsk::Show, "show"),
            (WindowAsk::Unminimize, "unminimize"),
            (WindowAsk::Focus, "set_focus"),
            (WindowAsk::Hide, "hide"),
            (WindowAsk::Attention, "flash"),
            (WindowAsk::MoveAway, "move_away"),
        ] {
            let w = Recorded::default();
            window(&w, ask);
            assert_eq!(w.calls(), [call], "{ask:?}");
        }
    }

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

    #[cfg(target_os = "linux")]
    #[test]
    fn what_the_program_was_started_from_is_the_apps_own() {
        let m = Mock::new();
        let env = (System::<MockRuntime>::real(false).env)(m.app.handle());
        assert_eq!(env.appimage, m.app.env().appimage);
        assert_eq!(env.args_os, m.app.env().args_os);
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
    /// The runtime in memory cannot end, and says so: that is how far a restart
    /// gets here, instead of starting this test program again. It is asked for
    /// from another thread, as the updater does; on the app's own thread it
    /// would not ask.
    #[test]
    fn a_restart_asks_the_app_to_end_first() {
        let m = Mock::new();
        let app = m.app.handle().clone();
        let restart = System::<MockRuntime>::real(false).restart;
        let refused = std::thread::spawn(move || restart(&app))
            .join()
            .unwrap_err();
        assert_eq!(
            refused.downcast_ref::<&str>().copied(),
            Some("not implemented")
        );
    }

    /// Closes the folder dialog like a user who changes their mind.
    #[cfg(windows)]
    const CLOSE_DIALOG: &str = r#"
        $user = Add-Type -PassThru -Namespace Galamay -Name User -MemberDefinition '
            [DllImport("user32.dll", CharSet = CharSet.Unicode)]
            public static extern System.IntPtr FindWindow(string kind, string title);
            [DllImport("user32.dll", CharSet = CharSet.Unicode)]
            public static extern bool PostMessage(System.IntPtr w, uint m, System.IntPtr a, System.IntPtr b);'
        for ($i = 0; $i -lt 300; $i++) {
            $w = $user::FindWindow('#32770', 'Choose a folder to grant to Galamay')
            if ($w -ne [System.IntPtr]::Zero) {
                Start-Sleep -Milliseconds 500
                [void]$user::PostMessage($w, 0x10, [System.IntPtr]::Zero, [System.IntPtr]::Zero)
                exit 0
            }
            Start-Sleep -Milliseconds 100
        }
        exit 1"#;

    /// Shows two real dialogs and ends a real app, so only on a machine that is
    /// thrown away.
    #[cfg(windows)]
    #[test]
    #[ignore = "real desktop"]
    fn the_folder_dialog_opens_with_and_without_a_window_and_the_app_ends() -> Result<(), String> {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() != Ok("1") {
            return Err("needs GALAMAY_REAL_DESKTOP=1".into());
        }
        /// Ends the app also when a check fails, or the test would never end.
        struct Ends(AppHandle);
        impl Drop for Ends {
            fn drop(&mut self) {
                (System::<tauri::Wry>::real(false).exit)(&self.0);
            }
        }
        /// What the app is told once the dialog was closed.
        fn closed(app: &AppHandle) -> Option<FilePath> {
            let (tx, rx) = channel();
            let picked = Box::new(move |folder| tx.send(folder).unwrap());
            (System::<tauri::Wry>::real(false).pick_folder)(app, picked);
            let closer = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", CLOSE_DIALOG])
                .status()
                .unwrap();
            assert!(closer.success(), "no dialog was shown");
            rx.recv_timeout(Duration::from_secs(30)).unwrap()
        }

        let data = tempfile::tempdir().unwrap();
        let webview = data.path().to_path_buf();
        let app = tauri::Builder::<tauri::Wry>::new()
            .any_thread()
            .plugin(tauri_plugin_dialog::init())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .map_err(|e| e.to_string())?;
        let ends = Ends(app.handle().clone());
        let user = std::thread::spawn(move || {
            assert!(closed(&ends.0).is_none());
            let page = tauri::WebviewUrl::External("about:blank".parse().unwrap());
            tauri::WebviewWindowBuilder::new(&ends.0, shell::MAIN, page)
                .data_directory(webview)
                .build()
                .unwrap();
            assert!(closed(&ends.0).is_none());
        });
        let code = app.run_return(|_, _| {});
        user.join().map_err(|_| "a dialog did not do its part")?;
        assert_eq!(code, 0);
        Ok(())
    }
}

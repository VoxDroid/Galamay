//! The notification that changes or plans wait for an answer while the window is
//! hidden. It says how many, never which files or folders. On Windows and
//! Linux a click on it while it is on screen opens the window at Approvals;
//! on Windows one from the notification centre starts Galamay through its
//! Start menu entry, which shows the running window. It is shown from Rust
//! only; the window's page has no way to show notifications.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::system::Opened;

use galamay_engine::{ApprovalMode, TaskState};
use serde::Deserialize;

use crate::error::AppError;

/// The number of changes waiting when the last notification decision was
/// made.
#[derive(Default)]
pub struct Notified(pub Mutex<usize>);

/// Whether to notify now: only while the window is hidden, the setting is
/// on, and more changes wait than at the last decision. The count is kept
/// either way, so a change that was already there, or seen in the window,
/// is not announced again.
pub fn should_notify(last: &Mutex<usize>, waiting: usize, hidden: bool, on: bool) -> bool {
    let mut last = last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let before = std::mem::replace(&mut *last, waiting);
    hidden && on && waiting > before
}

/// Most of a count that is written out; from here on it is "99+".
const COUNTED: usize = 100;
/// The longest of [`NativeWords`], in characters.
const MAX_WORDS: usize = 300;

/// What the tray and the notifications say in the language of the window,
/// which is where the languages are. The window writes out every count, as
/// languages differ in how a number changes the words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NativeWords {
    /// The menu entry that opens the window.
    pub open: String,
    /// The menu entry that quits.
    pub quit: String,
    /// The notification that 1, 2, ... requests wait.
    pub waiting: Vec<String>,
    /// The tooltip's start when 1, 2, ... requests wait.
    pub tip: Vec<String>,
    /// The tooltip's end when 1, 2, ... processes run.
    pub running: Vec<String>,
    /// The tooltip's part about the approval mode, by the mode's name.
    pub modes: HashMap<String, String>,
    /// The notification about one of the AI's processes.
    pub process: String,
    /// The notification about a message sent while the user is away.
    pub schedule: String,
    // The ones below may be missing, which reads as empty: English then.
    /// The menu entry that stops every task and program of the AI.
    #[serde(default)]
    pub stop_all: String,
    /// Said once, the first time the window goes to the tray.
    #[serde(default)]
    pub still_here: String,
    /// The tooltip's line while the AI works.
    #[serde(default)]
    pub working: String,
    /// The notification that a long task ended.
    #[serde(default)]
    pub finished: String,
    /// The notification that a long task failed.
    #[serde(default)]
    pub stopped_early: String,
    /// The notification that a task paused.
    #[serde(default)]
    pub paused: String,
}

impl NativeWords {
    /// Refuses words that are missing, too long or hold control characters.
    pub fn check(&self) -> Result<(), AppError> {
        let counted = [&self.waiting, &self.tip, &self.running];
        let one = [&self.open, &self.quit, &self.process, &self.schedule];
        let added = [
            &self.stop_all,
            &self.still_here,
            &self.working,
            &self.finished,
            &self.stopped_early,
            &self.paused,
        ];
        let ok = |s: &String| {
            !s.is_empty() && s.chars().count() <= MAX_WORDS && !s.chars().any(char::is_control)
        };
        if counted.iter().all(|c| c.len() == COUNTED)
            && self.modes.len() <= 16
            && counted.into_iter().flatten().all(ok)
            && one.into_iter().chain(self.modes.values()).all(ok)
            && added.into_iter().all(|s| s.is_empty() || ok(s))
        {
            Ok(())
        } else {
            Err(AppError::Invalid(
                "Those words are not ones Galamay can show.".into(),
            ))
        }
    }
}

/// The words for `n` things, `n` being at least 1.
fn counted(list: &[String], n: usize) -> String {
    list.get(n.min(list.len()).saturating_sub(1))
        .cloned()
        .unwrap_or_default()
}

/// The window's word, or the English one where it gave none.
fn or_english(word: Option<&String>, english: &str) -> String {
    word.filter(|w| !w.is_empty())
        .map_or_else(|| english.to_owned(), String::clone)
}

/// The tray menu's entry that stops everything.
pub fn stop_all_text(words: Option<&NativeWords>) -> String {
    or_english(words.map(|w| &w.stop_all), "Stop everything")
}

/// Said once, when the window first goes to the tray.
pub fn still_here_text(words: Option<&NativeWords>) -> String {
    or_english(
        words.map(|w| &w.still_here),
        "Galamay is still running here. Quit it from this icon.",
    )
}

/// The tooltip with the line that says the AI works.
pub fn with_working(tip: &str, words: Option<&NativeWords>) -> String {
    let line = or_english(words.map(|w| &w.working), "The AI is working");
    match words {
        Some(_) => format!("{tip}\n{line}"),
        None => format!("{tip}. {line}"),
    }
}

/// How long a task must have taken for its end to be worth saying.
const WORTH_SAYING: Duration = Duration::from_secs(30);

/// News of a task for someone who is not looking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskNews {
    /// A long one ended.
    Finished,
    /// A long one failed.
    StoppedEarly,
    /// It paused, and goes on only with the user.
    Paused,
}

/// The notification about a task: no goal and no path.
pub fn task_text(news: TaskNews, words: Option<&NativeWords>) -> String {
    match news {
        TaskNews::Finished => or_english(words.map(|w| &w.finished), "The AI finished a task."),
        TaskNews::StoppedEarly => or_english(
            words.map(|w| &w.stopped_early),
            "A task of the AI stopped early.",
        ),
        TaskNews::Paused => or_english(
            words.map(|w| &w.paused),
            "A task of the AI is paused. Open Galamay to see why.",
        ),
    }
}

/// When each open task was first seen, and how it stood last.
#[derive(Default)]
pub struct TaskTimes(HashMap<String, (Instant, TaskState)>);

impl TaskTimes {
    /// What there is to say now that `task` is in `state`.
    pub fn news(&mut self, task: &str, state: TaskState, now: Instant) -> Option<TaskNews> {
        let ended = match state {
            TaskState::Done => Some(TaskNews::Finished),
            TaskState::Failed => Some(TaskNews::StoppedEarly),
            // The user's own Stop is no news to the user.
            TaskState::Stopped => None,
            TaskState::Running | TaskState::WaitingApproval | TaskState::Paused => {
                let seen = self
                    .0
                    .entry(task.to_owned())
                    .or_insert((now, TaskState::Running));
                let before = std::mem::replace(&mut seen.1, state);
                return (state == TaskState::Paused && before != TaskState::Paused)
                    .then_some(TaskNews::Paused);
            }
        };
        let since = self.0.remove(task);
        ended.filter(|_| since.is_some_and(|(at, _)| now.duration_since(at) > WORTH_SAYING))
    }
}

/// The notification's text.
pub fn text(waiting: usize, words: Option<&NativeWords>) -> String {
    if let Some(w) = words {
        return counted(&w.waiting, waiting);
    }
    if waiting == 1 {
        "1 request waits for your answer.".to_owned()
    } else {
        format!("{waiting} requests wait for your answer.")
    }
}

/// The tray icon's tooltip: what waits, and the approval mode in force.
pub fn tray_tip(
    waiting: usize,
    mode: Option<ApprovalMode>,
    running: usize,
    words: Option<&NativeWords>,
) -> String {
    if let Some(w) = words {
        let mut lines = vec![match waiting {
            0 => "Galamay".to_owned(),
            n => counted(&w.tip, n),
        }];
        let name = mode.and_then(|m| serde_json::to_value(m).ok());
        lines.extend(
            name.and_then(|n| w.modes.get(n.as_str().unwrap_or_default()))
                .cloned(),
        );
        if running > 0 {
            lines.push(counted(&w.running, running));
        }
        return lines.join("\n");
    }
    let mut tip = match waiting {
        0 => "Galamay".to_owned(),
        1 => "Galamay: 1 request needs your answer".to_owned(),
        n => format!("Galamay: {n} requests need your answer"),
    };
    if let Some(m) = mode {
        tip.push_str(". Approval mode: ");
        tip.push_str(m.label());
    }
    match running {
        0 => {}
        1 => tip.push_str(". 1 process running"),
        n => tip.push_str(&format!(". {n} processes running")),
    }
    tip
}

/// The text of a notification about one of the AI's processes: the
/// engine's plain notice, which names the process by its program and id,
/// never a path. The engine writes English, so in another language the
/// notification gives the name and says that there is news.
pub fn process_text(name: &str, what: &str, words: Option<&NativeWords>) -> String {
    words.map_or_else(
        || format!("A process started by the AI: {what}"),
        |w| format!("{name}: {}", w.process),
    )
}

/// Shows a notification with `body`; `opened` runs when it is clicked.
#[cfg(windows)]
pub fn show_text(identifier: &str, body: String, opened: impl Fn() + Send + 'static) {
    show_by(
        crate::shell::offscreen(),
        toast,
        identifier,
        body,
        Box::new(opened),
    );
}

/// `show` puts the notification on the screen, under the id it is given.
#[cfg(windows)]
fn show_by(
    offscreen: bool,
    show: fn(String, String, Opened),
    identifier: &str,
    body: String,
    opened: Opened,
) {
    // A test run shows nothing on the user's screen.
    if offscreen {
        return;
    }
    let id = toast_id(
        std::env::current_exe().ok().as_deref(),
        crate::portable::folder().is_some(),
        identifier,
    );
    show(id, body, opened);
}

#[cfg(windows)]
fn toast(id: String, body: String, opened: Opened) {
    std::thread::spawn(move || {
        let _ = tauri_winrt_notification::Toast::new(&id)
            .title("Galamay")
            .text1(&body)
            .on_activated(on_click(opened))
            .show();
    });
}

/// Which id the notification is shown under. A copy that is not installed has
/// no Start menu entry under its own id, and Windows shows nothing for it; it
/// borrows PowerShell's, as the Tauri notification plugin does.
#[cfg(windows)]
fn toast_id(exe: Option<&std::path::Path>, portable: bool, identifier: &str) -> String {
    let installed = exe
        .and_then(std::path::Path::parent)
        .is_some_and(|d| !d.ends_with("target/debug") && !d.ends_with("target/release"))
        && !portable;
    if installed {
        identifier.to_owned()
    } else {
        tauri_winrt_notification::Toast::POWERSHELL_APP_ID.to_owned()
    }
}

/// What a click on the notification does.
#[cfg(windows)]
fn on_click<E>(
    opened: impl Fn() + Send + 'static,
) -> impl Fn(Option<String>) -> Result<(), E> + Send + 'static {
    move |_| {
        opened();
        Ok(())
    }
}

/// Shows a notification with `body`; `opened` runs when it is clicked.
#[cfg(not(windows))]
pub fn show_text(identifier: &str, body: String, opened: impl Fn() + Send + 'static) {
    // A test run shows nothing on the user's screen.
    if crate::shell::offscreen() {
        return;
    }
    let identifier = identifier.to_owned();
    std::thread::spawn(move || {
        let mut n = notify_rust::Notification::new();
        n.appname("Galamay").summary("Galamay").body(&body);
        #[cfg(target_os = "macos")]
        {
            let _ = (notify_rust::set_application(&identifier), opened);
            let _ = n.show();
        }
        #[cfg(not(target_os = "macos"))]
        {
            n.icon("galamay")
                .hint(notify_rust::Hint::DesktopEntry(identifier))
                .action("default", "Open");
            if let Ok(shown) = n.show() {
                shown.wait_for_action(|action| {
                    if action == "default" {
                        opened();
                    }
                });
            }
        }
    });
}

#[cfg(test)]
#[path = "notify_task_tests.rs"]
mod task_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn words() -> NativeWords {
        let list = |s: &str| (1..=COUNTED).map(|n| format!("{n} {s}")).collect();
        NativeWords {
            open: "auf".into(),
            quit: "zu".into(),
            waiting: list("warten"),
            tip: list("offen"),
            running: list("laufen"),
            modes: HashMap::from([("accept_edits".to_owned(), "Modus".to_owned())]),
            process: "Neues".into(),
            schedule: "Plan".into(),
            stop_all: "Alles anhalten".into(),
            still_here: "Noch da".into(),
            working: "Arbeitet".into(),
            finished: "Fertig".into(),
            stopped_early: "Abgebrochen".into(),
            paused: "Angehalten".into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_an_installed_copy_notifies_under_its_own_name() {
        use std::path::Path;
        use tauri_winrt_notification::Toast;
        let id =
            |exe: Option<&str>, portable| toast_id(exe.map(Path::new), portable, "com.example.app");
        let installed = r"C:\Program Files\Galamay\galamay.exe";
        assert_eq!(id(Some(installed), false), "com.example.app");
        for (exe, portable) in [
            (Some(installed), true),
            (Some(r"C:\code\target\debug\galamay.exe"), false),
            (Some(r"C:\code\target\release\galamay.exe"), false),
            (Some(""), false),
            (None, false),
        ] {
            assert_eq!(id(exe, portable), Toast::POWERSHELL_APP_ID, "{exe:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_test_run_shows_no_notification_and_any_other_shows_its_text() {
        use std::cell::RefCell;
        thread_local!(static SHOWN: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) });
        let show: fn(String, String, Opened) = |id, body, opened| {
            opened();
            SHOWN.with_borrow_mut(|s| s.push((id, body)));
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let ask = |offscreen| {
            let tx = tx.clone();
            let opened: Opened = Box::new(move || tx.send(()).unwrap());
            show_by(
                offscreen,
                show,
                "com.example.app",
                "Two wait.".into(),
                opened,
            );
            SHOWN.take()
        };
        assert_eq!(ask(true), []);
        assert!(rx.try_recv().is_err());
        let id = toast_id(
            std::env::current_exe().ok().as_deref(),
            false,
            "com.example.app",
        );
        assert_eq!(ask(false), [(id, "Two wait.".to_owned())]);
        assert_eq!(rx.try_recv(), Ok(()), "a click reaches what was given");
    }

    #[cfg(windows)]
    #[test]
    fn a_click_on_the_notification_does_what_it_was_given() {
        let (tx, rx) = std::sync::mpsc::channel();
        let click = on_click::<()>(move || tx.send(()).unwrap());
        assert!(rx.try_recv().is_err(), "nothing happens before the click");
        assert_eq!(click(None), Ok(()));
        assert_eq!(rx.try_recv(), Ok(()));
    }

    /// Shows one real notification, so only on a machine that is thrown away.
    #[test]
    #[ignore = "real desktop"]
    fn a_notification_is_shown_on_a_real_desktop() -> Result<(), String> {
        if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() != Ok("1") {
            return Err("needs GALAMAY_REAL_DESKTOP=1".into());
        }
        show_text(
            "com.galamay.test",
            "A notification of the tests.".into(),
            || {},
        );
        // It is shown from a thread of its own.
        std::thread::sleep(std::time::Duration::from_secs(2));
        Ok(())
    }

    /// Linux hands notifications to a program of the desktop over D-Bus. The one
    /// here is `python3-dbusmock`'s, on a bus of its own (`dbus-run-session`).
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "real desktop"]
    fn a_click_on_a_notification_is_told_apart_from_closing_it() -> Result<(), String> {
        use std::process::{Child, Command};
        use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
        use std::time::{Duration, Instant};

        if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() != Ok("1") {
            return Err("needs GALAMAY_REAL_DESKTOP=1".into());
        }
        struct Desktop(Child);
        impl Drop for Desktop {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        const NAME: &str = "org.freedesktop.Notifications";
        const PATH: &str = "/org/freedesktop/Notifications";
        fn call(method: &str, args: &[&str]) -> bool {
            Command::new("gdbus")
                .args(["call", "--session", "--dest", NAME, "--object-path", PATH])
                .args(["--method", method])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        }
        fn shown() -> Receiver<()> {
            let (tx, rx) = channel();
            show_text(
                "com.galamay.test",
                "A text of the tests.".into(),
                move || {
                    tx.send(()).unwrap();
                },
            );
            rx
        }
        /// Says it over and over, for the program may not listen yet, until the
        /// notification is done with.
        fn said(rx: &Receiver<()>, signal: &str, kinds: &str, values: &str) -> bool {
            let end = Instant::now() + Duration::from_secs(30);
            loop {
                assert!(Instant::now() < end, "{signal} was never heard");
                assert!(call(
                    "org.freedesktop.DBus.Mock.EmitSignal",
                    &[NAME, signal, kinds, values]
                ));
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(()) => return true,
                    Err(RecvTimeoutError::Disconnected) => return false,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        }

        // No program shows notifications: Galamay goes on.
        let nobody = shown().recv_timeout(Duration::from_secs(30));
        assert_eq!(nobody, Err(RecvTimeoutError::Disconnected));

        let _desktop = Desktop(
            Command::new("python3")
                .args(["-m", "dbusmock", "--template", "notification_daemon"])
                .spawn()
                .map_err(|e| e.to_string())?,
        );
        let end = Instant::now() + Duration::from_secs(30);
        while !call(&format!("{NAME}.GetServerInformation"), &[]) {
            assert!(Instant::now() < end, "the stand-in never came");
            std::thread::sleep(Duration::from_millis(100));
        }
        let first = shown();
        assert!(said(
            &first,
            "ActionInvoked",
            "us",
            "[<uint32 1>, <'default'>]"
        ));
        let second = shown();
        assert!(!said(
            &second,
            "NotificationClosed",
            "uu",
            "[<uint32 2>, <uint32 2>]"
        ));
        Ok(())
    }

    #[test]
    fn another_language_gives_its_own_words() {
        let w = words();
        assert!(w.check().is_ok());
        assert_eq!(
            tray_tip(2, Some(ApprovalMode::AcceptEdits), 1, Some(&w)),
            "2 offen\nModus\n1 laufen"
        );
        assert_eq!(tray_tip(0, None, 0, Some(&w)), "Galamay");
        assert_eq!(text(1, Some(&w)), "1 warten");
        assert_eq!(text(4000, Some(&w)), "100 warten");
        assert_eq!(process_text("p3", "p3 ended.", Some(&w)), "p3: Neues");
    }

    #[test]
    fn words_that_cannot_be_shown_are_refused() {
        for spoil in [
            (|w| w.open = String::new()) as fn(&mut NativeWords),
            |w| w.quit = "a\nb".into(),
            |w| w.process = "x".repeat(MAX_WORDS + 1),
            |w| w.tip.clear(),
        ] {
            let mut w = words();
            spoil(&mut w);
            assert!(w.check().is_err());
        }
    }

    #[test]
    fn the_tray_says_what_waits_and_the_mode() {
        use galamay_engine::ApprovalMode;
        assert_eq!(tray_tip(0, None, 0, None), "Galamay");
        assert_eq!(
            tray_tip(0, Some(ApprovalMode::Manual), 0, None),
            "Galamay. Approval mode: Manual"
        );
        assert_eq!(
            tray_tip(2, Some(ApprovalMode::AcceptEdits), 1, None),
            "Galamay: 2 requests need your answer. Approval mode: Accept edits. 1 process running"
        );
        assert_eq!(
            tray_tip(1, Some(ApprovalMode::Bypass), 3, None),
            "Galamay: 1 request needs your answer. Approval mode: Bypass. 3 processes running"
        );
        assert_eq!(
            process_text("p3", "p3 was stopped at its time limit.", None),
            "A process started by the AI: p3 was stopped at its time limit."
        );
    }

    #[test]
    fn says_how_many_and_nothing_else() {
        assert_eq!(text(1, None), "1 request waits for your answer.");
        assert_eq!(text(2, None), "2 requests wait for your answer.");
    }

    #[test]
    fn only_more_changes_while_hidden_and_on_are_announced() {
        let last = Mutex::new(0);
        // Seen in the window: no notification, but counted.
        assert!(!should_notify(&last, 1, false, true));
        // Hidden, nothing new: none.
        assert!(!should_notify(&last, 1, true, true));
        // A second one arrives while hidden.
        assert!(should_notify(&last, 2, true, true));
        // One is answered in the browser: none.
        assert!(!should_notify(&last, 1, true, true));
        // Another arrives: 2 again, more than the 1 now.
        assert!(should_notify(&last, 2, true, true));
        // Turned off in Settings.
        assert!(!should_notify(&last, 3, true, false));
        assert!(!should_notify(&last, 0, true, true));
        assert!(should_notify(&last, 1, true, true));
    }

    #[test]
    fn counted_words_must_be_given_for_every_count() {
        for spoil in [
            (|w| {
                w.waiting.pop();
            }) as fn(&mut NativeWords),
            |w| w.running.push("one more".into()),
            |w| w.running[99] = String::new(),
            |w| w.schedule = String::new(),
            |w| {
                w.modes = (0..17).map(|n| (n.to_string(), "x".into())).collect();
            },
            |w| {
                w.modes.insert("auto".into(), "a\u{7}b".into());
            },
        ] {
            let mut w = words();
            spoil(&mut w);
            assert!(matches!(w.check(), Err(AppError::Invalid(_))));
        }
        let mut w = words();
        w.open = "x".repeat(MAX_WORDS);
        assert!(w.check().is_ok(), "the longest that is taken");
    }

    #[test]
    fn a_mode_with_no_word_is_left_out_of_the_tooltip() {
        let w = words();
        assert_eq!(
            tray_tip(1, Some(ApprovalMode::Auto), 0, Some(&w)),
            "1 offen"
        );
        // Words that were never checked give an empty line, not a panic.
        let mut empty = words();
        empty.waiting.clear();
        assert_eq!(text(3, Some(&empty)), "");
    }
}

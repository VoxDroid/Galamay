//! The notification that changes or plans wait for an answer while the window is
//! hidden. It says how many, never which files or folders. On Windows and
//! Linux a click on it while it is on screen opens the window at Approvals;
//! on Windows one from the notification centre starts Galamay through its
//! Start menu entry, which shows the running window. It is shown from Rust
//! only; the window's page has no way to show notifications.

use std::collections::HashMap;
use std::sync::Mutex;

use galamay_engine::ApprovalMode;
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
}

impl NativeWords {
    /// Refuses words that are missing, too long or hold control characters.
    pub fn check(&self) -> Result<(), AppError> {
        let counted = [&self.waiting, &self.tip, &self.running];
        let one = [&self.open, &self.quit, &self.process, &self.schedule];
        let ok = |s: &String| {
            !s.is_empty() && s.chars().count() <= MAX_WORDS && !s.chars().any(char::is_control)
        };
        if counted.iter().all(|c| c.len() == COUNTED)
            && self.modes.len() <= 16
            && counted.into_iter().flatten().all(ok)
            && one.into_iter().chain(self.modes.values()).all(ok)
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
/// engine's plain notice, which names the process by its id, never a path.
/// The engine writes English, so in another language the notification says
/// only that there is news.
pub fn process_text(what: &str, words: Option<&NativeWords>) -> String {
    words.map_or_else(
        || format!("A process started by the AI: {what}"),
        |w| w.process.clone(),
    )
}

/// Shows a notification with `body`; `opened` runs when it is clicked.
#[cfg(windows)]
pub fn show_text(identifier: &str, body: String, opened: impl Fn() + Send + 'static) {
    use tauri_winrt_notification::Toast;
    // A test run shows nothing on the user's screen.
    if crate::shell::offscreen() {
        return;
    }
    // A copy that is not installed has no Start menu entry under its own id,
    // and Windows shows nothing for it; it borrows PowerShell's, as the
    // Tauri notification plugin does.
    let installed = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        .is_some_and(|d| !d.ends_with("target/debug") && !d.ends_with("target/release"))
        && crate::portable::folder().is_none();
    let id = if installed {
        identifier.to_owned()
    } else {
        Toast::POWERSHELL_APP_ID.to_owned()
    };
    std::thread::spawn(move || {
        let _ = Toast::new(&id)
            .title("Galamay")
            .text1(&body)
            .on_activated(move |_| {
                opened();
                Ok(())
            })
            .show();
    });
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
        }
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
        assert_eq!(process_text("p3 ended.", Some(&w)), "Neues");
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
            process_text("p3 was stopped at its time limit.", None),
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

//! The notification that changes or plans wait for an answer while the window is
//! hidden. It says how many, never which files or folders. On Windows and
//! Linux a click on it while it is on screen opens the window at Approvals;
//! on Windows one from the notification centre starts Galamay through its
//! Start menu entry, which shows the running window. It is shown from Rust
//! only; the window's page has no way to show notifications.

use std::sync::Mutex;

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

/// The notification's text.
pub fn text(waiting: usize) -> String {
    if waiting == 1 {
        "1 request waits for your answer.".to_owned()
    } else {
        format!("{waiting} requests wait for your answer.")
    }
}

/// The tray icon's tooltip: what waits, and the approval mode in force.
pub fn tray_tip(
    waiting: usize,
    mode: Option<galamay_engine::ApprovalMode>,
    running: usize,
) -> String {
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
pub fn process_text(what: &str) -> String {
    format!("A process started by the AI: {what}")
}

/// Shows the notification that `waiting` changes wait for an answer.
pub fn show(identifier: &str, waiting: usize, opened: impl Fn() + Send + 'static) {
    show_text(identifier, text(waiting), opened);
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
mod tests {
    use super::*;

    #[test]
    fn the_tray_says_what_waits_and_the_mode() {
        use galamay_engine::ApprovalMode;
        assert_eq!(tray_tip(0, None, 0), "Galamay");
        assert_eq!(
            tray_tip(0, Some(ApprovalMode::Manual), 0),
            "Galamay. Approval mode: Manual"
        );
        assert_eq!(
            tray_tip(2, Some(ApprovalMode::AcceptEdits), 1),
            "Galamay: 2 requests need your answer. Approval mode: Accept edits. 1 process running"
        );
        assert_eq!(
            tray_tip(1, Some(ApprovalMode::Bypass), 3),
            "Galamay: 1 request needs your answer. Approval mode: Bypass. 3 processes running"
        );
        assert_eq!(
            process_text("p3 was stopped at its time limit."),
            "A process started by the AI: p3 was stopped at its time limit."
        );
    }

    #[test]
    fn says_how_many_and_nothing_else() {
        assert_eq!(text(1), "1 request waits for your answer.");
        assert_eq!(text(2), "2 requests wait for your answer.");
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
}

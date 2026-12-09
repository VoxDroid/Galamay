//! The Windows notification that changes wait for an answer while the
//! window is hidden. It says how many, never which files or folders. A click
//! on it while it is on screen opens the window at Approvals; one from the
//! notification centre starts Galamay through its Start menu entry, which
//! shows the running window. It is shown from Rust only; the window's page
//! has no way to show notifications.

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
        "1 change waits for your answer.".to_owned()
    } else {
        format!("{waiting} changes wait for your answer.")
    }
}

/// The tray icon's tooltip: what waits, and the approval mode in force.
pub fn tray_tip(waiting: usize, mode: Option<galamay_engine::ApprovalMode>) -> String {
    let mut tip = match waiting {
        0 => "Galamay".to_owned(),
        1 => "Galamay: 1 request needs your answer".to_owned(),
        n => format!("Galamay: {n} requests need your answer"),
    };
    if let Some(m) = mode {
        tip.push_str(". Approval mode: ");
        tip.push_str(m.label());
    }
    tip
}

/// Shows the notification; `opened` runs when it is clicked.
#[cfg(windows)]
pub fn show(identifier: &str, waiting: usize, opened: impl Fn() + Send + 'static) {
    use tauri_winrt_notification::Toast;
    // A copy that is not installed has no Start menu entry under its own id,
    // and Windows shows nothing for it; it borrows PowerShell's, as the
    // Tauri notification plugin does.
    let installed = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.to_path_buf()))
        .is_some_and(|d| !d.ends_with("target/debug") && !d.ends_with("target/release"));
    let id = if installed {
        identifier.to_owned()
    } else {
        Toast::POWERSHELL_APP_ID.to_owned()
    };
    let body = text(waiting);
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

/// No notifications outside Windows.
#[cfg(not(windows))]
pub fn show(_identifier: &str, _waiting: usize, _opened: impl Fn() + Send + 'static) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_says_what_waits_and_the_mode() {
        use galamay_engine::ApprovalMode;
        assert_eq!(tray_tip(0, None), "Galamay");
        assert_eq!(
            tray_tip(0, Some(ApprovalMode::Manual)),
            "Galamay. Approval mode: Manual"
        );
        assert_eq!(
            tray_tip(2, Some(ApprovalMode::AcceptEdits)),
            "Galamay: 2 requests need your answer. Approval mode: Accept edits"
        );
        assert_eq!(
            tray_tip(1, Some(ApprovalMode::Bypass)),
            "Galamay: 1 request needs your answer. Approval mode: Bypass"
        );
    }

    #[test]
    fn says_how_many_and_nothing_else() {
        assert_eq!(text(1), "1 change waits for your answer.");
        assert_eq!(text(2), "2 changes wait for your answer.");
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

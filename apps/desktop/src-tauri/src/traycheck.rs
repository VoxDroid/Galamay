//! Whether the desktop shows tray icons. Windows and macOS always do. A Linux
//! desktop does when something on the session bus hosts status notifier items,
//! which GNOME without an extension does not. Where the answer is not known it
//! is no: Galamay then asks before it hides and does not start out of sight.

use std::process::Command;

/// Whether an icon in the tray would be seen.
pub fn there() -> bool {
    there_on(std::env::consts::OS, || answer(question()))
}

fn there_on(os: &str, ask: impl FnOnce() -> Option<String>) -> bool {
    os != "linux" || ask().is_some_and(|said| said.contains("boolean true"))
}

/// Asks the bus whether a host of status notifier items is there.
fn question() -> Command {
    let mut asked = Command::new("dbus-send");
    asked.args([
        "--session",
        "--print-reply",
        // A bus that does not answer must not hold the window up.
        "--reply-timeout=1000",
        "--dest=org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.freedesktop.DBus.Properties.Get",
        "string:org.kde.StatusNotifierWatcher",
        "string:IsStatusNotifierHostRegistered",
    ]);
    // A program of the system, not of the AppImage.
    galamay_engine::clean_env(&mut asked);
    asked
}

/// What the program printed, when it ran and succeeded.
fn answer(mut asked: Command) -> Option<String> {
    asked
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_and_macos_have_a_tray_without_being_asked() {
        for os in ["windows", "macos"] {
            assert!(there_on(os, || unreachable!("nothing is asked")), "{os}");
        }
    }

    #[test]
    fn a_linux_desktop_has_one_only_when_the_bus_says_so() {
        for (said, want) in [
            (Some("method return\n   variant       boolean true\n"), true),
            (
                Some("method return\n   variant       boolean false\n"),
                false,
            ),
            (Some(""), false),
            (None, false),
        ] {
            assert_eq!(
                there_on("linux", || said.map(str::to_owned)),
                want,
                "{said:?}"
            );
        }
        // And what this computer says of itself is taken without harm.
        assert!(there() || cfg!(target_os = "linux"));
    }

    #[test]
    fn the_question_asks_for_the_host_of_the_icons() {
        let asked = question();
        assert_eq!(asked.get_program(), "dbus-send");
        let args: Vec<_> = asked.get_args().collect();
        assert_eq!(
            args.last().and_then(|a| a.to_str()),
            Some("string:IsStatusNotifierHostRegistered")
        );
    }

    #[test]
    fn only_a_program_that_succeeds_is_believed() {
        // This test program: asked to name its tests, and asked nonsense.
        let run = |arg: &str| {
            let mut c = Command::new(std::env::current_exe().unwrap());
            c.args(["--list", arg]);
            answer(c)
        };
        assert!(run("traycheck").is_some_and(|said| said.contains("traycheck::tests")));
        assert_eq!(run("--no-such-switch"), None);
        assert_eq!(answer(Command::new("galamay-test-no-such-program")), None);
    }
}

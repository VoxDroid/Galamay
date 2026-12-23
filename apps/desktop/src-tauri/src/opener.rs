//! Opens a page, a folder or a file in the program the system uses for it:
//! Explorer on Windows, `open` on macOS, `xdg-open` on Linux. What is opened
//! is always chosen by Galamay, never text the window or the AI sent.

use std::ffi::OsStr;
use std::process::{Command, Stdio};

use crate::error::AppError;

/// Opens `what` (an address, a folder or a file). `name` says in the error
/// what could not be opened, such as `the page`.
pub fn open(what: impl AsRef<OsStr>, name: &str) -> Result<(), AppError> {
    let mut cmd = Command::new(if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    });
    cmd.arg(what);
    start(cmd, name)
}

/// Opens a web address that carries a query, as a sign-in's does, in the
/// default browser. The engine made the address; still, only `https` and
/// `http` go on, with no space or quote in them.
pub fn open_address(address: &str) -> Result<(), AppError> {
    if !plain_web_address(address) {
        return Err(AppError::Failed(
            "Galamay did not open the page: the address is not a web address.".into(),
        ));
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Unquoted, Explorer reads `=` and `,` as its own and opens a folder.
        let mut cmd = Command::new("explorer.exe");
        cmd.raw_arg(format!("\"{address}\""));
        start(cmd, "the page")
    }
    #[cfg(not(windows))]
    {
        open(address, "the page")
    }
}

fn plain_web_address(address: &str) -> bool {
    (address.starts_with("https://") || address.starts_with("http://"))
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\'))
}

/// Opens a text file in a program that shows text whatever the file's type
/// is set to, where the system has one (Notepad, TextEdit).
pub fn open_text(file: &std::path::Path) -> Result<(), AppError> {
    let mut cmd = if cfg!(windows) {
        Command::new("notepad.exe")
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-t");
        c
    } else {
        Command::new("xdg-open")
    };
    cmd.arg(file);
    start(cmd, "the file")
}

fn start(mut cmd: Command, name: &str) -> Result<(), AppError> {
    galamay_engine::clean_env(&mut cmd);
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match child {
        Ok(mut child) => {
            // Waited for, so that nothing of it is left behind when it ends.
            std::thread::spawn(move || child.wait());
            Ok(())
        }
        Err(_) => Err(AppError::Failed(format!(
            "Galamay could not open {name}: the system's own program for it did not start."
        ))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_web_addresses_are_opened() {
        assert!(super::plain_web_address("https://a.example/x?a=1&b=2,3"));
        for bad in [
            "file:///c",
            "https://a b",
            "https://a\"b",
            "C:\\x",
            "ms-settings:x",
        ] {
            assert!(!super::plain_web_address(bad), "{bad}");
        }
    }

    #[test]
    fn an_address_that_is_not_a_web_address_opens_nothing() {
        for bad in ["file:///c", "https://a b", "C:\\x", ""] {
            match super::open_address(bad) {
                Err(crate::error::AppError::Failed(m)) => {
                    assert!(m.contains("not a web address"), "{m}");
                }
                other => panic!("{bad:?}: {other:?}"),
            }
        }
    }

    #[test]
    fn a_program_that_does_not_start_is_told_to_the_user() {
        let cmd = std::process::Command::new("galamay-test-no-such-program");
        let e = super::start(cmd, "the page").unwrap_err();
        assert_eq!(
            e.to_string(),
            "Galamay could not open the page: the system's own program for it did not start."
        );
    }

    #[test]
    fn a_program_that_starts_is_success() {
        // This test program, asked only to name its tests: it opens nothing.
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.args(["--list", "no-test-has-this-name"]);
        assert!(super::start(cmd, "the page").is_ok());
    }
}

//! Opens a page, a folder or a file in the program the system uses for it:
//! Explorer on Windows, `open` on macOS, `xdg-open` on Linux. What is opened
//! is always chosen by Galamay, never text the window or the AI sent.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::AppError;

/// The command that opens `what` (an address, a folder or a file) on the
/// system `os` (as [`std::env::consts::OS`] names it). The caller starts it,
/// with [`start`] in the program.
pub fn open(os: &str, what: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(match os {
        "windows" => "explorer.exe",
        "macos" => "/usr/bin/open",
        _ => "xdg-open",
    });
    cmd.arg(what);
    cmd
}

/// Opens a web address that carries a query, as a sign-in's does, in the
/// default browser. The engine made the address; still, only `https` and
/// `http` go on, with no space or quote in them.
pub fn open_address(address: &str) -> Result<Command, AppError> {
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
        Ok(cmd)
    }
    #[cfg(not(windows))]
    {
        Ok(open(std::env::consts::OS, address))
    }
}

fn plain_web_address(address: &str) -> bool {
    (address.starts_with("https://") || address.starts_with("http://"))
        && !address
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\\'))
}

/// The command that opens a text file on the system `os` in a program that
/// shows text whatever the file's type is set to, where the system has one
/// (Notepad, TextEdit).
pub fn open_text(os: &str, file: &Path) -> Command {
    let mut cmd = match os {
        "windows" => Command::new("notepad.exe"),
        "macos" => {
            let mut c = Command::new("/usr/bin/open");
            c.arg("-t");
            c
        }
        _ => Command::new("xdg-open"),
    };
    cmd.arg(file);
    cmd
}

/// Starts it. `name` says in the error what could not be opened, such as
/// `the page`.
pub fn start(mut cmd: Command, name: &str) -> Result<(), AppError> {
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
    use std::path::Path;
    use std::process::Command;

    /// The program and the arguments, as they were given.
    fn parts(cmd: &Command) -> Vec<String> {
        std::iter::once(cmd.get_program())
            .chain(cmd.get_args())
            .map(|a| a.to_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn each_system_opens_with_its_own_program_and_one_argument() {
        for (os, program) in [
            ("windows", "explorer.exe"),
            ("macos", "/usr/bin/open"),
            ("linux", "xdg-open"),
        ] {
            let cmd = super::open(os, "a folder & more");
            assert_eq!(parts(&cmd), [program, "a folder & more"]);
        }
    }

    #[test]
    fn a_text_file_is_shown_as_text_whatever_its_type_is_set_to() {
        let file = Path::new("notes.cmd");
        for (os, want) in [
            ("windows", vec!["notepad.exe", "notes.cmd"]),
            ("macos", vec!["/usr/bin/open", "-t", "notes.cmd"]),
            ("linux", vec!["xdg-open", "notes.cmd"]),
        ] {
            assert_eq!(parts(&super::open_text(os, file)), want);
        }
    }

    #[test]
    fn a_web_address_with_a_query_reaches_the_system_whole() {
        let cmd = super::open_address("https://a.example/in?x=1&y=2,3").unwrap();
        if cfg!(windows) {
            // Quoted, so Explorer does not read `=` and `,` as its own.
            assert_eq!(
                parts(&cmd),
                ["explorer.exe", "\"https://a.example/in?x=1&y=2,3\""]
            );
        } else {
            assert_eq!(
                parts(&cmd).last().unwrap(),
                "https://a.example/in?x=1&y=2,3"
            );
        }
    }

    #[test]
    fn only_web_addresses_are_opened() {
        assert!(super::plain_web_address("https://a.example/x?a=1&b=2,3"));
        for bad in [
            "file:///c",
            "https://a b",
            "https://a\"b",
            "https://a\u{1}b",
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

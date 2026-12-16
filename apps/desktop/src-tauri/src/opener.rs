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

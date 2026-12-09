//! Starting Galamay when the user signs in to Windows: one string value in
//! the current user's `Run` key. Only that key is written (never the
//! machine's, even when Galamay runs as administrator), and Windows is asked
//! each time whether the value is there, so nothing about it is kept in the
//! data folder. Turning it off also removes the value Task Manager keeps for
//! it under `StartupApproved`, if there is one, so nothing is left behind.

use std::path::Path;

use crate::error::AppError;

/// The flag the `Run` value starts Galamay with.
pub const AUTOSTART_FLAG: &str = "--autostart";

/// The `Run` value's name and the arguments it starts Galamay with. A data
/// folder that was given is passed on, and named in the value, so each data
/// folder has its own.
pub fn entry(given_data_dir: Option<&Path>, data_dir_flag: &str) -> (String, Vec<String>) {
    let mut args = vec![AUTOSTART_FLAG.to_owned()];
    match given_data_dir {
        Some(dir) => {
            args.push(format!("{data_dir_flag}{}", dir.display()));
            (format!("Galamay ({})", dir.display()), args)
        }
        None => ("Galamay".to_owned(), args),
    }
}

/// One argument quoted for a Windows command line: in double quotes, with
/// the backslashes before a quote or the end doubled, as programs split it.
fn quoted(arg: &str) -> String {
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
                continue;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', slashes));
                slashes = 0;
                out.push(c);
                continue;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    out
}

/// The command line the `Run` value holds.
fn command_line(exe: &str, args: &[String]) -> String {
    std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(quoted)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The start-at-sign-in entry for this copy of Galamay.
pub struct Autostart {
    name: String,
    command: Option<String>,
}

impl Autostart {
    /// For the running executable, with the value name and arguments
    /// [`entry`] gives.
    pub fn new(name: &str, args: &[String]) -> Self {
        let command = std::env::current_exe()
            .ok()
            .and_then(|e| e.to_str().map(|e| command_line(e, args)));
        Self {
            name: name.to_owned(),
            command,
        }
    }

    /// Whether Windows starts Galamay at sign-in.
    pub fn is_on(&self) -> bool {
        imp::is_on(&self.name)
    }

    /// Turns it on or off. Returns whether it is on now.
    pub fn set(&self, on: bool) -> Result<bool, AppError> {
        let done = match (&self.command, on) {
            (Some(command), true) => imp::add(&self.name, command),
            (_, false) => imp::remove(&self.name),
            (None, true) => false,
        };
        if done {
            Ok(self.is_on())
        } else if on {
            Err(AppError::Failed(
                "Windows did not let Galamay add itself to the programs that start when you sign in."
                    .into(),
            ))
        } else {
            Err(AppError::Failed(
                "Windows did not let Galamay remove itself from the programs that start when you sign in."
                    .into(),
            ))
        }
    }
}

#[cfg(windows)]
mod imp {
    use windows_registry::CURRENT_USER;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    /// `ERROR_FILE_NOT_FOUND` as an HRESULT.
    const NOT_FOUND: i32 = 0x8007_0002_u32.cast_signed();

    pub fn is_on(name: &str) -> bool {
        let there = CURRENT_USER
            .open(RUN)
            .and_then(|k| k.get_string(name))
            .is_ok();
        // Turned off in Task Manager: the first byte is odd there.
        let disabled = CURRENT_USER
            .open(APPROVED)
            .and_then(|k| k.get_value(name))
            .is_ok_and(|v| v.first().is_some_and(|b| b % 2 == 1));
        there && !disabled
    }

    pub fn add(name: &str, command: &str) -> bool {
        let added = CURRENT_USER
            .create(RUN)
            .and_then(|k| k.set_string(name, command))
            .is_ok();
        // Turning it on here also undoes a "Disabled" from Task Manager.
        if added {
            let _ = forget_approval(name);
        }
        added
    }

    pub fn remove(name: &str) -> bool {
        let removed = match CURRENT_USER
            .options()
            .write()
            .open(RUN)
            .and_then(|k| k.remove_value(name))
        {
            Ok(()) => true,
            Err(e) => e.code().0 == NOT_FOUND,
        };
        removed && forget_approval(name)
    }

    fn forget_approval(name: &str) -> bool {
        match CURRENT_USER
            .options()
            .write()
            .open(APPROVED)
            .and_then(|k| k.remove_value(name))
        {
            Ok(()) => true,
            Err(e) => e.code().0 == NOT_FOUND,
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn is_on(_name: &str) -> bool {
        false
    }
    pub fn add(_name: &str, _command: &str) -> bool {
        false
    }
    pub fn remove(_name: &str) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_data_folder_has_the_plain_entry() {
        let (name, args) = entry(None, "--data-dir=");
        assert_eq!(name, "Galamay");
        assert_eq!(args, ["--autostart"]);
    }

    #[test]
    fn a_given_data_folder_is_named_and_passed_on() {
        let dir = Path::new(r"C:\Data\Galamay two");
        let (name, args) = entry(Some(dir), "--data-dir=");
        assert_eq!(name, r"Galamay (C:\Data\Galamay two)");
        assert_eq!(args, ["--autostart", r"--data-dir=C:\Data\Galamay two"]);
    }

    #[test]
    fn the_command_line_splits_back_into_the_same_arguments() {
        let args = vec![
            "--autostart".to_owned(),
            r"--data-dir=C:\Data\two words\".to_owned(),
        ];
        assert_eq!(
            command_line(r"C:\Program Files\Galamay\galamay.exe", &args),
            r#""C:\Program Files\Galamay\galamay.exe" "--autostart" "--data-dir=C:\Data\two words\\""#
        );
        assert_eq!(quoted(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quoted(r"a\b"), r#""a\b""#);
    }
}

//! Starting Galamay when the user signs in.
//!
//! On Windows: one string value in the current user's `Run` key. Only that
//! key is written (never the machine's, even when Galamay runs as
//! administrator). Turning it off also removes the value Task Manager keeps
//! for it under `StartupApproved`, if there is one, so nothing is left
//! behind. On Linux: one file in the user's `autostart` folder; on macOS one
//! in the user's `LaunchAgents` folder. The system is asked each time
//! whether it is there, so nothing about it is kept in the data folder.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager as _, Runtime};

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
#[cfg(any(windows, test))]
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
#[cfg(any(windows, test))]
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
    /// Where the system looks for what starts at sign-in.
    place: imp::Place,
}

/// The program the entry starts. An AppImage runs from a folder that is gone
/// when it ends; the file itself is what starts it.
fn program(appimage: Option<OsString>, os: &str, exe: Option<PathBuf>) -> Option<PathBuf> {
    appimage
        .filter(|_| os == "linux")
        .map(PathBuf::from)
        .or(exe)
}

impl Autostart {
    /// For the running executable, with the value name and arguments
    /// [`entry`] gives.
    pub fn new(name: &str, args: &[String]) -> Self {
        Self::at(imp::Place::real(), name, args)
    }

    fn at(place: imp::Place, name: &str, args: &[String]) -> Self {
        let exe = program(
            std::env::var_os("APPIMAGE"),
            std::env::consts::OS,
            std::env::current_exe().ok(),
        );
        let command = exe.and_then(|e| e.to_str().map(|e| imp::command(e, args)));
        Self {
            name: name.to_owned(),
            command,
            place,
        }
    }

    /// Whether the system starts Galamay at sign-in.
    pub fn is_on(&self) -> bool {
        imp::is_on(&self.place, &self.name)
    }

    /// Turns it on or off. Returns whether it is on now.
    pub fn set(&self, on: bool) -> Result<bool, AppError> {
        let done = match (&self.command, on) {
            (Some(command), true) => imp::add(&self.place, &self.name, command),
            (_, false) => imp::remove(&self.place, &self.name),
            (None, true) => false,
        };
        if done {
            Ok(self.is_on())
        } else if on {
            Err(AppError::Failed(
                "The system did not let Galamay add itself to the programs that start when you sign in."
                    .into(),
            ))
        } else {
            Err(AppError::Failed(
                "The system did not let Galamay remove itself from the programs that start when you sign in."
                    .into(),
            ))
        }
    }
}

/// Turns starting at sign-in on for a new copy, when the app has its entry and
/// it is off. Says whether it did.
pub fn turn_on<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.try_state::<Autostart>()
        .is_some_and(|a| !a.is_on() && a.set(true) == Ok(true))
}

#[cfg(windows)]
mod imp {
    use windows_registry::CURRENT_USER;

    pub fn command(exe: &str, args: &[String]) -> String {
        super::command_line(exe, args)
    }

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    /// `ERROR_FILE_NOT_FOUND` as an HRESULT.
    const NOT_FOUND: i32 = 0x8007_0002_u32.cast_signed();

    /// The two keys of the current user: what starts at sign-in, and what Task
    /// Manager says of each.
    pub struct Place {
        pub run: String,
        pub approved: String,
    }

    impl Place {
        pub fn real() -> Self {
            Self {
                run: RUN.to_owned(),
                approved: APPROVED.to_owned(),
            }
        }
    }

    pub fn is_on(place: &Place, name: &str) -> bool {
        let there = CURRENT_USER
            .open(&place.run)
            .and_then(|k| k.get_string(name))
            .is_ok();
        // Turned off in Task Manager: the first byte is odd there.
        let disabled = CURRENT_USER
            .open(&place.approved)
            .and_then(|k| k.get_value(name))
            .is_ok_and(|v| v.first().is_some_and(|b| b % 2 == 1));
        there && !disabled
    }

    pub fn add(place: &Place, name: &str, command: &str) -> bool {
        let added = CURRENT_USER
            .create(&place.run)
            .and_then(|k| k.set_string(name, command))
            .is_ok();
        // Turning it on here also undoes a "Disabled" from Task Manager.
        if added {
            let _ = remove_value(&place.approved, name);
        }
        added
    }

    pub fn remove(place: &Place, name: &str) -> bool {
        remove_value(&place.run, name) && remove_value(&place.approved, name)
    }

    /// Whether the value is not there afterwards.
    fn remove_value(key: &str, name: &str) -> bool {
        match CURRENT_USER
            .options()
            .write()
            .open(key)
            .and_then(|k| k.remove_value(name))
        {
            Ok(()) => true,
            Err(e) => e.code().0 == NOT_FOUND,
        }
    }
}

/// The file's name for an entry: plain for the usual data folder, otherwise
/// with a number made from the entry's name, which may hold any character.
#[cfg(any(not(windows), test))]
fn file_stem(name: &str) -> String {
    if name == "Galamay" {
        return "com.galamay.desktop".to_owned();
    }
    // FNV-1a: the same on every start.
    let n = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("com.galamay.desktop.{n:016x}")
}

/// The file that starts Galamay on Linux and macOS.
#[cfg(any(not(windows), test))]
mod files {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    /// The folder the system `os` reads at sign-in, from the variables that
    /// say where it is; `None` when they say nothing.
    pub fn folder(os: &str, xdg: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
        let home = home.map(PathBuf::from);
        if os == "macos" {
            return home.map(|h| h.join("Library/LaunchAgents"));
        }
        xdg.map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home.map(|h| h.join(".config")))
            .map(|config| config.join("autostart"))
    }

    /// The entry's file in that folder.
    pub fn file(folder: &Path, os: &str, name: &str) -> PathBuf {
        let end = if os == "macos" { "plist" } else { "desktop" };
        folder.join(format!("{}.{end}", super::file_stem(name)))
    }

    pub fn is_on(file: &Path) -> bool {
        // The desktop's own settings turn an entry off inside its file.
        std::fs::read_to_string(file).is_ok_and(|t| {
            !t.lines().any(|l| {
                let l: String = l.chars().filter(|c| !c.is_whitespace()).collect();
                l == "Hidden=true" || l == "X-GNOME-Autostart-enabled=false"
            })
        })
    }

    pub fn add(file: &Path, text: &str) -> bool {
        file.parent()
            .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
            && std::fs::write(file, text).is_ok()
    }

    pub fn remove(file: &Path) -> bool {
        match std::fs::remove_file(file) {
            Ok(()) => true,
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        }
    }
}

/// A file that starts Galamay, written in the form the system reads.
#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;

    use super::files;

    #[cfg(not(target_os = "macos"))]
    pub fn command(exe: &str, args: &[String]) -> String {
        super::desktop_entry(exe, args)
    }

    #[cfg(target_os = "macos")]
    pub fn command(exe: &str, args: &[String]) -> String {
        super::launch_agent(exe, args)
    }

    /// The folder of the entries, when the system says where it is.
    pub struct Place(pub Option<PathBuf>);

    impl Place {
        pub fn real() -> Self {
            Self(files::folder(
                std::env::consts::OS,
                std::env::var_os("XDG_CONFIG_HOME"),
                std::env::var_os("HOME"),
            ))
        }
    }

    fn file(place: &Place, name: &str) -> Option<PathBuf> {
        let folder = place.0.as_deref()?;
        Some(files::file(folder, std::env::consts::OS, name))
    }

    pub fn is_on(place: &Place, name: &str) -> bool {
        file(place, name).is_some_and(|f| files::is_on(&f))
    }

    pub fn add(place: &Place, name: &str, text: &str) -> bool {
        let text = text.replace("{label}", &super::file_stem(name));
        file(place, name).is_some_and(|f| files::add(&f, &text))
    }

    pub fn remove(place: &Place, name: &str) -> bool {
        file(place, name).is_some_and(|f| files::remove(&f))
    }
}

/// One argument in the `Exec` line of a desktop entry: quoted as its
/// specification says, then escaped as every value in the file is.
#[cfg(any(not(windows), test))]
fn exec_word(arg: &str) -> String {
    let mut quoted = String::from('"');
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            // A percent sign starts a field code.
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    value(&quoted)
}

/// A value of a desktop entry.
#[cfg(any(not(windows), test))]
fn value(v: &str) -> String {
    v.replace('\\', r"\\")
        .replace('\n', r"\n")
        .replace('\r', r"\r")
        .replace('\t', r"\t")
}

/// The file Linux desktops start Galamay from. When the program is gone,
/// `TryExec` makes the desktop pass the entry over.
#[cfg(any(not(windows), test))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn desktop_entry(exe: &str, args: &[String]) -> String {
    let exec = std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(exec_word)
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\nType=Application\nName=Galamay\nIcon=galamay\nTryExec={}\nExec={exec}\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        value(exe)
    )
}

/// The file macOS starts Galamay from.
#[cfg(any(target_os = "macos", test))]
fn launch_agent(exe: &str, args: &[String]) -> String {
    let words: String = std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(|a| {
            let a = a
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            format!("    <string>{a}</string>\n")
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{{label}}</string>
  <key>ProgramArguments</key>
  <array>
{words}  </array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
    )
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

    #[test]
    fn each_data_folder_has_a_file_of_its_own() {
        assert_eq!(file_stem("Galamay"), "com.galamay.desktop");
        let a = file_stem("Galamay (/data/one)");
        assert_ne!(a, file_stem("Galamay (/data/two)"));
        assert_eq!(a, file_stem("Galamay (/data/one)"));
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
    }

    #[test]
    fn a_desktop_entry_quotes_what_it_starts() {
        let t = desktop_entry(
            "/home/x/My Apps/Galamay.AppImage",
            &[
                "--autostart".to_owned(),
                r#"--data-dir=/a $b"c\d 5%"#.to_owned(),
            ],
        );
        assert!(t.starts_with("[Desktop Entry]\n"), "{t}");
        assert!(
            t.contains("\nTryExec=/home/x/My Apps/Galamay.AppImage\n"),
            "{t}"
        );
        assert!(
            t.contains(
                r#"Exec="/home/x/My Apps/Galamay.AppImage" "--autostart" "--data-dir=/a \\$b\\"c\\\\d 5%%""#
            ),
            "{t}"
        );
    }

    #[test]
    fn a_launch_agent_holds_each_argument_as_text() {
        let t = launch_agent(
            "/Applications/Galamay.app/x",
            &["--data-dir=/a&<b>".to_owned()],
        );
        assert!(
            t.contains("<string>--data-dir=/a&amp;&lt;b&gt;</string>"),
            "{t}"
        );
        assert!(t.contains("<string>{label}</string>"), "{t}");
    }

    #[test]
    fn the_entry_starts_this_program_with_the_given_arguments() {
        let a = Autostart::new(
            "Galamay (no entry has this name)",
            &["--autostart".to_owned()],
        );
        let command = a.command.as_deref().unwrap();
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_str().unwrap();
        assert!(command.contains(name), "{command}");
        assert!(command.contains("--autostart"), "{command}");
        // Only asked: the system has no entry of that name.
        assert!(!a.is_on());
    }

    /// A program whose own location cannot be written as text has no command
    /// to register. Nothing is written for it, and the user is told. The
    /// same through the window's command.
    #[test]
    fn a_copy_with_no_command_line_cannot_be_turned_on() {
        use tauri::Manager as _;
        let app = tauri::test::mock_app();
        let scratch = Scratch::new();
        app.manage(Autostart {
            name: "Galamay (no entry has this name)".to_owned(),
            command: None,
            place: scratch.place(),
        });
        let data = tempfile::tempdir().unwrap();
        app.manage(crate::core::AppCore::new(
            data.path(),
            crate::core::CoreOptions::default(),
        ));
        let e = crate::commands::set_start_at_login(app.state(), app.state(), true).unwrap_err();
        assert!(
            e.to_string()
                .starts_with("The system did not let Galamay add itself"),
            "{e}"
        );
        assert!(!app.state::<Autostart>().is_on());
    }

    /// A place of this test's own to write entries to, never the one the
    /// system reads at sign-in. Removed when the test ends.
    #[cfg(windows)]
    struct Scratch(String);

    #[cfg(windows)]
    impl Scratch {
        fn new() -> Self {
            let mut n = [0; 8];
            getrandom::fill(&mut n).unwrap();
            Self(format!(
                r"Software\GalamayTest-{:016x}",
                u64::from_le_bytes(n)
            ))
        }

        fn place(&self) -> imp::Place {
            imp::Place {
                run: format!(r"{}\Run", self.0),
                approved: format!(r"{}\Approved", self.0),
            }
        }

        /// Writes what Task Manager keeps of an entry.
        fn task_manager_says(&self, name: &str, bytes: &[u8]) {
            windows_registry::CURRENT_USER
                .create(self.place().approved)
                .unwrap()
                .set_bytes(name, windows_registry::Type::Bytes, bytes)
                .unwrap();
        }

        fn approved(&self, name: &str) -> bool {
            windows_registry::CURRENT_USER
                .open(self.place().approved)
                .and_then(|k| k.get_value(name))
                .is_ok()
        }
    }

    #[cfg(windows)]
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = windows_registry::CURRENT_USER.remove_tree(&self.0);
        }
    }

    #[cfg(not(windows))]
    struct Scratch(tempfile::TempDir);

    #[cfg(not(windows))]
    impl Scratch {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap())
        }

        fn place(&self) -> imp::Place {
            imp::Place(Some(self.0.path().join("entries")))
        }
    }

    const NAME: &str = "Galamay (a test entry)";

    fn scratched(scratch: &Scratch) -> Autostart {
        Autostart::at(scratch.place(), NAME, &["--autostart".to_owned()])
    }

    #[test]
    fn a_new_copy_turns_it_on_only_when_it_is_off() {
        let app = tauri::test::mock_app();
        assert!(!turn_on(app.handle()), "an app with no entry of its own");
        let scratch = Scratch::new();
        app.manage(scratched(&scratch));
        assert!(turn_on(app.handle()));
        assert!(app.state::<Autostart>().is_on());
        assert!(!turn_on(app.handle()), "it was on already");
    }

    /// The window's own switch is the user's word, and the window is told that
    /// Galamay turned it on only while it is on.
    #[test]
    fn the_switch_counts_as_the_users_choice_and_a_setup_no_longer_so_is_not_told() {
        use crate::store::{FirstSetup, PREFS_FILE};
        let app = tauri::test::mock_app();
        let scratch = Scratch::new();
        app.manage(scratched(&scratch));
        let data = tempfile::tempdir().unwrap();
        let done = r#"{"first_setup":{"folder":null,"starts_with_computer":true}}"#;
        std::fs::write(data.path().join(PREFS_FILE), done).unwrap();
        app.manage(crate::core::AppCore::new(
            data.path(),
            crate::core::CoreOptions::default(),
        ));
        let told = || {
            tauri::async_runtime::block_on(crate::commands::snapshot(app.state(), app.state()))
                .unwrap()
                .first_setup
        };
        // It is off: there is nothing left to tell of.
        assert_eq!(told(), None);
        crate::commands::set_start_at_login(app.state(), app.state(), true).unwrap();
        assert_eq!(
            told(),
            Some(FirstSetup {
                folder: None,
                starts_with_computer: true,
            })
        );
        let kept = std::fs::read_to_string(data.path().join(PREFS_FILE)).unwrap();
        assert!(kept.contains(r#""start_chosen":true"#), "{kept}");
        // Turned off again, it is no longer told of.
        crate::commands::set_start_at_login(app.state(), app.state(), false).unwrap();
        assert_eq!(told(), None);
    }

    #[test]
    fn it_is_turned_on_and_off_and_off_again() {
        let scratch = Scratch::new();
        let a = scratched(&scratch);
        assert!(!a.is_on());
        // Nothing to remove is not a failure.
        assert_eq!(a.set(false), Ok(false));
        assert_eq!(a.set(true), Ok(true));
        assert!(a.is_on());
        assert!(scratched(&scratch).is_on());
        assert_eq!(a.set(false), Ok(false));
        assert!(!a.is_on());
        assert_eq!(a.set(false), Ok(false));
    }

    #[cfg(windows)]
    #[test]
    fn what_task_manager_turned_off_is_off_until_it_is_turned_on_here_again() {
        let scratch = Scratch::new();
        let a = scratched(&scratch);
        assert_eq!(a.set(true), Ok(true));
        // Task Manager keeps an even first byte for enabled, odd for disabled.
        scratch.task_manager_says(NAME, &[2, 0, 0]);
        assert!(a.is_on());
        scratch.task_manager_says(NAME, &[3, 0, 0]);
        assert!(!a.is_on());
        assert_eq!(a.set(true), Ok(true));
        assert!(!scratch.approved(NAME), "the old answer is forgotten");
        // Turning it off leaves nothing of it behind.
        scratch.task_manager_says(NAME, &[3, 0, 0]);
        assert_eq!(a.set(false), Ok(false));
        assert!(!scratch.approved(NAME));
    }

    #[cfg(windows)]
    #[test]
    fn an_entry_the_system_refuses_is_told_to_the_user() {
        let scratch = Scratch::new();
        // Longer than the system takes for the name of a value or of a key.
        let endless = "x".repeat(20_000);
        let refused = |a: &Autostart, on| {
            let e = a.set(on).unwrap_err().to_string();
            let what = if on { "add" } else { "remove" };
            assert!(
                e.starts_with(&format!("The system did not let Galamay {what} itself")),
                "{e}"
            );
        };
        let mut a = scratched(&scratch);
        assert_eq!(a.set(true), Ok(true));
        a.name.clone_from(&endless);
        refused(&a, true);
        assert!(!a.is_on());
        // Task Manager's key cannot be opened: the entry is not said to be gone.
        let mut a = scratched(&scratch);
        a.place.approved = endless.clone();
        refused(&a, false);
        // Nor when the key it starts from cannot be opened.
        let mut a = scratched(&scratch);
        a.place.run = endless;
        refused(&a, false);
        refused(&a, true);
    }

    #[cfg(not(windows))]
    #[test]
    fn an_entry_that_cannot_be_written_is_told_to_the_user() {
        let scratch = Scratch::new();
        let a = scratched(&scratch);
        // A file is where the folder of the entries would be.
        std::fs::write(scratch.0.path().join("entries"), "in the way").unwrap();
        let e = a.set(true).unwrap_err().to_string();
        assert!(
            e.starts_with("The system did not let Galamay add itself"),
            "{e}"
        );
        assert!(!a.is_on());
        // Nowhere to write at all.
        let nowhere = Autostart::at(imp::Place(None), NAME, &[]);
        assert!(nowhere.set(true).is_err());
        assert!(nowhere.set(false).is_err());
        assert!(!nowhere.is_on());
    }

    #[test]
    fn an_appimage_starts_from_its_own_file_and_every_other_copy_from_the_program() {
        let exe = || Some(PathBuf::from("galamay"));
        let image = || Some(OsString::from("Galamay.AppImage"));
        assert_eq!(
            program(image(), "linux", exe()).unwrap(),
            Path::new("Galamay.AppImage")
        );
        assert_eq!(program(None, "linux", exe()), exe());
        // The variable means nothing elsewhere.
        assert_eq!(program(image(), "windows", exe()), exe());
        assert_eq!(program(None, "macos", None), None);
    }

    #[test]
    fn the_folder_of_the_entries_is_the_one_the_system_reads() {
        let here = std::env::temp_dir();
        let (xdg, home) = (here.join("x"), here.join("h"));
        let folder = |os, xdg: Option<&Path>, home: Option<&Path>| {
            files::folder(os, xdg.map(Into::into), home.map(Into::into))
        };
        assert_eq!(
            folder("linux", Some(&xdg), Some(&home)),
            Some(xdg.join("autostart"))
        );
        // A relative XDG folder is not one, as the specification says.
        for xdg in [None, Some(Path::new("relative"))] {
            assert_eq!(
                folder("linux", xdg, Some(&home)),
                Some(home.join(".config").join("autostart"))
            );
        }
        assert_eq!(folder("linux", None, None), None);
        assert_eq!(
            folder("macos", Some(&xdg), Some(&home)),
            Some(home.join("Library/LaunchAgents"))
        );
        assert_eq!(folder("macos", Some(&xdg), None), None);
        assert_eq!(
            files::file(&here, "macos", "Galamay"),
            here.join("com.galamay.desktop.plist")
        );
        assert_eq!(
            files::file(&here, "linux", "Galamay"),
            here.join("com.galamay.desktop.desktop")
        );
    }

    #[test]
    fn an_entry_file_that_says_it_is_off_is_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new").join("entry");
        assert!(!files::is_on(&file));
        assert!(files::remove(&file), "nothing to remove is no failure");
        assert!(files::add(&file, "[Desktop Entry]\n"));
        assert!(files::is_on(&file));
        for off in ["Hidden = true", "X-GNOME-Autostart-enabled=false"] {
            assert!(files::add(&file, &format!("[Desktop Entry]\n{off}\n")));
            assert!(!files::is_on(&file), "{off}");
        }
        assert!(files::remove(&file));
        assert!(!file.exists());
        // A folder cannot be written over or removed as a file.
        let folder = dir.path().join("new");
        assert!(!files::add(&folder, "x"));
        assert!(!files::remove(&folder));
        assert!(folder.is_dir());
        assert!(!files::add(Path::new(""), "x"));
    }
}

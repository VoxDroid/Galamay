//! The clipboard with a stand-in, the lookup of a program in folders made
//! for the test, the version line of stand-in programs, and the facts of this
//! machine. The last two tests use the real clipboard and screen: they run
//! only on a machine where that is allowed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use std::sync::Mutex;

use super::*;
#[cfg(windows)]
use std::process::Command;

/// What a stand-in clipboard answers, and what was put on it.
#[derive(Clone, Default)]
struct Board {
    /// The text it holds; the errors stand for the system's.
    holds: Option<fn() -> Result<String, arboard::Error>>,
    put: Arc<Mutex<Vec<String>>>,
    refuses: bool,
}

impl Opened for Board {
    fn text(&mut self) -> Result<String, arboard::Error> {
        (self.holds.expect("what it holds"))()
    }
    fn put(&mut self, text: String) -> Result<(), arboard::Error> {
        if self.refuses {
            return Err(arboard::Error::ClipboardOccupied);
        }
        self.put.lock().unwrap().push(text);
        Ok(())
    }
}

fn clipboard(board: Board) -> impl Clipboard {
    OsClipboard(move || Ok(board.clone()))
}

#[test]
fn a_clipboard_with_no_text_is_empty_and_another_failure_is_told() {
    let holding = |f| {
        clipboard(Board {
            holds: Some(f),
            ..Board::default()
        })
    };
    assert_eq!(
        holding(|| Ok("kept".into())).read_text(),
        Ok(Some("kept".into()))
    );
    assert_eq!(
        holding(|| Err(arboard::Error::ContentNotAvailable)).read_text(),
        Ok(None)
    );
    let why = holding(|| Err(arboard::Error::ClipboardOccupied))
        .read_text()
        .unwrap_err();
    assert_eq!(why, arboard::Error::ClipboardOccupied.to_string());

    let board = Board::default();
    clipboard(board.clone()).write_text("new").unwrap();
    assert_eq!(*board.put.lock().unwrap(), ["new"]);
    let why = clipboard(Board {
        refuses: true,
        ..Board::default()
    })
    .write_text("new")
    .unwrap_err();
    assert_eq!(why, arboard::Error::ClipboardOccupied.to_string());
}

#[test]
fn a_clipboard_that_cannot_be_opened_is_neither_read_nor_written() {
    let shut = OsClipboard(|| -> Result<Board, arboard::Error> {
        Err(arboard::Error::ClipboardNotSupported)
    });
    let why = arboard::Error::ClipboardNotSupported.to_string();
    assert_eq!(shut.read_text(), Err(why.clone()));
    assert_eq!(shut.write_text("x"), Err(why));
}

/// A folder with a program of the given name in it.
fn folder_with(file: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(file);
    std::fs::write(&path, "x").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dir
}

fn joined(dirs: &[&Path]) -> OsString {
    std::env::join_paths(dirs).unwrap()
}

/// A link to a folder: a junction on Windows, which needs no right of its
/// own.
fn folder_link(at: &Path, to: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let made = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(at)
            .arg(to)
            .stdout(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap();
        assert!(made.success());
    }
}

#[test]
fn a_program_is_the_first_one_of_the_path_that_may_be_run() {
    let empty = tempfile::tempdir().unwrap();
    let first = folder_with("tool.exe");
    let second = folder_with("tool.exe");
    let plain = folder_with("tool");
    let found = |dirs: &[&Path], windows, skip: &[PathBuf]| {
        find_on_path("tool", &joined(dirs), windows, skip)
    };
    let dirs = [empty.path(), first.path(), second.path()];
    assert_eq!(found(&dirs, true, &[]), Some(first.path().join("tool.exe")));
    // Without `.exe` it is another file name.
    assert_eq!(found(&dirs, false, &[]), None);
    assert_eq!(
        found(&[plain.path()], false, &[]),
        Some(plain.path().join("tool"))
    );
    // A folder that is skipped, one inside it, one that is not a full path
    // and the folder of the store's stand-ins are passed over.
    let skip = [first.path().to_owned()];
    assert_eq!(
        found(&dirs, true, &skip),
        Some(second.path().join("tool.exe"))
    );
    let outer = folder_with("outer.txt");
    let inner = outer.path().join("bin");
    std::fs::create_dir(&inner).unwrap();
    std::fs::write(inner.join("tool.exe"), "x").unwrap();
    assert_eq!(found(&[&inner], true, &[outer.path().to_owned()]), None);
    assert_eq!(found(&[Path::new("relative")], true, &[]), None);
    let store = outer.path().join("WindowsApps");
    std::fs::create_dir(&store).unwrap();
    std::fs::write(store.join("tool.exe"), "x").unwrap();
    assert_eq!(found(&[&store], true, &[]), None);
    // A folder of that name is no program.
    let odd = tempfile::tempdir().unwrap();
    std::fs::create_dir(odd.path().join("tool.exe")).unwrap();
    assert_eq!(found(&[odd.path()], true, &[]), None);
}

#[test]
fn a_program_that_a_link_leads_to_inside_a_skipped_folder_is_not_used() {
    let granted = folder_with("tool.exe");
    let outside = tempfile::tempdir().unwrap();
    let link = outside.path().join("link");
    folder_link(&link, granted.path());
    let path = joined(&[&link]);
    assert_eq!(
        find_on_path("tool", &path, true, &[]),
        Some(link.join("tool.exe"))
    );
    for skipped in [
        granted.path().to_owned(),
        granted.path().canonicalize().unwrap(),
    ] {
        assert_eq!(find_on_path("tool", &path, true, &[skipped]), None);
    }
}

#[test]
fn a_name_with_a_folder_or_a_dot_is_never_looked_up() {
    let dir = folder_with("git.exe");
    let path = joined(&[dir.path()]);
    for bad in ["", "../git", "C:\\x\\git", "git.exe", "a/b"] {
        assert!(find_on_path(bad, &path, true, &[]).is_none(), "{bad}");
    }
    assert!(find_on_path("git", &path, true, &[]).is_some());
}

#[test]
fn a_folder_inside_a_skipped_folder_is_skipped() {
    assert!(same_or_inside(
        Path::new("C:\\Work\\bin"),
        Path::new("c:/work")
    ));
    assert!(same_or_inside(
        Path::new("C:\\Work"),
        Path::new("C:\\Work\\")
    ));
    assert!(!same_or_inside(
        Path::new("C:\\Workshop"),
        Path::new("C:\\Work")
    ));
}

/// The system's shell running a line of the test's own, as a stand-in for a
/// developer tool.
fn line_of(windows: &str, unix: &str, limit: Duration) -> Option<String> {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap();
        let cmd = Path::new(&root).join("System32").join("cmd.exe");
        first_line_of(&cmd, &["/d", "/c", windows], limit)
    } else {
        first_line_of(Path::new("/bin/sh"), &["-c", unix], limit)
    }
}

#[test]
fn the_version_is_the_first_line_of_the_output_or_of_the_errors() {
    let time = Duration::from_secs(30);
    assert_eq!(
        line_of(
            "echo tool 1.2& echo more& echo warn 1>&2",
            "echo tool 1.2; echo more; echo warn >&2",
            time
        ),
        Some("tool 1.2".into())
    );
    // A program that prints its version as an error, such as older Java.
    assert_eq!(
        line_of("echo tool 2.0 1>&2", "echo tool 2.0 >&2", time),
        Some("tool 2.0".into())
    );
    assert_eq!(line_of("rem", "true", time), None);
    assert_eq!(
        first_line_of(Path::new("/no/such/program"), &[], time),
        None
    );
}

/// Whether a process runs whose command line holds `marker`.
fn runs(marker: &str) -> bool {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new().unwrap();
    let _ = sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    sys.processes().values().any(|p| {
        let line: Vec<_> = p.cmd().iter().map(|a| a.to_string_lossy()).collect();
        line.join(" ").contains(marker)
    })
}

/// Waits until `runs(marker)` is `want`. The programs below run for longer
/// than the wait, so one that is gone in it was ended.
fn wait_for(marker: &str, want: bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while runs(marker) != want {
        assert!(Instant::now() < deadline, "{marker}: still not {want}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A wait of a minute with a command line no other process has: the words
/// that find it, and the commands for Windows and elsewhere.
fn long_wait(n: u32) -> (String, String) {
    let n = std::process::id() % 10_000 + n;
    if cfg!(windows) {
        let marker = format!("-w {n}");
        (marker.clone(), format!("ping -n 60 {marker} 127.0.0.1"))
    } else {
        let marker = format!("60.{n}");
        (marker.clone(), format!("sleep {marker}"))
    }
}

#[test]
fn a_program_that_takes_too_long_for_its_version_is_ended() {
    let (marker, wait) = long_wait(20_000);
    let (windows, unix) = (
        format!("{wait} >nul& echo late"),
        format!("{wait}; echo late"),
    );
    let started = Instant::now();
    // Long enough for the program to be seen on a computer that is busy.
    let lookup = std::thread::spawn(move || line_of(&windows, &unix, Duration::from_secs(15)));
    wait_for(&marker, true);
    assert_eq!(lookup.join().unwrap(), None);
    assert!(started.elapsed() < Duration::from_secs(35));
    wait_for(&marker, false);
}

/// A helper it leaves running holds the pipes its line is read from.
#[test]
fn what_a_program_leaves_running_is_ended_and_does_not_hold_up_the_lookup() {
    let (marker, wait) = long_wait(30_000);
    let started = Instant::now();
    let got = line_of(
        &format!("echo v1& start /b {wait}"),
        &format!("echo v1; {wait} &"),
        Duration::from_secs(10),
    );
    assert_eq!(got.as_deref(), Some("v1"));
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    wait_for(&marker, false);
}

#[test]
fn go_is_asked_for_its_version_with_a_word_of_its_own() {
    assert_eq!(version_arg("go"), "version");
    assert_eq!(version_arg("git"), "--version");
}

/// The real machine: reading what it is changes nothing and names no one.
#[test]
fn the_facts_and_a_tool_of_this_machine_are_read() {
    let system = ExtraBackends::system().system;
    let facts = system.facts();
    assert!(facts.os_name.is_some(), "{facts:?}");
    assert!(!facts.arch.is_empty());
    assert!(facts.logical_cores > 0);
    assert!(facts.memory_total >= facts.memory_free && facts.memory_free > 0);
    assert!(facts.disks.iter().all(|d| d.total > 0 && d.total >= d.free));
    let git = system.tool_version("git", &[]).unwrap();
    assert!(git.starts_with("git version "), "{git}");
    assert_eq!(system.tool_version("no-such-tool", &[]), None);
}

/// Refuses on a machine whose clipboard and screen a test may not touch.
fn real_desktop() -> Result<(), String> {
    if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() == Ok("1") {
        Ok(())
    } else {
        Err("set GALAMAY_REAL_DESKTOP=1 only where the clipboard and the screen may be used".into())
    }
}

#[test]
#[ignore = "real desktop"]
fn the_real_clipboard_gives_back_what_was_put_on_it() -> Result<(), String> {
    real_desktop()?;
    // Without a clipboard manager, what is on an X11 clipboard is gone when
    // the last one who has it open lets go.
    let _open = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let clipboard = backends().clipboard;
    let before = clipboard.read_text()?;
    clipboard.write_text("galamay test \u{e9}")?;
    let after = clipboard.read_text()?;
    clipboard.write_text(before.as_deref().unwrap_or_default())?;
    assert_eq!(after.as_deref(), Some("galamay test \u{e9}"));
    Ok(())
}

#[test]
#[ignore = "real desktop"]
fn the_real_screen_and_its_windows_are_captured() -> Result<(), String> {
    real_desktop()?;
    let screen = backends().screen;
    assert!(screen.screen_count()? >= 1);
    // With one screen there is nothing to sort, so the main one is asked for
    // itself.
    #[cfg(windows)]
    assert!(
        Xcap.screens()?
            .iter()
            .any(|m| m.main_screen() == Some(true)),
        "no screen says it is the main one"
    );
    let picture = screen.capture_screen(1)?;
    assert!(picture.width > 0 && picture.height > 0);
    assert_eq!(
        picture.rgba.len(),
        picture.width as usize * picture.height as usize * 4
    );
    assert!(screen.capture_screen(99).is_err());
    if screen.windows_unsupported().is_some() {
        assert!(screen.windows().is_err());
        return Ok(());
    }
    // A window can go away, or refuse to be captured, between the two calls.
    for w in screen.windows()?.iter().take(3) {
        if let Ok(p) = screen.capture_window(w.id) {
            assert_eq!(p.rgba.len(), p.width as usize * p.height as usize * 4);
        }
    }
    assert!(screen.capture_window(u32::MAX).is_err());
    Ok(())
}

//! The program itself, as a double click starts it: its window and its tray icon
//! are on the screen, so only on a machine that is thrown away
//! (`GALAMAY_REAL_DESKTOP=1`).

#![cfg(windows)]
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_galamay");

/// Ends the program also when a check fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(data: &Path) -> Running {
    let child = Command::new(EXE)
        .arg(format!("--data-dir={}", data.display()))
        .env_remove("GALAMAY_TEST_OFFSCREEN")
        .env_remove("GALAMAY_DATA_DIR")
        .spawn()
        .unwrap();
    Running(child)
}

/// How it ended, when it did in time; `meanwhile` is done over and over.
fn ended(run: &mut Running, mut meanwhile: impl FnMut(u32)) -> Option<ExitStatus> {
    let end = Instant::now() + Duration::from_secs(60);
    while Instant::now() < end {
        if let Some(status) = run.0.try_wait().unwrap() {
            return Some(status);
        }
        meanwhile(run.0.id());
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

/// Asks the window of `pid` to close, as its X does; nothing while it has none.
fn close_window(pid: u32) {
    let ask = format!("[void](Get-Process -Id {pid}).CloseMainWindow()");
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ask])
        .status();
}

#[test]
#[ignore = "real desktop"]
fn galamay_starts_once_and_quits_when_its_window_is_closed() -> Result<(), String> {
    if std::env::var("GALAMAY_REAL_DESKTOP").as_deref() != Ok("1") {
        return Err("needs GALAMAY_REAL_DESKTOP=1".into());
    }
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir(&data).unwrap();
    std::fs::write(
        data.join("desktop-prefs.json"),
        r#"{"close_window":"quit"}"#,
    )
    .unwrap();

    let mut first = start(&data);
    let journal = data.join("journal.db");
    let end = Instant::now() + Duration::from_secs(60);
    while !journal.exists() {
        assert!(first.0.try_wait().unwrap().is_none(), "it ended by itself");
        assert!(Instant::now() < end, "its engine never started");
        std::thread::sleep(Duration::from_millis(100));
    }

    // Started again, also with other data: it hands over to the first one.
    let other = dir.path().join("other");
    let second = ended(&mut start(&other), |_| {});
    assert_eq!(second.and_then(|s| s.code()), Some(0), "a second one runs");
    assert!(!other.exists(), "the second start made its own data");
    assert!(first.0.try_wait().unwrap().is_none(), "the first one ended");

    let quit = ended(&mut first, close_window);
    assert_eq!(quit.and_then(|s| s.code()), Some(0), "it did not quit");
    Ok(())
}

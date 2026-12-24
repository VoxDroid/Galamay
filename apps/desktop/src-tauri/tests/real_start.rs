//! The program itself, as a double click starts it: its window and its tray icon
//! are on the screen, so only on a machine that is thrown away
//! (`GALAMAY_REAL_DESKTOP=1`).

#![cfg(any(windows, target_os = "macos"))]
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;
#[cfg(windows)]
use std::process::{Child, ExitStatus};
use std::time::{Duration, Instant};

const EXE: &str = env!("CARGO_BIN_EXE_galamay");

/// Whether this machine may be used: the test shows windows on it.
fn allowed() -> Result<(), String> {
    match std::env::var("GALAMAY_REAL_DESKTOP").as_deref() {
        Ok("1") => Ok(()),
        _ => Err("needs GALAMAY_REAL_DESKTOP=1".into()),
    }
}

/// Waits a minute at most until `done`.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A data folder with these settings.
fn data_folder(at: &Path, prefs: &str) {
    std::fs::create_dir(at).unwrap();
    std::fs::write(at.join("desktop-prefs.json"), prefs).unwrap();
}

#[cfg(windows)]
/// Ends the program also when a check fails.
struct Running(Child);

#[cfg(windows)]
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
fn start(data: &Path) -> Running {
    let child = Command::new(EXE)
        .arg(format!("--data-dir={}", data.display()))
        .env_remove("GALAMAY_TEST_OFFSCREEN")
        .env_remove("GALAMAY_DATA_DIR")
        .spawn()
        .unwrap();
    Running(child)
}

#[cfg(windows)]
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

#[cfg(windows)]
/// Asks the window of `pid` to close, as its X does; nothing while it has none.
fn close_window(pid: u32) {
    let ask = format!("[void](Get-Process -Id {pid}).CloseMainWindow()");
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &ask])
        .status();
}

#[cfg(windows)]
#[test]
#[ignore = "real desktop"]
fn galamay_starts_once_and_quits_when_its_window_is_closed() -> Result<(), String> {
    allowed()?;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    data_folder(&data, r#"{"close_window":"quit"}"#);

    let mut first = start(&data);
    let journal = data.join("journal.db");
    until("its engine never started", || {
        assert!(first.0.try_wait().unwrap().is_none(), "it ended by itself");
        journal.exists()
    });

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

/// What a line of JavaScript for macOS says; `app` is the program there.
#[cfg(target_os = "macos")]
fn ask(pid: &str, script: &str) -> String {
    let all = format!(
        "ObjC.import('AppKit'); ObjC.import('CoreGraphics'); \
         const app = $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}); \
         {script}"
    );
    let out = Command::new("osascript")
        .args(["-l", "JavaScript", "-e", &all])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Whether a window of `pid` is on the screen: as big as a window, for the icon
/// in the menu bar is one too.
#[cfg(target_os = "macos")]
fn on_screen(pid: &str) -> bool {
    let script = format!(
        "ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(1, 0)))\
         .some(w => w.kCGWindowOwnerPID === {pid} && w.kCGWindowBounds.Height > 200)"
    );
    ask(pid, &script) == "true"
}

/// macOS starts a program from its folder, and tells the running one when it is
/// opened again, by its icon in the Dock too.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "real desktop"]
fn a_click_on_the_dock_icon_brings_the_hidden_window_back() -> Result<(), String> {
    allowed()?;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    // Started at sign-in with this setting, it shows no window.
    data_folder(&data, r#"{"start_in_tray":true}"#);
    let app = dir.path().join("Galamay Test.app");
    let program = app.join("Contents/MacOS");
    std::fs::create_dir_all(&program).unwrap();
    std::fs::copy(EXE, program.join("galamay")).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>galamay</string>
<key>CFBundleIdentifier</key><string>com.galamay.test</string>
<key>CFBundleName</key><string>Galamay Test</string>
<key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
"#,
    )
    .unwrap();

    let mut open = Command::new("open");
    // It is not started by this test, so it is told where its part of a
    // measurement goes.
    if let Ok(profile) = std::env::var("LLVM_PROFILE_FILE") {
        open.arg("--env")
            .arg(format!("LLVM_PROFILE_FILE={profile}"));
    }
    let data_dir = format!("--data-dir={}", data.display());
    let opened = open
        .arg(&app)
        .args(["--args", &data_dir, "--autostart"])
        .status();
    assert!(opened.unwrap().success());
    let find = || {
        let out = Command::new("pgrep").args(["-f", "--", &data_dir]).output();
        String::from_utf8_lossy(&out.unwrap().stdout)
            .trim()
            .to_owned()
    };
    until("its engine never started", || {
        data.join("journal.db").exists() && !find().is_empty()
    });
    let pid = find();
    assert!(!on_screen(&pid), "it started with its window");

    assert!(Command::new("open").arg(&app).status().unwrap().success());
    until("the window stayed hidden", || on_screen(&pid));
    assert_eq!(find(), pid, "a second one was started");

    ask(&pid, "app.terminate");
    until("it did not quit", || find().is_empty());
    Ok(())
}

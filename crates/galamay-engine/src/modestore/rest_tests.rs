//! A mode record that cannot be written or removed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn a_mode_that_cannot_be_written_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _, _) = ModeStore::open(&dir.path().join("gone"));
    assert!(store.store(ApprovalMode::AcceptEdits, true).is_err());
    assert_eq!(store.on_restart(), Some(ApprovalMode::Manual));
}

/// A record another program holds open cannot be removed, and the engine
/// keeps knowing what it says.
#[cfg(windows)]
#[test]
fn a_record_that_cannot_be_removed_is_said() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let (mut store, _, _) = ModeStore::open(dir.path());
    store.store(ApprovalMode::Bypass, true).unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.path().join(MODE_FILE))
        .unwrap();
    assert!(store.forget().is_err());
    assert_eq!(store.on_restart(), Some(ApprovalMode::Bypass));
    drop(held);
}

#[test]
fn a_record_that_opens_but_cannot_be_read_starts_in_manual_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _, _) = ModeStore::open(dir.path());
    store.store(ApprovalMode::Auto, true).unwrap();
    let fails =
        galamay_node::fault::arm("modestore.read", dir.path(), 0, std::io::ErrorKind::Other);
    let (store, mode, warning) = ModeStore::open(dir.path());
    assert_eq!(fails.fired(), 1);
    assert_eq!(mode, ApprovalMode::Manual);
    assert_eq!(store.on_restart(), None);
    let warning = warning.unwrap();
    assert!(warning.contains("could not be used"), "{warning}");
}

#[test]
fn a_record_that_is_not_there_and_cannot_be_made_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let (mut store, _, _) = ModeStore::open(dir.path());
    let fails =
        galamay_node::fault::arm("modestore.clear", dir.path(), 0, std::io::ErrorKind::Other);
    assert!(store.forget().is_err());
    assert_eq!(fails.fired(), 1);
    assert_eq!(store.on_restart(), Some(ApprovalMode::Manual));
}

/// A link in the record's place is replaced by an empty file; what it led to
/// is left as it was.
#[cfg(unix)]
#[test]
fn a_link_in_the_records_place_is_never_followed() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = dir.path().join("elsewhere");
    std::fs::write(&elsewhere, "kept").unwrap();
    std::os::unix::fs::symlink(&elsewhere, dir.path().join(MODE_FILE)).unwrap();
    let (mut store, _, _) = ModeStore::open(dir.path());
    store.forget().unwrap();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "kept");
    assert_eq!(std::fs::read(dir.path().join(MODE_FILE)).unwrap(), b"");
}

#[test]
fn a_device_is_no_mode_record() {
    let device = if cfg!(windows) { "NUL" } else { "/dev/null" };
    assert_eq!(read(Path::new(device)), Err("it is not a file".into()));
}

/// Only a data folder that is surely new takes another first mode.
#[test]
fn what_cannot_be_looked_at_counts_as_there() {
    let dir = tempfile::tempdir().unwrap();
    assert!(never_there(&dir.path().join("journal.db")));
    assert!(!never_there(dir.path()));
    // A name no system takes.
    assert!(!never_there(&dir.path().join("a\0b")));
}

/// A junction needs no right of its own, so anyone can leave one.
#[cfg(windows)]
#[test]
fn a_junction_in_the_records_place_is_never_followed() {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::write(elsewhere.path().join("kept"), "kept").unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(dir.path().join(MODE_FILE))
        .arg(elsewhere.path())
        .stdout(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .unwrap();
    assert!(made.success());
    let (mut store, mode, _) = ModeStore::open(dir.path());
    assert_eq!(mode, ApprovalMode::Manual);
    // Whether it can be replaced or not, what it leads to is left alone.
    let _ = store.forget();
    assert_eq!(
        std::fs::read_to_string(elsewhere.path().join("kept")).unwrap(),
        "kept"
    );
    assert_eq!(ModeStore::open(dir.path()).1, ApprovalMode::Manual);
}

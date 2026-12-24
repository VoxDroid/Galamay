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
    store.store(ApprovalMode::AcceptEdits, true).unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.path().join(MODE_FILE))
        .unwrap();
    assert!(store.forget().is_err());
    assert_eq!(store.on_restart(), Some(ApprovalMode::AcceptEdits));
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
fn a_device_is_no_mode_record() {
    let device = if cfg!(windows) { "NUL" } else { "/dev/null" };
    assert_eq!(read(Path::new(device)), Err("it is not a file".into()));
}

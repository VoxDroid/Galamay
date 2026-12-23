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

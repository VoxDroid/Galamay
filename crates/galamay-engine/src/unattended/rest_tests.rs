//! A record of scheduled messages that cannot be read, and what happens to it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn opened(bytes: &[u8]) -> (Store, Option<String>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(UNATTENDED_FILE), bytes).unwrap();
    let (store, warning) = Store::open(dir.path());
    (store, warning, dir)
}

#[test]
fn a_record_that_cannot_be_read_sends_nothing_and_is_kept_aside() {
    let big = vec![b' '; FILE_MAX_BYTES as usize + 1];
    for (bytes, why) in [
        (&b"{\"schedules\": 3}"[..], "the schedules are not a list"),
        (&b"{\"sent\": 3}"[..], "invalid type"),
        (&b"nonsense"[..], "expected"),
        (&big[..], "the file is too large"),
    ] {
        let (mut store, warning, dir) = opened(bytes);
        let warning = warning.unwrap();
        assert!(warning.contains(why), "{warning}");
        assert!(store.data.schedules.is_empty());
        store.save().unwrap();
        assert_eq!(
            std::fs::read(dir.path().join(DAMAGED_FILE)).unwrap(),
            bytes,
            "{why}"
        );
        assert_eq!(Store::open(dir.path()).1, None);
    }
}

#[test]
fn a_record_without_schedules_reads_as_none_and_one_that_is_a_folder_is_said() {
    let (store, warning, _dir) = opened(b"{}");
    assert_eq!(warning, None);
    assert!(store.data.schedules.is_empty());
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(UNATTENDED_FILE)).unwrap();
    let (_, warning) = Store::open(dir.path());
    assert!(warning.unwrap().contains("could not be read"));
}

#[test]
fn a_record_with_no_folder_is_kept_in_memory_only() {
    assert_eq!(Store::default().save(), Ok(()));
}

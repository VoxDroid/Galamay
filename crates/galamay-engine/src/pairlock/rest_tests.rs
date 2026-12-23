//! A lock record of another version, one that cannot be opened, and one that
//! cannot be written.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::time::Duration;

use super::*;

const T0: Duration = Duration::ZERO;

#[test]
fn a_lock_record_of_another_version_or_unreadable_locks_for_a_minute() {
    let other = tempfile::tempdir().unwrap();
    fs::write(other.path().join(PAIRING_LOCK_FILE), r#"{"version":99}"#).unwrap();
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join(PAIRING_LOCK_FILE)).unwrap();
    for dir in [other.path(), folder.path()] {
        let (mut lock, warning) = PairLock::load(dir);
        let warning = warning.unwrap();
        assert!(warning.contains("could not be read"), "{warning}");
        assert_eq!(lock.remaining(T0), Some(PAIRING_LOCK_STEPS[0]));
    }
}

#[test]
fn a_record_without_the_time_of_a_failure_keeps_its_steps() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(PAIRING_LOCK_FILE),
        r#"{"version":1,"strikes":1}"#,
    )
    .unwrap();
    let (mut lock, warning) = PairLock::load(dir.path());
    assert!(warning.is_none());
    assert_eq!(lock.remaining(T0), None);
    let last = (0..PAIRING_LOCK_FAILURES)
        .map(|_| lock.record_failure(T0))
        .last();
    assert_eq!(last, Some(Counted::Locked(PAIRING_LOCK_STEPS[1])));
}

#[test]
fn a_lock_that_cannot_be_written_still_holds() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(
        dir.path()
            .join(PAIRING_LOCK_FILE)
            .with_extension("json.tmp"),
    )
    .unwrap();
    let (mut lock, _) = PairLock::load(dir.path());
    for _ in 0..PAIRING_LOCK_FAILURES {
        let _ = lock.record_failure(T0);
    }
    assert_eq!(lock.remaining(T0), Some(PAIRING_LOCK_STEPS[0]));
    assert!(!dir.path().join(PAIRING_LOCK_FILE).exists());
}

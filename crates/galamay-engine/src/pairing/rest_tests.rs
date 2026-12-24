//! Late messages of codes that ended long ago or by the lock, a sixth
//! exchange, and a record that cannot be written or removed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::time::Duration;

use galamay_protocol::wire::ClientInfo;

use super::*;
use crate::pairlock::PAIRING_LOCK_FAILURES;

const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
const T0: Duration = Duration::ZERO;

fn fresh() -> (tempfile::TempDir, Pairing) {
    let dir = tempfile::tempdir().unwrap();
    let (p, w) = Pairing::load(dir.path());
    assert!(w.is_none());
    (dir, p)
}

fn pair(p: &mut Pairing) {
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    p.begin_attempt(serial, T0).unwrap();
    p.complete(serial, 1, ORIGIN, [9; 32], T0).unwrap();
    assert!(p.promote(1, T0).unwrap().is_some());
}

#[test]
fn a_late_exchange_of_a_code_replaced_long_ago_is_told_it_was_replaced() {
    let (_d, mut p) = fresh();
    p.start(T0).unwrap();
    let first = p.query(T0).unwrap();
    // More codes than the engine remembers the ends of.
    for _ in 0..HISTORY + 2 {
        p.start(T0).unwrap();
    }
    assert_eq!(p.begin_attempt(first, T0).unwrap_err(), ClosedWhy::Replaced);
    // One it still remembers says the same.
    let recent = p.query(T0).unwrap();
    p.start(T0).unwrap();
    assert_eq!(
        p.begin_attempt(recent, T0).unwrap_err(),
        ClosedWhy::Replaced
    );
    // Once no newer code is open, what was forgotten is only "none open".
    p.cancel(T0);
    assert_eq!(
        p.begin_attempt(first, T0).unwrap_err(),
        ClosedWhy::NoneActive
    );
}

#[test]
fn a_late_exchange_of_a_code_the_lock_ended_is_told_so_after_the_lock() {
    let (_d, mut p) = fresh();
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    for _ in 0..PAIRING_LOCK_FAILURES {
        let _ = p.lock.record_failure(T0);
    }
    p.end(PairingClosedCause::Locked, "locked".into());
    assert!(p.unlock(T0));
    assert_eq!(p.begin_attempt(serial, T0).unwrap_err(), ClosedWhy::Locked);
}

#[test]
fn a_code_counts_five_exchanges_and_none_once_one_is_finishing() {
    let (_d, mut p) = fresh();
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    for _ in 0..PAIRING_MAX_ATTEMPTS {
        p.begin_attempt(serial, T0).unwrap();
    }
    assert_eq!(
        p.begin_attempt(serial, T0).unwrap_err(),
        ClosedWhy::AllStarted
    );
    p.complete(serial, 1, ORIGIN, [9; 32], T0).unwrap();
    assert_eq!(
        p.begin_attempt(serial, T0).unwrap_err(),
        ClosedWhy::Finishing
    );
}

#[test]
fn failures_that_lock_pairing_leave_a_pending_pairing_to_finish() {
    let (_d, mut p) = fresh();
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    for _ in 0..3 {
        p.begin_attempt(serial, T0).unwrap();
        assert_eq!(p.fail_attempt(serial, T0), Failed::BadCode);
    }
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    for _ in 0..3 {
        p.begin_attempt(serial, T0).unwrap();
    }
    p.complete(serial, 1, ORIGIN, [9; 32], T0).unwrap();
    assert_eq!(p.fail_attempt(serial, T0), Failed::BadCode);
    assert_eq!(
        p.fail_attempt(serial, T0),
        Failed::Closed(ClosedWhy::Locked)
    );
    assert!(p.promote(1, T0).unwrap().is_some(), "still pairs");
}

#[test]
fn a_damaged_pairing_record_and_lock_record_are_both_said() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join(PAIRING_FILE), "{").unwrap();
    fs::write(dir.path().join(crate::pairlock::PAIRING_LOCK_FILE), "{").unwrap();
    let (mut p, warning) = Pairing::load(dir.path());
    let warning = warning.unwrap();
    assert!(warning.contains("has to pair again"), "{warning}");
    assert!(warning.contains("locked for a minute"), "{warning}");
    assert!(p.lock_status(T0).is_some());
}

#[test]
fn details_of_an_extension_that_is_not_paired_are_not_written() {
    let (d, mut p) = fresh();
    p.note_session("1.0.0", 5).unwrap();
    p.note_client(ClientInfo {
        browser: "Firefox".into(),
        browser_version: Some("140".into()),
        platform: Some("linux".into()),
    })
    .unwrap();
    assert!(!d.path().join(PAIRING_FILE).exists());
}

#[test]
fn a_pairing_record_that_cannot_be_written_or_removed_is_said() {
    let (d, mut p) = fresh();
    pair(&mut p);
    // A folder where the temporary file goes: nothing can be written.
    fs::create_dir(d.path().join(PAIRING_FILE).with_extension("json.tmp")).unwrap();
    let why = p.rename(Some("laptop")).unwrap_err().to_string();
    assert!(why.contains("could not be written"), "{why}");
    // A folder where the record itself goes: it cannot be removed.
    fs::remove_file(d.path().join(PAIRING_FILE)).unwrap();
    fs::create_dir(d.path().join(PAIRING_FILE)).unwrap();
    let why = p.unpair().unwrap_err().to_string();
    assert!(why.contains("could not be removed"), "{why}");
}

#[test]
fn no_code_is_made_without_randomness() {
    let (d, mut p) = fresh();
    let fails = galamay_node::fault::arm("random.fill", d.path(), 0, std::io::ErrorKind::Other);
    let why = p.start(T0).unwrap_err();
    assert!(matches!(why, EngineError::Random(_)), "{why}");
    assert_eq!(fails.fired(), 1);
    assert_eq!(p.query(T0).unwrap_err(), ClosedWhy::NoneActive);
}

#[test]
fn a_late_exchange_of_a_code_whose_record_could_not_be_written_finds_none_open() {
    let (d, mut p) = fresh();
    p.start(T0).unwrap();
    let serial = p.query(T0).unwrap();
    p.begin_attempt(serial, T0).unwrap();
    p.complete(serial, 1, ORIGIN, [9; 32], T0).unwrap();
    fs::create_dir_all(d.path().join(PAIRING_FILE).join("in-the-way")).unwrap();
    assert!(p.promote(1, T0).is_err());
    assert_eq!(
        p.begin_attempt(serial, T0).unwrap_err(),
        ClosedWhy::NoneActive
    );
}

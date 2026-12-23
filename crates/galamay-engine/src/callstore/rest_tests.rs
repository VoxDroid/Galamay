//! A record with empty lines, and a write after which the file cannot even be
//! cut back.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use super::*;

#[test]
fn empty_lines_in_the_record_are_no_damage() {
    let d = tempfile::tempdir().unwrap();
    let line = serde_json::to_string(&Key::call("a", 1, "c1")).unwrap();
    fs::write(d.path().join(CALLS_FILE), format!("\n{line}\n  \n")).unwrap();
    let (s, w) = CallStore::open(d.path());
    assert!(w.is_empty(), "{w:?}");
    assert!(s.any_seen(&[Key::call("a", 1, "c1")]));
}

/// The file is closed when a failed write cannot be undone, and no later
/// reply is acted on: its line could run into a torn one.
#[test]
fn a_write_that_cannot_be_undone_closes_the_record() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = CallStore::open(d.path());
    // Open for reading only: neither the write nor cutting back can work.
    s.file = Some(fs::File::open(d.path().join(CALLS_FILE)).unwrap());
    assert!(s.record(&[Key::call("a", 1, "c1")]).is_err());
    let why = s.record(&[Key::call("a", 2, "c1")]).unwrap_err();
    assert!(why.contains("is not open"), "{why}");
}

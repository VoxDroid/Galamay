//! Names and types that are not plain, and settings that cannot be saved.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn add(s: &AttachStore, stem: &str, mime: &str, ext: &str) -> Attachment {
    s.add(
        "t1",
        "c1",
        NewFile {
            stem: stem.into(),
            mime: mime.into(),
            ext: Some(ext.into()),
            bytes: b"x".to_vec(),
        },
    )
    .unwrap()
}

#[test]
fn a_name_and_a_type_that_are_not_plain_are_replaced() {
    let s = AttachStore::default();
    let a = add(&s, "my_shot 1.final", "text/plain", "");
    assert_eq!(a.name, "my_shot-1-final-1.txt");
    let a = add(&s, "a-b", "image/png", "muchtoolong");
    assert_eq!(a.name, "a-b-2.png");
    let long = format!("text/{}", "x".repeat(200));
    let a = add(&s, "f", &long, "r.s");
    assert_eq!(a.mime, "application/octet-stream");
    assert_eq!(a.name, "f-3.bin");
}

#[test]
fn settings_that_cannot_be_saved_are_said() {
    let d = tempfile::tempdir().unwrap();
    let gone = d.path().join("gone");
    let why = AttachmentSettings::default().save(&gone).unwrap_err();
    assert!(why.contains("could not be saved"), "{why}");
}

#[test]
fn an_offset_beyond_any_file_gives_no_part() {
    let s = AttachStore::default();
    let a = add(&s, "a", "text/plain", "txt");
    for offset in [1 << 40, u64::MAX] {
        assert_eq!(s.part("t1", &a.id, offset), None, "{offset}");
    }
    assert!(s.part("t1", &a.id, 0).is_some());
}

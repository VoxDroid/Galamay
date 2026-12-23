//! A settings record that cannot be opened, read back or trimmed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn lines(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join(SETTINGS_LOG_FILE))
        .unwrap()
        .lines()
        .count()
}

#[test]
fn a_record_that_cannot_be_opened_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let why = append(&dir.path().join("gone"), 1, &["a".into()]).unwrap_err();
    assert!(why.contains("could not be written"), "{why}");
}

#[test]
fn a_record_that_is_not_text_is_added_to_and_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(SETTINGS_LOG_FILE), [0xff, b'\n']).unwrap();
    append(dir.path(), 1, &["a".into()]).unwrap();
    let bytes = std::fs::read(dir.path().join(SETTINGS_LOG_FILE)).unwrap();
    assert!(bytes.starts_with(&[0xff, b'\n']) && bytes.len() > 2);
}

#[test]
fn a_record_that_cannot_be_trimmed_keeps_every_line() {
    let dir = tempfile::tempdir().unwrap();
    let tmp = dir
        .path()
        .join(SETTINGS_LOG_FILE)
        .with_extension("jsonl.tmp");
    std::fs::create_dir(tmp).unwrap();
    let many = vec!["a".to_owned(); TRIM_AT + 1];
    append(dir.path(), 1, &many).unwrap();
    assert_eq!(lines(dir.path()), TRIM_AT + 1);
}

#[test]
fn lines_without_a_time_or_a_text_are_left_out() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(SETTINGS_LOG_FILE),
        "{}\n{\"at\":\"x\"}\n{\"at\":1}\n{\"at\":1,\"what\":2}\n{\"at\":2,\"what\":\"a\"}\n",
    )
    .unwrap();
    assert_eq!(read(dir.path()), [(2, "a".to_owned())]);
}

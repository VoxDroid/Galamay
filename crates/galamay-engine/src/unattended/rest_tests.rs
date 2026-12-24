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

/// A saved schedule that breaks a rule is left out; the others stay.
#[test]
fn a_schedule_that_breaks_a_rule_is_left_out() {
    let good = serde_json::json!({
        "id": "s1", "name": "n", "text": "t",
        "chat": {"chat": "c"}, "when": {"kind": "hours", "hours": 1},
    });
    for (field, value) in [
        ("id", serde_json::json!("")),
        ("chat", serde_json::json!({"chat": ""})),
        ("text", serde_json::Value::Null),
        ("prompt", serde_json::json!("p")),
        ("name", serde_json::json!("")),
    ] {
        let mut bad = good.clone();
        bad["id"] = serde_json::json!("s2");
        bad[field] = value;
        let file = serde_json::json!({"schedules": [good, bad]});
        let (store, warning, _dir) = opened(file.to_string().as_bytes());
        assert_eq!(store.data.schedules.len(), 1, "{field}");
        assert_eq!(store.data.schedules[0].id, "s1", "{field}");
        assert!(warning.unwrap().starts_with("1 of your"), "{field}");
    }
}

#[test]
fn a_folder_the_system_cannot_look_into_is_said() {
    // No system takes a name with a NUL byte.
    let (store, warning) = Store::open(Path::new("data\0"));
    assert!(store.data.schedules.is_empty());
    assert!(warning.unwrap().contains("could not be read"));
}

#[test]
fn a_damaged_file_that_is_gone_is_not_missed() {
    let (mut store, warning, dir) = opened(b"nonsense");
    assert!(warning.is_some());
    std::fs::remove_file(dir.path().join(UNATTENDED_FILE)).unwrap();
    store.save().unwrap();
    assert!(!dir.path().join(DAMAGED_FILE).exists());
    assert_eq!(Store::open(dir.path()).1, None);
}

#[test]
fn taking_back_a_message_that_was_not_counted_changes_nothing() {
    let mut store = Store::default();
    store.count("a", 5);
    store.uncount("a", 6);
    store.uncount("b", 5);
    assert_eq!(store.data.sent.len(), 1);
    store.uncount("a", 5);
    assert!(store.data.sent.is_empty());
}

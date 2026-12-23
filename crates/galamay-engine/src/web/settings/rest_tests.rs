//! Web settings that are too long, repeated, or cannot be read or written.

#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn lists_are_bounded_and_every_entry_is_checked() {
    let many: Vec<String> = (0..=HOSTS_MAX).map(|n| format!("h{n}.example")).collect();
    let too_many = WebSettings {
        read_hosts: many,
        ..WebSettings::default()
    };
    assert_eq!(
        too_many.cleaned().unwrap_err(),
        format!("At most {HOSTS_MAX} hosts can be listed.")
    );
    let bad_write = WebSettings {
        write_hosts: vec!["not a host".into()],
        ..WebSettings::default()
    };
    assert!(bad_write.cleaned().is_err());

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(WEB_SETTINGS_FILE);
    std::fs::write(
        &file,
        r#"{"read_hosts": ["A.example", "a.example", "not a host"]}"#,
    )
    .unwrap();
    let (got, warning) = WebSettings::load(dir.path());
    assert_eq!(warning, None);
    assert_eq!(got.read_hosts, ["a.example"]);
}

#[test]
fn settings_that_cannot_be_read_leave_the_tools_off_and_a_failed_save_is_said() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(WEB_SETTINGS_FILE)).unwrap();
    let (got, warning) = WebSettings::load(dir.path());
    assert!(!got.enabled);
    assert!(warning.unwrap().contains("could not be read"));
    let why = got.save(dir.path()).unwrap_err();
    assert!(
        why.starts_with("the web settings could not be saved ("),
        "{why}"
    );
}

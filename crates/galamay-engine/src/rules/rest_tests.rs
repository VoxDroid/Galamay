//! An allow-list that cannot be read, or cannot be kept aside.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn a_list_that_cannot_be_read_is_empty_and_said() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(COMMAND_RULES_FILE)).unwrap();
    let (rules, warning) = CommandRules::open(dir.path());
    assert!(rules.list().is_empty());
    assert!(warning.unwrap().contains("every command asks"));
}

#[test]
fn one_rule_left_out_is_said_in_the_singular() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(COMMAND_RULES_FILE),
        r#"{"next":2,"rules":[{"id":"r1","program":"","scope":"exact","args":[],"added_at":1}]}"#,
    )
    .unwrap();
    let (_, warning) = CommandRules::open(dir.path());
    let warning = warning.unwrap();
    assert!(warning.contains("1 rule of"), "{warning}");
    assert!(warning.contains("was left out"), "{warning}");
}

/// A damaged list that another program holds open is not written over.
#[cfg(windows)]
#[test]
fn a_damaged_list_that_cannot_be_put_aside_is_kept() {
    use std::os::windows::fs::OpenOptionsExt as _;

    use galamay_node::allow::RuleScope;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(COMMAND_RULES_FILE);
    std::fs::write(&path, "{damaged").unwrap();
    let (rules, _) = CommandRules::open(dir.path());
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let draft = RuleDraft {
        program: "git".into(),
        scope: RuleScope::Exact,
        args: vec!["status".into()],
    };
    let why = rules.add(&draft, 1).unwrap_err();
    assert!(why.contains("could not be saved"), "{why}");
    drop(held);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{damaged");
}

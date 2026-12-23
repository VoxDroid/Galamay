//! What a watch looks at when the watched path is odd: not a name at all, a
//! link, an entry that changes its type, or more entries than it takes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::watch::{ChangeKind, WATCH_ENTRIES_MAX, diff, scan, utc_now};

#[test]
fn a_path_that_cannot_be_looked_at_or_is_a_link_is_refused_with_why() {
    let e = Env::new();
    #[cfg(windows)]
    {
        let why = scan(&e.scope.join("a<b"), &e.data, false).unwrap_err();
        assert!(why.starts_with("Could not look at "), "{why}");
    }
    fs::create_dir(e.sp("real")).unwrap();
    dir_link(&e.sp("link"), &e.sp("real"));
    let why = scan(&e.scope.join("link"), &e.data, true).unwrap_err();
    assert!(why.contains("which a watch never follows"), "{why}");
}

#[test]
fn a_file_that_becomes_a_folder_is_a_change_and_each_kind_has_its_word() {
    let e = Env::new();
    fs::write(e.sp("x"), "1").unwrap();
    fs::write(e.sp("gone"), "1").unwrap();
    let before = scan(&e.scope, &e.data, false).unwrap();
    assert_eq!(before.len(), 2);
    assert!(!before.is_empty());
    fs::remove_file(e.sp("x")).unwrap();
    fs::remove_file(e.sp("gone")).unwrap();
    fs::create_dir(e.sp("x")).unwrap();
    fs::write(e.sp("new"), "1").unwrap();
    let after = scan(&e.scope, &e.data, false).unwrap();
    let seen: Vec<(String, &str)> = diff(&before, &after)
        .into_iter()
        .map(|c| (c.path, c.kind.as_str()))
        .collect();
    // A folder is listed with a slash, so the file is gone and the folder new.
    assert_eq!(
        seen,
        [
            ("gone".to_string(), "deleted"),
            ("new".to_string(), "created"),
            ("x".to_string(), "deleted"),
            ("x/".to_string(), "created"),
        ]
    );
    assert_eq!(ChangeKind::Modified.as_str(), "modified");
    // A watched file that becomes a folder keeps its own empty path.
    let before = scan(&e.scope.join("new"), &e.data, false).unwrap();
    fs::remove_file(e.sp("new")).unwrap();
    fs::create_dir(e.sp("new")).unwrap();
    let after = scan(&e.scope.join("new"), &e.data, false).unwrap();
    assert!(after.is_empty());
    assert_eq!(diff(&before, &after)[0].kind, ChangeKind::Deleted);
    let now = utc_now();
    assert!(now.len() == 20 && now.ends_with('Z'), "{now}");
}

#[test]
fn a_folder_with_more_entries_than_a_watch_takes_says_so() {
    let e = Env::new();
    for i in 0..=WATCH_ENTRIES_MAX {
        fs::File::create(e.scope.join(format!("f{i}"))).unwrap();
    }
    let snap = scan(&e.scope, &e.data, false).unwrap();
    assert_eq!(snap.len(), WATCH_ENTRIES_MAX);
    assert!(snap.truncated);
}

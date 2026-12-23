//! `fs.find` and `fs.tree` on folders that are empty, unreadable or gone,
//! and on offsets past the end.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::Status;
use serde_json::json;

#[test]
fn an_empty_folder_is_said_to_be_empty() {
    let e = Env::new();
    fs::create_dir(e.sp("hollow")).unwrap();
    let o = e.ok1("t", "fs.tree", json!({"path": e.p("hollow")}));
    assert!(o.body.contains("is empty."), "{}", o.body);
    let o = e.ok1("t", "fs.find", json!({"path": e.p("hollow")}));
    assert!(o.body.contains("No entries"), "{}", o.body);
}

#[test]
fn an_offset_past_the_end_says_which_offsets_there_are() {
    let e = Env::new();
    fs::write(e.sp("one.txt"), "1").unwrap();
    fs::write(e.sp("two.txt"), "2").unwrap();
    for tool in ["fs.tree", "fs.find"] {
        let o = e.run1("t", tool, json!({"path": e.p(""), "offset": 2}));
        assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
        assert!(o.body.contains("from 0 to 1"), "{tool}: {}", o.body);
    }
}

#[test]
fn a_file_or_a_missing_folder_is_not_walked() {
    let e = Env::new();
    fs::write(e.sp("one.txt"), "1").unwrap();
    for tool in ["fs.tree", "fs.find"] {
        for (path, words) in [("one.txt", "is a file"), ("gone", "Could not look in")] {
            let o = e.run1("t", tool, json!({"path": e.p(path)}));
            assert_ne!(o.status, Status::Ok, "{tool} {path}: {}", o.body);
            assert!(o.body.contains(words), "{tool} {path}: {}", o.body);
        }
    }
}

#[cfg(windows)]
#[test]
fn a_folder_that_cannot_be_read_is_counted_not_passed_over_in_silence() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::create_dir(e.sp("locked")).unwrap();
    fs::write(e.sp("locked/in.txt"), "1").unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(e.sp("locked"))
        .unwrap();
    for tool in ["fs.tree", "fs.find"] {
        let o = e.ok1("t", tool, json!({"path": e.p("")}));
        assert!(
            o.body.contains("1 folders could not be read."),
            "{tool}: {}",
            o.body
        );
        assert!(!o.body.contains("in.txt"), "{tool}: {}", o.body);
    }
}

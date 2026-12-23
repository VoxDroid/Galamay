//! `fs.find` and `fs.tree` with more entries than one page, with links, with
//! names that almost match, and in a folder that only holds what is left out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use serde_json::json;

#[test]
fn a_link_is_listed_as_one_and_a_pattern_longer_than_a_name_does_not_match() {
    let e = Env::new();
    fs::create_dir(e.sp("real")).unwrap();
    fs::write(e.sp("real/a"), "1").unwrap();
    dir_link(&e.sp("shortcut"), &e.sp("real"));
    let o = e.ok1("t", "fs.tree", json!({"path": e.p("")}));
    assert!(o.body.contains("shortcut (link)"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.find",
        json!({"path": e.p(""), "pattern": "shortcut"}),
    );
    assert!(o.body.contains("shortcut (link)"), "{}", o.body);
    let o = e.ok1("t", "fs.find", json!({"path": e.p(""), "pattern": "ab"}));
    assert!(o.body.contains("No entries"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.find",
        json!({"path": e.p("real"), "pattern": "a*b"}),
    );
    assert!(o.body.contains("No entries"), "{}", o.body);
}

#[test]
fn a_folder_that_holds_only_what_is_left_out_says_so() {
    let e = Env::new();
    fs::create_dir(e.sp("quiet")).unwrap();
    fs::write(e.sp("quiet/.env"), "x").unwrap();
    for tool in ["fs.tree", "fs.find"] {
        let o = e.ok1("t", tool, json!({"path": e.p("quiet")}));
        assert!(!o.body.contains(".env"), "{tool}: {}", o.body);
        assert!(o.body.lines().count() > 1, "{tool}: {}", o.body);
    }
}

#[test]
fn more_entries_than_fit_one_page_are_counted_and_the_next_offset_is_named() {
    let e = Env::new();
    for i in 0..4_500 {
        fs::File::create(e.scope.join(format!("f{i:05}"))).unwrap();
    }
    for tool in ["fs.tree", "fs.find"] {
        let o = e.ok1("t", tool, json!({"path": e.p("")}));
        assert!(o.body.len() < 9_000, "{tool}: {}", o.body.len());
        assert!(o.body.contains("\"offset\": "), "{tool}: {}", o.body);
        assert!(o.body.contains("4,500"), "{tool}: {}", o.body);
        let o = e.ok1("t", tool, json!({"path": e.p(""), "offset": 4_499}));
        assert!(o.body.contains("f04499"), "{tool}: {}", o.body);
        assert!(!o.body.contains("f00000"), "{tool}: {}", o.body);
    }
}

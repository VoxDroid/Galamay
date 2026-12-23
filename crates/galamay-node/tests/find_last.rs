//! `fs.find` on a folder with more entries than one walk looks at. The
//! entries are folders: they are made much faster than files.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use serde_json::json;

#[test]
fn a_walk_that_stops_early_says_that_entries_may_be_missing() {
    let e = Env::new();
    // Just past the 100,000 entries one walk looks at.
    std::thread::scope(|s| {
        for part in 0..8 {
            let e = &e;
            s.spawn(move || {
                let dir = e.sp(&format!("d{part}"));
                fs::create_dir(&dir).unwrap();
                for i in 0..12_500 {
                    fs::create_dir(dir.join(format!("f{i}"))).unwrap();
                }
            });
        }
    });
    let o = e.ok1(
        "t",
        "fs.find",
        json!({"path": e.p(""), "pattern": "nothing-has-this-name"}),
    );
    assert!(
        o.body.contains("stopped after 100,000 entries"),
        "{}",
        o.body
    );
}

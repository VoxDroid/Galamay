//! fs.read with paths, tail and hex; fs.count; fs.hash (section 6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::json;

#[test]
fn several_files_share_one_read() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "alpha\n").unwrap();
    fs::write(e.sp("b.txt"), "x".repeat(10_000)).unwrap();
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"paths": [e.p("a.txt"), e.p("b.txt"), e.p("none.txt")]}),
    );
    assert!(o.body.contains("--- file 1 of 3\n"), "{}", o.body);
    assert!(o.body.contains("alpha"), "{}", o.body);
    assert!(o.body.contains("This is bytes 0 to 2000"), "{}", o.body);
    assert!(
        o.body.contains("--- file 3 of 3\nCould not read"),
        "{}",
        o.body
    );
    for args in [
        json!({"paths": [e.p("a.txt")]}),
        json!({"paths": [e.p("a.txt"), e.p("b.txt")], "offset": 3}),
        json!({"paths": [e.p("a.txt"), e.p("b.txt")], "path": e.p("a.txt")}),
    ] {
        let p = e.plan("t", &[req("c", "fs.read", args.clone())]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{args}");
    }
}

#[test]
fn tail_gives_the_last_lines_numbered() {
    let e = Env::new();
    let text: String = (1..=50).map(|i| format!("line {i}\n")).collect();
    fs::write(e.sp("log.txt"), text).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("log.txt"), "tail": 3}));
    assert!(o.body.contains("lines 48 to 50, the end"), "{}", o.body);
    assert!(
        o.body.ends_with("48| line 48\n49| line 49\n50| line 50"),
        "{}",
        o.body
    );
    let o = e.ok1("t", "fs.read", json!({"path": e.p("log.txt"), "tail": 500}));
    assert!(o.body.contains("1| line 1\n"), "{}", o.body);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.read",
            json!({"path": e.p("log.txt"), "tail": 3, "line": 2}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

#[test]
fn hex_shows_any_bytes() {
    let e = Env::new();
    fs::write(e.sp("b.bin"), [0u8, 1, 0x41, 0x42, 0xff, b'\n', b'z']).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("b.bin"), "hex": true}));
    assert!(
        o.body.contains("00000000  00 01 41 42 ff 0a 7a"),
        "{}",
        o.body
    );
    assert!(o.body.ends_with("|..AB..z|"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": e.p("b.bin"), "hex": true, "offset": 2, "max_bytes": 2}),
    );
    assert!(o.body.contains("00000002  41 42"), "{}", o.body);
    assert!(o.body.contains("\"offset\": 4"), "{}", o.body);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.read",
            json!({"path": e.p("b.bin"), "hex": true, "max_bytes": 2000}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

#[test]
fn count_and_hash_show_no_content() {
    let e = Env::new();
    fs::create_dir_all(e.sp("d/sub")).unwrap();
    fs::write(e.sp("d/a.rs"), "fn main() {}\nlet x = 1;\n").unwrap();
    fs::write(e.sp("d/sub/b.rs"), "x").unwrap();
    fs::write(e.sp("d/c.md"), "hello world").unwrap();
    let o = e.ok1("t", "fs.count", json!({"path": e.p("d")}));
    assert!(
        o.body.contains("3 files (36 bytes), 1 folders"),
        "{}",
        o.body
    );
    assert!(o.body.contains("2 .rs (25 bytes)"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.count",
        json!({"path": e.p("d"), "pattern": "*.md"}),
    );
    assert!(o.body.contains("1 files named"), "{}", o.body);
    let o = e.ok1("t", "fs.count", json!({"path": e.p("d/a.rs")}));
    assert!(
        o.body.contains("2 lines, 7 words, 24 characters"),
        "{}",
        o.body
    );
    let o = e.ok1("t", "fs.hash", json!({"path": e.p("d/c.md")}));
    assert!(
        o.body
            .ends_with("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"),
        "{}",
        o.body
    );
    let o = e.ok1(
        "t",
        "fs.hash",
        json!({"path": e.p("d/c.md"), "algorithm": "sha512"}),
    );
    assert!(o.body.starts_with("SHA-512"), "{}", o.body);
    let o = e.run1("t", "fs.hash", json!({"path": e.p("d")}));
    assert_eq!(o.status, Status::Error);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.hash",
            json!({"path": e.p("d/c.md"), "algorithm": "md5"}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    // Neither tool taints: a write after them is still remembered-able.
    let p = e.plan(
        "t",
        &[req(
            "w",
            "fs.write",
            json!({"path": e.p("d/n.txt"), "content": "x"}),
        )],
    );
    assert!(!p[0].tainted);
}

#[test]
fn notes_are_kept_per_granted_folder_and_always_ask() {
    let e = Env::new();
    fs::create_dir_all(e.sp("sub")).unwrap();
    let o = e.ok1("t", "notes.read", json!({"path": e.p("sub")}));
    assert!(o.body.starts_with("No notes are kept for"), "{}", o.body);
    let p = e.plan(
        "t",
        &[req(
            "n",
            "notes.write",
            json!({"path": e.p(""), "content": "Use tabs."}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::NeedsApproval);
    assert!(p[0].always_asks);
    e.ok1(
        "t",
        "notes.write",
        json!({"path": e.p(""), "content": "Use tabs."}),
    );
    let o = e.ok1(
        "t",
        "notes.write",
        json!({"path": e.p("sub"), "content": "Never touch old/.", "append": true}),
    );
    let step = o.step;
    // Any path inside the folder reaches the same notes.
    let o = e.ok1("t", "notes.read", json!({"path": e.p("sub")}));
    assert!(
        o.body.ends_with(":\nUse tabs.\nNever touch old/."),
        "{}",
        o.body
    );
    // Undo puts the earlier notes back.
    e.node.undo("t", step).unwrap();
    let o = e.ok1("t", "notes.read", json!({"path": e.p("")}));
    assert!(o.body.ends_with(":\nUse tabs."), "{}", o.body);
    let big = "x".repeat(6_001);
    let p = e.plan(
        "t",
        &[req(
            "n",
            "notes.write",
            json!({"path": e.p(""), "content": big}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    // Outside the granted folders there are no notes.
    let p = e.plan("t", &[req("n", "notes.read", json!({"path": e.o("x")}))]);
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

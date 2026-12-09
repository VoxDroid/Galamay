//! fs.find, fs.search and fs.read by lines (section 6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::Status;
use serde_json::json;

fn tainted_after(e: &Env, task: &str) -> bool {
    e.plan(
        task,
        &[req(
            "w",
            "fs.write",
            json!({"path": e.p("probe.txt"), "content": "x"}),
        )],
    )[0]
    .tainted
}

#[test]
fn read_by_lines_numbers_them_and_says_where_to_go_on() {
    let e = Env::new();
    let text: String = (1..=1000).map(|i| format!("line {i}\r\n")).collect();
    fs::write(e.sp("a.txt"), text).unwrap();
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": e.p("a.txt"), "line": 10, "lines": 3}),
    );
    assert!(o.body.contains("has 1,000 lines"), "{}", o.body);
    assert!(o.body.contains("This is lines 10 to 12."), "{}", o.body);
    assert!(
        o.body.contains("\n10| line 10\n11| line 11\n12| line 12"),
        "{}",
        o.body
    );
    assert!(
        o.body.contains("call fs.read with \"line\": 13."),
        "{}",
        o.body
    );
    assert!(!o.body.contains('\r'));
    assert!(tainted_after(&e, "t"));
    // A long read stops at what fits one result body.
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": e.p("a.txt"), "line": 1, "lines": 2000}),
    );
    assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
    assert!(o.body.contains("More remains"), "{}", o.body);
    let o = e.ok1("t", "fs.read", json!({"path": e.p("a.txt"), "line": 999}));
    assert!(
        o.body.contains("lines 999 to 1000, the end of the file."),
        "{}",
        o.body
    );
    let o = e.run1("t", "fs.read", json!({"path": e.p("a.txt"), "line": 1001}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("past the end"), "{}", o.body);
}

#[test]
fn read_by_lines_cuts_a_very_long_line_and_names_its_byte_offset() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), format!("short\n{}\nend", "x".repeat(5000))).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("a.txt"), "line": 1}));
    assert!(
        o.body.contains(
            "Line 2 was cut after 2,000 characters; read the rest with fs.read \"offset\": 2006."
        ),
        "{}",
        o.body
    );
    assert!(o.body.contains("3| end"), "{}", o.body);
}

#[test]
fn read_takes_bytes_or_lines_but_not_both() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    let o = e.run1(
        "t",
        "fs.read",
        json!({"path": e.p("a.txt"), "line": 1, "offset": 0}),
    );
    assert_eq!(o.status, Status::Blocked);
    assert!(o.body.contains("not both"), "{}", o.body);
}

#[test]
fn find_walks_in_listing_order_and_skips_git_and_protected_entries() {
    let e = Env::new();
    fs::create_dir_all(e.sp("src/b")).unwrap();
    fs::create_dir_all(e.sp(".git/objects")).unwrap();
    fs::create_dir_all(e.sp("node_modules/x")).unwrap();
    fs::write(e.sp("src/Main.rs"), "").unwrap();
    fs::write(e.sp("src/b/lib.rs"), "").unwrap();
    fs::write(e.sp(".git/objects/a.rs"), "").unwrap();
    fs::write(e.sp("node_modules/x/y.rs"), "").unwrap();
    fs::write(e.sp("src/.env"), "SECRET=1").unwrap();
    fs::write(e.sp("README.md"), "").unwrap();
    let o = e.ok1("t", "fs.find", json!({"path": e.p(""), "pattern": "*.RS"}));
    let lines: Vec<&str> = o.body.lines().skip(1).collect();
    assert_eq!(lines[0], "src/b/lib.rs", "{}", o.body);
    assert_eq!(lines[1], "src/Main.rs", "{}", o.body);
    assert!(o.body.contains("Not looked inside 2 folders"), "{}", o.body);
    assert!(
        o.body.contains("1 protected entries were left out."),
        "{}",
        o.body
    );
    let o = e.ok1(
        "t",
        "fs.find",
        json!({"path": e.p(""), "pattern": "*.rs", "all": true}),
    );
    assert!(o.body.contains(".git/objects/a.rs"), "{}", o.body);
    assert!(o.body.contains("node_modules/x/y.rs"), "{}", o.body);
    let o = e.ok1("t", "fs.find", json!({"path": e.p(""), "depth": 1}));
    assert!(o.body.lines().any(|l| l == "src/"), "{}", o.body);
    assert!(!o.body.contains("Main.rs"), "{}", o.body);
    // Names only: finding does not taint.
    assert!(!tainted_after(&e, "t"));
}

#[test]
fn find_pages_by_offset() {
    let e = Env::new();
    for i in 0..900 {
        fs::write(e.sp(&format!("file-with-a-longish-name-{i:04}.txt")), "").unwrap();
    }
    let o = e.ok1("t", "fs.find", json!({"path": e.p("")}));
    assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
    let shown = o.body.lines().filter(|l| l.ends_with(".txt")).count();
    assert!(
        o.body.contains(&format!("\"offset\": {shown}")),
        "{}",
        o.body
    );
    let o = e.ok1("t", "fs.find", json!({"path": e.p(""), "offset": shown}));
    assert!(
        o.body
            .contains(&format!("file-with-a-longish-name-{shown:04}.txt"))
    );
    let o = e.run1("t", "fs.find", json!({"path": e.p(""), "offset": 900}));
    assert_eq!(o.status, Status::Error);
}

#[test]
fn search_finds_lines_skips_binary_and_secrets_and_taints() {
    let e = Env::new();
    fs::create_dir_all(e.sp("src")).unwrap();
    fs::write(e.sp("src/a.rs"), "fn main() {\n    let Needle = 1;\n}\n").unwrap();
    fs::write(e.sp("src/b.txt"), "a needle here\nnone\n").unwrap();
    fs::write(e.sp("src/bin.dat"), b"needle\0\x01\x02").unwrap();
    fs::write(e.sp(".env"), "needle=secret").unwrap();
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(o.body.contains("src/b.txt:1| a needle here"), "{}", o.body);
    assert!(!o.body.contains("a.rs"), "{}", o.body);
    assert!(!o.body.contains("secret"), "{}", o.body);
    assert!(o.body.contains("1 files were not searched"), "{}", o.body);
    assert!(tainted_after(&e, "t"));

    let o = e.ok1(
        "u",
        "fs.search",
        json!({"path": e.p(""), "text": "needle", "ignore_case": true, "pattern": "*.rs"}),
    );
    assert!(
        o.body.contains("src/a.rs:2|     let Needle = 1;"),
        "{}",
        o.body
    );
    assert!(!o.body.contains("b.txt"), "{}", o.body);

    let o = e.ok1("v", "fs.search", json!({"path": e.p(""), "text": "absent"}));
    assert!(o.body.starts_with("No lines in"), "{}", o.body);
    // Nothing was returned, so nothing tainted the task.
    assert!(!tainted_after(&e, "v"));

    let o = e.ok1(
        "w",
        "fs.search",
        json!({"path": e.p("src/b.txt"), "text": "needle"}),
    );
    assert!(o.body.contains("b.txt:1| a needle here"), "{}", o.body);
}

#[test]
fn search_cuts_a_long_line_around_the_match() {
    let e = Env::new();
    fs::write(
        e.sp("a.txt"),
        format!("{}needle{}", "a".repeat(1000), "b".repeat(1000)),
    )
    .unwrap();
    let o = e.ok1(
        "t",
        "fs.search",
        json!({"path": e.p("a.txt"), "text": "needle"}),
    );
    let line = o.body.lines().find(|l| l.contains("| ")).unwrap();
    assert!(line.contains("…") && line.chars().count() < 340, "{line}");
}

#[test]
fn a_search_in_a_batch_taints_the_calls_planned_after_it() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    let plans = e.plan(
        "t",
        &[
            req("s", "fs.search", json!({"path": e.p(""), "text": "x"})),
            req(
                "w",
                "fs.write",
                json!({"path": e.p("b.txt"), "content": "y"}),
            ),
        ],
    );
    assert!(!plans[0].tainted);
    assert!(plans[1].tainted);
}

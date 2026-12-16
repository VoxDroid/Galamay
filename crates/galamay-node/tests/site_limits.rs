//! A site's smaller result size (protocol section 5, "Result size per site"):
//! every result the node makes fits it, and long listings, searches and reads
//! can still be paged through to the end, every entry once.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{
    RESULT_BODY_CHARS, RESULT_BODY_MIN_CHARS, Request, Status, result_body_limit, with_result_limit,
};
use serde_json::{Value, json};

/// Runs a read call with the node's results limited to `limit` characters.
fn run_with(e: &Env, limit: usize, call: Request) -> String {
    let o = with_result_limit(limit, || {
        e.node
            .execute("t", std::slice::from_ref(&call), &[])
            .unwrap()
    });
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    assert!(
        o[0].body.chars().count() <= limit.clamp(RESULT_BODY_MIN_CHARS, RESULT_BODY_CHARS),
        "{} characters for a limit of {limit}",
        o[0].body.chars().count()
    );
    o[0].body.clone()
}

/// The number after `key` in the last line that holds it: the offset or
/// line the page tells the AI to ask for next.
fn next_after(body: &str, key: &str) -> Option<u64> {
    let line = body.lines().rev().find(|l| l.contains(key))?;
    let at = line.find(key)? + key.len();
    line[at..]
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()
}

/// Pages through a tool with `args` plus the offset each page names, and
/// returns every page.
fn walk(e: &Env, limit: usize, tool: &str, mut args: Value, key: &str) -> Vec<String> {
    let mut pages = Vec::new();
    loop {
        let body = run_with(e, limit, req("c1", tool, args.clone()));
        let last = body.lines().last().unwrap_or("");
        let next = last
            .contains("There are more")
            .then(|| next_after(last, key))
            .flatten();
        pages.push(body);
        match next {
            Some(n) => args["offset"] = json!(n),
            None => return pages,
        }
        assert!(pages.len() < 2_000, "paging does not end");
    }
}

fn make_many(e: &Env, n: usize) -> Vec<String> {
    let names: Vec<String> = (0..n)
        .map(|i| format!("photo_from_the_summer_holiday_{i:04}.jpeg"))
        .collect();
    fs::create_dir_all(e.sp("many")).unwrap();
    for name in &names {
        fs::write(e.sp("many").join(name), "x").unwrap();
    }
    names
}

#[test]
fn a_listing_at_a_smaller_size_pages_through_every_entry_once() {
    let e = Env::new();
    let names = make_many(&e, 450);
    let big = walk(
        &e,
        RESULT_BODY_CHARS,
        "fs.list",
        json!({"path": e.p("many")}),
        "\"offset\":",
    );
    let small = walk(
        &e,
        RESULT_BODY_MIN_CHARS,
        "fs.list",
        json!({"path": e.p("many")}),
        "\"offset\":",
    );
    assert!(
        small.len() > big.len(),
        "{} pages and {}",
        small.len(),
        big.len()
    );
    let all: String = small.join("\n");
    let mut at = 0;
    for n in &names {
        let found = all[at..]
            .find(n.as_str())
            .unwrap_or_else(|| panic!("{n} is missing"));
        at += found + n.len();
    }
    for n in &names {
        assert_eq!(all.matches(n.as_str()).count(), 1, "{n} is listed once");
    }
}

#[test]
fn find_search_and_tree_page_through_at_a_smaller_size() {
    let e = Env::new();
    let names = make_many(&e, 300);
    let lines: String = (0..600)
        .map(|i| format!("needle on line {i} with some more words around it\n"))
        .collect();
    fs::write(e.sp("many/hay.txt"), &lines).unwrap();
    for (tool, args, want) in [
        (
            "fs.find",
            json!({"path": e.p("many"), "pattern": "*.jpeg"}),
            names.len(),
        ),
        (
            "fs.tree",
            json!({"path": e.p("many"), "depth": 2}),
            names.len(),
        ),
        (
            "fs.search",
            json!({"path": e.p("many/hay.txt"), "text": "needle"}),
            600,
        ),
    ] {
        let pages = walk(&e, RESULT_BODY_MIN_CHARS, tool, args, "\"offset\":");
        assert!(pages.len() > 1, "{tool}");
        let all = pages.join("\n");
        let seen = if tool == "fs.search" {
            all.matches("needle on line").count()
        } else {
            all.matches("photo_from_the_summer_holiday_").count()
        };
        assert_eq!(seen, want, "{tool}: every entry once");
    }
}

#[test]
fn a_file_read_at_a_smaller_size_continues_by_offset_to_the_same_bytes() {
    let e = Env::new();
    let text: String = (0..1_500)
        .map(|i| format!("line number {i} of the file\n"))
        .collect();
    fs::write(e.sp("big.txt"), &text).unwrap();
    let mut got = String::new();
    let mut offset = 0u64;
    let mut pages = 0;
    loop {
        let body = run_with(
            &e,
            RESULT_BODY_MIN_CHARS,
            req(
                "c1",
                "fs.read",
                json!({"path": e.p("big.txt"), "offset": offset, "max_bytes": 6000}),
            ),
        );
        pages += 1;
        let (head, content) = body.split_once('\n').unwrap();
        got.push_str(content);
        if head.contains("the end of the file") {
            break;
        }
        offset = next_after(head, "\"offset\":").expect("a next offset");
        assert!(pages < 500);
    }
    assert_eq!(got, text);
    assert!(pages > 6000usize.div_ceil(2200) / 2, "{pages}");
    // At the full size the same call still gives its 6,000 bytes.
    let body = run_with(
        &e,
        RESULT_BODY_CHARS,
        req("c1", "fs.read", json!({"path": e.p("big.txt")})),
    );
    assert_eq!(body.split_once('\n').unwrap().1.len(), 6_000);
}

#[test]
fn a_file_read_by_lines_at_a_smaller_size_continues_by_line() {
    let e = Env::new();
    let text: String = (1..=3_000).map(|i| format!("row {i}\n")).collect();
    fs::write(e.sp("rows.txt"), &text).unwrap();
    let mut line = 1u64;
    let mut seen = Vec::new();
    loop {
        let body = run_with(
            &e,
            RESULT_BODY_MIN_CHARS,
            req(
                "c1",
                "fs.read",
                json!({"path": e.p("rows.txt"), "line": line, "lines": 2000}),
            ),
        );
        let (head, rows) = body.split_once('\n').unwrap();
        for l in rows.lines() {
            let (n, _) = l.split_once("| ").unwrap();
            seen.push(n.parse::<u64>().unwrap());
        }
        if head.contains("the end of the file") {
            break;
        }
        line = next_after(head, "\"line\":").expect("a next line");
    }
    assert_eq!(seen, (1..=3_000).collect::<Vec<u64>>());
}

#[test]
fn a_hex_read_and_a_file_set_read_fit_a_smaller_size() {
    let e = Env::new();
    fs::write(e.sp("bin.dat"), vec![7u8; 5_000]).unwrap();
    for n in 1..=3 {
        fs::write(e.sp(&format!("f{n}.txt")), "abc ".repeat(2_000)).unwrap();
    }
    run_with(
        &e,
        RESULT_BODY_MIN_CHARS,
        req(
            "c1",
            "fs.read",
            json!({"path": e.p("bin.dat"), "hex": true, "max_bytes": 1024}),
        ),
    );
    run_with(
        &e,
        RESULT_BODY_MIN_CHARS,
        req(
            "c1",
            "fs.read",
            json!({"paths": [e.p("f1.txt"), e.p("f2.txt"), e.p("f3.txt")], "max_bytes": 6000}),
        ),
    );
}

#[test]
fn the_limit_is_kept_in_range_and_put_back() {
    assert_eq!(result_body_limit(), RESULT_BODY_CHARS);
    with_result_limit(10, || {
        assert_eq!(result_body_limit(), RESULT_BODY_MIN_CHARS)
    });
    with_result_limit(usize::MAX, || {
        assert_eq!(result_body_limit(), RESULT_BODY_CHARS);
    });
    with_result_limit(5_000, || {
        assert_eq!(result_body_limit(), 5_000);
        with_result_limit(4_000, || assert_eq!(result_body_limit(), 4_000));
        assert_eq!(result_body_limit(), 5_000);
    });
    assert_eq!(result_body_limit(), RESULT_BODY_CHARS);
    let r = std::panic::catch_unwind(|| with_result_limit(4_000, || panic!("boom")));
    assert!(r.is_err());
    assert_eq!(
        result_body_limit(),
        RESULT_BODY_CHARS,
        "put back after a panic"
    );
}

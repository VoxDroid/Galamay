//! Calls of the extra tools with arguments they do not take, without ones
//! they need, or with a database outside the granted folders.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{ExtraTools, Verdict};
use serde_json::json;

fn all_on(e: &Env) {
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            sqlite: true,
            clipboard: true,
            screen: true,
        })
        .unwrap();
}

#[test]
fn a_call_with_wrong_arguments_is_blocked_and_says_which() {
    let e = Env::new();
    all_on(&e);
    let db = e.p("a.db");
    for (tool, args, words) in [
        (
            "sqlite.query",
            json!({"path": db, "sql": "SELECT 1", "write": true}),
            "`write`",
        ),
        ("sqlite.query", json!({"sql": "SELECT 1"}), "`path`"),
        (
            "screen.capture",
            json!({"target": "screen 1", "quality": 9}),
            "`quality`",
        ),
    ] {
        let p = e.plan("t", &[req("c", tool, args)]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}");
        assert!(p.reason.contains(words), "{tool}: {}", p.reason);
    }
}

#[test]
fn the_tables_of_a_database_outside_the_granted_folders_are_not_listed() {
    let e = Env::new();
    all_on(&e);
    let outside = e.outside.join("a.db");
    let c = rusqlite::Connection::open(&outside).unwrap();
    c.execute_batch("CREATE TABLE secret_table(a)").unwrap();
    drop(c);
    let r = [req("c", "sqlite.schema", json!({"path": e.o("a.db")}))];
    let p = e.plan("t", &r).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    let out = e.node.execute("t", &r, &[]).unwrap().remove(0);
    assert!(!out.body.contains("secret_table"), "{}", out.body);
}

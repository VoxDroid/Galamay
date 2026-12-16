//! The extra tools in the node (section 6, "Extra tools"): the SQLite tools
//! and the planning of the tools the engine runs. Attacks first.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{ExtraTools, Status, Verdict};
use serde_json::{Value, json};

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

fn make_db(path: &std::path::Path, sql: &str) {
    let c = rusqlite::Connection::open(path).unwrap();
    c.execute_batch(sql).unwrap();
}

const PEOPLE: &str = "CREATE TABLE people (id INTEGER PRIMARY KEY, name TEXT, note BLOB);
INSERT INTO people (name, note) VALUES ('row-a', x'0102'), ('row-b', NULL), ('row-c', NULL);";

fn query(e: &Env, path: &str, sql: &str) -> galamay_node::Outcome {
    e.run1("t", "sqlite.query", json!({"path": path, "sql": sql}))
}

#[test]
fn the_tools_are_off_by_default_and_blocked_with_the_setting_named() {
    let e = Env::new();
    make_db(&e.sp("a.db"), PEOPLE);
    for (tool, args) in [
        (
            "sqlite.query",
            json!({"path": e.p("a.db"), "sql": "select 1"}),
        ),
        ("sqlite.schema", json!({"path": e.p("a.db")})),
        ("sys.info", json!({})),
        ("clipboard.read", json!({})),
        ("clipboard.write", json!({"text": "x"})),
        ("screen.capture", json!({"target": "screen 1"})),
    ] {
        let p = e.plan("t", &[req("c", tool, args)]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}");
        assert!(p.reason.contains("Extra tools"), "{tool}: {}", p.reason);
    }
}

#[test]
fn a_select_reads_rows_and_changes_nothing() {
    let e = Env::new();
    all_on(&e);
    make_db(&e.sp("a.db"), PEOPLE);
    let before = snapshot(&e.scope);
    let o = query(&e, &e.p("a.db"), "select id, name from people order by id");
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(
        o.body.contains("row-a") && o.body.contains("row-c"),
        "{}",
        o.body
    );
    assert_eq!(before, snapshot(&e.scope));
    let p = e
        .plan(
            "t",
            &[req(
                "c",
                "sqlite.query",
                json!({"path": e.p("a.db"), "sql": "select 1"}),
            )],
        )
        .remove(0);
    assert_eq!(p.verdict, Verdict::Allowed);
    let s = e.run1("t", "sqlite.schema", json!({"path": e.p("a.db")}));
    assert!(
        s.body.contains("people") && s.body.contains("name"),
        "{}",
        s.body
    );
}

#[test]
fn writes_and_changes_of_the_schema_are_refused_and_the_file_is_unchanged() {
    let e = Env::new();
    all_on(&e);
    make_db(&e.sp("a.db"), PEOPLE);
    let before = fs::read(e.sp("a.db")).unwrap();
    for sql in [
        "insert into people (name) values ('X')",
        "update people set name = 'X'",
        "delete from people",
        "drop table people",
        "create table t2 (a)",
        "alter table people add column z",
        "vacuum",
        "pragma journal_mode = delete",
        "pragma user_version = 5",
        "attach database ':memory:' as m",
        "select load_extension('x')",
        "select writefile('x','y')",
        "select 1; drop table people",
    ] {
        let o = query(&e, &e.p("a.db"), sql);
        assert_eq!(o.status, Status::Error, "{sql}: {}", o.body);
    }
    assert_eq!(fs::read(e.sp("a.db")).unwrap(), before);
    assert_eq!(
        query(&e, &e.p("a.db"), "select count(*) from people").status,
        Status::Ok
    );
}

#[test]
fn attach_cannot_reach_a_file_outside_the_granted_folders() {
    let e = Env::new();
    all_on(&e);
    make_db(&e.sp("a.db"), PEOPLE);
    make_db(
        &fs::canonicalize(&e.outside).unwrap().join("secret.db"),
        "create table s (v); insert into s values ('hidden');",
    );
    let target = e.o("secret.db");
    let o = query(
        &e,
        &e.p("a.db"),
        &format!("attach database '{target}' as x"),
    );
    assert_eq!(o.status, Status::Error, "{}", o.body);
    let o = query(&e, &e.p("a.db"), &format!("select * from '{target}'.s"));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(!o.body.contains("hidden"));
}

#[test]
fn a_database_outside_the_granted_folders_or_named_as_a_uri_is_not_opened() {
    let e = Env::new();
    all_on(&e);
    make_db(
        &fs::canonicalize(&e.outside).unwrap().join("secret.db"),
        "create table s (v); insert into s values ('hidden');",
    );
    for path in [
        e.o("secret.db"),
        format!("file:{}?mode=ro", e.o("secret.db")),
        format!("{}/../outside/secret.db", e.p("")),
        "file::memory:".to_owned(),
        String::new(),
    ] {
        let p = e
            .plan(
                "t",
                &[req(
                    "c",
                    "sqlite.query",
                    json!({"path": path, "sql": "select 1"}),
                )],
            )
            .remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{path}");
    }
}

#[test]
fn an_endless_recursive_query_is_stopped() {
    let e = Env::new();
    all_on(&e);
    make_db(&e.sp("a.db"), PEOPLE);
    let started = std::time::Instant::now();
    let o = query(
        &e,
        &e.p("a.db"),
        "with recursive r(n) as (select 1 union all select n + 1 from r) select count(*) from r",
    );
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(started.elapsed() < std::time::Duration::from_secs(30));
}

#[test]
fn a_huge_blob_and_a_huge_text_never_flood_the_result() {
    let e = Env::new();
    all_on(&e);
    make_db(&e.sp("a.db"), PEOPLE);
    let o = query(
        &e,
        &e.p("a.db"),
        "select zeroblob(10000000) as b, replace(hex(zeroblob(5000)), '0', 'ab') as t",
    );
    assert!(
        o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS,
        "{}",
        o.body.len()
    );
    assert!(!o.body.contains(&"0".repeat(500)));
}

#[test]
fn rows_are_capped_and_paged_with_an_offset() {
    let e = Env::new();
    all_on(&e);
    make_db(
        &e.sp("a.db"),
        "create table n (v integer); with recursive r(i) as (select 1 union all select i+1 from r where i < 1200) insert into n select i from r;",
    );
    let over = e.run1(
        "t",
        "sqlite.query",
        json!({"path": e.p("a.db"), "sql": "select v from n order by v", "rows": 501}),
    );
    assert_eq!(over.status, Status::Blocked, "{}", over.body);
    let o = e.ok1(
        "t",
        "sqlite.query",
        json!({"path": e.p("a.db"), "sql": "select v from n order by v", "rows": 500}),
    );
    assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
    assert!(o.body.contains("offset"), "{}", o.body);
    let o = e.ok1(
        "t",
        "sqlite.query",
        json!({"path": e.p("a.db"), "sql": "select v from n order by v", "rows": 3, "offset": 1198}),
    );
    assert!(
        o.body.contains("1199") && o.body.contains("1200"),
        "{}",
        o.body
    );
}

/// A database in write-ahead log mode is read from a copy; nothing next to
/// the original is created or changed.
#[test]
fn a_wal_database_is_read_from_a_copy_and_nothing_next_to_it_changes() {
    let e = Env::new();
    all_on(&e);
    let path = e.sp("w.db");
    let keep = rusqlite::Connection::open(&path).unwrap();
    keep.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; create table w (v); insert into w values ('in the log');")
        .unwrap();
    let before = snapshot(&e.scope);
    let o = query(&e, &e.p("w.db"), "select v from w");
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("in the log"), "{}", o.body);
    assert!(o.body.to_lowercase().contains("copy"), "{}", o.body);
    assert_eq!(before, snapshot(&e.scope));
    drop(keep);
}

#[test]
fn a_file_that_is_not_a_database_is_an_error() {
    let e = Env::new();
    all_on(&e);
    fs::write(e.sp("n.db"), "not a database at all, just words").unwrap();
    let o = query(&e, &e.p("n.db"), "select 1");
    assert_eq!(o.status, Status::Error, "{}", o.body);
}

fn planned(e: &Env, tool: &str, args: Value) -> galamay_node::Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

#[test]
fn the_clipboard_and_the_screen_always_ask_and_sys_info_does_not() {
    let e = Env::new();
    all_on(&e);
    let p = planned(&e, "sys.info", json!({}));
    assert_eq!(p.verdict, Verdict::Allowed);
    for (tool, args) in [
        ("clipboard.read", json!({})),
        ("clipboard.write", json!({"text": "hello"})),
        ("screen.capture", json!({"target": "window"})),
        ("screen.capture", json!({})),
    ] {
        let p = planned(&e, tool, args);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{tool}");
        assert!(p.always_asks, "{tool}");
        let ext = p.external.as_ref().unwrap();
        assert_eq!(ext.server, "Galamay");
        assert_eq!(ext.tool, tool);
    }
    let p = planned(&e, "clipboard.write", json!({"text": "a\u{202e}b\nc"}));
    let args = &p.external.as_ref().unwrap().arguments;
    assert!(args.contains("c") && !args.contains('\u{202e}'), "{args}");
}

#[test]
fn bad_arguments_of_the_engine_tools_are_blocked() {
    let e = Env::new();
    all_on(&e);
    for (tool, args) in [
        ("clipboard.write", json!({})),
        ("clipboard.write", json!({"text": ""})),
        ("clipboard.write", json!({"text": "x".repeat(100_001)})),
        ("clipboard.write", json!({"text": "x", "extra": 1})),
        ("screen.capture", json!({"target": "screen 17"})),
        ("screen.capture", json!({"target": "Bank"})),
        ("screen.capture", json!({"target": "window: Bank"})),
        ("sys.info", json!({"all": true})),
    ] {
        let p = planned(&e, tool, args.clone());
        assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}");
    }
}

#[test]
fn the_engine_tools_cannot_be_run_by_the_node_alone() {
    let e = Env::new();
    all_on(&e);
    for (tool, args) in [
        ("sys.info", json!({})),
        ("clipboard.read", json!({})),
        ("screen.capture", json!({})),
    ] {
        let r = [req("c", tool, args)];
        let plans = e.plan("t", &r);
        let approvals: Vec<_> = plans
            .iter()
            .filter(|p| p.verdict == Verdict::NeedsApproval)
            .map(|p| galamay_node::Approval::allow_once(p.call_id.clone()))
            .collect();
        let out = e.node.execute("t", &r, &approvals).unwrap();
        assert_ne!(out[0].status, Status::Ok, "{tool}: {}", out[0].body);
    }
}

#[test]
fn help_lists_an_extra_tool_only_while_its_switch_is_on() {
    let e = Env::new();
    let o = e.ok1("t", "galamay.help", json!({}));
    assert!(!o.body.contains("clipboard.read"), "{}", o.body);
    all_on(&e);
    let o = e.ok1("t", "galamay.help", json!({}));
    assert!(o.body.contains("clipboard.read"), "{}", o.body);
}

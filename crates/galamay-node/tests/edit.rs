//! fs.edit, fs.write with append, and what their approvals show (sections
//! 3 and 6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Kind, Status, Verdict};
use galamay_protocol::wire::{ContentKind, LineOp};
use serde_json::json;

fn edit(e: &Env, file: &str, edits: serde_json::Value) -> galamay_node::Request {
    req("e", "fs.edit", json!({"path": e.p(file), "edits": edits}))
}

#[test]
fn an_edit_shows_its_diff_runs_and_can_be_undone() {
    let e = Env::new();
    let text: String = (1..=20).map(|i| format!("line {i}\n")).collect();
    fs::write(e.sp("a.txt"), &text).unwrap();
    let r = edit(&e, "a.txt", json!([{"old": "line 10\n", "new": "ten\n"}]));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    assert!(p.summary.contains("1 change"), "{}", p.summary);
    let c = p.content.unwrap();
    assert_eq!(c.kind, ContentKind::Diff);
    assert_eq!((c.added, c.removed), (1, 1));
    assert!(
        c.lines
            .iter()
            .any(|l| l.op == LineOp::Del && l.text == "line 10")
    );
    assert!(
        c.lines
            .iter()
            .any(|l| l.op == LineOp::Add && l.text == "ten")
    );
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        text.replace("line 10\n", "ten\n")
    );
    let u = e.node.undo("t", None).unwrap();
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), text);
}

#[test]
fn an_edit_that_cannot_apply_is_blocked_with_what_to_do() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x = 1\nx = 1\n").unwrap();
    let cases = [
        (json!([{"old": "x = 1", "new": "y"}]), "found 2 times"),
        (json!([{"old": "z", "new": "y"}]), "not found"),
        (
            json!([{"old": "x = 1\nx", "new": "x = 1\nx"}]),
            "change nothing",
        ),
        (json!([{"old": "", "new": "y"}]), "is empty"),
        (
            json!([{"old": "x", "new": "y", "more": 1}]),
            "exactly the fields",
        ),
        (json!([]), "1 to 20"),
    ];
    for (edits, want) in cases {
        let p = e.plan("t", &[edit(&e, "a.txt", edits.clone())]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{edits}");
        assert!(p.reason.contains(want), "{edits}: {}", p.reason);
        assert!(p.content.is_none());
    }
    let p = e
        .plan(
            "t",
            &[edit(&e, "none.txt", json!([{"old": "a", "new": "b"}]))],
        )
        .remove(0);
    assert!(p.reason.contains("does not exist"), "{}", p.reason);
    fs::write(e.sp("bin.dat"), [0xff, 0xfe, 0x00]).unwrap();
    let p = e
        .plan(
            "t",
            &[edit(&e, "bin.dat", json!([{"old": "a", "new": "b"}]))],
        )
        .remove(0);
    assert!(p.reason.contains("not a UTF-8 text file"), "{}", p.reason);
}

#[test]
fn append_adds_to_the_end_and_shows_the_new_lines() {
    let e = Env::new();
    fs::write(e.sp("log.txt"), "one\n").unwrap();
    let r = req(
        "a",
        "fs.write",
        json!({"path": e.p("log.txt"), "content": "two\n", "append": true}),
    );
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    let c = p.content.unwrap();
    assert_eq!((c.added, c.removed), (1, 0));
    let add = c.lines.iter().find(|l| l.op == LineOp::Add).unwrap();
    assert_eq!((add.new, add.text.as_str()), (Some(2), "two"));
    assert_eq!(e.run("t", &[r]).remove(0).status, Status::Ok);
    assert_eq!(fs::read_to_string(e.sp("log.txt")).unwrap(), "one\ntwo\n");
    let both = json!({"path": e.p("log.txt"), "content": "x", "append": true, "overwrite": true});
    let p = e.plan("t", &[req("b", "fs.write", both)]).remove(0);
    assert!(p.reason.contains("not both"), "{}", p.reason);
    let p = e
        .plan(
            "t",
            &[req(
                "n",
                "fs.write",
                json!({"path": e.p("new.txt"), "content": "x", "append": true}),
            )],
        )
        .remove(0);
    assert!(p.reason.contains("does not exist"), "{}", p.reason);
}

#[test]
fn a_new_file_shows_its_start() {
    let e = Env::new();
    let p = e
        .plan(
            "t",
            &[req(
                "w",
                "fs.write",
                json!({"path": e.p("n.txt"), "content": "a\nb\n"}),
            )],
        )
        .remove(0);
    let c = p.content.unwrap();
    assert_eq!(c.kind, ContentKind::New);
    assert!(c.complete);
    let texts: Vec<&str> = c.lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["a", "b"]);
}

#[test]
fn a_second_change_to_the_same_file_waits_for_the_next_message() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a\n").unwrap();
    let reqs = [
        req(
            "w",
            "fs.write",
            json!({"path": e.p("a.txt"), "content": "b\n", "overwrite": true}),
        ),
        edit(&e, "a.txt", json!([{"old": "a", "new": "c"}])),
    ];
    let plans = e.plan("t", &reqs);
    assert_eq!(plans[1].verdict, Verdict::Blocked);
    assert!(
        plans[1].reason.contains("next message"),
        "{}",
        plans[1].reason
    );
    let out = e.run("t", &reqs);
    assert_eq!(out[0].status, Status::Ok);
    assert_eq!(out[1].status, Status::Blocked);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "b\n");
}

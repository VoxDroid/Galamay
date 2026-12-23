//! What the node holds an approval to when several calls come at once, when
//! its records are many, old or cannot be written, and when a folder has a
//! name that is not text.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{
    Access, Approval, BeforeAnswer, CallHooks, CallPlace, Node, Outcome, Request, Status, Verdict,
};
use galamay_protocol::wire::ChatLabel;
use serde_json::json;

fn write(id: &str, path: &str, content: &str) -> Request {
    req(
        id,
        "fs.write",
        json!({"path": path, "content": content, "overwrite": true}),
    )
}

/// Plans the batch, approves every call of `yes` once and runs it.
fn run_approving(e: &Env, reqs: &[Request], yes: &[&str]) -> Vec<Outcome> {
    e.plan("t", reqs);
    let approvals: Vec<Approval> = yes.iter().map(|id| Approval::allow_once(*id)).collect();
    e.node.execute("t", reqs, &approvals).unwrap()
}

fn read(e: &Env, rel: &str) -> String {
    fs::read_to_string(e.sp(rel)).unwrap()
}

#[test]
fn a_change_that_builds_on_an_earlier_one_of_the_message_is_not_run() {
    let notebook = r#"{"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":5}"#;
    for (name, second) in [
        (
            "a",
            json!(["fs.edit", {"edits": [{"old": "one", "new": "two"}]}]),
        ),
        ("a", json!(["fs.replace", {"old": "one", "new": "two"}])),
        ("a", json!(["fs.write", {"content": "+", "append": true}])),
        (
            "a",
            json!(["fs.patch", {"patch": "--- a\n+++ a\n@@ -1 +1 @@\n-one\n+two\n"}]),
        ),
        (
            "n.ipynb",
            json!(["notebook.edit", {"edits": [{"op": "insert", "source": "x"}]}]),
        ),
    ] {
        let e = Env::new();
        let text = if name == "a" { "one\n" } else { notebook };
        fs::write(e.sp(name), text).unwrap();
        let tool = second[0].as_str().unwrap();
        let mut args = second[1].clone();
        let at = if tool == "fs.patch" { "root" } else { "path" };
        args[at] = json!(e.p(if at == "root" { "" } else { name }));
        let calls = [write("first", &e.p(name), text), req("then", tool, args)];
        let out = run_approving(&e, &calls, &["first", "then"]);
        assert_eq!(out[0].status, Status::Ok, "{tool}: {}", out[0].body);
        assert_eq!(out[1].status, Status::Blocked, "{tool}: {}", out[1].body);
        assert!(
            out[1].body.contains("An earlier call in this message"),
            "{tool}: {}",
            out[1].body
        );
        assert_eq!(read(&e, name), text, "{tool}");
    }
}

#[test]
fn a_call_offered_for_approval_needs_its_own_answer_even_when_it_became_allowed() {
    let e = Env::new();
    let calls = [write("a", &e.p("a"), "1"), write("b", &e.p("b"), "2")];
    e.plan("t", &calls);
    let out = e
        .node
        .execute("t", &calls, &[Approval::allow_for_task("a")])
        .unwrap();
    assert_eq!(out[0].status, Status::Ok, "{}", out[0].body);
    assert_eq!(out[1].status, Status::Denied, "{}", out[1].body);
    assert!(
        out[1].body.contains("offered for the user's approval"),
        "{}",
        out[1].body
    );
    assert!(!e.sp("b").exists());
}

#[test]
fn a_change_with_no_answer_or_with_a_rule_that_cannot_cover_it_is_not_run() {
    let e = Env::new();
    let call = [write("a", &e.p("a"), "1")];
    let out = e.node.execute("t", &call, &[]).unwrap();
    assert_eq!(out[0].status, Status::Denied, "{}", out[0].body);
    assert!(
        out[0].body.contains("needs the user's approval"),
        "{}",
        out[0].body
    );
    e.plan("t", &call);
    let rule = [Approval::by_rule("a", "auto", "r1", "a rule")];
    let out = e.node.execute("t", &call, &rule).unwrap();
    assert_ne!(out[0].status, Status::Ok, "{}", out[0].body);
    assert!(!e.sp("a").exists());
}

/// Hooks that write to a file when they are first asked.
struct Meddling(Mutex<Option<PathBuf>>);

impl CallHooks for Meddling {
    fn wants(&self, _: &str, _: &Request) -> bool {
        true
    }
    fn before(&self, _: &str, _: &Request, _: &CallPlace) -> BeforeAnswer {
        if let Some(file) = self.0.lock().unwrap().take() {
            fs::write(file, "written by the hook").unwrap();
        }
        BeforeAnswer::default()
    }
    fn halted(&self, _: &str, _: &Request) -> Option<String> {
        None
    }
    fn ran(&self, _: &str, _: &Request, _: &CallPlace) {}
}

#[test]
fn a_file_a_hook_changed_is_not_moved_even_when_no_preview_was_needed() {
    let e = Env::new();
    fs::write(e.sp("a"), "old").unwrap();
    let moved = |id: &str, from: &str, to: &str| {
        req(id, "fs.move", json!({"from": e.p(from), "to": e.p(to)}))
    };
    fs::write(e.sp("first"), "1").unwrap();
    let first = [moved("c", "first", "b")];
    e.plan("t", &first);
    let out = e
        .node
        .execute("t", &first, &[Approval::allow_for_task("c")])
        .unwrap();
    assert_eq!(out[0].status, Status::Ok, "{}", out[0].body);
    e.node
        .set_call_hooks(Arc::new(Meddling(Mutex::new(Some(e.sp("a"))))));
    // Remembered for the task, so it runs without a preview of its own.
    let out = e.node.execute("t", &[moved("d", "a", "c")], &[]).unwrap();
    assert_eq!(out[0].status, Status::Blocked, "{}", out[0].body);
    assert!(
        out[0]
            .body
            .starts_with("Something changed while the user's hooks ran."),
        "{}",
        out[0].body
    );
    assert!(!e.sp("c").exists());
}

#[test]
fn an_approval_for_the_task_that_cannot_be_kept_runs_nothing() {
    let e = Env::new();
    let Env {
        node,
        data,
        scope,
        opts,
        tmp,
        far_tmp: _far,
        ..
    } = e;
    drop(node);
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER no BEFORE INSERT ON remembered
             BEGIN SELECT RAISE(ABORT, 'the journal is full'); END;",
        )
        .unwrap();
    let (node, _) = Node::open_with(&data, opts).unwrap();
    let file = scope.join("a");
    let call = [write("a", &file.to_string_lossy(), "1")];
    node.plan("t", &call).unwrap();
    let out = node
        .execute("t", &call, &[Approval::allow_for_task("a")])
        .unwrap();
    assert_eq!(out[0].status, Status::Error, "{}", out[0].body);
    assert!(
        out[0].body.starts_with("Nothing was run:"),
        "{}",
        out[0].body
    );
    assert!(!file.exists());
    drop(node);
    drop(tmp);
}

#[test]
fn an_approval_of_a_preview_that_was_dropped_for_newer_ones_does_not_count() {
    let e = Env::new();
    let call = [write("first", &e.p("a"), "1")];
    e.plan("t", &call);
    for i in 0..1_001 {
        e.plan(
            &format!("other{i}"),
            &[req("s", "fs.stat", json!({"path": e.p("")}))],
        );
    }
    let out = e
        .node
        .execute("t", &call, &[Approval::allow_once("first")])
        .unwrap();
    assert_eq!(out[0].status, Status::Denied, "{}", out[0].body);
    assert!(out[0].body.contains("was not shown"), "{}", out[0].body);
    assert!(!e.sp("a").exists());
}

#[test]
fn the_chat_of_a_task_is_kept_for_a_thousand_tasks_only() {
    let e = Env::new();
    let label = |chat: &str| ChatLabel {
        chat: chat.into(),
        ..ChatLabel::default()
    };
    e.node.set_task_chat("t", label("c1")).unwrap();
    for i in 0..999 {
        e.node.set_task_chat(&format!("o{i}"), label("c2")).unwrap();
    }
    // A task already known does not push the others out.
    e.node.set_task_chat("t", label("c3")).unwrap();
    e.node.record_note("t", "chat.send", "first").unwrap();
    let chat = |i: usize| e.node.journal("t").unwrap()[i].chat.clone();
    assert_eq!(chat(0).map(|c| c.chat).as_deref(), Some("c3"));
    e.node.set_task_chat("new", label("c4")).unwrap();
    e.node.record_note("t", "chat.send", "second").unwrap();
    assert_eq!(chat(1), None);
}

#[test]
fn folders_granted_by_an_older_version_are_found_again_or_match_nothing() {
    let e = Env::new();
    let kept = e.tmp.path().join("kept");
    let gone = e.tmp.path().join("gone");
    for dir in [&kept, &gone] {
        fs::create_dir(dir).unwrap();
        e.node
            .add_scope(&dir.to_string_lossy(), Access::ReadWrite)
            .unwrap();
    }
    let Env {
        node,
        data,
        opts,
        tmp,
        far_tmp: _far,
        ..
    } = e;
    drop(node);
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch("UPDATE grants SET ident = NULL;")
        .unwrap();
    fs::remove_dir(&gone).unwrap();
    let (node, _) = Node::open_with(&data, opts).unwrap();
    // A new folder under the old name is not the granted one.
    fs::create_dir(&gone).unwrap();
    for (dir, allowed) in [(&kept, true), (&gone, false)] {
        let call = [req("l", "fs.list", json!({"path": dir.to_string_lossy()}))];
        let p = node.plan("t", &call).unwrap().remove(0);
        assert_eq!(p.verdict != Verdict::Blocked, allowed, "{}", p.reason);
    }
    drop(node);
    drop(tmp);
}

/// A name Windows keeps that is not valid Unicode.
#[cfg(windows)]
fn not_text(start: &str) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    let mut units: Vec<u16> = start.encode_utf16().collect();
    units.push(0xD800);
    std::ffi::OsString::from_wide(&units)
}

#[cfg(windows)]
#[test]
fn a_data_folder_or_a_folder_to_grant_whose_path_is_not_text_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let odd = tmp.path().join(not_text("d"));
    fs::create_dir(&odd).unwrap();
    let why = Node::open(&odd).map(|_| ()).unwrap_err().to_string();
    assert!(why.contains("not valid Unicode"), "{why}");
    let opts = galamay_node::NodeOptions {
        home: Some(odd),
        ..galamay_node::NodeOptions::default()
    };
    let (node, _) = Node::open_with(tmp.path().join("data"), opts).unwrap();
    let why = node
        .add_scope("~", Access::ReadWrite)
        .unwrap_err()
        .to_string();
    assert!(why.contains("not valid Unicode"), "{why}");
    assert!(node.scopes().unwrap().is_empty());
}

#[cfg(windows)]
#[test]
fn a_granted_folder_renamed_to_a_name_that_is_not_text_keeps_its_listing() {
    let e = Env::new();
    let inner = e.sp("inner");
    fs::create_dir(&inner).unwrap();
    let shown = inner.to_string_lossy().into_owned();
    e.node.add_scope(&shown, Access::Read).unwrap();
    let before = e.node.scopes().unwrap();
    fs::rename(&inner, e.scope.join(not_text("i"))).unwrap();
    // Asking to remove it finds the folder under its new name, which cannot
    // be written down: the old listing stays and nothing else is removed.
    let report = e.node.remove_scope_report(&shown);
    let after = e.node.scopes().unwrap();
    assert!(after.len() >= before.len() - 1, "{after:?} {report:?}");
    assert!(after.iter().any(|s| s.path.ends_with("scope")), "{after:?}");
}

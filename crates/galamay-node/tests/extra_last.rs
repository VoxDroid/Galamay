//! The journal row of a tool that the engine runs: the clipboard and the
//! screen.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{Approval, ExtraTools, Node, Outcome, Status, StepStatus};
use serde_json::json;

fn run_clipboard_read(e: &Env) -> (Outcome, bool) {
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            sqlite: false,
            clipboard: true,
            screen: true,
        })
        .unwrap();
    let r = req("c", "clipboard.read", json!({}));
    e.plan("t", std::slice::from_ref(&r));
    let (o, start) = e
        .node
        .execute_extra("t", &r, &[Approval::allow_once("c")])
        .unwrap();
    (o, start.is_some())
}

fn tainted(e: &Env) -> bool {
    e.node.tasks().unwrap().iter().any(|t| t.tainted)
}

#[test]
fn reading_the_clipboard_is_journaled_and_marks_the_task_as_having_read() {
    let e = Env::new();
    let (o, handed_over) = run_clipboard_read(&e);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(handed_over);
    assert!(tainted(&e));
}

/// A journal that refuses to mark the task.
fn env_that_refuses_the_mark() -> Env {
    let e = Env::new();
    // Only one program at a time has the journal open.
    let Env {
        node, data, opts, ..
    } = e;
    drop(node);
    let c = rusqlite::Connection::open(data.join("journal.db")).unwrap();
    c.execute_batch(
        "CREATE TRIGGER no_mark BEFORE UPDATE OF tainted ON tasks \
         BEGIN SELECT RAISE(ABORT, 'no mark'); END",
    )
    .unwrap();
    drop(c);
    let (node, _) = Node::open_with(&data, opts.clone()).unwrap();
    Env {
        node,
        data,
        opts,
        ..e
    }
}

#[test]
fn a_clipboard_read_that_cannot_be_recorded_is_not_run() {
    let e = env_that_refuses_the_mark();
    let (o, handed_over) = run_clipboard_read(&e);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("did not run it"), "{}", o.body);
    assert!(!handed_over);
}

#[test]
fn a_call_that_was_not_run_is_not_left_waiting_in_the_history() {
    let e = env_that_refuses_the_mark();
    run_clipboard_read(&e);
    let rows = e.node.journal("t").unwrap();
    assert!(
        rows.iter().all(|r| r.status != StepStatus::Pending),
        "{:?}",
        rows.iter().map(|r| r.status).collect::<Vec<_>>()
    );
}

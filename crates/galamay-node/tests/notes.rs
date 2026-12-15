//! A note in the journal: something recorded that changed nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::StepStatus;

#[test]
fn a_note_is_journaled_shown_and_never_undone() {
    let e = Env::new();
    let step = e
        .node
        .record_note("control", "control.say", "Sent by a control client")
        .unwrap();
    assert_eq!(step, 1);
    let second = e
        .node
        .record_note("control", "control.say", "Sent by a control client")
        .unwrap();
    assert_eq!(second, 2);
    let rows = e.node.journal("control").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].tool, "control.say");
    assert_eq!(rows[0].summary, "Sent by a control client");
    assert_eq!(rows[0].status, StepStatus::Done);
    assert!(rows[0].paths.is_empty());
    assert!(e.node.tasks().unwrap().iter().any(|t| t.id == "control"));
    // Undoing the task skips it: nothing is restored and nothing fails.
    let report = e.node.undo("control", None).unwrap();
    assert_eq!(report.restored, 0);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(
        e.node.journal("control").unwrap()[0].status,
        StepStatus::Done
    );
    // Undoing that one step by name does not fail it either.
    let report = e.node.undo("control", Some(1)).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    // A long text is cut; the row stays.
    e.node
        .record_note("control", "control.say", &"x".repeat(5000))
        .unwrap();
    let rows = e.node.journal("control").unwrap();
    assert!(rows[2].summary.chars().count() <= 500);
}

#[test]
fn a_note_survives_a_restart_as_done() {
    let e = Env::new();
    e.node
        .record_note("t1", "control.say", "Sent by a control client")
        .unwrap();
    let (data, opts) = (e.data.clone(), e.opts.clone());
    drop(e.node);
    let (node, report) = galamay_node::Node::open_with(&data, opts).unwrap();
    assert!(report.is_empty(), "{report:?}");
    let rows = node.journal("t1").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, StepStatus::Done);
}

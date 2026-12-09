//! Planning and journaling of `proc.run` (section 6, "Commands"). The node
//! never starts the program; the engine does, so these tests stop at the
//! journal.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{Approval, Kind, RunEnd, StepStatus, Verdict};
use serde_json::json;

fn cmd(e: &Env, args: serde_json::Value) -> galamay_node::Request {
    req(
        "r",
        "proc.run",
        json!({"program": "cmd", "args": args, "cwd": e.p("")}),
    )
}

#[test]
fn a_command_is_blocked_until_commands_are_on_and_galamay_is_not_elevated() {
    let e = Env::new();
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    assert!(p.reason.contains("Commands are off"), "{}", p.reason);

    e.node.set_commands(&e.p(""), true).unwrap();
    // The node does not know yet whether Galamay is elevated: refused.
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);

    e.node.set_elevated(false).unwrap();
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Run));
    assert!(!p.reversible);
    let c = p.command.as_ref().unwrap();
    assert!(
        c.program.to_ascii_lowercase().ends_with("cmd.exe"),
        "{}",
        c.program
    );
    assert!(c.line.contains("echo hi"), "{}", c.line);
    assert!(p.content.is_none());
    assert!(
        p.reason.starts_with("Commands are not limited"),
        "{}",
        p.reason
    );
}

#[test]
fn a_batch_file_argument_cmd_would_read_as_its_own_is_refused() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    std::fs::write(e.sp("t.cmd"), "@echo %1\r\n").unwrap();
    let ok = req(
        "r",
        "proc.run",
        json!({"program": "./t.cmd", "args": ["plain"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[ok]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.command.unwrap().line.contains("cmd.exe"));
    let bad = req(
        "r",
        "proc.run",
        json!({"program": "./t.cmd", "args": ["a&calc"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[bad]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

#[test]
fn a_command_is_journaled_and_undo_reports_it_cannot_be_undone() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "echo hi"]));
    e.plan("t", std::slice::from_ref(&r));
    let (outcome, start) = e
        .node
        .execute_run("t", &r, &[Approval::allow_once("r")])
        .unwrap();
    let start = start.expect("the engine is told to start it");
    let step = outcome.step.unwrap();
    assert_eq!(start.step, step);
    e.node
        .run_started("t", step, 4242, Some("log".into()), false)
        .unwrap();
    e.node
        .run_ended(
            "t",
            step,
            RunEnd {
                state: "exited with code 0".into(),
                exit_code: Some(0),
                ran_ms: 10,
                stopped_by: None,
                left_running: false,
            },
        )
        .unwrap();
    let journal = e.node.journal("t").unwrap();
    assert_eq!(journal[0].status, StepStatus::Done);
    let report = e.node.undo("t", None).unwrap();
    assert_eq!(report.restored, 0);
    assert_eq!(report.failed.len(), 1);
    assert!(
        report.failed[0]
            .reason
            .contains("A command cannot be undone")
    );
}

#[test]
fn a_command_that_never_started_is_failed_by_recovery() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "echo hi"]));
    e.plan("t", std::slice::from_ref(&r));
    let (_, start) = e
        .node
        .execute_run("t", &r, &[Approval::allow_once("r")])
        .unwrap();
    assert!(start.is_some());
    let (e, report) = e.reopen();
    assert!(!report.is_empty());
    let journal = e.node.journal("t").unwrap();
    assert_eq!(journal[0].status, StepStatus::Failed);
}

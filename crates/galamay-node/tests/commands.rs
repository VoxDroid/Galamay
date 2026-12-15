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
        p.reason.contains("Commands are not limited"),
        "{}",
        p.reason
    );
}

#[test]
fn a_command_is_classed_before_it_is_shown_and_the_class_is_journaled() {
    use galamay_protocol::wire::CommandClass;
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let cases = [
        (json!(["/c", "echo hi"]), CommandClass::Safe, "Safe: "),
        (json!(["/c", "mkdir x"]), CommandClass::Caution, "Caution: "),
        (
            json!(["/c", "dir & rd /s /q x"]),
            CommandClass::Dangerous,
            "Dangerous: ",
        ),
    ];
    for (args, class, start) in cases {
        let r = cmd(&e, args.clone());
        let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        let c = p.command.as_ref().unwrap();
        assert_eq!(c.class, Some(class), "{args}");
        assert!(c.class_why.as_deref().is_some_and(|w| !w.is_empty()));
        assert!(p.reason.starts_with(start), "{}", p.reason);
        assert!(p.reason.contains("Commands are not limited"));
        assert_eq!(
            p.reason
                .contains("asks in every approval mode except Bypass"),
            class == CommandClass::Dangerous
        );
        // The preview as the engine sends it stays within the wire limits.
        assert!(c.class_why.as_ref().unwrap().chars().count() <= 200);
    }
    let r = cmd(&e, json!(["/c", "dir & rd /s /q x"]));
    e.plan("u", std::slice::from_ref(&r));
    e.node
        .execute_run("u", &r, &[Approval::allow_once("r")])
        .unwrap();
    let journal = e.node.journal("u").unwrap();
    assert_eq!(journal[0].class.as_deref(), Some("dangerous"));
}

#[test]
fn a_plan_says_what_a_rule_of_the_allow_list_is_matched_on() {
    use galamay_node::allow::{CommandRule, RuleScope, offers};
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let rule = |program: &str, scope, args: &[&str]| CommandRule {
        id: "r1".into(),
        program: program.into(),
        scope,
        args: args.iter().map(|s| (*s).to_string()).collect(),
        added_at: 0,
    };
    // A program found through PATH by its bare name.
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    let f = p.run.as_ref().expect("a command plan has facts");
    assert!(f.by_name && !f.writable);
    assert_eq!(f.name, "cmd.exe");
    assert!(
        f.path.ends_with("/cmd.exe") && !f.path.contains('\\') && !f.path.starts_with("//?/"),
        "{}",
        f.path
    );
    assert_eq!(f.args, ["/c", "echo hi"]);
    assert!(rule("cmd", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    // Rules are stored in lower case; the store makes them so.
    assert!(!rule("CMD.EXE", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    assert!(rule("cmd.exe", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    assert!(!rule("cmd", RuleScope::Exact, &["/c", "echo no"]).matches(f));
    assert!(rule("cmd", RuleScope::Prefix, &["/c"]).matches(f));
    assert!(rule(&f.path, RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    // The class of the command is the class in the preview.
    assert_eq!(Some(f.class), p.command.as_ref().unwrap().class);
    // cmd runs code: nothing is offered for it.
    assert_eq!(offers(f), Default::default());

    // A program the AI wrote into the working folder: given by a path, so
    // no name rule matches; it lies inside a read and write grant, so no
    // path rule matches either, and nothing is offered.
    let planted = std::env::var_os("ComSpec").unwrap();
    std::fs::copy(&planted, e.sp("helper.exe")).unwrap();
    let r = req(
        "r",
        "proc.run",
        json!({"program": "./helper.exe", "args": ["/c", "echo hi"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[r]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let f = p.run.as_ref().unwrap();
    assert!(!f.by_name && f.writable, "{f:?}");
    assert!(!rule("helper", RuleScope::Any, &[]).matches(f));
    assert!(!rule("helper.exe", RuleScope::Any, &[]).matches(f));
    assert!(!rule(&f.path, RuleScope::Any, &[]).matches(f));
    assert_eq!(offers(f), Default::default());
    // By a bare name it is not found at all: Galamay never looks in the
    // working folder.
    let r = req(
        "r",
        "proc.run",
        json!({"program": "helper", "args": [], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[r]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

#[test]
fn the_node_refuses_a_rule_decision_for_a_dangerous_command() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "dir & rd /s /q x"]));
    e.plan("t", std::slice::from_ref(&r));
    let a = Approval::by_rule("r", "auto", "r1", "cmd");
    let (outcome, start) = e.node.execute_run("t", &r, &[a]).unwrap();
    assert!(start.is_none());
    assert_eq!(
        outcome.status,
        galamay_node::Status::Error,
        "{}",
        outcome.body
    );
    assert!(outcome.body.contains("no rule"), "{}", outcome.body);
    // A caution command is let through and journaled as by the rule.
    let r = cmd(&e, json!(["/c", "mkdir x"]));
    e.plan("u", std::slice::from_ref(&r));
    let a = Approval::by_rule("r", "auto", "r1", "cmd.exe with any arguments");
    let (_, start) = e.node.execute_run("u", &r, &[a]).unwrap();
    assert!(start.is_some());
    let j = e.node.journal("u").unwrap();
    assert_eq!(
        j[0].allowed_by,
        Some(galamay_node::AllowedBy::Rule {
            rule: "r1".into(),
            text: "cmd.exe with any arguments".into()
        })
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

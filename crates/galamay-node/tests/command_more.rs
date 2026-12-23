//! Commands that are refused before the user is asked, and what the
//! allow-list offers for one that is planned. Nothing here is run.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use galamay_node::{CallContext, Planned, Request, Verdict};
use serde_json::{Value, json};

fn commands_on() -> Env {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    e
}

fn run(e: &Env, program: &str, args: Value) -> Planned {
    let args = json!({"program": program, "args": args, "cwd": e.p("")});
    e.plan("t", &[req("c", "proc.run", args)]).remove(0)
}

fn refused(p: &Planned, words: &str) {
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains(words), "{}", p.reason);
}

#[test]
fn a_program_in_a_protected_folder_is_not_run() {
    let e = commands_on();
    let dir = e.outside.join(".ssh");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("tool.exe"), "").unwrap();
    let p = run(&e, &fwd(&dir.join("tool.exe")), json!([]));
    refused(&p, "protected");
}

#[test]
fn a_program_that_is_a_folder_or_is_not_there_is_named() {
    let e = commands_on();
    fs::create_dir(e.outside.join("dir.exe")).unwrap();
    refused(&run(&e, &e.o("dir.exe"), json!([])), "is not a file");
    refused(&run(&e, &e.o("none.exe"), json!([])), "does not exist");
}

#[test]
fn arguments_that_could_only_be_shown_as_a_wall_of_escapes_are_refused() {
    let e = commands_on();
    // Each of these is shown as eight characters.
    let p = run(&e, "cmd", json!(["/c", "\u{200B}".repeat(2_000)]));
    refused(&p, "shown escaped");
}

#[test]
fn text_too_long_to_show_is_not_typed_into_a_process() {
    let e = commands_on();
    for (pending, words) in [
        ("", "too many characters that must be shown escaped"),
        ("ab", "End that line first"),
    ] {
        let mut r: Request = req(
            "c",
            "proc.write",
            json!({"id": "p1", "text": "\u{200B}".repeat(2_000)}),
        );
        r.context = Some(CallContext::Input {
            instance: 1,
            program: PathBuf::from("C:/Windows/System32/cmd.exe"),
            args: Vec::new(),
            cwd: e.scope.clone(),
            pending: pending.into(),
        });
        refused(&e.plan("t", &[r]).remove(0), words);
    }
}

#[test]
fn a_program_the_ai_can_write_is_marked_for_the_allow_list() {
    let e = commands_on();
    fs::write(e.sp("lint.exe"), "").unwrap();
    let p = run(&e, &e.p("lint.exe"), json!([]));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let facts = p.run.unwrap();
    assert!(facts.writable && !facts.by_name, "{facts:?}");
    let offers = galamay_node::allow::offers(&facts);
    assert!(!offers.exact && !offers.any, "{offers:?}");
    let why =
        galamay_node::allow::draft_from(&facts, galamay_node::allow::RuleScope::Exact).unwrap_err();
    assert!(why.contains("could replace it"), "{why}");
    // A link to a program that runs code is judged the same way, whatever
    // its own name says.
    let mut through_link = facts.clone();
    through_link.writable = false;
    through_link.runs_code = true;
    let why = galamay_node::allow::draft_from(&through_link, galamay_node::allow::RuleScope::Exact)
        .unwrap_err();
    assert!(why.contains("runs code"), "{why}");
}

#[test]
fn what_is_typed_into_a_process_must_fit_the_preview_with_the_program_and_what_is_pending() {
    let e = commands_on();
    let long = format!("C:/{}/p.exe", "d".repeat(1_100));
    for (program, pending, words) in [
        (long.as_str(), String::new(), "path is too long to show"),
        (
            "C:/Windows/System32/cmd.exe",
            "a".repeat(8_100),
            "End that line first",
        ),
    ] {
        let mut r: Request = req(
            "c",
            "proc.write",
            json!({"id": "p1", "text": "b".repeat(200)}),
        );
        r.context = Some(CallContext::Input {
            instance: 1,
            program: PathBuf::from(program),
            args: Vec::new(),
            cwd: e.scope.clone(),
            pending,
        });
        refused(&e.plan("t", &[r]).remove(0), words);
    }
}

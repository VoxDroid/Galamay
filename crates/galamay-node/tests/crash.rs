//! Crash tests. Each test re-runs this test binary as a child process
//! (`crash_helper`, ignored in normal runs) that performs a batch or an undo
//! and aborts the process at a chosen checkpoint. The parent then reopens the
//! node and checks that recovery left the journal and the disk consistent and
//! that undo still restores the original tree.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{assert_no_temps, fwd, snapshot};
use galamay_node::{
    Access, Approval, Checkpoint, Node, NodeOptions, Request, Status, StepStatus, Verdict,
};
use serde_json::json;

const TASK: &str = "t";

fn scenario_calls(scenario: &str, scope: &str) -> Vec<Request> {
    let p = |r: &str| format!("{scope}/{r}");
    let r = |id: &str, tool: &str, args: serde_json::Value| Request::new(id, tool, args);
    match scenario {
        "write_new" => vec![r(
            "c1",
            "fs.write",
            json!({"path": p("new.txt"), "content": "hello"}),
        )],
        "overwrite" => vec![r(
            "c1",
            "fs.write",
            json!({"path": p("old.txt"), "content": "replaced", "overwrite": true}),
        )],
        "copy_big" => vec![r(
            "c1",
            "fs.copy",
            json!({"from": p("big.bin"), "to": p("big copy.bin")}),
        )],
        "move_file" => vec![r(
            "c1",
            "fs.move",
            json!({"from": p("a.txt"), "to": p("sub/a.txt")}),
        )],
        "move_big" => vec![r(
            "c1",
            "fs.move",
            json!({"from": p("big.bin"), "to": p("sub/big.bin")}),
        )],
        "move_dir" => vec![r(
            "c1",
            "fs.move",
            json!({"from": p("dir"), "to": p("sub/dir")}),
        )],
        "delete_dir" => vec![r("c1", "fs.delete", json!({"path": p("dir")}))],
        "delete_file" => vec![r("c1", "fs.delete", json!({"path": p("big.bin")}))],
        "mkdir" => vec![r("c1", "fs.mkdir", json!({"path": p("m1/m2/m3")}))],
        "batch" => vec![
            r("c1", "fs.mkdir", json!({"path": p("out")})),
            r(
                "c2",
                "fs.move",
                json!({"from": p("a.txt"), "to": p("out/a.txt")}),
            ),
            r(
                "c3",
                "fs.write",
                json!({"path": p("out/n.txt"), "content": "n"}),
            ),
            r(
                "c4",
                "fs.write",
                json!({"path": p("old.txt"), "content": "o2", "overwrite": true}),
            ),
            r("c5", "fs.delete", json!({"path": p("dir")})),
            r(
                "c6",
                "fs.copy",
                json!({"from": p("big.bin"), "to": p("out/big.bin")}),
            ),
        ],
        other => panic!("unknown scenario {other}"),
    }
}

fn run_all(node: &Node, calls: &[Request]) -> Vec<galamay_node::Outcome> {
    let plans = node.plan(TASK, calls).unwrap();
    let approvals: Vec<Approval> = plans
        .iter()
        .filter(|p| p.verdict == Verdict::NeedsApproval)
        .map(|p| Approval::allow_once(p.call_id.clone()))
        .collect();
    node.execute(TASK, calls, &approvals).unwrap()
}

/// The child side. Does nothing unless started by a crash test.
#[test]
#[ignore = "helper process for the crash tests; they start it themselves"]
fn crash_helper() {
    let Ok(data) = std::env::var("GALAMAY_CRASH_DATA") else {
        return;
    };
    let scope = std::env::var("GALAMAY_CRASH_SCOPE").unwrap();
    let scenario = std::env::var("GALAMAY_CRASH_SCENARIO").unwrap();
    let at = std::env::var("GALAMAY_CRASH_AT").unwrap();
    let nth: usize = std::env::var("GALAMAY_CRASH_NTH").unwrap().parse().unwrap();
    let force = std::env::var("GALAMAY_CRASH_FORCE_COPY").is_ok();
    let seen = Arc::new(AtomicUsize::new(0));
    let hook = move |c: Checkpoint| {
        let name = serde_json::to_value(c).unwrap();
        if name.as_str() == Some(at.as_str()) && seen.fetch_add(1, Ordering::SeqCst) + 1 == nth {
            std::process::abort();
        }
    };
    let opts = NodeOptions {
        home: None,
        force_copy_moves: force,
        checkpoint: Some(Arc::new(hook)),
    };
    let (node, _) = Node::open_with(&data, opts).unwrap();
    if scenario == "undo" {
        node.undo(TASK, None).unwrap();
    } else {
        run_all(&node, &scenario_calls(&scenario, &scope));
    }
    // Reaching here means the checkpoint was never hit; the parent sees a
    // normal exit and fails the test.
}

struct Place {
    _tmp: tempfile::TempDir,
    data: PathBuf,
    scope: PathBuf,
    scope_s: String,
}

fn fixture(root: &Path) {
    fs::create_dir_all(root.join("dir/inner")).unwrap();
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.txt"), "a").unwrap();
    fs::write(root.join("old.txt"), "old content").unwrap();
    fs::write(root.join("dir/x.txt"), "x").unwrap();
    fs::write(root.join("dir/inner/y.bin"), vec![5u8; 700_000]).unwrap();
    let big: Vec<u8> = (0..3 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    fs::write(root.join("big.bin"), big).unwrap();
}

fn place(force: bool) -> Place {
    let tmp = tempfile::Builder::new()
        .prefix("galamay-crash-")
        .tempdir()
        .unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let base = PathBuf::from(fwd(&base).trim_start_matches("//?/").to_string());
    let data = base.join("data");
    let scope = base.join("scope");
    fs::create_dir_all(&scope).unwrap();
    fixture(&scope);
    let (node, _) = Node::open_with(&data, opts(force)).unwrap();
    node.add_scope(&fwd(&scope), Access::ReadWrite).unwrap();
    drop(node);
    let scope_s = fwd(&scope);
    Place {
        _tmp: tmp,
        data,
        scope,
        scope_s,
    }
}

fn opts(force: bool) -> NodeOptions {
    NodeOptions {
        home: None,
        force_copy_moves: force,
        checkpoint: None,
    }
}

/// Runs the child and returns whether it aborted.
fn crash(pl: &Place, scenario: &str, at: &str, nth: usize, force: bool) -> bool {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "crash_helper",
        "--exact",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ])
    .env("GALAMAY_CRASH_DATA", &pl.data)
    .env("GALAMAY_CRASH_SCOPE", &pl.scope_s)
    .env("GALAMAY_CRASH_SCENARIO", scenario)
    .env("GALAMAY_CRASH_AT", at)
    .env("GALAMAY_CRASH_NTH", nth.to_string());
    if force {
        cmd.env("GALAMAY_CRASH_FORCE_COPY", "1");
    }
    let out = cmd.output().unwrap();
    let aborted = was_abort(&out.status);
    if !aborted && !out.status.success() {
        panic!(
            "the crash helper failed instead of aborting: {}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stdout)
        );
    }
    aborted
}

/// Whether the child ended through `std::process::abort` (not a panic).
fn was_abort(status: &std::process::ExitStatus) -> bool {
    #[cfg(windows)]
    {
        // abort() uses __fastfail: STATUS_STACK_BUFFER_OVERRUN.
        status.code() == Some(0xC000_0409_u32 as i32)
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal() == Some(6)
    }
}

/// What the scenario leaves behind when nothing crashes.
fn expected_after(scenario: &str, force: bool) -> common_snapshot::Snap {
    let pl = place(force);
    let (node, _) = Node::open_with(&pl.data, opts(force)).unwrap();
    let out = run_all(&node, &scenario_calls(scenario, &pl.scope_s));
    assert!(out.iter().all(|o| o.status == Status::Ok), "{out:?}");
    snapshot(&pl.scope)
}

mod common_snapshot {
    pub type Snap = std::collections::BTreeMap<String, Option<Vec<u8>>>;
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Expect {
    /// The disk is as before; the step failed.
    Before,
    /// The disk is as after; the step is done.
    After,
}

/// Crash a single-call scenario, recover, check, then undo.
fn check(scenario: &str, at: &str, nth: usize, force: bool, expect: Expect) {
    let pl = place(force);
    let before = snapshot(&pl.scope);
    assert!(
        crash(&pl, scenario, at, nth, force),
        "{scenario}: the child never reached checkpoint {at} #{nth}"
    );
    let (node, report) = Node::open_with(&pl.data, opts(force)).unwrap();
    assert_eq!(report.steps.len(), 1, "{scenario} at {at}: {report:?}");
    let step = &report.steps[0];
    let want = match expect {
        Expect::Before => StepStatus::Failed,
        Expect::After => StepStatus::Done,
    };
    assert_eq!(step.status, want, "{scenario} at {at}: {}", step.note);
    let now = snapshot(&pl.scope);
    match expect {
        Expect::Before => assert_eq!(now, before, "{scenario} at {at}"),
        Expect::After => assert_eq!(now, expected_after(scenario, force), "{scenario} at {at}"),
    }
    assert_no_temps(&pl.scope);
    for j in node.journal(TASK).unwrap() {
        assert!(
            matches!(j.status, StepStatus::Done | StepStatus::Failed),
            "{j:?}"
        );
    }
    let r = node.undo(TASK, None).unwrap();
    assert!(r.failed.is_empty(), "{scenario} at {at}: {r:?}");
    assert_eq!(snapshot(&pl.scope), before, "{scenario} at {at}: undo");
    assert!(snapshot(&pl.data.join("trash")).is_empty());
    // Recovery runs once: a second start finds nothing.
    drop(node);
    let (_node, again) = Node::open_with(&pl.data, opts(force)).unwrap();
    assert!(again.is_empty());
}

#[test]
fn crash_after_pending_row_leaves_nothing_changed() {
    for s in [
        "write_new",
        "overwrite",
        "copy_big",
        "move_file",
        "move_dir",
        "delete_dir",
        "delete_file",
        "mkdir",
    ] {
        check(s, "pending", 1, false, Expect::Before);
    }
}

#[test]
fn crash_after_change_before_done_is_recovered_as_done() {
    for s in [
        "write_new",
        "overwrite",
        "copy_big",
        "move_file",
        "move_dir",
        "delete_dir",
        "delete_file",
        "mkdir",
    ] {
        check(s, "applied", 1, false, Expect::After);
    }
}

#[test]
fn crash_mid_copy_leaves_nothing_changed() {
    check("copy_big", "copy_chunk", 3, false, Expect::Before);
    check("move_big", "copy_chunk", 3, true, Expect::Before);
    check("move_dir", "copy_chunk", 2, true, Expect::Before);
    check("delete_dir", "copy_chunk", 4, true, Expect::Before);
    check("delete_file", "copy_chunk", 5, true, Expect::Before);
}

#[test]
fn crash_after_cross_volume_copy_before_removing_the_source_finishes_the_move() {
    for s in [
        "move_big",
        "move_dir",
        "delete_dir",
        "delete_file",
        "move_file",
    ] {
        check(s, "copied", 1, true, Expect::After);
    }
}

#[test]
fn crash_at_every_step_of_a_batch_keeps_journal_and_disk_consistent() {
    for (at, nth) in [
        ("pending", 1),
        ("pending", 2),
        ("pending", 3),
        ("pending", 4),
        ("pending", 5),
        ("pending", 6),
        ("applied", 2),
        ("applied", 4),
        ("applied", 5),
        ("copy_chunk", 6),
    ] {
        let pl = place(false);
        let before = snapshot(&pl.scope);
        assert!(
            crash(&pl, "batch", at, nth, false),
            "{at} #{nth} never reached"
        );
        let (node, report) = Node::open_with(&pl.data, opts(false)).unwrap();
        assert_eq!(report.steps.len(), 1, "{at} #{nth}: {report:?}");
        assert_no_temps(&pl.scope);
        let journal = node.journal(TASK).unwrap();
        assert!(
            journal
                .iter()
                .all(|j| matches!(j.status, StepStatus::Done | StepStatus::Failed))
        );
        let done = journal
            .iter()
            .filter(|j| j.status == StepStatus::Done)
            .count();
        let expected_done = if at == "applied" { nth } else { nth - 1 };
        assert_eq!(done, expected_done, "{at} #{nth}: {journal:?}");
        let r = node.undo(TASK, None).unwrap();
        assert!(r.failed.is_empty(), "{at} #{nth}: {r:?}");
        assert_eq!(snapshot(&pl.scope), before, "{at} #{nth}");
    }
}

/// Executes a scenario normally, then crashes the child during undo.
fn check_undo_crash(scenario: &str, at: &str, nth: usize, force: bool) {
    let pl = place(force);
    let before = snapshot(&pl.scope);
    {
        let (node, _) = Node::open_with(&pl.data, opts(force)).unwrap();
        let out = run_all(&node, &scenario_calls(scenario, &pl.scope_s));
        assert!(out.iter().all(|o| o.status == Status::Ok), "{out:?}");
    }
    let after = snapshot(&pl.scope);
    assert!(
        crash(&pl, "undo", at, nth, force),
        "undo of {scenario}: never reached {at} #{nth}"
    );
    let (node, report) = Node::open_with(&pl.data, opts(force)).unwrap();
    assert_eq!(
        report.steps.len(),
        1,
        "undo of {scenario} at {at}: {report:?}"
    );
    let s = report.steps[0].status;
    assert!(matches!(s, StepStatus::Done | StepStatus::Undone), "{s:?}");
    let now = snapshot(&pl.scope);
    // (In a batch, newer steps were already undone before the crash.)
    if s == StepStatus::Done && scenario != "batch" {
        assert_eq!(now, after, "undo of {scenario} at {at}: recovered as done");
    }
    assert_no_temps(&pl.scope);
    let r = node.undo(TASK, None).unwrap();
    assert!(r.failed.is_empty(), "undo of {scenario} at {at}: {r:?}");
    assert_eq!(snapshot(&pl.scope), before, "undo of {scenario} at {at}");
}

#[test]
fn crash_during_undo_is_recovered_and_undo_can_finish() {
    for s in [
        "write_new",
        "overwrite",
        "copy_big",
        "move_file",
        "move_dir",
        "delete_dir",
        "mkdir",
    ] {
        check_undo_crash(s, "undo_pending", 1, false);
        check_undo_crash(s, "undo_applied", 1, false);
    }
    check_undo_crash("batch", "undo_pending", 3, false);
    check_undo_crash("batch", "undo_applied", 4, false);
}

#[test]
fn crash_during_a_cross_volume_undo_is_recovered() {
    for s in ["move_dir", "delete_dir", "move_big"] {
        check_undo_crash(s, "copy_chunk", 2, true);
        check_undo_crash(s, "copied", 1, true);
    }
}

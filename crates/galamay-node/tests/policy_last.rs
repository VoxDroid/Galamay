//! The rarer plans: what a call is told before the user is asked, and what
//! is checked of it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::ErrorKind;

use common::*;
use galamay_node::{Approval, Planned, StepStatus, Verdict, fault};
use serde_json::{Value, json};

fn plan1(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

fn blocked(e: &Env, tool: &str, args: Value, words: &str) {
    let p = plan1(e, tool, args);
    assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.summary);
    assert!(p.reason.contains(words), "{tool}: {}", p.reason);
}

#[test]
fn a_restart_and_a_single_edit_are_summed_up_as_what_they_are() {
    let e = Env::new();
    let p = plan1(&e, "proc.restart", json!({"id": "p3"}));
    assert_eq!(p.summary, "Restart process p3");

    fs::write(e.sp("a"), "one two\n").unwrap();
    let edit =
        |edits: Value| plan1(&e, "fs.edit", json!({"path": e.p("a"), "edits": edits})).summary;
    let one = edit(json!([{"old": "one", "new": "1"}]));
    let two = edit(json!([{"old": "one", "new": "1"}, {"old": "two", "new": "2"}]));
    assert!(one.contains("1 change"), "{one}");
    assert!(two.contains("2 changes"), "{two}");
}

#[test]
fn a_hidden_value_written_back_by_an_edit_is_refused() {
    let e = Env::new();
    fs::write(e.sp("a"), "key\n").unwrap();
    fs::write(e.sp("b"), "key\n").unwrap();
    let mask = "[masked by Galamay]";
    for (tool, args) in [
        (
            "fs.edit",
            json!({"path": e.p("a"), "edits": [{"old": "key", "new": mask}]}),
        ),
        (
            "fs.edit",
            json!({"files": [
                {"path": e.p("b"), "edits": [{"old": "key", "new": "lock"}]},
                {"path": e.p("a"), "edits": [{"old": "key", "new": mask}]},
            ]}),
        ),
        (
            "fs.edit",
            json!({"files": [
                {"path": e.p("b"), "edits": [{"old": "key", "new": "lock"}]},
                {"path": e.p("a"), "edits": [{"old": mask, "new": "key"}]},
            ]}),
        ),
    ] {
        blocked(&e, tool, args, "a value Galamay masked");
    }
}

#[test]
fn a_patch_may_name_a_file_below_the_home_folder() {
    let e = Env::new();
    fs::create_dir_all(&e.home).unwrap();
    e.node
        .add_scope(&e.home.to_string_lossy(), galamay_node::Access::ReadWrite)
        .unwrap();
    let patch = "--- /dev/null\n+++ ~/new.txt\n@@ -0,0 +1 @@\n+x\n";
    e.ok1("t", "fs.patch", json!({"patch": patch}));
    assert_eq!(fs::read_to_string(e.home.join("new.txt")).unwrap(), "x\n");
}

#[test]
fn a_long_plain_text_can_be_replaced_without_regard_to_case() {
    let e = Env::new();
    let old = "a long line of plain text. ".repeat(1_000);
    fs::write(e.sp("a"), old.to_uppercase()).unwrap();
    let p = plan1(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": old, "new": "short", "ignore_case": true}),
    );
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
}

#[test]
fn the_earlier_version_of_a_file_is_found_among_the_steps_that_were_made() {
    let e = Env::new();
    fs::write(e.sp("a"), "first").unwrap();
    let write = |content: &str| {
        req(
            "w",
            "fs.write",
            json!({"path": e.p("a"), "content": content, "overwrite": true}),
        )
    };
    assert_eq!(e.run("t", &[write("second")])[0].step, Some(1));
    // Other steps of the task saved no version of this file: a note, and a
    // command that did not start.
    e.node.record_note("t", "note", "between").unwrap();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    let run = req(
        "r",
        "proc.run",
        json!({"program": program, "args": [], "cwd": e.p("")}),
    );
    let step = e
        .node
        .execute_run_by_user("t", &run)
        .unwrap()
        .0
        .step
        .unwrap();
    e.node
        .run_not_started("t", step, "no such program")
        .unwrap();
    e.ok1("t", "fs.restore", json!({"path": e.p("a")}));
    assert_eq!(fs::read_to_string(e.sp("a")).unwrap(), "first");
    let done = e.node.journal("t").unwrap();
    assert_eq!(done.last().unwrap().status, StepStatus::Done, "{done:?}");
}

#[test]
fn a_new_case_for_a_name_that_hides_characters_is_refused() {
    let e = Env::new();
    // A file someone else made, with a character that turns text around.
    fs::write(e.sp("a\u{202e}b"), "x").unwrap();
    blocked(
        &e,
        "fs.move",
        json!({"from": e.p("a\u{202e}b"), "to": e.p("A\u{202e}B")}),
        "changes the direction of text",
    );
}

#[test]
fn a_file_is_not_renamed_to_its_own_short_name() {
    let e = Env::new();
    fs::write(e.sp("a long file name.txt"), "x").unwrap();
    // A drive that gives no short names has nothing to mistake.
    if !e.sp("ALONGF~1.TXT").is_file() {
        return;
    }
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("a long file name.txt"), "to": e.p("ALONGF~1.TXT")}),
    );
    assert!(o.body.contains("Nothing was changed"), "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a long file name.txt")).unwrap(),
        "x"
    );
}

#[test]
fn a_replace_says_which_files_it_was_too_large_to_look_at() {
    let e = Env::new();
    fs::write(e.sp("large.txt"), "x".repeat(10 * 1024 * 1024 + 1)).unwrap();
    blocked(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "x", "new": "y"}),
        "1 files were not looked at",
    );
}

/// A file too large to write back is left as it is, and the answer says that
/// one was passed over.
#[test]
fn a_replace_in_a_folder_passes_over_a_file_too_large_to_write() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    let big = format!("old{}", " ".repeat(10 * 1024 * 1024));
    fs::write(e.sp("d/big"), &big).unwrap();
    fs::write(e.sp("d/small"), "old").unwrap();
    let call = req(
        "r",
        "fs.replace",
        json!({"path": e.p("d"), "old": "old", "new": "new"}),
    );
    let planned = e.plan("t", std::slice::from_ref(&call)).remove(0);
    assert!(
        planned.summary.contains("1 files were not looked at"),
        "{}",
        planned.summary
    );
    e.node
        .execute("t", &[call], &[Approval::allow_once("r")])
        .unwrap();
    assert_eq!(fs::read_to_string(e.sp("d/small")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.sp("d/big")).unwrap(), big);
}

/// Refused before the user is asked: such a move can only fail.
#[test]
fn a_move_to_the_same_place_is_not_offered() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    fs::create_dir(e.sp("d")).unwrap();
    for name in ["a.txt", "d"] {
        let p = plan1(
            &e,
            "fs.move",
            json!({"from": e.p(name), "to": e.p(&format!("d/../{name}"))}),
        );
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
        assert!(p.reason.contains("already exists"), "{}", p.reason);
    }
}

#[test]
fn a_change_that_cannot_be_read_again_for_its_preview_is_not_shown_line_by_line() {
    let e = Env::new();
    fs::write(e.sp("a"), "one\n").unwrap();
    let under = fs::canonicalize(&e.scope).unwrap();
    let patch = format!("--- {0}\n+++ {0}\n@@ -1 +1 @@\n-one\n+two\n", e.p("a"));
    for (tool, args) in [
        (
            "fs.replace",
            json!({"path": e.p("a"), "old": "one", "new": "two"}),
        ),
        ("fs.patch", json!({ "patch": patch })),
    ] {
        // The read the preview is made from comes after those of the plan.
        let mut shown_without_lines = false;
        for passes in 0..4 {
            let at = fault::arm("policy.read", &under, passes, ErrorKind::PermissionDenied);
            let p = plan1(&e, tool, args.clone());
            if at.fired() > 0 && p.verdict == Verdict::NeedsApproval {
                assert!(
                    p.summary.contains("it is not shown line by line"),
                    "{tool}: {}",
                    p.summary
                );
                shown_without_lines = true;
            }
        }
        assert!(shown_without_lines, "{tool}");
        let p = plan1(&e, tool, args);
        assert!(
            !p.summary.contains("not shown line by line"),
            "{}",
            p.summary
        );
    }
    assert_eq!(fs::read_to_string(e.sp("a")).unwrap(), "one\n");
}

/// A socket is neither a file, a folder nor a link.
#[cfg(unix)]
#[test]
fn a_special_file_is_left_out_of_a_replacement() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/small"), "one").unwrap();
    let _listening = std::os::unix::net::UnixListener::bind(e.sp("d/s")).unwrap();
    let p = plan1(
        &e,
        "fs.replace",
        json!({"path": e.p("d"), "old": "one", "new": "two"}),
    );
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(
        p.summary.contains("1 files were not looked at"),
        "{}",
        p.summary
    );
}

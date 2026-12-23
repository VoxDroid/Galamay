//! What running a call does when the journal, the store of saved versions or
//! the disk fails in the middle: nothing changes that the journal does not
//! know of, no content leaves that was not recorded, and what could not be
//! finished is said.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{
    Checkpoint, ExtraTools, Node, NodeOptions, Outcome, RecoveryReport, Status, StepStatus, Verdict,
};
use serde_json::{Value, json};

/// Closes the node, which holds its journal for itself, runs `statement` on
/// the journal and opens the node again.
fn sql(e: Env, statement: &str) -> (Env, RecoveryReport) {
    let Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    } = e;
    drop(node);
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(statement)
        .unwrap();
    let (node, report) = Node::open_with(&data, opts.clone()).unwrap();
    let e = Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    };
    (e, report)
}

/// Every write of the journal that `when` names fails from now on.
fn refuse(e: Env, when: &str) -> Env {
    let trigger =
        format!("CREATE TRIGGER t_refuse {when} BEGIN SELECT RAISE(ABORT, 'no room'); END;");
    sql(e, &trigger).0
}

fn allow_again(e: Env) -> (Env, RecoveryReport) {
    sql(e, "DROP TRIGGER t_refuse;")
}

fn failed(o: &Outcome, words: &str) {
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains(words), "{}", o.body);
}

fn text(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

type Act = Box<dyn FnMut(Checkpoint) + Send>;
type Slot = Arc<Mutex<Option<Act>>>;

/// A node that calls what is in the returned slot at every checkpoint.
fn watched(force_copy_moves: bool) -> (Env, Slot) {
    let slot: Slot = Arc::default();
    let at = slot.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves,
        checkpoint: Some(Arc::new(move |c| {
            if let Some(act) = at.lock().unwrap().as_mut() {
                act(c);
            }
        })),
        ..NodeOptions::default()
    });
    (e, slot)
}

fn on(slot: &Slot, act: impl FnMut(Checkpoint) + Send + 'static) {
    *slot.lock().unwrap() = Some(Box::new(act));
}

/// Holds a file so that no other program can read, replace or remove it.
#[cfg(windows)]
fn hold(p: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(p)
        .unwrap()
}

// ---- the journal cannot be written ----------------------------------------

/// A scope with something for every change to act on.
fn furnished() -> Env {
    let e = git_env();
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    fs::write(e.sp("b.txt"), "two\n").unwrap();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/in.txt"), "in\n").unwrap();
    fs::write(
        e.sp("n.ipynb"),
        r#"{"cells":[{"cell_type":"code","metadata":{},"source":["x = 1"],"outputs":[],"execution_count":null}],"metadata":{},"nbformat":4,"nbformat_minor":5}"#,
    )
    .unwrap();
    e.ok1(
        "setup",
        "fs.zip",
        json!({"paths": [e.p("a.txt")], "to": e.p("old.zip")}),
    );
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("b.txt"), "content": "three\n", "overwrite": true}),
    );
    e
}

fn changes(e: &Env) -> Vec<(&'static str, Value)> {
    vec![
        ("fs.mkdir", json!({"path": e.p("new/deeper")})),
        ("fs.write", json!({"path": e.p("new.txt"), "content": "x"})),
        (
            "fs.write",
            json!({"path": e.p("a.txt"), "content": "x", "overwrite": true}),
        ),
        (
            "fs.edit",
            json!({"path": e.p("a.txt"), "edits": [{"old": "one", "new": "1"}]}),
        ),
        (
            "fs.replace",
            json!({"path": e.p("a.txt"), "old": "one", "new": "1"}),
        ),
        ("fs.copy", json!({"from": e.p("a.txt"), "to": e.p("c.txt")})),
        ("fs.move", json!({"from": e.p("a.txt"), "to": e.p("c.txt")})),
        ("fs.delete", json!({"path": e.p("a.txt")})),
        ("fs.delete", json!({"path": e.p("d")})),
        ("fs.restore", json!({"path": e.p("b.txt")})),
        (
            "fs.zip",
            json!({"paths": [e.p("a.txt")], "to": e.p("new.zip")}),
        ),
        (
            "fs.unzip",
            json!({"path": e.p("old.zip"), "to": e.p("out")}),
        ),
        ("notes.write", json!({"path": e.p(""), "content": "n"})),
        (
            "notebook.edit",
            json!({"path": e.p("n.ipynb"), "edits": [{"op": "replace", "cell": 0, "source": "y"}]}),
        ),
    ]
}

#[test]
fn a_change_the_journal_cannot_record_is_not_made() {
    let e = furnished();
    let calls = changes(&e);
    let before = snapshot(&e.scope);
    let notes = snapshot(&e.data.join("notes"));
    let trash = snapshot(&e.data.join("trash"));
    let e = refuse(e, "BEFORE INSERT ON journal");
    for (tool, args) in calls {
        let o = e.run1("t", tool, args);
        assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
        assert!(o.body.contains("journal"), "{tool}: {}", o.body);
        assert_eq!(o.step, None, "{tool}");
        assert_eq!(snapshot(&e.scope), before, "{tool}");
    }
    assert_eq!(snapshot(&e.data.join("notes")), notes);
    assert_eq!(snapshot(&e.data.join("trash")), trash);
}

#[test]
fn a_commit_or_a_worktree_the_journal_cannot_record_is_not_made() {
    let e = git_env();
    if !git_in(&e.scope, &["init", "-q"]) {
        skip("git is not installed");
        return;
    }
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    let e = refuse(e, "BEFORE INSERT ON journal");
    let o = e.run1(
        "t",
        "git.commit",
        json!({"paths": [e.p("a.txt")], "message": "m"}),
    );
    failed(&o, "journal");
    assert!(!git_in(&e.scope, &["rev-parse", "--verify", "HEAD"]));
    let o = e.run1(
        "t",
        "git.worktree_add",
        json!({"path": e.p(""), "name": "w"}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(!e.sp(".galamay/worktrees/w").exists());
}

/// A node with every content tool usable and something for each to show.
fn readable() -> Env {
    let e = git_env();
    fs::write(e.sp("a.txt"), "secretword\n").unwrap();
    fs::write(e.sp("a.rs"), "fn secretword() {}\n").unwrap();
    fs::write(
        e.sp("n.ipynb"),
        r#"{"cells":[{"cell_type":"code","metadata":{},"source":["secretword"],"outputs":[],"execution_count":null}],"metadata":{},"nbformat":4,"nbformat_minor":5}"#,
    )
    .unwrap();
    rusqlite::Connection::open(e.sp("a.db"))
        .unwrap()
        .execute_batch("CREATE TABLE t(secretword); INSERT INTO t VALUES('secretword');")
        .unwrap();
    e.ok1(
        "setup",
        "notes.write",
        json!({"path": e.p(""), "content": "secretword"}),
    );
    e
}

#[test]
fn no_content_leaves_when_its_reading_cannot_be_recorded() {
    let e = refuse(readable(), "BEFORE UPDATE ON tasks");
    let calls = [
        ("fs.read", json!({"path": e.p("a.txt")})),
        ("fs.read", json!({"path": e.p("a.txt"), "line": 1})),
        ("fs.read", json!({"path": e.p("a.txt"), "tail": 1})),
        ("fs.read", json!({"paths": [e.p("a.txt"), e.p("a.rs")]})),
        ("fs.attach", json!({"path": e.p("a.txt")})),
        ("fs.search", json!({"path": e.p(""), "text": "secretword"})),
        ("fs.outline", json!({"path": e.p("a.rs")})),
        (
            "fs.diff",
            json!({"path": e.p("a.txt"), "other": e.p("a.rs")}),
        ),
        ("notes.read", json!({"path": e.p("")})),
    ];
    for (tool, args) in calls {
        let o = e.run1("fresh", tool, args.clone());
        for shown in [
            "fn secretword",
            "| secretword",
            "\nsecretword",
            "-secretword",
            "\tsecretword",
        ] {
            assert!(!o.body.contains(shown), "{tool} {args}: {}", o.body);
        }
        assert!(o.body.contains("record"), "{tool} {args}: {}", o.body);
        assert!(e.node.take_files("c1").is_empty(), "{tool}");
    }
    // Hex shows bytes, not the word.
    let o = e.run1(
        "fresh",
        "fs.read",
        json!({"path": e.p("a.txt"), "hex": true}),
    );
    failed(&o, "was not returned");
    assert!(!o.body.contains("73 65 63"), "{}", o.body);
}

/// Allows fs.write for the task while nothing has been read, reads with
/// `tool`, and then plans one more write, which has to be asked about again.
fn a_write_asks_again_after(tool: &str, args: impl Fn(&Env) -> Value) {
    let e = readable();
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            sqlite: true,
            clipboard: true,
            screen: true,
        })
        .unwrap();
    let write =
        |id: &str, name: &str| req(id, "fs.write", json!({"path": e.p(name), "content": "x"}));
    let first = write("w1", "first.txt");
    e.node.plan("t", std::slice::from_ref(&first)).unwrap();
    let allow = [galamay_node::Approval::allow_for_task("w1")];
    let o = e.node.execute("t", &[first], &allow).unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    let before = e.plan("t", &[write("w2", "second.txt")]).remove(0);
    assert_eq!(before.verdict, Verdict::Allowed, "{}", before.reason);
    let o = e.ok1("t", tool, args(&e));
    assert!(o.body.contains("secretword"), "{}", o.body);
    let after = e.plan("t", &[write("w3", "third.txt")]).remove(0);
    assert!(after.tainted, "{tool} left the task unmarked");
    assert_eq!(after.verdict, Verdict::NeedsApproval, "{}", after.reason);
}

#[test]
fn after_a_notebook_was_read_every_change_asks_again() {
    a_write_asks_again_after("notebook.read", |e| json!({"path": e.p("n.ipynb")}));
}

#[test]
fn after_a_database_was_read_every_change_asks_again() {
    a_write_asks_again_after(
        "sqlite.query",
        |e| json!({"path": e.p("a.db"), "sql": "select * from t"}),
    );
}

#[test]
fn after_a_database_schema_was_read_every_change_asks_again() {
    a_write_asks_again_after("sqlite.schema", |e| json!({"path": e.p("a.db")}));
}

#[test]
fn git_shows_no_content_when_its_reading_cannot_be_recorded() {
    let e = git_env();
    if !git_in(&e.scope, &["init", "-q"]) {
        skip("git is not installed");
        return;
    }
    fs::write(e.sp("a.txt"), "secretword\n").unwrap();
    assert!(git_in(&e.scope, &["add", "a.txt"]));
    assert!(git_in(
        &e.scope,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t",
            "commit",
            "-q",
            "-m",
            "secretsubject"
        ]
    ));
    fs::write(e.sp("a.txt"), "secretword two\n").unwrap();
    let e = refuse(e, "BEFORE UPDATE ON tasks");
    for tool in ["git.diff", "git.log"] {
        let o = e.run1("fresh", tool, json!({"path": e.p("")}));
        failed(&o, "record");
        assert!(!o.body.contains("secretword"), "{tool}: {}", o.body);
        assert!(!o.body.contains("secretsubject"), "{tool}: {}", o.body);
    }
}

#[test]
fn a_command_or_a_server_call_the_journal_cannot_record_is_not_handed_over() {
    let mut e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    #[cfg(windows)]
    let run = req(
        "c1",
        "proc.run",
        json!({"program": "cmd", "args": ["/c", "ver"], "cwd": e.p("")}),
    );
    let call = req("c2", "mcp.x.go", json!({}));
    for when in ["BEFORE INSERT ON journal", "BEFORE UPDATE ON tasks"] {
        e = refuse(e, when);
        // The tests may run in a shell with administrator rights, where
        // Galamay runs no command at all.
        e.node.set_elevated(false).unwrap();
        e.node
            .set_external_tools(vec![galamay_node::ExternalTool {
                name: "mcp.x.go".into(),
                server: "x".into(),
                tool: "go".into(),
                signature: "go()".into(),
                description: String::new(),
                allow: false,
                server_allow: false,
                read_only: false,
                destructive: false,
            }])
            .unwrap();
        #[cfg(windows)]
        {
            let (o, start) = e.node.execute_run_by_user("t", &run).unwrap();
            // Which of the two writes failed decides the words.
            failed(&o, "journal");
            assert!(start.is_none(), "{when}");
        }
        e.node.plan("t", std::slice::from_ref(&call)).unwrap();
        let approve = [galamay_node::Approval::allow_once("c2")];
        let (o, start) = e.node.execute_external("t", &call, &approve).unwrap();
        failed(&o, "journal");
        assert!(start.is_none(), "{when}");
        e = allow_again(e).0;
    }
}

#[test]
fn a_change_that_cannot_be_marked_finished_is_settled_at_the_next_start() {
    let e = refuse(furnished(), "BEFORE UPDATE ON journal");
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "x", "overwrite": true}),
    );
    failed(&o, "The change was made, but Galamay could not mark it");
    let step = o.step.unwrap();
    assert_eq!(text(&e.sp("a.txt")), "x");
    let (e, report) = allow_again(e);
    assert!(!report.is_empty());
    let entry = e
        .node
        .journal("t")
        .unwrap()
        .into_iter()
        .find(|j| j.step == step)
        .unwrap();
    assert_eq!(entry.status, StepStatus::Done);
    e.node.undo("t", Some(step)).unwrap();
    assert_eq!(text(&e.sp("a.txt")), "one\n");
}

#[test]
fn a_copy_whose_progress_cannot_be_recorded_leaves_nothing_at_the_target() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one").unwrap();
    // Only the update that records the copy of a row still pending fails.
    let e = refuse(e, "BEFORE UPDATE ON journal WHEN NEW.status = 'pending'");
    let o = e.run1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.txt"), "to": e.p("b.txt")}),
    );
    failed(&o, "could not record the copy");
    assert!(!e.sp("b.txt").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn a_move_by_copy_whose_progress_cannot_be_recorded_leaves_the_original() {
    for stage in ["copying", "copied"] {
        for tool in ["fs.move", "fs.delete"] {
            let (mut e, _slot) = watched(true);
            fs::create_dir(e.sp("d")).unwrap();
            fs::write(e.sp("d/in.txt"), "in").unwrap();
            fs::write(e.sp("a.txt"), "one").unwrap();
            for (name, moved) in [("a.txt", "b.txt"), ("d", "e")] {
                let before = snapshot(&e.scope);
                e = refuse(
                    e,
                    &format!("BEFORE UPDATE ON journal WHEN NEW.progress LIKE '%\"{stage}\"%'"),
                );
                let args = if tool == "fs.move" {
                    json!({"from": e.p(name), "to": e.p(moved)})
                } else {
                    json!({"path": e.p(name)})
                };
                let o = e.run1("t", tool, args);
                failed(&o, "could not record progress");
                assert_eq!(snapshot(&e.scope), before, "{stage} {tool} {name}");
                let trash = snapshot(&e.data.join("trash"));
                assert!(
                    trash.values().all(Option::is_none),
                    "{stage} {tool} {name}: {trash:?}"
                );
                // The rows of the refused calls are closed here.
                e = allow_again(e).0;
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn a_read_only_file_moved_by_copy_stays_read_only() {
    let (e, _slot) = watched(true);
    fs::write(e.sp("a.txt"), "one").unwrap();
    let mut perms = fs::metadata(e.sp("a.txt")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(e.sp("a.txt"), perms).unwrap();
    let o = e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("a.txt"), "to": e.p("b.txt")}),
    );
    assert!(o.body.starts_with("Moved "), "{}", o.body);
    let mut perms = fs::metadata(e.sp("b.txt")).unwrap().permissions();
    assert!(perms.readonly());
    assert!(!e.sp("a.txt").exists());
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(e.sp("b.txt"), perms).unwrap();
}

#[test]
fn a_file_changed_after_it_was_copied_keeps_its_new_content() {
    let (e, slot) = watched(true);
    fs::write(e.sp("a.txt"), "one").unwrap();
    let from = e.sp("a.txt");
    on(&slot, move |c| {
        if c == Checkpoint::Copied {
            fs::write(&from, "written meanwhile").unwrap();
        }
    });
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("a.txt"), "to": e.p("b.txt")}),
    );
    failed(&o, "everything was put back as it was");
    assert_eq!(text(&e.sp("a.txt")), "written meanwhile");
    assert!(!e.sp("b.txt").exists());
}

// ---- saved versions -------------------------------------------------------

fn blob_of(e: &Env, content: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let h: String = Sha256::digest(content.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    e.data.join("blobs").join(&h[..2]).join(&h)
}

fn overwrite(e: &Env, content: &str) -> Outcome {
    e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": content, "overwrite": true}),
    )
}

#[test]
fn a_file_whose_old_content_cannot_be_saved_is_not_replaced() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one").unwrap();
    fs::remove_dir_all(e.data.join("blobs")).unwrap();
    fs::write(e.data.join("blobs"), "not a folder").unwrap();
    failed(&overwrite(&e, "two"), "Could not save the current content");
    assert_eq!(text(&e.sp("a.txt")), "one");
    assert!(e.node.journal("t").map_or(true, |j| j.is_empty()));
}

#[test]
fn a_damaged_saved_version_is_written_again_and_undo_gives_the_right_content() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one").unwrap();
    assert_eq!(overwrite(&e, "two").status, Status::Ok);
    let blob = blob_of(&e, "one");
    assert_eq!(text(&blob), "one");
    // The same content saved again is kept once.
    assert_eq!(overwrite(&e, "one").status, Status::Ok);
    assert_eq!(overwrite(&e, "three").status, Status::Ok);
    assert_eq!(text(&blob), "one");
    assert_eq!(overwrite(&e, "one").status, Status::Ok);
    // Damaged and read-only.
    fs::write(&blob, "rot").unwrap();
    let mut perms = fs::metadata(&blob).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&blob, perms).unwrap();
    let o = overwrite(&e, "four");
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(text(&blob), "one");
    e.node.undo("t", o.step).unwrap();
    assert_eq!(text(&e.sp("a.txt")), "one");
}

// ---- several files replaced in one call -----------------------------------

fn two_files() -> (Env, Slot, Value) {
    let (e, slot) = watched(false);
    fs::write(e.sp("a.txt"), "old a").unwrap();
    fs::write(e.sp("b.txt"), "old b").unwrap();
    let args = json!({"path": e.p(""), "old": "old", "new": "new"});
    (e, slot, args)
}

#[test]
fn several_files_are_replaced_in_one_step_and_one_undo_restores_them() {
    let (e, _slot, args) = two_files();
    let o = e.ok1("t", "fs.replace", args);
    assert!(o.body.contains("2 files (10 bytes in all)"), "{}", o.body);
    assert_eq!(text(&e.sp("a.txt")), "new a");
    assert_eq!(text(&e.sp("b.txt")), "new b");
    let report = e.node.undo("t", o.step).unwrap();
    assert_eq!(report.restored, 2);
    assert_eq!(text(&e.sp("a.txt")), "old a");
    assert_eq!(text(&e.sp("b.txt")), "old b");
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_replaced_puts_back_the_ones_before_it() {
    let (e, slot, args) = two_files();
    let held = Arc::new(Mutex::new(Vec::new()));
    let (second, keep, mut rows) = (e.sp("b.txt"), held.clone(), 0);
    on(&slot, move |c| {
        if c == Checkpoint::Pending {
            rows += 1;
            if rows == 2 {
                keep.lock().unwrap().push(hold(&second));
            }
        }
    });
    let o = e.run1("t", "fs.replace", args);
    failed(&o, "The 1 files changed before it were put back");
    held.lock().unwrap().clear();
    assert_eq!(text(&e.sp("a.txt")), "old a");
    assert_eq!(text(&e.sp("b.txt")), "old b");
}

#[cfg(windows)]
#[test]
fn files_that_cannot_be_put_back_are_said_and_the_step_can_be_undone_later() {
    let (e, slot, args) = two_files();
    let held = Arc::new(Mutex::new(Vec::new()));
    let (first, second, keep, mut rows) = (e.sp("a.txt"), e.sp("b.txt"), held.clone(), 0);
    on(&slot, move |c| {
        if c == Checkpoint::Pending {
            rows += 1;
            if rows == 2 {
                keep.lock().unwrap().push(hold(&second));
                keep.lock().unwrap().push(hold(&first));
            }
        }
    });
    let o = e.run1("t", "fs.replace", args);
    failed(&o, "could not all be put back");
    let step = o.step.unwrap();
    assert!(o.body.contains(&format!("Undo step {step}")), "{}", o.body);
    held.lock().unwrap().clear();
    *slot.lock().unwrap() = None;
    assert_eq!(text(&e.sp("a.txt")), "new a");
    e.node.undo("t", Some(step)).unwrap();
    assert_eq!(text(&e.sp("a.txt")), "old a");
    assert_eq!(text(&e.sp("b.txt")), "old b");
}

#[cfg(windows)]
#[test]
fn a_patch_whose_files_cannot_be_put_back_says_so() {
    let patch = |name: &str| format!("--- a/{name}\n+++ b/{name}\n@@ -1 +1 @@\n-old\n+new\n");
    for failing_row in [1, 2] {
        let (e, slot) = watched(false);
        fs::write(e.sp("a.txt"), "old\n").unwrap();
        fs::write(e.sp("b.txt"), "old\n").unwrap();
        let held = Arc::new(Mutex::new(Vec::new()));
        let (first, second, keep, mut rows) = (e.sp("a.txt"), e.sp("b.txt"), held.clone(), 0);
        on(&slot, move |c| {
            if c == Checkpoint::Pending {
                rows += 1;
                if rows == failing_row {
                    if failing_row == 2 {
                        keep.lock().unwrap().push(hold(&second));
                    }
                    keep.lock().unwrap().push(hold(&first));
                }
            }
        });
        let both = patch("a.txt") + &patch("b.txt");
        let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": both}));
        assert_eq!(o.status, Status::Error, "{}", o.body);
        held.lock().unwrap().clear();
        *slot.lock().unwrap() = None;
        if failing_row == 1 {
            assert!(!o.body.contains("put back"), "{}", o.body);
            assert_eq!(text(&e.sp("a.txt")), "old\n");
        } else {
            assert!(o.body.contains("could not all be put back"), "{}", o.body);
            assert_eq!(text(&e.sp("a.txt")), "new\n");
            e.node.undo("t", o.step).unwrap();
            assert_eq!(text(&e.sp("a.txt")), "old\n");
        }
        assert_eq!(text(&e.sp("b.txt")), "old\n");
    }
}

// ---- names and folders the system refuses ---------------------------------

#[test]
fn a_name_longer_than_the_system_allows_changes_nothing() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one").unwrap();
    let long = "n".repeat(300);
    let before = snapshot(&e.scope);
    for (tool, args) in [
        ("fs.write", json!({"path": e.p(&long), "content": "x"})),
        ("fs.copy", json!({"from": e.p("a.txt"), "to": e.p(&long)})),
        ("fs.move", json!({"from": e.p("a.txt"), "to": e.p(&long)})),
        ("fs.mkdir", json!({"path": e.p(&format!("made/{long}"))})),
    ] {
        let o = e.run1("t", tool, args);
        assert_ne!(o.status, Status::Ok, "{tool}: {}", o.body);
        assert_eq!(snapshot(&e.scope), before, "{tool}: {}", o.body);
    }
    let o = e.run1("t", "fs.stat", json!({"path": e.p(&long)}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
}

#[cfg(windows)]
#[test]
fn folders_made_before_a_failure_that_cannot_be_taken_back_can_be_undone() {
    let e = Env::new();
    fs::create_dir(e.sp("p")).unwrap();
    let acl = |args: &[&str]| {
        std::process::Command::new("icacls")
            .arg(e.sp("p"))
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    // New folders under p cannot be removed again.
    if !acl(&["/deny", "*S-1-1-0:(OI)(CI)(IO)(D)"]) || !acl(&["/deny", "*S-1-1-0:(DC)"]) {
        acl(&["/remove:d", "*S-1-1-0"]);
        skip("icacls could not set the rule");
        return;
    }
    let long = "n".repeat(300);
    let o = e.run1(
        "t",
        "fs.mkdir",
        json!({"path": e.p(&format!("p/q/{long}"))}),
    );
    let made = e.sp("p/q").is_dir();
    // Put the rights back before anything can fail.
    acl(&["/remove:d", "*S-1-1-0"]);
    acl(&["/reset", "/T"]);
    failed(&o, "Some folders were created; undo removes them.");
    assert!(made);
    e.node.undo("t", o.step).unwrap();
    assert!(!e.sp("p/q").exists());
}

// ---- reading ---------------------------------------------------------------

#[cfg(windows)]
#[test]
fn a_listing_shows_a_junction_as_a_link_and_a_folder_without_a_size() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    junction(&e.sp("j"), &e.outside);
    let o = e.ok1("t", "fs.list", json!({"path": e.p("")}));
    assert!(o.body.contains("\nfolder\t-\t"), "{}", o.body);
    assert!(o.body.contains("\nlink\t-\t"), "{}", o.body);
    let o = e.ok1("t", "fs.stat", json!({"path": e.p("d")}));
    assert!(o.body.contains("type: folder\nsize: -"), "{}", o.body);
}

#[test]
fn a_long_listing_gives_every_name_once_over_its_pages() {
    let e = Env::new();
    for i in 0..400 {
        fs::write(e.sp(&format!("file-{i:04}.txt")), "").unwrap();
    }
    let mut seen = Vec::new();
    let mut offset = 0u64;
    for _ in 0..40 {
        let o = e.ok1("t", "fs.list", json!({"path": e.p(""), "offset": offset}));
        seen.extend(
            o.body
                .lines()
                .filter_map(|l| l.rsplit('\t').next())
                .filter(|n| n.starts_with("file-"))
                .map(str::to_string),
        );
        let Some((_, rest)) = o.body.rsplit_once("\"offset\": ") else {
            break;
        };
        offset = rest.split(' ').next().unwrap().parse().unwrap();
    }
    let wanted: Vec<String> = (0..400).map(|i| format!("file-{i:04}.txt")).collect();
    assert_eq!(seen, wanted);
    fs::create_dir(e.sp("empty")).unwrap();
    let o = e.run1("t", "fs.list", json!({"path": e.p("empty"), "offset": 3}));
    failed(&o, "Offset 3 is past the end");
    assert!(o.body.contains("is empty"), "{}", o.body);
}

#[test]
fn a_read_that_cannot_give_text_says_why() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("a.txt"), "ab\u{e9}cd").unwrap();
    fs::write(e.sp("empty.bin"), "").unwrap();
    fs::write(e.sp("latin.txt"), b"caf\xe9\n").unwrap();
    fs::File::create(e.sp("huge.log"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let cases = [
        (json!({"path": e.p("d")}), "is a folder"),
        (json!({"path": e.p("d"), "line": 1}), "is a folder"),
        (json!({"path": e.p("d"), "tail": 1}), "is a folder"),
        (
            json!({"path": e.p("d"), "hex": true}),
            "is not a regular file",
        ),
        (
            json!({"path": e.p("a.txt"), "offset": 99}),
            "Offsets go from 0 to 6",
        ),
        (
            json!({"path": e.p("a.txt"), "offset": 99, "hex": true}),
            "past the end",
        ),
        (
            json!({"path": e.p("a.txt"), "offset": 3}),
            "nearest offset where a character starts is 2",
        ),
        (
            json!({"path": e.p("a.txt"), "offset": 2, "max_bytes": 1}),
            "takes 2 bytes",
        ),
        (json!({"path": e.p("huge.log"), "line": 1}), "by bytes"),
        (json!({"path": e.p("huge.log"), "tail": 1}), "by bytes"),
    ];
    for (args, words) in cases {
        let o = e.run1("t", "fs.read", args.clone());
        assert_ne!(o.status, Status::Ok, "{args}: {}", o.body);
        assert!(o.body.contains(words), "{args}: {}", o.body);
    }
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": e.p("empty.bin"), "hex": true}),
    );
    assert!(o.body.contains("has 0 bytes"), "{}", o.body);
    let o = e.ok1("t", "fs.count", json!({"path": e.p("latin.txt")}));
    assert!(o.body.contains("It is not UTF-8 text"), "{}", o.body);
}

#[cfg(windows)]
#[test]
fn a_count_names_the_links_it_did_not_follow() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.outside.join("secret.txt"), "x").unwrap();
    junction(&e.sp("d/j"), &e.outside);
    let o = e.ok1("t", "fs.count", json!({"path": e.p("d")}));
    assert!(o.body.contains("0 files"), "{}", o.body);
    assert!(o.body.contains("1 links (not followed)"), "{}", o.body);
}

#[test]
fn a_notebook_that_is_no_notebook_says_why() {
    let e = Env::new();
    fs::create_dir(e.sp("d.ipynb")).unwrap();
    fs::write(e.sp("latin.ipynb"), b"\xff\xfe").unwrap();
    fs::File::create(e.sp("big.ipynb"))
        .unwrap()
        .set_len(10 * 1024 * 1024 + 1)
        .unwrap();
    for (name, words) in [
        ("d.ipynb", "is not a file"),
        ("latin.ipynb", "not a UTF-8 text file"),
        ("big.ipynb", "is larger than"),
    ] {
        let o = e.run1("t", "notebook.read", json!({"path": e.p(name)}));
        assert_ne!(o.status, Status::Ok, "{name}: {}", o.body);
        assert!(o.body.contains(words), "{name}: {}", o.body);
    }
}

#[test]
fn notes_that_cannot_be_read_are_an_error_and_long_ones_are_cut() {
    let e = Env::new();
    e.ok1(
        "t",
        "notes.write",
        json!({"path": e.p(""), "content": "short"}),
    );
    let file = fs::read_dir(e.data.join("notes"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&file, "q".repeat(20_000)).unwrap();
    let o = e.ok1("t", "notes.read", json!({"path": e.p("")}));
    let (_, notes) = o.body.split_once(":\n").unwrap();
    assert_eq!(notes, "q".repeat(6_000));
    fs::write(&file, " \n").unwrap();
    let o = e.ok1("t", "notes.read", json!({"path": e.p("")}));
    assert!(o.body.starts_with("No notes are kept"), "{}", o.body);
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let o = e.run1("t", "notes.read", json!({"path": e.p("")}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("notes"), "{}", o.body);
}

#[test]
fn a_search_stops_at_its_limit_of_bytes_and_says_so() {
    let e = Env::new();
    for i in 0..65 {
        fs::File::create(e.sp(&format!("zeros-{i:02}.txt")))
            .unwrap()
            .set_len(4 * 1024 * 1024)
            .unwrap();
    }
    fs::write(e.sp("zz-last.txt"), "needle\n").unwrap();
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(o.body.contains("The search stopped after"), "{}", o.body);
    assert!(o.body.contains("some matches may be missing"), "{}", o.body);
    assert!(!o.body.contains("zz-last.txt:"), "{}", o.body);
}

#[test]
fn an_attached_file_is_typed_by_what_is_in_it() {
    let e = Env::new();
    let mut long_text = "a".repeat(8191);
    long_text.push('\u{e9}');
    let files: [(&str, &[u8], &str, Option<&str>); 6] = [
        ("a.zip", b"PK\x03\x04rest", "application/zip", None),
        ("a.pdf", b"%PDF-1.4\n", "application/pdf", None),
        (
            "a.bin",
            b"\0\x01\x02",
            "application/octet-stream",
            Some("bin"),
        ),
        ("long.MD", long_text.as_bytes(), "text/plain", Some("md")),
        ("a.c++", b"int x;", "text/plain", None),
        ("noext", b"words", "text/plain", None),
    ];
    for (name, content, mime, ext) in files {
        fs::write(e.sp(name), content).unwrap();
        e.ok1("t", "fs.attach", json!({"path": e.p(name)}));
        let out = e.node.take_files("c1");
        assert_eq!(out.len(), 1, "{name}");
        assert_eq!(out[0].mime, mime, "{name}");
        assert_eq!(out[0].ext.as_deref(), ext, "{name}");
        assert_eq!(out[0].bytes, content, "{name}");
    }
}

#[test]
fn what_cannot_be_attached_is_said_and_nothing_is_handed_over() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("empty"), "").unwrap();
    fs::write(e.sp("broken.png"), b"\x89PNG\r\n\x1a\nxx").unwrap();
    fs::File::create(e.sp("huge"))
        .unwrap()
        .set_len(10 * 1024 * 1024 + 1)
        .unwrap();
    for (name, words) in [
        ("d", "attaches one file"),
        ("empty", "nothing to attach"),
        ("broken.png", "starts like"),
        ("huge", "At most"),
    ] {
        let o = e.run1("t", "fs.attach", json!({"path": e.p(name)}));
        assert_ne!(o.status, Status::Ok, "{name}: {}", o.body);
        assert!(o.body.contains(words), "{name}: {}", o.body);
        assert!(e.node.take_files("c1").is_empty(), "{name}");
    }
}

// ---- PDF -------------------------------------------------------------------

const PLAIN: &str = "<< /Type /Font /Subtype /Type1 /Encoding /WinAnsiEncoding >>";
/// A font of two-byte codes with no map to characters.
const NO_MAP: &str = "<< /Type /Font /Subtype /Type0 /Encoding /Identity-H >>";

/// A PDF whose pages have the given content streams; `F1` is a plain font and
/// `F2` one that cannot be turned into letters.
fn pdf(contents: &[String]) -> Vec<u8> {
    let n = contents.len();
    let mut out = b"%PDF-1.4\n".to_vec();
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 5 + i * 2)).collect();
    out.extend_from_slice(
        format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> >>\nendobj\n").as_bytes(),
    );
    out.extend_from_slice(format!("3 0 obj\n{PLAIN}\nendobj\n").as_bytes());
    out.extend_from_slice(format!("4 0 obj\n{NO_MAP}\nendobj\n").as_bytes());
    for (i, content) in contents.iter().enumerate() {
        let page = 5 + i * 2;
        out.extend_from_slice(
            format!(
                "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>\nendobj\n{} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
                page + 1,
                page + 1,
                content.len()
            )
            .as_bytes(),
        );
    }
    out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    out
}

fn words(text: &str) -> String {
    format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET")
}

const PICTURE: &str = "q 10 0 0 10 0 0 cm Q";
const UNMAPPED: &str = "BT /F2 12 Tf 72 700 Td <00410042> Tj ET";

fn read_pdf(e: &Env, args: Value) -> Outcome {
    let mut a = json!({"path": e.p("a.pdf")});
    for (k, v) in args.as_object().unwrap() {
        a[k] = v.clone();
    }
    e.run1("t", "fs.read", a)
}

#[test]
fn a_pdf_is_read_in_parts_that_never_split_a_character() {
    let e = Env::new();
    // The text is "--- page 1 ---\n", 15 bytes, then the letter in two bytes.
    fs::write(e.sp("a.pdf"), pdf(&[words("\\351tude")])).unwrap();
    let o = read_pdf(&e, json!({"max_bytes": 16}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("This is bytes 0 to 15"), "{}", o.body);
    assert!(o.body.contains("\"offset\": 15"), "{}", o.body);
    let o = read_pdf(&e, json!({"offset": 16}));
    failed(&o, "nearest offset where a character starts is 15");
    let o = read_pdf(&e, json!({"offset": 15, "max_bytes": 1}));
    failed(&o, "takes more bytes than max_bytes (1)");
    let o = read_pdf(&e, json!({"offset": 100}));
    failed(&o, "past the end of the text");
    let o = read_pdf(&e, json!({"offset": 15}));
    assert!(o.body.contains("\u{e9}tude"), "{}", o.body);
    assert!(o.body.contains("the end of the text"), "{}", o.body);
}

#[test]
fn a_pdf_with_letters_that_cannot_be_read_says_so() {
    let e = Env::new();
    fs::write(e.sp("a.pdf"), pdf(&[UNMAPPED.to_string()])).unwrap();
    let o = read_pdf(&e, json!({}));
    assert!(o.body.contains("probably a scan"), "{}", o.body);
    assert!(o.body.contains("no character map"), "{}", o.body);
    fs::write(e.sp("a.pdf"), pdf(&[UNMAPPED.to_string(), words("plain")])).unwrap();
    let o = read_pdf(&e, json!({}));
    assert!(o.body.contains("plain"), "{}", o.body);
    assert!(o.body.contains("is left out"), "{}", o.body);
}

#[test]
fn a_pdf_stops_at_its_limit_of_text_and_says_so() {
    let e = Env::new();
    let page = words(&"a".repeat(1_000_000));
    fs::write(e.sp("a.pdf"), pdf(&vec![page; 6])).unwrap();
    let o = read_pdf(&e, json!({"offset": 4_100_000, "max_bytes": 100}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("at most 4 MiB of text"), "{}", o.body);
}

#[test]
fn the_offset_a_pdf_read_names_can_be_read_when_the_text_is_longer_than_the_file() {
    let e = Env::new();
    // Forty pages that share one content stream: a small file, much text.
    let n = 40;
    let content = words(&"a".repeat(500));
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 5 + i)).collect();
    let mut out = b"%PDF-1.4\n".to_vec();
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    out.extend_from_slice(
        format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} /Resources << /Font << /F1 3 0 R >> >> >>\nendobj\n3 0 obj\n{PLAIN}\nendobj\n").as_bytes(),
    );
    out.extend_from_slice(
        format!(
            "4 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
            content.len()
        )
        .as_bytes(),
    );
    for i in 0..n {
        out.extend_from_slice(
            format!(
                "{} 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n",
                5 + i
            )
            .as_bytes(),
        );
    }
    out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    let size = out.len() as u64;
    fs::write(e.sp("a.pdf"), out).unwrap();
    let mut offset = 0u64;
    for _ in 0..20 {
        let o = read_pdf(&e, json!({ "offset": offset }));
        assert_eq!(o.status, Status::Ok, "file of {size} bytes: {}", o.body);
        let head = o.body.lines().next().unwrap();
        let Some((_, rest)) = head.split_once("\"offset\": ") else {
            return;
        };
        offset = rest.trim_end_matches('.').parse().unwrap();
    }
    panic!("the end was never reached");
}

#[test]
fn a_file_too_large_to_be_read_as_a_pdf_is_refused() {
    let e = Env::new();
    let mut f = fs::File::create(e.sp("a.pdf")).unwrap();
    std::io::Write::write_all(&mut f, b"%PDF-1.4\n").unwrap();
    f.set_len(32 * 1024 * 1024 + 1).unwrap();
    drop(f);
    failed(&read_pdf(&e, json!({})), "PDFs of at most");
}

#[test]
fn a_long_scan_is_said_to_be_a_scan_and_text_after_it_is_reached() {
    let e = Env::new();
    let mut pages = vec![PICTURE.to_string(); 300];
    fs::write(e.sp("a.pdf"), pdf(&pages)).unwrap();
    let o = read_pdf(&e, json!({}));
    assert!(o.body.contains("probably a scan"), "{}", o.body);
    pages.push(words("after the pictures"));
    fs::write(e.sp("a.pdf"), pdf(&pages)).unwrap();
    let o = read_pdf(&e, json!({}));
    assert!(
        o.body.contains("after the pictures") || o.body.contains("\"offset\": "),
        "{}",
        o.body
    );
}

//! Undo when the journal is damaged, cannot be written to, or names a place
//! that can no longer be looked at: it says why, and keeps what there is.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::Write as _;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Approval, Checkpoint, Node, NodeOptions, Status, StepStatus, UndoReport};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

type Act = Box<dyn FnOnce() + Send>;
type Slot = Arc<Mutex<Option<Act>>>;

/// A node that runs what is in the slot the first time an undo is about to
/// change the disk.
fn env() -> (Env, Slot) {
    let slot: Slot = Arc::default();
    let at = slot.clone();
    let e = Env::with(NodeOptions {
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::UndoPending {
                let act = at.lock().unwrap().take();
                if let Some(act) = act {
                    act();
                }
            }
        })),
        ..NodeOptions::default()
    });
    (e, slot)
}

/// Closes the node, changes its journal, and opens it again: an open node
/// keeps the database to itself.
fn closed(e: Env, change: impl FnOnce(&Connection)) -> Env {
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
    let db = Connection::open(data.join("journal.db")).unwrap();
    change(&db);
    drop(db);
    let (node, _) = Node::open_with(&data, opts.clone()).unwrap();
    Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    }
}

fn step_of(e: &Env, tool: &str, args: Value) -> u32 {
    e.ok1("t", tool, args).step.unwrap()
}

/// Changes one field of what the journal holds about a step.
fn damage(e: Env, step: u32, field: &str, value: Value) -> Env {
    closed(e, |db| {
        let data: String = db
            .query_row(
                "SELECT data FROM journal WHERE task = 't' AND step = ?1",
                [step],
                |r| r.get(0),
            )
            .unwrap();
        let mut data: Value = serde_json::from_str(&data).unwrap();
        data[field] = value;
        let n = db
            .execute(
                "UPDATE journal SET data = ?2 WHERE task = 't' AND step = ?1",
                params![step, data.to_string()],
            )
            .unwrap();
        assert_eq!(n, 1);
    })
}

/// From here on the journal refuses every write that `when` holds for.
fn journal_refuses(e: Env, when: &str) -> Env {
    closed(e, |db| {
        db.execute_batch(&format!(
            "CREATE TRIGGER refuse BEFORE UPDATE ON journal WHEN {when}
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
        ))
        .unwrap();
    })
}

fn journal_works(e: Env) -> Env {
    closed(e, |db| db.execute_batch("DROP TRIGGER refuse;").unwrap())
}

fn refused(e: &Env, step: u32, words: &str) -> UndoReport {
    let report = e.node.undo("t", Some(step)).unwrap();
    assert_eq!(report.restored, 0, "{report:?}");
    assert!(report.failed[0].reason.contains(words), "{report:?}");
    report
}

fn works(e: &Env, step: u32) {
    let report = e.node.undo("t", Some(step)).unwrap();
    assert_eq!(report.restored, 1, "{report:?}");
}

fn status(e: &Env, step: u32) -> StepStatus {
    let rows = e.node.journal("t").unwrap();
    rows.iter().find(|r| r.step == step).unwrap().status
}

fn extracted(e: &Env) -> u32 {
    let mut z = zip::ZipWriter::new(fs::File::create(e.sp("p.zip")).unwrap());
    z.start_file("in/a.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(b"packed").unwrap();
    z.finish().unwrap();
    step_of(
        e,
        "fs.unzip",
        json!({"path": e.p("p.zip"), "to": e.p("out")}),
    )
}

/// One finished step of each kind that undo can reverse, on its own files:
/// the step, and what the folder looks like once it is undone.
#[allow(clippy::type_complexity)]
fn each_kind() -> Vec<(&'static str, fn(&Env) -> u32)> {
    vec![
        ("mkdir", |e| {
            step_of(e, "fs.mkdir", json!({"path": e.p("d")}))
        }),
        ("unzip", extracted),
        ("new file", |e| {
            step_of(e, "fs.write", json!({"path": e.p("n"), "content": "new"}))
        }),
        ("overwrite", |e| {
            fs::write(e.sp("o"), "old").unwrap();
            step_of(
                e,
                "fs.write",
                json!({"path": e.p("o"), "content": "new", "overwrite": true}),
            )
        }),
        ("move", |e| {
            fs::write(e.sp("from"), "content").unwrap();
            step_of(e, "fs.move", json!({"from": e.p("from"), "to": e.p("to")}))
        }),
        ("case rename", |e| {
            fs::write(e.sp("name"), "content").unwrap();
            step_of(
                e,
                "fs.move",
                json!({"from": e.p("name"), "to": e.p("NAME")}),
            )
        }),
        ("delete", |e| {
            fs::write(e.sp("gone"), "content").unwrap();
            step_of(e, "fs.delete", json!({"path": e.p("gone")}))
        }),
    ]
}

#[test]
fn an_undo_the_journal_cannot_record_changes_nothing() {
    for (kind, make) in each_kind() {
        let (e, _) = env();
        let step = make(&e);
        let before = snapshot(&e.scope);
        let e = journal_refuses(e, "NEW.status = 'undoing'");
        refused(&e, step, "could not record the undo in its journal");
        assert_eq!(snapshot(&e.scope), before, "{kind}");
        assert_eq!(status(&e, step), StepStatus::Done, "{kind}");
        let e = journal_works(e);
        works(&e, step);
        assert_eq!(status(&e, step), StepStatus::Undone, "{kind}");
    }
}

#[test]
fn an_undo_whose_end_cannot_be_recorded_is_reported() {
    for (kind, make) in each_kind() {
        let (e, _) = env();
        let step = make(&e);
        let e = journal_refuses(e, "NEW.status = 'undone'");
        let report = e.node.undo("t", Some(step)).unwrap();
        assert_eq!(report.restored, 0, "{kind} {report:?}");
        assert!(
            report.failed[0]
                .reason
                .contains("could not record the undo in its journal"),
            "{kind} {report:?}"
        );
        assert_no_temps(&e.scope);
    }
}

#[test]
fn an_undo_that_was_made_is_not_recorded_as_not_made() {
    for (kind, make) in each_kind() {
        let (e, _) = env();
        let step = make(&e);
        let status = |e: &Env| {
            let rows = e.node.journal("t").unwrap();
            rows.iter().find(|r| r.step == step).unwrap().status
        };
        let e = journal_refuses(e, "NEW.status = 'undone'");
        let report = e.node.undo("t", Some(step)).unwrap();
        assert!(
            report.failed[0].reason.starts_with("It was undone, but"),
            "{kind} {report:?}"
        );
        assert_ne!(status(&e), StepStatus::Done, "{kind}");
        let after = snapshot(&e.scope);
        // The next start sees that it was made and changes nothing more.
        let e = journal_works(e);
        assert_eq!(status(&e), StepStatus::Undone, "{kind}");
        assert_eq!(snapshot(&e.scope), after, "{kind}");
    }
}

#[test]
fn an_extracted_folder_stays_when_its_removal_cannot_be_recorded() {
    let (e, _) = env();
    let step = extracted(&e);
    let e = journal_refuses(e, "NEW.progress LIKE '%\"removing\":true%'");
    refused(&e, step, "Galamay could not record the undo in its journal");
    assert_eq!(fs::read_to_string(e.sp("out/in/a.txt")).unwrap(), "packed");
    assert_no_temps(&e.scope);
    let e = journal_works(e);
    works(&e, step);
    assert!(!e.sp("out").exists());
}

#[test]
fn a_journal_that_cannot_be_read_is_an_error_and_nothing_is_undone() {
    let (e, _) = env();
    let step = step_of(&e, "fs.mkdir", json!({"path": e.p("d")}));
    let e = closed(e, |db| {
        db.execute("UPDATE journal SET data = '{}'", []).unwrap();
    });
    assert!(e.node.undo("t", Some(step)).is_err());
    // A list of tasks that fails when it is read.
    let e = closed(e, |db| {
        db.execute_batch(
            "ALTER TABLE tasks RENAME TO kept;
             CREATE VIEW tasks AS SELECT * FROM kept
             WHERE abs(-9223372036854775807 - 1) > 0;",
        )
        .unwrap();
    });
    let why = e.node.undo("t", None).unwrap_err().to_string();
    assert!(why.contains("overflow"), "{why}");
    assert!(e.sp("d").is_dir());
}

#[test]
fn a_step_the_journal_knows_too_little_about_is_left_alone() {
    let (e, _) = env();
    fs::write(e.sp("from"), "content").unwrap();
    let copied = step_of(
        &e,
        "fs.copy",
        json!({"from": e.p("from"), "to": e.p("copy")}),
    );
    let moved = step_of(&e, "fs.move", json!({"from": e.p("from"), "to": e.p("to")}));
    fs::write(e.sp("gone"), "content").unwrap();
    let deleted = step_of(&e, "fs.delete", json!({"path": e.p("gone")}));
    let e = damage(e, copied, "hash", Value::Null);
    let e = damage(e, moved, "fingerprint", Value::Null);
    let e = damage(e, deleted, "fingerprint", Value::Null);
    let before = snapshot(&e.scope);
    refused(&e, copied, "The copy was never verified");
    refused(&e, moved, "could not fingerprint it after moving");
    refused(&e, deleted, "could not fingerprint it in the trash");
    assert_eq!(snapshot(&e.scope), before);
}

#[test]
fn a_question_to_another_chat_cannot_be_taken_back() {
    let (e, _) = env();
    let step = step_of(&e, "fs.mkdir", json!({"path": e.p("d")}));
    let data =
        json!({"op": "external", "server": "galamay", "tool": "chat.ask", "arguments": "{}"});
    let e = closed(e, |db| {
        db.execute("UPDATE journal SET data = ?1", [data.to_string()])
            .unwrap();
    });
    let report = refused(&e, step, "A question to another chat cannot be taken back.");
    assert_eq!(report.failed[0].path, "");
}

#[test]
fn a_recorded_path_without_a_folder_is_refused() {
    let (e, _) = env();
    let step = step_of(&e, "fs.write", json!({"path": e.p("n"), "content": "new"}));
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    let e = damage(e, step, "path", json!(root));
    refused(&e, step, "It has no parent folder.");
    assert!(e.sp("n").is_file());
}

/// Windows refuses to look at a name with these characters at all.
#[cfg(windows)]
#[test]
fn a_recorded_path_the_system_cannot_look_at_is_refused() {
    let (e, _) = env();
    let step = step_of(&e, "fs.write", json!({"path": e.p("n"), "content": "new"}));
    let mut e = e;
    for bad in ["a<b/n", "a<b"] {
        let path = e.sp(bad).to_string_lossy().replace('/', "\\");
        e = damage(e, step, "path", json!(path));
        refused(&e, step, "Galamay could not check it (");
        assert!(e.sp("n").is_file());
    }
}

#[test]
fn a_move_is_not_taken_back_into_a_folder_that_is_gone() {
    let (e, _) = env();
    fs::create_dir(e.sp("dir")).unwrap();
    fs::write(e.sp("dir/a"), "content").unwrap();
    let step = step_of(&e, "fs.move", json!({"from": e.p("dir/a"), "to": e.p("a")}));
    fs::remove_dir(e.sp("dir")).unwrap();
    refused(&e, step, "The folder it was in no longer exists.");
    assert_eq!(fs::read_to_string(e.sp("a")).unwrap(), "content");
}

#[test]
fn undo_does_not_follow_a_link_put_where_it_would_work() {
    let (e, _) = env();
    let extract = extracted(&e);
    fs::create_dir(e.sp("dir")).unwrap();
    fs::write(e.sp("dir/o"), "old").unwrap();
    let replaced = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("dir/o"), "content": "new", "overwrite": true}),
    );
    fs::rename(e.sp("out"), e.outside.join("out")).unwrap();
    dir_link(&e.sp("out"), &e.outside.join("out"));
    fs::rename(e.sp("dir"), e.outside.join("dir")).unwrap();
    dir_link(&e.sp("dir"), &e.outside.join("dir"));
    let there = snapshot(&e.outside);
    refused(&e, extract, "replaced by a link");
    refused(
        &e,
        replaced,
        "A folder on the way to it was replaced by a link",
    );
    assert_eq!(snapshot(&e.outside), there);
}

/// A running program can be renamed on Windows, but not removed.
#[cfg(windows)]
#[test]
fn a_new_file_that_cannot_be_removed_is_put_back_at_its_place() {
    let (e, slot) = env();
    let system = std::env::var_os("SystemRoot").unwrap();
    let ping = std::path::Path::new(&system).join("System32/PING.EXE");
    fs::copy(ping, e.sp("source.exe")).unwrap();
    let step = step_of(
        &e,
        "fs.copy",
        json!({"from": e.p("source.exe"), "to": e.p("made.exe")}),
    );
    let running: Arc<Mutex<Option<std::process::Child>>> = Arc::default();
    let (child, made) = (running.clone(), e.sp("made.exe"));
    *slot.lock().unwrap() = Some(Box::new(move || {
        // It only waits, on this computer's own address.
        let started = std::process::Command::new(made)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        *child.lock().unwrap() = Some(started);
    }));
    let report = e.node.undo("t", Some(step)).unwrap();
    let mut child = running.lock().unwrap().take().unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(report.restored, 0, "{report:?}");
    assert!(
        report.failed[0].reason.contains("It could not be removed"),
        "{report:?}"
    );
    assert!(e.sp("made.exe").is_file());
    assert_no_temps(&e.scope);
}

#[test]
fn an_undo_the_journal_could_not_take_is_written_down_before_the_next_change() {
    let (e, _) = env();
    let args = json!({"path": e.p("n"), "content": "new"});
    let step = step_of(&e, "fs.write", args.clone());
    let e = journal_refuses(e, "NEW.status = 'undone'");
    e.node.undo("t", Some(step)).unwrap();
    assert_eq!(status(&e, step), StepStatus::Undoing);
    // Nothing more is changed while it cannot be written down.
    let r = req("later", "fs.write", args);
    e.plan("t", std::slice::from_ref(&r));
    let o = e
        .node
        .execute(
            "t",
            std::slice::from_ref(&r),
            &[Approval::allow_once("later")],
        )
        .unwrap()
        .remove(0);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("did not make it"), "{}", o.body);
    assert!(!e.sp("n").exists());
    assert!(e.node.undo("t", Some(step)).is_err());
}

#[test]
fn a_file_changed_after_an_undo_was_cut_off_is_not_said_to_be_as_it_was() {
    let (e, _) = env();
    std::fs::write(e.sp("f"), "one").unwrap();
    let over = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("f"), "content": "two", "overwrite": true}),
    );
    let new = step_of(&e, "fs.write", json!({"path": e.p("n"), "content": "new"}));
    let path = (e.sp("f"), e.sp("n"));
    let set = |db: &Connection| {
        db.execute("UPDATE journal SET status = 'undoing'", [])
            .unwrap();
    };
    // Galamay's own versions are still there.
    let e = closed(e, set);
    for step in [over, new] {
        let rows = e.node.journal("t").unwrap();
        let row = rows.iter().find(|r| r.step == step).unwrap();
        assert_eq!(row.status, StepStatus::Done);
        let note = row.note.as_deref().unwrap_or_default();
        assert!(note.contains("before it changed anything"), "{note}");
    }
    let e = closed(e, |db| {
        set(db);
        std::fs::write(&path.0, "three").unwrap();
        std::fs::write(&path.1, "four").unwrap();
    });
    for step in [over, new] {
        let rows = e.node.journal("t").unwrap();
        let row = rows.iter().find(|r| r.step == step).unwrap();
        assert_eq!(row.status, StepStatus::Done);
        let note = row.note.as_deref().unwrap_or_default();
        assert!(note.contains("the file has changed since"), "{note}");
    }
    assert_eq!(std::fs::read_to_string(&path.0).unwrap(), "three");
    assert_eq!(std::fs::read_to_string(&path.1).unwrap(), "four");
}

#[test]
fn a_replaced_file_that_is_gone_is_not_said_to_be_undoable() {
    let (e, _) = env();
    std::fs::write(e.sp("f"), "one").unwrap();
    let args = json!({"path": e.p("f"), "content": "two", "overwrite": true});
    let step = step_of(&e, "fs.write", args);
    let path = e.sp("f");
    let e = closed(e, |db| {
        db.execute("UPDATE journal SET status = 'undoing'", [])
            .unwrap();
        std::fs::rename(&path, path.with_extension("away")).unwrap();
    });
    let rows = e.node.journal("t").unwrap();
    let row = rows.iter().find(|r| r.step == step).unwrap();
    let note = row.note.as_deref().unwrap_or_default();
    assert!(!note.contains("can be undone again"), "{note}");
}

#[test]
fn the_steps_after_one_the_journal_could_not_take_are_not_undone() {
    let (e, _) = env();
    let first = step_of(&e, "fs.write", json!({"path": e.p("n"), "content": "one"}));
    let args = json!({"path": e.p("n"), "content": "two", "overwrite": true});
    let second = step_of(&e, "fs.write", args);
    let e = journal_refuses(e, "NEW.status = 'undone'");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert_eq!(status(&e, second), StepStatus::Undoing);
    // The first step's file is as the second one found it.
    assert_eq!(status(&e, first), StepStatus::Done);
    assert_eq!(std::fs::read_to_string(e.sp("n")).unwrap(), "one");
    let why = &r.failed.iter().find(|f| f.step == first).unwrap().reason;
    assert!(why.contains("could not record an earlier undo"), "{why}");
}

/// Once the journal takes writes again, the undone step is written down and
/// the next change is made.
#[test]
fn an_undo_that_could_not_be_written_down_is_written_down_later() {
    let (e, _) = env();
    let args = json!({"path": e.p("n"), "content": "new"});
    let step = step_of(&e, "fs.write", args.clone());
    // Refused while no grant has commands on.
    let e = journal_refuses(
        e,
        "NEW.status = 'undone' AND NOT EXISTS(SELECT 1 FROM grants WHERE commands = 1)",
    );
    e.node.undo("t", Some(step)).unwrap();
    assert_eq!(status(&e, step), StepStatus::Undoing);
    e.node.set_commands(&e.p(""), true).unwrap();
    e.ok1("t", "fs.write", args);
    assert_eq!(status(&e, step), StepStatus::Undone);
}

#[test]
fn a_step_that_has_not_ended_and_a_folder_worked_in_are_not_undone() {
    let (e, _) = env();
    let extract = extracted(&e);
    fs::write(e.sp("out/in/mine.txt"), "mine").unwrap();
    refused(&e, extract, "changed, added or removed");
    assert!(e.sp("out/in/mine.txt").exists());

    // A command whose start was never reported.
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    let run = req(
        "r",
        "proc.run",
        json!({"program": program, "args": [], "cwd": e.p("")}),
    );
    let (o, _) = e.node.execute_run_by_user("t", &run).unwrap();
    refused(&e, o.step.unwrap(), "not finished");
}

/// With nothing to compare the folder with, it is not removed.
#[test]
fn an_extracted_folder_with_no_fingerprint_in_the_journal_is_kept() {
    let (e, _) = env();
    let step = extracted(&e);
    let e = damage(e, step, "fingerprint", Value::Null);
    refused(&e, step, "changed, added or removed");
    assert!(e.sp("out/in/a.txt").exists());
}

/// A field that only a worktree has does not make another step one.
#[test]
fn a_step_with_a_stray_field_is_still_read_as_what_it_is() {
    let (e, _) = env();
    let step = step_of(&e, "fs.mkdir", json!({"path": e.p("d")}));
    let e = damage(e, step, "worktree", json!({"path": "x"}));
    works(&e, step);
    assert!(!e.sp("d").exists());
}

/// A saved copy is looked for only under a name a saved copy can have.
#[test]
fn a_saved_copy_with_a_name_that_is_no_hash_is_not_looked_for() {
    let (e, _) = env();
    fs::write(e.sp("f"), "one").unwrap();
    let step = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("f"), "content": "two", "overwrite": true}),
    );
    let e = damage(e, step, "old_blob", Value::from("g".repeat(64)));
    refused(&e, step, "missing or damaged");
    assert_eq!(fs::read_to_string(e.sp("f")).unwrap(), "two");
}

/// The same word deeper in a note does not make a worktree of it either.
#[test]
fn a_note_that_only_mentions_a_worktree_is_still_a_note() {
    let (e, _) = env();
    let step = e.node.record_note("t", "note", "n").unwrap();
    let e = damage(e, step, "extra", json!({"worktree": {}}));
    assert!(e.node.journal("t").unwrap().iter().any(|r| r.step == step));
}

#[test]
fn when_nothing_can_be_put_in_place_the_reason_says_where_the_file_is() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "new", "overwrite": true}),
    );
    let under = fs::canonicalize(&e.scope).unwrap();
    let _no = galamay_node::fault::arm("durable.place", &under, 0, std::io::ErrorKind::StorageFull);
    let report = e.node.undo("t", None).unwrap();
    assert_eq!(report.failed.len(), 1, "{report:?}");
    let reason = &report.failed[0].reason;
    assert!(
        reason.starts_with("The old content could not be put back ("),
        "{reason}"
    );
    // Nothing is lost: what was in the file is at the place the reason names.
    let aside = reason
        .split("and is now ")
        .nth(1)
        .unwrap()
        .trim_end_matches('.');
    assert_eq!(fs::read_to_string(aside).unwrap(), "new");
    assert!(!e.sp("a.txt").exists());
}

//! Galamay stops at every point where a change, or its undo, can be cut off.
//! After the next start each file is either as it was or as the change makes
//! it, no temporary file is left, no journal step is left open, and undo
//! brings back what was there.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Approval, Checkpoint, NodeOptions, Request, StepStatus, Verdict};
use serde_json::{Value, json};

type Tree = BTreeMap<String, Option<Vec<u8>>>;

/// Stops the node at the checkpoint that is reached after `left` others.
#[derive(Default)]
struct Stop {
    armed: AtomicIsize,
    seen: AtomicUsize,
    at: Mutex<Option<Checkpoint>>,
}

impl Stop {
    fn arm(&self, left: usize) {
        self.armed.store(left as isize + 1, Ordering::SeqCst);
    }

    fn hit(&self, c: Checkpoint) {
        if c == Checkpoint::Planned {
            return;
        }
        self.seen.fetch_add(1, Ordering::SeqCst);
        if self.armed.fetch_sub(1, Ordering::SeqCst) == 1 {
            *self.at.lock().unwrap() = Some(c);
            panic!("stopped at {c:?}, on purpose");
        }
    }
}

struct Case {
    name: &'static str,
    setup: fn(&Env),
    call: fn(&Env) -> (&'static str, Value),
    /// The call changes several files, one journal step each.
    several: bool,
}

/// Every entry that differs is as before or as after the change.
fn part_of_the_way(now: &Tree, before: &Tree, after: &Tree) -> bool {
    before
        .keys()
        .chain(after.keys())
        .chain(now.keys())
        .all(|name| now.get(name) == before.get(name) || now.get(name) == after.get(name))
}

fn files(e: &Env) {
    fs::write(e.sp("a.txt"), "alpha\nbeta\n").unwrap();
    fs::write(e.sp("b.txt"), "gamma\n").unwrap();
    fs::create_dir_all(e.sp("dir/sub")).unwrap();
    fs::write(e.sp("dir/one.txt"), "one\n").unwrap();
    fs::write(e.sp("dir/sub/two.txt"), "two\n").unwrap();
    fs::create_dir(e.sp("into")).unwrap();
    let mut z = zip::ZipWriter::new(fs::File::create(e.sp("pack.zip")).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    z.start_file("p/q.txt", options).unwrap();
    z.write_all(b"packed\n").unwrap();
    z.finish().unwrap();
}

fn cases() -> Vec<Case> {
    fn c(name: &'static str, call: fn(&Env) -> (&'static str, Value)) -> Case {
        Case {
            name,
            setup: files,
            call,
            several: name.contains("two files") || name.starts_with("patch"),
        }
    }
    vec![
        c("write a new file", |e| {
            (
                "fs.write",
                json!({"path": e.p("new.txt"), "content": "new\n"}),
            )
        }),
        c("replace a file", |e| {
            (
                "fs.write",
                json!({"path": e.p("a.txt"), "content": "changed\n", "overwrite": true}),
            )
        }),
        c("add to a file", |e| {
            (
                "fs.write",
                json!({"path": e.p("a.txt"), "content": "more\n", "append": true}),
            )
        }),
        c("make folders", |e| {
            ("fs.mkdir", json!({"path": e.p("x/y/z")}))
        }),
        c("edit two files", |e| {
            (
                "fs.edit",
                json!({"files": [
                    {"path": e.p("a.txt"), "edits": [{"old": "alpha", "new": "A"}]},
                    {"path": e.p("b.txt"), "edits": [{"old": "gamma", "new": "G"}]},
                ]}),
            )
        }),
        c("patch a file, make one and delete one", |e| {
            (
                "fs.patch",
                json!({"root": e.p(""), "patch":
                    "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n-alpha\n+A\n beta\n\
                     --- /dev/null\n+++ b/made.txt\n@@ -0,0 +1 @@\n+made\n\
                     --- a/b.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-gamma\n"}),
            )
        }),
        c("copy a file", |e| {
            (
                "fs.copy",
                json!({"from": e.p("a.txt"), "to": e.p("into/a.txt")}),
            )
        }),
        c("move a file", |e| {
            (
                "fs.move",
                json!({"from": e.p("a.txt"), "to": e.p("into/a.txt")}),
            )
        }),
        c("rename a file by case", |e| {
            ("fs.move", json!({"from": e.p("a.txt"), "to": e.p("A.txt")}))
        }),
        c("move a folder", |e| {
            (
                "fs.move",
                json!({"from": e.p("dir"), "to": e.p("into/dir")}),
            )
        }),
        c("delete a file", |e| {
            ("fs.delete", json!({"path": e.p("a.txt")}))
        }),
        c("delete a folder", |e| {
            ("fs.delete", json!({"path": e.p("dir")}))
        }),
        c("unpack an archive", |e| {
            (
                "fs.unzip",
                json!({"path": e.p("pack.zip"), "to": e.p("into/out")}),
            )
        }),
        c("replace in several files, two files", |e| {
            (
                "fs.replace",
                json!({"path": e.p("dir"), "old": "o", "new": "0"}),
            )
        }),
        c("pack an archive", |e| {
            (
                "fs.zip",
                json!({"paths": [e.p("dir")], "to": e.p("into/dir.zip")}),
            )
        }),
    ]
}

fn env(force_copy_moves: bool) -> (Env, Arc<Stop>) {
    let stop: Arc<Stop> = Arc::default();
    let s = stop.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves,
        checkpoint: Some(Arc::new(move |c| s.hit(c))),
        ..NodeOptions::default()
    });
    (e, stop)
}

/// Plans and runs one call with approval; true when the node stopped.
fn run_until_stopped(e: &Env, call: (&'static str, Value)) -> bool {
    let r: Request = req("c", call.0, call.1);
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_ne!(p.verdict, Verdict::Blocked, "{}: {}", call.0, p.reason);
    catch_unwind(AssertUnwindSafe(|| {
        e.node
            .execute("t", std::slice::from_ref(&r), &[Approval::allow_once("c")])
            .unwrap()
    }))
    .is_err()
}

/// What must hold after the next start, whatever was interrupted.
fn settled(e: &Env, what: &str) {
    assert_no_temps(&e.scope);
    for row in e.node.journal("t").unwrap() {
        assert!(
            !matches!(row.status, StepStatus::Pending | StepStatus::Undoing),
            "{what}: step {} is still open",
            row.step
        );
    }
}

/// Undoes the task and checks that the files are as before it.
fn undone_to(e: &Env, before: &Tree, what: &str) {
    let report = e.node.undo("t", None).unwrap();
    assert!(report.failed.is_empty(), "{what}: {report:?}");
    assert_eq!(&snapshot(&e.scope), before, "{what}: after undo");
}

#[test]
fn a_change_cut_off_anywhere_is_finished_or_taken_back() {
    let mut wrong = Vec::new();
    for force in [false, true] {
        for case in cases() {
            let (e, stop) = env(force);
            (case.setup)(&e);
            let before = snapshot(&e.scope);
            assert!(!run_until_stopped(&e, (case.call)(&e)), "{}", case.name);
            let after = snapshot(&e.scope);
            let points = stop.seen.load(Ordering::SeqCst);
            assert!(points > 0, "{}", case.name);
            for k in 0..points {
                let (e, stop) = env(force);
                (case.setup)(&e);
                stop.arm(k);
                assert!(run_until_stopped(&e, (case.call)(&e)), "{}", case.name);
                let at = stop.at.lock().unwrap().unwrap();
                let what = format!("{} (copies: {force}), stopped at {k} {at:?}", case.name);
                let (e, _) = e.reopen();
                let now = snapshot(&e.scope);
                let whole = now == before || now == after;
                if !whole && !(case.several && part_of_the_way(&now, &before, &after)) {
                    wrong.push(format!(
                        "{what}: neither as before nor as after: {:?}",
                        now.keys().collect::<Vec<_>>()
                    ));
                    continue;
                }
                settled(&e, &what);
                undone_to(&e, &before, &what);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_undo_cut_off_anywhere_can_be_finished() {
    let mut wrong = Vec::new();
    for force in [false, true] {
        for case in cases() {
            let (e, stop) = env(force);
            (case.setup)(&e);
            let before = snapshot(&e.scope);
            assert!(!run_until_stopped(&e, (case.call)(&e)), "{}", case.name);
            let after = snapshot(&e.scope);
            let start = stop.seen.load(Ordering::SeqCst);
            undone_to(&e, &before, case.name);
            let points = stop.seen.load(Ordering::SeqCst) - start;
            for k in 0..points {
                let (e, stop) = env(force);
                (case.setup)(&e);
                assert!(!run_until_stopped(&e, (case.call)(&e)), "{}", case.name);
                stop.arm(k);
                let stopped =
                    catch_unwind(AssertUnwindSafe(|| e.node.undo("t", None).unwrap())).is_err();
                assert!(stopped, "{}", case.name);
                let at = stop.at.lock().unwrap().unwrap();
                let what = format!(
                    "undo of {} (copies: {force}), stopped at {k} {at:?}",
                    case.name
                );
                let (e, _) = e.reopen();
                let now = snapshot(&e.scope);
                // Steps of one call are undone one at a time, so a call with
                // several files may be part of the way.
                let part = part_of_the_way(&now, &before, &after);
                if !part {
                    wrong.push(format!(
                        "{what}: content that was never there: {:?}",
                        now.keys().collect::<Vec<_>>()
                    ));
                    continue;
                }
                settled(&e, &what);
                let report = e.node.undo("t", None).unwrap();
                if !report.failed.is_empty() || snapshot(&e.scope) != before {
                    wrong.push(format!(
                        "{what}: the second undo did not bring everything back: {report:?}, {:?}",
                        snapshot(&e.scope).keys().collect::<Vec<_>>()
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const USERS: &[u8] = b"written by the user while Galamay was not running\n";

/// The files of a tree and every content of `folder`, wherever it lies.
fn contents(folder: &std::path::Path) -> Vec<Vec<u8>> {
    snapshot(folder).into_values().flatten().collect()
}

/// What the user does to one path before the next start.
#[derive(Debug, Clone, Copy)]
enum Deed {
    Write,
    Remove,
    MakeFolder,
}

fn do_it(e: &Env, name: &str, deed: Deed) -> bool {
    let p = e.sp(name);
    match deed {
        Deed::Write => !p.is_dir() && fs::write(&p, USERS).is_ok(),
        Deed::Remove => {
            if p.is_dir() {
                fs::remove_dir_all(&p).is_ok()
            } else {
                fs::remove_file(&p).is_ok()
            }
        }
        Deed::MakeFolder => {
            !p.exists() && fs::create_dir(&p).is_ok() && fs::write(p.join("own.txt"), USERS).is_ok()
        }
    }
}

/// Stops the change, or its undo, at every point; then the user changes one
/// path; then Galamay starts again. What the user wrote must still be there,
/// and no content Galamay had taken may be gone for good.
fn meddled_after_a_stop(in_undo: bool, force: bool) {
    let mut wrong = Vec::new();
    // Copying across drives changes how moves and deletes are done only.
    let copying = |name: &str| name.starts_with("move") || name.starts_with("delete");
    // Adding to a file, editing and replacing are journaled as a replaced
    // file is, so they are left out to keep this quick.
    let repeats = |name: &str| {
        name == "add to a file" || name.starts_with("edit") || name.starts_with("replace in")
    };
    for case in cases()
        .into_iter()
        .filter(|c| !repeats(c.name) && (!force || copying(c.name)))
    {
        let (e, stop) = env(force);
        (case.setup)(&e);
        let before = snapshot(&e.scope);
        assert!(!run_until_stopped(&e, (case.call)(&e)), "{}", case.name);
        let after = snapshot(&e.scope);
        let mut start = 0;
        if in_undo {
            start = stop.seen.load(Ordering::SeqCst);
            undone_to(&e, &before, case.name);
        }
        let points = stop.seen.load(Ordering::SeqCst) - start;
        let names: std::collections::BTreeSet<&String> =
            before.keys().chain(after.keys()).collect();
        for k in 0..points {
            for name in &names {
                // Only what the call is about is worth meddling with.
                if before.get(*name) == after.get(*name) {
                    continue;
                }
                for deed in [Deed::Write, Deed::Remove, Deed::MakeFolder] {
                    // A folder is made only where nothing is.
                    if matches!(deed, Deed::MakeFolder) && name.contains('.') {
                        continue;
                    }
                    let (e, stop) = env(force);
                    (case.setup)(&e);
                    if in_undo {
                        assert!(!run_until_stopped(&e, (case.call)(&e)));
                        stop.arm(k);
                        assert!(catch_unwind(AssertUnwindSafe(|| e.node.undo("t", None))).is_err());
                    } else {
                        stop.arm(k);
                        assert!(run_until_stopped(&e, (case.call)(&e)));
                    }
                    let at = stop.at.lock().unwrap().unwrap();
                    if !do_it(&e, name, deed) {
                        continue;
                    }
                    let mine = snapshot(&e.scope);
                    let mut held = mine.clone();
                    for (path, content) in snapshot(&e.data.join("trash")) {
                        held.insert(format!("trash/{path}"), content);
                    }
                    let (e, _) = e.reopen();
                    let what = format!(
                        "{}{} (copies: {force}), stopped at {k} {at:?}, then {deed:?} {name}",
                        if in_undo { "undo of " } else { "" },
                        case.name
                    );
                    settled(&e, &what);
                    let kept = contents(&e.scope);
                    let stored = contents(&e.data);
                    // What the user wrote is still in place or set aside.
                    let user_files = mine.values().flatten().filter(|c| *c == USERS).count();
                    let left = kept.iter().filter(|c| *c == USERS).count();
                    if left < user_files {
                        wrong.push(format!("{what}: what the user wrote is gone"));
                    }
                    // Everything that was in a file at the stop can still
                    // be had, from the folder or from Galamay's store.
                    for (path, content) in &held {
                        let Some(content) = content else { continue };
                        if path.contains(galamay_node::TEMP_PREFIX) {
                            continue;
                        }
                        if !kept.contains(content) && !stored.contains(content) {
                            wrong.push(format!("{what}: the content of {path} is gone"));
                        }
                    }
                    // Undo may refuse, but never removes the user's words.
                    let _ = e.node.undo("t", None);
                    let left = contents(&e.scope).iter().filter(|c| *c == USERS).count()
                        + contents(&e.data).iter().filter(|c| *c == USERS).count();
                    if left < user_files {
                        wrong.push(format!("{what}: undo removed what the user wrote"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} faults: {wrong:#?}", wrong.len());
}

#[test]
fn what_the_user_does_after_a_cut_off_change_is_kept() {
    meddled_after_a_stop(false, false);
}

#[test]
fn what_the_user_does_after_a_cut_off_undo_is_kept() {
    meddled_after_a_stop(true, false);
}

#[test]
fn what_the_user_does_after_a_cut_off_move_across_drives_is_kept() {
    meddled_after_a_stop(false, true);
}

#[test]
fn what_the_user_does_after_a_cut_off_undo_across_drives_is_kept() {
    meddled_after_a_stop(true, true);
}

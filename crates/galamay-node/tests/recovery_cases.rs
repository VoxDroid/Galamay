//! What the next start makes of a journal row that was left open, and what an
//! undo says when it could not finish its work.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Checkpoint, Node, NodeOptions, StepStatus};
use serde_json::{Value, json};

/// A node whose checkpoint hook stops the thread, as a crash would, the first
/// time it reaches the checkpoint in the returned slot.
fn crashing_env(force_copy_moves: bool) -> (Env, Arc<Mutex<Option<Checkpoint>>>) {
    let at: Arc<Mutex<Option<Checkpoint>>> = Arc::default();
    let slot = at.clone();
    let env = Env::with(NodeOptions {
        force_copy_moves,
        checkpoint: Some(Arc::new(move |c| {
            let hit = {
                let mut at = slot.lock().unwrap();
                let hit = *at == Some(c);
                if hit {
                    *at = None;
                }
                hit
            };
            assert!(!hit, "stopped at {c:?} on purpose");
        })),
        ..NodeOptions::default()
    });
    (env, at)
}

/// Undoes `step` and expects the crash that was asked for.
fn crash_while_undoing(e: &Env, step: u32) {
    let r = catch_unwind(AssertUnwindSafe(|| e.node.undo("t", Some(step))));
    assert!(r.is_err(), "the undo was not stopped: {r:?}");
}

/// The progress the journal holds for `step` of task `t`, once the node that
/// held the journal is closed.
fn progress_of(data: &Path, step: u32) -> Value {
    let db = rusqlite::Connection::open(data.join("journal.db")).unwrap();
    let text: String = db
        .query_row(
            "SELECT progress FROM journal WHERE task = 't' AND step = ?1",
            [step],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn status_of(node: &Node, step: u32) -> (StepStatus, String) {
    let row = node
        .journal("t")
        .unwrap()
        .into_iter()
        .find(|r| r.step == step)
        .unwrap();
    (row.status, row.note.unwrap_or_default())
}

/// Zips a small folder and extracts it again into `out`; returns the step of
/// the extraction.
fn extracted(e: &Env) -> u32 {
    fs::create_dir_all(e.sp("pack")).unwrap();
    fs::write(e.sp("pack/notes.txt"), "from the archive").unwrap();
    e.ok1(
        "t",
        "fs.zip",
        json!({"paths": [e.p("pack")], "to": e.p("pack.zip")}),
    );
    e.ok1(
        "t",
        "fs.unzip",
        json!({"path": e.p("pack.zip"), "to": e.p("out")}),
    )
    .step
    .unwrap()
}

/// Every file below `root` with this content.
fn files_holding(root: &Path, content: &str) -> Vec<String> {
    snapshot(root)
        .into_iter()
        .filter(|(_, v)| v.as_deref() == Some(content.as_bytes()))
        .map(|(k, _)| k)
        .collect()
}

/// The undo of an extraction that stops after the folder was set aside leaves
/// either the whole folder aside or part of it. The test brings the disk into
/// that state by hand, with `change` applied to the folder first.
fn stopped_with_the_folder_aside(change: fn(&Path)) -> Env {
    let (e, at) = crashing_env(false);
    let step = extracted(&e);
    *at.lock().unwrap() = Some(Checkpoint::UndoPending);
    crash_while_undoing(&e, step);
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
    let progress = progress_of(&data, step);
    let aside = PathBuf::from(progress["aside"].as_str().unwrap());
    change(&scope.join("out"));
    fs::rename(scope.join("out"), &aside).unwrap();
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

#[test]
fn an_extraction_set_aside_and_unchanged_is_removed_on_the_next_start() {
    let e = stopped_with_the_folder_aside(|_| {});
    assert!(!e.sp("out").exists());
    assert_no_temps(&e.scope);
    assert_eq!(status_of(&e.node, 2).0, StepStatus::Undone);
}

#[test]
fn a_change_in_an_extracted_folder_survives_a_stop_in_the_middle_of_its_undo() {
    // The user's edit lands after the undo checked the folder and before it
    // was set aside; Galamay stops before it looks at the folder again.
    let e = stopped_with_the_folder_aside(|out| {
        fs::write(out.join("pack/notes.txt"), "the user's own words").unwrap();
    });
    assert_eq!(
        files_holding(&e.scope, "the user's own words").len(),
        1,
        "the edit is gone: {:?}",
        snapshot(&e.scope).keys().collect::<Vec<_>>()
    );
}

/// A cross-volume node that, once the copy of a move is placed, runs what was
/// put in the returned slot.
#[cfg(windows)]
fn env_that_meddles_after_the_copy() -> (Env, Meddle) {
    let meddle: Meddle = Arc::default();
    let slot = meddle.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::Copied {
                let act = slot.lock().unwrap().take();
                if let Some(act) = act {
                    act();
                }
            }
        })),
        ..NodeOptions::default()
    });
    (e, meddle)
}

#[cfg(windows)]
type Meddle = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Opens `p` so that it can be read but not deleted while the handle lives.
#[cfg(windows)]
fn hold(p: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    const SHARE_READ: u32 = 0x1;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(p)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn a_move_taken_back_leaves_no_part_of_the_copy_or_says_that_it_does() {
    let (e, meddle) = env_that_meddles_after_the_copy();
    fs::create_dir_all(e.sp("from")).unwrap();
    fs::write(e.sp("from/a.txt"), "a").unwrap();
    fs::write(e.sp("from/b.txt"), "b").unwrap();
    let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
    let (h, src, dst) = (held.clone(), e.sp("from"), e.sp("to"));
    *meddle.lock().unwrap() = Some(Box::new(move || {
        // One file cannot leave the old place, and one of the copy cannot be
        // taken away again.
        let mut h = h.lock().unwrap();
        h.push(hold(&src.join("a.txt")));
        h.push(hold(&dst.join("b.txt")));
    }));
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("from"), "to": e.p("to")}),
    );
    held.lock().unwrap().clear();
    assert_eq!(o.status, galamay_node::Status::Error, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "a");
    assert_eq!(fs::read_to_string(e.sp("from/b.txt")).unwrap(), "b");
    assert!(
        !e.sp("to").exists() || o.body.contains("both places"),
        "the copy is still at the target and the answer says: {}",
        o.body
    );
    assert!(!o.body.contains("Nothing was changed"), "{}", o.body);
}

#[cfg(windows)]
#[test]
fn an_undo_that_leaves_an_item_at_both_places_says_so() {
    let (e, meddle) = env_that_meddles_after_the_copy();
    fs::create_dir_all(e.sp("from/empty")).unwrap();
    fs::write(e.sp("from/a.txt"), "a").unwrap();
    let step = e
        .ok1(
            "t",
            "fs.move",
            json!({"from": e.p("from"), "to": e.p("to")}),
        )
        .step
        .unwrap();
    let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
    let (h, now, back, elsewhere) = (held.clone(), e.sp("to"), e.sp("from"), e.outside.clone());
    *meddle.lock().unwrap() = Some(Box::new(move || {
        // One file cannot be removed, and putting the rest back fails: here
        // because of a junction that appeared in the copy, as it could for a
        // full drive.
        h.lock().unwrap().push(hold(&now.join("a.txt")));
        junction(&back.join("zz"), &elsewhere);
    }));
    let report = e.node.undo("t", Some(step)).unwrap();
    held.lock().unwrap().clear();
    assert!(
        e.sp("to/a.txt").exists() && e.sp("from/a.txt").exists(),
        "the fixture did not leave the item at both places"
    );
    let (_, note) = status_of(&e.node, step);
    assert!(
        !report.failed.is_empty() && note.contains("left at the old place, too"),
        "restored {} with no word about it; note: {note:?}",
        report.restored
    );
}

// ---- a move across drives that was cut off, and what the user did since -----

/// Runs `tool` and stops it, as a crash would, at `point`; returns the node
/// with the row still open.
fn cut_off(e: &Env, at: &Mutex<Option<Checkpoint>>, point: Checkpoint, tool: &str, args: Value) {
    *at.lock().unwrap() = Some(point);
    let r = catch_unwind(AssertUnwindSafe(|| e.run1("t", tool, args)));
    assert!(r.is_err(), "{tool} was not stopped: {r:?}");
}

/// Every file of the scope and of Galamay's trash that holds `content`.
fn anywhere(e: &Env, content: &str) -> usize {
    files_holding(&e.scope, content).len() + files_holding(&e.data.join("trash"), content).len()
}

#[test]
fn a_file_moved_across_drives_survives_a_new_file_at_its_old_place() {
    let (e, at) = crashing_env(true);
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    cut_off(
        &e,
        &at,
        Checkpoint::Applied,
        "fs.move",
        json!({"from": e.p("plan.txt"), "to": e.p("kept.txt")}),
    );
    fs::write(e.sp("plan.txt"), "a new plan").unwrap();
    let (e, _) = e.reopen();
    assert_eq!(fs::read_to_string(e.sp("plan.txt")).unwrap(), "a new plan");
    assert_eq!(anywhere(&e, "a year of work"), 1, "the moved file is gone");
}

#[test]
fn a_deleted_file_stays_in_the_trash_when_a_new_file_takes_its_place() {
    let (e, at) = crashing_env(true);
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    cut_off(
        &e,
        &at,
        Checkpoint::Applied,
        "fs.delete",
        json!({"path": e.p("plan.txt")}),
    );
    fs::write(e.sp("plan.txt"), "a new plan").unwrap();
    let (e, _) = e.reopen();
    assert_eq!(
        anywhere(&e, "a year of work"),
        1,
        "the deleted file is gone"
    );
}

#[test]
fn words_written_into_a_copy_before_the_next_start_are_kept() {
    let (e, at) = crashing_env(true);
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    cut_off(
        &e,
        &at,
        Checkpoint::Copied,
        "fs.move",
        json!({"from": e.p("plan.txt"), "to": e.p("kept.txt")}),
    );
    fs::write(e.sp("kept.txt"), "the user's own words").unwrap();
    let (e, _) = e.reopen();
    assert_eq!(
        anywhere(&e, "the user's own words"),
        1,
        "what the user wrote is gone: {:?}",
        snapshot(&e.scope).keys().collect::<Vec<_>>()
    );
}

#[test]
fn a_file_an_undo_put_back_survives_a_new_file_where_it_came_from() {
    let (e, at) = crashing_env(true);
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    let step = e
        .ok1(
            "t",
            "fs.move",
            json!({"from": e.p("plan.txt"), "to": e.p("kept.txt")}),
        )
        .step
        .unwrap();
    *at.lock().unwrap() = Some(Checkpoint::UndoApplied);
    crash_while_undoing(&e, step);
    fs::write(e.sp("kept.txt"), "a new plan").unwrap();
    let (e, _) = e.reopen();
    assert_eq!(
        anywhere(&e, "a year of work"),
        1,
        "the restored file is gone"
    );
}

// ---- links and edits at either place while a move was cut off ---------------

/// The next start, after the user did `meanwhile` on the closed node's files.
#[cfg(windows)]
fn restarted(e: Env, meanwhile: impl FnOnce()) -> (Env, String) {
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
    meanwhile();
    let (node, report) = Node::open_with(&data, opts.clone()).unwrap();
    let notes: Vec<&str> = report.steps.iter().map(|s| s.note.as_str()).collect();
    let notes = notes.join("\n");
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
    (e, notes)
}

/// A folder whose move to `to` was cut off at `point`.
#[cfg(windows)]
fn folder_cut_off(point: Checkpoint) -> Env {
    let (e, at) = crashing_env(true);
    fs::create_dir_all(e.sp("from/sub")).unwrap();
    fs::write(e.sp("from/a.txt"), "AAA").unwrap();
    fs::write(e.sp("from/sub/b.txt"), "BBB").unwrap();
    let args = json!({"from": e.p("from"), "to": e.p("to")});
    cut_off(&e, &at, point, "fs.move", args);
    e
}

#[cfg(windows)]
#[test]
fn a_link_left_at_the_old_place_loses_nothing() {
    let e = folder_cut_off(Checkpoint::Applied);
    let (from, to) = (e.sp("from"), e.sp("to"));
    let (e, notes) = restarted(e, || junction(&from, &to));
    assert_eq!(fs::read_to_string(e.sp("to/a.txt")).unwrap(), "AAA");
    assert_eq!(fs::read_to_string(e.sp("to/sub/b.txt")).unwrap(), "BBB");
    assert!(
        notes.contains("the move was completed") && notes.contains("link"),
        "{notes}"
    );

    // The same for a folder in it, and nothing goes through a link outside.
    let e = folder_cut_off(Checkpoint::Copied);
    let (from, to) = (e.sp("from"), e.sp("to"));
    let (e, _) = restarted(e, || {
        fs::remove_dir_all(from.join("sub")).unwrap();
        junction(&from.join("sub"), &to.join("sub"));
    });
    assert_eq!(fs::read_to_string(e.sp("to/sub/b.txt")).unwrap(), "BBB");
    let e = folder_cut_off(Checkpoint::Applied);
    let (from, other) = (e.sp("from"), e.outside.join("elsewhere"));
    let (e, _) = restarted(e, || {
        fs::create_dir(&other).unwrap();
        junction(&from, &other);
    });
    assert_eq!(fs::read_to_string(e.sp("to/a.txt")).unwrap(), "AAA");
    assert_eq!(
        fs::read_dir(e.outside.join("elsewhere")).unwrap().count(),
        0
    );
}

#[cfg(windows)]
#[test]
fn a_link_from_the_new_place_to_the_old_one_loses_nothing() {
    for whole in [true, false] {
        let e = folder_cut_off(Checkpoint::Copied);
        let (from, to) = (e.sp("from"), e.sp("to"));
        let (e, notes) = restarted(e, || {
            if whole {
                fs::remove_dir_all(&to).unwrap();
                junction(&to, &from);
            } else {
                fs::remove_dir_all(to.join("sub")).unwrap();
                junction(&to.join("sub"), &from.join("sub"));
            }
        });
        assert_eq!(anywhere(&e, "AAA"), 1);
        assert_eq!(e.sp("from/a.txt").exists(), whole);
        assert_eq!(fs::read_to_string(e.sp("from/sub/b.txt")).unwrap(), "BBB");
        let says = if whole {
            "Its copy is not at the other place now"
        } else {
            "left at the old place, too"
        };
        assert!(notes.contains(says), "{notes}");
    }
}

#[cfg(windows)]
#[test]
fn an_edit_at_the_new_place_while_the_old_one_is_removed_is_kept() {
    let (e, meddle) = env_that_meddles_after_the_copy();
    fs::create_dir_all(e.sp("from")).unwrap();
    fs::write(e.sp("from/a.txt"), "A").unwrap();
    fs::write(e.sp("from/b.txt"), "B").unwrap();
    fs::write(e.sp("one.txt"), "one").unwrap();
    for (from, to, edited, left) in [
        ("from", "to", "to/a.txt", "from/a.txt"),
        ("one.txt", "two.txt", "two.txt", "one.txt"),
    ] {
        let p = e.sp(edited);
        *meddle.lock().unwrap() = Some(Box::new(move || {
            fs::write(p, "the user's own words").unwrap()
        }));
        let o = e.run1("t", "fs.move", json!({"from": e.p(from), "to": e.p(to)}));
        assert_eq!(
            fs::read_to_string(e.sp(edited)).unwrap(),
            "the user's own words"
        );
        // The move stands; the old version is still there, and it is said.
        assert_eq!(o.status, galamay_node::Status::Ok, "{}", o.body);
        let name = left.rsplit('/').next().unwrap();
        assert!(
            o.body.contains(&format!(
                "{name} was left at the old place, too: it is not the same at the new one."
            )),
            "{}",
            o.body
        );
    }
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "A");
    assert_eq!(fs::read_to_string(e.sp("one.txt")).unwrap(), "one");
    assert_eq!(fs::read_to_string(e.sp("to/b.txt")).unwrap(), "B");
    assert!(!e.sp("from/b.txt").exists());
}

/// A node that does something, once, at each of these checkpoints.
#[cfg(windows)]
type Acts = Arc<Mutex<Vec<(Checkpoint, Box<dyn FnOnce() + Send>)>>>;

#[cfg(windows)]
fn acting_env() -> (Env, Acts) {
    let acts: Acts = Arc::default();
    let slot = acts.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        checkpoint: Some(Arc::new(move |c| {
            let act = {
                let mut acts = slot.lock().unwrap();
                let i = acts.iter().position(|a| a.0 == c);
                i.map(|i| acts.remove(i).1)
            };
            if let Some(act) = act {
                act();
            }
        })),
        ..NodeOptions::default()
    });
    fs::create_dir_all(e.sp("from/sub")).unwrap();
    fs::write(e.sp("from/a.txt"), "AAA").unwrap();
    fs::write(e.sp("from/sub/b.txt"), "BBB").unwrap();
    fs::write(e.sp("from/sub/c.txt"), "CCC").unwrap();
    (e, acts)
}

#[cfg(windows)]
#[test]
fn what_the_user_does_in_a_restored_folder_stays_there_when_the_trash_cannot_be_emptied() {
    let (e, acts) = acting_env();
    let call = json!({"path": e.p("from")});
    let step = e.ok1("t", "fs.delete", call).step.unwrap();
    let from = e.sp("from");
    acts.lock().unwrap().push((
        Checkpoint::Copied,
        Box::new(move || {
            fs::write(from.join("a.txt"), "edited").unwrap();
            fs::write(from.join("mine.txt"), "new").unwrap();
        }),
    ));
    let report = e.node.undo("t", Some(step)).unwrap();
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "edited");
    assert_eq!(fs::read_to_string(e.sp("from/mine.txt")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.sp("from/sub/b.txt")).unwrap(), "BBB");
    // The folder is back; only the old version of one file is in the trash.
    let (status, note) = status_of(&e.node, step);
    assert_eq!(status, StepStatus::Undone, "{note}");
    assert!(
        note.contains("a.txt was left at the old place, too"),
        "{note}"
    );
    assert_eq!(report.failed.len(), 1);
    assert_eq!(anywhere(&e, "AAA"), 1);
    assert_eq!(anywhere(&e, "BBB"), 1);
}

#[cfg(windows)]
#[test]
fn a_cut_off_while_a_move_is_taken_back_leaves_the_item_at_its_old_place() {
    // Not touched, edited, or not to be reached at the next start.
    for what in ["", "edited", "held"] {
        let (e, acts) = acting_env();
        let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
        let (h, file) = (held.clone(), e.sp("from/sub/b.txt"));
        let to = e.sp("to");
        acts.lock().unwrap().extend([
            (
                Checkpoint::Copied,
                Box::new(move || h.lock().unwrap().push(hold(&file))) as Box<dyn FnOnce() + Send>,
            ),
            (
                Checkpoint::TakingBack,
                Box::new(move || {
                    fs::remove_file(to.join("a.txt")).unwrap();
                    panic!("stopped on purpose");
                }),
            ),
        ]);
        let call = json!({"from": e.p("from"), "to": e.p("to")});
        let r = catch_unwind(AssertUnwindSafe(|| e.run1("t", "fs.move", call)));
        assert!(r.is_err());
        held.lock().unwrap().clear();
        let to = e.sp("to");
        let (e, notes) = restarted(e, || match what {
            "edited" => fs::write(to.join("sub/b.txt"), "edited").unwrap(),
            "held" => held.lock().unwrap().push(hold(&to.join("sub/b.txt"))),
            _ => {}
        });
        held.lock().unwrap().clear();
        for (f, text) in [("a.txt", "AAA"), ("sub/b.txt", "BBB"), ("sub/c.txt", "CCC")] {
            let p = e.sp("from").join(f);
            assert_eq!(fs::read_to_string(p).unwrap(), text, "{what}");
        }
        assert!(
            notes.contains("Everything is still at the original place."),
            "{notes}"
        );
        // What is left of the copy is only named.
        assert!(e.sp("to/sub/b.txt").exists());
        assert!(
            notes.contains("may still be at the new place"),
            "{what}: {notes}"
        );
        if what == "edited" {
            assert_eq!(fs::read_to_string(e.sp("to/sub/b.txt")).unwrap(), "edited");
        }
    }
}

/// A folder `near/from` whose move to `far/to`, or whose deletion, was cut off.
#[cfg(windows)]
fn between_drives(point: Checkpoint, tool: &str) -> Env {
    let (e, at) = crashing_env(true);
    fs::create_dir_all(e.sp("near/from")).unwrap();
    fs::create_dir_all(e.sp("far")).unwrap();
    fs::write(e.sp("near/from/a.txt"), "AAA").unwrap();
    let args = if tool == "fs.move" {
        json!({"from": e.p("near/from"), "to": e.p("far/to")})
    } else {
        json!({"path": e.p("near/from")})
    };
    cut_off(&e, &at, point, tool, args);
    e
}

#[cfg(windows)]
#[test]
fn a_move_whose_drive_is_away_is_settled_and_can_be_undone_when_it_is_back() {
    // Nothing at all is there, or another drive that has the same folder.
    for (away, other) in [("far", false), ("near", false), ("far", true)] {
        let e = between_drives(Checkpoint::Copied, "fs.move");
        let (dir, aside) = (e.sp(away), e.sp("unplugged"));
        let (e, notes) = restarted(e, || {
            fs::rename(&dir, &aside).unwrap();
            if other {
                fs::create_dir(&dir).unwrap();
            }
        });
        let says = if other {
            "Its copy is not at the other place now"
        } else {
            "cannot be reached now, so what is still at the old place"
        };
        assert!(notes.contains(says), "{notes}");
        assert_eq!(status_of(&e.node, 1).0, StepStatus::Done, "{notes}");
        assert_eq!(anywhere(&e, "AAA"), 2);
        let report = e.node.undo("t", Some(1)).unwrap();
        assert_eq!(report.failed.len(), 1);

        if other {
            fs::remove_dir(&dir).unwrap();
        }
        fs::rename(&aside, &dir).unwrap();
        let report = e.node.undo("t", Some(1)).unwrap();
        let why = &report.failed[0].reason;
        assert!(why.contains("omething is at the original place"), "{why}");
        fs::rename(e.sp("near/from"), e.sp("near/old")).unwrap();
        assert_eq!(e.node.undo("t", Some(1)).unwrap().restored, 1);
        assert!(e.sp("near/from/a.txt").exists());
    }
}

#[cfg(windows)]
#[test]
fn what_the_user_copied_there_by_hand_is_never_taken_for_the_copy() {
    // Stopped while it was still copying: the original stays, whatever is at
    // the new place by the next start.
    let e = between_drives(Checkpoint::CopyChunk, "fs.move");
    let (from, to) = (e.sp("near/from"), e.sp("far/to"));
    let (e, notes) = restarted(e, || {
        fs::create_dir(&to).unwrap();
        fs::copy(from.join("a.txt"), to.join("a.txt")).unwrap();
    });
    assert_eq!(anywhere(&e, "AAA"), 2);
    assert!(notes.contains("still at the original place"), "{notes}");
    assert!(notes.contains("may still be at the new place"), "{notes}");
    assert_eq!(status_of(&e.node, 1).0, StepStatus::Failed);
    assert_no_temps(&e.scope);
}

#[cfg(windows)]
#[test]
fn another_drive_with_the_same_folder_keeps_it() {
    for tool in ["fs.delete", "fs.move"] {
        let e = between_drives(Checkpoint::Copied, tool);
        let (near, aside) = (e.sp("near"), e.sp("unplugged"));
        let (e, notes) = restarted(e, || {
            fs::rename(&near, &aside).unwrap();
            fs::create_dir_all(near.join("from")).unwrap();
            fs::write(near.join("from/a.txt"), "AAA").unwrap();
        });
        assert_eq!(anywhere(&e, "AAA"), 3, "{notes}");
        assert!(
            notes.contains("it may not be what Galamay was moving"),
            "{notes}"
        );
        assert_eq!(status_of(&e.node, 1).0, StepStatus::Done);
    }
}

#[cfg(windows)]
#[test]
fn a_single_file_whose_drive_is_away_is_still_at_its_place() {
    let (e, at) = crashing_env(true);
    fs::create_dir(e.sp("far")).unwrap();
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    let args = json!({"from": e.p("plan.txt"), "to": e.p("far/plan.txt")});
    cut_off(&e, &at, Checkpoint::Copied, "fs.move", args);
    let (far, aside) = (e.sp("far"), e.sp("unplugged"));
    let (e, notes) = restarted(e, || fs::rename(&far, &aside).unwrap());
    assert!(notes.contains("may still be at the new place"), "{notes}");
    assert_eq!(status_of(&e.node, 1).0, StepStatus::Failed);
    assert_eq!(anywhere(&e, "a year of work"), 2);
}

#[cfg(windows)]
#[test]
fn a_new_file_at_the_old_place_is_not_taken_for_the_one_on_the_drive_that_is_away() {
    let (e, at) = crashing_env(true);
    fs::create_dir(e.sp("far")).unwrap();
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    let args = json!({"from": e.p("plan.txt"), "to": e.p("far/plan.txt")});
    cut_off(&e, &at, Checkpoint::Applied, "fs.move", args);
    let (far, aside, plan) = (e.sp("far"), e.sp("unplugged"), e.sp("plan.txt"));
    let (e, notes) = restarted(e, || {
        fs::rename(&far, &aside).unwrap();
        fs::write(&plan, "a new plan").unwrap();
    });
    assert!(notes.contains("cannot be reached now"), "{notes}");
    assert_eq!(status_of(&e.node, 1).0, StepStatus::Done);
    assert_eq!(anywhere(&e, "a new plan"), 1);
    fs::remove_file(e.sp("plan.txt")).unwrap();
    fs::rename(e.sp("unplugged"), e.sp("far")).unwrap();
    assert_eq!(e.node.undo("t", Some(1)).unwrap().restored, 1);
    assert_eq!(
        fs::read_to_string(e.sp("plan.txt")).unwrap(),
        "a year of work"
    );
}

#[cfg(windows)]
#[test]
fn an_undo_cut_off_while_it_is_taken_back_says_what_is_in_the_way() {
    let (e, acts) = acting_env();
    let args = json!({"from": e.p("from"), "to": e.p("to")});
    let step = e.ok1("t", "fs.move", args).step.unwrap();
    let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
    let (h, file, back) = (held.clone(), e.sp("to/sub/b.txt"), e.sp("from"));
    acts.lock().unwrap().extend([
        (
            Checkpoint::Copied,
            Box::new(move || h.lock().unwrap().push(hold(&file))) as Box<dyn FnOnce() + Send>,
        ),
        (
            Checkpoint::TakingBack,
            Box::new(move || {
                fs::remove_file(back.join("a.txt")).unwrap();
                fs::write(back.join("mine.txt"), "new").unwrap();
                panic!("stopped on purpose");
            }),
        ),
    ]);
    crash_while_undoing(&e, step);
    held.lock().unwrap().clear();
    let (e, notes) = restarted(e, || {});
    assert!(notes.contains("Move it away"), "{notes}");
    assert_eq!(status_of(&e.node, step).0, StepStatus::Done);
    assert_eq!(fs::read_to_string(e.sp("from/mine.txt")).unwrap(), "new");
    assert_eq!(anywhere(&e, "BBB"), 2);
    fs::rename(e.sp("from"), e.sp("moved away")).unwrap();
    assert_eq!(e.node.undo("t", Some(step)).unwrap().restored, 1);
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "AAA");
}

#[cfg(windows)]
#[test]
fn what_is_the_same_at_both_places_is_removed_and_only_the_rest_is_named() {
    let e = folder_cut_off(Checkpoint::Copied);
    let from = e.sp("from");
    let (e, notes) = restarted(e, || {
        fs::write(from.join("a.txt"), "edited").unwrap();
        fs::write(from.join("mine.txt"), "new").unwrap();
    });
    assert!(!e.sp("from/sub").exists());
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "edited");
    assert_eq!(fs::read_to_string(e.sp("from/mine.txt")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.sp("to/a.txt")).unwrap(), "AAA");
    assert!(
        notes.contains("and others were left at the old place, too"),
        "{notes}"
    );
}

#[cfg(windows)]
#[test]
fn a_folder_put_back_by_a_cut_off_undo_keeps_what_was_done_in_it() {
    let (e, at) = crashing_env(true);
    fs::create_dir_all(e.sp("from/sub")).unwrap();
    fs::write(e.sp("from/a.txt"), "AAA").unwrap();
    fs::write(e.sp("from/sub/b.txt"), "BBB").unwrap();
    let call = json!({"path": e.p("from")});
    let step = e.ok1("t", "fs.delete", call).step.unwrap();
    *at.lock().unwrap() = Some(Checkpoint::Copied);
    crash_while_undoing(&e, step);
    let from = e.sp("from");
    let (e, notes) = restarted(e, || {
        fs::write(from.join("a.txt"), "edited").unwrap();
        fs::write(from.join("mine.txt"), "new").unwrap();
    });
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "edited");
    assert_eq!(fs::read_to_string(e.sp("from/mine.txt")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.sp("from/sub/b.txt")).unwrap(), "BBB");
    assert_eq!(anywhere(&e, "AAA"), 1);
    assert_eq!(status_of(&e.node, step).0, StepStatus::Undone);
    assert!(
        notes.contains("it is not the same at the new one"),
        "{notes}"
    );
}

#[cfg(windows)]
#[test]
fn a_file_in_use_at_the_next_start_is_said_to_be_at_both_places() {
    let (e, at) = crashing_env(true);
    fs::write(e.sp("plan.txt"), "a year of work").unwrap();
    let call = json!({"path": e.p("plan.txt")});
    cut_off(&e, &at, Checkpoint::Copied, "fs.delete", call);
    let held: Mutex<Option<fs::File>> = Mutex::new(None);
    let p = e.sp("plan.txt");
    let (e, notes) = restarted(e, || {
        use std::os::windows::fs::OpenOptionsExt;
        let open = fs::OpenOptions::new().read(true).share_mode(0).open(&p);
        *held.lock().unwrap() = Some(open.unwrap());
    });
    held.lock().unwrap().take();
    assert_eq!(anywhere(&e, "a year of work"), 2);
    assert!(notes.contains("it could not be read or removed"), "{notes}");
}

#[cfg(windows)]
#[test]
fn a_partly_removed_copy_is_never_taken_for_the_item() {
    for gone in [false, true] {
        let (e, acts) = acting_env();
        fs::create_dir_all(e.sp("near")).unwrap();
        fs::rename(e.sp("from"), e.sp("near/from")).unwrap();
        let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
        let (h, file, to) = (held.clone(), e.sp("near/from/sub/b.txt"), e.sp("to"));
        acts.lock().unwrap().extend([
            (
                Checkpoint::Copied,
                Box::new(move || h.lock().unwrap().push(hold(&file))) as Box<dyn FnOnce() + Send>,
            ),
            (
                Checkpoint::TakingBack,
                Box::new(move || {
                    fs::remove_file(to.join("a.txt")).unwrap();
                    panic!("stopped on purpose");
                }),
            ),
        ]);
        let args = json!({"from": e.p("near/from"), "to": e.p("to")});
        let r = catch_unwind(AssertUnwindSafe(|| e.run1("t", "fs.move", args)));
        assert!(r.is_err());
        held.lock().unwrap().clear();
        let (dir, aside) = (e.sp("near"), e.sp("unplugged"));
        let (e, notes) = restarted(e, || {
            fs::rename(&dir, &aside).unwrap();
            if gone {
                fs::create_dir(&dir).unwrap();
            }
        });
        let words = if gone {
            "Check the folders and Galamay's trash. A copy, or a part of one, may still be"
        } else {
            "still at the original place"
        };
        assert!(notes.contains(words), "{notes}");
        assert_eq!(status_of(&e.node, 1).0, StepStatus::Failed, "{notes}");
        assert_eq!(fs::read_to_string(e.sp("to/sub/b.txt")).unwrap(), "BBB");
    }
}

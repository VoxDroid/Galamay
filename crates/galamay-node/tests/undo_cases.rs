//! When undo cannot put something back, it says why, keeps what the user has,
//! and the step stays undoable: once the cause is gone, undo works.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Checkpoint, NodeOptions, StepStatus, UndoReport};
use serde_json::{Value, json};

type Act = Box<dyn FnOnce() + Send>;
type Slot = Arc<Mutex<Option<Act>>>;

/// A node that runs what is in the slot the first time an undo is about to
/// change the disk.
fn env(force_copy_moves: bool) -> (Env, Slot) {
    let slot: Slot = Arc::default();
    let at = slot.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves,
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

fn during_undo(slot: &Slot, act: impl FnOnce() + Send + 'static) {
    *slot.lock().unwrap() = Some(Box::new(act));
}

/// Undo refuses with these words, and the step is still done, not half.
fn refused(e: &Env, step: u32, words: &str) -> UndoReport {
    let report = e.node.undo("t", Some(step)).unwrap();
    assert_eq!(report.restored, 0, "{report:?}");
    assert!(report.failed[0].reason.contains(words), "{report:?}");
    let row = e.node.journal("t").unwrap();
    let row = row.iter().find(|r| r.step == step).unwrap();
    assert_eq!(row.status, StepStatus::Done, "{row:?}");
    assert_no_temps(&e.scope);
    report
}

fn works(e: &Env, step: u32) {
    let report = e.node.undo("t", Some(step)).unwrap();
    assert_eq!(report.restored, 1, "{report:?}");
}

fn step_of(e: &Env, tool: &str, args: Value) -> u32 {
    e.ok1("t", tool, args).step.unwrap()
}

fn text(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

#[cfg(windows)]
fn hold(p: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1)
        .open(p)
        .unwrap()
}

#[cfg(windows)]
type Held = Arc<Mutex<Option<fs::File>>>;

#[test]
fn a_new_file_that_changes_during_its_undo_is_kept() {
    let (e, slot) = env(false);
    let step = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("n.txt"), "content": "new"}),
    );
    let file = e.sp("n.txt");
    during_undo(&slot, move || fs::write(file, "edited").unwrap());
    refused(&e, step, "changed while being undone");
    assert_eq!(text(&e.sp("n.txt")), "edited");
    fs::write(e.sp("n.txt"), "new").unwrap();
    works(&e, step);
    assert!(!e.sp("n.txt").exists());
}

#[test]
fn a_new_file_replaced_by_a_folder_is_kept() {
    let (e, _) = env(false);
    let step = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("n.txt"), "content": "new"}),
    );
    fs::remove_file(e.sp("n.txt")).unwrap();
    fs::create_dir(e.sp("n.txt")).unwrap();
    refused(&e, step, "no longer a file");
    assert!(e.sp("n.txt").is_dir());
}

#[cfg(windows)]
#[test]
fn a_new_or_replaced_file_another_program_holds_is_left_alone() {
    let (e, slot) = env(false);
    let new = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("n.txt"), "content": "new"}),
    );
    fs::write(e.sp("o.txt"), "old").unwrap();
    let replaced = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("o.txt"), "content": "changed", "overwrite": true}),
    );
    for (step, rel, words) in [
        (new, "n.txt", "could not be removed"),
        (replaced, "o.txt", "could not be replaced"),
    ] {
        let held: Held = Arc::default();
        let (h, file) = (held.clone(), e.sp(rel));
        during_undo(&slot, move || *h.lock().unwrap() = Some(hold(&file)));
        refused(&e, step, words);
        held.lock().unwrap().take();
        works(&e, step);
    }
    assert_eq!(text(&e.sp("o.txt")), "old");
    assert!(!e.sp("n.txt").exists());
}

#[test]
fn a_replaced_file_that_changes_during_its_undo_is_kept() {
    let (e, slot) = env(false);
    fs::write(e.sp("o.txt"), "old").unwrap();
    let step = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("o.txt"), "content": "changed", "overwrite": true}),
    );
    let file = e.sp("o.txt");
    during_undo(&slot, move || fs::write(file, "edited").unwrap());
    refused(&e, step, "changed while being undone");
    assert_eq!(text(&e.sp("o.txt")), "edited");
}

#[test]
fn a_saved_version_that_disappears_during_undo_leaves_the_new_content() {
    let (e, slot) = env(false);
    fs::write(e.sp("o.txt"), "old").unwrap();
    let step = step_of(
        &e,
        "fs.write",
        json!({"path": e.p("o.txt"), "content": "changed", "overwrite": true}),
    );
    let blobs = e.data.join("blobs");
    during_undo(&slot, move || {
        fs::remove_dir_all(blobs).unwrap();
    });
    refused(&e, step, "could not be written back");
    assert_eq!(text(&e.sp("o.txt")), "changed");
    refused(&e, step, "missing or damaged");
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

#[test]
fn an_extracted_folder_that_changes_during_its_undo_is_kept() {
    let (e, slot) = env(false);
    let step = extracted(&e);
    let out = e.sp("out");
    during_undo(&slot, move || {
        fs::write(out.join("in/mine.txt"), "mine").unwrap();
    });
    refused(&e, step, "changed while Galamay was undoing");
    assert_eq!(text(&e.sp("out/in/mine.txt")), "mine");
    fs::remove_file(e.sp("out/in/mine.txt")).unwrap();
}

#[cfg(windows)]
#[test]
fn an_extracted_folder_another_program_holds_is_left_whole() {
    let (e, slot) = env(false);
    let step = extracted(&e);
    let held: Held = Arc::default();
    let (h, file) = (held.clone(), e.sp("out/in/a.txt"));
    during_undo(&slot, move || *h.lock().unwrap() = Some(hold(&file)));
    refused(&e, step, "could not be removed");
    held.lock().unwrap().take();
    assert_eq!(text(&e.sp("out/in/a.txt")), "packed");
    works(&e, step);
    assert!(!e.sp("out").exists());
}

#[test]
fn an_extracted_folder_that_is_gone_has_nothing_to_undo() {
    let (e, _) = env(false);
    let step = extracted(&e);
    fs::remove_dir_all(e.sp("out")).unwrap();
    refused(&e, step, "no longer exists");
}

#[test]
fn a_new_folder_that_became_a_file_is_kept() {
    let (e, _) = env(false);
    let step = step_of(&e, "fs.mkdir", json!({"path": e.p("d")}));
    fs::remove_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d"), "mine").unwrap();
    refused(&e, step, "no longer a folder");
    assert_eq!(text(&e.sp("d")), "mine");
}

fn moved(e: &Env) -> u32 {
    fs::write(e.sp("from.txt"), "content").unwrap();
    step_of(
        e,
        "fs.move",
        json!({"from": e.p("from.txt"), "to": e.p("to.txt")}),
    )
}

#[test]
fn a_move_is_not_taken_back_over_something_new_at_the_old_place() {
    for force in [false, true] {
        let (e, slot) = env(force);
        let step = moved(&e);
        fs::write(e.sp("from.txt"), "new").unwrap();
        refused(&e, step, "Something is at the original place");
        fs::remove_file(e.sp("from.txt")).unwrap();
        // The same, appearing just as the undo starts.
        let from: PathBuf = e.sp("from.txt");
        during_undo(&slot, move || {
            fs::create_dir(&from).unwrap();
            fs::write(from.join("mine"), "new").unwrap();
        });
        refused(&e, step, "ack");
        assert_eq!(text(&e.sp("to.txt")), "content");
        assert_eq!(text(&e.sp("from.txt/mine")), "new");
        fs::remove_dir_all(e.sp("from.txt")).unwrap();
        works(&e, step);
        assert_eq!(text(&e.sp("from.txt")), "content");
    }
}

#[cfg(windows)]
#[test]
fn a_moved_file_another_program_holds_stays_where_it_is() {
    for force in [false, true] {
        let (e, slot) = env(force);
        let step = moved(&e);
        let held: Held = Arc::default();
        let (h, to) = (held.clone(), e.sp("to.txt"));
        during_undo(&slot, move || *h.lock().unwrap() = Some(hold(&to)));
        refused(&e, step, "ack");
        held.lock().unwrap().take();
        assert!(!e.sp("from.txt").exists(), "copies: {force}");
        works(&e, step);
        assert_eq!(text(&e.sp("from.txt")), "content");
    }
}

#[test]
fn a_moved_file_that_is_gone_is_reported() {
    let (e, _) = env(false);
    let step = moved(&e);
    fs::remove_file(e.sp("to.txt")).unwrap();
    refused(&e, step, "no longer where Galamay moved it");
}

/// The one file in the trash.
fn in_trash(e: &Env) -> PathBuf {
    let trash = e.data.join("trash");
    let name = snapshot(&trash)
        .into_iter()
        .find(|(_, data)| data.is_some())
        .unwrap()
        .0;
    trash.join(name)
}

#[test]
fn a_deleted_file_comes_back_only_as_it_was() {
    let (e, _) = env(false);
    fs::write(e.sp("d.txt"), "content").unwrap();
    let step = step_of(&e, "fs.delete", json!({"path": e.p("d.txt")}));
    let kept = in_trash(&e);
    fs::write(&kept, "something else").unwrap();
    refused(&e, step, "missing or was changed");
    assert!(!e.sp("d.txt").exists());
}

#[cfg(windows)]
#[test]
fn a_deleted_file_that_cannot_leave_the_trash_stays_in_it() {
    for force in [false, true] {
        let (e, slot) = env(force);
        fs::write(e.sp("d.txt"), "content").unwrap();
        let step = step_of(&e, "fs.delete", json!({"path": e.p("d.txt")}));
        let kept = in_trash(&e);
        let held: Held = Arc::default();
        let (h, k) = (held.clone(), kept.clone());
        during_undo(&slot, move || *h.lock().unwrap() = Some(hold(&k)));
        refused(&e, step, "could not be put back");
        held.lock().unwrap().take();
        assert!(kept.exists());
        works(&e, step);
        assert_eq!(text(&e.sp("d.txt")), "content");
    }
}

#[test]
fn steps_that_changed_nothing_or_are_undone_already_say_so() {
    let (e, _) = env(false);
    let done = step_of(&e, "fs.mkdir", json!({"path": e.p("d")}));
    works(&e, done);
    let report = e.node.undo("t", Some(done)).unwrap();
    assert!(
        report.failed[0].reason.contains("already undone"),
        "{report:?}"
    );
    fs::write(e.sp("f"), "").unwrap();
    let o = e.run1("t", "fs.write", json!({"path": e.p("f/g"), "content": "x"}));
    if let Some(step) = o.step {
        let report = e.node.undo("t", Some(step)).unwrap();
        assert!(
            report.failed[0].reason.contains("did not change anything"),
            "{report:?}"
        );
    }
    let why = e.node.undo("nobody", None).unwrap_err().to_string();
    assert!(why.contains("nobody"), "{why}");
}

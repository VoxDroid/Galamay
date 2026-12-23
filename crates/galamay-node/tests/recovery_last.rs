//! What the next start makes of the rarer states an interrupted change or
//! undo can leave (section 8), and of a journal it cannot settle.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use galamay_node::{Node, NodeError, StepStatus};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// A closed journal and a folder for the files of one case.
struct Case {
    _tmp: tempfile::TempDir,
    data: PathBuf,
    files: PathBuf,
}

impl Case {
    fn new() -> Case {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        drop(Node::open(&data).unwrap());
        let files = tmp.path().join("files");
        fs::create_dir(&files).unwrap();
        Case {
            _tmp: tmp,
            data,
            files,
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.files.join(name)
    }

    /// The path as a row holds it.
    fn p(&self, name: &str) -> String {
        self.path(name).to_string_lossy().into_owned()
    }

    fn file(&self, name: &str, content: &str) {
        let p = self.path(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }

    fn folder(&self, name: &str) {
        fs::create_dir_all(self.path(name)).unwrap();
    }

    /// Every entry, a folder as `name/`, a file as `name=content`.
    fn listing(&self) -> Vec<String> {
        snapshot(&self.files)
            .into_iter()
            .map(|(k, v)| match v {
                Some(c) => format!("{k}={}", String::from_utf8_lossy(&c)),
                None => format!("{k}/"),
            })
            .collect()
    }

    fn database(&self) -> Connection {
        Connection::open(self.data.join("journal.db")).unwrap()
    }

    fn row(&self, status: &str, record: &str, progress: Option<Value>) {
        let db = self.database();
        db.execute("INSERT INTO tasks(id, created_at) VALUES ('t', 0)", [])
            .unwrap();
        db.execute(
            "INSERT INTO journal(task, step, call_id, tool, status, summary, data, progress, created_at, updated_at)
             VALUES ('t', 1, 'c', 'fs.move', ?1, 'a step', ?2, ?3, 0, 0)",
            params![status, record, progress.map(|p| p.to_string())],
        )
        .unwrap();
    }

    /// Runs the start over the one open row and returns what became of it.
    fn start(&self) -> (StepStatus, String) {
        let (_node, report) = Node::open(&self.data).unwrap();
        assert_eq!(report.steps.len(), 1, "{report:?}");
        (report.steps[0].status, report.steps[0].note.clone())
    }
}

/// SHA-256 of `content`, as the journal writes it.
fn sha(content: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(content.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn delete(c: &Case, is_dir: bool, fingerprint: Value) -> String {
    json!({"op": "delete", "path": c.p("a"), "trash": c.p("bin/a"), "is_dir": is_dir,
           "fingerprint": fingerprint})
    .to_string()
}

fn copying(c: &Case, back: bool) -> Option<Value> {
    Some(json!({"stage": "copying", "temp": c.p("temp"), "back": back}))
}

#[track_caller]
fn expect(c: &Case, status: StepStatus, note: &str, left: &[&str]) {
    let (got, said) = c.start();
    assert_eq!(got, status, "{said}");
    assert!(said.contains(note), "{said}");
    assert_eq!(c.listing(), left, "{said}");
}

#[test]
fn a_delete_cut_off_in_any_state_keeps_what_is_left() {
    // Part of the folder was already removed and the copy in the trash is gone.
    let c = Case::new();
    c.file("a/f", "x");
    c.folder("bin");
    c.row(
        "pending",
        &delete(&c, true, json!(null)),
        Some(json!({"stage": "copied"})),
    );
    expect(
        &c,
        StepStatus::Done,
        "Its copy is not at the other place now",
        &["a/", "a/f=x", "bin/"],
    );

    // Neither place has it, but it can be undone should the copy turn up.
    let c = Case::new();
    c.folder("bin");
    c.row(
        "pending",
        &delete(&c, false, json!(sha("x"))),
        Some(json!({"stage": "copied"})),
    );
    expect(
        &c,
        StepStatus::Done,
        "could not be found at either place",
        &["bin/"],
    );

    // Nothing moved yet: the empty place made for it in the trash goes.
    let c = Case::new();
    c.file("a", "x");
    c.folder("bin");
    c.row(
        "pending",
        &delete(&c, false, json!(null)),
        Some(json!({"stage": "rename"})),
    );
    expect(&c, StepStatus::Failed, "still at its place", &["a=x"]);

    // Copied to the trash and not recorded as copied: the copy is named.
    let c = Case::new();
    c.file("a", "x");
    c.file("bin/a", "x");
    c.row(
        "pending",
        &delete(&c, false, json!(null)),
        copying(&c, false),
    );
    let (status, note) = c.start();
    assert_eq!(status, StepStatus::Failed, "{note}");
    assert!(note.contains("may still be at the new place"), "{note}");
    assert_eq!(c.listing(), ["a=x", "bin/", "bin/a=x"]);

    // Cut off while the copy was taken back, and the item is nowhere else.
    let c = Case::new();
    c.file("bin/a", "par");
    c.row(
        "pending",
        &delete(&c, false, json!(null)),
        copying(&c, true),
    );
    let (status, note) = c.start();
    assert_eq!(status, StepStatus::Failed, "{note}");
    assert!(note.contains("could not be found"), "{note}");
    assert!(note.contains("may still be at the new place"), "{note}");
    assert_eq!(c.listing(), ["bin/", "bin/a=par"]);
}

#[test]
fn the_undo_of_a_delete_cut_off_leaves_one_whole_item() {
    // The item is back; the empty folder it had in the trash goes.
    let c = Case::new();
    c.file("a", "x");
    c.folder("bin");
    c.row(
        "undoing",
        &delete(&c, false, json!(null)),
        Some(json!({"stage": "rename"})),
    );
    expect(&c, StepStatus::Undone, "counts as undone", &["a=x"]);

    // A copy was put back and not recorded: the user is told where it is.
    let c = Case::new();
    c.file("a", "x");
    c.file("bin/a", "x");
    c.row(
        "undoing",
        &delete(&c, false, json!(null)),
        copying(&c, false),
    );
    expect(
        &c,
        StepStatus::Done,
        "Move it away, then the step can be undone again",
        &["a=x", "bin/", "bin/a=x"],
    );
}

#[test]
fn a_copy_or_new_file_cut_off_leaves_no_reservation_behind() {
    type Record = fn(&Case) -> Value;
    let cases: [(&str, Record); 2] = [
        ("new file", |c| {
            json!({"op": "write_new", "path": c.p("new"), "hash": sha("made"),
                   "temp": c.p("temp")})
        }),
        ("copy", |c| {
            json!({"op": "copy", "from": c.p("src"), "to": c.p("new"),
                   "temp": c.p("temp"), "hash": sha("made")})
        }),
    ];
    for (name, record) in cases {
        let c = Case::new();
        c.file("new", "");
        c.file("temp", "ma");
        c.row("pending", &record(&c).to_string(), None);
        let (status, note) = c.start();
        assert_eq!(status, StepStatus::Failed, "{name}: {note}");
        assert!(c.listing().is_empty(), "{name}: {:?}", c.listing());
    }
}

#[test]
fn a_half_unpacked_archive_is_removed() {
    let c = Case::new();
    c.file("temp/part", "x");
    let r = json!({"op": "extract", "path": c.p("out"), "temp": c.p("temp"),
                   "fingerprint": null});
    c.row("pending", &r.to_string(), None);
    expect(&c, StepStatus::Failed, "Nothing was left behind", &[]);
}

#[test]
fn a_link_in_a_half_unpacked_archive_goes_without_what_it_points_to() {
    let c = Case::new();
    c.file("temp/part", "x");
    c.file("kept/f", "the user's");
    dir_link(&c.path("temp/way"), &c.path("kept"));
    let r = json!({"op": "extract", "path": c.p("out"), "temp": c.p("temp"),
                   "fingerprint": null});
    c.row("pending", &r.to_string(), None);
    expect(
        &c,
        StepStatus::Failed,
        "Nothing was left behind",
        &["kept/", "kept/f=the user's"],
    );
}

#[test]
fn an_unpacked_folder_set_aside_is_not_put_over_what_took_its_name() {
    let c = Case::new();
    c.file("aside/f", "the user's by now");
    c.file("out", "something else");
    let r = json!({"op": "extract", "path": c.p("out"), "temp": c.p("temp"),
                   "fingerprint": null});
    c.row(
        "undoing",
        &r.to_string(),
        Some(json!({"stage": "aside", "aside": c.p("aside"), "temp": null})),
    );
    expect(
        &c,
        StepStatus::Done,
        "could not be put back",
        &["aside/", "aside/f=the user's by now", "out=something else"],
    );
}

#[test]
fn a_place_that_cannot_be_looked_at_is_not_taken_for_an_empty_one() {
    // A name the file system cannot even be asked about.
    let c = Case::new();
    c.file("a", "x");
    let r = json!({"op": "move", "from": c.p("a"), "to": c.p("b"), "is_dir": false,
                   "case_rename": false, "fingerprint": null});
    let bad = if cfg!(windows) { "te<mp" } else { "te\0mp" };
    c.row(
        "pending",
        &r.to_string(),
        Some(json!({"stage": "copying", "temp": c.p(bad), "back": false})),
    );
    let (status, note) = c.start();
    assert_eq!(status, StepStatus::Failed, "{note}");
    assert!(note.contains("may still be at the new place"), "{note}");
    assert_eq!(c.listing(), ["a=x"]);
}

/// Opens `name` so that no one else can read, change or remove it.
#[cfg(windows)]
fn hold(p: &std::path::Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_FLAG_BACKUP_SEMANTICS opens folders too.
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(p)
        .unwrap()
}

#[cfg(windows)]
fn folder_move(c: &Case) -> String {
    json!({"op": "move", "from": c.p("a"), "to": c.p("b"), "is_dir": true,
           "case_rename": false, "fingerprint": null})
    .to_string()
}

#[cfg(windows)]
#[test]
fn a_folder_whose_file_cannot_be_read_is_left_at_both_places() {
    let c = Case::new();
    c.file("a/f", "x");
    c.file("b/f", "x");
    c.row("pending", &folder_move(&c), copying(&c, false));
    let held = hold(&c.path("a/f"));
    let (status, note) = c.start();
    drop(held);
    assert_eq!(status, StepStatus::Failed, "{note}");
    assert!(note.contains("still at the original place"), "{note}");
    assert_eq!(c.listing(), ["a/", "a/f=x", "b/", "b/f=x"]);
}

#[cfg(windows)]
#[test]
fn a_copy_that_cannot_be_compared_is_still_named() {
    let c = Case::new();
    c.file("a/f", "x");
    c.file("b/f", "x");
    c.row("pending", &folder_move(&c), copying(&c, false));
    let held = hold(&c.path("a/f"));
    let (_, note) = c.start();
    drop(held);
    assert!(note.contains("may still be at the new place"), "{note}");
}

#[cfg(windows)]
#[test]
fn a_folder_that_cannot_be_listed_is_not_removed_after_the_copy() {
    let c = Case::new();
    c.file("a/f", "x");
    c.file("b/f", "x");
    // The two folders Galamay worked on, by their identities.
    let id = |name: &str| match file_id::get_file_id(c.path(name)).unwrap() {
        file_id::FileId::HighRes {
            volume_serial_number,
            file_id,
        } => format!("winx:{volume_serial_number}:{file_id}"),
        file_id::FileId::LowRes {
            volume_serial_number,
            file_index,
        } => format!("win:{volume_serial_number}:{file_index}"),
        file_id::FileId::Inode { .. } => unreachable!(),
    };
    let (a, b) = (id("a"), id("b"));
    c.row(
        "pending",
        &folder_move(&c),
        Some(json!({"stage": "copied", "src": a, "dst": b})),
    );
    let held = hold(&c.path("a"));
    let (status, note) = c.start();
    drop(held);
    assert_eq!(status, StepStatus::Done, "{note}");
    assert!(note.contains("left at the old place"), "{note}");
    assert_eq!(c.listing(), ["a/", "a/f=x", "b/", "b/f=x"]);
}

// ---- a journal that cannot be settled ---------------------------------------

#[test]
fn a_step_that_cannot_be_read_or_settled_stops_the_start() {
    let refuse = "CREATE TRIGGER refuse BEFORE UPDATE ON journal
                  BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;";
    let note = json!({"op": "note", "text": "n"}).to_string();
    for status in ["pending", "undoing"] {
        for (record, then, says) in [
            (note.as_str(), refuse, "the disk is full"),
            ("{}", "", "journal entry could not be read"),
        ] {
            let c = Case::new();
            c.row(status, record, None);
            c.database().execute_batch(then).unwrap();
            let e: NodeError = Node::open(&c.data).map(|_| ()).unwrap_err();
            assert!(e.to_string().contains(says), "{status}: {e}");
        }
    }
}

/// A copy that is found where one was being made is named, in the trash for a
/// delete and at the old place for its undo, and nothing is removed.
#[test]
fn a_copy_left_by_a_delete_or_its_undo_is_named() {
    let c = Case::new();
    c.file("a", "x");
    c.file("bin/a", "x");
    c.row(
        "pending",
        &delete(&c, false, json!(null)),
        copying(&c, false),
    );
    expect(
        &c,
        StepStatus::Failed,
        "may still be at the new place",
        &["a=x", "bin/", "bin/a=x"],
    );

    let c = Case::new();
    c.file("a", "x");
    c.file("bin/a", "x");
    c.row(
        "undoing",
        &delete(&c, false, json!(null)),
        copying(&c, false),
    );
    expect(
        &c,
        StepStatus::Done,
        "may still be at the original place",
        &["a=x", "bin/", "bin/a=x"],
    );
}

/// Once the removal of a set-aside folder has started, what is left of it
/// goes too, though it no longer holds what was extracted.
#[test]
fn a_removal_of_an_extracted_folder_that_had_started_is_finished() {
    let c = Case::new();
    c.file("aside/f", "what is left");
    let r = json!({"op": "extract", "path": c.p("out"), "temp": c.p("temp"),
                   "fingerprint": null});
    c.row(
        "undoing",
        &r.to_string(),
        Some(
            json!({"stage": "aside", "aside": c.p("aside"), "temp": null,
                    "removing": true}),
        ),
    );
    let (status, note) = c.start();
    assert_eq!(status, StepStatus::Undone, "{note}");
    assert_eq!(c.listing(), Vec::<String>::new(), "{note}");
}

/// A drive that is not there may hold the copy that was being made: it is
/// named.
#[test]
fn a_copy_on_a_drive_that_is_away_is_still_named() {
    let c = Case::new();
    c.file("a", "x");
    let r = json!({"op": "move", "from": c.p("a"), "to": c.p("b"), "is_dir": false,
                   "case_rename": false, "fingerprint": null});
    c.row(
        "pending",
        &r.to_string(),
        Some(json!({"stage": "copying", "temp": c.p("gone/temp"), "back": false})),
    );
    let (status, note) = c.start();
    assert_eq!(status, StepStatus::Failed, "{note}");
    assert!(note.contains("may still be at the new place"), "{note}");
    assert!(note.contains("gone/temp"), "{note}");
    assert_eq!(c.listing(), ["a=x"]);
}

/// The source is removed after a copy only when both places are known to be
/// the ones Galamay worked on.
#[cfg(windows)]
#[test]
fn a_source_is_kept_when_either_place_is_not_the_one_worked_on() {
    for unknown in ["src", "dst"] {
        let c = Case::new();
        c.file("a", "x");
        c.file("b", "x");
        let id = |name: &str| match file_id::get_file_id(c.path(name)).unwrap() {
            file_id::FileId::HighRes {
                volume_serial_number,
                file_id,
            } => format!("winx:{volume_serial_number}:{file_id}"),
            file_id::FileId::LowRes {
                volume_serial_number,
                file_index,
            } => format!("win:{volume_serial_number}:{file_index}"),
            file_id::FileId::Inode { .. } => unreachable!(),
        };
        let mut progress = json!({"stage": "copied", "src": id("a"), "dst": id("b")});
        progress[unknown] = if unknown == "src" {
            json!(null)
        } else {
            json!("winx:1:1")
        };
        let r = json!({"op": "move", "from": c.p("a"), "to": c.p("b"), "is_dir": false,
                       "case_rename": false, "fingerprint": null});
        c.row("pending", &r.to_string(), Some(progress));
        let (_, note) = c.start();
        assert!(note.contains("may not be what"), "{unknown}: {note}");
        assert_eq!(c.listing(), ["a=x", "b=x"], "{unknown}: {note}");
    }
}

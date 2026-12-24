//! What the next start makes of journal rows in every state an interrupted
//! Galamay can leave, and of a journal that is damaged or from another
//! version. The rows are written by hand, with the disk as it would be.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use galamay_node::{Node, NodeError, RecoveryReport, StepStatus};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// The disk of one case: `setup` makes files in the folder `dir` and returns
/// the record and the progress of the open row.
struct Disk {
    dir: PathBuf,
}

impl Disk {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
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
        snapshot(&self.dir)
            .into_iter()
            .map(|(k, v)| match v {
                Some(c) => format!("{k}={}", String::from_utf8_lossy(&c)),
                None => format!("{k}/"),
            })
            .collect()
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

fn database(data: &Path) -> Connection {
    Connection::open(data.join("journal.db")).unwrap()
}

/// A data folder with a journal and no rows.
fn closed_journal() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    drop(Node::open(&data).unwrap());
    (tmp, data)
}

fn insert(data: &Path, status: &str, record: &str, progress: Option<&str>) {
    let db = database(data);
    db.execute("INSERT INTO tasks(id, created_at) VALUES ('t', 0)", [])
        .unwrap();
    db.execute(
            "INSERT INTO journal(task, step, call_id, tool, status, summary, data, progress, created_at, updated_at)
             VALUES ('t', 1, 'c', 'fs.move', ?1, 'a step', ?2, ?3, 0, 0)",
            params![status, record, progress],
        )
        .unwrap();
}

/// Runs the start over one open row and returns what became of it.
fn started(
    status: &str,
    setup: impl FnOnce(&Disk) -> (Value, Option<Value>),
) -> (tempfile::TempDir, Disk, StepStatus, String) {
    let (tmp, data) = closed_journal();
    let mut disk = Disk {
        dir: tmp.path().join("files"),
    };
    fs::create_dir(&disk.dir).unwrap();
    if !cfg!(windows) {
        // A row holds the real path; on macOS the temporary folder has two.
        disk.dir = fs::canonicalize(&disk.dir).unwrap();
    }
    let (record, progress) = setup(&disk);
    let progress = progress.map(|p| p.to_string());
    insert(&data, status, &record.to_string(), progress.as_deref());
    let (node, report): (Node, RecoveryReport) = Node::open(&data).unwrap();
    assert_eq!(report.steps.len(), 1, "{report:?}");
    let step = &report.steps[0];
    let row = node.journal("t").unwrap().remove(0);
    assert_eq!(row.status, step.status);
    (tmp, disk, step.status, step.note.clone())
}

struct Case {
    name: &'static str,
    setup: fn(&Disk) -> (Value, Option<Value>),
    status: StepStatus,
    /// Words the note holds.
    note: &'static str,
    /// What is on the disk afterwards.
    left: &'static [&'static str],
}

fn check(status_before: &str, cases: &[Case]) {
    for c in cases {
        let (_tmp, disk, status, note) = started(status_before, c.setup);
        assert_eq!(status, c.status, "{}: {note}", c.name);
        assert!(note.contains(c.note), "{}: {note}", c.name);
        assert_eq!(disk.listing(), c.left, "{}: {note}", c.name);
    }
}

fn moving(d: &Disk, is_dir: bool) -> Value {
    json!({"op": "move", "from": d.p("a"), "to": d.p("b"), "is_dir": is_dir,
           "case_rename": false, "fingerprint": null})
}

fn copying(d: &Disk) -> Option<Value> {
    Some(json!({"stage": "copying", "temp": d.p("temp")}))
}

fn copied() -> Option<Value> {
    Some(json!({"stage": "copied"}))
}

fn rename() -> Option<Value> {
    Some(json!({"stage": "rename"}))
}

/// The identity of `p`, as the journal writes it.
fn identity(p: &str) -> String {
    match file_id::get_file_id(p).unwrap() {
        file_id::FileId::Inode {
            device_id,
            inode_number,
        } => {
            let born = fs::metadata(p)
                .and_then(|m| m.created())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos().to_string())
                .unwrap_or_default();
            format!("unix:{device_id}:{inode_number}:{born}")
        }
        file_id::FileId::LowRes {
            volume_serial_number,
            file_index,
        } => format!("win:{volume_serial_number}:{file_index}"),
        file_id::FileId::HighRes {
            volume_serial_number,
            file_id,
        } => format!("winx:{volume_serial_number}:{file_id}"),
    }
}

/// A move of the folder `a` to `b` that had copied it and begun to remove it.
fn folder_copied(d: &Disk) -> (Value, Option<Value>) {
    let p = json!({"stage": "copied", "src": identity(&d.p("a")), "dst": identity(&d.p("b"))});
    (moving(d, true), Some(p))
}

/// The crash came while the files already removed were being put back: a name
/// was taken and not yet filled.
#[test]
fn a_move_cut_off_while_putting_files_back_leaves_no_empty_file() {
    check(
        "pending",
        &[
            Case {
                name: "a name taken, its content beside it",
                setup: |d| {
                    d.file("b/kept.txt", "k");
                    d.file("b/sub/f.txt", "the content");
                    d.file("a/kept.txt", "k");
                    d.file("a/sub/f.txt", "");
                    d.file("a/sub/.galamay-tmp-1", "the content");
                    folder_copied(d)
                },
                status: DONE,
                note: "",
                left: &["b/", "b/kept.txt=k", "b/sub/", "b/sub/f.txt=the content"],
            },
            Case {
                name: "empty files of the user's own are no such thing",
                setup: |d| {
                    d.file("b/emptied.txt", "as it was");
                    d.file("a/emptied.txt", "");
                    d.file("a/new.txt", "");
                    d.file("a/.galamay-tmp-2", "something else");
                    folder_copied(d)
                },
                status: DONE,
                note: "left at the old place",
                left: &[
                    "a/",
                    "a/.galamay-tmp-2=something else",
                    "a/emptied.txt=",
                    "a/new.txt=",
                    "b/",
                    "b/emptied.txt=as it was",
                ],
            },
        ],
    );
}

const DONE: StepStatus = StepStatus::Done;
const FAILED: StepStatus = StepStatus::Failed;
const UNDONE: StepStatus = StepStatus::Undone;

#[test]
fn a_move_that_was_open_is_judged_by_where_the_item_is() {
    check(
        "pending",
        &[
            Case {
                name: "copying, only the target",
                setup: |d| {
                    d.file("b", "x");
                    (moving(d, false), copying(d))
                },
                status: DONE,
                note: "the move was completed",
                left: &["b=x"],
            },
            Case {
                name: "copying, only the source and a partial copy",
                setup: |d| {
                    d.file("a", "x");
                    d.file("temp", "par");
                    (moving(d, false), copying(d))
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a=x"],
            },
            Case {
                name: "copying, neither",
                setup: |d| (moving(d, false), copying(d)),
                status: FAILED,
                note: "could not be found at either place",
                left: &[],
            },
            Case {
                name: "copying, an empty reservation at the target",
                setup: |d| {
                    d.file("a", "x");
                    d.file("b", "");
                    (moving(d, false), copying(d))
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a=x"],
            },
            Case {
                name: "copying, something else at the target",
                setup: |d| {
                    d.file("a", "x");
                    d.file("b", "another file");
                    (moving(d, false), copying(d))
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a=x", "b=another file"],
            },
            Case {
                name: "copying a folder, an empty reservation at the target",
                setup: |d| {
                    d.file("a/f", "x");
                    d.folder("b");
                    (moving(d, true), copying(d))
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a/", "a/f=x"],
            },
            Case {
                name: "copying a folder, placed and not yet recorded",
                setup: |d| {
                    d.file("a/s/f", "x");
                    d.file("b/s/f", "x");
                    (moving(d, true), copying(d))
                },
                status: FAILED,
                note: "may still be at the new place",
                left: &["a/", "a/s/", "a/s/f=x", "b/", "b/s/", "b/s/f=x"],
            },
            Case {
                name: "copied by an earlier version, at both places",
                setup: |d| {
                    d.file("a", "x");
                    d.file("b", "x");
                    (moving(d, false), copied())
                },
                status: DONE,
                note: "it may not be what Galamay was moving",
                left: &["a=x", "b=x"],
            },
            Case {
                name: "copied, neither, and the fingerprint is known",
                setup: |d| {
                    let mut r = moving(d, false);
                    r["fingerprint"] = json!(sha("x"));
                    (r, copied())
                },
                status: DONE,
                note: "could not be found at either place",
                left: &[],
            },
            Case {
                name: "copied, only the source",
                setup: |d| {
                    d.file("a", "x");
                    (moving(d, false), copied())
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a=x"],
            },
            Case {
                name: "copied, only the target",
                setup: |d| {
                    d.file("b", "x");
                    (moving(d, false), copied())
                },
                status: DONE,
                note: "the move was completed",
                left: &["b=x"],
            },
            Case {
                name: "copied, neither",
                setup: |d| (moving(d, false), copied()),
                status: FAILED,
                note: "could not be found at either place",
                left: &[],
            },
            Case {
                name: "rename, a reservation at the target",
                setup: |d| {
                    d.file("a", "x");
                    d.file("b", "");
                    (moving(d, false), rename())
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a=x"],
            },
            Case {
                name: "rename, neither",
                setup: |d| (moving(d, false), rename()),
                status: FAILED,
                note: "could not be found at either place",
                left: &[],
            },
            Case {
                name: "a new name by case that did not happen",
                setup: |d| {
                    d.file("name", "x");
                    let r = json!({"op": "move", "from": d.p("name"), "to": d.p("Name"),
                        "is_dir": false, "case_rename": true, "fingerprint": null});
                    (r, rename())
                },
                status: FAILED,
                note: "still at the original place",
                left: &["name=x"],
            },
            Case {
                name: "a new name by case of a file that is gone",
                setup: |d| {
                    let r = json!({"op": "move", "from": d.p("name"), "to": d.p("Name"),
                        "is_dir": false, "case_rename": true, "fingerprint": null});
                    (r, rename())
                },
                status: FAILED,
                note: "could not be found at either place",
                left: &[],
            },
        ],
    );
}

fn deleting(d: &Disk) -> Value {
    json!({"op": "delete", "path": d.p("a"), "trash": d.p("bin/a"), "is_dir": false,
           "fingerprint": null})
}

#[test]
fn an_open_step_of_each_kind_is_closed_with_what_is_known() {
    check(
        "pending",
        &[
            Case {
                name: "a command",
                setup: |d| {
                    let r = json!({"op": "run", "program": "x", "args": [], "line": "x",
                        "cwd": d.p(""), "background": false});
                    (r, None)
                },
                status: FAILED,
                note: "it did not run",
                left: &[],
            },
            Case {
                name: "a question to a chat",
                setup: |_| {
                    let r = json!({"op": "external", "server": "s", "tool": "chat.ask",
                        "arguments": "{}"});
                    (r, None)
                },
                status: FAILED,
                note: "whether it went is not known",
                left: &[],
            },
            Case {
                name: "a server call",
                setup: |_| {
                    let r = json!({"op": "external", "server": "s", "tool": "t",
                        "arguments": "{}"});
                    (r, None)
                },
                status: FAILED,
                note: "whether the call ran is not known",
                left: &[],
            },
            Case {
                name: "a note",
                setup: |_| (json!({"op": "note", "text": "sent"}), None),
                status: DONE,
                note: "recorded this note",
                left: &[],
            },
            Case {
                name: "a commit",
                setup: |d| (json!({"op": "git_commit", "repo": d.p("")}), None),
                status: FAILED,
                note: "git.log shows it",
                left: &[],
            },
            Case {
                name: "a worktree",
                setup: |d| {
                    let r = json!({"op": "note", "text": "w", "worktree": {"op": "git_worktree",
                        "repo": d.p(""), "path": d.p("w"), "branch": "b"}});
                    (r, None)
                },
                status: FAILED,
                note: "git worktree list",
                left: &[],
            },
            Case {
                name: "folders that were not made",
                setup: |d| {
                    let r = json!({"op": "mkdir", "path": d.p("x/y"),
                        "created": [d.p("x"), d.p("x/y")]});
                    (r, None)
                },
                status: FAILED,
                note: "before any folder was created",
                left: &[],
            },
            Case {
                name: "an archive whose folder name is held and not yet taken",
                setup: |d| {
                    d.file("temp/f", "x");
                    d.folder("out");
                    (extracting(d), None)
                },
                status: FAILED,
                note: "Nothing was left behind",
                left: &[],
            },
            Case {
                name: "an archive beside a folder of the user's under its name",
                setup: |d| {
                    d.file("temp/f", "x");
                    d.file("out/theirs", "t");
                    (extracting(d), None)
                },
                status: FAILED,
                note: "Nothing was left behind",
                left: &["out/", "out/theirs=t"],
            },
            Case {
                name: "rename of a folder, a reservation at the target",
                setup: |d| {
                    d.file("a/f", "x");
                    d.folder("b");
                    (moving(d, true), rename())
                },
                status: FAILED,
                note: "still at the original place",
                left: &["a/", "a/f=x"],
            },
            Case {
                name: "an archive that was not unpacked and has no temporary",
                setup: |d| {
                    let r = json!({"op": "extract", "path": d.p("out"), "temp": d.p("temp"),
                        "fingerprint": null});
                    (r, None)
                },
                status: FAILED,
                note: "before the archive was extracted",
                left: &[],
            },
            Case {
                name: "a delete whose item is nowhere",
                setup: |d| (deleting(d), rename()),
                status: FAILED,
                note: "could not be found at either place",
                left: &[],
            },
            Case {
                name: "a copy whose hash was never set",
                setup: |d| {
                    d.file("a", "x");
                    d.file("temp", "par");
                    let r = json!({"op": "copy", "from": d.p("a"), "to": d.p("b"),
                        "temp": d.p("temp"), "hash": null});
                    (r, None)
                },
                status: FAILED,
                note: "The partial copy was removed",
                left: &["a=x"],
            },
        ],
    );
}

fn extracting(d: &Disk) -> Value {
    json!({"op": "extract", "path": d.p("out"), "temp": d.p("temp"), "fingerprint": "none"})
}

fn written(d: &Disk) -> Value {
    json!({"op": "write_new", "path": d.p("new"), "hash": sha("made"), "temp": d.p("temp")})
}

fn replaced(d: &Disk) -> Value {
    json!({"op": "overwrite", "path": d.p("f"), "old_blob": sha("old"),
           "new_hash": sha("new"), "temp": d.p("temp")})
}

/// [`replaced`] for a file that was empty before.
fn replaced_empty(d: &Disk) -> Value {
    let mut r = replaced(d);
    r["old_blob"] = json!(sha(""));
    r
}

fn aside(d: &Disk) -> Option<Value> {
    Some(json!({"stage": "aside", "aside": d.p("aside"), "temp": null}))
}

#[test]
fn an_undo_that_was_open_is_judged_by_what_it_left() {
    check(
        "undoing",
        &[
            Case {
                name: "a command",
                setup: |d| {
                    let r = json!({"op": "run", "program": "x", "args": [], "line": "x",
                        "cwd": d.p(""), "background": false});
                    (r, None)
                },
                status: DONE,
                note: "never undone",
                left: &[],
            },
            Case {
                name: "a server call",
                setup: |_| {
                    let r = json!({"op": "external", "server": "s", "tool": "t",
                        "arguments": "{}"});
                    (r, None)
                },
                status: DONE,
                note: "never undone",
                left: &[],
            },
            Case {
                name: "a commit",
                setup: |d| (json!({"op": "git_commit", "repo": d.p("")}), None),
                status: DONE,
                note: "never undone",
                left: &[],
            },
            Case {
                name: "a worktree",
                setup: |d| {
                    let r = json!({"op": "git_worktree", "repo": d.p(""), "path": d.p("w"),
                        "branch": "b"});
                    (r, None)
                },
                status: DONE,
                note: "never undone",
                left: &[],
            },
            Case {
                name: "a note",
                setup: |_| (json!({"op": "note", "text": "sent"}), None),
                status: DONE,
                note: "never undone",
                left: &[],
            },
            Case {
                name: "folders that are still there",
                setup: |d| {
                    d.folder("x");
                    let r = json!({"op": "mkdir", "path": d.p("x"), "created": [d.p("x")]});
                    (r, None)
                },
                status: DONE,
                note: "can be undone again",
                left: &["x/"],
            },
            Case {
                name: "folders that are gone",
                setup: |d| {
                    let r = json!({"op": "mkdir", "path": d.p("x"), "created": [d.p("x")]});
                    (r, None)
                },
                status: UNDONE,
                note: "counts as undone",
                left: &[],
            },
            Case {
                name: "a new file set aside and unchanged",
                setup: |d| {
                    d.file("aside", "made");
                    (written(d), aside(d))
                },
                status: UNDONE,
                note: "counts as undone",
                left: &[],
            },
            Case {
                name: "a new file set aside and since changed",
                setup: |d| {
                    d.file("aside", "made and more");
                    (written(d), aside(d))
                },
                status: DONE,
                note: "can be undone again",
                left: &["new=made and more"],
            },
            Case {
                name: "a changed file set aside while another took its name",
                setup: |d| {
                    d.file("aside", "made and more");
                    d.file("new", "another");
                    (written(d), aside(d))
                },
                status: DONE,
                note: "could not be put back",
                left: &["aside=made and more", "new=another"],
            },
            Case {
                name: "a new file that was not yet touched",
                setup: |d| {
                    d.file("new", "made");
                    (written(d), rename())
                },
                status: DONE,
                note: "can be undone again",
                left: &["new=made"],
            },
            Case {
                name: "an extracted folder half put back, its name held",
                setup: |d| {
                    d.file("aside/changed", "c");
                    d.folder("out");
                    (extracting(d), aside(d))
                },
                status: DONE,
                note: "so it was kept",
                left: &["out/", "out/changed=c"],
            },
            Case {
                name: "a new file half put back, its name held",
                setup: |d| {
                    d.file("aside", "made and more");
                    d.file("new", "");
                    (written(d), aside(d))
                },
                status: DONE,
                note: "can be undone again",
                left: &["new=made and more"],
            },
            Case {
                name: "a new file aside unchanged, its name still held",
                setup: |d| {
                    d.file("aside", "made");
                    d.file("new", "");
                    (written(d), aside(d))
                },
                status: UNDONE,
                note: "counts as undone",
                left: &[],
            },
            Case {
                name: "a new file already removed",
                setup: |d| (written(d), rename()),
                status: UNDONE,
                note: "counts as undone",
                left: &[],
            },
            Case {
                name: "a copy without a hash",
                setup: |d| {
                    let r = json!({"op": "copy", "from": d.p("a"), "to": d.p("b"),
                        "temp": d.p("temp"), "hash": null});
                    (r, None)
                },
                status: DONE,
                note: "can be undone again",
                left: &[],
            },
            Case {
                name: "a replaced file already restored, the new one aside",
                setup: |d| {
                    d.file("f", "old");
                    d.file("aside", "new");
                    (replaced(d), aside(d))
                },
                status: UNDONE,
                note: "counts as undone",
                left: &["f=old"],
            },
            Case {
                name: "a replaced file restored, with something else aside",
                setup: |d| {
                    d.file("f", "old");
                    d.file("aside", "new and more");
                    (replaced(d), aside(d))
                },
                status: UNDONE,
                note: "counts as undone",
                left: &["aside=new and more", "f=old"],
            },
            Case {
                name: "only a reservation at the name, the new one aside",
                setup: |d| {
                    d.file("f", "");
                    d.file("aside", "new");
                    d.file("temp", "ol");
                    let p = json!({"stage": "aside", "aside": d.p("aside"), "temp": d.p("temp")});
                    (replaced(d), Some(p))
                },
                status: DONE,
                note: "can be undone again",
                left: &["f=new"],
            },
            Case {
                name: "an empty old content, and a changed version half put back",
                setup: |d| {
                    d.file("f", "");
                    d.file("aside", "the user's change");
                    (replaced_empty(d), aside(d))
                },
                status: DONE,
                note: "can be undone again",
                left: &["f=the user's change"],
            },
            Case {
                name: "an empty old content restored, the new one still aside",
                setup: |d| {
                    d.file("f", "");
                    d.file("aside", "new");
                    (replaced_empty(d), aside(d))
                },
                status: UNDONE,
                note: "counts as undone",
                left: &["f="],
            },
            Case {
                name: "another file at the name, the new one aside",
                setup: |d| {
                    d.file("f", "another");
                    d.file("aside", "new");
                    (replaced(d), aside(d))
                },
                status: DONE,
                note: "could not be put back",
                left: &["aside=new", "f=another"],
            },
            Case {
                name: "a replaced file not yet touched",
                setup: |d| {
                    d.file("f", "new");
                    (replaced(d), rename())
                },
                status: DONE,
                note: "can be undone again",
                left: &["f=new"],
            },
            Case {
                name: "a move not yet taken back",
                setup: |d| {
                    d.file("b", "x");
                    (moving(d, false), rename())
                },
                status: DONE,
                note: "can be undone again",
                left: &["b=x"],
            },
            Case {
                name: "a move taken back",
                setup: |d| {
                    d.file("a", "x");
                    (moving(d, false), rename())
                },
                status: UNDONE,
                note: "counts as undone",
                left: &["a=x"],
            },
            Case {
                name: "a moved item that is nowhere",
                setup: |d| (moving(d, false), rename()),
                status: DONE,
                note: "could not be found",
                left: &[],
            },
            Case {
                name: "a new name by case not yet taken back",
                setup: |d| {
                    d.file("Name", "x");
                    let r = json!({"op": "move", "from": d.p("name"), "to": d.p("Name"),
                        "is_dir": false, "case_rename": true, "fingerprint": null});
                    (r, rename())
                },
                status: DONE,
                note: "can be undone again",
                left: &["Name=x"],
            },
            Case {
                name: "a delete not yet taken back",
                setup: |d| {
                    d.file("bin/a", "x");
                    (deleting(d), rename())
                },
                status: DONE,
                note: "can be undone again",
                left: &["bin/", "bin/a=x"],
            },
            Case {
                name: "a delete taken back",
                setup: |d| {
                    d.file("a", "x");
                    d.folder("bin");
                    (deleting(d), rename())
                },
                status: UNDONE,
                note: "counts as undone",
                left: &["a=x"],
            },
            Case {
                name: "a deleted item that is nowhere",
                setup: |d| (deleting(d), rename()),
                status: DONE,
                note: "could not be found",
                left: &[],
            },
        ],
    );
}

// ---- a journal that cannot be used as it is ---------------------------------

fn open_error(data: &Path) -> String {
    match Node::open(data) {
        Ok(_) => panic!("the journal was opened"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_journal_from_a_newer_galamay_is_left_alone() {
    let (_tmp, data) = closed_journal();
    database(&data)
        .pragma_update(None, "user_version", 9)
        .unwrap();
    let e = open_error(&data);
    assert!(e.contains("newer Galamay (format 9)"), "{e}");
}

#[test]
fn a_data_folder_that_cannot_hold_a_journal_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("journal.db")).unwrap();
    let e = open_error(tmp.path());
    assert!(e.contains("data folder"), "{e}");
    let (_tmp, data) = closed_journal();
    fs::write(data.join("journal.db"), "not a database ".repeat(100)).unwrap();
    let e = open_error(&data);
    assert!(e.contains("journal could not be read"), "{e}");
    assert!(matches!(Node::open(&data), Err(NodeError::Database(_))));
}

#[test]
fn a_journal_of_an_earlier_release_gets_the_columns_it_lacks() {
    let (_tmp, data) = closed_journal();
    database(&data)
        .execute_batch(
            "ALTER TABLE journal DROP COLUMN allowed_by;
             ALTER TABLE journal DROP COLUMN chat;
             ALTER TABLE grants DROP COLUMN commands;",
        )
        .unwrap();
    database(&data)
        .execute_batch(
            r#"INSERT INTO tasks(id, created_at) VALUES ('t', 0);
            INSERT INTO journal(task, step, call_id, tool, status, summary, data, created_at, updated_at)
            VALUES ('t', 1, 'c', 'fs.write', 'done', 's', '{"op":"note","text":"kept"}', 0, 0);"#,
        )
        .unwrap();
    let (node, _) = Node::open(&data).unwrap();
    let rows = node.journal("t").unwrap();
    assert_eq!(rows.len(), 1);
    assert!(node.scopes().unwrap().is_empty());
}

#[test]
fn a_damaged_row_is_an_error_and_not_a_guess() {
    for (column, value) in [
        ("status", "lost"),
        ("data", "{}"),
        ("data", "{\"op\":\"note\",\"worktree\":{"),
        ("progress", "{}"),
    ] {
        let (_tmp, data) = closed_journal();
        insert(&data, "done", r#"{"op":"note","text":"n"}"#, None);
        let db = database(&data);
        db.pragma_update(None, "ignore_check_constraints", true)
            .unwrap();
        db.execute(&format!("UPDATE journal SET {column} = ?1"), [value])
            .unwrap();
        drop(db);
        let (node, _) = Node::open(&data).unwrap();
        assert!(node.journal("t").is_err(), "{column} = {value}");
    }
    // A granted folder with an access that does not exist.
    let (tmp, data) = closed_journal();
    let db = database(&data);
    db.pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    db.execute(
        "INSERT INTO grants(ident, path, access, added_at) VALUES ('i', ?1, 'all', 0)",
        [tmp.path().to_string_lossy()],
    )
    .unwrap();
    drop(db);
    let e = match Node::open(&data) {
        Ok((node, _)) => node.scopes().unwrap_err().to_string(),
        Err(e) => e.to_string(),
    };
    assert!(e.contains("unknown access `all`"), "{e}");
}

#[test]
fn the_history_of_a_commit_and_of_a_worktree_names_their_folders() {
    for (record, shown) in [
        (json!({"op": "git_commit", "repo": "repo"}), "repo"),
        (
            json!({"op": "git_worktree", "repo": "repo", "path": "tree", "branch": "b"}),
            "tree",
        ),
    ] {
        let (_tmp, data) = closed_journal();
        insert(&data, "done", &record.to_string(), None);
        let (node, _) = Node::open(&data).unwrap();
        assert_eq!(node.journal("t").unwrap()[0].paths, [shown]);
    }
}

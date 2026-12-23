//! What running a call makes of the rare things a disk and a journal do:
//! a folder that cannot be listed, a name the disk refuses, a saved version
//! that is damaged, a journal that stops taking entries in the middle of a
//! move.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{
    Checkpoint, ExternalTool, Node, NodeOptions, Status, StepStatus, with_result_limit,
};
use rusqlite::Connection;
use serde_json::json;
use sha2::{Digest, Sha256};

type Act = Box<dyn FnOnce() + Send>;
type Slot = Arc<Mutex<Option<(Checkpoint, Act)>>>;

/// A node that runs what is in the returned slot the first time it reaches
/// that checkpoint.
fn meddled(force_copy_moves: bool) -> (Env, Slot) {
    let slot: Slot = Arc::default();
    let at = slot.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves,
        checkpoint: Some(Arc::new(move |c| {
            let act = {
                let mut s = at.lock().unwrap();
                match &*s {
                    Some((when, _)) if *when == c => s.take(),
                    _ => None,
                }
            };
            if let Some((_, act)) = act {
                act();
            }
        })),
        ..NodeOptions::default()
    });
    (e, slot)
}

fn at(slot: &Slot, c: Checkpoint, act: impl FnOnce() + Send + 'static) {
    *slot.lock().unwrap() = Some((c, Box::new(act)));
}

/// From here on the journal refuses every write that `when` holds for. The
/// node keeps its database to itself, so it is closed for this.
fn journal_refuses(e: Env, when: &str) -> Env {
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
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse BEFORE UPDATE ON journal WHEN {when}
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
    ))
    .unwrap();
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

fn blob_of(e: &Env, content: &str) -> PathBuf {
    let h: String = Sha256::digest(content.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    e.data.join("blobs").join(&h[..2]).join(h)
}

/// A saved version that was damaged is made whole again when the same content
/// is saved once more, also when the damaged one is read-only.
#[test]
fn a_damaged_saved_version_is_replaced_by_the_right_one() {
    for read_only in [false, true] {
        let e = Env::new();
        fs::write(e.sp("f"), "the old text").unwrap();
        let blob = blob_of(&e, "the old text");
        fs::create_dir_all(blob.parent().unwrap()).unwrap();
        fs::write(&blob, "damaged").unwrap();
        if read_only {
            let mut perms = fs::metadata(&blob).unwrap().permissions();
            perms.set_readonly(true);
            fs::set_permissions(&blob, perms).unwrap();
        }
        let step = e
            .ok1(
                "t",
                "fs.write",
                json!({"path": e.p("f"), "content": "new", "overwrite": true}),
            )
            .step
            .unwrap();
        assert_eq!(fs::read_to_string(&blob).unwrap(), "the old text");
        assert_eq!(e.node.undo("t", Some(step)).unwrap().restored, 1);
        assert_eq!(fs::read_to_string(e.sp("f")).unwrap(), "the old text");
    }
}

/// Without a saved version of the old content nothing is replaced.
#[test]
fn a_file_whose_old_content_cannot_be_saved_is_not_replaced() {
    let e = Env::new();
    fs::write(e.sp("f"), "the old text").unwrap();
    // A folder stands where the saved version belongs.
    let blob = blob_of(&e, "the old text");
    fs::create_dir_all(&blob).unwrap();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("f"), "content": "new", "overwrite": true}),
    );
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(
        o.body.contains("Could not save the current content of"),
        "{}",
        o.body
    );
    assert_eq!(fs::read_to_string(e.sp("f")).unwrap(), "the old text");
    let left: Vec<_> = snapshot(&e.data.join("blobs"))
        .into_iter()
        .filter(|(_, data)| data.is_some())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A move to another drive that cannot write down that the copy is complete
/// takes the copy away again: the journal and the disk agree.
#[test]
fn a_copy_the_journal_cannot_record_is_taken_away_again() {
    for folder in [false, true] {
        let (e, _) = meddled(true);
        if folder {
            fs::create_dir(e.sp("a")).unwrap();
            fs::write(e.sp("a/f"), "content").unwrap();
        } else {
            fs::write(e.sp("a"), "content").unwrap();
        }
        let before = snapshot(&e.scope);
        let e = journal_refuses(e, "NEW.progress LIKE '%\"copied\"%'");
        let o = e.run1("t", "fs.move", json!({"from": e.p("a"), "to": e.p("b")}));
        assert_eq!(o.status, Status::Error, "{}", o.body);
        assert!(
            o.body.contains("could not record progress in its journal"),
            "{}",
            o.body
        );
        assert_eq!(snapshot(&e.scope), before);
        let row = e.node.journal("t").unwrap().remove(0);
        assert_eq!(row.status, StepStatus::Failed);
    }
}

/// When the source cannot be removed the move is taken back; if the journal
/// cannot say so first, the copy is not touched and is named.
#[cfg(windows)]
#[test]
fn a_move_that_cannot_be_marked_as_taken_back_keeps_the_copy_and_says_so() {
    use std::os::windows::fs::OpenOptionsExt;
    let (e, slot) = meddled(true);
    fs::create_dir(e.sp("a")).unwrap();
    fs::write(e.sp("a/f"), "content").unwrap();
    let e = journal_refuses(e, "NEW.progress LIKE '%\"back\":true%'");
    let held: Arc<Mutex<Option<fs::File>>> = Arc::default();
    let (h, f) = (held.clone(), e.sp("a/f"));
    at(&slot, Checkpoint::Copied, move || {
        // Another program opens it and lets others only read.
        *h.lock().unwrap() = Some(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0x1)
                .open(f)
                .unwrap(),
        );
    });
    let o = e.run1("t", "fs.move", json!({"from": e.p("a"), "to": e.p("b")}));
    held.lock().unwrap().take();
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("is at both places now"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("a/f")).unwrap(), "content");
    assert_eq!(fs::read_to_string(e.sp("b/f")).unwrap(), "content");
}

/// A name longer than the disk holds: the file is written under another name
/// first, so the refusal comes when it is put in its place, and nothing is
/// left.
#[test]
fn a_name_the_disk_refuses_leaves_nothing_behind() {
    let e = Env::new();
    fs::write(e.sp("from"), "content").unwrap();
    let long = "n".repeat(300);
    for (tool, args) in [
        ("fs.write", json!({"path": e.p(&long), "content": "x"})),
        ("fs.copy", json!({"from": e.p("from"), "to": e.p(&long)})),
        ("fs.move", json!({"from": e.p("from"), "to": e.p(&long)})),
        ("fs.mkdir", json!({"path": e.p(&long)})),
    ] {
        let o = e.run1("t", tool, args);
        assert_ne!(o.status, Status::Ok, "{tool}: {}", o.body);
        let names: Vec<String> = snapshot(&e.scope).into_keys().collect();
        assert_eq!(names, ["from"], "{tool}");
    }
}

/// A folder another program holds without sharing can be seen but not read.
#[cfg(windows)]
#[test]
fn a_folder_that_cannot_be_listed_is_said_to_be_so() {
    use std::os::windows::fs::OpenOptionsExt;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let e = Env::new();
    fs::create_dir(e.sp("held")).unwrap();
    fs::write(e.sp("held/f"), "needle").unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(BACKUP_SEMANTICS)
        .open(e.sp("held"))
        .unwrap();
    let o = e.run1("t", "fs.list", json!({"path": e.p("held")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.starts_with("Could not list "), "{}", o.body);
}

/// A search never leaves the folder it was asked about through a link in it.
#[test]
fn a_search_does_not_go_through_a_link() {
    let e = Env::new();
    fs::write(e.outside.join("secret.txt"), "needle outside").unwrap();
    fs::write(e.sp("near.txt"), "needle inside").unwrap();
    dir_link(&e.sp("way"), &e.outside);
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(o.body.contains("needle inside"), "{}", o.body);
    assert!(!o.body.contains("needle outside"), "{}", o.body);
}

#[test]
fn a_pdf_has_no_lines() {
    let e = Env::new();
    fs::write(e.sp("paper.txt"), "%PDF-1.4\nnot much else\n").unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("paper.txt"), "line": 1}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("is a PDF, not a text file"), "{}", o.body);
}

/// A page shows at least one tool, so paging never stalls on a long one.
#[test]
fn a_tool_longer_than_a_page_is_listed_alone() {
    let e = Env::new();
    let tool = |name: &str, signature: String| ExternalTool {
        name: format!("mcp.db.{name}"),
        server: "db".into(),
        tool: name.into(),
        signature,
        description: String::new(),
        allow: false,
        server_allow: false,
        read_only: false,
        destructive: false,
    };
    let long = format!("long({})", "a".repeat(3_900));
    e.node
        .set_external_tools(vec![
            tool("long", long.clone()),
            tool("next", "next()".into()),
        ])
        .unwrap();
    let o = with_result_limit(4_000, || e.ok1("t", "tools.list", json!({"server": "db"})));
    assert!(o.body.contains(&long), "{}", o.body);
    assert!(o.body.contains("\"offset\": 1"), "{}", o.body);
    assert!(!o.body.contains("next()"), "{}", o.body);
}

/// A folder somebody else makes while Galamay is about to make it is not
/// Galamay's: the call fails and takes back only what it made itself.
#[test]
fn a_last_folder_somebody_else_made_meanwhile_is_not_claimed() {
    let (e, slot) = meddled(false);
    let last = e.sp("a/b");
    at(&slot, Checkpoint::Pending, move || {
        fs::create_dir_all(last).unwrap();
    });
    let o = e.run1("t", "fs.mkdir", json!({"path": e.p("a/b")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("Could not create"), "{}", o.body);
    assert!(e.sp("a/b").is_dir());
}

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
    journal_edited(
        e,
        &format!(
            "CREATE TRIGGER refuse BEFORE UPDATE ON journal WHEN {when}
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
        ),
    )
}

/// Runs `sql` on the journal. The node keeps its database to itself, so it is
/// closed for this.
fn journal_edited(e: Env, sql: &str) -> Env {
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
    db.execute_batch(sql).unwrap();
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

/// Holds a folder so that it can be looked at and deleted, but not listed.
#[cfg(windows)]
fn unlistable(dir: &std::path::Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0x4)
        .custom_flags(0x0200_0000)
        .open(dir)
        .unwrap()
}

#[cfg(windows)]
#[test]
fn a_folder_that_is_seen_but_not_listed_is_not_shown_as_empty() {
    let e = Env::new();
    fs::create_dir(e.sp("held")).unwrap();
    fs::write(e.sp("held/f"), "x").unwrap();
    let _held = unlistable(&e.sp("held"));
    let o = e.run1("t", "fs.list", json!({"path": e.p("held")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.starts_with("Could not list "), "{}", o.body);
}

/// Files brought by calls are held for a few calls only.
#[test]
fn only_the_files_of_the_newest_calls_are_held() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "x").unwrap();
    let calls: Vec<_> = (0..17)
        .map(|i| req(&format!("c{i}"), "fs.attach", json!({"path": e.p("f.txt")})))
        .collect();
    let out = e.run("t", &calls);
    assert!(out.iter().all(|o| o.status == Status::Ok));
    assert!(e.node.take_files("c0").is_empty());
    assert_eq!(e.node.take_files("c1").len(), 1);
    assert_eq!(e.node.take_files("c16").len(), 1);
}

#[test]
fn a_watch_is_not_started_by_the_node_itself() {
    let e = Env::new();
    let o = e.run1("t", "fs.watch", json!({"path": e.p("")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("Galamay's engine"), "{}", o.body);
}

#[test]
fn a_match_far_into_a_long_line_is_shown_from_near_the_match() {
    let e = Env::new();
    fs::write(e.sp("long.txt"), format!("{}needle", "a".repeat(5_000))).unwrap();
    fs::write(e.sp("empty.txt"), "").unwrap();
    // Too large to be searched.
    let big = fs::File::create(e.sp("big.txt")).unwrap();
    big.set_len(4 * 1024 * 1024 + 1).unwrap();
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(o.body.contains('…'), "{}", o.body);
    assert!(o.body.len() < 2_000, "{}", o.body);
}

/// A file dated before 1970 keeps its content through undo, though its date
/// cannot be written back.
#[test]
fn a_file_dated_before_1970_is_restored_by_undo() {
    let e = Env::new();
    fs::write(e.sp("old.txt"), "old").unwrap();
    let past = std::time::UNIX_EPOCH - std::time::Duration::from_secs(86_400);
    fs::File::options()
        .write(true)
        .open(e.sp("old.txt"))
        .unwrap()
        .set_modified(past)
        .unwrap();
    let write = json!({"path": e.p("old.txt"), "content": "new", "overwrite": true});
    e.ok1("t", "fs.write", write);
    let report = e.node.undo("t", None).unwrap();
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    assert_eq!(fs::read_to_string(e.sp("old.txt")).unwrap(), "old");
}

#[test]
fn a_read_only_file_is_said_to_be_read_only() {
    let e = Env::new();
    fs::write(e.sp("fixed.txt"), "x").unwrap();
    let mut perms = fs::metadata(e.sp("fixed.txt")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(e.sp("fixed.txt"), perms).unwrap();
    let o = e.ok1("t", "fs.stat", json!({"path": e.p("fixed.txt")}));
    assert!(o.body.contains("read-only: yes"), "{}", o.body);
}

#[test]
fn a_new_file_whose_folder_is_gone_is_not_written_elsewhere() {
    let (e, slot) = meddled(false);
    fs::create_dir(e.sp("d")).unwrap();
    let dir = e.sp("d");
    at(&slot, Checkpoint::Pending, move || {
        fs::remove_dir(dir).unwrap();
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("d/new"), "content": "x"}),
    );
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("Nothing was changed"), "{}", o.body);
    assert!(!e.sp("d").exists());
}

#[test]
fn a_file_whose_old_content_has_no_place_in_the_store_is_not_replaced() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "old").unwrap();
    let blob = blob_of(&e, "old");
    fs::write(blob.parent().unwrap(), "in the way").unwrap();
    let write = json!({"path": e.p("f.txt"), "content": "new", "overwrite": true});
    let o = e.run1("t", "fs.write", write);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("nothing was changed"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("f.txt")).unwrap(), "old");
}

/// A move to another drive copies and then removes. When the original cannot
/// be removed whole, what was removed is put back; when the copy cannot be
/// taken away then, the answer says that the item is at both places.
#[cfg(windows)]
#[test]
fn a_move_to_another_drive_that_cannot_remove_the_original_is_taken_back() {
    for copy_stays in [false, true] {
        let (e, slot) = meddled(true);
        fs::create_dir_all(e.sp("from/sub")).unwrap();
        fs::write(e.sp("from/a"), "a").unwrap();
        fs::write(e.sp("from/sub/b"), "b").unwrap();
        let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
        let (keep, src, dst) = (held.clone(), e.sp("from"), e.sp("to"));
        let again = slot.clone();
        at(&slot, Checkpoint::Copied, move || {
            keep.lock().unwrap().push(unlistable(&src.join("sub")));
            if copy_stays {
                let keep = keep.clone();
                at(&again, Checkpoint::TakingBack, move || {
                    keep.lock().unwrap().push(unlistable(&dst.join("sub")));
                });
            }
        });
        let args = json!({"from": e.p("from"), "to": e.p("to")});
        let o = e.run1("t", "fs.move", args);
        held.lock().unwrap().clear();
        assert_eq!(o.status, Status::Error, "{}", o.body);
        assert!(o.body.contains("put back"), "{}", o.body);
        assert_eq!(fs::read_to_string(e.sp("from/a")).unwrap(), "a");
        assert_eq!(fs::read_to_string(e.sp("from/sub/b")).unwrap(), "b");
        assert_eq!(o.body.contains("both places"), copy_stays, "{}", o.body);
        assert_eq!(e.sp("to").exists(), copy_stays, "{}", o.body);
    }
}

#[test]
fn a_search_of_very_many_files_stops_and_says_so() {
    let e = Env::new();
    for d in 0..21 {
        let dir = e.sp(&format!("d{d:02}"));
        fs::create_dir(&dir).unwrap();
        for f in 0..1_000 {
            fs::File::create(dir.join(format!("f{f:03}"))).unwrap();
        }
    }
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(o.body.contains("20,000"), "{}", o.body);
}

/// The journal is read with care: a time it cannot mean and a name no saved
/// version can have.
#[test]
fn a_damaged_step_is_undone_as_far_as_it_can_be() {
    for (damage, restored) in [
        ("'$.old_mtime_ns', -5", true),
        ("'$.old_blob', 'zz'", false),
    ] {
        let e = Env::new();
        fs::write(e.sp("f.txt"), "old").unwrap();
        let write = json!({"path": e.p("f.txt"), "content": "new", "overwrite": true});
        e.ok1("t", "fs.write", write);
        let e = journal_edited(
            e,
            &format!("UPDATE journal SET data = json_set(data, {damage})"),
        );
        let report = e.node.undo("t", None).unwrap();
        assert_eq!(report.failed.is_empty(), restored, "{:?}", report.failed);
        let now = fs::read_to_string(e.sp("f.txt")).unwrap();
        assert_eq!(now, if restored { "old" } else { "new" });
    }
}

#[test]
fn a_match_at_the_start_of_a_long_line_is_shown_from_the_start() {
    let e = Env::new();
    fs::write(e.sp("long.txt"), format!("needle{}", "a".repeat(5_000))).unwrap();
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "needle"}));
    assert!(
        o.body.contains(":needleaaa") || o.body.contains(" needleaaa"),
        "{}",
        o.body
    );
    assert!(o.body.contains('…'), "{}", o.body);
}

/// A folder that Windows lets one look at but not list.
#[cfg(windows)]
#[test]
fn a_folder_that_may_not_be_listed_is_not_shown_as_empty() {
    let e = Env::new();
    fs::create_dir(e.sp("closed")).unwrap();
    fs::write(e.sp("closed/f"), "x").unwrap();
    let acl = |args: &[&str]| {
        std::process::Command::new("icacls")
            .arg(e.sp("closed"))
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !acl(&["/deny", "*S-1-1-0:(RD)"]) {
        skip("icacls could not set the rule");
        return;
    }
    let o = e.run1("t", "fs.list", json!({"path": e.p("closed")}));
    // Put the right back before anything can fail.
    acl(&["/remove:d", "*S-1-1-0"]);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.starts_with("Could not list "), "{}", o.body);
}

/// A name the system does not take is refused before anything is made: no
/// entry and no temporary file is left.
#[test]
fn a_name_that_is_too_long_fails_and_leaves_nothing() {
    let e = Env::new();
    std::fs::write(e.sp("f"), "x").unwrap();
    let long = "n".repeat(300);
    for (tool, args) in [
        ("fs.mkdir", json!({"path": e.p(&long)})),
        ("fs.write", json!({"path": e.p(&long), "content": "c"})),
        ("fs.copy", json!({"from": e.p("f"), "to": e.p(&long)})),
        ("fs.move", json!({"from": e.p("f"), "to": e.p(&long)})),
    ] {
        let o = e.run1("t", tool, args);
        assert_eq!(o.status, Status::Blocked, "{tool}: {}", o.body);
        assert!(o.body.contains("could not check"), "{tool}: {}", o.body);
        let names: Vec<_> = std::fs::read_dir(e.sp(""))
            .unwrap()
            .map(|x| x.unwrap().file_name())
            .collect();
        assert_eq!(names, ["f"], "{tool}: {}", o.body);
    }
}

/// A byte that belongs to no character is found where it is, also far into a
/// file: the page is not shown as text.
#[test]
fn a_stray_byte_far_into_a_file_is_not_read_as_text() {
    let e = Env::new();
    let mut data = vec![b'a'; 9_000];
    // Also one more than the character before it takes.
    data.extend([0xc3, 0xa9, 0x80]);
    data.extend(vec![b'a'; 9_000]);
    std::fs::write(e.sp("f.txt"), data).unwrap();
    for offset in [9_002, 8_000] {
        let o = e.run1(
            "t",
            "fs.read",
            json!({"path": e.p("f.txt"), "offset": offset}),
        );
        assert_eq!(o.status, Status::Error, "{offset}: {}", o.body);
        assert!(
            o.body.contains("is not a UTF-8 text file"),
            "{offset}: {}",
            o.body
        );
        assert!(!o.body.contains("aaaa"), "{offset}: {}", o.body);
    }
}

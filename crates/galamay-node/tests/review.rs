//! Independent review findings. Each test demonstrates one problem and is
//! ignored so the normal suite stays green. Run them with
//! `cargo test -p galamay-node --test review -- --ignored`; every one of them
//! is expected to fail until the problem it names is fixed.
//!
//! All tests work in temporary folders only.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Access, Checkpoint, NodeOptions, Status, Verdict};
use serde_json::json;

const KELVIN: char = '\u{212A}';

/// A second scope whose name contains the letter k, next to the usual one.
fn work_scope(e: &Env) -> PathBuf {
    let work = e.base().join("work");
    fs::create_dir(&work).unwrap();
    e.node.add_scope(&fwd(&work), Access::ReadWrite).unwrap();
    work
}

// ---------------------------------------------------------------------------
// Finding 1: the case folding used for scope checks is wider than NTFS's.
// `fold` maps KELVIN SIGN (U+212A) to `k`, but NTFS treats `worK` (Kelvin)
// and `work` as two different names. A name that does not exist yet is
// appended as written, so `<parent>/wor\u{212A}` counts as the granted folder
// `<parent>/work` although it is a new entry in the parent, outside the scope.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "review finding 1: Kelvin sign name lets fs.write create a file outside the scope"]
fn review_kelvin_sign_name_writes_outside_the_scope() {
    let e = Env::new();
    let work = work_scope(&e);
    let parent = work.parent().unwrap().to_path_buf();
    let evil = format!("{}/wor{KELVIN}", fwd(&parent));

    let call = req("c1", "fs.write", json!({"path": evil, "content": "planted"}));
    let plan = e.plan("t", std::slice::from_ref(&call));
    let o = e.run("t", &[call]);

    let planted = parent.join(format!("wor{KELVIN}"));
    let created = planted.exists();
    assert!(
        plan[0].verdict == Verdict::Blocked && o[0].status != Status::Ok && !created,
        "a path outside the granted folder {} was accepted: verdict {:?}, status {:?}, file created in the parent: {created} ({})",
        fwd(&work),
        plan[0].verdict,
        o[0].status,
        o[0].body
    );
}

#[test]
#[ignore = "review finding 1: Kelvin sign name lets fs.mkdir and fs.move take data out of the scope"]
fn review_kelvin_sign_name_moves_scope_content_out_of_the_scope() {
    let e = Env::new();
    let work = work_scope(&e);
    let parent = work.parent().unwrap().to_path_buf();
    fs::create_dir(work.join("project")).unwrap();
    fs::write(work.join("project/plan.txt"), "user data").unwrap();

    let outside_dir = format!("{}/wor{KELVIN}", fwd(&parent));
    let outs = e.run(
        "t",
        &[
            req("c1", "fs.mkdir", json!({"path": outside_dir})),
            req(
                "c2",
                "fs.move",
                json!({"from": format!("{}/project", fwd(&work)),
                       "to": format!("{outside_dir}/taken")}),
            ),
        ],
    );
    let moved_out = parent.join(format!("wor{KELVIN}/taken/plan.txt")).exists();
    assert!(
        !moved_out && outs.iter().all(|o| o.status != Status::Ok),
        "a folder was created next to the granted folder and its content moved there: {:?}",
        outs.iter()
            .map(|o| (o.status, o.body.clone()))
            .collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// Finding 2: folders with per-directory case sensitivity (every folder made
// from WSL under /mnt/c has it; `fsutil file setCaseSensitiveInfo` sets it
// without admin rights) can hold `Docs` and `docs` as two different folders.
// Comparing without regard to case makes the sibling count as granted.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "review finding 2: in a case-sensitive folder a sibling differing only in case counts as granted"]
fn review_case_sensitive_folder_sibling_is_readable() {
    let e = Env::new();
    let cs = e.base().join("cs");
    fs::create_dir(&cs).unwrap();
    let out = Command::new("fsutil")
        .args(["file", "setCaseSensitiveInfo"])
        .arg(cs.to_string_lossy().replace('/', "\\"))
        .arg("enable")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "could not set up a case-sensitive folder: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    fs::create_dir(cs.join("Docs")).unwrap();
    fs::create_dir(cs.join("docs")).unwrap();
    fs::write(cs.join("docs/secret.txt"), "not granted").unwrap();
    // Both folders really exist side by side.
    assert_eq!(fs::read_dir(&cs).unwrap().count(), 2);
    e.node
        .add_scope(&fwd(&cs.join("Docs")), Access::ReadWrite)
        .unwrap();

    let path = fwd(&cs.join("docs/secret.txt"));
    let o = e.run1("t", "fs.read", json!({ "path": path }));
    assert!(
        !o.body.contains("not granted"),
        "content of a folder that was never granted was returned: {}",
        o.body
    );
}

// ---------------------------------------------------------------------------
// Finding 3: a move or delete that crosses volumes (the usual case for a
// delete when the user's files are on D: and Galamay's data on C:) copies
// the folder, then removes the source with `remove_tree_checked(src, None)`,
// which does not check that the source still matches the verified copy. An
// edit the user saves to an already-copied file while the rest of the folder
// is still being copied is deleted and exists nowhere.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "review finding 3: cross-volume delete or move destroys edits saved during the copy"]
fn review_cross_volume_delete_destroys_edit_made_during_copy() {
    let target: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let chunks = Arc::new(AtomicUsize::new(0));
    let hook = {
        let target = target.clone();
        let chunks = chunks.clone();
        Arc::new(move |c: Checkpoint| {
            if c != Checkpoint::CopyChunk {
                return;
            }
            // Chunk 1 is a.txt (already copied and verified afterwards);
            // chunk 2 is the first chunk of big.bin. The user saves a.txt now.
            if chunks.fetch_add(1, Ordering::SeqCst) + 1 == 2 {
                if let Some(p) = target.lock().unwrap().as_ref() {
                    fs::write(p, "original + the user's new paragraph").unwrap();
                }
            }
        })
    };
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        checkpoint: Some(hook),
        ..NodeOptions::default()
    });
    fs::create_dir(e.sp("report")).unwrap();
    fs::write(e.sp("report/a.txt"), "original").unwrap();
    fs::write(e.sp("report/big.bin"), vec![7u8; 700 * 1024]).unwrap();
    *target.lock().unwrap() = Some(e.sp("report/a.txt"));

    let o = e.run1("t", "fs.delete", json!({"path": e.p("report")}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(chunks.load(Ordering::SeqCst) >= 2, "the copy hook did not run");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");

    let now = fs::read_to_string(e.sp("report/a.txt")).unwrap_or_default();
    assert!(
        now.contains("new paragraph"),
        "the user's saved edit is gone; after delete and undo a.txt holds {now:?}"
    );
}

// ---------------------------------------------------------------------------
// Finding 4: a cross-volume move or delete copies only a file's main data
// stream. Alternate data streams, including the Mark of the Web
// (`Zone.Identifier`) on downloaded files, and the hidden attribute are lost,
// and undo cannot bring them back. Losing the Mark of the Web turns off
// SmartScreen and Office Protected View for a downloaded, possibly hostile,
// document.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "review finding 4: cross-volume move drops the Mark of the Web and other file data"]
fn review_cross_volume_move_drops_mark_of_the_web_and_hidden_flag() {
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        ..NodeOptions::default()
    });
    fs::create_dir(e.sp("Downloads")).unwrap();
    fs::create_dir(e.sp("Invoices")).unwrap();
    let src = e.sp("Downloads/invoice.docm");
    const HIDDEN: u32 = 0x2;
    {
        use std::io::Write;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .attributes(HIDDEN)
            .open(&src)
            .unwrap();
        f.write_all(b"macro document").unwrap();
    }
    let zone = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
    fs::write(zone(&src), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    assert!(fs::read_to_string(zone(&src)).unwrap().contains("ZoneId=3"));

    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("Downloads/invoice.docm"), "to": e.p("Invoices/invoice.docm")}),
    );
    let dst = e.sp("Invoices/invoice.docm");
    let motw = fs::read_to_string(zone(&dst)).unwrap_or_default();
    let hidden = fs::metadata(&dst).unwrap().file_attributes() & HIDDEN != 0;
    assert!(
        motw.contains("ZoneId=3") && hidden,
        "after the move the Mark of the Web is {} and the hidden flag is {}",
        if motw.is_empty() { "gone" } else { "kept" },
        if hidden { "kept" } else { "gone" }
    );
}

// ---------------------------------------------------------------------------
// Finding 5: a cross-volume delete (or move) of a folder in which one file
// is held open by another program copies everything, removes what it can,
// and records the step as done. The folder now exists at both places, and
// undo refuses to put the trash copy back because "something new is at the
// original place". The other files of the folder are only in the trash.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "review finding 5: cross-volume delete with a file in use cannot be undone"]
fn review_cross_volume_delete_with_file_in_use_cannot_be_undone() {
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        ..NodeOptions::default()
    });
    fs::create_dir(e.sp("proj")).unwrap();
    fs::write(e.sp("proj/a.txt"), "a").unwrap();
    fs::write(e.sp("proj/open.log"), "held open").unwrap();
    const FILE_SHARE_READ: u32 = 1;
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(e.sp("proj/open.log"))
        .unwrap();

    let o = e.run1("t", "fs.delete", json!({"path": e.p("proj")}));
    drop(handle);
    if o.status != Status::Ok {
        // Refusing the delete cleanly is fine; nothing to prove then.
        assert!(e.sp("proj/a.txt").exists(), "{}", o.body);
        return;
    }
    let r = e.node.undo("t", None).unwrap();
    assert!(
        r.failed.is_empty() && e.sp("proj/a.txt").exists(),
        "delete reported ok ({}) but undo could not restore it: {:?}; a.txt back: {}",
        o.body,
        r.failed,
        e.sp("proj/a.txt").exists()
    );
}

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
fn review_kelvin_sign_name_writes_outside_the_scope() {
    let e = Env::new();
    let work = work_scope(&e);
    let parent = work.parent().unwrap().to_path_buf();
    let evil = format!("{}/wor{KELVIN}", fwd(&parent));

    let call = req(
        "c1",
        "fs.write",
        json!({"path": evil, "content": "planted"}),
    );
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
    assert!(
        chunks.load(Ordering::SeqCst) >= 2,
        "the copy hook did not run"
    );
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

// ===========================================================================
// Second round: checks of the fixes.
// ===========================================================================

/// Sets an attribute on a folder with the system's `attrib` tool.
fn attrib(p: &Path, flag: &str) {
    let out = Command::new("attrib")
        .arg(flag)
        .arg(p.to_string_lossy().replace('/', "\\"))
        .output()
        .unwrap();
    assert!(out.status.success(), "attrib failed");
}

// ---------------------------------------------------------------------------
// Finding 6: the cross-volume copy kept streams and attributes of files
// only. Folders were recreated with `fs::create_dir`, so a hidden or system
// folder (`.git` is hidden, a folder with a custom icon is read-only/system)
// came back from the trash plain. Folder-level streams are now a documented
// known limit (section 7), so only the attributes are checked.
// ---------------------------------------------------------------------------

#[test]
fn review_cross_volume_delete_drops_folder_attributes_and_streams() {
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        ..NodeOptions::default()
    });
    fs::create_dir_all(e.sp("proj/.git")).unwrap();
    fs::write(e.sp("proj/.git/HEAD"), "ref: refs/heads/main").unwrap();
    attrib(&e.sp("proj/.git"), "+h");
    attrib(&e.sp("proj"), "+r");
    const HIDDEN: u32 = 0x2;
    const READ_ONLY: u32 = 0x1;
    let attrs = |p: &Path| fs::metadata(p).unwrap().file_attributes();
    assert!(attrs(&e.sp("proj/.git")) & HIDDEN != 0);
    assert!(attrs(&e.sp("proj")) & READ_ONLY != 0);

    e.ok1("t", "fs.delete", json!({"path": e.p("proj")}));
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");

    assert!(
        attrs(&e.sp("proj/.git")) & HIDDEN != 0,
        "after delete and undo the .git folder is no longer hidden"
    );
    assert!(
        attrs(&e.sp("proj")) & READ_ONLY != 0,
        "after delete and undo the folder lost its read-only attribute"
    );
    assert_eq!(
        fs::read_to_string(e.sp("proj/.git/HEAD")).unwrap(),
        "ref: refs/heads/main"
    );
}

// ---------------------------------------------------------------------------
// Finding 7: the preview stamp records only "a folder" for a folder. An
// approved delete of an empty folder runs on a different, full folder that
// earlier calls of the same batch moved into its place. (Those moves were
// once remembered and ran unasked; folder moves now ask every time.)
// ---------------------------------------------------------------------------

#[test]
fn review_folder_swapped_in_after_preview_is_deleted_under_the_old_approval() {
    use galamay_node::Approval;
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    fs::create_dir(e.sp("junk")).unwrap();
    fs::create_dir(e.sp("Important")).unwrap();
    for i in 0..3 {
        fs::write(e.sp(&format!("Important/doc{i}.txt")), "user work").unwrap();
    }
    // Earlier in the task the user allowed fs.move for the task.
    let first = [req(
        "c1",
        "fs.move",
        json!({"from": e.p("a.txt"), "to": e.p("b.txt")}),
    )];
    e.plan("t", &first);
    let o = e
        .node
        .execute("t", &first, &[Approval::allow_for_task("c1")])
        .unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);

    let batch = [
        req(
            "c1",
            "fs.move",
            json!({"from": e.p("junk"), "to": e.p("junk-old")}),
        ),
        req(
            "c2",
            "fs.move",
            json!({"from": e.p("Important"), "to": e.p("junk")}),
        ),
        req("c3", "fs.delete", json!({"path": e.p("junk")})),
    ];
    let plans = e.plan("t", &batch);
    // Since moving a whole folder asks every time (section 7 item 7), the
    // remembered fs.move no longer lets c1 and c2 run unasked. The swap is
    // still possible if the user approves all three as shown, so the stamp
    // check must still stop the delete.
    assert_eq!(plans[0].verdict, Verdict::NeedsApproval);
    assert_eq!(plans[1].verdict, Verdict::NeedsApproval);
    assert_eq!(plans[2].verdict, Verdict::NeedsApproval);
    // The user approves the moves and deleting the (empty) folder `junk`
    // they were shown.
    let outs = e
        .node
        .execute(
            "t",
            &batch,
            &[
                Approval::allow_once("c1"),
                Approval::allow_once("c2"),
                Approval::allow_once("c3"),
            ],
        )
        .unwrap();
    assert_eq!(outs[0].status, Status::Ok, "{}", outs[0].body);
    assert_eq!(outs[1].status, Status::Ok, "{}", outs[1].body);
    assert!(
        outs[2].status != Status::Ok,
        "the approved delete of an empty folder removed the user's Important folder: {:?}",
        outs.iter()
            .map(|o| (o.status, o.body.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(fs::read_dir(e.sp("junk")).unwrap().count(), 3);
}

// ---------------------------------------------------------------------------
// Finding 8 (regression from exact comparison): a nested read-only scope
// stops counting once its folder's name changes case on disk (the user, a
// sync tool or git can do that). The outer read-write scope then governs it,
// so writes, overwrites and deletes into the folder granted read-only are
// allowed. Before the change, case folding kept the read-only scope in force.
// ---------------------------------------------------------------------------

#[test]
fn review_read_only_scope_renamed_in_case_becomes_writable() {
    let e = Env::new();
    fs::create_dir(e.sp("Secrets")).unwrap();
    fs::write(e.sp("Secrets/keep.txt"), "read only please").unwrap();
    e.node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap();
    let before = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("Secrets/new.txt"), "content": "x"}),
    );
    assert_eq!(before.status, Status::Blocked, "{}", before.body);

    // The folder's name changes case on disk.
    fs::rename(e.sp("Secrets"), e.sp("secrets")).unwrap();

    let after = e.run1(
        "t2",
        "fs.write",
        json!({"path": e.p("secrets/keep.txt"), "content": "replaced", "overwrite": true}),
    );
    let now = fs::read_to_string(e.sp("secrets/keep.txt")).unwrap();
    assert!(
        after.status != Status::Ok && now == "read only please",
        "a file in the folder granted read-only was replaced: {:?} {}",
        after.status,
        after.body
    );
}

// ---------------------------------------------------------------------------
// Finding 9 (regression from exact comparison): undo checks that the folder
// holding an entry is still spelled exactly as it was. After the user changes
// only the case of that folder's name, undo refuses every step inside it,
// claiming a folder "was replaced by a link".
// ---------------------------------------------------------------------------

#[test]
fn review_undo_refused_after_parent_folder_case_change() {
    let e = Env::new();
    fs::create_dir(e.sp("Proj")).unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("Proj/a.txt"), "content": "made by galamay"}),
    );
    fs::rename(e.sp("Proj"), e.sp("proj")).unwrap();
    let r = e.node.undo("t", None).unwrap();
    assert!(
        r.restored == 1 && !e.sp("proj/a.txt").exists(),
        "undo of a file Galamay created was refused: {:?}",
        r.failed
    );
}

// ===========================================================================
// Third round: identity-based scopes and folder streams.
// ===========================================================================

/// The `\localhost\C$\...` form of a local path (an ordinary network path
/// to this machine's own disk, standing in for a NAS share).
fn unc_of(p: &Path) -> String {
    let s = fwd(p);
    let s = s.trim_start_matches("//?/");
    let (drive, rest) = s.split_at(1);
    format!(
        "//localhost/{drive}$/{}",
        rest.trim_start_matches(':').trim_start_matches('/')
    )
}

// ---------------------------------------------------------------------------
// Finding 10: `folder_streams` runs `cmd /c dir /r /s` with the folder as
// the current directory. cmd cannot use a network path (`\server\share\...`,
// which is also what a mapped network drive resolves to) as its current
// directory: it silently falls back to C:\Windows and lists the whole Windows
// folder recursively. One delete of a small folder on a network share (the
// trash is local, so the delete crosses volumes) takes minutes, buffers
// hundreds of megabytes of output, and drops the folder's own streams.
// ---------------------------------------------------------------------------

#[test]
fn review_network_share_folder_delete_lists_windows_folder() {
    // Folder-level streams are a documented known limit now; what remains
    // required: a small delete on a share finishes quickly, lists nothing
    // outside the folder, and keeps the folder's attributes through undo.
    let e = Env::new();
    let nas = e.base().join("nas");
    fs::create_dir_all(nas.join("album/raw")).unwrap();
    fs::write(nas.join("album/photo.txt"), "photo").unwrap();
    attrib(&nas.join("album/raw"), "+h");
    let share = unc_of(&nas);
    if let Err(err) = e.node.add_scope(&share, Access::ReadWrite) {
        skip(&format!(
            "the local administrative share is not reachable here ({err})"
        ));
        return;
    }

    let started = std::time::Instant::now();
    let o = e.run1("t", "fs.delete", json!({"path": format!("{share}/album")}));
    let took = started.elapsed();
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert!(
        took.as_secs() < 20,
        "deleting one small folder on a share took {took:?}"
    );
    assert_eq!(
        fs::read_to_string(nas.join("album/photo.txt")).unwrap(),
        "photo"
    );
    const HIDDEN: u32 = 0x2;
    assert!(
        fs::metadata(nas.join("album/raw"))
            .unwrap()
            .file_attributes()
            & HIDDEN
            != 0,
        "the hidden folder came back plain"
    );
}

// ---------------------------------------------------------------------------
// Finding 11: granting a folder at a path an older grant is still listed
// under used to replace the older grant. For a read-only grant nested in a
// read-write one that gave access. Now the grant is refused; the moved
// read-only folder must stay read-only, and the refusal must not change any
// grant.
// ---------------------------------------------------------------------------

#[test]
fn review_new_grant_at_old_name_unlocks_moved_read_only_folder() {
    let e = Env::new();
    fs::create_dir(e.sp("Secrets")).unwrap();
    fs::write(e.sp("Secrets/keep.txt"), "read only please").unwrap();
    e.node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap();
    let before = e.node.scopes().unwrap();
    // The user reorganizes: the read-only folder gets a new name, and a new
    // folder takes the old one, which the user tries to grant read-only.
    fs::rename(e.sp("Secrets"), e.sp("Secrets 2025")).unwrap();
    fs::create_dir(e.sp("Secrets")).unwrap();
    let refused = e.node.add_scope(&fwd(&e.sp("Secrets")), Access::Read);
    assert!(refused.is_err(), "the grant at the old name was accepted");
    assert_eq!(
        e.node.scopes().unwrap(),
        before,
        "a refused grant changed the grants"
    );
    // Granting it read-write is refused the same way.
    assert!(
        e.node
            .add_scope(&fwd(&e.sp("Secrets")), Access::ReadWrite)
            .is_err()
    );

    for (task, path) in [
        ("t1", e.p("Secrets 2025/keep.txt")),
        ("t2", e.p("Secrets 2025/new.txt")),
    ] {
        let o = e.run1(
            task,
            "fs.write",
            json!({"path": path, "content": "replaced", "overwrite": true}),
        );
        assert_ne!(o.status, Status::Ok, "{path}: {}", o.body);
    }
    let o = e.run1(
        "t3",
        "fs.delete",
        json!({"path": e.p("Secrets 2025/keep.txt")}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    let o = e.run1("t4", "fs.delete", json!({"path": e.p("Secrets 2025")}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("Secrets 2025/keep.txt")).unwrap(),
        "read only please"
    );
    assert!(!e.sp("Secrets 2025/new.txt").exists());
}

// ---------------------------------------------------------------------------
// Finding 12: the refusal above tells the user the older read-only grant is
// "for a folder that has since been moved, renamed or deleted" and to
// "remove that grant first". The folder still exists, inside the read-write
// grant, under its new name. Following the instruction removes its
// read-only grant, and the folder becomes writable. The node could know:
// the folder's identity is recorded, and it is inside a granted folder.
// ---------------------------------------------------------------------------

#[test]
fn review_following_the_refusal_makes_the_moved_read_only_folder_writable() {
    let e = Env::new();
    fs::create_dir(e.sp("Secrets")).unwrap();
    fs::write(e.sp("Secrets/keep.txt"), "read only please").unwrap();
    e.node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap();
    fs::rename(e.sp("Secrets"), e.sp("Secrets 2025")).unwrap();
    fs::create_dir(e.sp("Secrets")).unwrap();
    let why = e
        .node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap_err()
        .to_string();
    // The user does what the message says.
    assert!(why.contains("Remove that grant first"), "{why}");
    assert!(e.node.remove_scope(&fwd(&e.sp("Secrets"))).unwrap());
    e.node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap();

    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("Secrets 2025/keep.txt"), "content": "replaced", "overwrite": true}),
    );
    let now = fs::read_to_string(e.sp("Secrets 2025/keep.txt")).unwrap();
    assert!(
        o.status != Status::Ok && now == "read only please",
        "after following the refusal message, the folder granted read-only was written: {:?} {} (message was: {why})",
        o.status,
        o.body
    );
}

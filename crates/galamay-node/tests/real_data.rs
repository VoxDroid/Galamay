//! Real-data tests: a realistic downloads folder in a temporary directory,
//! organized end to end the way an AI would, then undone.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use galamay_node::{Access, Request, Status};
use serde_json::json;

const EXTS: &[(&str, &str)] = &[
    ("pdf", "Documents"),
    ("docx", "Documents"),
    ("txt", "Documents"),
    ("md", "Documents"),
    ("jpg", "Images"),
    ("JPG", "Images"),
    ("png", "Images"),
    ("gif", "Images"),
    ("zip", "Archives"),
    ("7z", "Archives"),
    ("mp3", "Music"),
    ("flac", "Music"),
    ("mp4", "Video"),
    ("exe", "Other"),
    ("iso", "Other"),
];

const NAMES: &[&str] = &[
    "report",
    "Rechnung März",
    "日本語のファイル",
    "Ελληνικά",
    "emoji \u{1F600} party",
    "family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
    "naïve café",
    "spaces   and  tabs",
    "UPPER lower",
    "a.b.c",
    "x",
    "very-long-name-very-long-name-very-long-name-very-long-name-very-long-name",
];

fn category(name: &str) -> &'static str {
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    EXTS.iter()
        .find(|(e, _)| *e == ext)
        .map(|(_, c)| *c)
        .unwrap_or("Other")
}

fn content_for(i: usize) -> Vec<u8> {
    match i % 5 {
        0 => Vec::new(),                                              // zero-byte files
        1 => format!("text file number {i}\n").into_bytes(),          // small text
        2 => (0..(i * 37 % 4096)).map(|b| (b % 256) as u8).collect(), // binary
        3 => "ünïcødé \u{1F600}\n".repeat(i % 50 + 1).into_bytes(),
        _ => vec![b'z'; 1000 + i],
    }
}

struct Downloads {
    root: PathBuf,
    files: Vec<String>,
    long_file: PathBuf,
    read_only: String,
}

/// Builds a downloads folder with a few hundred mixed files.
fn build(root: &Path) -> Downloads {
    fs::create_dir_all(root).unwrap();
    let mut files = Vec::new();
    let mut i = 0usize;
    'outer: for n in NAMES {
        for (ext, _) in EXTS {
            let name = format!("{n} {i}.{ext}");
            fs::write(root.join(&name), content_for(i)).unwrap();
            files.push(name);
            i += 1;
            if files.len() >= 170 {
                break 'outer;
            }
        }
    }
    for k in 0..120 {
        let name = format!("download ({k}).{}", EXTS[k % EXTS.len()].0);
        fs::write(root.join(&name), content_for(k + 1000)).unwrap();
        files.push(name);
    }
    // A multi-megabyte file.
    let big = "big video.mp4".to_string();
    fs::write(root.join(&big), vec![0xAB; 6 * 1024 * 1024]).unwrap();
    files.push(big);
    // A read-only file.
    let read_only = "do not touch.pdf".to_string();
    fs::write(root.join(&read_only), b"read only").unwrap();
    let mut perms = fs::metadata(root.join(&read_only)).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(root.join(&read_only), perms).unwrap();
    files.push(read_only.clone());
    // Empty folders and a folder with names differing only by case.
    fs::create_dir_all(root.join("empty one")).unwrap();
    fs::create_dir_all(root.join("empty two/nested empty")).unwrap();
    fs::create_dir_all(root.join("Old")).unwrap();
    fs::write(root.join("Old/Invoice.pdf"), b"old invoice").unwrap();
    // A path longer than 260 characters.
    let mut deep = root.join("deep");
    while deep.to_string_lossy().len() < 300 {
        deep = deep.join("a-rather-long-folder-name-for-testing");
    }
    fs::create_dir_all(&deep).unwrap();
    let long_file = deep.join("buried treasure.txt");
    fs::write(&long_file, b"found me").unwrap();
    assert!(long_file.to_string_lossy().len() > 260);
    Downloads {
        root: root.to_path_buf(),
        files,
        long_file,
        read_only,
    }
}

/// Runs calls in batches of at most 50, approving everything, and returns
/// every outcome.
fn run_batches(e: &Env, task: &str, calls: Vec<Request>) -> Vec<galamay_node::Outcome> {
    let mut out = Vec::new();
    for chunk in calls.chunks(50) {
        out.extend(e.run(task, chunk));
    }
    out
}

#[test]
fn organize_a_downloads_folder_end_to_end_and_undo_it() {
    let e = Env::new();
    let dl = build(&e.sp("Downloads"));
    let d = |rel: &str| format!("{}/Downloads/{rel}", e.p(""));
    let before = snapshot(&dl.root);
    let total_entries = fs::read_dir(&dl.root).unwrap().count();
    assert!(dl.files.len() > 290, "{}", dl.files.len());

    // 1. Look around: list every page, stat and read a few files.
    let first = e.ok1("t", "fs.list", json!({"path": d("")}));
    assert!(
        first
            .body
            .contains(&format!("{total_entries} entries, sorted by name")),
        "{}",
        first.body.lines().next().unwrap()
    );
    // Follow the offsets each page gives, as the AI does.
    let mut listed = 0;
    let mut offset = Some(0u64);
    while let Some(at) = offset {
        let o = e.ok1("t", "fs.list", json!({"path": d(""), "offset": at}));
        assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
        listed += o.body.lines().skip(2).filter(|l| l.contains('\t')).count();
        offset = o.body.split_once("\"offset\": ").map(|(_, rest)| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap()
        });
    }
    assert_eq!(listed, total_entries);
    e.ok1("t", "fs.stat", json!({"path": d("big video.mp4")}));
    let txt = dl
        .files
        .iter()
        .find(|f| f.ends_with(".txt") && f.starts_with("report"))
        .unwrap();
    e.ok1("t", "fs.read", json!({"path": d(txt)}));
    let deep_rel = dl
        .long_file
        .strip_prefix(&dl.root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let o = e.ok1("t", "fs.read", json!({"path": d(&deep_rel)}));
    assert!(o.body.ends_with("found me"));

    // 2. Make the category folders.
    let cats = ["Documents", "Images", "Archives", "Music", "Video", "Other"];
    let mk: Vec<Request> = cats
        .iter()
        .enumerate()
        .map(|(i, c)| req(&format!("m{i}"), "fs.mkdir", json!({"path": d(c)})))
        .collect();
    assert!(
        run_batches(&e, "t", mk)
            .iter()
            .all(|o| o.status == Status::Ok)
    );

    // 3. Move every file into its category, 50 calls per reply.
    let moves: Vec<Request> = dl
        .files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            req(
                &format!("v{i}"),
                "fs.move",
                json!({"from": d(f), "to": d(&format!("{}/{f}", category(f)))}),
            )
        })
        .collect();
    let outcomes = run_batches(&e, "t", moves);
    for o in &outcomes {
        assert_eq!(o.status, Status::Ok, "{}: {}", o.call_id, o.body);
    }
    // The read-only file is still read-only where it landed.
    assert!(
        fs::metadata(dl.root.join("Documents").join(&dl.read_only))
            .unwrap()
            .permissions()
            .readonly()
    );

    // 4. A file whose name differs only by case from one already there.
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": d("Old/Invoice.pdf"), "to": d("Documents/invoice.PDF")}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    if cfg!(any(windows, target_os = "macos")) {
        // On a case-insensitive disk "Invoice.pdf" is the same name as
        // "invoice.PDF": the move must fail and keep the file that is there.
        fs::write(dl.root.join("INVOICE.pdf"), b"another invoice").unwrap();
        let o = e.run1(
            "t",
            "fs.move",
            json!({"from": d("INVOICE.pdf"), "to": d("Documents/Invoice.pdf")}),
        );
        assert_eq!(o.status, Status::Error, "{}", o.body);
        assert!(o.body.contains("already exists"));
        assert_eq!(
            fs::read(dl.root.join("Documents/invoice.PDF")).unwrap(),
            b"old invoice"
        );
        assert_eq!(
            fs::read(dl.root.join("INVOICE.pdf")).unwrap(),
            b"another invoice"
        );
        fs::remove_file(dl.root.join("INVOICE.pdf")).unwrap();
    }

    // 5. Move the buried long-path file out, and clean up the empty folders.
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": d(&deep_rel), "to": d("Documents/buried treasure.txt")}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let cleanup = vec![
        req("x1", "fs.delete", json!({"path": d("empty one")})),
        req("x2", "fs.delete", json!({"path": d("empty two")})),
        req("x3", "fs.delete", json!({"path": d("Old")})),
    ];
    assert!(
        run_batches(&e, "t", cleanup)
            .iter()
            .all(|o| o.status == Status::Ok)
    );

    // The result: only category folders and the deep folder remain on top.
    let mut top: Vec<String> = fs::read_dir(&dl.root)
        .unwrap()
        .map(|x| x.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    top.sort();
    let mut want: Vec<String> = cats.iter().map(|s| s.to_string()).collect();
    want.push("deep".into());
    want.sort();
    assert_eq!(top, want);
    let docs = fs::read_dir(dl.root.join("Documents")).unwrap().count();
    assert!(docs > 50, "{docs}");

    // 6. Undo the whole task: byte for byte what it was.
    let r = e.node.undo("t", None).unwrap();
    assert!(
        r.failed.is_empty(),
        "{:?}",
        &r.failed[..r.failed.len().min(5)]
    );
    let after = snapshot(&dl.root);
    assert_eq!(after.len(), before.len());
    for (k, v) in &before {
        assert_eq!(after.get(k), Some(v), "{k}");
    }
    assert!(
        fs::metadata(dl.root.join(&dl.read_only))
            .unwrap()
            .permissions()
            .readonly()
    );
    assert_no_temps(&e.scope);
    assert!(snapshot(&e.data.join("trash")).is_empty());
}

#[cfg(windows)]
#[test]
fn a_file_held_open_by_another_program_fails_cleanly_and_the_rest_is_skipped() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::write(e.sp("locked.docx"), b"locked").unwrap();
    fs::write(e.sp("free.docx"), b"free").unwrap();
    fs::create_dir(e.sp("Documents")).unwrap();
    // Open with no sharing at all, like an editor holding the file.
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(e.sp("locked.docx"))
        .unwrap();
    let calls = [
        req(
            "c1",
            "fs.move",
            json!({"from": e.p("locked.docx"), "to": e.p("Documents/locked.docx")}),
        ),
        req(
            "c2",
            "fs.move",
            json!({"from": e.p("free.docx"), "to": e.p("Documents/free.docx")}),
        ),
    ];
    let o = e.run("t", &calls);
    assert_eq!(o[0].status, Status::Error);
    assert!(
        o[0].body.contains("in use by another program"),
        "{}",
        o[0].body
    );
    assert_eq!(o[1].status, Status::Skipped);
    let o = e.run1("t", "fs.read", json!({"path": e.p("locked.docx")}));
    assert_eq!(o.status, Status::Error);
    let o = e.run1("t", "fs.delete", json!({"path": e.p("locked.docx")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    drop(handle);
    assert_eq!(fs::read(e.sp("locked.docx")).unwrap(), b"locked");
    assert!(!e.sp("Documents/locked.docx").exists());
    assert_no_temps(&e.scope);
    // Nothing in the journal is pending or done for the failed calls.
    let j = e.node.journal("t").unwrap();
    assert!(
        j.iter()
            .all(|s| s.status == galamay_node::StepStatus::Failed)
    );
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (0, 0));
}

#[test]
fn moves_and_deletes_to_another_real_volume() {
    // Set GALAMAY_TEST_OTHER_VOLUME to a folder on a different drive than the
    // system temp folder to run this with real cross-volume renames.
    let Some(other) = std::env::var_os("GALAMAY_TEST_OTHER_VOLUME") else {
        skip("GALAMAY_TEST_OTHER_VOLUME is not set, so no second volume to test against");
        return;
    };
    let other_tmp = tempfile::Builder::new()
        .prefix("galamay-xvol-")
        .tempdir_in(&other)
        .unwrap();
    let e = Env::new();
    let far = fs::canonicalize(other_tmp.path()).unwrap();
    let far_s = fwd(&far).trim_start_matches("//?/").to_string();
    e.node.add_scope(&far_s, Access::ReadWrite).unwrap();
    let build_tree = |root: &Path| {
        fs::create_dir_all(root.join("album/sub")).unwrap();
        fs::write(root.join("album/sub/a.jpg"), vec![1u8; 2 * 1024 * 1024]).unwrap();
        fs::write(root.join("album/b.txt"), b"b").unwrap();
        fs::write(root.join("single.bin"), vec![9u8; 100_000]).unwrap();
    };
    build_tree(&far);
    let before_far = snapshot(&far);
    let before_near = snapshot(&e.scope);
    // Far volume to the scope on the temp volume, and deletes on the far
    // volume (the trash lives on the temp volume).
    e.ok1(
        "t",
        "fs.move",
        json!({"from": format!("{far_s}/album"), "to": e.p("album")}),
    );
    e.ok1(
        "t",
        "fs.move",
        json!({"from": format!("{far_s}/single.bin"), "to": e.p("single.bin")}),
    );
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("single.bin"), "to": format!("{far_s}/single2.bin")}),
    );
    e.ok1(
        "t",
        "fs.delete",
        json!({"path": format!("{far_s}/single2.bin")}),
    );
    assert!(e.sp("album/sub/a.jpg").exists());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (4, 0), "{r:?}");
    assert_eq!(snapshot(&far), before_far);
    assert_eq!(snapshot(&e.scope), before_near);
    drop(e);
}

#[test]
fn reopening_after_a_large_task_reports_nothing_to_recover() {
    let e = Env::new();
    let dl = build(&e.sp("Downloads"));
    let calls: Vec<Request> = dl
        .files
        .iter()
        .take(40)
        .enumerate()
        .map(|(i, f)| {
            req(
                &format!("c{i}"),
                "fs.delete",
                json!({"path": format!("{}/Downloads/{f}", e.p(""))}),
            )
        })
        .collect();
    let out = e.run("t", &calls);
    assert!(out.iter().all(|o| o.status == Status::Ok));
    let (e, report) = e.reopen();
    assert!(report.is_empty());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 40);
}

/// An environment whose data folder and a second granted folder (returned
/// path) are on the volume named by `GALAMAY_TEST_OTHER_VOLUME`, or `None`.
fn real_far_env(opts: galamay_node::NodeOptions) -> Option<(Env, tempfile::TempDir, PathBuf)> {
    let Some((t, far)) = other_volume_tmp("galamay-xvol-") else {
        skip("GALAMAY_TEST_OTHER_VOLUME is not set, so no second volume to test against");
        return None;
    };
    let e = Env::with(opts);
    e.node.add_scope(&fwd(&far), Access::ReadWrite).unwrap();
    Some((e, t, far))
}

#[test]
fn real_cross_volume_moves_and_deletes_keep_attributes_and_file_streams() {
    let Some((e, _t, far)) = real_far_env(galamay_node::NodeOptions::default()) else {
        return;
    };
    let far_s = fwd(&far);
    fs::create_dir_all(e.sp("proj/.git/objects")).unwrap();
    fs::write(e.sp("proj/.git/HEAD"), "ref: refs/heads/main").unwrap();
    fs::write(e.sp("proj/report.docm"), "macro document").unwrap();
    fs::write(e.sp("proj/frozen.txt"), "do not edit").unwrap();
    fs::write(e.sp("lone.docm"), "another").unwrap();
    #[cfg(windows)]
    let (attrs, zone) = {
        use std::os::windows::fs::MetadataExt;
        let set = |p: &Path, flag: &str| {
            let out = std::process::Command::new("attrib")
                .arg(flag)
                .arg(p)
                .output()
                .unwrap();
            assert!(out.status.success());
        };
        set(&e.sp("proj/.git"), "+h");
        set(&e.sp("proj/frozen.txt"), "+r");
        set(&e.sp("lone.docm"), "+h");
        let zone = |p: &Path| PathBuf::from(format!("{}:Zone.Identifier", p.display()));
        for f in ["proj/report.docm", "lone.docm"] {
            fs::write(zone(&e.sp(f)), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        }
        let attrs = |p: &Path| fs::metadata(p).unwrap().file_attributes() & 0x7;
        (attrs, zone)
    };
    let before = snapshot(&e.scope);

    // Scope (temp volume) to the far folder, and back the other way; deletes
    // cross into the trash on the far volume.
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("proj"), "to": format!("{far_s}/proj")}),
    );
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("lone.docm"), "to": format!("{far_s}/lone.docm")}),
    );
    #[cfg(windows)]
    {
        assert_eq!(attrs(&far.join("proj/.git")) & 0x2, 0x2);
        assert_eq!(attrs(&far.join("proj/frozen.txt")) & 0x1, 0x1);
        assert_eq!(attrs(&far.join("lone.docm")) & 0x2, 0x2);
        for f in ["proj/report.docm", "lone.docm"] {
            assert!(
                fs::read_to_string(zone(&far.join(f)))
                    .unwrap()
                    .contains("ZoneId=3")
            );
        }
    }
    e.ok1(
        "t",
        "fs.move",
        json!({"from": format!("{far_s}/proj"), "to": e.p("proj2")}),
    );
    e.ok1("t", "fs.delete", json!({"path": e.p("proj2")}));
    assert!(!e.sp("proj2").exists() && !far.join("proj").exists());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (4, 0), "{r:?}");
    assert_eq!(snapshot(&e.scope), before);
    assert!(snapshot(&far).is_empty());
    #[cfg(windows)]
    {
        assert_eq!(attrs(&e.sp("proj/.git")) & 0x2, 0x2);
        assert_eq!(attrs(&e.sp("proj/frozen.txt")) & 0x1, 0x1);
        assert_eq!(attrs(&e.sp("lone.docm")) & 0x2, 0x2);
        for f in ["proj/report.docm", "lone.docm"] {
            assert!(
                fs::read_to_string(zone(&e.sp(f)))
                    .unwrap()
                    .contains("ZoneId=3")
            );
        }
    }
    assert_no_temps(&e.scope);
    assert_no_temps(&far);
}

#[test]
fn real_cross_volume_move_of_a_file_edited_during_the_copy_keeps_the_edit() {
    use std::sync::{Arc, Mutex};
    let target: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let t2 = Arc::clone(&target);
    let hook = move |c: galamay_node::Checkpoint| {
        if c == galamay_node::Checkpoint::CopyChunk {
            if let Some(p) = t2.lock().unwrap().take() {
                // Another program saves the file once while it is copied.
                fs::write(&p, vec![7u8; 3 * 1024 * 1024 + 5]).unwrap();
            }
        }
    };
    let opts = galamay_node::NodeOptions {
        checkpoint: Some(Arc::new(hook)),
        ..galamay_node::NodeOptions::default()
    };
    let Some((e, _t, far)) = real_far_env(opts) else {
        return;
    };
    fs::write(e.sp("big.bin"), vec![1u8; 3 * 1024 * 1024]).unwrap();
    *target.lock().unwrap() = Some(e.sp("big.bin"));
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("big.bin"), "to": format!("{}/big.bin", fwd(&far))}),
    );
    if o.status == Status::Ok {
        // Copied again after the edit: the moved file is the edited one.
        assert_eq!(
            fs::read(far.join("big.bin")).unwrap(),
            vec![7u8; 3 * 1024 * 1024 + 5]
        );
        assert!(!e.sp("big.bin").exists());
    } else {
        // Or refused, with the edited original in place.
        assert_eq!(
            fs::read(e.sp("big.bin")).unwrap(),
            vec![7u8; 3 * 1024 * 1024 + 5]
        );
        assert!(!far.join("big.bin").exists());
    }
    assert_no_temps(&e.scope);
    assert_no_temps(&far);
}

#[cfg(windows)]
#[test]
fn real_cross_volume_move_and_delete_of_a_file_in_use_fail_and_change_nothing() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some((e, _t, far)) = real_far_env(galamay_node::NodeOptions::default()) else {
        return;
    };
    fs::create_dir(e.sp("docs")).unwrap();
    fs::write(e.sp("docs/open.docx"), b"being edited").unwrap();
    fs::write(e.sp("docs/other.txt"), b"other").unwrap();
    // Readable by others, but not deletable: like an editor holding it.
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0x1)
        .open(e.sp("docs/open.docx"))
        .unwrap();
    let before = snapshot(&e.scope);
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("docs"), "to": format!("{}/docs", fwd(&far))}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    let o = e.run1("t2", "fs.delete", json!({"path": e.p("docs")}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    drop(handle);
    assert_eq!(snapshot(&e.scope), before);
    assert!(snapshot(&far).is_empty());
    assert!(snapshot(&e.data.join("trash")).is_empty());
    assert_no_temps(&e.scope);
}

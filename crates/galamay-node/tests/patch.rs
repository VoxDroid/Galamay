//! `fs.patch` (section 6): a unified diff applied to files inside granted
//! folders, all or nothing, with the edit guard, one journal step and undo.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Access, Kind, Status, Verdict};
use galamay_protocol::wire::ContentKind;
use serde_json::json;

fn one_file_patch(name: &str) -> String {
    format!("--- a/{name}\n+++ b/{name}\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n")
}

#[test]
fn a_patch_changes_files_reports_them_and_undoes_in_one_step() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("b.txt"), "x\ny\n").unwrap();
    let patch = format!(
        "{}--- a/b.txt\n+++ b/b.txt\n@@ -1,2 +1,3 @@\n x\n y\n+z\n--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+n1\n+n2\n",
        one_file_patch("a.txt")
    );
    let r = req("c", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    assert_eq!(p.effects.len(), 3);
    assert!(p.summary.contains("3 files"), "{}", p.summary);
    let c = p.content.unwrap();
    assert_eq!(c.kind, ContentKind::Diff);
    assert_eq!((c.added, c.removed), (4, 1));
    // Planning changed nothing.
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert!(!e.sp("new.txt").exists());
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(
        o.body.contains("a.txt: 1 hunk applied, 1 added, 1 removed"),
        "{}",
        o.body
    );
    assert!(
        o.body.contains("b.txt: 1 hunk applied, 1 added, 0 removed"),
        "{}",
        o.body
    );
    assert!(
        o.body.contains("new.txt: created, 2 lines added"),
        "{}",
        o.body
    );
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "x\ny\nz\n");
    assert_eq!(fs::read_to_string(e.sp("new.txt")).unwrap(), "n1\nn2\n");
    let u = e.node.undo("t", Some(o.step.unwrap())).unwrap();
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!(u.restored, 3);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "x\ny\n");
    assert!(!e.sp("new.txt").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn a_patch_may_delete_a_file_and_undo_brings_it_back() {
    let e = Env::new();
    fs::write(e.sp("gone.txt"), "a\nb\n").unwrap();
    fs::write(e.sp("keep.txt"), "one\ntwo\nthree\n").unwrap();
    let patch = format!(
        "--- a/gone.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n{}",
        one_file_patch("keep.txt")
    );
    let r = req("c", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval);
    assert_eq!(p.kind, Some(Kind::Delete));
    assert!(p.effects.iter().any(|f| f.op == "delete"));
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(!e.sp("gone.txt").exists());
    assert_eq!(
        fs::read_to_string(e.sp("keep.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    let u = e.node.undo("t", Some(o.step.unwrap())).unwrap();
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!(fs::read_to_string(e.sp("gone.txt")).unwrap(), "a\nb\n");
    assert_eq!(
        fs::read_to_string(e.sp("keep.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_delete_patch_that_leaves_lines_behind_deletes_nothing() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "a\nb\nc\n").unwrap();
    let patch = "--- a/f.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-a\n-b\n";
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(
        o.body.contains("does not remove all its lines"),
        "{}",
        o.body
    );
    assert_eq!(fs::read_to_string(e.sp("f.txt")).unwrap(), "a\nb\nc\n");
}

#[test]
fn crlf_files_keep_their_line_breaks() {
    let e = Env::new();
    fs::write(e.sp("w.txt"), "one\r\ntwo\r\nthree\r\n").unwrap();
    e.ok1(
        "t",
        "fs.patch",
        json!({"root": e.p(""), "patch": one_file_patch("w.txt")}),
    );
    assert_eq!(
        fs::read(e.sp("w.txt")).unwrap(),
        b"one\r\nTWO\r\nthree\r\n".to_vec()
    );
}

#[test]
fn a_failing_hunk_changes_nothing_in_any_file() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("b.txt"), "x\ny\n").unwrap();
    let patch = format!(
        "{}--- a/b.txt\n+++ b/b.txt\n@@ -1,2 +1,2 @@\n x\n-WRONG\n+q\n",
        one_file_patch("a.txt")
    );
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("Nothing was changed"), "{}", o.body);
    assert!(o.body.contains("the hunk expects"), "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "x\ny\n");
}

#[test]
fn a_file_outside_the_grants_among_allowed_ones_stops_the_whole_patch() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("../outside/o.txt"), "one\ntwo\nthree\n").unwrap();
    let patch = format!(
        "{}--- {o}\n+++ {o}\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n",
        one_file_patch("a.txt"),
        o = e.o("o.txt")
    );
    let r = req("c", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_ne!(o.status, Status::Ok);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(
        fs::read_to_string(e.sp("../outside/o.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn paths_that_climb_or_have_no_root_are_refused() {
    let e = Env::new();
    fs::write(e.sp("../outside/o.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    for name in [
        "../outside/o.txt",
        "sub/../../outside/o.txt",
        "..\\outside\\o.txt",
    ] {
        let patch = one_file_patch(name);
        let p = e.plan(
            "t",
            &[req(
                "c",
                "fs.patch",
                json!({"root": e.p(""), "patch": patch}),
            )],
        );
        assert_eq!(p[0].verdict, Verdict::Blocked, "{name}: {}", p[0].reason);
        assert!(p[0].reason.contains(".."), "{}", p[0].reason);
    }
    // A relative path needs a root.
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.patch",
            json!({"patch": one_file_patch("a.txt")}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("root"), "{}", p[0].reason);
    // A root outside the grants is refused like any path.
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.patch",
            json!({"root": e.o(""), "patch": one_file_patch("o.txt")}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert_eq!(
        fs::read_to_string(e.sp("../outside/o.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_read_only_folder_cannot_be_patched() {
    let e = Env::new();
    fs::create_dir_all(e.sp("ro")).unwrap();
    fs::write(e.sp("ro/a.txt"), "one\ntwo\nthree\n").unwrap();
    e.node.add_scope(&e.p("ro"), Access::Read).unwrap();
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.patch",
            json!({"root": e.p("ro"), "patch": one_file_patch("a.txt")}),
        )],
    );
    // The more specific, read-only grant decides.
    assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].reason);
    assert_eq!(
        fs::read_to_string(e.sp("ro/a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn binary_oversized_and_malformed_patches_are_refused_without_a_change() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("bin.dat"), [0u8, 1, 2, 3]).unwrap();
    let cases: Vec<(String, &str)> = vec![
        (
            "diff --git a/bin.dat b/bin.dat\nGIT binary patch\nliteral 4\nabc\n".into(),
            "inary",
        ),
        (
            "Binary files a/bin.dat and b/bin.dat differ\n".into(),
            "inary",
        ),
        (
            "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n".into(),
            "Line",
        ),
        ("--- a/a.txt\n+++ b/a.txt\n@@ nonsense @@\n".into(), "Line"),
        ("just some words\n".into(), "holds no file"),
        (
            format!(
                "--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,1 @@\n-x\n+y\n{}",
                "+".repeat(300_000)
            ),
            "large",
        ),
    ];
    for (patch, word) in cases {
        let p = e.plan(
            "t",
            &[req(
                "c",
                "fs.patch",
                json!({"root": e.p(""), "patch": patch}),
            )],
        );
        assert_eq!(p[0].verdict, Verdict::Blocked, "{patch:.80}");
        assert!(
            p[0].reason.to_lowercase().contains(&word.to_lowercase()),
            "{word}: {}",
            p[0].reason
        );
    }
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(fs::read(e.sp("bin.dat")).unwrap(), vec![0u8, 1, 2, 3]);
    // A text hunk against a binary file is refused too.
    let o = e.run1(
        "t",
        "fs.patch",
        json!({"root": e.p(""), "patch": one_file_patch("bin.dat")}),
    );
    assert_ne!(o.status, Status::Ok);
    assert_eq!(fs::read(e.sp("bin.dat")).unwrap(), vec![0u8, 1, 2, 3]);
}

#[test]
fn more_than_five_files_or_the_same_file_twice_is_refused() {
    let e = Env::new();
    let mut patch = String::new();
    for i in 0..6 {
        fs::write(e.sp(&format!("f{i}.txt")), "one\ntwo\nthree\n").unwrap();
        patch.push_str(&one_file_patch(&format!("f{i}.txt")));
    }
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.patch",
            json!({"root": e.p(""), "patch": patch}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("at most 5"), "{}", p[0].reason);
    let twice = format!("{}{}", one_file_patch("f0.txt"), one_file_patch("./f0.txt"));
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.patch",
            json!({"root": e.p(""), "patch": twice}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].reason);
}

#[test]
fn a_new_file_must_not_exist_and_needs_its_folder() {
    let e = Env::new();
    fs::write(e.sp("there.txt"), "x\n").unwrap();
    let make = |name: &str| format!("--- /dev/null\n+++ b/{name}\n@@ -0,0 +1 @@\n+hi\n");
    let o = e.run1(
        "t",
        "fs.patch",
        json!({"root": e.p(""), "patch": make("there.txt")}),
    );
    assert_ne!(o.status, Status::Ok);
    assert!(o.body.contains("already exists"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("there.txt")).unwrap(), "x\n");
    let o = e.run1(
        "t",
        "fs.patch",
        json!({"root": e.p(""), "patch": make("nodir/f.txt")}),
    );
    assert_ne!(o.status, Status::Ok);
    assert!(o.body.contains("fs.mkdir"), "{}", o.body);
    assert!(!e.sp("nodir").exists());
}

#[test]
fn the_edit_guard_refuses_a_file_changed_since_it_was_read() {
    let e = Env::new();
    e.node
        .set_task_chat(
            "t",
            galamay_protocol::wire::ChatLabel {
                chat: "chat1".into(),
                ..Default::default()
            },
        )
        .unwrap();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    let patch = one_file_patch("a.txt");
    e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("changed after you last read"), "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\nfour\n"
    );
    e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
    e.ok1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\nTWO\nthree\nfour\n"
    );
}

#[test]
fn a_masked_value_cannot_be_written_by_a_patch() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    let patch =
        "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+[masked by Galamay]\n three\n";
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("masked"), "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_patch_with_a_hunk_in_a_link_is_refused() {
    let e = Env::new();
    fs::write(e.sp("../outside/o.txt"), "one\ntwo\nthree\n").unwrap();
    let link = e.sp("lnk");
    if let Err(why) = file_symlink(&link, &e.sp("../outside/o.txt")) {
        skip(&why);
        return;
    }
    let o = e.run1(
        "t",
        "fs.patch",
        json!({"root": e.p(""), "patch": one_file_patch("lnk")}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("../outside/o.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}

/// Makes the file at `path` impossible to replace while the result lives,
/// though it can still be read. `None` when this user may change it anyway.
#[cfg(windows)]
fn hold(path: &std::path::Path) -> Option<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    Some(
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .unwrap(),
    )
}

#[cfg(unix)]
fn hold(path: &std::path::Path) -> Option<impl Drop + use<>> {
    use std::os::unix::fs::PermissionsExt;
    struct Open(std::path::PathBuf);
    impl Drop for Open {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }
    let dir = path.parent().unwrap().to_path_buf();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let held = Open(dir.clone());
    // Root writes anywhere.
    if fs::write(dir.join("probe"), "x").is_ok() {
        let _ = fs::remove_file(dir.join("probe"));
        return None;
    }
    Some(held)
}

#[test]
fn a_patch_that_fails_at_its_second_file_puts_the_first_back() {
    let e = Env::new();
    fs::create_dir(e.sp("sub")).unwrap();
    for f in ["a.txt", "sub/b.txt", "c.txt"] {
        fs::write(e.sp(f), "one\ntwo\nthree\n").unwrap();
    }
    let patch = ["a.txt", "sub/b.txt", "c.txt"].map(one_file_patch).concat();
    let r = req("c", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    let Some(held) = hold(&e.sp("sub/b.txt")) else {
        return;
    };
    let o = e.run("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("nothing was changed"), "{}", o.body);
    drop(held);
    for f in ["a.txt", "sub/b.txt", "c.txt"] {
        assert_eq!(
            fs::read_to_string(e.sp(f)).unwrap(),
            "one\ntwo\nthree\n",
            "{f}"
        );
    }
    assert_no_temps(&e.scope);
    // The same patch goes through once the file is free.
    let o = e.run("t2", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("sub/b.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
}

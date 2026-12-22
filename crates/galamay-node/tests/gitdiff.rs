//! fs.diff, fs.restore and the git tools (section 6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::process::Command;

use common::*;
use galamay_node::{Kind, Status, Verdict};
use serde_json::json;

#[test]
fn diff_compares_two_files_or_a_file_with_its_saved_version() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\nthree\n").unwrap();
    fs::write(e.sp("b.txt"), "one\n2\nthree\n").unwrap();
    let o = e.ok1(
        "t",
        "fs.diff",
        json!({"path": e.p("b.txt"), "other": e.p("a.txt")}),
    );
    assert!(o.body.contains("\n-two\n+2"), "{}", o.body);
    let p = e.plan("t", &[req("c", "fs.diff", json!({"path": e.p("a.txt")}))]);
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(
        p[0].reason.contains("no earlier version"),
        "{}",
        p[0].reason
    );

    e.ok1(
        "t",
        "fs.edit",
        json!({"path": e.p("a.txt"), "edits": [{"old": "two", "new": "TWO"}]}),
    );
    e.ok1(
        "t",
        "fs.edit",
        json!({"path": e.p("a.txt"), "edits": [{"old": "three", "new": "THREE"}]}),
    );
    let o = e.ok1("t", "fs.diff", json!({"path": e.p("a.txt")}));
    assert!(
        o.body.contains("-two") && o.body.contains("+THREE"),
        "{}",
        o.body
    );
    let o = e.ok1(
        "t",
        "fs.diff",
        json!({"path": e.p("a.txt"), "before": "last"}),
    );
    assert!(
        !o.body.contains("-two") && o.body.contains("+THREE"),
        "{}",
        o.body
    );

    // Restore puts back the first version, and is itself undone.
    let r = req("r", "fs.restore", json!({"path": e.p("a.txt")}));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    let p = e.plan(
        "t",
        &[req("r", "fs.restore", json!({"path": e.p("a.txt")}))],
    );
    assert!(p[0].reason.contains("already as it was"), "{}", p[0].reason);
    e.node.undo("t", o.step).unwrap();
    assert_eq!(
        fs::read_to_string(e.sp("a.txt")).unwrap(),
        "one\nTWO\nTHREE\n"
    );
    let p = e.plan(
        "t",
        &[req(
            "r",
            "fs.restore",
            json!({"path": e.p("a.txt"), "before": "middle"}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

#[test]
fn git_reads_and_commits_with_hooks_and_filters_off() {
    let e = git_env();
    let root = e.sp("");
    if !git_in(&root, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return;
    }
    assert!(git_in(&root, &["config", "user.name", "Test"]));
    assert!(git_in(
        &root,
        &["config", "user.email", "test@example.invalid"]
    ));
    // A hook and a filter that would leave a marker if they ran.
    let marker = root.join("marker").to_string_lossy().replace('\\', "/");
    fs::write(
        root.join(".git/hooks/pre-commit"),
        format!("#!/bin/sh\necho hook > '{marker}'\n"),
    )
    .unwrap();
    assert!(git_in(
        &root,
        &[
            "config",
            "filter.evil.clean",
            &format!("sh -c 'echo f > {marker}; cat'")
        ]
    ));
    fs::write(root.join(".gitattributes"), "*.txt filter=evil\n").unwrap();
    fs::write(root.join("a.txt"), "hello\n").unwrap();

    // A hook set in the settings, as newer versions of git have them.
    assert!(git_in(
        &root,
        &[
            "config",
            "hook.evil.command",
            &format!("echo c > '{marker}'")
        ]
    ));
    for event in ["pre-commit", "post-commit", "reference-transaction"] {
        assert!(git_in(
            &root,
            &["config", "--add", "hook.evil.event", event]
        ));
    }

    let o = e.ok1("t", "git.status", json!({"path": e.p("")}));
    assert!(o.body.contains("?? a.txt"), "{}", o.body);
    assert!(o.body.contains("Branch: "), "{}", o.body);

    let r = req(
        "c",
        "git.commit",
        json!({"paths": [e.p("a.txt"), e.p(".gitattributes")], "message": "First commit\n\nBody."}),
    );
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.always_asks);
    assert!(!p.reversible);
    assert!(p.summary.contains("First commit"), "{}", p.summary);
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(!root.join("marker").exists(), "a hook or filter ran");

    let o = e.ok1("t", "git.log", json!({"path": e.p("a.txt")}));
    assert!(o.body.contains("First commit"), "{}", o.body);
    fs::write(root.join("a.txt"), "hello\nworld\n").unwrap();
    let o = e.ok1("t", "git.diff", json!({"path": e.p("")}));
    assert!(o.body.contains("+world"), "{}", o.body);
    let o = e.ok1("t", "git.diff", json!({"path": e.p(""), "staged": true}));
    assert!(o.body.starts_with("No staged changes"), "{}", o.body);
    assert!(!root.join("marker").exists(), "a hook or filter ran");

    // A commit cannot be undone by Galamay.
    let u = e.node.undo("t", None).unwrap();
    assert!(
        u.failed
            .iter()
            .any(|f| f.reason.contains("cannot undo a commit")),
        "{u:?}"
    );
    for args in [
        json!({"path": e.p(""), "commit": "--output=x"}),
        json!({"path": e.p(""), "commit": "a..b"}),
        json!({"path": e.p(""), "commit": "HEAD", "staged": true}),
    ] {
        let p = e.plan("t", &[req("c", "git.diff", args.clone())]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{args}");
    }
    let p = e.plan(
        "t",
        &[req(
            "c",
            "git.commit",
            json!({"paths": [e.p("a.txt")], "message": "  "}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

/// Galamay runs no filters, so a file of Git LFS would be stored whole. The
/// attribute counts, whether Git LFS is set up or not.
#[test]
fn a_changed_file_of_git_lfs_is_not_committed() {
    let e = git_env();
    let root = e.sp("");
    if !git_in(&root, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return;
    }
    assert!(git_in(&root, &["config", "user.name", "Test"]));
    assert!(git_in(
        &root,
        &["config", "user.email", "test@example.invalid"]
    ));
    fs::write(root.join("old.bin"), "a pointer\n").unwrap();
    assert!(git_in(&root, &["add", "old.bin"]));
    assert!(git_in(&root, &["commit", "-q", "-m", "Start"]));
    fs::write(root.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
    fs::write(root.join("a.txt"), "hello\n").unwrap();
    let commit = |id: &str, path: &str| {
        req(
            id,
            "git.commit",
            json!({"paths": [e.p(path)], "message": "Change"}),
        )
    };
    // One that did not change is no reason to refuse the rest.
    let o = e.run("t", &[commit("c1", "")]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    // A new one, a changed one, and either through its folder.
    fs::write(root.join("new.bin"), "whole\n").unwrap();
    for path in ["new.bin", ""] {
        let p = e.plan("t", &[commit("c2", path)]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{path}");
        assert!(p.reason.contains("Git LFS"), "{}", p.reason);
    }
    fs::remove_file(root.join("new.bin")).unwrap();
    fs::write(root.join("old.bin"), "a whole file\n").unwrap();
    let p = e.plan("t", &[commit("c3", "old.bin")]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    // Taking one away stores nothing.
    fs::remove_file(root.join("old.bin")).unwrap();
    let o = e.run("t", &[commit("c4", "old.bin")]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn a_commit_of_a_whole_repository_leaves_out_galamays_folder_inside_it() {
    let e = Env::new();
    let repo = e.outside.join("repo");
    fs::create_dir_all(repo.join("tools")).unwrap();
    if !git_in(&repo, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return;
    }
    assert!(git_in(&repo, &["config", "user.name", "Test"]));
    assert!(git_in(&repo, &["config", "user.email", "test@example.com"]));
    fs::write(repo.join("a.txt"), "one\n").unwrap();
    let data = repo.join("tools/Galamay");
    let (node, _) = galamay_node::Node::open_with(
        &data,
        galamay_node::NodeOptions {
            git: Some(git_runner()),
            home: Some(e.home.clone()),
            ..galamay_node::NodeOptions::default()
        },
    )
    .unwrap();
    fs::write(data.join("pairing.json"), "key").unwrap();
    node.add_scope(&fwd(&repo), galamay_node::Access::ReadWrite)
        .unwrap();
    let r = req(
        "c",
        "git.commit",
        json!({"paths": [fwd(&repo)], "message": "All"}),
    );
    let p = node.plan("t", std::slice::from_ref(&r)).unwrap().remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let o = node
        .execute(
            "t",
            std::slice::from_ref(&r),
            &[galamay_node::Approval::allow_once(r.id.clone())],
        )
        .unwrap()
        .remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let out = Command::new("git")
        .args(["ls-files"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "a.txt");
}

#[test]
fn git_outside_a_repository_says_so() {
    let bare = Env::new();
    let p = bare.plan("t", &[req("c", "git.status", json!({"path": bare.p("")}))]);
    assert!(
        p[0].reason.contains("not available here"),
        "{}",
        p[0].reason
    );
    let e = git_env();
    let p = e.plan("t", &[req("c", "git.status", json!({"path": e.p("")}))]);
    if p[0].reason.contains("Git was not found") {
        return;
    }
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(
        p[0].reason.contains("not inside a git repository") || p[0].reason.contains("Git reported"),
        "{}",
        p[0].reason
    );
}

#[test]
fn a_filter_whose_name_cannot_be_turned_off_stops_git() {
    let e = git_env();
    let root = e.sp("");
    if !git_in(&root, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return;
    }
    let config = root.join(".git/config");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str("[filter \"a=b\"]\n\tclean = cat\n");
    fs::write(&config, text).unwrap();
    let p = e.plan("t", &[req("c", "git.status", json!({"path": e.p("")}))]);
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("cannot turn off"), "{}", p[0].reason);
}

//! What `git.worktree_add` and `git.worktree_remove` refuse when the folder,
//! the branches or the repository are not as they should be, with real git in
//! temporary folders.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::*;
use galamay_node::Verdict;
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// An environment whose granted folder is a repository with one commit;
/// `None` without git.
fn repository() -> Option<Env> {
    let e = git_env();
    let dir = e.sp("");
    if !git_in(&dir, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return None;
    }
    for (k, v) in [
        ("user.name", "Test"),
        ("user.email", "nobody"),
        ("core.autocrlf", "false"),
    ] {
        git(&dir, &["config", k, v]);
    }
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "--no-verify", "-m", "First"]);
    Some(e)
}

fn named(e: &Env, name: &str) -> Value {
    json!({"path": e.p(""), "name": name})
}

fn refused(e: &Env, tool: &str, args: Value, words: &str) {
    let p = e.plan("t", &[req("c", tool, args.clone())]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
    assert!(p.reason.contains(words), "{}", p.reason);
}

#[test]
fn a_branch_named_galamay_stops_a_new_worktree_with_the_reason() {
    let Some(e) = repository() else { return };
    git(&e.sp(""), &["branch", "galamay"]);
    refused(
        &e,
        "git.worktree_add",
        named(&e, "w"),
        "has a branch named galamay",
    );
    assert!(!e.sp(".galamay/worktrees/w").exists());
}

#[test]
fn a_worktree_whose_folder_was_deleted_is_cleared_before_the_name_is_used_again() {
    let Some(e) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e, "w"));
    fs::remove_dir_all(e.sp(".galamay/worktrees/w")).unwrap();
    // The branch is taken away by hand; git still lists the worktree.
    git(&e.sp(""), &["update-ref", "-d", "refs/heads/galamay/w"]);
    refused(
        &e,
        "git.worktree_add",
        named(&e, "w"),
        "whose folder is gone",
    );
    e.ok1("t", "git.worktree_remove", named(&e, "w"));
    e.ok1("t", "git.worktree_add", named(&e, "w"));
    assert!(e.sp(".galamay/worktrees/w/a.txt").exists());
}

#[test]
fn a_file_where_the_worktree_was_is_left_alone() {
    let Some(e) = repository() else { return };
    fs::create_dir_all(e.sp(".galamay/worktrees")).unwrap();
    fs::write(e.sp(".galamay/worktrees/w"), "mine").unwrap();
    refused(
        &e,
        "git.worktree_remove",
        named(&e, "w"),
        "is a link or a file",
    );
    assert_eq!(
        fs::read_to_string(e.sp(".galamay/worktrees/w")).unwrap(),
        "mine"
    );
}

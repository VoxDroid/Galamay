//! git.worktree_add and git.worktree_remove (section 6, "Git"), with real
//! git in temporary folders.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use galamay_node::{Access, Status, Verdict};
use serde_json::{Value, json};

fn git_out(dir: &Path, args: &[&str]) -> String {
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
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repository in `dir` with one commit; `false` without git.
fn repo(dir: &Path) -> bool {
    fs::create_dir_all(dir).unwrap();
    if !git_in(dir, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return false;
    }
    for (k, v) in [
        ("user.name", "Test"),
        ("user.email", "test@example.invalid"),
        ("core.autocrlf", "false"),
    ] {
        git_out(dir, &["config", k, v]);
    }
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    commit_all(dir, "First");
    true
}

fn commit_all(dir: &Path, message: &str) {
    git_out(dir, &["add", "-A"]);
    git_out(dir, &["commit", "-q", "--no-verify", "-m", message]);
}

fn wt(e: &Env, name: &str) -> PathBuf {
    e.sp(&format!(".galamay/worktrees/{name}"))
}

fn args(e: &Env, name: &str) -> Value {
    json!({"path": e.p(""), "name": name})
}

/// Why a call is blocked before the user is asked.
fn blocked(e: &Env, tool: &str, args: Value) -> String {
    let p = e.plan("t", &[req("c", tool, args.clone())]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
    p.reason
}

fn refused(e: &Env, tool: &str, args: Value, words: &str) {
    let why = blocked(e, tool, args);
    assert!(why.contains(words), "{why}");
}

#[test]
fn a_worktree_is_made_used_and_removed_with_its_branch_kept() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    fs::create_dir_all(root.join(".galamay")).unwrap();
    fs::write(root.join(".galamay/instructions.md"), "Be brief.\n").unwrap();
    // A hook and a filter that would leave a marker if they ran.
    let marker = e.outside.join("marker");
    let marked = fwd(&marker);
    fs::write(
        root.join(".git/hooks/post-checkout"),
        format!("#!/bin/sh\necho hook > '{marked}'\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            root.join(".git/hooks/post-checkout"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    git_out(
        &root,
        &[
            "config",
            "filter.evil.clean",
            &format!("sh -c 'echo f > \"{marked}\"; cat'"),
        ],
    );
    fs::write(root.join(".git/info/attributes"), "*.rs filter=evil\n").unwrap();
    let exclude = root.join(".git/info/exclude");
    fs::write(&exclude, "# mine\n*.log").unwrap();

    let r = req("w", "git.worktree_add", args(&e, "fix-1"));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.always_asks && !p.reversible, "{p:?}");
    assert!(p.reason.contains("cannot undo"), "{}", p.reason);
    for part in ["galamay/fix-1", ".galamay/worktrees/fix-1", "main at "] {
        assert!(p.summary.contains(part), "{}", p.summary);
    }
    assert!(!wt(&e, "fix-1").exists(), "the preview changed something");
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("galamay/fix-1"), "{}", o.body);
    assert!(o.body.contains(".galamay/worktrees/fix-1"), "{}", o.body);
    let w = wt(&e, "fix-1");
    assert_eq!(fs::read_to_string(w.join("a.txt")).unwrap(), "one\n");
    assert_eq!(git_out(&w, &["branch", "--show-current"]), "galamay/fix-1");
    assert!(!marker.exists(), "a hook or filter ran");

    // Excluded, once; the rest of .galamay stays visible to git.
    assert_eq!(
        fs::read_to_string(&exclude).unwrap(),
        "# mine\n*.log\n/.galamay/worktrees/\n"
    );
    assert!(!root.join(".gitignore").exists());
    let status = git_out(&root, &["status", "--porcelain", "--untracked-files=all"]);
    assert_eq!(status, "?? .galamay/instructions.md");

    // Walks from the repository leave the copy out; from inside it works.
    fs::write(w.join("only-here.rs"), "fn needle() {}\n").unwrap();
    for (tool, a) in [
        ("fs.find", json!({"path": e.p("")})),
        ("fs.tree", json!({"path": e.p(""), "depth": 8})),
        ("fs.search", json!({"path": e.p(""), "text": "needle"})),
        ("fs.outline", json!({"path": e.p(""), "name": "needle"})),
        ("fs.find", json!({"path": e.p(".galamay")})),
    ] {
        let o = e.ok1("t", tool, a);
        assert!(!o.body.contains("only-here.rs"), "{tool}: {}", o.body);
    }
    let o = e.ok1("t", "fs.find", json!({"path": e.p("")}));
    assert!(o.body.contains(".galamay/instructions.md"), "{}", o.body);
    assert!(o.body.contains("folders named .git"), "{}", o.body);
    let inside = fwd(&w);
    for (tool, a) in [
        ("fs.find", json!({"path": inside})),
        ("fs.search", json!({"path": inside, "text": "needle"})),
        ("fs.find", json!({"path": e.p(""), "all": true, "depth": 8})),
    ] {
        let o = e.ok1("t", tool, a);
        assert!(o.body.contains("only-here.rs"), "{tool}: {}", o.body);
    }
    let seen = galamay_node::watch::scan(&root, &e.data, true).unwrap();
    let inner = galamay_node::watch::scan(&w, &e.data, true).unwrap();
    assert!(!inner.is_empty());
    fs::write(w.join("later.txt"), "x").unwrap();
    let after = galamay_node::watch::scan(&root, &e.data, true).unwrap();
    assert!(
        galamay_node::watch::diff(&seen, &after)
            .iter()
            .all(|c| !c.path.contains("later.txt"))
    );
    fs::remove_file(w.join("later.txt")).unwrap();

    // git.commit inside the copy commits to its branch, not to main.
    let main = git_out(&root, &["rev-parse", "main"]);
    let o = e.ok1(
        "t",
        "git.commit",
        json!({"paths": [fwd(&w.join("only-here.rs"))], "message": "Add needle"}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(git_out(&root, &["rev-parse", "main"]), main);
    assert!(!root.join("only-here.rs").exists());
    assert!(!marker.exists(), "a hook or filter ran");
    // The plain git commands of this test would run them.
    fs::remove_file(root.join(".git/hooks/post-checkout")).unwrap();
    fs::remove_file(root.join(".git/info/attributes")).unwrap();

    // Galamay undoes neither tool.
    let u = e.node.undo("t", None).unwrap();
    assert!(
        u.failed
            .iter()
            .any(|f| f.reason.contains("cannot undo a git worktree")),
        "{u:?}"
    );
    assert!(w.is_dir());

    // Removing is refused while anything in it would be lost.
    let remove = || args(&e, "fix-1");
    fs::write(w.join("new.txt"), "x").unwrap();
    refused(&e, "git.worktree_remove", remove(), "new.txt");
    fs::remove_file(w.join("new.txt")).unwrap();
    fs::write(w.join("a.txt"), "changed\n").unwrap();
    refused(&e, "git.worktree_remove", remove(), "a.txt");
    git_out(&w, &["add", "a.txt"]);
    refused(&e, "git.worktree_remove", remove(), "not committed");
    git_out(&w, &["checkout", "-q", "HEAD", "--", "a.txt"]);
    fs::write(w.join("build.log"), "x").unwrap();
    refused(&e, "git.worktree_remove", remove(), "!! build.log");
    fs::remove_file(w.join("build.log")).unwrap();
    git_out(&root, &["config", "status.showUntrackedFiles", "no"]);
    fs::write(w.join("new.txt"), "x").unwrap();
    refused(&e, "git.worktree_remove", remove(), "new.txt");
    fs::remove_file(w.join("new.txt")).unwrap();
    git_out(&root, &["worktree", "lock", ".galamay/worktrees/fix-1"]);
    refused(&e, "git.worktree_remove", remove(), "locked");
    git_out(&root, &["worktree", "unlock", ".galamay/worktrees/fix-1"]);

    let r = req("d", "git.worktree_remove", remove());
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.always_asks && !p.reversible, "{p:?}");
    assert!(p.summary.contains("galamay/fix-1"), "{}", p.summary);
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("git merge galamay/fix-1"), "{}", o.body);
    assert!(!w.exists());
    assert!(git_out(&root, &["log", "--format=%s", "galamay/fix-1"]).contains("Add needle"));
    assert!(!marker.exists(), "a hook or filter ran");
    refused(
        &e,
        "git.worktree_remove",
        remove(),
        "no worktree of Galamay's",
    );
    // The branch stays, so the name is taken, whatever its case.
    for name in ["fix-1", "FIX-1"] {
        refused(&e, "git.worktree_add", args(&e, name), "already exists");
    }
}

#[test]
fn a_worktree_needs_a_repository_with_a_commit_in_a_granted_folder() {
    let e = git_env();
    let root = e.sp("");
    refused(
        &e,
        "git.worktree_add",
        args(&e, "a"),
        "not inside a git repository",
    );
    if !git_in(&root, &["init", "-q", "--bare", "-b", "main", "bare.git"]) {
        skip("git is not installed");
        return;
    }
    refused(
        &e,
        "git.worktree_add",
        json!({"path": e.p("bare.git"), "name": "a"}),
        "bare repository",
    );
    git_out(&root, &["init", "-q", "-b", "main", "empty"]);
    refused(
        &e,
        "git.worktree_add",
        json!({"path": e.p("empty"), "name": "a"}),
        "no commit yet",
    );
    assert!(repo(&e.sp("r")));
    let at = |name: &str| json!({"path": e.p("r"), "name": name});
    for name in ["../x", "a/b", ".x", "con", ""] {
        refused(&e, "git.worktree_add", at(name), "name");
    }
    // A detached HEAD: the branch starts at that commit.
    git_out(&e.sp("r"), &["checkout", "-q", "--detach"]);
    let o = e.ok1("t", "git.worktree_add", at("d"));
    assert!(o.body.contains("the HEAD is detached"), "{}", o.body);
    // A worktree is not the starting point for another.
    let inside = e.p("r/.galamay/worktrees/d");
    for tool in ["git.worktree_add", "git.worktree_remove"] {
        refused(
            &e,
            tool,
            json!({"path": inside, "name": "d"}),
            "is itself a worktree",
        );
    }
    // Commits on no branch would go with the folder.
    let w = e.sp("r/.galamay/worktrees/d");
    git_out(&w, &["checkout", "-q", "--detach"]);
    let o = e.ok1("t", "git.worktree_remove", at("d"));
    assert!(o.body.contains("galamay/d is kept"), "{}", o.body);
    e.ok1("t", "git.worktree_add", at("e"));
    let w = e.sp("r/.galamay/worktrees/e");
    git_out(&w, &["checkout", "-q", "--detach"]);
    git_out(&w, &["commit", "-q", "--allow-empty", "-m", "loose"]);
    refused(&e, "git.worktree_remove", at("e"), "no branch holds");

    // A folder git does not know is left alone.
    fs::create_dir_all(e.sp("r/.galamay/worktrees/mine")).unwrap();
    refused(&e, "git.worktree_remove", at("mine"), "left alone");
    refused(&e, "git.worktree_add", at("mine"), "already there");

    // A folder that is gone is cleared from git's list.
    e.ok1("t", "git.worktree_add", at("g"));
    fs::remove_dir_all(e.sp("r/.galamay/worktrees/g")).unwrap();
    e.ok1("t", "git.worktree_remove", at("g"));
    assert!(!git_out(&e.sp("r"), &["worktree", "list"]).contains("worktrees/g"));
}

#[test]
fn a_worktree_needs_write_access_to_the_whole_repository() {
    let e = git_env();
    let outer = e.outside.join("repo");
    if !repo(&outer) {
        return;
    }
    fs::create_dir_all(outer.join("sub")).unwrap();
    let add = |p: &Path| json!({"path": fwd(p), "name": "a"});
    refused(&e, "git.worktree_add", add(&outer), "outside the folders");
    e.node
        .add_scope(&fwd(&outer.join("sub")), Access::ReadWrite)
        .unwrap();
    refused(
        &e,
        "git.worktree_add",
        add(&outer.join("sub")),
        "A worktree changes the repository",
    );
    let other = e.outside.join("readonly");
    assert!(repo(&other));
    e.node.add_scope(&fwd(&other), Access::Read).unwrap();
    refused(&e, "git.worktree_add", add(&other), "only read");
    // The git folder outside the grant.
    let split = e.sp("split");
    fs::create_dir_all(&split).unwrap();
    let store = e.outside.join("store.git");
    git_out(
        &split,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--separate-git-dir",
            &fwd(&store),
        ],
    );
    refused(&e, "git.worktree_add", add(&split), "the git folder");
}

#[test]
fn submodules_partial_clones_and_filtered_files_are_refused() {
    let e = git_env();
    let root = e.sp("");
    let lib = e.outside.join("lib");
    if !repo(&root) || !repo(&lib) {
        return;
    }
    git_out(
        &root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &fwd(&lib),
            "lib",
        ],
    );
    commit_all(&root, "Add lib");
    refused(
        &e,
        "git.worktree_add",
        json!({"path": e.p("lib"), "name": "a"}),
        "submodule",
    );
    // The repository around it: its submodule folder is empty in the copy,
    // and a file put there keeps the copy.
    e.ok1("t", "git.worktree_add", args(&e, "s"));
    fs::write(wt(&e, "s").join("lib/work.txt"), "x").unwrap();
    refused(&e, "git.worktree_remove", args(&e, "s"), "submodule folder");
    fs::remove_file(wt(&e, "s").join("lib/work.txt")).unwrap();

    git_out(&root, &["config", "remote.origin.promisor", "true"]);
    refused(&e, "git.worktree_add", args(&e, "p"), "partial clone");
    git_out(&root, &["config", "--unset", "remote.origin.promisor"]);

    fs::write(root.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    fs::write(root.join("big.bin"), "data").unwrap();
    git_out(
        &root,
        &[
            "-c",
            "filter.lfs.clean=cat",
            "-c",
            "filter.lfs.required=false",
            "add",
            "-A",
        ],
    );
    git_out(&root, &["commit", "-q", "--no-verify", "-m", "lfs"]);
    refused(&e, "git.worktree_add", args(&e, "l"), "Git LFS");
    assert!(!wt(&e, "l").exists());

    // Any filter that rewrites files on checkout; one that only cleans, not.
    fs::write(root.join(".gitattributes"), "*.bin filter=mine\n").unwrap();
    git_out(&root, &["config", "filter.mine.clean", "cat"]);
    commit_all(&root, "clean only");
    e.ok1("t", "git.worktree_add", args(&e, "c"));
    git_out(&root, &["config", "filter.mine.smudge", "sed s/a/b/"]);
    refused(&e, "git.worktree_add", args(&e, "m"), "filter `mine`");
}

/// What git's settings name is turned off or checked before anything is done,
/// so a git that does not say what they hold stops every git tool.
#[test]
fn nothing_is_done_when_git_does_not_tell_its_settings() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let silent = Arc::new(AtomicBool::new(false));
    let (real, off) = (git_runner(), silent.clone());
    let e = Env::with(galamay_node::NodeOptions {
        git: Some(Arc::new(move |run: &galamay_node::GitRun| {
            if off.load(Ordering::SeqCst) && run.args.iter().any(|a| a == "config") {
                return Err("Git did not finish within 30 seconds and was stopped.".into());
            }
            real(run)
        })),
        ..galamay_node::NodeOptions::default()
    });
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    e.ok1("t", "git.worktree_add", args(&e, "kept"));
    fs::write(root.join("a.txt"), "two\n").unwrap();
    let commit = json!({"message": "Second", "paths": [e.p("a.txt")]});
    let asked = e.plan("t", &[req("c", "git.commit", commit.clone())]);
    assert_eq!(
        asked[0].verdict,
        Verdict::NeedsApproval,
        "{}",
        asked[0].reason
    );
    let head = git_out(&root, &["rev-parse", "HEAD"]);
    silent.store(true, Ordering::SeqCst);
    for (tool, args) in [
        ("git.status", json!({"path": e.p("")})),
        ("git.commit", commit),
        ("git.worktree_add", args(&e, "new")),
        ("git.worktree_remove", args(&e, "kept")),
    ] {
        let why = blocked(&e, tool, args);
        assert!(
            why.contains("could not read git's settings"),
            "{tool}: {why}"
        );
    }
    assert_eq!(git_out(&root, &["rev-parse", "HEAD"]), head);
    assert!(!wt(&e, "new").exists());
    assert!(wt(&e, "kept").join("a.txt").exists());
}

#[test]
fn filters_that_apply_only_inside_the_new_folder_do_not_run() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    let marker = e.outside.join("marker");
    let extra = e.outside.join("extra.config");
    fs::write(
        &extra,
        format!(
            "[filter \"late\"]\n\tsmudge = sh -c 'echo f > \"{0}\"; cat'\n\tclean = sh -c 'echo f > \"{0}\"; cat'\n",
            fwd(&marker)
        ),
    )
    .unwrap();
    fs::write(root.join(".gitattributes"), "*.txt filter=late\n").unwrap();
    commit_all(&root, "attributes");
    git_out(
        &root,
        &["config", "includeIf.onbranch:galamay/**.path", &fwd(&extra)],
    );
    let o = e.run1("t", "git.worktree_add", args(&e, "a"));
    assert!(!marker.exists(), "the filter ran");
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("filter `late`"), "{}", o.body);
    // Nothing of the attempt is left.
    assert!(!wt(&e, "a").exists());
    assert_eq!(git_out(&root, &["branch", "--list", "galamay/*"]), "");
    assert_eq!(git_out(&root, &["worktree", "list"]).lines().count(), 1);
}

#[test]
fn links_in_and_around_a_worktree_are_refused() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    let away = e.outside.join("away");
    fs::create_dir_all(&away).unwrap();
    for at in [".galamay", ".galamay/worktrees"] {
        let link = e.sp(at);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        dir_link(&link, &away);
        refused(&e, "git.worktree_add", args(&e, "a"), "is a link");
        refused(&e, "git.worktree_remove", args(&e, "a"), "is a link");
        remove_dir_link(&link);
    }
    e.ok1("t", "git.worktree_add", args(&e, "a"));
    // Removing must not reach through a link to what it points to, even an
    // empty folder that git status does not show.
    let link = wt(&e, "a").join("shared");
    // Outside Windows a link is a file to git, which is refused as one that is
    // not committed.
    dir_link(&link, &away);
    let words = if cfg!(windows) {
        "link"
    } else {
        "not committed: ?? shared"
    };
    refused(&e, "git.worktree_remove", args(&e, "a"), words);
    assert!(away.exists());
    remove_dir_link(&link);
    // Changed after the approval was shown: refused when it runs.
    let r = req("d", "git.worktree_remove", args(&e, "a"));
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    fs::write(wt(&e, "a").join("late.txt"), "x").unwrap();
    let approval = galamay_node::Approval::allow_once(r.id.clone());
    let o = e.node.execute("t", &[r], &[approval]).unwrap().remove(0);
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(wt(&e, "a").join("late.txt").exists());
}

/// Windows does not delete the folder a program is in: git deletes the files,
/// forgets the worktree and fails. Galamay says what is left.
#[cfg(windows)]
#[test]
fn a_worktree_a_program_is_in_is_removed_and_its_folder_told_of() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("sub/b.txt"), "b\n").unwrap();
    commit_all(&root, "Second");
    let o = e.run("t", &[req("w", "git.worktree_add", args(&e, "busy"))]);
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    let w = wt(&e, "busy");
    let mut child = Command::new("cmd")
        .args(["/c", "pause"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .current_dir(w.join("sub"))
        .spawn()
        .unwrap();
    let o = e
        .run("t", &[req("r", "git.worktree_remove", args(&e, "busy"))])
        .remove(0);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("Removed the worktree"), "{}", o.body);
    assert!(o.body.contains("a program still uses it"), "{}", o.body);
    assert!(w.join("sub").exists() && !w.join("sub/b.txt").exists());
    assert!(!git_out(&root, &["worktree", "list"]).contains("busy"));
    assert!(git_out(&root, &["branch"]).contains("galamay/busy"));
}

/// Where file names ignore case, git finds `Galamay/x` for `galamay/x`.
#[test]
fn a_branch_that_differs_only_in_case_is_seen_and_kept() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    git_out(&root, &["branch", "Galamay/x"]);
    refused(&e, "git.worktree_add", args(&e, "x"), "already exists");
    assert!(git_out(&root, &["branch"]).contains("Galamay/x"));
}

#[test]
fn a_worktree_whose_files_are_missing_is_not_to_be_committed() {
    let e = git_env();
    let root = e.sp("");
    if !repo(&root) {
        return;
    }
    // As a stop between the two steps of git.worktree_add leaves it.
    git_out(
        &root,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "--quiet",
            "-b",
            "galamay/half",
            ".galamay/worktrees/half",
        ],
    );
    let why = blocked(&e, "git.worktree_remove", args(&e, "half"));
    assert!(why.contains("Commit nothing there"), "{why}");
}

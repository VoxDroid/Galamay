//! `fs.diff` and the git tools when git answers in an unusual way or fails in
//! the middle, and when the disk changes while a worktree is made or removed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{
    Checkpoint, GitOutput, GitRun, GitRunner, NodeOptions, Outcome, Status, StepStatus,
};
use serde_json::{Value, json};

type Answer = Box<dyn FnMut(&GitRun, &GitRunner) -> Option<Result<GitOutput, String>> + Send>;
type Act = Box<dyn FnOnce() + Send>;

/// What a test puts between Galamay and git, and at the moment a journal row
/// is committed.
#[derive(Clone, Default)]
struct Meddle {
    git: Arc<Mutex<Option<Answer>>>,
    pending: Arc<Mutex<Option<Act>>>,
}

impl Meddle {
    fn answer(
        &self,
        f: impl FnMut(&GitRun, &GitRunner) -> Option<Result<GitOutput, String>> + Send + 'static,
    ) {
        *self.git.lock().unwrap() = Some(Box::new(f));
    }

    fn at_pending(&self, f: impl FnOnce() + Send + 'static) {
        *self.pending.lock().unwrap() = Some(Box::new(f));
    }
}

/// An environment with real git behind `Meddle`, and a repository with one
/// commit in the granted folder; `None` without git.
fn repository() -> Option<(Env, Meddle)> {
    let m = Meddle::default();
    let (git, pending) = (m.git.clone(), m.pending.clone());
    let real = git_runner();
    let e = Env::with(NodeOptions {
        git: Some(Arc::new(move |run: &GitRun| {
            let own = git.lock().unwrap().as_mut().and_then(|f| f(run, &real));
            own.unwrap_or_else(|| real(run))
        })),
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::Pending {
                let act = pending.lock().unwrap().take();
                if let Some(act) = act {
                    act();
                }
            }
        })),
        ..NodeOptions::default()
    });
    if !git_in(&e.scope, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return None;
    }
    for (k, v) in [
        ("user.name", "Test"),
        ("user.email", "nobody"),
        ("core.autocrlf", "false"),
    ] {
        assert!(git_in(&e.scope, &["config", k, v]));
    }
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    commit(&e.scope, "First");
    Some((e, m))
}

fn commit(dir: &Path, message: &str) {
    assert!(git_in(dir, &["add", "-A"]));
    assert!(git_in(dir, &["commit", "-q", "--no-verify", "-m", message]));
}

fn head(dir: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn has_branch(dir: &Path, name: &str) -> bool {
    git_in(
        dir,
        &["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")],
    )
}

fn is(run: &GitRun, word: &str) -> bool {
    run.args.iter().any(|a| a == word)
}

fn call(e: &Env, tool: &str, args: Value) -> Outcome {
    e.run1("t", tool, args)
}

fn said(o: &Outcome, status: Status, words: &str) {
    assert_eq!(o.status, status, "{}", o.body);
    assert!(o.body.contains(words), "{}", o.body);
}

// ---- status, diff and log ---------------------------------------------------

#[test]
fn a_status_names_renames_the_folder_asked_about_and_what_it_left_out() {
    let Some((e, _)) = repository() else { return };
    let o = call(&e, "git.status", json!({"path": e.p("")}));
    said(&o, Status::Ok, "Nothing staged, changed or untracked here.");
    fs::create_dir(e.sp("sub")).unwrap();
    assert!(git_in(&e.scope, &["mv", "a.txt", "sub/b.txt"]));
    let o = call(&e, "git.status", json!({"path": e.p("")}));
    said(&o, Status::Ok, "R  sub/b.txt (from a.txt)");
    let o = call(&e, "git.status", json!({"path": e.p("sub")}));
    said(&o, Status::Ok, " below sub. Branch: main.");
    for i in 0..150 {
        fs::write(e.sp(&format!("sub/{}-{i:03}.txt", "n".repeat(80))), "").unwrap();
    }
    let o = call(&e, "git.status", json!({"path": e.p("")}));
    said(&o, Status::Ok, "151 entries.");
    said(&o, Status::Ok, "more entries are not shown");
    assert!(o.body.len() < 8_000, "{}", o.body.len());
}

#[test]
fn a_status_without_a_branch_line_says_unknown() {
    let Some((e, m)) = repository() else { return };
    m.answer(|run, _| {
        is(run, "status").then(|| {
            Ok(GitOutput {
                stdout: "?? x\0".into(),
                cut: false,
            })
        })
    });
    let o = call(&e, "git.status", json!({"path": e.p("")}));
    said(&o, Status::Ok, "Branch: unknown.");
}

#[test]
fn a_diff_of_staged_changes_and_since_a_commit_says_which_it_is() {
    let Some((e, m)) = repository() else { return };
    let o = call(&e, "git.diff", json!({"path": e.p(""), "staged": true}));
    said(&o, Status::Ok, "No staged changes in");
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    assert!(git_in(&e.scope, &["add", "a.txt"]));
    let o = call(&e, "git.diff", json!({"path": e.p(""), "staged": true}));
    said(&o, Status::Ok, "staged changes");
    said(&o, Status::Ok, "+two");
    let o = call(&e, "git.diff", json!({"path": e.p(""), "commit": "HEAD"}));
    said(&o, Status::Ok, "changes since HEAD");
    let o = call(
        &e,
        "git.diff",
        json!({"path": e.p(""), "commit": "HEAD", "offset": 999}),
    );
    said(&o, Status::Error, "Offset 999 is past the end");
    // More than the engine keeps.
    m.answer(|run, _| {
        is(run, "diff").then(|| {
            Ok(GitOutput {
                stdout: "+x\n".repeat(5_000),
                cut: true,
            })
        })
    });
    let o = call(&e, "git.diff", json!({"path": e.p("")}));
    said(&o, Status::Ok, "the diff was cut at 8 MiB");
    said(&o, Status::Ok, "There are more: call git.diff");
}

#[test]
fn a_log_is_read_in_parts_and_says_when_there_is_nothing() {
    let Some((e, _)) = repository() else { return };
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    commit(&e.scope, "Second");
    let o = call(&e, "git.log", json!({"path": e.p(""), "count": 1}));
    said(&o, Status::Ok, "Second");
    said(&o, Status::Ok, "\"offset\": 1.");
    assert!(!o.body.contains("First"), "{}", o.body);
    let o = call(&e, "git.log", json!({"path": e.p(""), "offset": 1}));
    said(&o, Status::Ok, "First");
    assert!(!o.body.contains("For older commits"), "{}", o.body);
    let o = call(&e, "git.log", json!({"path": e.p(""), "offset": 9}));
    said(&o, Status::Ok, "No more commits touch");
    fs::write(e.sp("new.txt"), "x").unwrap();
    let o = call(&e, "git.log", json!({"path": e.p("new.txt")}));
    said(&o, Status::Ok, "No commits touch");
}

// ---- commit -------------------------------------------------------------------

#[test]
fn a_commit_git_refuses_is_reported_and_marked_failed() {
    for (stage, words) in [
        ("add", "Nothing was committed: no"),
        ("commit", "The paths may now be staged"),
    ] {
        let Some((e, m)) = repository() else { return };
        let before = head(&e.scope);
        fs::write(e.sp("a.txt"), "two\n").unwrap();
        m.answer(move |run, _| is(run, stage).then(|| Err("no".to_string())));
        let o = call(
            &e,
            "git.commit",
            json!({"paths": [e.p("a.txt")], "message": "m"}),
        );
        said(&o, Status::Error, words);
        assert_eq!(head(&e.scope), before);
        let last = e.node.journal("t").unwrap().pop().unwrap();
        assert_eq!(last.status, StepStatus::Failed, "{stage}");
    }
}

#[test]
fn a_commit_of_two_paths_says_how_many() {
    let Some((e, _)) = repository() else { return };
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    fs::write(e.sp("b.txt"), "b\n").unwrap();
    let o = call(
        &e,
        "git.commit",
        json!({"paths": [e.p("a.txt"), e.p("b.txt")], "message": "m"}),
    );
    said(&o, Status::Ok, "Committed 2 paths in");
}

// ---- worktrees ------------------------------------------------------------------

fn add(e: &Env) -> Outcome {
    call(e, "git.worktree_add", json!({"path": e.p(""), "name": "w"}))
}

fn remove(e: &Env) -> Outcome {
    call(
        e,
        "git.worktree_remove",
        json!({"path": e.p(""), "name": "w"}),
    )
}

#[test]
fn a_worktree_is_not_made_when_its_place_is_taken_at_the_last_moment() {
    for (made, words) in [
        (".galamay", "Could not make"),
        (".galamay/worktrees/w", "is already there"),
    ] {
        let Some((e, m)) = repository() else { return };
        let at = e.sp(made);
        m.at_pending(move || {
            fs::create_dir_all(at.parent().unwrap()).unwrap();
            fs::write(at, "taken").unwrap();
        });
        said(&add(&e), Status::Error, words);
        assert!(!has_branch(&e.scope, "galamay/w"), "{made}");
        assert_eq!(fs::read_to_string(e.sp(made)).unwrap(), "taken");
    }
}

#[test]
fn the_exclude_file_keeps_its_lines_and_stops_the_worktree_when_unreadable() {
    let Some((e, _)) = repository() else { return };
    let file = e.sp(".git/info/exclude");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "mine").unwrap();
    said(&add(&e), Status::Ok, "Made the branch");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "mine\n/.galamay/worktrees/\n"
    );

    let Some((e, m)) = repository() else { return };
    let file = e.sp(".git/info/exclude");
    m.at_pending(move || {
        let _ = fs::remove_file(&file);
        fs::create_dir_all(file).unwrap();
    });
    said(
        &add(&e),
        Status::Error,
        "Could not add /.galamay/worktrees/",
    );
    assert!(!has_branch(&e.scope, "galamay/w"));
    assert!(!e.sp(".galamay/worktrees/w").exists());
}

#[test]
fn a_worktree_whose_files_cannot_be_written_is_taken_back_with_its_branch() {
    let Some((e, m)) = repository() else { return };
    m.answer(|run, _| is(run, "reset").then(|| Err("disk full".to_string())));
    said(&add(&e), Status::Error, "No worktree was made: disk full");
    assert!(!has_branch(&e.scope, "galamay/w"));
    assert!(!e.sp(".galamay/worktrees/w").exists());
}

#[test]
fn a_worktree_git_will_not_remove_stays() {
    let Some((e, m)) = repository() else { return };
    said(&add(&e), Status::Ok, "Made the branch");
    m.answer(|run, _| (is(run, "worktree") && is(run, "remove")).then(|| Err("busy".into())));
    said(
        &remove(&e),
        Status::Error,
        "The worktree was not removed: busy",
    );
    assert!(e.sp(".galamay/worktrees/w/a.txt").exists());
}

#[test]
fn a_worktree_git_forgot_with_files_left_says_so_and_names_the_merge() {
    let Some((e, m)) = repository() else { return };
    said(&add(&e), Status::Ok, "Made the branch");
    let w = e.sp(".galamay/worktrees/w");
    // Work that the branch checked out above does not have.
    fs::write(w.join("b.txt"), "b\n").unwrap();
    commit(&w, "Work");
    let left = w.clone();
    m.answer(move |run, real| {
        (is(run, "worktree") && is(run, "remove")).then(|| {
            real(run).unwrap();
            fs::create_dir_all(&left).unwrap();
            fs::write(left.join("held.log"), "x").unwrap();
            Err("could not delete the folder".into())
        })
    });
    let o = remove(&e);
    said(&o, Status::Ok, "git merge galamay/w there");
    said(&o, Status::Ok, "could not be deleted completely");
    assert!(w.join("held.log").exists());
    assert!(has_branch(&e.scope, "galamay/w"));
}

// ---- fs.diff ----------------------------------------------------------------------

#[test]
fn a_diff_with_a_version_that_cannot_be_compared_says_why() {
    let e = Env::new();
    let diff = |name: &str| e.run1("t", "fs.diff", json!({"path": e.p(name)}));
    let write = |name: &str, content: &str| {
        e.ok1(
            "t",
            "fs.write",
            json!({"path": e.p(name), "content": content, "overwrite": true}),
        );
    };
    fs::write(e.sp("bin.dat"), b"\xff\xfe").unwrap();
    write("bin.dat", "text now");
    said(
        &diff("bin.dat"),
        Status::Error,
        "saved version is not UTF-8",
    );

    fs::write(e.sp("same.txt"), "one").unwrap();
    write("same.txt", "one");
    said(&diff("same.txt"), Status::Ok, "are the same.");

    fs::write(e.sp("gone.txt"), "one").unwrap();
    write("gone.txt", "two");
    fs::remove_dir_all(e.data.join("blobs")).unwrap();
    let o = diff("gone.txt");
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("store"), "{}", o.body);

    fs::write(e.sp("big.txt"), "x".repeat(1024 * 1024 + 1)).unwrap();
    fs::write(e.sp("small.txt"), "x").unwrap();
    fs::write(e.sp("latin.txt"), b"caf\xe9").unwrap();
    fs::create_dir(e.sp("d")).unwrap();
    for (other, words) in [
        ("big.txt", "the most fs.diff compares"),
        ("latin.txt", "is not UTF-8 text"),
        ("d", "is not a file"),
        ("missing.txt", "missing.txt"),
    ] {
        let o = e.run1(
            "t",
            "fs.diff",
            json!({"path": e.p("small.txt"), "other": e.p(other)}),
        );
        assert_ne!(o.status, Status::Ok, "{other}: {}", o.body);
        assert!(o.body.contains(words), "{other}: {}", o.body);
    }
}

// ---- the repository's own settings ------------------------------------------

fn said_by_git(text: &str, cut: bool) -> Result<GitOutput, String> {
    Ok(GitOutput {
        stdout: text.into(),
        cut,
    })
}

/// What `git.status` answers when git's list of settings is `answer`.
fn with_settings(
    e: &Env,
    m: &Meddle,
    answer: impl Fn() -> Result<GitOutput, String> + Send + 'static,
) -> (Outcome, Vec<String>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let args = seen.clone();
    m.answer(move |run, _| {
        if is(run, "--list") && !is(run, "--file") {
            return Some(answer());
        }
        if is(run, "status") {
            args.lock().unwrap().clone_from(&run.args);
        }
        None
    });
    let o = call(e, "git.status", json!({"path": e.p("")}));
    let args = seen.lock().unwrap().clone();
    (o, args)
}

#[test]
fn every_filter_and_hook_the_settings_name_is_turned_off() {
    let Some((e, m)) = repository() else { return };
    let (o, args) = with_settings(&e, &m, || {
        said_by_git(
            "nodot\0filter.clean\0filter.lfs.clean\nrun-me\0hook.mine.command\nrun-me\0core.bare\nfalse\0",
            false,
        )
    });
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    for setting in [
        "filter.lfs.clean=",
        "filter.lfs.smudge=",
        "filter.lfs.process=",
        "filter.lfs.required=false",
        "hook.mine.event=",
        "hook.mine.enabled=false",
    ] {
        assert!(args.iter().any(|a| a == setting), "{setting}: {args:?}");
    }
    assert!(
        !args.iter().any(|a| a.starts_with("filter.clean")),
        "{args:?}"
    );
}

#[test]
fn no_command_runs_where_the_settings_cannot_be_read_or_turned_off() {
    let Some((e, m)) = repository() else { return };
    for (answer, words) in [
        (
            said_by_git("filter.a=b.clean\nrun-me\0", false),
            "a filter a=b that Galamay cannot turn off",
        ),
        (said_by_git("core.bare\nfalse\0", true), "too many of them"),
        (Err("it broke".to_string()), "could not read git's settings"),
    ] {
        let (o, args) = with_settings(&e, &m, move || answer.clone());
        assert_ne!(o.status, Status::Ok, "{}", o.body);
        assert!(o.body.contains(words), "{words}: {}", o.body);
        assert!(args.is_empty(), "{args:?}");
    }
}

#[test]
fn a_top_folder_git_does_not_name_or_that_does_not_exist_stops_the_call() {
    let Some((e, m)) = repository() else { return };
    let outside = e.outside.to_string_lossy().into_owned();
    for (top, words) in [
        (
            String::new(),
            "is not inside a git repository's working folder",
        ),
        (
            e.p("no such folder"),
            "Could not reach the repository's folder",
        ),
        (outside, "as git sees it"),
    ] {
        m.answer(move |run, _| {
            is(run, "--show-toplevel").then(|| said_by_git(&format!("{top}\n"), false))
        });
        let o = call(&e, "git.status", json!({"path": e.p("")}));
        assert_ne!(o.status, Status::Ok, "{}", o.body);
        assert!(o.body.contains(words), "{words}: {}", o.body);
    }
}

#[cfg(windows)]
#[test]
fn a_verbatim_network_path_is_given_to_a_program_in_its_plain_form() {
    assert_eq!(
        galamay_node::without_verbatim(Path::new(r"\\?\UNC\server\share\x")),
        Path::new(r"\\server\share\x")
    );
    assert_eq!(
        galamay_node::without_verbatim(Path::new(r"C:\x")),
        Path::new(r"C:\x")
    );
}

// ---- worktrees --------------------------------------------------------------

#[test]
fn a_locked_worktree_is_left_alone() {
    let Some((e, _)) = repository() else { return };
    said(&add(&e), Status::Ok, "");
    assert!(git_in(
        &e.scope,
        &[
            "worktree",
            "lock",
            "--reason",
            "kept",
            ".galamay/worktrees/w"
        ],
    ));
    let o = remove(&e);
    said(&o, Status::Blocked, "is locked (git worktree lock)");
    assert!(e.sp(".galamay/worktrees/w/a.txt").exists());
}

#[test]
fn a_worktree_with_renamed_or_many_new_files_is_named_and_kept() {
    let Some((e, _)) = repository() else { return };
    said(&add(&e), Status::Ok, "");
    let wt = e.sp(".galamay/worktrees/w");
    assert!(git_in(&wt, &["mv", "a.txt", "b.txt"]));
    let o = remove(&e);
    said(&o, Status::Blocked, "R  b.txt.");
    assert!(!o.body.contains("a.txt"), "{}", o.body);
    for i in 0..7 {
        fs::write(wt.join(format!("new{i}")), "x").unwrap();
    }
    let o = remove(&e);
    said(&o, Status::Blocked, " and 3 more");
    assert!(wt.join("b.txt").exists());
}

#[test]
fn a_worktree_that_lost_its_git_file_or_holds_a_filled_submodule_is_kept() {
    let Some((e, m)) = repository() else { return };
    fs::write(
        e.sp(".gitmodules"),
        "[submodule \"s\"]\n\tpath = sub\n\turl = ./s\n[submodule \"t\"]\n\turl = ./t\n",
    )
    .unwrap();
    commit(&e.scope, "Modules");
    said(&add(&e), Status::Ok, "");
    let wt = e.sp(".galamay/worktrees/w");
    fs::create_dir_all(wt.join("sub")).unwrap();
    fs::write(wt.join("sub/kept"), "work").unwrap();
    // Git does not look into a submodule's folder, so it reports nothing.
    m.answer(|run, _| is(run, "--ignored").then(|| said_by_git("", false)));
    let o = remove(&e);
    said(&o, Status::Blocked, "The submodule folder sub");
    assert!(wt.join("sub/kept").exists());
    fs::remove_file(wt.join(".git")).unwrap();
    let o = remove(&e);
    said(&o, Status::Blocked, "no longer sees");
    assert!(wt.join("a.txt").exists());
}

#[test]
fn a_worktree_is_neither_made_nor_removed_when_git_says_more_than_is_read() {
    let Some((e, m)) = repository() else { return };
    for (word, words) in [
        ("ls-tree", "too many files for Galamay to check"),
        ("check-attr", "more about the files' attributes"),
        ("list", "too many worktrees"),
    ] {
        m.answer(move |run, _| is(run, word).then(|| said_by_git("", true)));
        let o = add(&e);
        said(&o, Status::Blocked, words);
        assert!(!e.sp(".galamay/worktrees/w").exists(), "{word}");
    }
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    m.answer(|run, _| is(run, "--no-renames").then(|| said_by_git("", true)));
    let o = call(
        &e,
        "git.commit",
        json!({"message": "m", "paths": [e.p("a.txt")]}),
    );
    said(&o, Status::Blocked, "too many changed files");
}

#[test]
fn a_worktree_is_not_made_where_a_file_or_a_branch_is_in_the_way() {
    let Some((e, _)) = repository() else { return };
    assert!(git_in(&e.scope, &["branch", "galamay/w/below"]));
    said(&add(&e), Status::Blocked, "already exists");
    assert!(git_in(&e.scope, &["branch", "-D", "galamay/w/below"]));
    fs::write(e.sp(".galamay"), "a file").unwrap();
    said(&add(&e), Status::Blocked, "is not a folder");
    fs::remove_file(e.sp(".galamay")).unwrap();
    fs::create_dir_all(e.sp(".galamay/worktrees/w")).unwrap();
    said(&add(&e), Status::Blocked, "is already there");
    // A path to a file names the repository it is in.
    fs::remove_dir_all(e.sp(".galamay")).unwrap();
    let o = call(
        &e,
        "git.worktree_add",
        json!({"path": e.p("a.txt"), "name": "w"}),
    );
    said(&o, Status::Ok, "");
}

#[test]
fn a_partial_clone_is_refused_however_it_is_named() {
    let Some((e, m)) = repository() else { return };
    for (setting, refused) in [
        ("extensions.partialclone\norigin\0", true),
        ("remote.origin.promisor\ntrue\0", true),
        ("remote.origin.promisor\nfalse\0", false),
    ] {
        m.answer(move |run, _| {
            (is(run, "--list") && !is(run, "--file")).then(|| said_by_git(setting, false))
        });
        let o = add(&e);
        if refused {
            said(&o, Status::Blocked, "is a partial clone");
        } else {
            said(&o, Status::Ok, "");
        }
    }
}

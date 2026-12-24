//! `git.worktree_add` and `git.worktree_remove` when git answers with an
//! error, too much or something unexpected, and when the disk changes under
//! them. The git is the real one; a test says which of its answers to change.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::fault;
use galamay_node::{
    Access, Approval, Checkpoint, GitOutput, GitRun, GitRunner, Node, NodeOptions, Status, Verdict,
    with_result_limit,
};
use serde_json::{Value, json};
use std::io::ErrorKind::PermissionDenied;

type Answer = Box<dyn FnMut(&GitRun) -> Result<GitOutput, String> + Send>;
type Disk = Box<dyn FnOnce() + Send>;

/// What the next matching git command is answered with, and what happens to
/// the disk once a step is in the journal.
#[derive(Default)]
struct Rig {
    /// An argument of the command, how many such to let through first, and
    /// the answer.
    git: Mutex<Option<(&'static str, u32, Answer)>>,
    at_pending: Mutex<Option<Disk>>,
    /// Git commands still to let through before the one that fails.
    after: Mutex<Option<u32>>,
}

impl Rig {
    fn answer(&self, word: &'static str, skip: u32, answer: Answer) {
        *self.git.lock().unwrap() = Some((word, skip, answer));
    }

    fn says(&self, word: &'static str, text: &'static str) {
        self.answer(
            word,
            0,
            Box::new(move |_| {
                Ok(GitOutput {
                    stdout: text.into(),
                    cut: false,
                })
            }),
        );
    }

    fn fails(&self, word: &'static str) {
        self.answer(word, 0, Box::new(|_| Err("git broke, on purpose".into())));
    }

    fn cuts(&self, word: &'static str) {
        self.answer(
            word,
            0,
            Box::new(|_| {
                Ok(GitOutput {
                    stdout: String::new(),
                    cut: true,
                })
            }),
        );
    }

    fn calm(&self) {
        *self.git.lock().unwrap() = None;
    }
}

fn runner(rig: Arc<Rig>) -> GitRunner {
    let real = git_runner();
    Arc::new(move |run: &GitRun| {
        {
            let mut after = rig.after.lock().unwrap();
            match *after {
                Some(0) => {
                    *after = None;
                    return Err("git broke, on purpose".into());
                }
                Some(n) => *after = Some(n - 1),
                None => {}
            }
        }
        let mut slot = rig.git.lock().unwrap();
        if let Some((word, skip, answer)) = slot.as_mut()
            && run.args.iter().any(|a| a == word)
        {
            if *skip == 0 {
                return answer(run);
            }
            *skip -= 1;
        }
        drop(slot);
        real(run)
    })
}

/// A granted repository with one commit and a rigged git; `None` without git.
fn repository() -> Option<(Env, Arc<Rig>)> {
    let rig = Arc::new(Rig::default());
    let at = rig.clone();
    let e = Env::with(NodeOptions {
        git: Some(runner(rig.clone())),
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::Pending
                && let Some(act) = at.at_pending.lock().unwrap().take()
            {
                act();
            }
        })),
        ..NodeOptions::default()
    });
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
        assert!(git_in(&dir, &["config", k, v]));
    }
    fs::write(dir.join("a.txt"), "one\n").unwrap();
    fs::write(
        dir.join(".gitmodules"),
        "[other]\n\tx = y\n[submodule \"s\"]\n\turl = ./s\n\tpath = sub\n",
    )
    .unwrap();
    commit(&e, "First");
    Some((e, rig))
}

fn commit(e: &Env, message: &str) {
    assert!(git_in(&e.sp(""), &["add", "-A"]));
    assert!(git_in(
        &e.sp(""),
        &["commit", "-q", "--no-verify", "-m", message]
    ));
}

fn named(e: &Env) -> Value {
    json!({"path": e.p(""), "name": "w"})
}

fn worktree(e: &Env) -> PathBuf {
    e.sp(".galamay/worktrees/w")
}

#[track_caller]
fn refused(e: &Env, tool: &str, args: Value, words: &str) {
    let p = e.plan("t", &[req("c", tool, args)]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.summary);
    assert!(p.reason.contains(words), "{tool}: {}", p.reason);
}

#[test]
fn no_worktree_is_offered_when_git_does_not_answer_properly() {
    let Some((e, rig)) = repository() else { return };
    let add = |words: &str| refused(&e, "git.worktree_add", named(&e), words);
    rig.says("--git-common-dir", "");
    add("Git did not say where");
    rig.says("--git-common-dir", "no/such/folder\n");
    add("Could not reach the git folder");
    rig.fails("--git-dir");
    add("Git did not say where");
    rig.fails("config");
    add("could not read git's settings");
    rig.says("config", "extensions.partialclone\norigin\0");
    add("is a partial clone");
    rig.fails("for-each-ref");
    add("git broke");
    rig.fails("list");
    add("git broke");
    rig.cuts("list");
    add("too many worktrees");
    rig.fails("ls-tree");
    add("git broke");
    rig.cuts("ls-tree");
    add("too many files");
    rig.fails("check-attr");
    add("git broke");
    rig.cuts("check-attr");
    add("more about the files' attributes");
    assert!(!worktree(&e).exists());
}

#[test]
fn a_folder_already_at_the_worktrees_place_is_not_used() {
    let Some((e, _)) = repository() else { return };
    fs::create_dir_all(worktree(&e)).unwrap();
    refused(&e, "git.worktree_add", named(&e), "is already there");
    refused(
        &e,
        "git.worktree_remove",
        named(&e),
        "is not a worktree git knows",
    );
}

#[test]
fn a_worktree_is_not_the_repository_to_work_on() {
    let Some((e, _)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    let inside = json!({"path": e.p(".galamay/worktrees/w"), "name": "x"});
    refused(&e, "git.worktree_add", inside, "is itself a worktree");
}

#[test]
fn a_commit_is_not_offered_when_git_cannot_say_what_changed() {
    let Some((e, rig)) = repository() else { return };
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    let args = json!({"paths": [e.p("a.txt")], "message": "Second"});
    rig.fails("status");
    refused(&e, "git.commit", args.clone(), "git broke");
    rig.cuts("status");
    refused(&e, "git.commit", args, "too many changed files");
}

#[test]
fn a_worktree_that_cannot_be_checked_is_not_removed() {
    let Some((e, rig)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    let remove = |words: &str| refused(&e, "git.worktree_remove", named(&e), words);
    rig.fails("list");
    remove("git broke");
    rig.answer(
        "--git-common-dir",
        1,
        Box::new(|_| Err("git broke, on purpose".into())),
    );
    remove("Git did not say where");
    rig.fails("status");
    remove("git broke");
    rig.says("status", "R  new\0old\0");
    remove("not committed: R  new.");
    rig.says("status", "C  new\0old\0");
    remove("not committed: C  new.");
    rig.fails("config");
    remove("could not read git's settings");
    // A submodule's folder that holds something git status does not show.
    rig.says("status", "");
    fs::create_dir_all(worktree(&e).join("sub")).unwrap();
    fs::write(worktree(&e).join("sub/work"), "x").unwrap();
    remove("The submodule folder sub in");
    assert!(worktree(&e).join("a.txt").exists());
}

#[test]
fn links_in_a_worktree_stop_its_removal_when_git_cannot_say_whose_they_are() {
    let Some((e, rig)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    dir_link(&worktree(&e).join("way"), &e.outside);
    rig.says("status", "");
    refused(&e, "git.worktree_remove", named(&e), "does not hold");
    // The one status answer is replaced by one for the file list.
    rig.fails("ls-files");
    let p = e.plan("t", &[req("c", "git.worktree_remove", named(&e))]);
    assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].summary);
}

#[cfg(windows)]
#[test]
fn a_folder_of_a_worktree_that_cannot_be_looked_into_stops_its_removal() {
    use std::os::windows::fs::OpenOptionsExt;
    let Some((e, rig)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    let locked = worktree(&e).join("locked");
    fs::create_dir(&locked).unwrap();
    // FILE_FLAG_BACKUP_SEMANTICS opens folders.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(&locked)
        .unwrap();
    rig.says("status", "");
    refused(
        &e,
        "git.worktree_remove",
        named(&e),
        "Could not look inside",
    );
    drop(held);
}

/// Adds the worktree and returns what was said of it.
fn add(e: &Env) -> (Status, String) {
    let o = e.run1("t", "git.worktree_add", named(e));
    (o.status, o.body)
}

#[test]
fn a_worktree_that_cannot_be_looked_through_is_not_removed() {
    let Some((e, _)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    let at = fs::canonicalize(worktree(&e)).unwrap();
    let _no = fault::arm("durable.entry", &at, 0, PermissionDenied);
    let p = e
        .plan("u", &[req("r", "git.worktree_remove", named(&e))])
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains("Could not look inside "), "{}", p.reason);
    assert!(worktree(&e).join("a.txt").exists());
}

#[test]
fn a_worktree_that_cannot_be_made_leaves_nothing_of_it() {
    let Some((e, rig)) = repository() else { return };
    let nothing = |e: &Env, words: &str| {
        let (status, body) = add(e);
        assert_eq!(status, Status::Error, "{body}");
        assert!(body.contains(words), "{body}");
        assert!(!git_in(
            &e.sp(""),
            &["rev-parse", "--verify", "-q", "refs/heads/galamay/w"]
        ));
    };
    for step in ["--no-checkout", "reset"] {
        rig.fails(step);
        nothing(&e, "git broke");
        assert!(!worktree(&e).exists());
    }
    // A filter that only the new files are found to need: the plan and the
    // check before the run each ask once before the checkout.
    rig.answer(
        "check-attr",
        2,
        Box::new(|_| {
            Ok(GitOutput {
                stdout: "a.txt\0filter\0lfs\0".into(),
                cut: false,
            })
        }),
    );
    nothing(&e, "Git LFS");
    assert!(!worktree(&e).exists());
}

#[test]
fn what_is_put_in_the_way_after_the_approval_stops_the_new_worktree() {
    type Way = fn(&Env) -> Disk;
    let cases: [(&str, Way); 3] = [
        ("Could not make", |e| {
            let p = e.sp(".galamay");
            Box::new(move || fs::write(p, "x").unwrap())
        }),
        ("is a link", |e| {
            let p = e.sp(".galamay/worktrees");
            let to = e.outside.clone();
            Box::new(move || {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                dir_link(&p, &to);
            })
        }),
        ("is already there", |e| {
            let p = worktree(e);
            Box::new(move || fs::create_dir_all(p).unwrap())
        }),
    ];
    for (words, way) in cases {
        let Some((e, rig)) = repository() else { return };
        *rig.at_pending.lock().unwrap() = Some(way(&e));
        let (status, body) = add(&e);
        assert_eq!(status, Status::Error, "{body}");
        assert!(body.contains(words), "{body}");
        assert!(!e.outside.join("w").exists(), "{body}");
    }
}

#[test]
fn a_list_of_ignored_names_that_cannot_be_added_to_stops_the_new_worktree() {
    type Spoil = fn(&Env);
    let cases: [(&str, Spoil); 3] = [
        ("is a link", |e| {
            let file = e.sp(".git/info/exclude");
            let _ = fs::remove_file(&file);
            dir_link(&file, &e.outside);
        }),
        ("Could not add", |e| {
            let file = e.sp(".git/info/exclude");
            let _ = fs::remove_file(&file);
            fs::create_dir_all(file).unwrap();
        }),
        ("Could not add", |e| {
            let info = e.sp(".git/info");
            let _ = fs::remove_dir_all(&info);
            fs::write(info, "x").unwrap();
        }),
    ];
    for (words, spoil) in cases {
        let Some((e, _)) = repository() else { return };
        spoil(&e);
        let (status, body) = add(&e);
        assert_eq!(status, Status::Error, "{body}");
        assert!(body.contains(words), "{body}");
        assert!(!worktree(&e).exists());
    }
}

/// Removes the worktree, allowed, and returns what was said.
fn remove(e: &Env) -> (Status, String) {
    let call = req("r", "git.worktree_remove", named(e));
    let plan = e.plan("t", std::slice::from_ref(&call));
    assert_eq!(
        plan[0].verdict,
        Verdict::NeedsApproval,
        "{}",
        plan[0].reason
    );
    let out = e
        .node
        .execute("t", &[call], &[Approval::allow_once("r")])
        .unwrap();
    (out[0].status, out[0].body.clone())
}

#[test]
fn a_removal_git_cannot_make_keeps_the_worktree_and_says_why() {
    let Some((e, rig)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    // Git's settings are asked for again just before it removes.
    let call = req("r", "git.worktree_remove", named(&e));
    e.plan("t", std::slice::from_ref(&call));
    let after = rig.clone();
    *rig.at_pending.lock().unwrap() = Some(Box::new(move || after.fails("config")));
    let out = e
        .node
        .execute("t", &[call], &[Approval::allow_once("r")])
        .unwrap();
    assert_eq!(out[0].status, Status::Error, "{}", out[0].body);
    assert!(out[0].body.contains("was not removed"), "{}", out[0].body);
    assert!(worktree(&e).join("a.txt").exists());
    rig.calm();
}

/// Holds a folder so that it cannot even be looked into. Only Windows does.
fn closed_folder(dir: &std::path::Path) -> Option<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .custom_flags(0x0200_0000)
            .open(dir)
            .ok()
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        None
    }
}

#[test]
fn a_worktree_git_forgot_but_could_not_delete_is_said_to_be_left() {
    for (still_used, locked) in [(false, false), (true, false), (true, true)] {
        let Some((e, rig)) = repository() else { return };
        e.ok1("t", "git.worktree_add", named(&e));
        let real = git_runner();
        let dir = worktree(&e);
        let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
        let keep = held.clone();
        // Git removes it, fails all the same, and something may be left.
        rig.answer(
            "remove",
            0,
            Box::new(move |run| {
                real(run).unwrap();
                if still_used {
                    fs::create_dir_all(dir.join("empty")).unwrap();
                    fs::write(dir.join("held"), "x").unwrap();
                    if locked {
                        keep.lock()
                            .unwrap()
                            .extend(closed_folder(&dir.join("empty")));
                    }
                } else {
                    fs::create_dir_all(dir.join("empty")).unwrap();
                }
                Err("git could not delete the folder".into())
            }),
        );
        let (status, body) = remove(&e);
        assert_eq!(status, Status::Ok, "{body}");
        assert_eq!(body.contains("could not be deleted completely"), still_used);
        assert_eq!(worktree(&e).exists(), still_used);
    }
}

/// Run in a process of its own whose PATH names no folder, so that no git is
/// found.
#[test]
fn without_git_the_worktree_tools_and_commit_say_so() {
    const CHILD: &str = "GALAMAY_TEST_NO_GIT";
    if std::env::var_os(CHILD).is_some() {
        let e = git_env();
        let commit = json!({"paths": [e.p("a")], "message": "m"});
        fs::write(e.sp("a"), "x").unwrap();
        for (tool, args) in [
            ("git.worktree_add", named(&e)),
            ("git.worktree_remove", named(&e)),
            ("git.commit", commit),
        ] {
            refused(&e, tool, args, "Git was not found");
        }
        return;
    }
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "without_git_the_worktree_tools_and_commit_say_so",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn a_git_read_that_fails_when_it_runs_says_what_git_said() {
    let Some((e, rig)) = repository() else { return };
    for (tool, word) in [
        ("git.status", "status"),
        ("git.diff", "diff"),
        ("git.log", "log"),
    ] {
        rig.fails(word);
        let o = e.run1("t", tool, json!({"path": e.p("")}));
        assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
        assert!(o.body.contains("git broke"), "{tool}: {}", o.body);
        rig.calm();
    }
}

#[test]
fn a_copy_is_listed_with_where_it_came_from_and_a_long_log_is_continued() {
    let Some((e, rig)) = repository() else { return };
    rig.says("status", "## main\0C  new\0old\0");
    let o = e.ok1("t", "git.status", json!({"path": e.p("")}));
    assert!(o.body.contains("C  new (from old)"), "{}", o.body);
    rig.answer(
        "log",
        0,
        Box::new(|_| {
            let line = format!("abc\t2000-01-01\ta\t{}\n", "word ".repeat(100));
            Ok(GitOutput {
                stdout: line.repeat(20),
                cut: false,
            })
        }),
    );
    let call = json!({"path": e.p(""), "count": 20});
    let o = e.node.plan("u", &[req("c", "git.log", call.clone())]);
    assert_eq!(o.unwrap()[0].verdict, Verdict::Allowed);
    let body = with_result_limit(4_000, || e.ok1("t", "git.log", call).body);
    assert!(body.contains("For older commits"), "{body}");
}

/// Git commands of a tool are failed one after another, until a call ends
/// before the one that was to fail. `call` says whether it did the work, and
/// checks that it was done whole or not at all.
#[track_caller]
fn each_git_command_failed(rig: &Rig, mut call: impl FnMut(u32) -> bool) {
    for failing in 0..80 {
        *rig.after.lock().unwrap() = Some(failing);
        let worked = call(failing);
        if rig.after.lock().unwrap().take().is_some() {
            assert!(worked, "it did not work though no git command failed");
            return;
        }
    }
    panic!("more git commands than were tried");
}

fn has_branch(e: &Env) -> bool {
    git_in(
        &e.sp(""),
        &["rev-parse", "--verify", "-q", "refs/heads/galamay/w"],
    )
}

/// Every git command of a tool is failed in turn: the call is then refused or
/// says that it did not work, and nothing is half done.
#[test]
fn whichever_git_command_fails_no_worktree_is_left_half_made() {
    let Some((e, rig)) = repository() else { return };
    each_git_command_failed(&rig, |failing| {
        let (status, body) = add(&e);
        let worked = status == Status::Ok;
        assert_eq!(has_branch(&e), worked, "{failing}: {body}");
        assert_eq!(
            worktree(&e).join("a.txt").exists(),
            worked,
            "{failing}: {body}"
        );
        if worked {
            // Cleared again for the next round.
            assert!(git_in(
                &e.sp(""),
                &[
                    "worktree",
                    "remove",
                    "--force",
                    "--",
                    ".galamay/worktrees/w"
                ]
            ));
            assert!(git_in(&e.sp(""), &["branch", "-q", "-D", "galamay/w"]));
        } else {
            assert!(!worktree(&e).exists(), "{failing}: {body}");
        }
        worked
    });
}

#[test]
fn whichever_git_command_fails_a_worktree_is_removed_whole_or_not_at_all() {
    let Some((e, rig)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
    each_git_command_failed(&rig, |failing| {
        let o = e.run1("u", "git.worktree_remove", named(&e));
        let worked = o.status == Status::Ok;
        assert_eq!(
            worktree(&e).join("a.txt").exists(),
            !worked,
            "{failing}: {}",
            o.body
        );
        if worked {
            assert!(!worktree(&e).exists(), "{failing}: {}", o.body);
            assert!(git_in(&e.sp(""), &["branch", "-q", "-D", "galamay/w"]));
            let after = rig.after.lock().unwrap().take();
            e.ok1("t", "git.worktree_add", named(&e));
            *rig.after.lock().unwrap() = after;
        }
        worked
    });
}

#[test]
fn whichever_git_command_fails_a_commit_is_made_whole_or_not_at_all() {
    let Some((e, rig)) = repository() else { return };
    let mut round = 0;
    each_git_command_failed(&rig, |failing| {
        round += 1;
        fs::write(e.sp("a.txt"), format!("round {round}\n")).unwrap();
        let args = json!({"paths": [e.p("a.txt")], "message": "Next"});
        let o = e.run1("t", "git.commit", args);
        let left = !git_in(&e.sp(""), &["diff", "--quiet", "HEAD", "--", "a.txt"]);
        let worked = o.status == Status::Ok;
        assert_eq!(left, !worked, "{failing}: {}", o.body);
        worked
    });
}

#[test]
fn a_worktrees_folder_that_may_only_be_read_takes_no_worktree() {
    let Some((e, _)) = repository() else { return };
    let folder = e.sp(".galamay/worktrees");
    fs::create_dir_all(&folder).unwrap();
    e.node
        .add_scope(&e.p(".galamay/worktrees"), Access::Read)
        .unwrap();
    refused(&e, "git.worktree_add", named(&e), "may only read");
    let bad = json!({"path": e.p(""), "name": "../w"});
    refused(&e, "git.worktree_remove", bad, "name");
}

#[test]
fn a_link_where_the_worktree_would_be_is_not_followed() {
    let Some((e, _)) = repository() else { return };
    fs::create_dir_all(e.sp(".galamay/worktrees")).unwrap();
    dir_link(&worktree(&e), &e.outside);
    let p = e
        .plan("t", &[req("c", "git.worktree_add", named(&e))])
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(fs::read_dir(&e.outside).unwrap().next().is_none());
}

/// What git may write that no real git here does: a remote that only promises
/// files, lines before the first worktree, and links it says it holds.
#[test]
fn what_git_lists_is_read_with_care() {
    let Some((e, rig)) = repository() else { return };
    rig.says("config", "remote.o.promisor\ntrue\0");
    refused(&e, "git.worktree_add", named(&e), "partial clone");
    rig.calm();
    e.ok1("t", "git.worktree_add", named(&e));
    let listed = format!("noise\nworktree {}\nnoise\nlocked\n", fwd(&worktree(&e)));
    rig.answer(
        "list",
        0,
        Box::new(move |_| {
            Ok(GitOutput {
                stdout: listed.clone(),
                cut: false,
            })
        }),
    );
    refused(&e, "git.worktree_remove", named(&e), "locked");
    let inside = json!({"path": e.p(".galamay/worktrees/w"), "name": "x"});
    rig.says("list", "");
    refused(
        &e,
        "git.worktree_add",
        inside.clone(),
        "is itself a worktree",
    );
    rig.fails("list");
    refused(&e, "git.worktree_add", inside, "git broke");
    rig.calm();
    // A .git file that leads elsewhere.
    let other = e.outside.join("other");
    fs::create_dir(&other).unwrap();
    let elsewhere = format!("{}\n", fwd(&other));
    rig.answer(
        "--git-common-dir",
        1,
        Box::new(move |_| {
            Ok(GitOutput {
                stdout: elsewhere.clone(),
                cut: false,
            })
        }),
    );
    refused(&e, "git.worktree_remove", named(&e), "no longer sees");
    // A link the repository holds is no reason to keep the worktree.
    dir_link(&worktree(&e).join("way"), &e.outside);
    if cfg!(unix) {
        // Here git sees the link, so it is made one of the repository.
        assert!(git_in(&worktree(&e), &["add", "way"]));
        assert!(git_in(&worktree(&e), &["commit", "-q", "-m", "A link"]));
    }
    let files = "120000 junk\x00120000 0000 0\tway\x00";
    rig.answer(
        "ls-files",
        0,
        Box::new(move |_| {
            Ok(GitOutput {
                stdout: files.into(),
                cut: false,
            })
        }),
    );
    let p = e.plan("t", &[req("c", "git.worktree_remove", named(&e))]);
    assert_eq!(p[0].verdict, Verdict::NeedsApproval, "{}", p[0].reason);
}

/// A filter that only hands a file through changes nothing on checkout.
#[test]
fn a_filter_that_changes_nothing_stops_no_worktree() {
    let Some((e, _)) = repository() else { return };
    assert!(git_in(&e.sp(""), &["config", "filter.same.smudge", "cat"]));
    assert!(git_in(&e.sp(""), &["config", "filter.none.smudge", ""]));
    fs::write(
        e.sp(".gitattributes"),
        "a.txt filter=same\nb.txt filter=none\n",
    )
    .unwrap();
    fs::write(e.sp("b.txt"), "b").unwrap();
    commit(&e, "Attributes");
    e.ok1("t", "git.worktree_add", named(&e));
    assert!(worktree(&e).join("a.txt").exists());
}

#[test]
fn a_link_within_the_folder_is_in_the_way_of_a_worktree_too() {
    let Some((e, _)) = repository() else { return };
    fs::create_dir_all(e.sp(".galamay/worktrees")).unwrap();
    fs::create_dir(e.sp("elsewhere")).unwrap();
    dir_link(&worktree(&e), &e.sp("elsewhere"));
    refused(&e, "git.worktree_add", named(&e), "is already there");
}

/// Nothing is done to the repository that cannot be written down first.
#[test]
fn a_worktree_change_the_journal_cannot_take_is_not_made() {
    let Some((e, _)) = repository() else { return };
    e.ok1("t", "git.worktree_add", named(&e));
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
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON journal
             BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
        )
        .unwrap();
    let (node, _) = Node::open_with(&data, opts.clone()).unwrap();
    let e = Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    };
    let other = json!({"path": e.p(""), "name": "x"});
    for (tool, args) in [
        ("git.worktree_add", other),
        ("git.worktree_remove", named(&e)),
    ] {
        let o = e.run1("u", tool, args);
        assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
        assert!(o.body.contains("journal"), "{tool}: {}", o.body);
    }
    assert!(worktree(&e).join("a.txt").exists());
    assert!(!e.sp(".galamay/worktrees/x").exists());
}

//! Runs `git.worktree_add` and `git.worktree_remove` once the plan's checks
//! (`crate::worktree`) passed again just before.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use super::{Fail, OpResult, s};
use crate::db::OpRecord;
use crate::node::Inner;
use crate::paths::display;
use crate::text::quote;
use crate::types::Request;
use crate::worktree::{self, BRANCH_PREFIX, EXCLUDE_LINE, Git};

/// Adds [`EXCLUDE_LINE`] to the repository's `info/exclude`, once. Never
/// `.gitignore`, which is the user's own file and shared with others.
fn exclude(common: &Path) -> Result<(), String> {
    let info = common.join("info");
    let file = info.join("exclude");
    let failed = |e: std::io::Error| {
        format!(
            "Could not add {EXCLUDE_LINE} to {}: {}.",
            display(&file),
            crate::text::io_text(&e)
        )
    };
    for p in [&info, &file] {
        if fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!("{} is a link, so it is not changed.", display(p)));
        }
    }
    let old = match fs::read(&file) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(failed(e)),
    };
    if old
        .split(|b| *b == b'\n')
        .any(|l| l.trim_ascii_end() == EXCLUDE_LINE.as_bytes())
    {
        return Ok(());
    }
    let start = if old.is_empty() || old.ends_with(b"\n") {
        ""
    } else {
        "\n"
    };
    fs::create_dir_all(&info).map_err(failed)?;
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file)
        .and_then(|mut f| f.write_all(format!("{start}{EXCLUDE_LINE}\n").as_bytes()))
        .map_err(failed)
}

/// Takes back a worktree this call started to make, and its branch while it
/// still is where HEAD is. Only ever called for those.
fn take_back(git: &Git, top: &Path, rel: &str, branch: &str) {
    let _ = git.change(top, &["worktree", "unlock", rel]);
    let _ = git.change(top, &["worktree", "remove", "--force", "--", rel]);
    let _ = git.change(top, &["branch", "-d", "--", branch]);
}

impl Inner {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn op_worktree_add(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        top: &Path,
        common: &Path,
        name: &str,
        commit: &str,
        from: &str,
    ) -> OpResult {
        let git = self.worktree_git().map_err(Fail::new)?;
        let target = worktree::folder(top, name);
        let rel = worktree::relative_folder(name);
        let branch = format!("{BRANCH_PREFIX}{name}");
        let rec = OpRecord::GitWorktree {
            repo: s(top),
            path: s(&target),
            branch: branch.clone(),
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        let made = exclude(common)
            .and_then(|()| {
                let parent = top.join(".galamay").join("worktrees");
                fs::create_dir_all(&parent).map_err(|e| {
                    format!(
                        "Could not make {}: {}.",
                        display(&parent),
                        crate::text::io_text(&e)
                    )
                })?;
                worktree::check_place(top)?;
                if fs::symlink_metadata(&target).is_ok() {
                    return Err(format!("{} is already there.", display(&target)));
                }
                // Without its files first, so that the filters that apply
                // inside the new folder are seen before any file is written.
                git.change(
                    top,
                    &[
                        "worktree",
                        "add",
                        "--no-checkout",
                        "--quiet",
                        "-b",
                        &branch,
                        "--",
                        &rel,
                        commit,
                    ],
                )
                // git may leave the branch behind; `-d` loses nothing.
                .inspect_err(|_| {
                    let _ = git.change(top, &["branch", "-d", "--", &branch]);
                })
            })
            .and_then(|()| {
                git.check_out(&target)
                    .and_then(|()| match worktree::filtered(&git, &target, "HEAD")? {
                        Some(why) => Err(why),
                        None => Ok(()),
                    })
                    .inspect_err(|_| take_back(&git, top, &rel, &branch))
            });
        if let Err(e) = made {
            return Err(self.fail_row(id, step, &rec, format!("No worktree was made: {e}")));
        }
        self.finish_row(
            id,
            step,
            &rec,
            format!(
                "Made the branch {branch} from {from}, and a worktree of it in {}. Work there for this change: it is a separate copy of the committed files, so changes not committed in {} and ignored files (such as installed packages) are not in it. git.commit there commits to {branch}. When the work is committed, git.worktree_remove with the name {name} removes the folder and keeps the branch. Hooks did not run. Galamay cannot undo this.",
                display(&target),
                display(top)
            ),
        )
    }

    pub(super) fn op_worktree_remove(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        top: &Path,
        name: &str,
        on: Option<&str>,
    ) -> OpResult {
        let git = self.worktree_git().map_err(Fail::new)?;
        let target = worktree::folder(top, name);
        let rel = worktree::relative_folder(name);
        let branch = on
            .map(str::to_string)
            .unwrap_or_else(|| format!("{BRANCH_PREFIX}{name}"));
        let rec = OpRecord::GitWorktree {
            repo: s(top),
            path: s(&target),
            branch: branch.clone(),
        };
        let (id, step) = self.begin(task, r, summary, &rec, None)?;
        // git looks at the files once more itself; no filter of that folder
        // may run while it does.
        let removed = if target.is_dir() {
            git.programs_off(&target)
        } else {
            Ok(Vec::new())
        }
        .and_then(|mut args| {
            args.extend(["worktree", "remove", "--", &rel].map(String::from));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            git.change(top, &args)
        });
        // When a program uses the folder, git deletes the files, forgets the
        // worktree and fails all the same.
        let mut left = "";
        if let Err(e) = removed {
            if worktree::gone(&git, top, &target) {
                if !worktree::clear_empty(&target) {
                    left = " Its folder could not be deleted completely, probably because a program still uses it. Delete what is left once that program has ended.";
                }
            } else {
                return Err(self.fail_row(
                    id,
                    step,
                    &rec,
                    format!("The worktree was not removed: {e}"),
                ));
            }
        }
        let shown = quote(&branch, 200);
        let ahead = git
            .line(
                top,
                &["rev-list", "--count", &format!("HEAD..refs/heads/{branch}")],
            )
            .and_then(|n| n.parse::<u64>().ok());
        let merge = match ahead {
            Some(0) => format!(
                "It has no commits that the branch checked out in {} does not have.",
                display(top)
            ),
            _ => format!(
                "To bring its work into the branch checked out in {}, run git merge {shown} there (the user, or proc.run).",
                display(top)
            ),
        };
        self.finish_row(
            id,
            step,
            &rec,
            format!(
                "Removed the worktree {}. The branch {shown} is kept. {merge} Galamay cannot undo this.{left}",
                display(&target)
            ),
        )
    }
}

#[cfg(test)]
mod refusal_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn no_worktree_is_touched_once_git_is_gone() {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
        let mut inner = node.lock().unwrap();
        let _gone = crate::fault::arm("git.find", &inner.data_dir, 0, std::io::ErrorKind::NotFound);
        let request: Request =
            serde_json::from_value(serde_json::json!({"id": "c1", "tool": "git.worktree_add"}))
                .unwrap();
        let top = d.path();
        let added = inner
            .op_worktree_add("t", &request, "s", top, top, "w", "HEAD", "HEAD")
            .unwrap_err();
        let removed = inner
            .op_worktree_remove("t", &request, "s", top, "w", None)
            .unwrap_err();
        for why in [added, removed] {
            assert!(why.body.starts_with("Git was not found"), "{}", why.body);
        }
        assert!(!top.join(".galamay").exists());
    }
}

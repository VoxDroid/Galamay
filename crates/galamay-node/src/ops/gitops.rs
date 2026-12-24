//! `fs.diff` and the git tools (section 6).

use std::fs;
use std::path::Path;

use super::{Fail, OpResult, s};
use crate::db::OpRecord;
use crate::find;
use crate::node::Inner;
use crate::paths::display;
use crate::policy::GitAction;
use crate::text::{quote, thousands};
use crate::types::Request;

/// Longest line of a diff or log shown, in characters.
const LINE_CHARS: usize = 1_000;

/// One page of `lines` from `offset`: a first line from `head`, and a last
/// line giving the next offset when more follow.
fn page(
    head: impl Fn(usize, u64) -> String,
    lines: &[&str],
    offset: u64,
    tool: &str,
) -> Result<String, Fail> {
    let total = lines.len() as u64;
    if offset >= total {
        return Err(Fail::new(format!(
            "Offset {offset} is past the end: there are {} lines, so offsets go from 0 to {}.",
            thousands(total),
            total.saturating_sub(1)
        )));
    }
    let from = usize::try_from(offset).unwrap_or(usize::MAX);
    let shown: Vec<String> = lines
        .iter()
        .skip(from)
        .take(find::MAX_PAGE_LINES)
        .map(|l| crate::text::cut_shown_end(l, LINE_CHARS).0)
        .collect();
    let tail_for = |next: u64| {
        format!("There are more: call {tool} with \"offset\": {next} to see the next lines.")
    };
    let big = total.saturating_add(1);
    let room = find::page_room(&head(usize::MAX, big), &tail_for(big), &[]);
    let (lines_page, n) = find::fill_page(&shown, room);
    let next = offset + n as u64;
    let tail = (next < total).then(|| tail_for(next));
    Ok(find::join_page(
        &head(n, offset),
        &lines_page,
        &[],
        tail.as_deref(),
    ))
}

/// The text of a file to compare: UTF-8, at most the size compared line by
/// line.
fn text_of(p: &Path) -> Result<String, Fail> {
    let shown = display(p);
    let meta = fs::metadata(p).map_err(|e| {
        Fail::new(format!(
            "Could not read {shown}: {}.",
            crate::text::io_text(&e)
        ))
    })?;
    if !meta.is_file() {
        return Err(Fail::new(format!("{shown} is not a file.")));
    }
    if meta.len() > crate::content::DIFF_MAX_BYTES as u64 {
        return Err(Fail::new(format!(
            "{shown} is larger than {}, the most fs.diff compares.",
            crate::text::bytes(crate::content::DIFF_MAX_BYTES as u64)
        )));
    }
    let data = fs::read(p).map_err(|e| {
        Fail::new(format!(
            "Could not read {shown}: {}.",
            crate::text::io_text(&e)
        ))
    })?;
    String::from_utf8(data)
        .map_err(|_| Fail::new(format!("{shown} is not UTF-8 text, so it is not compared.")))
}

impl Inner {
    /// `fs.diff`: a unified diff of `base` (another file, or a saved
    /// version) against `path`, a page at a time.
    pub(super) fn op_diff(
        &self,
        task: &str,
        path: &Path,
        other: Option<&Path>,
        base: Option<&(String, String)>,
        offset: u64,
    ) -> Result<String, Fail> {
        let shown = display(path);
        let new = text_of(path)?;
        let (old, old_name) = match (other, base) {
            (Some(o), _) => (text_of(o)?, display(o)),
            (None, Some((hash, words))) => {
                let data = self
                    .blob_path(hash)
                    .and_then(|b| fs::read(b).ok())
                    .ok_or_else(|| {
                        Fail::new("The saved version is no longer in Galamay's store.".into())
                    })?;
                let text = String::from_utf8(data).map_err(|_| {
                    Fail::new("The saved version is not UTF-8 text, so it is not compared.".into())
                })?;
                (text, format!("{shown} ({words})"))
            }
            (None, None) => return Err(Fail::new("Nothing to compare with.".into())),
        };
        let (a, b) = match other {
            // fs.diff path other: how other must change to become path.
            Some(_) => (old_name.clone(), shown.clone()),
            None => (old_name.clone(), format!("{shown} (now)")),
        };
        if old == new {
            return Ok(format!("{a} and {b} are the same."));
        }
        let diff = similar::TextDiff::configure()
            .algorithm(similar::Algorithm::Myers)
            .timeout(std::time::Duration::from_secs(2))
            .diff_lines(&old, &new)
            .unified_diff()
            .context_radius(3)
            .header(&a, &b)
            .to_string();
        let lines: Vec<&str> = diff.lines().collect();
        self.taint_for(task, &shown)?;
        let total = lines.len();
        page(
            |n, at| {
                format!(
                    "Changes from {a} to {b}: {} diff lines; this page shows {} from line offset {at}. Lines starting with - are removed, + added.",
                    thousands(total as u64),
                    thousands(n.min(total) as u64)
                )
            },
            &lines,
            offset,
            "fs.diff",
        )
    }

    /// The git tools.
    pub(super) fn op_git(
        &mut self,
        task: &str,
        r: &Request,
        summary: &str,
        g: GitAction,
    ) -> OpResult {
        let empty = self.data_dir.join("git-empty");
        let runner = self.opts.git.clone();
        let program = self.find_git().map_err(Fail::new)?;
        let git = |top: &Path, args: Vec<String>, stdin: Option<&[u8]>, reading: bool| {
            crate::git::run(
                runner.as_ref(),
                &program,
                top,
                &empty,
                &args,
                stdin,
                reading,
            )
            .map_err(Fail::new)
        };
        let sv = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<String>>();
        match g {
            GitAction::Status { top, rel } => {
                let mut args = sv(&[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "-b",
                    "--untracked-files=all",
                    "--ignore-submodules=all",
                    "--",
                ]);
                args.push(rel.clone());
                let out = git(&top, args, None, true)?;
                let mut branch = String::new();
                let mut lines: Vec<String> = Vec::new();
                let mut parts = out.stdout.split('\0').filter(|p| !p.is_empty());
                while let Some(e) = parts.next() {
                    if let Some(b) = e.strip_prefix("## ") {
                        branch = b.to_string();
                        continue;
                    }
                    let (code, name) = e.split_at(e.len().min(3));
                    let code = code.trim_end();
                    let code = format!("{code:<2}");
                    if code.contains('R') || code.contains('C') {
                        let from = parts.next().unwrap_or("");
                        lines.push(format!("{code} {name} (from {from})"));
                    } else {
                        lines.push(format!("{code} {name}"));
                    }
                }
                let at = if rel == "." {
                    String::new()
                } else {
                    format!(" below {}", quote(&rel, 512))
                };
                let mut body = format!(
                    "Git status of the repository {}{at}. Branch: {}.",
                    display(&top),
                    if branch.is_empty() {
                        "unknown".to_string()
                    } else {
                        quote(&branch, 300)
                    }
                );
                if lines.is_empty() {
                    body.push_str("\nNothing staged, changed or untracked here.");
                    return Ok((body, None));
                }
                body.push_str(&format!(
                    "\n{} {}. Codes: the first column is staged, the second not staged; M changed, A added, D deleted, R renamed, ?? untracked.",
                    thousands(lines.len() as u64),
                    if lines.len() == 1 { "entry" } else { "entries" }
                ));
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                let room =
                    crate::tools::result_body_limit().saturating_sub(body.chars().count() + 200);
                let (shown, n) = find::fill_page(&lines, room);
                for l in shown {
                    body.push('\n');
                    body.push_str(l);
                }
                if n < refs.len() {
                    body.push_str(&format!(
                        "\n{} more entries are not shown; call git.status on a smaller folder.",
                        thousands((refs.len() - n) as u64)
                    ));
                }
                Ok((body, None))
            }
            GitAction::Diff {
                top,
                rel,
                staged,
                commit,
                offset,
            } => {
                let mut args = sv(&[
                    "diff",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--ignore-submodules=all",
                ]);
                if staged {
                    args.push("--cached".into());
                }
                if let Some(c) = &commit {
                    args.push(c.clone());
                }
                args.push("--".into());
                args.push(rel.clone());
                let out = git(&top, args, None, true)?;
                let what = match (staged, &commit) {
                    (true, _) => "staged changes".to_string(),
                    (false, Some(c)) => format!("changes since {}", quote(c, 64)),
                    (false, None) => "changes not staged".to_string(),
                };
                let shown = display(&top.join(&rel));
                if out.stdout.trim().is_empty() {
                    return Ok((format!("No {what} in {shown}."), None));
                }
                self.taint_for(task, &shown)?;
                let lines: Vec<&str> = out.stdout.lines().collect();
                let total = lines.len();
                let cut = out.cut;
                page(
                    |n, at| {
                        format!(
                            "Git diff of {shown}, {what}: {} lines{}; this page shows {} from line offset {at}.",
                            thousands(total as u64),
                            if cut { " (the diff was cut at 8 MiB)" } else { "" },
                            thousands(n.min(total) as u64)
                        )
                    },
                    &lines,
                    offset,
                    "git.diff",
                )
                .map(|b| (b, None))
            }
            GitAction::Log {
                top,
                rel,
                count,
                offset,
            } => {
                let mut args = sv(&[
                    "log",
                    "--no-color",
                    "--no-textconv",
                    "--no-ext-diff",
                    "--format=%h%x09%ad%x09%an%x09%s",
                    "--date=short",
                ]);
                args.push(format!("--max-count={count}"));
                args.push(format!("--skip={offset}"));
                args.push("--".into());
                args.push(rel.clone());
                let out = git(&top, args, None, true)?;
                let shown = display(&top.join(&rel));
                let lines: Vec<String> = out
                    .stdout
                    .lines()
                    .map(|l| crate::text::cut_shown_end(&l.replace('\t', "  "), LINE_CHARS).0)
                    .collect();
                if lines.is_empty() {
                    return Ok((
                        if offset > 0 {
                            format!("No more commits touch {shown} after offset {offset}.")
                        } else {
                            format!("No commits touch {shown}.")
                        },
                        None,
                    ));
                }
                self.taint_for(task, &shown)?;
                let mut body = format!(
                    "Commits that touch {shown}, newest first, from offset {offset}: hash, date, author, subject."
                );
                let room =
                    crate::tools::result_body_limit().saturating_sub(body.chars().count() + 200);
                let (page_lines, n) = find::fill_page(&lines, room);
                for l in page_lines {
                    body.push('\n');
                    body.push_str(l);
                }
                if n as u64 == count || n < lines.len() {
                    body.push_str(&format!(
                        "\nFor older commits call git.log with \"offset\": {}.",
                        offset + n as u64
                    ));
                }
                Ok((body, None))
            }
            GitAction::Commit { top, rels, message } => {
                let mut rec = OpRecord::GitCommit {
                    repo: s(&top),
                    commit: None,
                };
                let (id, step) = self.begin(task, r, summary, &rec, None)?;
                let mut add = sv(&["add", "-A", "--"]);
                add.extend(rels.iter().cloned());
                if let Err(e) = git(&top, add, None, false) {
                    return Err(self.fail_row(
                        id,
                        step,
                        &rec,
                        format!("Nothing was committed: {}", e.body),
                    ));
                }
                let mut commit = sv(&["commit", "--no-verify", "--only", "-F", "-", "--"]);
                commit.extend(rels.iter().cloned());
                if let Err(e) = git(&top, commit, Some(message.as_bytes()), false) {
                    return Err(self.fail_row(
                        id,
                        step,
                        &rec,
                        format!(
                            "Nothing was committed: {} The paths may now be staged (git add).",
                            e.body
                        ),
                    ));
                }
                let hash = git(&top, sv(&["rev-parse", "HEAD"]), None, true)
                    .map(|o| o.stdout.trim().to_string())
                    .unwrap_or_default();
                let short: String = hash.chars().take(10).collect();
                rec = OpRecord::GitCommit {
                    repo: s(&top),
                    commit: (!hash.is_empty()).then_some(hash),
                };
                self.finish_row(
                    id,
                    step,
                    &rec,
                    format!(
                        "Committed {} in {} as {short}. Hooks did not run and the commit is not signed. Galamay cannot undo a commit.",
                        if rels.len() == 1 {
                            "1 path".to_string()
                        } else {
                            format!("{} paths", rels.len())
                        },
                        display(&top)
                    ),
                )
            }
            GitAction::WorktreeAdd {
                top,
                common,
                name,
                commit,
                from,
            } => self.op_worktree_add(task, r, summary, &top, &common, &name, &commit, &from),
            GitAction::WorktreeRemove { top, name, branch } => {
                self.op_worktree_remove(task, r, summary, &top, &name, branch.as_deref())
            }
        }
    }
}

#[cfg(test)]
mod refusal_tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_comparison_with_nothing_and_a_git_that_is_gone_are_said() {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
        let file = d.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let mut inner = node.lock().unwrap();
        let why = inner.op_diff("t", &file, None, None, 0).unwrap_err();
        assert_eq!(why.body, "Nothing to compare with.");
        // Git was there when the call was planned and is not now.
        let _gone = crate::fault::arm("git.find", &inner.data_dir, 0, std::io::ErrorKind::NotFound);
        let request: Request =
            serde_json::from_value(serde_json::json!({"id": "c1", "tool": "git.status"})).unwrap();
        let status = GitAction::Status {
            top: d.path().to_path_buf(),
            rel: ".".into(),
        };
        let why = inner.op_git("t", &request, "s", status).unwrap_err();
        assert!(why.body.starts_with("Git was not found"), "{}", why.body);
    }
}

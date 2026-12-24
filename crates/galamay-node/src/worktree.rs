//! `git.worktree_add` and `git.worktree_remove` (section 6, "Git"): a branch
//! `galamay/<name>` with its own copy of the files at
//! `<repository>/.galamay/worktrees/<name>`, inside the granted folder, so no
//! new grant is needed. This holds what is checked before the user is asked;
//! `ops/worktree.rs` runs the change.

use std::fs;
use std::path::{Path, PathBuf};

use crate::git::GitRunner;
use crate::node::Inner;
use crate::paths::{self, display};
use crate::policy::{Action, GitAction, effect};
use crate::text::quote;
use crate::types::{Effect, Kind};

/// What comes before the name in the branch.
pub(crate) const BRANCH_PREFIX: &str = "galamay/";
/// The line of the repository's `info/exclude` that keeps the worktrees out
/// of its status. Only they: the rest of `.galamay` stays as it was.
pub(crate) const EXCLUDE_LINE: &str = "/.galamay/worktrees/";
/// Longest name of a worktree, in characters.
const NAME_MAX: usize = 64;
/// Files asked about in one `git check-attr`.
const ATTR_CHUNK: usize = 2_000;
/// Most file names one refusal lists.
const NAMES_SHOWN: usize = 5;

/// The name of a worktree: it becomes a folder name and the last part of a
/// branch name, so only what both take.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    let ok = name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        && !name.contains("..")
        && !name.ends_with('.')
        && !name.to_ascii_lowercase().ends_with(".lock")
        && !device;
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a name a worktree can have: 1 to {NAME_MAX} letters, digits, dashes, underscores and dots, starting with a letter or digit, without two dots in a row, not ending with a dot or .lock, and not a device name such as con.",
            quote(name, 80)
        ))
    }
}

/// Where the worktree `name` of the repository `top` is.
pub(crate) fn folder(top: &Path, name: &str) -> PathBuf {
    top.join(".galamay").join("worktrees").join(name)
}

/// The same folder as git is told it, relative to the repository.
pub(crate) fn relative_folder(name: &str) -> String {
    format!(".galamay/worktrees/{name}")
}

/// `.galamay` and `.galamay/worktrees` must be real folders, or not there
/// yet: a link or junction would put the copy somewhere else.
pub(crate) fn check_place(top: &Path) -> Result<(), String> {
    for p in [top.join(".galamay"), top.join(".galamay").join("worktrees")] {
        match crate::fault::at("worktree.look", &p).and_then(|()| fs::symlink_metadata(&p)) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(format!(
                    "{} is a link (a symlink or junction), so Galamay makes and removes no worktree there.",
                    display(&p)
                ));
            }
            Ok(m) if !m.is_dir() => {
                return Err(format!("{} is not a folder.", display(&p)));
            }
            Ok(_) => {}
            Err(e) if paths::is_missing(&e) => {}
            Err(e) => {
                return Err(format!(
                    "Could not look at {}: {}.",
                    display(&p),
                    crate::text::io_text(&e)
                ));
            }
        }
    }
    Ok(())
}

/// Git as the git tools run it: the safe settings, no shell.
pub(crate) struct Git {
    pub runner: Option<GitRunner>,
    pub program: PathBuf,
    pub empty: PathBuf,
}

impl Git {
    fn call(
        &self,
        cwd: &Path,
        args: &[&str],
        stdin: Option<&[u8]>,
        reading: bool,
    ) -> Result<crate::git::GitOutput, String> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
        crate::git::run(
            self.runner.as_ref(),
            &self.program,
            cwd,
            &self.empty,
            &args,
            stdin,
            reading,
        )
    }

    /// A command that only reads.
    pub(crate) fn read(&self, cwd: &Path, args: &[&str]) -> Result<crate::git::GitOutput, String> {
        self.call(cwd, args, None, true)
    }

    /// The first line a command writes, or `None` when it fails or writes
    /// nothing.
    pub(crate) fn line(&self, cwd: &Path, args: &[&str]) -> Option<String> {
        let out = self.read(cwd, args).ok()?;
        let line = out.stdout.lines().next()?.trim_end_matches('\r');
        (!line.is_empty()).then(|| line.to_string())
    }

    /// A command that changes the repository.
    pub(crate) fn change(&self, cwd: &Path, args: &[&str]) -> Result<(), String> {
        self.call(cwd, args, None, false).map(|_| ())
    }

    /// Writes the files of a new working folder, which may take longer than
    /// other commands. The filters turned off are those that apply there.
    pub(crate) fn check_out(&self, wt: &Path) -> Result<(), String> {
        crate::git::run_long(
            self.runner.as_ref(),
            &self.program,
            wt,
            &self.empty,
            &["reset".into(), "--hard".into(), "--quiet".into()],
        )
        .map(|_| ())
    }

    /// Git's settings as seen from `cwd`, or those in `file` only.
    fn settings(
        &self,
        cwd: &Path,
        file: Option<&str>,
    ) -> Result<Vec<(String, Option<String>)>, String> {
        crate::git::settings(self.runner.as_ref(), &self.program, cwd, &self.empty, file)
    }

    /// The settings that turn off the filters and hooks git sees in `dir`,
    /// for a command run elsewhere that looks into that folder.
    pub(crate) fn programs_off(&self, dir: &Path) -> Result<Vec<String>, String> {
        crate::git::programs_off(self.runner.as_ref(), &self.program, dir, &self.empty)
    }

    /// A folder git names, relative ones from `cwd`, as resolved paths are
    /// spelled.
    fn folder_of(&self, cwd: &Path, what: &str) -> Result<PathBuf, String> {
        let line = self
            .line(cwd, &["rev-parse", what])
            .ok_or_else(|| format!("Git did not say where {} is.", display(cwd)))?;
        let p = PathBuf::from(line);
        let p = if p.is_absolute() {
            p
        } else {
            crate::git::plain(cwd).join(p)
        };
        fs::canonicalize(&p).map_err(|e| {
            format!(
                "Could not reach the git folder {}: {}.",
                display(&p),
                crate::text::io_text(&e)
            )
        })
    }
}

/// One entry of `git worktree list`.
#[derive(Debug, Clone, Default)]
pub(crate) struct Listed {
    pub path: String,
    pub head: String,
    /// The branch checked out there; `None` when the HEAD is detached.
    pub branch: Option<String>,
    pub locked: bool,
}

/// The worktrees git has for the repository, the main one first.
pub(crate) fn list(git: &Git, top: &Path) -> Result<Vec<Listed>, String> {
    let out = git.read(top, &["worktree", "list", "--porcelain"])?;
    if out.cut {
        return Err("The repository has too many worktrees to list.".into());
    }
    let mut all: Vec<Listed> = Vec::new();
    for line in out.stdout.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(p) = line.strip_prefix("worktree ") {
            all.push(Listed {
                path: p.to_string(),
                ..Listed::default()
            });
        } else if let Some(entry) = all.last_mut() {
            if let Some(h) = line.strip_prefix("HEAD ") {
                entry.head = h.to_string();
            } else if let Some(b) = line.strip_prefix("branch refs/heads/") {
                entry.branch = Some(b.to_string());
            } else if line == "locked" || line.starts_with("locked ") {
                entry.locked = true;
            }
        }
    }
    Ok(all)
}

/// Whether git's spelling `listed` names the folder `p`, which may be gone.
fn names(listed: &str, p: &Path) -> bool {
    names_on(cfg!(windows), listed, p)
}

/// [`names`] on a system that is Windows, where case does not count, or not.
fn names_on(windows: bool, listed: &str, p: &Path) -> bool {
    if let Ok(real) = fs::canonicalize(listed) {
        return fs::canonicalize(p).is_ok_and(|p| p == real);
    }
    let flat = |s: String| {
        let s = s.replace('\\', "/");
        if windows { s.to_lowercase() } else { s }
    };
    flat(listed.to_string()) == flat(crate::git::plain(p).to_string_lossy().into_owned())
}

/// The files of `rev` that a filter would rewrite on checkout, with the
/// filter's name. Galamay runs no filter, so such a copy would hold the
/// stored form (for Git LFS, pointers) in place of the files.
pub(crate) fn filtered(git: &Git, cwd: &Path, rev: &str) -> Result<Option<String>, String> {
    // Git LFS counts even where it is not set up.
    let mut drivers: Vec<String> = vec!["lfs".into()];
    for (key, value) in git.settings(cwd, None)? {
        let Some((name, var)) = key.strip_prefix("filter.").and_then(|k| k.rsplit_once('.')) else {
            continue;
        };
        let real = value.is_some_and(|v| !v.is_empty() && v != "cat");
        if matches!(var, "smudge" | "process") && real {
            drivers.push(name.to_string());
        }
    }
    let files = git.read(cwd, &["ls-tree", "-r", "-z", "--name-only", rev])?;
    if files.cut {
        return Err("The repository has too many files for Galamay to check which of them need a filter, so it makes no worktree of it.".into());
    }
    let files: Vec<&str> = files.stdout.split('\0').filter(|f| !f.is_empty()).collect();
    Ok(first_filtered(git, cwd, &files, &drivers)?.map(|(file, value)| {
        format!(
            "{} is stored through the filter `{}`{}. Galamay runs no filters, so a worktree would hold the stored form in place of such files, and none is made. The user can make it with git worktree add.",
            quote(&file, 200),
            quote(&value, 64),
            if value == "lfs" { " (Git LFS)" } else { "" }
        )
    }))
}

/// Why a commit of `rels` is not made: it would add a changed file that Git
/// LFS keeps. Galamay runs no filters, so the commit would hold the whole
/// file in place of its pointer.
pub(crate) fn lfs_change(git: &Git, top: &Path, rels: &[String]) -> Result<Option<String>, String> {
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--no-renames",
        "--untracked-files=all",
        "--ignore-submodules=all",
        "--",
    ];
    args.extend(rels.iter().map(String::as_str));
    let out = git.read(top, &args)?;
    if out.cut {
        return Err(
            "There are too many changed files for Galamay to check; commit fewer paths at a time."
                .into(),
        );
    }
    let files: Vec<&str> = out
        .stdout
        .split('\0')
        .filter(|e| e.get(1..2).is_some_and(|c| c != "D") && !e.starts_with("D "))
        .filter_map(|e| e.get(3..))
        .collect();
    Ok(
        first_filtered(git, top, &files, &["lfs".into()])?.map(|(file, _)| {
            format!(
                "{} is kept by Git LFS. Galamay runs no filters, so the commit would hold the whole file in place of its pointer, and it is not made. The user can commit it, or leave such files out of the paths.",
                quote(&file, 200)
            )
        }),
    )
}

/// The first of `files` whose `filter` attribute is one of `drivers`, with
/// that filter's name.
fn first_filtered(
    git: &Git,
    cwd: &Path,
    files: &[&str],
    drivers: &[String],
) -> Result<Option<(String, String)>, String> {
    for chunk in files.chunks(ATTR_CHUNK) {
        let input: String = chunk.iter().flat_map(|f| [f, "\0"]).collect();
        let out = git.call(
            cwd,
            &["check-attr", "-z", "--stdin", "filter"],
            Some(input.as_bytes()),
            true,
        )?;
        if out.cut {
            return Err("Git wrote more about the files' attributes than Galamay reads, so nothing was done.".into());
        }
        let mut parts = out.stdout.split('\0');
        while let (Some(file), Some(_), Some(value)) = (parts.next(), parts.next(), parts.next()) {
            if drivers.iter().any(|d| d == value) {
                return Ok(Some((file.to_string(), value.to_string())));
            }
        }
    }
    Ok(None)
}

/// A repository `git.worktree_add` and `git.worktree_remove` may work on.
struct Repo {
    top: PathBuf,
    /// Its git folder.
    common: PathBuf,
}

/// Whether git has no worktree at `target` any more.
pub(crate) fn gone(git: &Git, top: &Path, target: &Path) -> bool {
    list(git, top).is_ok_and(|all| !all.iter().any(|l| names(&l.path, target)))
}

/// Removes `dir` as far as it holds nothing but empty folders. Returns
/// whether it is gone. Files and links stay.
pub(crate) fn clear_empty(dir: &Path) -> bool {
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                clear_empty(&e.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
    fs::symlink_metadata(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// What keeps a worktree from being removed: changed, untracked or ignored
/// files, a filled submodule folder, or a link.
fn check_removable(git: &Git, wt: &Path, common: &Path) -> Result<(), String> {
    let shown = display(wt);
    let real = git.line(wt, &["rev-parse", "--show-toplevel"]);
    if !real.as_deref().is_some_and(|r| names(r, wt))
        || git.folder_of(wt, "--git-common-dir")? != common
    {
        return Err(format!(
            "git no longer sees {shown} as a worktree of this repository (its .git file is missing or changed), so Galamay leaves it."
        ));
    }
    let out = git.read(
        wt,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored",
            "--ignore-submodules=all",
        ],
    )?;
    let mut found: Vec<String> = Vec::new();
    let mut parts = out.stdout.split('\0').filter(|p| !p.is_empty());
    while let Some(entry) = parts.next() {
        let (code, name) = entry.split_at(entry.len().min(3));
        // A rename or copy gives the old name as its own part.
        if code.contains('R') || code.contains('C') {
            let _ = parts.next();
        }
        found.push(format!("{}{}", code, quote(name, 200)));
    }
    let only_git =
        || fs::read_dir(wt).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| e.file_name() == ".git")));
    if !found.is_empty() && only_git() {
        return Err(format!(
            "Every file of the worktree {shown} is missing, as after a stop while it was made or removed. Commit nothing there: that would delete the files on its branch. The user can clear it with git worktree remove --force in the repository."
        ));
    }
    if !found.is_empty() {
        let more = found.len().saturating_sub(NAMES_SHOWN);
        found.truncate(NAMES_SHOWN);
        return Err(format!(
            "{shown} has files that are not committed: {}{}. Removing the worktree would delete them for good, so nothing is removed. Commit them with git.commit, or delete them first. Files the repository ignores (!!), such as build output, count too.",
            found.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ));
    }
    // git status does not look into a submodule's folder.
    if fs::symlink_metadata(wt.join(".gitmodules")).is_ok() {
        for (key, path) in git.settings(wt, Some(".gitmodules"))? {
            let Some(path) =
                path.filter(|_| key.starts_with("submodule.") && key.ends_with(".path"))
            else {
                continue;
            };
            if fs::read_dir(wt.join(&path)).is_ok_and(|mut d| d.next().is_some()) {
                return Err(format!(
                    "The submodule folder {} in {shown} is not empty, and Galamay cannot tell whether it holds work, so nothing is removed.",
                    quote(&path, 200)
                ));
            }
        }
    }
    check_links(git, wt)
}

/// Removing a folder must never reach through a link out of it: only the
/// links the repository itself holds are accepted.
fn check_links(git: &Git, wt: &Path) -> Result<(), String> {
    let mut links: Vec<String> = Vec::new();
    let mut folders = vec![wt.to_path_buf()];
    while let Some(dir) = folders.pop() {
        let unread = |e: std::io::Error| {
            format!(
                "Could not look inside {} ({}), so nothing is removed.",
                display(&dir),
                crate::text::io_text(&e)
            )
        };
        for entry in crate::durable::entries(&dir).map_err(unread)? {
            let (entry, kind) = entry
                .and_then(|e| e.file_type().map(|kind| (e, kind)))
                .map_err(unread)?;
            if kind.is_symlink() {
                // What is found below the folder has its path there.
                let path = entry.path();
                let rel = path.strip_prefix(wt).ok();
                links.extend(rel.map(|rel| rel.to_string_lossy().replace('\\', "/")));
            } else if kind.is_dir() {
                folders.push(entry.path());
            }
        }
    }
    if links.is_empty() {
        return Ok(());
    }
    let out = git.read(wt, &["ls-files", "-s", "-z"])?;
    // Lines of `<mode> <object> <stage>\t<path>`; 120000 is a symlink.
    let tracked: std::collections::HashSet<&str> = out
        .stdout
        .split('\0')
        .filter(|l| l.starts_with("120000 "))
        .filter_map(|l| l.split_once('\t').map(|(_, p)| p))
        .collect();
    match links.iter().find(|l| !tracked.contains(l.as_str())) {
        None => Ok(()),
        Some(l) => Err(format!(
            "{} is a link (a symlink or junction) that the repository does not hold. Removing the worktree could reach what it points to, so nothing is removed. Remove the link first.",
            display(&wt.join(l))
        )),
    }
}

impl Inner {
    /// Git for the worktree tools.
    pub(crate) fn worktree_git(&self) -> Result<Git, String> {
        Ok(Git {
            runner: self.opts.git.clone(),
            program: self.find_git()?,
            empty: self.data_dir.join("git-empty"),
        })
    }

    /// The repository `path` is in, when a worktree of it may be made: its
    /// own repository (not bare, a submodule or itself a worktree), with its
    /// top folder and git folder in a folder granted read and write.
    fn worktree_repo(&self, git: &Git, path: &str) -> Result<Repo, String> {
        let c = self.check_path(path, true)?;
        let p = c.res.path;
        let dir = match fs::metadata(&p) {
            Ok(m) if m.is_dir() => p.clone(),
            _ => p.parent().map(Path::to_path_buf).unwrap_or(p.clone()),
        };
        if git
            .line(&dir, &["rev-parse", "--is-bare-repository"])
            .as_deref()
            == Some("true")
        {
            return Err(format!(
                "{} is in a bare repository, which has no working folder to make a worktree in.",
                display(&dir)
            ));
        }
        let top = crate::git::top_level(git.runner.as_ref(), &git.program, &dir, &git.empty)?;
        // The worktree is inside the repository, so both must be granted.
        let needs = |p: &Path, what: &str| {
            self.check_path(&p.to_string_lossy(), true).map(|c| c.res.path).map_err(|e| {
                format!(
                    "A worktree changes {what} {}, which must be inside a folder granted read and write: {e}",
                    display(p)
                )
            })
        };
        let top = needs(&top, "the repository")?;
        let common = git.folder_of(&top, "--git-common-dir")?;
        if git.folder_of(&top, "--git-dir")? != common {
            let main = list(git, &top)?
                .first()
                .map(|l| display(Path::new(&l.path)))
                .unwrap_or_default();
            return Err(format!(
                "{} is itself a worktree of the repository {main}. Give that folder as path.",
                display(&top)
            ));
        }
        if let Some(above) = git.line(&top, &["rev-parse", "--show-superproject-working-tree"]) {
            return Err(format!(
                "{} is a submodule of {}. Galamay makes worktrees of a repository of its own, not of a submodule.",
                display(&top),
                quote(&above, 512)
            ));
        }
        let common = needs(&common, "the git folder")?;
        Ok(Repo { top, common })
    }

    /// Plans `git.worktree_add`: everything that would make it fail is
    /// refused before the user is asked.
    pub(crate) fn plan_worktree_add(
        &self,
        path: &str,
        name: &str,
    ) -> Result<(Kind, Action, String, Vec<Effect>), String> {
        check_name(name)?;
        let git = self.worktree_git()?;
        let Repo { top, common } = self.worktree_repo(&git, path)?;
        let shown = display(&top);
        // Checking out in a partial clone fetches from the network, with
        // whatever program the repository names for it.
        let partial = git.settings(&top, None)?.iter().any(|(key, value)| {
            let named = key == "extensions.partialclone"
                || key.starts_with("remote.") && key.ends_with(".promisor");
            named && value.as_deref() != Some("false")
        });
        if partial {
            return Err(format!(
                "{shown} is a partial clone, so a checkout would fetch files over the network. Galamay makes no worktree of it."
            ));
        }
        let commit = git
            .line(&top, &["rev-parse", "--verify", "-q", "HEAD^{commit}"])
            .ok_or_else(|| {
                format!(
                    "{shown} has no commit yet, so there is nothing to branch from. Commit first."
                )
            })?;
        let branch = format!("{BRANCH_PREFIX}{name}");
        let refs = git.read(
            &top,
            // Where file names ignore case, so do branch names.
            &[
                "for-each-ref",
                "--format=%(refname)",
                "refs/heads/[Gg][Aa][Ll][Aa][Mm][Aa][Yy]",
                "refs/heads/[Gg][Aa][Ll][Aa][Mm][Aa][Yy]/**",
            ],
        )?;
        let wanted = format!("refs/heads/{branch}").to_lowercase();
        for r in refs.stdout.lines() {
            let r = r.trim_end_matches('\r').to_lowercase();
            if r == "refs/heads/galamay" {
                return Err(format!(
                    "{shown} has a branch named galamay, so git cannot make branches whose name starts with galamay/."
                ));
            }
            if r == wanted || r.starts_with(&format!("{wanted}/")) {
                return Err(format!(
                    "The branch {branch} already exists in {shown}. Pick another name; to go on with that branch, the user can check it out."
                ));
            }
        }
        check_place(&top)?;
        let target = folder(&top, name);
        let c = self.check_path(&target.to_string_lossy(), true)?;
        if c.res.link.is_some() || c.res.exists() {
            return Err(format!(
                "{} is already there. Work in it, or pick another name.",
                display(&target)
            ));
        }
        if list(&git, &top)?.iter().any(|l| names(&l.path, &target)) {
            return Err(format!(
                "git still has a worktree at {}, whose folder is gone. git.worktree_remove with the name {name} clears it.",
                display(&target)
            ));
        }
        if let Some(why) = filtered(&git, &top, &commit)? {
            return Err(why);
        }
        let short: String = commit.chars().take(10).collect();
        let from = match git.line(&top, &["symbolic-ref", "-q", "--short", "HEAD"]) {
            Some(b) => format!("{} at {short}", quote(&b, 200)),
            None => format!("commit {short} (the HEAD is detached)"),
        };
        let summary = format!(
            "Make the branch {branch} and a worktree of it in {} (repository {shown}, from {from})",
            display(&target)
        );
        let effects = vec![effect("write", None, Some(&target))];
        Ok((
            Kind::Write,
            Action::Git(GitAction::WorktreeAdd {
                top,
                common,
                name: name.to_string(),
                commit,
                from,
            }),
            summary,
            effects,
        ))
    }

    /// Plans `git.worktree_remove`: only a worktree of Galamay's own, with
    /// nothing in it that would be lost.
    pub(crate) fn plan_worktree_remove(
        &self,
        path: &str,
        name: &str,
    ) -> Result<(Kind, Action, String, Vec<Effect>), String> {
        check_name(name)?;
        let git = self.worktree_git()?;
        let Repo { top, common } = self.worktree_repo(&git, path)?;
        let shown = display(&top);
        check_place(&top)?;
        let target = folder(&top, name);
        let target_shown = display(&target);
        let meta = fs::symlink_metadata(&target);
        if meta.as_ref().is_ok_and(|m| !m.is_dir()) {
            return Err(format!(
                "{target_shown} is a link or a file, not a worktree of Galamay's, so it is left alone."
            ));
        }
        let all = list(&git, &top)?;
        let Some(entry) = all.iter().find(|l| names(&l.path, &target)) else {
            return Err(format!(
                "{shown} has no worktree of Galamay's named {name}{}.",
                if meta.is_ok() {
                    format!(": {target_shown} is not a worktree git knows, so it is left alone")
                } else {
                    String::new()
                }
            ));
        };
        if entry.locked {
            return Err(format!(
                "The worktree {target_shown} is locked (git worktree lock), so it is left alone."
            ));
        }
        // Commits on no branch would be lost with the worktree.
        if entry.branch.is_none()
            && git
                .line(
                    &top,
                    &[
                        "for-each-ref",
                        "--count=1",
                        "--contains",
                        &entry.head,
                        "refs/heads",
                    ],
                )
                .is_none()
        {
            return Err(format!(
                "The HEAD of {target_shown} is detached at commits no branch holds, which removing it would lose. Put them on a branch first."
            ));
        }
        if meta.is_ok() {
            check_removable(&git, &target, &common)?;
        }
        let branch = entry.branch.clone();
        let summary = format!(
            "Remove the worktree {target_shown} (repository {shown}); the branch {} is kept",
            quote(
                branch
                    .as_deref()
                    .unwrap_or(&format!("{BRANCH_PREFIX}{name}")),
                200
            )
        );
        // Not the `delete` effect: that one means Galamay's trash.
        let effects = vec![effect("write", None, Some(&target))];
        Ok((
            Kind::Write,
            Action::Git(GitAction::WorktreeRemove {
                top,
                name: name.to_string(),
                branch,
            }),
            summary,
            effects,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::check_name;
    use super::{check_place, names_on};

    #[test]
    fn names_that_are_no_folder_or_branch_name_are_refused() {
        for ok in ["a", "fix-login", "v2.1", "Task_7", "1", "console", "com10"] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        let long = "a".repeat(65);
        for bad in [
            "", ".", "..", "-x", ".x", "_x", "a..b", "a.", "a.lock", "A.LOCK", "a/b", "a\\b",
            "a b", "a:b", "a~1", "a^", "a@{1}", "con", "NUL.txt", "com1", "lpt9", "é", &long,
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_folder_that_is_gone_is_named_as_each_system_names_it() {
        let d = tempfile::tempdir().unwrap();
        let gone = d.path().join("Gone");
        let listed = crate::git::plain(&gone)
            .to_string_lossy()
            .replace('\\', "/");
        assert!(names_on(true, &listed.to_uppercase(), &gone));
        assert!(names_on(false, &listed, &gone));
        assert!(!names_on(false, &listed.to_uppercase(), &gone));
    }

    #[test]
    fn a_place_that_cannot_be_looked_at_gets_no_worktree() {
        let d = tempfile::tempdir().unwrap();
        let _no = crate::fault::arm(
            "worktree.look",
            d.path(),
            0,
            std::io::ErrorKind::PermissionDenied,
        );
        let why = check_place(d.path()).unwrap_err();
        assert!(why.starts_with("Could not look at "), "{why}");
        assert!(why.contains(".galamay"), "{why}");
    }
}

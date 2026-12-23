//! The git tools (section 6, "Git"): git runs directly, with no shell, and
//! with everything that could run another program turned off: hooks,
//! fsmonitor, pagers, external diff programs, text conversion, filter
//! drivers and hooks named in the repository's settings, and signing.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::text::quote;

/// One git command for the engine to run: the node never starts a program
/// itself. The engine runs `git` from `PATH` with `args` exactly, in `cwd`,
/// with no shell, no `GIT_*` variables of its own environment, prompts off,
/// optional locks off when `reading`, `stdin` given or closed, a time limit,
/// and a bound on what it keeps of the output.
#[derive(Debug, Clone)]
pub struct GitRun {
    /// The git program, as a full path.
    pub program: PathBuf,
    /// The working folder.
    pub cwd: PathBuf,
    /// Every argument, the safe settings first.
    pub args: Vec<String>,
    /// What to write to git's input, if anything.
    pub stdin: Option<Vec<u8>>,
    /// Whether the command only reads.
    pub reading: bool,
    /// Whether it writes a whole working folder, so it may take longer.
    pub long: bool,
}

/// What a git command wrote.
#[derive(Debug, Clone, Default)]
pub struct GitOutput {
    /// Its output, as UTF-8 (invalid bytes replaced).
    pub stdout: String,
    /// The output was longer than the engine keeps and was cut.
    pub cut: bool,
}

/// Runs a [`GitRun`]: `Err` holds a plain-language reason, with git's own
/// message when git ended with an error.
pub type GitRunner = Arc<dyn Fn(&GitRun) -> Result<GitOutput, String> + Send + Sync>;

/// Runs git in `cwd` with `args` after the safe settings, through the
/// engine's runner. `empty` is an empty folder of Galamay's, used as the
/// hooks folder.
pub(crate) fn run(
    runner: Option<&GitRunner>,
    program: &Path,
    cwd: &Path,
    empty: &Path,
    args: &[String],
    stdin: Option<&[u8]>,
    reading: bool,
) -> Result<GitOutput, String> {
    start(runner, program, cwd, empty, args, stdin, reading, false)
}

/// [`run`] for a command that writes a whole working folder.
pub(crate) fn run_long(
    runner: Option<&GitRunner>,
    program: &Path,
    cwd: &Path,
    empty: &Path,
    args: &[String],
) -> Result<GitOutput, String> {
    start(runner, program, cwd, empty, args, None, false, true)
}

#[allow(clippy::too_many_arguments)]
fn start(
    runner: Option<&GitRunner>,
    program: &Path,
    cwd: &Path,
    empty: &Path,
    args: &[String],
    stdin: Option<&[u8]>,
    reading: bool,
    long: bool,
) -> Result<GitOutput, String> {
    let runner = runner.ok_or_else(|| {
        "The git tools are not available here: Galamay's engine runs git, and none is connected.".to_string()
    })?;
    let _ = std::fs::create_dir_all(empty);
    let mut all = safe_settings(empty);
    all.extend(programs_off(Some(runner), program, cwd, empty)?);
    all.extend(args.iter().cloned());
    runner(&GitRun {
        program: program.to_path_buf(),
        cwd: plain(cwd),
        args: all,
        stdin: stdin.map(<[u8]>::to_vec),
        reading,
        long,
    })
}

/// Every setting git sees from `cwd`, or in `file` only, in git's order: the
/// key and the value, `None` for a key written without one. All of them are
/// asked for, since git ends a search that finds nothing with an error, which
/// could not be told from a git that did not answer. That one is an error
/// here: what these settings guard is not done without knowing them.
pub(crate) fn settings(
    runner: Option<&GitRunner>,
    program: &Path,
    cwd: &Path,
    empty: &Path,
    file: Option<&str>,
) -> Result<Vec<(String, Option<String>)>, String> {
    let unread = |why: &str| {
        format!("Galamay could not read git's settings, so nothing was done there. {why}")
    };
    let runner = runner.ok_or_else(|| unread("No git is connected."))?;
    let mut args = safe_settings(empty);
    args.extend(["config", "-z"].map(String::from));
    if let Some(file) = file {
        args.extend(["--file".to_string(), file.to_string()]);
    }
    args.push("--list".into());
    let out = runner(&GitRun {
        program: program.to_path_buf(),
        cwd: plain(cwd),
        args,
        stdin: None,
        reading: true,
        long: false,
    })
    .map_err(|e| unread(&e))?;
    if out.cut {
        return Err(unread("There are too many of them."));
    }
    Ok(out
        .stdout
        .split('\0')
        .filter(|e| !e.is_empty())
        .map(|e| match e.split_once('\n') {
            Some((key, value)) => (key.to_string(), Some(value.to_string())),
            None => (e.to_string(), None),
        })
        .collect())
}

/// Filter drivers and hooks named in the repository's settings run
/// programs: the settings that turn off each one git finds from `cwd`.
/// `core.hooksPath` does not reach hooks set in the settings, which newer
/// versions of git have.
pub(crate) fn programs_off(
    runner: Option<&GitRunner>,
    program: &Path,
    cwd: &Path,
    empty: &Path,
) -> Result<Vec<String>, String> {
    let mut off: Vec<String> = Vec::new();
    if runner.is_none() {
        return Ok(off);
    }
    for (key, _) in settings(runner, program, cwd, empty, None)? {
        let Some((section, rest)) = key.split_once('.') else {
            continue;
        };
        if !matches!(section, "filter" | "hook") {
            continue;
        }
        let Some((name, _)) = rest.rsplit_once('.') else {
            continue;
        };
        // `-c` takes a setting's name up to the first `=`, so such a name
        // cannot be turned off.
        if name.contains('=') {
            return Err(format!(
                "The repository's settings name a {section} {} that Galamay cannot turn off (its name holds =), so it runs no git command there.",
                quote(name, 80)
            ));
        }
        let settings: &[&str] = match section {
            "filter" => &["clean=", "smudge=", "process=", "required=false"],
            "hook" => &["event=", "enabled=false"],
            _ => continue,
        };
        for setting in settings {
            off.push("-c".into());
            off.push(format!("{section}.{name}.{setting}"));
        }
    }
    Ok(off)
}

/// The settings every git command of Galamay runs with.
fn safe_settings(empty: &Path) -> Vec<String> {
    let hooks = empty.to_string_lossy().replace('\\', "/");
    let mut v: Vec<String> = vec!["--no-pager".into(), "--literal-pathspecs".into()];
    for c in [
        format!("core.hooksPath={hooks}"),
        format!("core.attributesFile={hooks}/none"),
        "core.fsmonitor=false".into(),
        "core.untrackedCache=false".into(),
        "core.pager=cat".into(),
        "core.editor=false".into(),
        "core.quotePath=false".into(),
        "color.ui=false".into(),
        "log.showSignature=false".into(),
        "commit.gpgSign=false".into(),
        "tag.gpgSign=false".into(),
        "gc.auto=0".into(),
        "maintenance.auto=false".into(),
        "submodule.recurse=false".into(),
        "diff.ignoreSubmodules=all".into(),
        "status.submoduleSummary=false".into(),
    ] {
        v.push("-c".into());
        v.push(c);
    }
    v
}

/// The top folder of the repository that holds `dir`.
pub(crate) fn top_level(
    runner: Option<&GitRunner>,
    program: &Path,
    dir: &Path,
    empty: &Path,
) -> Result<PathBuf, String> {
    let out = run(
        runner,
        program,
        dir,
        empty,
        &["rev-parse".into(), "--show-toplevel".into()],
        None,
        true,
    )
    .map_err(|e| {
        if e.contains("not a git repository") {
            format!(
                "{} is not inside a git repository.",
                crate::paths::display(dir)
            )
        } else {
            e
        }
    })?;
    let top = out.stdout.trim_end_matches(['\r', '\n']);
    if top.is_empty() {
        return Err(format!(
            "{} is not inside a git repository's working folder.",
            crate::paths::display(dir)
        ));
    }
    // Spelled as resolved paths are, so the two can be compared.
    std::fs::canonicalize(top).map_err(|e| {
        format!(
            "Could not reach the repository's folder {}: {}.",
            quote(top, 512),
            crate::text::io_text(&e)
        )
    })
}

/// `p` without the `\\?\` prefix a resolved path has on Windows, for a
/// program's working folder.
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    match s.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => p.to_path_buf(),
    }
}

/// `path` relative to the repository's top folder `top`, with `/`, or `.`
/// for the top folder itself; `None` when it is not inside it.
pub(crate) fn relative(path: &Path, top: &Path) -> Option<String> {
    if !crate::paths::is_within(path, top) {
        return None;
    }
    let skip = top.components().count();
    let parts: Vec<String> = path
        .components()
        .skip(skip)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn without_a_git_no_setting_is_taken_as_known() {
        let none = Path::new("none");
        let e = settings(None, none, none, none, None).unwrap_err();
        assert!(e.contains("No git is connected"), "{e}");
        // Nothing would be run, so there is nothing to turn off.
        assert_eq!(
            programs_off(None, none, none, none).unwrap(),
            Vec::<String>::new()
        );
    }
}

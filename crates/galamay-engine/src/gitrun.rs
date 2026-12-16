//! Runs git for the node's git tools (section 6, "Git"): the node builds
//! every argument, the safe settings first, and the engine starts the
//! program, since the node never starts one itself.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use galamay_node::{GitOutput, GitRun, GitRunner};

/// Longest a git command may run.
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Most bytes kept of what git writes to its output.
const GIT_OUTPUT_MAX: usize = 8 * 1024 * 1024;
/// Most bytes kept of what git writes to its error output.
const GIT_ERROR_MAX: usize = 64 * 1024;

/// The runner the engine gives the node.
pub(crate) fn runner() -> GitRunner {
    Arc::new(|run: &GitRun| {
        let program = find_git().ok_or_else(|| {
            "Git was not found: no git program is in a folder on PATH. Install Git, or run git with proc.run.".to_string()
        })?;
        raw(&program, run)
    })
}

/// The git program: the first `git.exe` (or `git`) in a folder of `PATH`
/// given as a full path.
fn find_git() -> Option<PathBuf> {
    let path = galamay_node::childenv::search_path();
    let names: &[&str] = if cfg!(windows) {
        &["git.exe"]
    } else {
        &["git"]
    };
    for dir in std::env::split_paths(&path) {
        if !dir.is_absolute() {
            continue;
        }
        for n in names {
            let p = dir.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn raw(program: &Path, run: &GitRun) -> Result<GitOutput, String> {
    let (cwd, args, stdin, reading) = (&run.cwd, &run.args, run.stdin.as_deref(), run.reading);
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd);
    crate::clean_env(&mut cmd);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
            cmd.env_remove(&k);
        }
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("LC_ALL", "C");
    if reading {
        cmd.env("GIT_OPTIONAL_LOCKS", "0");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Git could not start: {}.", e))?;
    if let (Some(data), Some(mut w)) = (stdin, child.stdin.take()) {
        let _ = w.write_all(data);
    }
    let read_all = |r: Option<Box<dyn Read + Send>>, max: usize| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut cut = false;
            if let Some(mut r) = r {
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    match r.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let room = max.saturating_sub(buf.len());
                            if n > room {
                                cut = true;
                            }
                            buf.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
                }
            }
            (buf, cut)
        })
    };
    let out = read_all(
        child
            .stdout
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
        GIT_OUTPUT_MAX,
    );
    let err = read_all(
        child
            .stderr
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
        GIT_ERROR_MAX,
    );
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() < GIT_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let (stdout, cut) = out.join().unwrap_or_default();
    let (stderr, _) = err.join().unwrap_or_default();
    let Some(status) = status else {
        return Err(format!(
            "Git did not finish within {} seconds and was stopped.",
            GIT_TIMEOUT.as_secs()
        ));
    };
    if !status.success() {
        let msg = if stderr.iter().all(u8::is_ascii_whitespace) {
            String::from_utf8_lossy(&stdout)
        } else {
            String::from_utf8_lossy(&stderr)
        };
        let msg: Vec<&str> = msg
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("hint:"))
            .take(6)
            .collect();
        return Err(format!(
            "Git reported an error: {}",
            quote(&msg.join(" "), 1_000)
        ));
    }
    Ok(GitOutput {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        cut,
    })
}

/// `s` without control characters, cut to `max` characters.
fn quote(s: &str, max: usize) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

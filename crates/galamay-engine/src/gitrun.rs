//! Runs git for the node's git tools (section 6, "Git"): the node builds
//! every argument, the safe settings first, and the engine starts the
//! program, since the node never starts one itself.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use galamay_node::{GitOutput, GitRun, GitRunner};

/// Longest a git command may run.
const GIT_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest one that writes a whole working folder may run.
const GIT_LONG_TIMEOUT: Duration = Duration::from_secs(180);
/// Longest wait for the end of the output once git has ended: a program it
/// started may hold it open.
const OUTPUT_AFTER_END: Duration = Duration::from_secs(5);
/// Most bytes kept of what git writes to its output.
const GIT_OUTPUT_MAX: usize = 8 * 1024 * 1024;
/// Most bytes kept of what git writes to its error output.
const GIT_ERROR_MAX: usize = 64 * 1024;

/// The runner the engine gives the node.
pub(crate) fn runner() -> GitRunner {
    Arc::new(|run: &GitRun| {
        let limit = if run.long {
            GIT_LONG_TIMEOUT
        } else {
            GIT_TIMEOUT
        };
        raw(&run.program, run, limit)
    })
}

/// What one of git's outputs held so far.
struct Reading {
    kept: Arc<Mutex<(Vec<u8>, bool)>>,
    /// Closed when the output ended.
    end: Receiver<()>,
}

impl Reading {
    fn of(r: Option<Box<dyn Read + Send>>, max: usize) -> Reading {
        let kept: Arc<Mutex<(Vec<u8>, bool)>> = Arc::default();
        let (open, end) = std::sync::mpsc::channel::<()>();
        let into = kept.clone();
        std::thread::spawn(move || {
            let _open = open;
            let Some(mut r) = r else {
                return;
            };
            let mut chunk = [0u8; 16 * 1024];
            while let Ok(n @ 1..) = r.read(&mut chunk) {
                let mut k = into.lock().unwrap_or_else(PoisonError::into_inner);
                let room = max.saturating_sub(k.0.len());
                k.1 |= n > room;
                k.0.extend_from_slice(&chunk[..n.min(room)]);
            }
        });
        Reading { kept, end }
    }

    /// All of it, or what there is at `until`; and whether some was cut.
    fn take(self, until: Instant) -> (Vec<u8>, bool) {
        let _ = self
            .end
            .recv_timeout(until.saturating_duration_since(Instant::now()));
        std::mem::take(&mut *self.kept.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Puts what git starts with it into one group, so that all of it can be
/// ended together, and shows no window.
fn together(cmd: &mut process_wrap::std::CommandWrap) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.wrap(process_wrap::std::JobObject);
        cmd.wrap(process_wrap::std::CreationFlags(CREATE_NO_WINDOW));
    }
    #[cfg(unix)]
    cmd.wrap(process_wrap::std::ProcessGroup::leader());
}

/// Takes away from `c` each of `names` that git reads its own settings from.
fn drop_git_variables(c: &mut std::process::Command, names: impl Iterator<Item = OsString>) {
    for k in names {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
            c.env_remove(&k);
        }
    }
}

fn raw(program: &Path, run: &GitRun, limit: Duration) -> Result<GitOutput, String> {
    let (cwd, args, stdin, reading) = (&run.cwd, &run.args, run.stdin.as_deref(), run.reading);
    let mut cmd = process_wrap::std::CommandWrap::with_new(program, |_| {});
    together(&mut cmd);
    let c = cmd.command_mut();
    c.args(args).current_dir(cwd);
    crate::clean_env(c);
    drop_git_variables(c, std::env::vars_os().map(|(k, _)| k));
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("LC_ALL", "C");
    if reading {
        c.env("GIT_OPTIONAL_LOCKS", "0");
    }
    c.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Git could not start: {}.", e))?;
    let out = child.stdout().take().map(|r| Box::new(r) as Box<_>);
    let out = Reading::of(out, GIT_OUTPUT_MAX);
    let err = child.stderr().take().map(|r| Box::new(r) as Box<_>);
    let err = Reading::of(err, GIT_ERROR_MAX);
    // Written while the output is read: git may answer before it has read
    // all of its input.
    if let (Some(data), Some(mut w)) = (stdin, child.stdin().take()) {
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = w.write_all(&data);
        });
    }
    let start = Instant::now();
    let status = loop {
        match child.inner_mut().try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(10));
            }
            _ => {
                // With everything it started.
                let _ = child.start_kill();
                let _ = child.inner_mut().wait();
                break None;
            }
        }
    };
    let until = Instant::now() + OUTPUT_AFTER_END;
    let (stdout, cut) = out.take(until);
    let (stderr, _) = err.take(until);
    let Some(status) = status else {
        return Err(format!(
            "Git did not finish within {} seconds and was stopped.",
            limit.as_secs()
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// The runner given this system's shell in place of git, with a line
    /// that only writes, waits or fails.
    fn shell(windows: &str, unix: &str, stdin: Option<&[u8]>) -> GitRun {
        let (program, args) = if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap();
            (format!("{root}\\System32\\cmd.exe"), ["/c", windows])
        } else {
            ("/bin/sh".to_owned(), ["-c", unix])
        };
        GitRun {
            program: program.into(),
            cwd: std::env::temp_dir(),
            args: args.map(str::to_owned).to_vec(),
            stdin: stdin.map(<[u8]>::to_vec),
            reading: true,
            long: false,
        }
    }

    fn run(r: &GitRun) -> Result<GitOutput, String> {
        runner()(r)
    }

    #[test]
    fn what_git_writes_and_how_it_fails_is_told_apart() {
        let out = run(&shell("sort", "cat", Some(b"one\n"))).unwrap();
        assert!(out.stdout.contains("one") && !out.cut, "{out:?}");
        // The error output says why, without git's advice.
        let e = run(&shell(
            "(echo fatal: no such thing& echo hint: try this) 1>&2& exit 1",
            "echo 'fatal: no such thing' >&2; echo 'hint: try this' >&2; exit 1",
            None,
        ))
        .unwrap_err();
        assert_eq!(e, "Git reported an error: fatal: no such thing");
        // With nothing there, what it wrote is used.
        let e = run(&shell(
            "echo nothing to do& exit 1",
            "echo nothing to do; exit 1",
            None,
        ))
        .unwrap_err();
        assert_eq!(e, "Git reported an error: nothing to do");
        let mut gone = shell("x", "x", None);
        gone.program = std::env::temp_dir().join("no-such-program");
        assert!(run(&gone).unwrap_err().starts_with("Git could not start"));
        assert_eq!(quote("a\u{1b}b", 10), "ab");
        assert_eq!(
            quote(&"x".repeat(12), 10),
            format!("{}\u{2026}", "x".repeat(10))
        );
    }

    #[test]
    fn a_git_command_past_its_limit_ends_at_the_limit_with_what_it_started() {
        let started = Instant::now();
        // The shell starts a program of its own that only waits.
        let line = shell("ping -n 45 127.0.0.1 >nul", "sleep 44; echo", None);
        let e = raw(&line.program, &line, Duration::from_secs(1)).unwrap_err();
        let took = started.elapsed();
        assert!(e.contains("did not finish within 1 "), "{e}");
        assert!(took < Duration::from_secs(5), "it took {took:?}");
    }

    #[test]
    fn a_program_git_leaves_behind_does_not_hold_its_answer() {
        let started = Instant::now();
        let line = shell(
            "echo done& start /b ping -n 20 127.0.0.1",
            "echo done; sleep 19 &",
            None,
        );
        let out = run(&line).unwrap();
        let took = started.elapsed();
        assert!(out.stdout.starts_with("done"), "{out:?}");
        assert!(took < Duration::from_secs(15), "it took {took:?}");
    }
}

#[cfg(test)]
mod rest_tests;

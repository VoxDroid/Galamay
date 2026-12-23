//! Shared helpers for the integration tests. Every test works in its own
//! temporary folder; nothing touches the real home or documents folders.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use galamay_node::{
    Access, Approval, Node, NodeOptions, Outcome, Planned, RecoveryReport, Request, Status, Verdict,
};
use serde_json::{Value, json};
use tempfile::TempDir;

pub struct Env {
    // Field order matters: the node closes its database before the folder goes.
    pub node: Node,
    pub data: PathBuf,
    pub scope: PathBuf,
    pub outside: PathBuf,
    pub home: PathBuf,
    pub opts: NodeOptions,
    pub tmp: TempDir,
    /// The folder on the other volume that holds `data`, when
    /// `GALAMAY_TEST_OTHER_VOLUME` is set.
    pub far_tmp: Option<TempDir>,
}

/// A new temporary folder on the volume named by `GALAMAY_TEST_OTHER_VOLUME`
/// (a folder on a different drive than the system temp folder), if set. With
/// it, every test keeps Galamay's data folder (trash and saved versions) on
/// that other drive, so every delete and every overwrite crosses volumes for
/// real.
pub fn other_volume_tmp(prefix: &str) -> Option<(TempDir, PathBuf)> {
    let other = std::env::var_os("GALAMAY_TEST_OTHER_VOLUME")?;
    let t = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(other)
        .unwrap();
    let p = fs::canonicalize(t.path()).unwrap();
    let p = PathBuf::from(fwd(&p).trim_start_matches("//?/").to_string());
    Some((t, p))
}

pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

impl Env {
    pub fn new() -> Env {
        Self::with(NodeOptions::default())
    }

    pub fn with(mut opts: NodeOptions) -> Env {
        let tmp = tempfile::Builder::new()
            .prefix("galamay-test-")
            .tempdir()
            .unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        let base = PathBuf::from(fwd(&base).trim_start_matches("//?/").to_string());
        let far_tmp = other_volume_tmp("galamay-data-");
        let data = match &far_tmp {
            Some((_, far)) => far.join("data"),
            None => base.join("data"),
        };
        let far_tmp = far_tmp.map(|(t, _)| t);
        let scope = base.join("scope");
        let outside = base.join("outside");
        let home = base.join("home");
        for d in [&scope, &outside, &home] {
            fs::create_dir_all(d).unwrap();
        }
        opts.home = Some(home.clone());
        let (node, report) = Node::open_with(&data, opts.clone()).unwrap();
        assert!(report.is_empty());
        node.add_scope(&fwd(&scope), Access::ReadWrite).unwrap();
        Env {
            node,
            data,
            scope,
            outside,
            home,
            opts,
            tmp,
            far_tmp,
        }
    }

    /// A path inside the scope, written with forward slashes.
    pub fn p(&self, rel: &str) -> String {
        if rel.is_empty() {
            fwd(&self.scope)
        } else {
            format!("{}/{rel}", fwd(&self.scope))
        }
    }

    pub fn o(&self, rel: &str) -> String {
        format!("{}/{rel}", fwd(&self.outside))
    }

    pub fn sp(&self, rel: &str) -> PathBuf {
        self.scope.join(rel)
    }

    pub fn plan(&self, task: &str, reqs: &[Request]) -> Vec<Planned> {
        self.node.plan(task, reqs).unwrap()
    }

    /// Plans, approves (once) everything that needs approval, and runs.
    pub fn run(&self, task: &str, reqs: &[Request]) -> Vec<Outcome> {
        let plans = self.plan(task, reqs);
        let approvals: Vec<Approval> = plans
            .iter()
            .filter(|p| p.verdict == Verdict::NeedsApproval)
            .map(|p| Approval::allow_once(p.call_id.clone()))
            .collect();
        self.node.execute(task, reqs, &approvals).unwrap()
    }

    /// Runs one call with approval and returns its outcome.
    pub fn run1(&self, task: &str, tool: &str, args: Value) -> Outcome {
        self.run(task, &[req("c1", tool, args)]).remove(0)
    }

    pub fn ok1(&self, task: &str, tool: &str, args: Value) -> Outcome {
        let o = self.run1(task, tool, args.clone());
        assert_eq!(o.status, Status::Ok, "{tool} {args}: {}", o.body);
        o
    }

    /// Closes and reopens the node on the same data folder.
    pub fn reopen(self) -> (Env, RecoveryReport) {
        let Env {
            node,
            data,
            scope,
            outside,
            home,
            opts,
            tmp,
            far_tmp,
        } = self;
        drop(node);
        let (node, report) = Node::open_with(&data, opts.clone()).unwrap();
        (
            Env {
                node,
                data,
                scope,
                outside,
                home,
                opts,
                tmp,
                far_tmp,
            },
            report,
        )
    }

    /// Whether Galamay's trash is on another volume than the scope.
    pub fn trash_on_other_volume(&self) -> bool {
        self.far_tmp.is_some()
    }

    pub fn base(&self) -> PathBuf {
        self.scope.parent().unwrap().to_path_buf()
    }
}

pub fn req(id: &str, tool: &str, args: Value) -> Request {
    Request::new(id, tool, args)
}

pub fn read(id: &str, path: &str) -> Request {
    req(id, "fs.read", json!({ "path": path }))
}

/// Every entry under `root`: relative path with `/`, and content for files
/// (`None` for folders).
pub fn snapshot(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        for e in fs::read_dir(&dir).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let m = fs::symlink_metadata(e.path()).unwrap();
            if m.file_type().is_symlink() {
                // A link is recorded as a link with its target, never followed.
                let target = fs::read_link(e.path()).unwrap();
                let marker = format!("<link to {}>", target.to_string_lossy());
                out.insert(r, Some(marker.into_bytes()));
            } else if m.is_dir() {
                out.insert(r.clone(), None);
                stack.push((e.path(), r));
            } else {
                out.insert(r, Some(fs::read(e.path()).unwrap()));
            }
        }
    }
    out
}

/// Creates a directory junction (Windows, no admin rights needed).
#[cfg(windows)]
pub fn junction(link: &Path, target: &Path) {
    let back = |p: &Path| p.to_string_lossy().replace('/', "\\");
    let out = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(back(link))
        .arg(back(target))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mklink /J failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Creates a link to a folder: a junction on Windows, a symlink elsewhere.
pub fn dir_link(link: &Path, target: &Path) {
    #[cfg(windows)]
    junction(link, target);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// Creates a file symlink, or returns why it cannot (missing privilege).
pub fn file_symlink(link: &Path, target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link).map_err(|e| {
            format!("creating file symlinks needs Developer Mode or admin rights here ({e})")
        })
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).map_err(|e| e.to_string())
    }
}

/// Removes a link to a folder without touching its target.
pub fn remove_dir_link(link: &Path) {
    if fs::remove_dir(link).is_err() {
        fs::remove_file(link).unwrap();
    }
}

pub fn skip(reason: &str) {
    println!("SKIPPED: {reason}");
}

/// No `.galamay-tmp-` leftovers anywhere under `root`.
pub fn assert_no_temps(root: &Path) {
    for (k, _) in snapshot(root) {
        assert!(
            !k.rsplit('/')
                .next()
                .unwrap()
                .starts_with(galamay_node::TEMP_PREFIX),
            "temporary left behind: {k}"
        );
    }
}

/// A small Windows command as the tests write it, in the words of this
/// system: `cmd /c` becomes `sh -c`, and `ping` (which waits) `sleep`.
pub fn native(program: &str, args: &[String]) -> (String, Vec<String>) {
    let sh = |line: String| ("sh".to_owned(), vec!["-c".to_owned(), line]);
    if cfg!(windows) {
        return (program.to_owned(), args.to_vec());
    }
    match (program, args) {
        ("cmd", [c, line]) if c == "/c" => {
            let parts: Vec<String> = line
                .split('&')
                .map(|p| {
                    let p = p.trim();
                    let mut w = p.split(' ');
                    match w.next() {
                        Some("ping") => format!("sleep {}", w.nth(1).unwrap_or("1")),
                        Some("rd") => format!("rm -rf {}", w.next_back().unwrap_or("x")),
                        Some("dir") => "ls".to_owned(),
                        _ => p.to_owned(),
                    }
                })
                .collect();
            sh(parts.join("; "))
        }
        ("ping", [_, n, ..]) => sh(format!("echo Pinging; sleep {n}")),
        _ => (program.to_owned(), args.to_vec()),
    }
}

/// A git runner for the tests, as the engine's: the node builds the
/// arguments, this starts git.
pub fn git_runner() -> galamay_node::GitRunner {
    std::sync::Arc::new(|run: &galamay_node::GitRun| {
        use std::io::Write;
        let mut cmd = Command::new("git");
        cmd.args(&run.args).current_dir(&run.cwd);
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().to_ascii_uppercase().starts_with("GIT_") {
                cmd.env_remove(&k);
            }
        }
        cmd.env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("Git was not found: {e}"))?;
        // Written beside the reading of the output, as the engine does.
        if let (Some(data), Some(mut w)) = (run.stdin.clone(), child.stdin.take()) {
            std::thread::spawn(move || w.write_all(&data));
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(galamay_node::GitOutput {
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                cut: false,
            })
        } else {
            let mut msg = String::from_utf8_lossy(&out.stderr).into_owned();
            msg.push_str(&String::from_utf8_lossy(&out.stdout));
            Err(format!("Git reported an error: {}", msg.trim()))
        }
    })
}

pub fn git_env() -> Env {
    Env::with(galamay_node::NodeOptions {
        git: Some(git_runner()),
        ..galamay_node::NodeOptions::default()
    })
}

pub fn git_in(dir: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .is_ok_and(|o| o.status.success())
}

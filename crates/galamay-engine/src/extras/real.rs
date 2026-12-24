//! The real clipboard, screens and machine.
//!
//! What decides something (what an empty clipboard is, where a program is
//! found, what its version line is, and in [`super::desktop`] which screen
//! and window is meant) takes its sources as arguments and is tested with
//! stand-ins. What is left only calls the system. The tests of the clipboard
//! and the screen themselves need a desktop that may be used and run only
//! when asked to (`GALAMAY_REAL_DESKTOP=1`).

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use process_wrap::std::{CommandWrap, KillOnDrop};

use super::report::{DiskFact, SystemFacts, plain};
use super::{Clipboard, ExtraBackends, ScreenSource, SystemSource};
#[cfg(windows)]
use super::{
    RawImage,
    desktop::{Desktop, Screens, ShownScreen, ShownWindow, raw, words},
};
use crate::procs::{end_together, together_std};

pub(super) fn backends() -> ExtraBackends {
    ExtraBackends {
        clipboard: Arc::new(OsClipboard(arboard::Clipboard::new)),
        screen: screen(),
        system: Arc::new(OsSystem),
    }
}

/// What Galamay asks of a clipboard that is open.
trait Opened {
    fn text(&mut self) -> Result<String, arboard::Error>;
    fn put(&mut self, text: String) -> Result<(), arboard::Error>;
}

impl Opened for arboard::Clipboard {
    fn text(&mut self) -> Result<String, arboard::Error> {
        self.get_text()
    }

    fn put(&mut self, text: String) -> Result<(), arboard::Error> {
        self.set_text(text)
    }
}

/// A clipboard, text only, opened anew for each use by what it holds.
struct OsClipboard<O>(O);

impl<C, O> Clipboard for OsClipboard<O>
where
    C: Opened,
    O: Fn() -> Result<C, arboard::Error> + Send + Sync,
{
    fn read_text(&self) -> Result<Option<String>, String> {
        let mut c = (self.0)().map_err(|e| e.to_string())?;
        match c.text() {
            Ok(t) => Ok(Some(t)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), String> {
        let mut c = (self.0)().map_err(|e| e.to_string())?;
        c.put(text.to_owned()).map_err(|e| e.to_string())
    }
}

/// The screens and windows: by the `xcap` crate on Windows, by the system's
/// own screenshot programs on Linux and macOS (see `grab`).
#[cfg(windows)]
fn screen() -> Arc<dyn ScreenSource> {
    Arc::new(Screens(Xcap))
}

#[cfg(not(windows))]
fn screen() -> Arc<dyn ScreenSource> {
    Arc::new(super::grab::Grabber::system())
}

/// The screens and windows, by the `xcap` crate.
#[cfg(windows)]
struct Xcap;

#[cfg(windows)]
impl Desktop for Xcap {
    type Screen = xcap::Monitor;
    type Window = xcap::Window;

    fn screens(&self) -> Result<Vec<xcap::Monitor>, String> {
        words(xcap::Monitor::all())
    }

    fn windows(&self) -> Result<Vec<xcap::Window>, String> {
        words(xcap::Window::all())
    }
}

#[cfg(windows)]
impl ShownScreen for xcap::Monitor {
    fn main_screen(&self) -> Option<bool> {
        self.is_primary().ok()
    }

    fn picture(&self) -> Result<RawImage, String> {
        words(self.capture_image().map(raw))
    }
}

#[cfg(windows)]
impl ShownWindow for xcap::Window {
    fn number(&self) -> Option<u32> {
        self.id().ok()
    }

    fn hidden(&self) -> Option<bool> {
        self.is_minimized().ok()
    }

    fn name(&self) -> Option<String> {
        self.title().ok()
    }

    fn wide(&self) -> Option<u32> {
        self.width().ok()
    }

    fn high(&self) -> Option<u32> {
        self.height().ok()
    }

    fn program(&self) -> Option<String> {
        self.app_name().ok()
    }

    fn picture(&self) -> Result<RawImage, String> {
        words(self.capture_image().map(raw))
    }
}

/// The machine, by the `sysinfo` crate. It is asked for the system, the
/// processor, memory and disks only: never users, names, networks or
/// processes.
struct OsSystem;

/// How long `<tool> --version` may run.
const VERSION_TIME: Duration = Duration::from_secs(3);

impl SystemSource for OsSystem {
    fn facts(&self) -> SystemFacts {
        // sysinfo can fail to start; then nothing is told of the machine.
        sysinfo::System::new().map(facts_of).unwrap_or_default()
    }

    fn tool_version(&self, tool: &str, skip: &[PathBuf]) -> Option<String> {
        let path = galamay_node::childenv::search_path();
        let program = find_on_path(tool, &path, cfg!(windows), skip)?;
        first_line_of(&program, &[version_arg(tool)], VERSION_TIME)
    }
}

/// What `sys` knows of the machine.
fn facts_of(mut sys: sysinfo::System) -> SystemFacts {
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let disks = sysinfo::Disks::new_with_refreshed_list()
        .map(|d| {
            d.iter()
                .filter(|d| d.total_space() > 0)
                .map(|d| DiskFact {
                    mount: d.mount_point().to_string_lossy().into_owned(),
                    total: d.total_space(),
                    free: d.available_space(),
                })
                .collect()
        })
        .unwrap_or_default();
    SystemFacts {
        os_name: sysinfo::System::name().ok(),
        os_version: sysinfo::System::long_os_version()
            .or(sysinfo::System::os_version())
            .ok(),
        arch: sysinfo::System::cpu_arch(),
        cpu_model: sys.cpus().first().map(|c| c.brand().trim().to_owned()),
        physical_cores: sysinfo::System::physical_core_count().ok(),
        logical_cores: sys.cpus().len(),
        memory_total: sys.total_memory(),
        memory_free: sys.available_memory(),
        disks,
    }
}

/// The argument that makes `tool` print its version.
fn version_arg(tool: &str) -> &'static str {
    if tool == "go" { "version" } else { "--version" }
}

fn same_or_inside(path: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let (p, f) = (norm(path), norm(folder));
    let f = f.trim_end_matches('/');
    p == f || p.starts_with(&format!("{f}/"))
}

/// The program a bare name stands for: a direct lookup in the folders of
/// `path`, skipping the folders in `skip` (read and write granted folders,
/// where the AI could have put a program) and the folder of the Windows
/// store's stand-in programs. On `windows` the file is `<name>.exe`.
fn find_on_path(name: &str, path: &OsStr, windows: bool, skip: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
        return None;
    }
    let file = if windows {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    for dir in std::env::split_paths(path) {
        if !dir.is_absolute()
            || skip.iter().any(|s| same_or_inside(&dir, s))
            || dir.to_string_lossy().to_lowercase().contains("windowsapps")
        {
            continue;
        }
        let candidate = dir.join(&file);
        // Also where its links lead, and whether it is a program at all.
        let Ok(real) = candidate.canonicalize() else {
            continue;
        };
        let written = skip.iter().any(|s| {
            same_or_inside(&real, s) || s.canonicalize().is_ok_and(|s| same_or_inside(&real, &s))
        });
        if !written && may_run(&real) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
pub(super) fn may_run(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
pub(super) fn may_run(p: &Path) -> bool {
    p.is_file()
}

/// The first 4 KiB of what `pipe` gives, as text.
fn some_of(pipe: Option<impl Read>) -> String {
    let mut buf = Vec::new();
    // What was read before a failure stays.
    let _ = pipe.map(|p| p.take(4_096).read_to_end(&mut buf));
    String::from_utf8_lossy(&buf).into_owned()
}

/// The first line of what the program prints for `args`, with no shell, no
/// input and at most `limit` to run. What it started is ended with it.
fn first_line_of(program: &Path, args: &[&str], limit: Duration) -> Option<String> {
    let mut cmd = CommandWrap::with_new(program, |c| {
        c.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::clean_env(c);
    });
    // Windows also ends them when Galamay is ended meanwhile. Wrapped first,
    // so that `inner_mut` below is the first process and not all of them.
    cmd.wrap(KillOnDrop);
    // No console window on Windows, and one call that ends them all.
    let mark = together_std(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    let started = Instant::now();
    let ended = loop {
        // The first process only: what it started is not waited for.
        match child.inner_mut().try_wait() {
            Ok(Some(_)) => break true,
            Ok(None) if started.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => break false,
        }
    };
    // What it left running holds the pipes, and the reading below would wait
    // for as long as that lives.
    end_together(&mut *child, &mark, ended);
    if !ended {
        return None;
    }
    let mut text = some_of(child.stdout().take());
    if text.trim().is_empty() {
        text = some_of(child.stderr().take());
    }
    let line = plain(text.trim(), 100);
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
mod tests;

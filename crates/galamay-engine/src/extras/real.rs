//! The real clipboard, screens and machine. Nothing in a test builds these.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::report::{DiskFact, SystemFacts, plain};
use super::{Clipboard, ExtraBackends, RawImage, ScreenSource, SystemSource, WindowChoice};

pub(super) fn backends() -> ExtraBackends {
    ExtraBackends {
        clipboard: Arc::new(OsClipboard),
        screen: Arc::new(OsScreen),
        system: Arc::new(OsSystem),
    }
}

/// The operating system's clipboard, text only.
struct OsClipboard;

impl Clipboard for OsClipboard {
    fn read_text(&self) -> Result<Option<String>, String> {
        let mut c = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        match c.get_text() {
            Ok(t) => Ok(Some(t)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn write_text(&self, text: &str) -> Result<(), String> {
        let mut c = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        c.set_text(text.to_owned()).map_err(|e| e.to_string())
    }
}

/// The screens and windows, by the `xcap` crate. Only Windows builds have it.
struct OsScreen;

/// What every screen call answers where there is no capture backend.
#[cfg(not(windows))]
const NO_SCREEN: &str = "screen capture is not available on this system";

#[cfg(not(windows))]
impl ScreenSource for OsScreen {
    fn screen_count(&self) -> Result<u32, String> {
        Err(NO_SCREEN.into())
    }
    fn capture_screen(&self, _: u32) -> Result<RawImage, String> {
        Err(NO_SCREEN.into())
    }
    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        Err(NO_SCREEN.into())
    }
    fn capture_window(&self, _: u32) -> Result<RawImage, String> {
        Err(NO_SCREEN.into())
    }
}

#[cfg(windows)]
fn raw(img: xcap::image::RgbaImage) -> RawImage {
    RawImage {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    }
}

#[cfg(windows)]
fn shown(s: &str, max: usize) -> String {
    let p = plain(s, max);
    crate::extras::escape_for_display(&p)
}

#[cfg(windows)]
impl ScreenSource for OsScreen {
    fn screen_count(&self) -> Result<u32, String> {
        let n = xcap::Monitor::all().map_err(|e| e.to_string())?.len();
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    fn capture_screen(&self, n: u32) -> Result<RawImage, String> {
        let mut monitors = xcap::Monitor::all().map_err(|e| e.to_string())?;
        // Screen 1 is the main one, then the others in the system's order.
        monitors.sort_by_key(|m| !m.is_primary().unwrap_or(false));
        let m = monitors
            .get((n as usize).saturating_sub(1))
            .ok_or_else(|| format!("there is no screen {n}"))?;
        m.capture_image().map(raw).map_err(|e| e.to_string())
    }

    fn windows(&self) -> Result<Vec<WindowChoice>, String> {
        let mut out = Vec::new();
        for w in xcap::Window::all().map_err(|e| e.to_string())? {
            if w.is_minimized().unwrap_or(true) {
                continue;
            }
            let (Ok(id), Ok(title)) = (w.id(), w.title()) else {
                continue;
            };
            if w.width().unwrap_or(0) < 50 || w.height().unwrap_or(0) < 50 {
                continue;
            }
            out.push(WindowChoice {
                id,
                title: shown(&title, 120),
                app: shown(&w.app_name().unwrap_or_default(), 60),
            });
        }
        out.sort_by(|a, b| a.app.cmp(&b.app).then_with(|| a.title.cmp(&b.title)));
        Ok(out)
    }

    fn capture_window(&self, id: u32) -> Result<RawImage, String> {
        let w = xcap::Window::all()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|w| w.id().is_ok_and(|i| i == id))
            .ok_or_else(|| "that window is gone".to_owned())?;
        w.capture_image().map(raw).map_err(|e| e.to_string())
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
        let Ok(mut sys) = sysinfo::System::new() else {
            return SystemFacts::default();
        };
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
                .or_else(|_| sysinfo::System::os_version())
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

    fn tool_version(&self, tool: &str, skip: &[PathBuf]) -> Option<String> {
        let program = find_on_path(tool, skip)?;
        let arg = if tool == "go" { "version" } else { "--version" };
        first_line_of(&program, arg)
    }
}

fn same_or_inside(path: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").to_lowercase();
    let (p, f) = (norm(path), norm(folder));
    let f = f.trim_end_matches('/');
    p == f || p.starts_with(&format!("{f}/"))
}

/// The program a bare name stands for: a direct lookup in the folders of
/// PATH, skipping the folders in `skip` (read and write granted folders,
/// where the AI could have put a program) and the folder of the Windows
/// store's stand-in programs.
fn find_on_path(name: &str, skip: &[PathBuf]) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
        return None;
    }
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    for dir in std::env::split_paths(&galamay_node::childenv::search_path()) {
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
fn may_run(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn may_run(p: &Path) -> bool {
    p.is_file()
}

/// The first line of what the program prints for `arg`, with no shell, no
/// input and a time limit.
fn first_line_of(program: &Path, arg: &str) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::clean_env(&mut cmd);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < VERSION_TIME => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut text = String::new();
    if let Some(mut out) = child.stdout.take() {
        let mut buf = Vec::new();
        let _ = out.by_ref().take(4_096).read_to_end(&mut buf);
        text = String::from_utf8_lossy(&buf).into_owned();
    }
    if text.trim().is_empty() {
        if let Some(mut err) = child.stderr.take() {
            let mut buf = Vec::new();
            let _ = err.by_ref().take(4_096).read_to_end(&mut buf);
            text = String::from_utf8_lossy(&buf).into_owned();
        }
    }
    let line = plain(text.trim(), 100);
    (!line.is_empty()).then_some(line)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Without a capture backend every screen call says so plainly.
    #[cfg(not(windows))]
    #[test]
    fn screen_capture_is_not_available_off_windows() {
        let s = OsScreen;
        for e in [
            s.screen_count().unwrap_err(),
            s.windows().unwrap_err(),
            s.capture_screen(1).unwrap_err(),
            s.capture_window(1).unwrap_err(),
        ] {
            assert!(e.contains("not available on this system"), "{e}");
        }
    }

    #[test]
    fn a_name_with_a_folder_or_a_dot_is_never_looked_up() {
        for bad in ["", "../git", "C:\\x\\git", "git.exe", "a/b"] {
            assert!(find_on_path(bad, &[]).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_folder_inside_a_skipped_folder_is_skipped() {
        assert!(same_or_inside(
            Path::new("C:\\Work\\bin"),
            Path::new("c:/work")
        ));
        assert!(same_or_inside(
            Path::new("C:\\Work"),
            Path::new("C:\\Work\\")
        ));
        assert!(!same_or_inside(
            Path::new("C:\\Workshop"),
            Path::new("C:\\Work")
        ));
    }
}

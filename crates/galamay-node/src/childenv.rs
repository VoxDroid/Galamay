//! Where programs are looked for, and the variables a program Galamay
//! starts gets, on systems where Galamay's own are not the right ones.
//!
//! - An AppImage runs with variables that point into its own folder
//!   (`LD_LIBRARY_PATH`, `XDG_DATA_DIRS`, ...). Another program would load
//!   Galamay's libraries from there, so every part that points there is
//!   taken out.
//! - A program started from the macOS Dock or a Linux desktop may have a
//!   `PATH` without the folders where people install tools, so those are
//!   looked in last, when they exist.
//!
//! On Windows nothing changes.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Set by an AppImage for itself, whatever they hold.
const APPIMAGE_OWN: [&str; 8] = [
    "APPDIR",
    "APPIMAGE",
    "APPIMAGE_UUID",
    "ARGV0",
    "OWD",
    "GDK_BACKEND",
    "GTK_THEME",
    "PYTHONDONTWRITEBYTECODE",
];

/// The folder an AppImage runs from, when this is one.
fn appdir() -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    std::env::var_os("APPIMAGE")?;
    let dir = PathBuf::from(std::env::var_os("APPDIR")?);
    (dir.is_absolute() && dir.parent().is_some()).then_some(dir)
}

/// Whether `p` lies in the AppImage's folder `dir`, or in one another
/// AppImage ran from. Galamay started again by its own update has such parts
/// left from the version before: that folder is gone, and on a computer with
/// several users another one could make it again and put libraries there.
fn in_appimage(p: &Path, dir: &Path) -> bool {
    p.starts_with(dir)
        || p.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|n| n.starts_with(".mount_"))
        })
}

/// The folders where people install tools, under `home` and elsewhere.
fn usual_folders(home: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = home
        .map(|h| vec![h.join(".local/bin"), h.join(".cargo/bin")])
        .unwrap_or_default();
    out.push("/opt/homebrew/bin".into());
    out.push("/usr/local/bin".into());
    out
}

/// `path` without the folders in `without`, and with those of `more` that
/// are not in it yet at its end.
fn folders(path: &OsStr, without: Option<&Path>, more: Vec<PathBuf>) -> OsString {
    let mut all: Vec<PathBuf> = std::env::split_paths(path)
        .filter(|p| !without.is_some_and(|w| in_appimage(p, w)))
        .collect();
    for m in more {
        if !all.contains(&m) {
            all.push(m);
        }
    }
    std::env::join_paths(all).unwrap_or_else(|_| path.to_owned())
}

/// The folders programs are looked for in, as `PATH` holds them.
pub fn search_path() -> OsString {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if cfg!(windows) {
        return path;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let more = usual_folders(home.as_deref())
        .into_iter()
        .filter(|p| p.is_dir())
        .collect();
    folders(&path, appdir().as_deref(), more)
}

/// `value` without its parts that point into an AppImage, this one (`dir`)
/// or another: `None` when it does not
/// change, `Some(None)` when nothing is left of it.
fn without(value: &OsStr, dir: &Path) -> Option<Option<OsString>> {
    let parts: Vec<PathBuf> = std::env::split_paths(value).collect();
    let kept: Vec<&PathBuf> = parts.iter().filter(|p| !in_appimage(p, dir)).collect();
    if kept.len() == parts.len() {
        return None;
    }
    if kept.iter().all(|p| p.as_os_str().is_empty()) {
        return Some(None);
    }
    Some(std::env::join_paths(kept).ok())
}

/// What to set (`Some`) and to remove (`None`) in the variables of a
/// program Galamay starts.
pub fn changes() -> Vec<(OsString, Option<OsString>)> {
    if cfg!(windows) {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(dir) = appdir() {
        for (k, v) in std::env::vars_os() {
            if k.to_str().is_some_and(|k| APPIMAGE_OWN.contains(&k)) {
                out.push((k, None));
            } else if k != "PATH" {
                if let Some(new) = without(&v, &dir) {
                    out.push((k, new));
                }
            }
        }
    }
    out.push(("PATH".into(), Some(search_path())));
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn what_points_into_the_appimage_is_taken_out() {
        let dir = Path::new("/tmp/.mount_Gala");
        let w = |v: &str| without(OsStr::new(v), dir);
        assert_eq!(w("/usr/share:/opt/x"), None);
        assert_eq!(w(""), None);
        assert_eq!(
            w("/tmp/.mount_Gala/usr/share:/usr/share"),
            Some(Some("/usr/share".into()))
        );
        assert_eq!(w("/tmp/.mount_Gala/usr/lib:"), Some(None));
        assert_eq!(w("/tmp/.mount_Gala/usr/lib"), Some(None));
        assert_eq!(w("/home/x/mount_Gala/lib"), None);
        // What the version before an update left.
        assert_eq!(
            w("/tmp/.mount_Gala/usr/lib/:/tmp/.mount_Old/usr/lib/:/opt/x"),
            Some(Some("/opt/x".into()))
        );
        assert_eq!(w("/tmp/.mount_Old/usr/lib/"), Some(None));
    }

    #[test]
    fn the_usual_folders_come_last_and_once() {
        let path = OsStr::new("/tmp/.mount_Gala/usr/bin:/usr/local/bin:/usr/bin");
        assert_eq!(
            folders(
                path,
                Some(Path::new("/tmp/.mount_Gala")),
                usual_folders(Some(Path::new("/home/x")))
            ),
            "/usr/local/bin:/usr/bin:/home/x/.local/bin:/home/x/.cargo/bin:/opt/homebrew/bin"
        );
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn on_windows_nothing_changes_for_a_program_galamay_starts() {
        assert!(appdir().is_none());
        assert!(changes().is_empty());
        assert_eq!(search_path(), std::env::var_os("PATH").unwrap_or_default());
    }

    // The parts below are what Linux and macOS are built from; they are
    // checked here too, with paths as Windows writes them.

    #[test]
    fn what_points_into_the_appimage_is_taken_out() {
        let dir = Path::new(r"C:\tmp\.mount_Gala");
        let w = |v: &str| without(OsStr::new(v), dir);
        assert_eq!(w(r"C:\usr\share;C:\opt\x"), None);
        assert_eq!(w(""), None);
        assert_eq!(
            w(r"C:\tmp\.mount_Gala\usr\share;C:\usr\share"),
            Some(Some(r"C:\usr\share".into()))
        );
        assert_eq!(w(r"C:\tmp\.mount_Gala\usr\lib;"), Some(None));
        assert_eq!(w(r"C:\home\mount_Gala\lib"), None);
        // What the version before an update left.
        assert_eq!(w(r"C:\tmp\.mount_Old\usr\lib"), Some(None));
    }

    #[test]
    fn the_usual_folders_come_last_and_once() {
        let dir = Path::new(r"C:\tmp\.mount_Gala");
        let home = Path::new(r"C:\home");
        let more = usual_folders(Some(home));
        assert_eq!(more.len(), usual_folders(None).len() + 2);
        assert!(more.iter().take(2).all(|p| p.starts_with(home)));
        let path = OsStr::new(r"C:\tmp\.mount_Gala\bin;C:\bin");
        let again = vec![PathBuf::from(r"C:\bin"), PathBuf::from(r"C:\more")];
        assert_eq!(folders(path, Some(dir), again), r"C:\bin;C:\more");
        assert_eq!(folders(path, None, Vec::new()), path);
        // A folder that cannot be written into a list leaves the list as it
        // was.
        let bad = vec![PathBuf::from("a\"b")];
        assert_eq!(folders(path, Some(dir), bad), path);
    }
}

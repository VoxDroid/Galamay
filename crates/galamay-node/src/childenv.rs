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

/// The folder an AppImage runs from, when this is one. `var` reads a variable
/// of Galamay's own.
fn appdir(var: &dyn Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    var("APPIMAGE")?;
    let dir = PathBuf::from(var("APPDIR")?);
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
    search_path_on(cfg!(windows), &own_var)
}

/// A variable of Galamay's own.
fn own_var(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// [`search_path`] on a system that is Windows or not, with `var` for what
/// Galamay's own variables hold.
fn search_path_on(windows: bool, var: &dyn Fn(&str) -> Option<OsString>) -> OsString {
    let path = var("PATH").unwrap_or_default();
    if windows {
        return path;
    }
    let home = var("HOME").map(PathBuf::from);
    let more = usual_folders(home.as_deref())
        .into_iter()
        .filter(|p| p.is_dir())
        .collect();
    folders(&path, appdir(var).as_deref(), more)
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
    changes_on(cfg!(windows), &own_var, std::env::vars_os())
}

/// [`changes`] on a system that is Windows or not: `vars` are Galamay's own
/// variables, and `var` reads one of them.
fn changes_on(
    windows: bool,
    var: &dyn Fn(&str) -> Option<OsString>,
    vars: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<(OsString, Option<OsString>)> {
    if windows {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(dir) = appdir(var) {
        for (k, v) in vars {
            if k.to_str().is_some_and(|k| APPIMAGE_OWN.contains(&k)) {
                out.push((k, None));
            } else if k != "PATH" {
                if let Some(new) = without(&v, &dir) {
                    out.push((k, new));
                }
            }
        }
    }
    out.push(("PATH".into(), Some(search_path_on(windows, var))));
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

/// What Linux and macOS do, with the variables given: checked on every
/// system, with paths as that system writes them.
#[cfg(test)]
mod system_tests {
    use super::*;
    use std::collections::BTreeMap;

    fn list(parts: &[&Path]) -> OsString {
        std::env::join_paths(parts).unwrap()
    }

    /// An environment of an AppImage that runs from `mount`.
    fn environment(mount: &Path, home: &Path, other: &Path) -> BTreeMap<OsString, OsString> {
        [
            ("APPIMAGE", mount.join("Galamay.AppImage").into()),
            ("APPDIR", mount.into()),
            ("HOME", home.into()),
            ("PATH", list(&[&mount.join("usr/bin"), other])),
            (
                "LD_LIBRARY_PATH",
                list(&[&mount.join("usr/lib"), &other.join("lib")]),
            ),
            ("GTK_PATH", mount.join("usr/lib/gtk").into()),
            ("GTK_THEME", "Adwaita".into()),
            ("LANG", "C".into()),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), v))
        .collect()
    }

    fn told(
        windows: bool,
        env: &BTreeMap<OsString, OsString>,
    ) -> Vec<(OsString, Option<OsString>)> {
        let var = |n: &str| env.get(OsStr::new(n)).cloned();
        changes_on(windows, &var, env.clone().into_iter())
    }

    #[test]
    fn a_program_started_from_an_appimage_gets_nothing_that_points_into_it() {
        let d = tempfile::tempdir().unwrap();
        let mount = d.path().join(".mount_Gala");
        let home = d.path().join("home");
        let other = d.path().join("opt");
        fs_make(&home.join(".local/bin"));
        let env = environment(&mount, &home, &other);
        let out = told(false, &env);
        let get = |name: &str| {
            out.iter()
                .find(|(k, _)| k == OsStr::new(name))
                .map(|(_, v)| v.clone())
        };
        // Its own are removed, whatever they hold.
        for own in ["APPDIR", "APPIMAGE", "GTK_THEME"] {
            assert_eq!(get(own), Some(None), "{own}");
        }
        assert_eq!(
            get("LD_LIBRARY_PATH"),
            Some(Some(list(&[&other.join("lib")])))
        );
        assert_eq!(get("GTK_PATH"), Some(None));
        assert_eq!(get("LANG"), None);
        assert_eq!(get("HOME"), None);
        // The folders of tools that are there come last; the AppImage's own
        // are gone.
        let path = get("PATH").flatten().unwrap();
        let parts: Vec<PathBuf> = std::env::split_paths(&path).collect();
        assert_eq!(parts.first(), Some(&other));
        assert!(parts.contains(&home.join(".local/bin")), "{parts:?}");
        assert!(!parts.contains(&home.join(".cargo/bin")), "{parts:?}");
        assert!(!parts.iter().any(|p| p.starts_with(&mount)), "{parts:?}");
    }

    fn fs_make(dir: &Path) {
        std::fs::create_dir_all(dir).unwrap();
    }

    #[test]
    fn without_an_appimage_only_the_path_is_set_and_on_windows_nothing() {
        let d = tempfile::tempdir().unwrap();
        let mount = d.path().join(".mount_Gala");
        let other = d.path().join("opt");
        let mut env = environment(&mount, d.path(), &other);
        assert!(told(true, &env).is_empty());
        env.remove(OsStr::new("APPIMAGE"));
        let out = told(false, &env);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].0, "PATH");
        // The folders of the variable stay as they are.
        let parts: Vec<PathBuf> = std::env::split_paths(out[0].1.as_ref().unwrap()).collect();
        assert_eq!(parts[..2], [mount.join("usr/bin"), other.clone()]);
        let var = |n: &str| env.get(OsStr::new(n)).cloned();
        assert_eq!(search_path_on(true, &var), env[OsStr::new("PATH")]);
    }

    #[test]
    fn an_appimage_folder_is_taken_only_when_it_names_a_folder_below_the_root() {
        let d = tempfile::tempdir().unwrap();
        let mount = d.path().join(".mount_Gala");
        let found = |appimage: bool, appdir_value: Option<&Path>| {
            appdir(&|n| match n {
                "APPIMAGE" => appimage.then(|| "x".into()),
                "APPDIR" => appdir_value.map(Into::into),
                _ => None,
            })
        };
        assert_eq!(found(true, Some(&mount)), Some(mount.clone()));
        assert_eq!(found(false, Some(&mount)), None);
        assert_eq!(found(true, None), None);
        assert_eq!(found(true, Some(Path::new("relative/folder"))), None);
        let root = d.path().ancestors().last().unwrap();
        assert_eq!(found(true, Some(root)), None);
    }
}

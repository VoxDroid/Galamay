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
//! - Windows gives a running program no news of a `Path` that changed, so a
//!   tool installed a moment ago is not in Galamay's own. The machine's and
//!   the user's `Path` are read from the registry, and their folders that
//!   are not in it yet are looked in last.
//!
//! On Windows the variables of a program Galamay starts are its own.

use std::collections::HashSet;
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

/// The folders programs are looked for in: `PATH`, and what the system or
/// the user has added since Galamay started.
pub fn search_path() -> OsString {
    search_path_on(cfg!(windows), &own_var, &stored_paths())
}

/// The machine's and the user's `Path` as the registry holds them now.
#[cfg(windows)]
fn stored_paths() -> Vec<OsString> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    read_paths(&[
        (
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
        (HKEY_CURRENT_USER, "Environment"),
    ])
}

/// The `Path` value of each of these registry keys that has one.
#[cfg(windows)]
fn read_paths(keys: &[(winreg::HKEY, &str)]) -> Vec<OsString> {
    keys.iter()
        .filter_map(|(root, at)| {
            winreg::RegKey::predef(*root)
                .open_subkey(at)
                .and_then(|key| key.get_value::<OsString, _>("Path"))
                .ok()
        })
        .collect()
}

#[cfg(not(windows))]
fn stored_paths() -> Vec<OsString> {
    Vec::new()
}

/// `value` with every `%NAME%` that `var` knows put in, as Windows does for
/// a `Path` in the registry.
fn expanded(value: &OsStr, var: &dyn Fn(&str) -> Option<OsString>) -> OsString {
    let Some(text) = value.to_str() else {
        return value.to_owned();
    };
    let mut out = OsString::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push(before);
        match after.split_once('%') {
            Some((name, tail)) => match var(name) {
                Some(v) => {
                    out.push(v);
                    rest = tail;
                }
                // Not a variable: the sign stays, and the next one may open one.
                None => {
                    out.push("%");
                    rest = after;
                }
            },
            None => {
                out.push("%");
                rest = after;
            }
        }
    }
    out.push(rest);
    out
}

/// `path` followed by the folders of `stored` that are not in it. Windows
/// takes no notice of the case of a letter or of a last separator.
fn with_stored(
    path: &OsStr,
    stored: &[OsString],
    var: &dyn Fn(&str) -> Option<OsString>,
) -> OsString {
    let key = |p: &Path| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    let mut all: Vec<PathBuf> = std::env::split_paths(path).collect();
    let mut seen: HashSet<String> = all.iter().map(|p| key(p)).collect();
    let before = all.len();
    for value in stored {
        for p in std::env::split_paths(&expanded(value, var)) {
            if p.is_absolute() && seen.insert(key(&p)) {
                all.push(p);
            }
        }
    }
    if all.len() == before {
        return path.to_owned();
    }
    // What was split apart can always be written as a list again.
    std::env::join_paths(all).unwrap_or(path.to_owned())
}

/// A variable of Galamay's own.
fn own_var(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

/// [`search_path`] on a system that is Windows or not, with `var` for what
/// Galamay's own variables hold and `stored` for the registry's `Path`s.
fn search_path_on(
    windows: bool,
    var: &dyn Fn(&str) -> Option<OsString>,
    stored: &[OsString],
) -> OsString {
    let path = var("PATH").unwrap_or_default();
    if windows {
        return with_stored(&path, stored, var);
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
    out.push(("PATH".into(), Some(search_path_on(windows, var, &[]))));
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
    }

    #[test]
    fn the_search_holds_the_own_path_first_and_then_the_folders_of_the_registry() {
        let own = std::env::var_os("PATH").unwrap_or_default();
        let found = search_path();
        let mine: Vec<PathBuf> = std::env::split_paths(&own).collect();
        let all: Vec<PathBuf> = std::env::split_paths(&found).collect();
        assert_eq!(all[..mine.len()], mine[..]);
        // The machine's own Path is there, whatever Galamay was started with.
        let root = std::env::var("SystemRoot").unwrap().to_lowercase();
        assert!(!stored_paths().is_empty());
        assert!(
            all.iter()
                .any(|p| p.to_string_lossy().to_lowercase().starts_with(&root)),
            "{all:?}"
        );
    }

    #[test]
    fn a_folder_of_the_registry_is_added_once_with_its_variables_put_in() {
        let var = |name: &str| (name == "HERE").then(|| OsString::from(r"C:\here"));
        let stored = [
            OsString::from(r"c:\BIN\;%HERE%\tools;relative;%NONE%\x;C:\50%"),
            OsString::from(r"C:\here\tools\;D:\more"),
        ];
        assert_eq!(
            with_stored(OsStr::new(r"C:\bin"), &stored, &var),
            r"C:\bin;C:\here\tools;C:\50%;D:\more"
        );
        // Nothing new: the list stays as it was written.
        let same = [OsString::from(r"C:\bin\")];
        assert_eq!(with_stored(OsStr::new(r"C:\bin;"), &same, &var), r"C:\bin;");
        assert_eq!(expanded(OsStr::new("%%HERE%"), &var), r"%C:\here");
        // A quoted folder with the sign that parts the list is quoted again.
        let quoted = [OsString::from("\"C:\\a;b\"")];
        assert_eq!(
            with_stored(OsStr::new(r"C:\bin"), &quoted, &var),
            "C:\\bin;\"C:\\a;b\""
        );
    }

    #[test]
    fn a_variable_that_is_no_unicode_stays_as_it_is() {
        use std::os::windows::ffi::OsStringExt;
        let odd = OsString::from_wide(&[0x43, 0x3a, 0xd800]);
        assert_eq!(expanded(&odd, &|_| None), odd);
    }

    #[test]
    fn a_key_without_a_path_adds_nothing() {
        use winreg::enums::HKEY_CURRENT_USER;
        assert!(read_paths(&[(HKEY_CURRENT_USER, r"Software\Galamay\no-such-key")]).is_empty());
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
        assert_eq!(search_path_on(true, &var, &[]), env[OsStr::new("PATH")]);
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

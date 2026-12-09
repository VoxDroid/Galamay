//! The app's own small file in the data folder: `desktop-prefs.json`, which
//! records what closing the window does (`close_window`: ask every time,
//! keep running in the tray, or quit).
//!
//! Task goals and states are the engine's: it keeps them in
//! `engine-tasks.jsonl`. Earlier versions of this app kept their own copy in
//! `desktop-tasks.json`; that file is no longer read, written or removed.
//!
//! The file is written to a temporary name, flushed and renamed into place,
//! so a crash leaves the old or the new file, never half of one. A file that
//! cannot be read is set aside and started again rather than stopping the app.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// File name of the preferences.
pub const PREFS_FILE: &str = "desktop-prefs.json";
/// File name of the task notes earlier versions kept. Not used; named so a
/// test can check it is left alone.
pub const OLD_TASKS_FILE: &str = "desktop-tasks.json";

/// What closing the main window does while the engine runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseWindow {
    /// Ask each time, with the choice to remember the answer.
    #[default]
    Ask,
    /// Hide the window; Galamay keeps running in the tray.
    Tray,
    /// Quit Galamay.
    Quit,
}

/// User preferences. Fields this version does not know, such as the
/// `close_notice_seen` that earlier versions wrote, are ignored and dropped
/// at the next save.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// What closing the window does.
    #[serde(default)]
    pub close_window: CloseWindow,
}

/// Reads a JSON file. A missing file gives the default; a damaged one is
/// renamed to `<name>.damaged` and also gives the default.
fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(_) => {
                let mut aside = path.as_os_str().to_owned();
                aside.push(".damaged");
                let _ = fs::rename(path, PathBuf::from(aside));
                T::default()
            }
        },
        Err(_) => T::default(),
    }
}

/// Writes a JSON file atomically: temporary file, flush, rename.
fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(std::io::Error::other)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// The preferences file.
#[derive(Debug)]
pub struct PrefsFile {
    path: PathBuf,
    /// The current values.
    pub prefs: Prefs,
}

impl PrefsFile {
    /// Loads the preferences from the data folder.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(PREFS_FILE);
        let prefs = load(&path);
        Self { path, prefs }
    }

    /// Saves the current values. Returns whether that worked.
    pub fn save(&self) -> bool {
        save(&self.path, &self.prefs).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_prefs_file_is_set_aside() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PREFS_FILE), b"{not json").unwrap();
        let p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Ask);
        assert!(d.path().join(format!("{PREFS_FILE}.damaged")).exists());
    }

    #[test]
    fn prefs_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let mut p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Ask);
        for choice in [CloseWindow::Tray, CloseWindow::Quit, CloseWindow::Ask] {
            p.prefs.close_window = choice;
            assert!(p.save());
            assert_eq!(PrefsFile::open(d.path()).prefs.close_window, choice);
        }
        p.prefs.close_window = CloseWindow::Tray;
        assert!(p.save());
        assert_eq!(
            fs::read_to_string(d.path().join(PREFS_FILE)).unwrap(),
            r#"{"close_window":"tray"}"#
        );
    }

    #[test]
    fn the_answer_earlier_versions_kept_is_not_carried_over() {
        // Earlier versions recorded only that the close notice was answered,
        // not which way, so the question is asked again.
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PREFS_FILE), br#"{"close_notice_seen":true}"#).unwrap();
        let p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Ask);
        assert!(!d.path().join(format!("{PREFS_FILE}.damaged")).exists());
    }
}

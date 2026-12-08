//! The app's own small file in the data folder: `desktop-prefs.json`, which
//! records whether the user has seen the "keeps running in the tray" notice.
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

/// User preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// The notice about closing the window was shown and answered.
    #[serde(default)]
    pub close_notice_seen: bool,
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
        assert!(!p.prefs.close_notice_seen);
        assert!(d.path().join(format!("{PREFS_FILE}.damaged")).exists());
    }

    #[test]
    fn prefs_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let mut p = PrefsFile::open(d.path());
        assert!(!p.prefs.close_notice_seen);
        p.prefs.close_notice_seen = true;
        assert!(p.save());
        assert!(PrefsFile::open(d.path()).prefs.close_notice_seen);
    }
}

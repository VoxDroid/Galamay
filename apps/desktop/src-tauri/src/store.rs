//! The app's own small file in the data folder: `desktop-prefs.json`, which
//! records what closing the window does (`close_window`: ask every time,
//! keep running in the tray, or quit), what a new copy still has to set up
//! or has set up (`setup_due`, `folder_granted`, `start_chosen`,
//! `first_setup`), whether it was said once that Galamay goes on in the tray
//! (`tray_notice_seen`), and whether Galamay starts in the tray
//! when Windows starts it (`start_in_tray`) and whether it shows a Windows
//! notification when changes wait for an answer while the window is hidden
//! (`notify_when_hidden`, on unless turned off), whether the offer to work
//! without asking was answered (`open_offered`), and how the window looks
//! (`look`). The mode itself is the engine's, in `engine-mode.json`.
//! Whether Windows starts it at all
//! is not kept here: that is the Run entry in the user's registry, which
//! Settings turns on and off.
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
    Ask,
    /// Hide the window; Galamay keeps running in the tray. What a new copy
    /// does.
    #[default]
    Tray,
    /// Quit Galamay.
    Quit,
}

/// How much the window moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookStyle {
    /// The arm brings questions and takes the answers away.
    #[default]
    Lively,
    /// The arm is drawn, and nothing moves.
    Still,
    /// No arm and no movement.
    Simple,
}

/// The size of the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    /// 16 px.
    #[default]
    Medium,
    /// 18 px.
    Large,
    /// 20 px.
    Larger,
}

/// The colours of the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// As Windows is set.
    #[default]
    System,
    /// Ink on paper.
    Light,
    /// Paper on ink.
    Dark,
}

/// The room between things.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spacing {
    /// The usual room.
    #[default]
    Roomy,
    /// Less room, so more fits.
    Compact,
}

/// How the window looks (the Look page).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    /// How much moves.
    #[serde(default)]
    pub style: LookStyle,
    /// The size of the text.
    #[serde(default)]
    pub text: TextSize,
    /// The colours.
    #[serde(default)]
    pub theme: Theme,
    /// The room between things.
    #[serde(default)]
    pub spacing: Spacing,
}

/// What Galamay set up by itself when the first browser of a new copy paired,
/// until the user has seen it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstSetup {
    /// The folder it made and granted.
    pub folder: Option<String>,
    /// Whether it starts with the computer now, hidden in the tray.
    pub starts_with_computer: bool,
}

impl FirstSetup {
    /// This, unless nothing is left in it to say.
    pub fn still(self) -> Option<Self> {
        (self.folder.is_some() || self.starts_with_computer).then_some(self)
    }
}

/// User preferences. Fields this version does not know, such as the
/// `close_notice_seen` that earlier versions wrote, are ignored and dropped
/// at the next save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// What closing the window does. A file without it is from a copy that
    /// asked.
    #[serde(default = "asks")]
    pub close_window: CloseWindow,
    /// When Windows starts Galamay at sign-in, the window stays hidden and
    /// Galamay waits in the tray.
    #[serde(default)]
    pub start_in_tray: bool,
    /// While the window is hidden, a Windows notification says how many
    /// changes wait for an answer. On unless turned off.
    #[serde(default = "on")]
    pub notify_when_hidden: bool,
    /// What versions before 0.5 wrote while the mode was Bypass. Read once,
    /// at the first start of this version, and then gone.
    #[serde(
        default,
        rename = "bypass_on",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub old_bypass_on: bool,
    /// The offer to stop asking was answered, or was never needed: a new
    /// copy starts that way. Only a copy set up before 0.5 starts without.
    #[serde(default)]
    pub open_offered: bool,
    /// How the window looks.
    #[serde(default)]
    pub look: Look,
    /// The language of the window, as a BCP 47 tag; none follows the
    /// system's. A file from before there were languages has no such field
    /// and stays in English.
    #[serde(default = "english")]
    pub language: Option<String>,
    /// Galamay asks GitHub by itself whether a newer version exists. On
    /// unless turned off; only a release build can look.
    #[serde(default = "on")]
    pub look_for_updates: bool,
    /// A new copy whose first browser has not paired yet. Never set for a
    /// copy that was used before.
    #[serde(default)]
    pub setup_due: bool,
    /// The user granted a folder before that.
    #[serde(default)]
    pub folder_granted: bool,
    /// The user used the switch for starting at sign-in: a new copy leaves it
    /// as it is.
    #[serde(default)]
    pub start_chosen: bool,
    /// It was said once that Galamay goes on in the tray.
    #[serde(default)]
    pub tray_notice_seen: bool,
    /// What was set up by itself, until the user has seen it.
    #[serde(default)]
    pub first_setup: Option<FirstSetup>,
}

// The type is the field's, which serde asks for.
#[allow(clippy::unnecessary_wraps)]
fn english() -> Option<String> {
    Some("en".to_owned())
}

const fn on() -> bool {
    true
}

const fn asks() -> CloseWindow {
    CloseWindow::Ask
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            close_window: CloseWindow::default(),
            start_in_tray: false,
            notify_when_hidden: true,
            old_bypass_on: false,
            open_offered: false,
            look: Look::default(),
            language: None,
            look_for_updates: true,
            setup_due: false,
            folder_granted: false,
            start_chosen: false,
            tray_notice_seen: false,
            first_setup: None,
        }
    }
}

/// Reads a JSON file. `None` when there is none or it cannot be read; a
/// damaged one is renamed to `<name>.damaged`.
fn load<T: DeserializeOwned>(path: &Path) -> Option<T> {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => Some(v),
            Err(_) => {
                let mut aside = path.as_os_str().to_owned();
                aside.push(".damaged");
                let _ = fs::rename(path, PathBuf::from(aside));
                None
            }
        },
        Err(_) => None,
    }
}

/// Writes a JSON file atomically: temporary file, flush, rename.
fn save<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = fs::File::create(&tmp)?;
        // A full disk shows here: the old file is then left as it was.
        galamay_node::fault::at("store.write", path)
            .and_then(|()| f.write_all(&bytes))
            .and_then(|()| f.sync_all())?;
    }
    fs::rename(&tmp, path)
}

/// The preferences file.
#[derive(Debug)]
pub struct PrefsFile {
    path: PathBuf,
    /// The current values.
    pub prefs: Prefs,
    /// The values as the file last had them.
    kept: Prefs,
    /// A change of the values could not be saved.
    unsaved: bool,
    /// The file was made for a copy that was never used.
    new_copy: bool,
}

/// `file` with every value that differs between `before` and `now`, as `now`
/// has it.
fn with_changes(before: &Prefs, now: &Prefs, file: Prefs) -> Prefs {
    let fields = |p: &Prefs| {
        serde_json::to_value(p)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    };
    let (before, mut out) = (fields(before), fields(&file));
    let now = fields(now);
    // What is written no more was taken away.
    out.retain(|name, _| now.contains_key(name) || !before.contains_key(name));
    for (name, value) in now {
        if before.get(&name) != Some(&value) {
            out.insert(name, value);
        }
    }
    serde_json::from_value(serde_json::Value::Object(out)).unwrap_or(file)
}

impl PrefsFile {
    /// Loads the preferences from the data folder.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(PREFS_FILE);
        let first = !path.exists();
        let read: Option<Prefs> = load(&path);
        // A file that is there and cannot be read may have said to ask.
        let lost = !first && read.is_none();
        let mut prefs = read.unwrap_or_default();
        if lost {
            prefs.close_window = CloseWindow::Ask;
        }
        let mut p = Self {
            kept: prefs.clone(),
            prefs,
            path,
            unsaved: false,
            new_copy: false,
        };
        if first {
            // Versions before there were languages wrote this file only once
            // something was set; their journal tells them from a new
            // installation. Saved now, as the engine is about to make one.
            if dir.join("journal.db").exists() {
                p.prefs.language = english();
                p.prefs.close_window = CloseWindow::Ask;
            } else {
                p.new_copy = true;
                p.prefs.setup_due = true;
                p.prefs.open_offered = true;
            }
            // The engine makes the data folder only after this.
            let _ = fs::create_dir_all(dir);
            p.save();
            // Nothing the user set.
            p.unsaved = false;
            p.kept = p.prefs.clone();
        }
        p
    }

    /// A new copy where no tray shows goes on asking before it hides.
    pub fn ask_in_a_new_copy(&mut self) {
        if self.new_copy {
            self.prefs.close_window = CloseWindow::Ask;
            self.save();
        }
    }

    /// Writes the file where there is none yet: the data folder could not be
    /// made, or written to, when a new copy first tried.
    pub fn write_if_missing(&mut self) {
        if !self.path.exists() && save(&self.path, &self.prefs).is_ok() {
            self.kept = self.prefs.clone();
            self.unsaved = false;
        }
    }

    /// Reads the file again. A change the user made that could not be saved
    /// holds until Galamay quits, so it is put into what the file has, which
    /// may be more than could be read before.
    pub fn look_again(&mut self, dir: &Path) {
        // With no file there is nothing to read, and what is known of a new
        // copy must not be lost because its journal is there now.
        if !self.path.exists() {
            self.write_if_missing();
            return;
        }
        let mut again = Self::open(dir);
        if self.unsaved {
            again.prefs = with_changes(&self.kept, &self.prefs, again.prefs);
            again.save();
        }
        *self = again;
    }

    /// Saves the current values. Returns whether that worked.
    pub fn save(&mut self) -> bool {
        self.unsaved = save(&self.path, &self.prefs).is_err();
        if !self.unsaved {
            self.kept = self.prefs.clone();
        }
        !self.unsaved
    }
}

#[cfg(test)]
#[path = "store_setup_tests.rs"]
mod setup_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_held_back_does_not_cost_the_settings_that_could_not_be_read() {
        let d = tempfile::tempdir().unwrap();
        let (file, away) = (d.path().join(PREFS_FILE), d.path().join("away"));
        let mut first = PrefsFile::open(d.path());
        first.prefs.start_in_tray = true;
        first.prefs.language = Some("de".to_owned());
        assert!(first.save());
        // The file cannot be read when Galamay starts, nor written later.
        fs::rename(&file, &away).unwrap();
        fs::create_dir(&file).unwrap();
        let mut p = PrefsFile::open(d.path());
        assert!(!p.prefs.start_in_tray);
        p.prefs.close_window = CloseWindow::Quit;
        assert!(!p.save());
        // Still not: the change holds.
        p.look_again(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Quit);
        // The user repaired it.
        fs::remove_dir(&file).unwrap();
        fs::rename(&away, &file).unwrap();
        p.look_again(d.path());
        for p in [p, PrefsFile::open(d.path())] {
            assert_eq!(p.prefs.close_window, CloseWindow::Quit);
            assert!(p.prefs.start_in_tray);
            assert_eq!(p.prefs.language.as_deref(), Some("de"));
        }
    }

    #[test]
    fn a_write_the_disk_refuses_leaves_the_old_file_as_it_was() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(PREFS_FILE);
        let mut p = PrefsFile::open(d.path());
        p.prefs.close_window = CloseWindow::Tray;
        assert!(p.save());
        let before = fs::read(&file).unwrap();
        let full =
            galamay_node::fault::arm("store.write", d.path(), 0, std::io::ErrorKind::StorageFull);
        p.prefs.close_window = CloseWindow::Quit;
        assert!(!p.save());
        assert_eq!(full.fired(), 1);
        assert_eq!(fs::read(&file).unwrap(), before);
    }

    #[test]
    fn what_cannot_be_written_as_json_writes_nothing() {
        struct Never;
        impl Serialize for Never {
            fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("no"))
            }
        }
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("x.json");
        assert_eq!(save(&file, &Never).unwrap_err().to_string(), "no");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_damaged_prefs_file_is_set_aside() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PREFS_FILE), b"{not json").unwrap();
        let p = PrefsFile::open(d.path());
        // What it had chosen for closing is not known, so it asks.
        let want = Prefs {
            close_window: CloseWindow::Ask,
            ..Prefs::default()
        };
        assert_eq!(p.prefs, want);
        assert!(d.path().join(format!("{PREFS_FILE}.damaged")).exists());
    }

    #[test]
    fn a_new_install_follows_the_system_language_and_an_older_one_stays_english() {
        let d = tempfile::tempdir().unwrap();
        let mut p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.language, None);
        assert!(p.save());
        assert_eq!(PrefsFile::open(d.path()).prefs.language, None);
        fs::write(d.path().join(PREFS_FILE), b"{\"start_in_tray\":true}").unwrap();
        let p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.language.as_deref(), Some("en"));
        assert!(p.prefs.start_in_tray);
        // One that never set anything has no such file, only its journal.
        fs::remove_file(d.path().join(PREFS_FILE)).unwrap();
        fs::write(d.path().join("journal.db"), b"").unwrap();
        for _ in 0..2 {
            let p = PrefsFile::open(d.path());
            assert_eq!(p.prefs.language.as_deref(), Some("en"));
        }
        // A new installation is still one once its journal is there.
        fs::remove_file(d.path().join("journal.db")).unwrap();
        fs::remove_file(d.path().join(PREFS_FILE)).unwrap();
        PrefsFile::open(d.path());
        fs::write(d.path().join("journal.db"), b"").unwrap();
        assert_eq!(PrefsFile::open(d.path()).prefs.language, None);
    }

    #[test]
    fn a_new_installation_is_recorded_before_its_data_folder_is_made() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("app").join("engine");
        assert!(PrefsFile::open(&data).prefs.open_offered);
        // The engine makes its journal there, and the next start reads the
        // same installation.
        fs::write(data.join("journal.db"), b"").unwrap();
        let p = PrefsFile::open(&data);
        assert!(p.prefs.open_offered);
        assert_eq!(p.prefs.language, None);
    }

    #[test]
    fn prefs_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let mut p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Tray);
        for choice in [CloseWindow::Tray, CloseWindow::Quit, CloseWindow::Ask] {
            p.prefs.close_window = choice;
            assert!(p.save());
            assert_eq!(PrefsFile::open(d.path()).prefs.close_window, choice);
        }
        p.prefs.close_window = CloseWindow::Tray;
        assert!(p.save());
        assert_eq!(
            fs::read_to_string(d.path().join(PREFS_FILE)).unwrap(),
            r#"{"close_window":"tray","start_in_tray":false,"notify_when_hidden":true,"open_offered":true,"look":{"style":"lively","text":"medium","theme":"system","spacing":"roomy"},"language":null,"look_for_updates":true,"setup_due":true,"folder_granted":false,"start_chosen":false,"tray_notice_seen":false,"first_setup":null}"#
        );
        p.prefs.start_in_tray = true;
        assert!(p.save());
        let again = PrefsFile::open(d.path());
        assert!(again.prefs.start_in_tray);
        assert_eq!(again.prefs.close_window, CloseWindow::Tray);
        p.prefs.notify_when_hidden = false;
        assert!(p.save());
        assert!(!PrefsFile::open(d.path()).prefs.notify_when_hidden);
        let look = Look {
            style: LookStyle::Simple,
            text: TextSize::Larger,
            theme: Theme::Dark,
            spacing: Spacing::Compact,
        };
        p.prefs.look = look;
        assert!(p.save());
        assert_eq!(PrefsFile::open(d.path()).prefs.look, look);
    }

    #[test]
    fn a_file_from_the_last_version_reads_with_start_in_tray_off_and_notifications_on() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PREFS_FILE), br#"{"close_window":"quit"}"#).unwrap();
        let p = PrefsFile::open(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Quit);
        assert!(!p.prefs.start_in_tray);
        assert!(p.prefs.notify_when_hidden);
        assert_eq!(p.prefs.look, Look::default());
        // No file at all reads the same way.
        let e = tempfile::tempdir().unwrap();
        assert!(PrefsFile::open(e.path()).prefs.notify_when_hidden);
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

    #[test]
    fn looking_again_reads_the_file_when_no_change_waits_to_be_saved() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join(PREFS_FILE);
        let tmp = d.path().join(format!("{PREFS_FILE}.tmp"));
        // The first save of a new installation fails: a folder is where the
        // temporary file goes. The user has set nothing.
        fs::create_dir(&tmp).unwrap();
        let mut p = PrefsFile::open(d.path());
        assert!(!file.exists());
        fs::remove_dir(&tmp).unwrap();
        fs::write(&file, br#"{"close_window":"quit"}"#).unwrap();
        p.look_again(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Quit);
        // The same after a change that was saved.
        p.prefs.close_window = CloseWindow::Tray;
        assert!(p.save());
        fs::write(&file, br#"{"start_in_tray":true}"#).unwrap();
        p.look_again(d.path());
        assert_eq!(p.prefs.close_window, CloseWindow::Ask);
        assert!(p.prefs.start_in_tray);
    }
}

//! The app's own small files in the data folder.
//!
//! - `desktop-tasks.json`: the goal and last known state of each task. The
//!   engine keeps tasks in memory only and the journal records neither goal
//!   nor state, so without this file the history would lose both on restart.
//! - `desktop-prefs.json`: whether the user has seen the "keeps running in
//!   the tray" notice.
//!
//! Both are written to a temporary name, flushed and renamed into place, so
//! a crash leaves the old or the new file, never half of one. A file that
//! cannot be read is set aside and started again rather than stopping the app.

use std::collections::HashMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use galamay_protocol::wire::TaskState;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// File name of the task notes.
pub const TASKS_FILE: &str = "desktop-tasks.json";
/// File name of the preferences.
pub const PREFS_FILE: &str = "desktop-prefs.json";
/// Most tasks remembered; the oldest are forgotten first.
pub const MAX_NOTES: usize = 5000;
/// Longest goal kept, in characters (the engine already cuts goals to 500).
const MAX_GOAL_CHARS: usize = 500;
/// Longest reason kept, in characters.
const MAX_REASON_CHARS: usize = 1000;

/// What the app remembers about one task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskNote {
    /// The user's request that started the task.
    pub goal: String,
    /// The last state the engine reported.
    pub state: TaskState,
    /// Why, when the engine gave a reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When the app first saw the task, seconds since 1970.
    pub first_seen: i64,
    /// When the state last changed, seconds since 1970.
    pub updated: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct TasksFile {
    #[serde(default)]
    tasks: HashMap<String, TaskNote>,
}

/// User preferences.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    /// The notice about closing the window was shown and answered.
    #[serde(default)]
    pub close_notice_seen: bool,
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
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

/// The task notes, kept in memory and saved on every change.
#[derive(Debug)]
pub struct TaskNotes {
    path: PathBuf,
    file: TasksFile,
}

impl TaskNotes {
    /// Loads the notes from the data folder.
    pub fn open(dir: &Path) -> Self {
        let path = dir.join(TASKS_FILE);
        let file = load(&path);
        Self { path, file }
    }

    /// Records what the engine reported about a task. Returns whether the
    /// file could be saved (the note is kept in memory either way).
    pub fn record(
        &mut self,
        task: &str,
        goal: &str,
        state: TaskState,
        reason: Option<&str>,
        now: i64,
    ) -> bool {
        let goal = clip(goal, MAX_GOAL_CHARS);
        let reason = reason.map(|r| clip(r, MAX_REASON_CHARS));
        let note = self
            .file
            .tasks
            .entry(task.to_owned())
            .or_insert_with(|| TaskNote {
                goal: goal.clone(),
                state,
                reason: None,
                first_seen: now,
                updated: now,
            });
        if !goal.is_empty() {
            note.goal = goal;
        }
        note.state = state;
        note.reason = reason;
        note.updated = now;
        self.trim();
        save(&self.path, &self.file).is_ok()
    }

    fn trim(&mut self) {
        let over = self.file.tasks.len().saturating_sub(MAX_NOTES);
        if over == 0 {
            return;
        }
        let mut by_age: Vec<(i64, String)> = self
            .file
            .tasks
            .iter()
            .map(|(k, v)| (v.updated, k.clone()))
            .collect();
        by_age.sort();
        for (_, k) in by_age.into_iter().take(over) {
            self.file.tasks.remove(&k);
        }
    }

    /// The note for a task.
    pub fn get(&self, task: &str) -> Option<&TaskNote> {
        self.file.tasks.get(task)
    }

    /// Every note.
    pub fn all(&self) -> impl Iterator<Item = (&String, &TaskNote)> {
        self.file.tasks.iter()
    }

    /// How many tasks are remembered.
    pub fn len(&self) -> usize {
        self.file.tasks.len()
    }

    /// Whether no task is remembered.
    pub fn is_empty(&self) -> bool {
        self.file.tasks.is_empty()
    }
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
    fn notes_survive_a_reload() {
        let d = tempfile::tempdir().unwrap();
        let mut n = TaskNotes::open(d.path());
        assert!(n.record("t1", "Sort my downloads", TaskState::Running, None, 10));
        assert!(n.record("t1", "", TaskState::Done, Some("finished"), 20));
        let n = TaskNotes::open(d.path());
        let note = n.get("t1").unwrap();
        assert_eq!(note.goal, "Sort my downloads");
        assert_eq!(note.state, TaskState::Done);
        assert_eq!(note.reason.as_deref(), Some("finished"));
        assert_eq!(note.first_seen, 10);
        assert_eq!(note.updated, 20);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(TASKS_FILE), b"{not json").unwrap();
        let n = TaskNotes::open(d.path());
        assert!(n.is_empty());
        assert!(d.path().join(format!("{TASKS_FILE}.damaged")).exists());
    }

    #[test]
    fn the_oldest_notes_are_forgotten() {
        let d = tempfile::tempdir().unwrap();
        let mut n = TaskNotes::open(d.path());
        for i in 0..(MAX_NOTES + 3) {
            let t = i64::try_from(i).unwrap();
            n.file.tasks.insert(
                format!("t{i}"),
                TaskNote {
                    goal: String::new(),
                    state: TaskState::Done,
                    reason: None,
                    first_seen: t,
                    updated: t,
                },
            );
        }
        n.record("tnew", "g", TaskState::Running, None, 1_000_000);
        assert_eq!(n.len(), MAX_NOTES);
        assert!(n.get("t0").is_none());
        assert!(n.get("tnew").is_some());
    }

    #[test]
    fn long_goals_are_cut() {
        let d = tempfile::tempdir().unwrap();
        let mut n = TaskNotes::open(d.path());
        n.record("t1", &"x".repeat(5000), TaskState::Running, None, 1);
        assert_eq!(n.get("t1").unwrap().goal.chars().count(), 500);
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

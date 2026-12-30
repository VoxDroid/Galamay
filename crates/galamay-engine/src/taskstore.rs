//! The task record (section 9, "Engine restart"): each task's goal and
//! latest state, kept in `engine-tasks.jsonl` in the data folder so the
//! desktop app can list tasks after a restart.
//!
//! - One JSON line is appended whenever a task starts or changes state.
//! - On start the file is read, the latest line of each task kept (at most
//!   [`MAX_KEPT_TASKS`], the most recent), and the file written back
//!   compacted through a temporary file and a rename.
//! - A task whose latest state is still open was cut off by a crash: it is
//!   recorded as `failed`. An orderly stop records every open task as
//!   `stopped` first.
//! - A line that cannot be read is skipped (with one start warning); the
//!   record is a convenience for the UI, never a reason not to start.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use galamay_protocol::wire::{TabId, TaskState};
use serde::{Deserialize, Serialize};

/// Name of the task record in the data folder.
pub const TASKS_FILE: &str = "engine-tasks.jsonl";

/// Most tasks the record keeps.
pub const MAX_KEPT_TASKS: usize = 1000;

/// Reason recorded for a task that was open when the engine stopped in an
/// orderly way.
pub(crate) const CLOSED_REASON: &str = "Galamay was closed while this task was open.";

/// Reason recorded for a task that was open when the engine stopped
/// without an orderly stop.
pub(crate) const CRASHED_REASON: &str = "Galamay stopped before this task ended.";

/// One task as the record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRecord {
    /// Task id.
    pub task: String,
    /// The chat tab.
    pub tab: TabId,
    /// The user's request that started it.
    pub goal: String,
    /// Latest state.
    pub state: TaskState,
    /// Why, when there is a reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When the task started, in milliseconds since 1970.
    pub started_at: i64,
    /// When the state was recorded, in milliseconds since 1970.
    pub at: i64,
    /// The chat it came from, with the title when last recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<galamay_protocol::wire::ChatLabel>,
}

impl TaskRecord {
    fn is_open(&self) -> bool {
        matches!(
            self.state,
            TaskState::Running | TaskState::WaitingApproval | TaskState::Paused
        )
    }
}

/// One task as [`crate::Engine::tasks`] lists it: what the task record and
/// the node's journal know of it. A task the engine ran since the record
/// began has `state`; a task with journal rows has `journal`; most have
/// both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskSummary {
    /// Task id.
    pub id: String,
    /// The user's request that started it; empty when unknown.
    pub goal: String,
    /// Latest state, when the task record has the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<TaskState>,
    /// Why it is in that state, when there is a reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The chat tab, when the task record has the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<TabId>,
    /// The chat it came from (site and title), when the task record knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<galamay_protocol::wire::ChatLabel>,
    /// When the task started, in milliseconds since 1970.
    pub started_at: i64,
    /// When the state was last recorded, in milliseconds since 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    /// What the node's journal knows (steps, undo), when it has the task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal: Option<galamay_node::TaskInfo>,
    /// How far the AI's task list of this task is, when it wrote one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub todo: Option<crate::todo::TodoCount>,
}

/// Joins the task record and the journal's tasks, newest first.
pub(crate) fn summaries(
    records: Vec<TaskRecord>,
    journal: Vec<galamay_node::TaskInfo>,
) -> Vec<TaskSummary> {
    let mut by_id: HashMap<String, TaskSummary> = HashMap::new();
    for r in records {
        by_id.insert(
            r.task.clone(),
            TaskSummary {
                id: r.task,
                goal: r.goal,
                state: Some(r.state),
                reason: r.reason,
                tab: Some(r.tab),
                chat: r.chat,
                started_at: r.started_at,
                updated_at: Some(r.at),
                journal: None,
                todo: None,
            },
        );
    }
    for info in journal {
        let created_ms = info.created_at.saturating_mul(1000);
        match by_id.get_mut(&info.id) {
            Some(s) => s.journal = Some(info),
            None => {
                by_id.insert(
                    info.id.clone(),
                    TaskSummary {
                        id: info.id.clone(),
                        goal: String::new(),
                        state: None,
                        reason: None,
                        tab: None,
                        chat: None,
                        started_at: created_ms,
                        updated_at: None,
                        journal: Some(info),
                        todo: None,
                    },
                );
            }
        }
    }
    let mut all: Vec<TaskSummary> = by_id.into_values().collect();
    all.sort_by(|a, b| {
        b.started_at
            .cmp(&a.started_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    all
}

/// Milliseconds since 1970 by the system clock (records outlive the
/// injectable clock of a run).
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[derive(Debug)]
pub(crate) struct TaskStore {
    path: PathBuf,
    file: Option<File>,
    records: HashMap<String, TaskRecord>,
    /// Set after the first write failure, so the user is warned once.
    failed: bool,
}

impl TaskStore {
    /// Opens the record in `data_dir`. Returns the store and any warnings.
    pub(crate) fn open(data_dir: &Path) -> (Self, Vec<String>) {
        let path = data_dir.join(TASKS_FILE);
        let mut warnings = Vec::new();
        let mut records: HashMap<String, TaskRecord> = HashMap::new();
        match fs::read_to_string(&path) {
            Ok(text) => {
                let mut bad = 0usize;
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    match serde_json::from_str::<TaskRecord>(line) {
                        Ok(r) => {
                            records.insert(r.task.clone(), r);
                        }
                        Err(_) => bad += 1,
                    }
                }
                if bad > 0 {
                    warnings.push(format!(
                        "{bad} line(s) of the task record {} could not be read and were left out.",
                        path.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => warnings.push(format!(
                "The task record {} could not be read ({e}); tasks from before this start are not listed with their goal.",
                path.display()
            )),
        }
        let at = now_ms();
        for r in records.values_mut().filter(|r| r.is_open()) {
            r.state = TaskState::Failed;
            r.reason = Some(CRASHED_REASON.to_owned());
            r.at = at;
        }
        if records.len() > MAX_KEPT_TASKS {
            let mut all: Vec<TaskRecord> = records.into_values().collect();
            all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.task.cmp(&a.task)));
            all.truncate(MAX_KEPT_TASKS);
            records = all.into_iter().map(|r| (r.task.clone(), r)).collect();
        }
        let mut store = Self {
            path,
            file: None,
            records,
            failed: false,
        };
        if let Err(e) = store.compact() {
            warnings.push(format!(
                "The task record {} could not be written ({e}); task goals and states will not be kept across a restart.",
                store.path.display()
            ));
            store.failed = true;
        }
        (store, warnings)
    }

    fn compact(&mut self) -> std::io::Result<()> {
        let mut all: Vec<&TaskRecord> = self.records.values().collect();
        all.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.task.cmp(&b.task)));
        let body: Vec<u8> = all
            .into_iter()
            .filter_map(|r| serde_json::to_vec(r).ok())
            .flat_map(|mut line| {
                line.push(b'\n');
                line
            })
            .collect();
        let tmp = self.path.with_extension("jsonl.tmp");
        File::create(&tmp)
            .and_then(|mut f| f.write_all(&body).and_then(|()| f.sync_all()))
            .and_then(|()| fs::rename(&tmp, &self.path))
            .and_then(|()| OpenOptions::new().append(true).open(&self.path))
            .map(|file| self.file = Some(file))
    }

    /// Records a task's state. Returns a warning on the first failure.
    pub(crate) fn record(
        &mut self,
        task: &str,
        tab: TabId,
        goal: &str,
        state: TaskState,
        reason: Option<&str>,
        chat: Option<&galamay_protocol::wire::ChatLabel>,
    ) -> Option<String> {
        let at = now_ms();
        let started_at = self.records.get(task).map_or(at, |r| r.started_at);
        let chat = chat
            .cloned()
            .or_else(|| self.records.get(task).and_then(|r| r.chat.clone()));
        let r = TaskRecord {
            task: task.to_owned(),
            tab,
            goal: goal.to_owned(),
            state,
            reason: reason.map(str::to_owned),
            started_at,
            at,
            chat,
        };
        // A record of strings and numbers is always written out; an empty
        // line, were it ever not, is passed over when read.
        let mut line = serde_json::to_vec(&r).unwrap_or_default();
        self.records.insert(task.to_owned(), r);
        if self.records.len() > MAX_KEPT_TASKS * 2 {
            // Keep the file from growing without end during a long run.
            let mut all: Vec<(i64, String)> = self
                .records
                .values()
                .map(|r| (r.at, r.task.clone()))
                .collect();
            all.sort();
            let extra = all.len() - MAX_KEPT_TASKS;
            for (_, id) in all.into_iter().take(extra) {
                self.records.remove(&id);
            }
            if self.compact().is_err() {
                return self.fail();
            }
            return None;
        }
        line.push(b'\n');
        let ok = self
            .file
            .as_mut()
            .is_some_and(|f| f.write_all(&line).and_then(|()| f.flush()).is_ok());
        if ok { None } else { self.fail() }
    }

    fn fail(&mut self) -> Option<String> {
        if self.failed {
            return None;
        }
        self.failed = true;
        Some(format!(
            "The task record {} could not be written; task goals and states may not be kept across a restart.",
            self.path.display()
        ))
    }

    /// Records every open task as stopped, for an orderly stop, and flushes
    /// the file to disk.
    pub(crate) fn close_open(&mut self) {
        let open: Vec<TaskRecord> = self
            .records
            .values()
            .filter(|r| r.is_open())
            .cloned()
            .collect();
        for r in open {
            let _ = self.record(
                &r.task,
                r.tab,
                &r.goal,
                TaskState::Stopped,
                Some(CLOSED_REASON),
                None,
            );
        }
        if let Some(f) = self.file.as_mut() {
            let _ = f.sync_all();
        }
    }

    /// Every recorded task.
    pub(crate) fn all(&self) -> Vec<TaskRecord> {
        self.records.values().cloned().collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn states_survive_a_reopen_and_open_tasks_become_failed() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, w) = TaskStore::open(d.path());
        assert!(w.is_empty());
        assert!(
            s.record("t1", 1, "sort", TaskState::Running, None, None)
                .is_none()
        );
        s.record("t1", 1, "sort", TaskState::Done, None, None);
        s.record("t2", 2, "clean", TaskState::Running, None, None);
        s.record("t2", 2, "clean", TaskState::WaitingApproval, None, None);
        drop(s);
        let (s, w) = TaskStore::open(d.path());
        assert!(w.is_empty());
        let mut all = s.all();
        all.sort_by(|a, b| a.task.cmp(&b.task));
        assert_eq!(all.len(), 2);
        assert_eq!(
            (all[0].state, all[0].goal.as_str()),
            (TaskState::Done, "sort")
        );
        assert_eq!(all[1].state, TaskState::Failed);
        assert_eq!(all[1].reason.as_deref(), Some(CRASHED_REASON));
        // Compacted: one line per task.
        let text = fs::read_to_string(d.path().join(TASKS_FILE)).unwrap();
        assert_eq!(text.lines().count(), 2);
    }

    #[test]
    fn an_orderly_stop_records_open_tasks_as_stopped() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _) = TaskStore::open(d.path());
        s.record("t1", 1, "g", TaskState::Paused, Some("why"), None);
        s.close_open();
        drop(s);
        let (s, _) = TaskStore::open(d.path());
        let all = s.all();
        assert_eq!(all[0].state, TaskState::Stopped);
        assert_eq!(all[0].reason.as_deref(), Some(CLOSED_REASON));
    }

    #[test]
    fn damaged_lines_are_skipped_with_a_warning() {
        let d = tempfile::tempdir().unwrap();
        let good = serde_json::to_string(&TaskRecord {
            task: "t1".into(),
            tab: 3,
            goal: "g".into(),
            state: TaskState::Done,
            reason: None,
            started_at: 1,
            at: 2,
            chat: None,
        })
        .unwrap();
        fs::write(
            d.path().join(TASKS_FILE),
            format!("{{broken\n{good}\n[1,2]\n"),
        )
        .unwrap();
        let (s, w) = TaskStore::open(d.path());
        assert_eq!(w.len(), 1);
        assert_eq!(s.all().len(), 1);
    }

    #[test]
    fn the_record_keeps_the_most_recent_tasks() {
        let d = tempfile::tempdir().unwrap();
        let mut body = String::new();
        for i in 0..(MAX_KEPT_TASKS + 10) {
            let r = TaskRecord {
                task: format!("t{i}"),
                tab: 1,
                goal: String::new(),
                state: TaskState::Done,
                reason: None,
                started_at: i as i64,
                at: i as i64,
                chat: None,
            };
            body.push_str(&serde_json::to_string(&r).unwrap());
            body.push('\n');
        }
        fs::write(d.path().join(TASKS_FILE), body).unwrap();
        let (s, _) = TaskStore::open(d.path());
        let all = s.all();
        assert_eq!(all.len(), MAX_KEPT_TASKS);
        assert!(all.iter().all(|r| r.task != "t0"));
    }
}

#[cfg(test)]
mod rest_tests;

//! The SQLite journal: scopes, tasks, remembered approvals and journal rows.

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::NodeError;
use crate::text::now_secs;
use crate::types::{Access, StepStatus, TaskInfo};

const SCHEMA_VERSION: i64 = 1;

/// Everything needed to reverse one change (section 8). Paths are the real
/// locations the change used, as strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum OpRecord {
    /// Folders created, outermost first.
    Mkdir { path: String, created: Vec<String> },
    /// A new file, its SHA-256, and the temporary it is written through.
    WriteNew {
        path: String,
        hash: String,
        temp: String,
    },
    /// A replaced file: the old content's blob and time, the new SHA-256.
    Overwrite {
        path: String,
        old_blob: String,
        old_mtime_ns: Option<i64>,
        new_hash: String,
        temp: String,
    },
    /// A copied file; `hash` is set once the copy is verified.
    Copy {
        from: String,
        to: String,
        temp: String,
        hash: Option<String>,
    },
    /// A move; `fingerprint` of the moved entry as Galamay left it.
    Move {
        from: String,
        to: String,
        is_dir: bool,
        case_rename: bool,
        fingerprint: Option<String>,
    },
    /// A delete: the entry now lives at `trash`.
    Delete {
        path: String,
        trash: String,
        is_dir: bool,
        fingerprint: Option<String>,
    },
}

impl OpRecord {
    /// The paths involved, for history views.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            OpRecord::Mkdir { path, .. }
            | OpRecord::WriteNew { path, .. }
            | OpRecord::Overwrite { path, .. } => vec![path],
            OpRecord::Copy { from, to, .. } | OpRecord::Move { from, to, .. } => vec![from, to],
            OpRecord::Delete { path, .. } => vec![path],
        }
    }
}

/// How far an interrupted change got, committed before each step that cannot
/// be taken back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub(crate) enum Progress {
    /// A move by rename is about to happen (atomic: done or not).
    Rename,
    /// A copy to another volume is under way into `temp`.
    Copying { temp: String },
    /// The copy is complete and verified; the source is being removed.
    Copied,
    /// Undo moved the file aside to `aside`; `temp` is a restore in progress.
    Aside { aside: String, temp: Option<String> },
}

#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub id: i64,
    pub task: String,
    pub step: u32,
    pub call_id: String,
    pub tool: String,
    pub status: StepStatus,
    pub summary: String,
    pub record: OpRecord,
    pub progress: Option<Progress>,
    pub note: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TaskState {
    pub tainted: bool,
    pub remembered: Vec<String>,
}

pub(crate) struct Db {
    conn: Connection,
}

fn busy(e: &rusqlite::Error) -> bool {
    matches!(
        e.sqlite_error_code(),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

impl Db {
    /// Opens the journal with WAL and full sync, and takes an exclusive lock
    /// that lasts as long as the connection: a second copy of Galamay on the
    /// same data folder must not run recovery under a live one.
    pub fn open(path: &Path, shown: &str) -> Result<Db, NodeError> {
        let conn = Connection::open(path).map_err(|e| NodeError::DataDir {
            path: shown.to_string(),
            message: e.to_string(),
        })?;
        let in_use = |e: rusqlite::Error| {
            if busy(&e) {
                NodeError::InUse(shown.to_string())
            } else {
                NodeError::from(e)
            }
        };
        conn.busy_timeout(Duration::from_millis(0))
            .map_err(in_use)?;
        conn.pragma_update(None, "locking_mode", "EXCLUSIVE")
            .map_err(in_use)?;
        let mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))
            .map_err(in_use)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(NodeError::Database(format!(
                "the journal could not be switched to write-ahead logging (got {mode})"
            )));
        }
        conn.pragma_update(None, "synchronous", "FULL")
            .map_err(in_use)?;
        conn.execute_batch("BEGIN EXCLUSIVE; COMMIT;")
            .map_err(in_use)?;
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(in_use)?;
        if version > SCHEMA_VERSION {
            return Err(NodeError::Database(format!(
                "the journal was written by a newer Galamay (format {version}); update Galamay"
            )));
        }
        conn.execute_batch(
            "BEGIN;
            CREATE TABLE IF NOT EXISTS scopes(
                path TEXT PRIMARY KEY,
                access TEXT NOT NULL CHECK(access IN ('read','read_write')),
                added_at INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS tasks(
                id TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL,
                tainted INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS remembered(
                task TEXT NOT NULL,
                tool TEXT NOT NULL,
                PRIMARY KEY(task, tool));
            CREATE TABLE IF NOT EXISTS journal(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                task TEXT NOT NULL,
                step INTEGER NOT NULL,
                call_id TEXT NOT NULL,
                tool TEXT NOT NULL,
                status TEXT NOT NULL
                    CHECK(status IN ('pending','done','failed','undoing','undone')),
                summary TEXT NOT NULL,
                data TEXT NOT NULL,
                progress TEXT,
                note TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                UNIQUE(task, step));
            CREATE INDEX IF NOT EXISTS journal_status ON journal(status);
            PRAGMA user_version = 1;
            COMMIT;",
        )?;
        Ok(Db { conn })
    }

    pub fn scopes(&self) -> Result<Vec<(String, Access, i64)>, NodeError> {
        let mut st = self
            .conn
            .prepare("SELECT path, access, added_at FROM scopes ORDER BY path")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (p, a, t) = row?;
            let access = Access::from_db(&a)
                .ok_or_else(|| NodeError::Database(format!("unknown access `{a}`")))?;
            out.push((p, access, t));
        }
        Ok(out)
    }

    pub fn upsert_scope(&self, path: &str, access: Access) -> Result<i64, NodeError> {
        let now = now_secs();
        self.conn.execute(
            "INSERT INTO scopes(path, access, added_at) VALUES(?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET access = excluded.access",
            params![path, access.as_str(), now],
        )?;
        let t: i64 = self.conn.query_row(
            "SELECT added_at FROM scopes WHERE path = ?1",
            params![path],
            |r| r.get(0),
        )?;
        Ok(t)
    }

    pub fn delete_scope(&self, path: &str) -> Result<bool, NodeError> {
        Ok(self
            .conn
            .execute("DELETE FROM scopes WHERE path = ?1", params![path])?
            > 0)
    }

    pub fn task_state(&self, task: &str) -> Result<TaskState, NodeError> {
        let tainted: Option<i64> = self
            .conn
            .query_row(
                "SELECT tainted FROM tasks WHERE id = ?1",
                params![task],
                |r| r.get(0),
            )
            .optional()?;
        let mut st = self
            .conn
            .prepare("SELECT tool FROM remembered WHERE task = ?1 ORDER BY tool")?;
        let remembered = st
            .query_map(params![task], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(TaskState {
            tainted: tainted.unwrap_or(0) != 0,
            remembered,
        })
    }

    pub fn task_exists(&self, task: &str) -> Result<bool, NodeError> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM tasks WHERE id = ?1", params![task], |_| {
                Ok(())
            })
            .optional()?
            .is_some())
    }

    pub fn ensure_task(&self, task: &str) -> Result<(), NodeError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO tasks(id, created_at, tainted) VALUES(?1, ?2, 0)",
            params![task, now_secs()],
        )?;
        Ok(())
    }

    pub fn set_tainted(&self, task: &str) -> Result<(), NodeError> {
        self.ensure_task(task)?;
        self.conn
            .execute("UPDATE tasks SET tainted = 1 WHERE id = ?1", params![task])?;
        Ok(())
    }

    pub fn remember(&self, task: &str, tool: &str) -> Result<(), NodeError> {
        self.ensure_task(task)?;
        self.conn.execute(
            "INSERT OR IGNORE INTO remembered(task, tool) VALUES(?1, ?2)",
            params![task, tool],
        )?;
        Ok(())
    }

    /// Commits a `pending` row (durable on return) and returns its id and step.
    pub fn insert_pending(
        &mut self,
        task: &str,
        call_id: &str,
        tool: &str,
        summary: &str,
        record: &OpRecord,
        progress: Option<&Progress>,
    ) -> Result<(i64, u32), NodeError> {
        let data = serde_json::to_string(record)?;
        let prog = progress.map(serde_json::to_string).transpose()?;
        let now = now_secs();
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO tasks(id, created_at, tainted) VALUES(?1, ?2, 0)",
            params![task, now],
        )?;
        let step: i64 = tx.query_row(
            "SELECT COALESCE(MAX(step), 0) + 1 FROM journal WHERE task = ?1",
            params![task],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO journal(task, step, call_id, tool, status, summary, data, progress,
                                 note, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, NULL, ?8, ?8)",
            params![task, step, call_id, tool, summary, data, prog, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        let step = u32::try_from(step)
            .map_err(|_| NodeError::Database("too many steps in one task".into()))?;
        Ok((id, step))
    }

    /// Updates a row's status, record, progress and note in one commit.
    pub fn update(
        &self,
        id: i64,
        status: StepStatus,
        record: &OpRecord,
        progress: Option<&Progress>,
        note: Option<&str>,
    ) -> Result<(), NodeError> {
        let data = serde_json::to_string(record)?;
        let prog = progress.map(serde_json::to_string).transpose()?;
        let n = self.conn.execute(
            "UPDATE journal SET status = ?2, data = ?3, progress = ?4, note = ?5, updated_at = ?6
             WHERE id = ?1",
            params![id, status.as_str(), data, prog, note, now_secs()],
        )?;
        if n != 1 {
            return Err(NodeError::Database(format!("journal row {id} is missing")));
        }
        Ok(())
    }

    fn rows(&self, where_sql: &str, arg: &str) -> Result<Vec<Row>, NodeError> {
        let sql = format!(
            "SELECT id, task, step, call_id, tool, status, summary, data, progress, note,
                    created_at, updated_at
             FROM journal WHERE {where_sql} ORDER BY task, step"
        );
        let mut st = self.conn.prepare(&sql)?;
        let raw = st.query_map(params![arg], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in raw {
            let (id, task, step, call_id, tool, status, summary, data, prog, note, c, u) = row?;
            let status = StepStatus::from_db(&status)
                .ok_or_else(|| NodeError::Database(format!("unknown step status `{status}`")))?;
            let record: OpRecord = serde_json::from_str(&data)?;
            let progress = match prog {
                Some(p) => Some(serde_json::from_str::<Progress>(&p)?),
                None => None,
            };
            out.push(Row {
                id,
                task,
                step: u32::try_from(step).unwrap_or(u32::MAX),
                call_id,
                tool,
                status,
                summary,
                record,
                progress,
                note,
                created_at: c,
                updated_at: u,
            });
        }
        Ok(out)
    }

    pub fn rows_with_status(&self, status: StepStatus) -> Result<Vec<Row>, NodeError> {
        self.rows("status = ?1", status.as_str())
    }

    pub fn task_rows(&self, task: &str) -> Result<Vec<Row>, NodeError> {
        self.rows("task = ?1", task)
    }

    pub fn tasks(&self) -> Result<Vec<TaskInfo>, NodeError> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.created_at, t.tainted,
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id),
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id AND j.status = 'done'),
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id AND j.status = 'undone')
             FROM tasks t ORDER BY t.created_at DESC, t.id",
        )?;
        let raw = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::new();
        for (id, created_at, tainted, steps, done, undone) in raw {
            let remembered = self.task_state(&id)?.remembered;
            let n = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
            out.push(TaskInfo {
                id,
                created_at,
                tainted: tainted != 0,
                remembered,
                steps: n(steps),
                done: n(done),
                undone: n(undone),
            });
        }
        Ok(out)
    }
}

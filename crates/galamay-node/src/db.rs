//! The SQLite journal: scopes, tasks, remembered approvals and journal rows.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::NodeError;
use crate::sqlite::faulted;
use crate::text::now_secs;
use crate::types::{Access, AllowedBy, StepStatus, TaskInfo};

const SCHEMA_VERSION: i64 = 2;

/// Prefix of the stored identity of a grant whose folder was not found when
/// it was carried over from format 1. No folder has such an identity.
pub(crate) const UNRESOLVED: &str = "unresolved:";

/// One granted folder as stored.
#[derive(Debug, Clone)]
pub(crate) struct ScopeRow {
    pub key: i64,
    /// The folder's identity on disk; `None` for a row carried over from an
    /// older format whose folder could not be found (it matches nothing).
    pub ident: Option<String>,
    /// Where the folder was last seen, for display only.
    pub path: String,
    pub access: Access,
    pub added_at: i64,
    pub commands: bool,
}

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
        /// The step of the first row of a call that changes several files
        /// (`fs.patch`), as for [`OpRecord::Overwrite`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part_of: Option<u32>,
    },
    /// A replaced file: the old content's blob and time, the new SHA-256.
    Overwrite {
        path: String,
        old_blob: String,
        old_mtime_ns: Option<i64>,
        new_hash: String,
        temp: String,
        /// For the second and later files of one call that changes several
        /// (`fs.replace`, `fs.edit` with `files`): the step of its first
        /// file, so undoing that step undoes the whole call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part_of: Option<u32>,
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
        /// As for [`OpRecord::WriteNew`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part_of: Option<u32>,
    },
    /// A command (section 8): never undone. `pid` and `log` are set once it
    /// started; `end` once it ended or was left running.
    Run {
        program: String,
        args: Vec<String>,
        line: String,
        cwd: String,
        background: bool,
        #[serde(default)]
        pid: Option<u32>,
        #[serde(default)]
        log: Option<String>,
        /// Whether it would survive Galamay quitting (it was started while
        /// the user's setting kept processes running).
        #[serde(default)]
        detached: bool,
        #[serde(default)]
        end: Option<crate::types::RunEnd>,
        /// How risky the command was judged to be when it was planned:
        /// `safe`, `caution` or `dangerous`. Absent in a row written before
        /// commands were classed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<String>,
    },
    /// An extracted archive (`fs.unzip`): the new folder `path`, built in
    /// `temp` and renamed into place; `fingerprint` of the folder as built,
    /// set just before the rename.
    Extract {
        path: String,
        temp: String,
        fingerprint: Option<String>,
    },
    /// A `git.commit` (section 6, "Git"): never undone by Galamay.
    /// `commit` is the new commit's id, once it is made.
    GitCommit {
        repo: String,
        #[serde(default)]
        commit: Option<String>,
    },
    /// A `git.worktree_add` or `git.worktree_remove`: never undone by
    /// Galamay. `path` is the worktree's folder.
    GitWorktree {
        repo: String,
        path: String,
        branch: String,
    },
    /// A call to a connected server's tool (section 8): never undone.
    /// `arguments` is the JSON sent, cut to 4,000 characters; `end` says how
    /// it ended, once it did.
    External {
        server: String,
        tool: String,
        arguments: String,
        #[serde(default)]
        end: Option<String>,
    },
    /// Something Galamay recorded that changed nothing in the files, such
    /// as a message a control client sent into a chat: never undone.
    Note {
        /// What happened, in a sentence.
        text: String,
    },
}

impl OpRecord {
    /// The same record, with the fingerprint of the moved item if it has none.
    pub(crate) fn fingerprinted(mut self, read: impl FnOnce() -> Option<String>) -> Self {
        if let OpRecord::Move { fingerprint, .. } | OpRecord::Delete { fingerprint, .. } = &mut self
            && fingerprint.is_none()
        {
            *fingerprint = read();
        }
        self
    }

    /// The record as the journal keeps it. A worktree is kept as a note that
    /// carries it: 0.3.0 reads every row of a task at once and knows no
    /// worktrees, so it could undo nothing of a task that used one.
    fn stored(&self) -> serde_json::Result<String> {
        if let OpRecord::GitWorktree { path, branch, .. } = self {
            return Ok(serde_json::json!({
                "op": "note",
                "text": format!("A git worktree in {path}, branch {branch}."),
                "worktree": self,
            })
            .to_string());
        }
        serde_json::to_string(self)
    }

    /// Reads what [`OpRecord::stored`] wrote.
    fn read(data: &str) -> serde_json::Result<Self> {
        if data.contains(r#""worktree":{"#) {
            let mut v: serde_json::Value = serde_json::from_str(data)?;
            if v["op"] == "note" && v["worktree"].is_object() {
                return serde_json::from_value(v["worktree"].take());
            }
        }
        serde_json::from_str(data)
    }

    /// The step whose undo also undoes this one (see `Overwrite::part_of`).
    pub(crate) fn part_of(&self) -> Option<u32> {
        match self {
            OpRecord::Overwrite { part_of, .. }
            | OpRecord::WriteNew { part_of, .. }
            | OpRecord::Delete { part_of, .. } => *part_of,
            _ => None,
        }
    }

    /// The paths involved, for history views.
    pub fn paths(&self) -> Vec<&str> {
        match self {
            OpRecord::Mkdir { path, .. }
            | OpRecord::WriteNew { path, .. }
            | OpRecord::Overwrite { path, .. } => vec![path],
            OpRecord::Copy { from, to, .. } | OpRecord::Move { from, to, .. } => vec![from, to],
            OpRecord::Delete { path, .. } | OpRecord::Extract { path, .. } => vec![path],
            OpRecord::Run { cwd, .. } => vec![cwd],
            OpRecord::External { .. } | OpRecord::Note { .. } => Vec::new(),
            OpRecord::GitCommit { repo, .. } => vec![repo],
            OpRecord::GitWorktree { path, .. } => vec![path],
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
    Copying {
        temp: String,
        /// The move is being taken back: the source is whole again and the
        /// copy at the target is being removed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        back: bool,
    },
    /// The copy is complete and verified; the source is being removed. Only
    /// these two, by their identities, may still be compared and removed at a
    /// later start: another drive may be there by then under the same name.
    Copied {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        src: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dst: Option<String>,
    },
    /// Undo moved the file aside to `aside`; `temp` is a restore in progress.
    Aside {
        aside: String,
        temp: Option<String>,
        /// It was checked there, found unchanged and is being removed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        removing: bool,
    },
}

/// A journal row about to be written as `pending`.
pub(crate) struct NewRow<'a> {
    pub task: &'a str,
    pub call_id: &'a str,
    pub tool: &'a str,
    pub summary: &'a str,
    pub record: &'a OpRecord,
    pub progress: Option<&'a Progress>,
    /// Who let the change run.
    pub allowed_by: Option<&'a AllowedBy>,
    /// The chat it came from.
    pub chat: Option<&'a galamay_protocol::wire::ChatLabel>,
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
    pub allowed_by: Option<AllowedBy>,
    pub chat: Option<galamay_protocol::wire::ChatLabel>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TaskState {
    /// The task's id.
    pub task: String,
    pub tainted: bool,
    pub remembered: Vec<String>,
}

/// A command the journal never saw end.
pub(crate) struct OpenRunRow {
    pub task: String,
    pub step: u32,
    pub line: String,
    pub cwd: String,
    pub pid: Option<u32>,
    pub log: Option<String>,
    /// It was left running when Galamay quit.
    pub left_running: bool,
    pub detached: bool,
    pub created_at: i64,
}

pub(crate) struct Db {
    conn: Connection,
    /// The journal's file, by which a test names the journal to refuse.
    at: PathBuf,
}

/// The refusal a test asks for at a step of the journal. `fault` does
/// nothing in what is shipped.
fn asked(point: &'static str, journal: &Path) -> Result<(), NodeError> {
    crate::fault::at(point, journal).map_err(|e| NodeError::Database(e.to_string()))
}

/// A row's chat, record and progress as the journal keeps them.
fn encoded(
    chat: Option<&galamay_protocol::wire::ChatLabel>,
    record: &OpRecord,
    progress: Option<&Progress>,
) -> Result<(Option<String>, String, Option<String>), NodeError> {
    chat.map(serde_json::to_string)
        .transpose()
        .and_then(|chat| {
            record.stored().and_then(|data| {
                progress
                    .map(serde_json::to_string)
                    .transpose()
                    .map(|progress| (chat, data, progress))
            })
        })
        .map_err(NodeError::from)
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
        let mode: String = conn
            .busy_timeout(Duration::from_millis(0))
            .and_then(|()| conn.pragma_update(None, "locking_mode", "EXCLUSIVE"))
            .and_then(|()| conn.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0)))
            .map_err(in_use)?;
        if !mode.eq_ignore_ascii_case("wal") {
            return Err(NodeError::Database(format!(
                "the journal could not be switched to write-ahead logging (got {mode})"
            )));
        }
        let version: i64 = conn
            .pragma_update(None, "synchronous", "FULL")
            .and_then(|()| {
                faulted(
                    conn.execute_batch("BEGIN EXCLUSIVE; COMMIT;"),
                    "db.lock",
                    path,
                )
            })
            .and_then(|()| conn.pragma_query_value(None, "user_version", |r| r.get(0)))
            .map_err(in_use)?;
        if version > SCHEMA_VERSION {
            return Err(NodeError::Database(format!(
                "the journal was written by a newer Galamay (format {version}); update Galamay"
            )));
        }
        // Format 2 keys scopes by the folder's identity on disk (section 7
        // item 2). A format 1 `scopes` table is carried over with no identity;
        // the node resolves those rows once when it opens.
        conn.execute_batch(
            "BEGIN;
            CREATE TABLE IF NOT EXISTS grants(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ident TEXT UNIQUE,
                path TEXT NOT NULL,
                access TEXT NOT NULL CHECK(access IN ('read','read_write')),
                added_at INTEGER NOT NULL);
            COMMIT;",
        )?;
        // What the journal holds already, by a count of it.
        let count = |sql: &str| {
            faulted(
                conn.query_row(sql, [], |r| r.get::<_, i64>(0)),
                "db.look",
                path,
            )
        };
        // Commands per grant (section 7 item 15), added after format 2.
        let has_commands =
            count("SELECT COUNT(*) FROM pragma_table_info('grants') WHERE name = 'commands'")?;
        if has_commands == 0 {
            conn.execute_batch(
                "ALTER TABLE grants ADD COLUMN commands INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        let old_scopes =
            count("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'scopes'")?;
        if old_scopes > 0 {
            conn.execute_batch(
                "BEGIN;
                INSERT INTO grants(ident, path, access, added_at)
                    SELECT NULL, path, access, added_at FROM scopes;
                DROP TABLE scopes;
                COMMIT;",
            )?;
        }
        conn.execute_batch(
            "BEGIN;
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
            PRAGMA user_version = 2;
            COMMIT;",
        )?;
        // Who let each change run. A column added to format 2: rows from
        // before have none, and an older Galamay reading the journal
        // ignores it, so the format number stays.
        let has_allowed_by =
            count("SELECT COUNT(*) FROM pragma_table_info('journal') WHERE name = 'allowed_by'")?;
        if has_allowed_by == 0 {
            conn.execute_batch("ALTER TABLE journal ADD COLUMN allowed_by TEXT;")?;
        }
        // The chat each change came from, added the same way.
        let has_chat =
            count("SELECT COUNT(*) FROM pragma_table_info('journal') WHERE name = 'chat'")?;
        if has_chat == 0 {
            conn.execute_batch("ALTER TABLE journal ADD COLUMN chat TEXT;")?;
        }
        Ok(Db {
            conn,
            at: path.to_path_buf(),
        })
    }

    pub fn scopes(&self) -> Result<Vec<ScopeRow>, NodeError> {
        asked("db.scopes", &self.at)?;
        let mut st = self.conn.prepare(
            "SELECT id, ident, path, access, added_at, commands FROM grants ORDER BY id",
        )?;
        type Raw = (i64, Option<String>, String, String, i64, i64);
        let rows: Vec<Raw> = st
            .query_map([], |r| Raw::try_from(r))
            .and_then(Iterator::collect)?;
        let mut out = Vec::new();
        for (key, ident, path, a, added_at, commands) in rows {
            let access = Access::from_db(&a)
                .ok_or_else(|| NodeError::Database(format!("unknown access `{a}`")))?;
            out.push(ScopeRow {
                key,
                ident,
                path,
                access,
                added_at,
                commands: commands != 0 && access == Access::ReadWrite,
            });
        }
        Ok(out)
    }

    /// Switches commands on or off for one grant (section 7 item 15).
    pub fn set_scope_commands(&self, key: i64, on: bool) -> Result<(), NodeError> {
        self.conn.execute(
            "UPDATE grants SET commands = ?2 WHERE id = ?1",
            params![key, i64::from(on)],
        )?;
        Ok(())
    }

    /// Makes one grant read and write with commands on or off, in one
    /// statement.
    pub fn set_scope_write(&self, key: i64, commands: bool) -> Result<(), NodeError> {
        self.conn.execute(
            "UPDATE grants SET access = ?2, commands = ?3 WHERE id = ?1",
            params![key, Access::ReadWrite.as_str(), i64::from(commands)],
        )?;
        Ok(())
    }

    /// The commands that never ended, in any task.
    pub fn open_run_rows(&self) -> Result<Vec<OpenRunRow>, NodeError> {
        Ok(self
            .rows(
                "WHERE tool = ?1 AND status = 'done' ORDER BY task, step",
                &"proc.run",
            )?
            .into_iter()
            .filter_map(|r| match r.record {
                OpRecord::Run {
                    line,
                    cwd,
                    pid,
                    log,
                    detached,
                    end,
                    ..
                } if end.as_ref().is_none_or(|e| e.left_running) => Some(OpenRunRow {
                    task: r.task,
                    step: r.step,
                    line,
                    cwd,
                    pid,
                    log,
                    left_running: end.is_some(),
                    detached,
                    created_at: r.created_at,
                }),
                _ => None,
            })
            .collect())
    }

    /// Grants the folder with this identity. Granting it again (under any
    /// name) changes its access and refreshes its path. Never touches another
    /// grant. With `commands`, a new read and write grant, and a read only
    /// one raised to it, has commands on. Returns when the folder was first
    /// granted.
    pub fn grant_scope(
        &self,
        ident: &str,
        path: &str,
        access: Access,
        commands: bool,
    ) -> Result<i64, NodeError> {
        let now = now_secs();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO grants(ident, path, access, added_at, commands)
             VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(ident) DO UPDATE SET access = excluded.access, path = excluded.path,
                 commands = CASE WHEN excluded.access = 'read' THEN 0
                     WHEN grants.access = 'read' THEN excluded.commands
                     ELSE grants.commands END",
            params![
                ident,
                path,
                access.as_str(),
                now,
                commands && access == Access::ReadWrite
            ],
        )?;
        let t: i64 = tx.query_row(
            "SELECT added_at FROM grants WHERE ident = ?1",
            params![ident],
            |r| r.get(0),
        )?;
        tx.commit()?;
        Ok(t)
    }

    /// Records the identity of a row carried over from format 1. If another
    /// row already has it (the same folder granted twice under two names),
    /// the two become one grant with the stricter of their two accesses, so
    /// no restriction is lost.
    pub fn set_scope_ident(&self, key: i64, ident: &str) -> Result<(), NodeError> {
        let taken: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM grants WHERE ident = ?1",
                params![ident],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(other) = taken.filter(|k| *k != key) {
            let tx = self.conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE grants SET access = 'read' WHERE id = ?1
                 AND (SELECT access FROM grants WHERE id = ?2) = 'read'",
                params![other, key],
            )?;
            tx.execute("DELETE FROM grants WHERE id = ?1", params![key])?;
            tx.commit()?;
        } else {
            self.conn.execute(
                "UPDATE grants SET ident = ?1 WHERE id = ?2",
                params![ident, key],
            )?;
        }
        Ok(())
    }

    /// A row carried over from format 1 whose folder was not found when it
    /// was resolved, its one chance: it stays stored and matches nothing.
    pub fn set_scope_unresolved(&self, key: i64) -> Result<(), NodeError> {
        self.conn.execute(
            "UPDATE grants SET ident = ?1 WHERE id = ?2",
            params![format!("{UNRESOLVED}{key}"), key],
        )?;
        Ok(())
    }

    /// The folder with this identity was seen under a new name.
    pub fn set_scope_path(&self, key: i64, path: &str) -> Result<(), NodeError> {
        self.conn.execute(
            "UPDATE grants SET path = ?1 WHERE id = ?2",
            params![path, key],
        )?;
        Ok(())
    }

    pub fn delete_scope(&self, key: i64) -> Result<bool, NodeError> {
        Ok(self
            .conn
            .execute("DELETE FROM grants WHERE id = ?1", params![key])?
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
            .query_map(params![task], |r| r.get::<_, String>(0))
            .and_then(Iterator::collect)?;
        Ok(TaskState {
            task: task.to_string(),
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
    pub fn insert_pending(&mut self, row: NewRow<'_>) -> Result<(i64, u32), NodeError> {
        let NewRow {
            task,
            call_id,
            tool,
            summary,
            record,
            progress,
            allowed_by,
            chat,
        } = row;
        let by = allowed_by.map(AllowedBy::to_db);
        let now = now_secs();
        asked("db.insert", &self.at)?;
        let ((chat, data, prog), tx) =
            encoded(chat, record, progress).and_then(|row| Ok((row, self.conn.transaction()?)))?;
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
                                 note, created_at, updated_at, allowed_by, chat)
             VALUES(?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7, NULL, ?8, ?8, ?9, ?10)",
            params![
                task, step, call_id, tool, summary, data, prog, now, by, chat
            ],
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
        asked("db.update", &self.at)?;
        let n = encoded(None, record, progress).and_then(|(_, data, prog)| {
            Ok(self.conn.execute(
                "UPDATE journal SET status = ?2, data = ?3, progress = ?4, note = ?5, updated_at = ?6
                 WHERE id = ?1",
                params![id, status.as_str(), data, prog, note, now_secs()],
            )?)
        })?;
        if n != 1 {
            return Err(NodeError::Database(format!("journal row {id} is missing")));
        }
        Ok(())
    }

    /// The rows `rest` picks and orders, with `arg` for its `?1`.
    fn rows(&self, rest: &str, arg: &dyn rusqlite::ToSql) -> Result<Vec<Row>, NodeError> {
        let sql = format!(
            "SELECT id, task, step, call_id, tool, status, summary, data, progress, note,
                    created_at, updated_at, allowed_by, chat
             FROM journal {rest}"
        );
        let mut st = self.conn.prepare(&sql)?;
        type Raw = (
            i64,
            String,
            i64,
            String,
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            i64,
            i64,
            Option<String>,
            Option<String>,
        );
        let raw: Vec<Raw> = st
            .query_map(params![arg], |r| Raw::try_from(r))
            .and_then(Iterator::collect)?;
        let mut out = Vec::new();
        for (id, task, step, call_id, tool, status, summary, data, prog, note, c, u, by, chat) in
            raw
        {
            let status = StepStatus::from_db(&status)
                .ok_or_else(|| NodeError::Database(format!("unknown step status `{status}`")))?;
            let record = OpRecord::read(&data)?;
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
                allowed_by: by.as_deref().and_then(AllowedBy::from_db),
                chat: chat.as_deref().and_then(|c| serde_json::from_str(c).ok()),
                created_at: c,
                updated_at: u,
            });
        }
        Ok(out)
    }

    pub fn rows_with_status(&self, status: StepStatus) -> Result<Vec<Row>, NodeError> {
        self.rows("WHERE status = ?1 ORDER BY task, step", &status.as_str())
    }

    pub fn task_rows(&self, task: &str) -> Result<Vec<Row>, NodeError> {
        self.rows("WHERE task = ?1 ORDER BY task, step", &task)
    }

    /// The newest rows of all tasks, the newest first.
    pub fn newest_rows(&self, most: u32) -> Result<Vec<Row>, NodeError> {
        self.rows("ORDER BY id DESC LIMIT ?1", &most)
    }

    pub fn tasks(&self) -> Result<Vec<TaskInfo>, NodeError> {
        let mut st = self.conn.prepare(
            "SELECT t.id, t.created_at, t.tainted,
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id),
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id AND j.status = 'done'),
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id AND j.status = 'undone'),
                    (SELECT COUNT(*) FROM journal j WHERE j.task = t.id AND j.status = 'done'
                        AND CASE WHEN json_valid(j.data) THEN json_extract(j.data, '$.op') END
                            NOT IN ('run', 'external', 'note', 'git_commit', 'git_worktree'))
             FROM tasks t ORDER BY t.created_at DESC, t.id",
        )?;
        type Raw = (String, i64, i64, i64, i64, i64, i64);
        let raw: Vec<Raw> = st
            .query_map([], |r| Raw::try_from(r))
            .and_then(Iterator::collect)?;
        let mut out = Vec::new();
        for (id, created_at, tainted, steps, done, undone, undoable) in raw {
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
                undoable: n(undoable),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A journal written before `allowed_by` existed opens, gains the
    /// column, and its rows read with no `allowed_by`.
    /// 0.3.0 knows no worktrees and refuses a whole task whose rows it cannot
    /// read, so the row must be one of the kinds it knows.
    #[test]
    fn a_worktree_is_kept_as_a_note_and_read_back() {
        let rec = OpRecord::GitWorktree {
            repo: "C:/r".into(),
            path: "C:/r/.galamay/worktrees/x".into(),
            branch: "galamay/x".into(),
        };
        let data = rec.stored().unwrap();
        let v: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(v["op"], "note");
        assert!(v["text"].as_str().unwrap().contains("galamay/x"), "{data}");
        assert_eq!(OpRecord::read(&data).unwrap(), rec);
        // As this branch wrote it before, and a note that only talks of one.
        let plain = serde_json::to_string(&rec).unwrap();
        assert_eq!(OpRecord::read(&plain).unwrap(), rec);
        let note = OpRecord::Note {
            text: r#""worktree":{}"#.into(),
        };
        assert_eq!(OpRecord::read(&note.stored().unwrap()).unwrap(), note);
    }

    #[test]
    fn a_journal_from_before_allowed_by_still_reads() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("journal.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE journal(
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
                PRAGMA user_version = 2;",
            )
            .unwrap();
            let rec = serde_json::to_string(&OpRecord::Mkdir {
                path: "C:/x/A".into(),
                created: vec!["C:/x/A".into()],
            })
            .unwrap();
            c.execute(
                "INSERT INTO journal(task, step, call_id, tool, status, summary, data,
                                     created_at, updated_at)
                 VALUES('t', 1, 'c1', 'fs.mkdir', 'done', 'Create folder A', ?1, 1, 1)",
                params![rec],
            )
            .unwrap();
        }
        let mut db = Db::open(&path, "the journal").unwrap();
        let rows = db.task_rows("t").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].allowed_by, None);
        assert_eq!(rows[0].chat, None);
        let rec = OpRecord::Mkdir {
            path: "C:/x/B".into(),
            created: vec!["C:/x/B".into()],
        };
        let by = AllowedBy::Mode {
            mode: "accept_edits".into(),
        };
        db.insert_pending(NewRow {
            task: "t",
            call_id: "c2",
            tool: "fs.mkdir",
            summary: "Create folder B",
            record: &rec,
            progress: None,
            allowed_by: Some(&by),
            chat: Some(&galamay_protocol::wire::ChatLabel {
                chat: "k1".into(),
                site: Some("chatgpt".into()),
                site_name: Some("ChatGPT".into()),
                title: Some("Photos".into()),
                model: None,
            }),
        })
        .unwrap();
        drop(db);
        // Opening again adds nothing twice.
        let db = Db::open(&path, "the journal").unwrap();
        let rows = db.task_rows("t").unwrap();
        assert_eq!(
            rows[1].allowed_by,
            Some(AllowedBy::Mode {
                mode: "accept_edits".into()
            })
        );
        let chat = rows[1].chat.as_ref().unwrap();
        assert_eq!(chat.site_name.as_deref(), Some("ChatGPT"));
        assert_eq!(chat.title.as_deref(), Some("Photos"));
    }

    #[test]
    fn who_allowed_reads_back_and_unknown_text_reads_as_none() {
        for by in [
            AllowedBy::User,
            AllowedBy::UserForTask,
            AllowedBy::Remembered,
            AllowedBy::Mode {
                mode: "auto".into(),
            },
        ] {
            assert_eq!(AllowedBy::from_db(&by.to_db()), Some(by));
        }
        assert_eq!(AllowedBy::from_db("someone new"), None);
    }

    #[test]
    fn an_object_that_only_looks_like_a_worktree_note_is_read_as_what_it_is() {
        let data = r#"{"op":"mkdir","path":"p","created":[],"x":{"worktree":{}}}"#;
        assert!(matches!(
            OpRecord::read(data).unwrap(),
            OpRecord::Mkdir { .. }
        ));
    }

    #[test]
    fn only_commands_that_never_ended_are_open() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open(&d.path().join("j.db"), "j").unwrap();
        let ended = |left_running: bool| crate::types::RunEnd {
            state: "s".into(),
            exit_code: None,
            ran_ms: 1,
            stopped_by: None,
            left_running,
        };
        let mut open = Vec::new();
        for end in [None, Some(ended(true)), Some(ended(false))] {
            let record = OpRecord::Run {
                program: "p".into(),
                args: Vec::new(),
                line: "p".into(),
                cwd: "c".into(),
                background: true,
                pid: None,
                log: None,
                detached: false,
                end: end.clone(),
                class: None,
            };
            let (id, _) = db
                .insert_pending(NewRow {
                    task: "t",
                    call_id: "c",
                    tool: "proc.run",
                    summary: "s",
                    record: &record,
                    progress: None,
                    allowed_by: None,
                    chat: None,
                })
                .unwrap();
            db.update(id, StepStatus::Done, &record, None, None)
                .unwrap();
            if end.is_none_or(|e| e.left_running) {
                open.push(db.task_rows("t").unwrap().last().unwrap().step);
            }
        }
        let got: Vec<u32> = db.open_run_rows().unwrap().iter().map(|r| r.step).collect();
        assert_eq!(got, open);
        // A row that is gone cannot be updated as if it were there.
        let note = OpRecord::Note { text: "n".into() };
        let why = db
            .update(999, StepStatus::Done, &note, None, None)
            .unwrap_err();
        assert!(why.to_string().contains("999"), "{why}");
    }

    #[test]
    fn a_task_counts_only_the_finished_changes_that_can_be_undone() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open(&d.path().join("j.db"), "j").unwrap();
        db.ensure_task("t").unwrap();
        let mkdir = OpRecord::Mkdir {
            path: "C:/x/A".into(),
            created: Vec::new(),
        };
        let run = OpRecord::Run {
            program: "p".into(),
            args: Vec::new(),
            line: "p".into(),
            cwd: "c".into(),
            background: false,
            pid: None,
            log: None,
            detached: false,
            end: None,
            class: None,
        };
        let external = OpRecord::External {
            server: "s".into(),
            tool: "t".into(),
            arguments: "{}".into(),
            end: None,
        };
        let note = OpRecord::Note { text: "n".into() };
        let commit = OpRecord::GitCommit {
            repo: "C:/r".into(),
            commit: None,
        };
        let worktree = OpRecord::GitWorktree {
            repo: "C:/r".into(),
            path: "C:/r/w".into(),
            branch: "b".into(),
        };
        let mut add = |record: &OpRecord, status: StepStatus| {
            let (id, _) = db.insert_pending(note_row(record)).unwrap();
            db.update(id, status, record, None, None).unwrap();
            id
        };
        for record in [&mkdir, &run, &external, &note, &commit, &worktree] {
            add(record, StepStatus::Done);
        }
        add(&mkdir, StepStatus::Failed);
        add(&mkdir, StepStatus::Undone);
        // A worktree as this branch first wrote it, and data nobody can read.
        let plain = add(&mkdir, StepStatus::Done);
        let damaged = add(&mkdir, StepStatus::Done);
        for (id, data) in [
            (plain, serde_json::to_string(&worktree).unwrap()),
            (damaged, "not json".to_owned()),
        ] {
            db.conn
                .execute(
                    "UPDATE journal SET data = ?1 WHERE id = ?2",
                    params![data, id],
                )
                .unwrap();
        }
        let task = db.tasks().unwrap().remove(0);
        assert_eq!((task.done, task.undoable), (8, 1));
    }

    #[test]
    fn a_grant_given_its_own_identity_again_stays() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(&d.path().join("j.db"), "j").unwrap();
        db.grant_scope("a", "C:/a", Access::Read, false).unwrap();
        let key = db.scopes().unwrap()[0].key;
        db.set_scope_ident(key, "a").unwrap();
        assert_eq!(db.scopes().unwrap().len(), 1);
        db.set_scope_ident(key, "b").unwrap();
        assert_eq!(db.scopes().unwrap()[0].ident.as_deref(), Some("b"));
    }

    /// A journal with one grant, one task with a remembered tool and one row.
    fn filled(d: &tempfile::TempDir) -> Db {
        let mut db = Db::open(&d.path().join("j.db"), "j").unwrap();
        db.grant_scope("a", "C:/a", Access::Read, false).unwrap();
        db.remember("t", "fs.write").unwrap();
        let record = OpRecord::Note { text: "n".into() };
        db.insert_pending(note_row(&record)).unwrap();
        // So that a damaged value can be put in any column.
        db.conn
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        db
    }

    fn note_row(record: &OpRecord) -> NewRow<'_> {
        NewRow {
            task: "t",
            call_id: "c",
            tool: "note",
            summary: "s",
            record,
            progress: None,
            allowed_by: None,
            chat: None,
        }
    }

    /// Runs `read` on a journal that `sql` has damaged: it is an error.
    #[track_caller]
    fn unreadable<T>(sql: &str, read: impl FnOnce(&mut Db) -> Result<T, NodeError>) {
        let d = tempfile::tempdir().unwrap();
        let mut db = filled(&d);
        db.conn.execute_batch(sql).unwrap();
        assert!(read(&mut db).is_err(), "{sql}");
    }

    #[test]
    fn a_value_of_the_wrong_kind_is_an_error_and_not_a_guess() {
        for set in [
            "task = X'00'",
            "step = 'x'",
            "call_id = X'00'",
            "tool = X'00'",
            "status = X'00'",
            "status = 'half'",
            "summary = X'00'",
            "data = X'00'",
            "data = '{}'",
            "progress = X'00'",
            "progress = '{}'",
            "note = X'00'",
            "created_at = 'x'",
            "updated_at = 'x'",
            "allowed_by = X'00'",
            "chat = X'00'",
        ] {
            unreadable(&format!("UPDATE journal SET {set}"), |db| db.newest_rows(9));
        }
        for set in [
            "ident = X'00'",
            "path = X'00'",
            "access = X'00'",
            "access = 'all'",
            "added_at = 'x'",
            "commands = 'x'",
        ] {
            unreadable(&format!("UPDATE grants SET {set}"), |db| db.scopes());
        }
        for set in ["id = X'00'", "created_at = 'x'", "tainted = 'x'"] {
            unreadable(&format!("UPDATE tasks SET {set}"), |db| db.tasks());
        }
        unreadable("UPDATE tasks SET tainted = 'x'", |db| db.task_state("t"));
        unreadable("UPDATE remembered SET tool = X'00'", |db| {
            db.task_state("t")
        });
        unreadable("UPDATE remembered SET tool = X'00'", |db| db.tasks());
        unreadable("UPDATE journal SET step = 5000000000", |db| {
            db.insert_pending(note_row(&OpRecord::Note { text: "n".into() }))
        });
        // The next step number does not fit any more.
        unreadable("UPDATE journal SET step = 9223372036854775807", |db| {
            db.insert_pending(note_row(&OpRecord::Note { text: "n".into() }))
        });
    }

    #[test]
    fn a_table_that_is_gone_is_an_error() {
        unreadable("DROP TABLE grants", |db| db.scopes());
        unreadable("DROP TABLE grants", |db| db.set_scope_ident(1, "b"));
        unreadable("DROP TABLE remembered", |db| db.task_state("t"));
        unreadable("DROP TABLE tasks", |db| db.task_state("t"));
        unreadable("DROP TABLE tasks", |db| db.task_exists("t"));
        unreadable("DROP TABLE tasks", |db| db.tasks());
        unreadable("DROP TABLE journal", |db| db.tasks());
        unreadable("DROP TABLE journal", |db| db.open_run_rows());
        unreadable("DROP TABLE journal", |db| {
            db.insert_pending(note_row(&OpRecord::Note { text: "n".into() }))
        });
    }

    #[test]
    fn a_change_the_journal_cannot_keep_is_an_error() {
        let note = OpRecord::Note { text: "n".into() };
        let refuse = |event: &str, table: &str| {
            format!(
                "CREATE TRIGGER refuse BEFORE {event} ON {table}
                 BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
            )
        };
        let grants = |event| refuse(event, "grants");
        unreadable(&grants("INSERT"), |db| {
            db.grant_scope("b", "C:/b", Access::Read, false)
        });
        unreadable(&grants("UPDATE"), |db| db.set_scope_commands(1, true));
        unreadable(&grants("UPDATE"), |db| db.set_scope_write(1, false));
        unreadable(&grants("UPDATE"), |db| db.set_scope_ident(1, "b"));
        unreadable(&grants("UPDATE"), |db| db.set_scope_unresolved(1));
        unreadable(&grants("UPDATE"), |db| db.set_scope_path(1, "C:/c"));
        unreadable(&grants("DELETE"), |db| db.delete_scope(1));
        // The time a grant was first made cannot be read back.
        unreadable(
            "CREATE TRIGGER damage AFTER INSERT ON grants
             BEGIN UPDATE grants SET added_at = 'x'; END;",
            |db| db.grant_scope("b", "C:/b", Access::Read, false),
        );
        // Two rows of one folder become one: both steps of that can fail.
        let twice = "INSERT INTO grants(ident, path, access, added_at)
                     VALUES(NULL, 'C:/old', 'read', 1);";
        for event in ["UPDATE", "DELETE"] {
            unreadable(&format!("{twice}{}", grants(event)), |db| {
                db.set_scope_ident(2, "a")
            });
        }
        unreadable(&refuse("INSERT", "tasks"), |db| db.ensure_task("u"));
        unreadable(&refuse("INSERT", "tasks"), |db| db.set_tainted("u"));
        unreadable(&refuse("UPDATE", "tasks"), |db| db.set_tainted("t"));
        unreadable(&refuse("INSERT", "tasks"), |db| db.remember("u", "x"));
        unreadable(&refuse("INSERT", "remembered"), |db| db.remember("t", "x"));
        unreadable(&refuse("INSERT", "tasks"), |db| {
            db.insert_pending(NewRow {
                task: "u",
                ..note_row(&note)
            })
        });
        unreadable(&refuse("INSERT", "journal"), |db| {
            db.insert_pending(note_row(&note))
        });
        unreadable(&refuse("UPDATE", "journal"), |db| {
            db.update(1, StepStatus::Done, &note, None, None)
        });
    }

    #[test]
    fn a_journal_that_cannot_be_brought_up_to_date_is_not_opened() {
        let wide = |named: &[&str]| {
            // SQLite takes no more columns than this, so none can be added.
            let mut columns: Vec<String> = named.iter().map(|c| (*c).to_string()).collect();
            columns.extend((columns.len()..2000).map(|i| format!("c{i}")));
            format!("CREATE TABLE journal({});", columns.join(","))
        };
        for made in [
            // An index or a view where a table belongs.
            "CREATE TABLE x(a); CREATE INDEX grants ON x(a);".to_string(),
            "CREATE VIEW grants AS SELECT 1 AS id;".to_string(),
            "CREATE TABLE x(a); CREATE INDEX tasks ON x(a);".to_string(),
            "CREATE VIEW journal AS SELECT 1 AS status;".to_string(),
            // An older list of grants that lacks what is carried over.
            "CREATE TABLE scopes(path TEXT);".to_string(),
            wide(&["status"]),
            wide(&["status", "allowed_by"]),
            wide(&["id"]).replace("TABLE journal", "TABLE grants"),
        ] {
            let d = tempfile::tempdir().unwrap();
            let path = d.path().join("j.db");
            Connection::open(&path)
                .unwrap()
                .execute_batch(&made)
                .unwrap();
            assert!(Db::open(&path, "j").is_err(), "{made:.60}");
        }
        // A folder where the file belongs, a file that is no database and a
        // database that cannot take a write-ahead log.
        let d = tempfile::tempdir().unwrap();
        assert!(Db::open(d.path(), "j").is_err());
        let path = d.path().join("j.db");
        std::fs::write(&path, "not a database. ".repeat(100)).unwrap();
        assert!(matches!(Db::open(&path, "j"), Err(NodeError::Database(_))));
        let Err(e) = Db::open(Path::new(":memory:"), "j") else {
            panic!("a journal in memory was taken");
        };
        assert!(e.to_string().contains("write-ahead"), "{e}");
    }

    #[test]
    fn a_journal_another_program_writes_to_is_in_use() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("j.db");
        let other = Connection::open(&path).unwrap();
        other
            .execute_batch("CREATE TABLE x(a); BEGIN EXCLUSIVE;")
            .unwrap();
        assert!(matches!(Db::open(&path, "j"), Err(NodeError::InUse(_))));
    }
}

/// What the journal does when SQLite refuses a step: an error, and nothing
/// of the change is kept.
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod refusal_tests {
    use super::*;
    use std::io::ErrorKind::StorageFull;

    fn note(record: &OpRecord) -> NewRow<'_> {
        NewRow {
            task: "t",
            call_id: "c",
            tool: "note",
            summary: "s",
            record,
            progress: None,
            allowed_by: None,
            chat: None,
        }
    }

    #[test]
    fn a_journal_that_cannot_be_locked_or_looked_into_is_not_opened() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("j.db");
        {
            let _no = crate::fault::arm("db.lock", d.path(), 0, StorageFull);
            let e = Db::open(&path, "j").map(|_| ()).unwrap_err();
            assert!(e.to_string().contains("db.lock failed"), "{e}");
        }
        // Each of the four looks at what the journal holds already.
        for passes in 0..4 {
            let at = crate::fault::arm("db.look", d.path(), passes, StorageFull);
            let e = Db::open(&path, "j").map(|_| ()).unwrap_err();
            assert!(e.to_string().contains("db.look failed"), "{passes}: {e}");
            assert_eq!(at.fired(), 1, "{passes}");
        }
        Db::open(&path, "j").unwrap();
    }

    #[test]
    fn a_change_that_cannot_be_begun_or_committed_is_not_kept() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open(&d.path().join("j.db"), "j").unwrap();
        db.grant_scope("a", "C:/a", Access::Read, false).unwrap();
        db.grant_scope("b", "C:/b", Access::ReadWrite, false)
            .unwrap();
        let keys: Vec<i64> = db.scopes().unwrap().iter().map(|s| s.key).collect();
        let record = OpRecord::Note { text: "n".into() };
        // A commit SQLite refuses: what was done in it is rolled back.
        db.conn.commit_hook(Some(|| true)).unwrap();
        assert!(db.grant_scope("c", "C:/c", Access::Read, false).is_err());
        assert!(db.set_scope_ident(keys[1], "a").is_err());
        assert!(db.insert_pending(note(&record)).is_err());
        db.conn.commit_hook(None::<fn() -> bool>).unwrap();
        assert_eq!(db.scopes().unwrap().len(), 2);
        assert!(db.task_rows("t").unwrap().is_empty());
        // A change that cannot even be begun.
        db.conn.execute_batch("BEGIN").unwrap();
        assert!(db.grant_scope("c", "C:/c", Access::Read, false).is_err());
        assert!(db.set_scope_ident(keys[1], "a").is_err());
        assert!(db.insert_pending(note(&record)).is_err());
        db.conn.execute_batch("ROLLBACK").unwrap();
        assert_eq!(db.scopes().unwrap().len(), 2);
        assert!(db.tasks().unwrap().is_empty());
    }

    #[test]
    fn a_record_that_has_no_path_to_note_is_left_as_it_is() {
        let note = OpRecord::Note { text: "n".into() };
        let same = note.clone().fingerprinted(|| panic!("nothing is read"));
        assert_eq!(same, note);
        let kept = OpRecord::Delete {
            path: "p".into(),
            trash: "t".into(),
            is_dir: false,
            fingerprint: Some("f".into()),
            part_of: None,
        };
        assert_eq!(
            kept.clone().fingerprinted(|| panic!("it has one already")),
            kept
        );
    }

    #[test]
    fn grants_that_cannot_be_read_and_a_step_that_cannot_be_written_are_errors() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open(&d.path().join("j.db"), "j").unwrap();
        let record = OpRecord::Note { text: "n".into() };
        for (point, words) in [
            ("db.scopes", "db.scopes failed"),
            ("db.insert", "db.insert failed"),
        ] {
            let _no = crate::fault::arm(point, d.path(), 0, StorageFull);
            let why = match point {
                "db.scopes" => db.scopes().map(|_| ()).unwrap_err(),
                _ => db.insert_pending(note(&record)).map(|_| ()).unwrap_err(),
            };
            assert!(why.to_string().contains(words), "{why}");
        }
        assert!(db.task_rows("t").unwrap().is_empty());
    }
}

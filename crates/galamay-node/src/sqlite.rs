//! `sqlite.query` and `sqlite.schema` (section 6, "Extra tools"): read-only
//! access to a SQLite database file inside a granted folder.
//!
//! The file is opened strictly read-only, and every layer below must hold on
//! its own:
//!
//! - the open flags are read-only, with no URI handling and no create, so a
//!   name that looks like a URI is only a file name;
//! - `PRAGMA query_only` is on;
//! - an authorizer allows `SELECT`, reads, recursion and the read-only
//!   pragmas, and denies everything else: `ATTACH`, writes, DDL,
//!   transactions, `load_extension` and the functions that touch files;
//! - the number of attached databases is limited to zero, the size of a
//!   string or blob to 16 MiB, the length of a statement and the depth of an
//!   expression to small numbers;
//! - the schema is not trusted (a view cannot call an unsafe function) and
//!   the connection is defensive;
//! - a progress handler stops a query that runs longer than the time limit.
//!
//! A database in WAL mode would make SQLite create `-shm` and `-wal` files
//! next to it, even for a reader. So it is copied (with its `-wal` file, if
//! there is one) into a private temporary folder in Galamay's data folder,
//! and the copy is queried; the original and its folder are never written.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::limits::Limit;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};

use crate::find::{fill_page, join_page, page_room};
use crate::paths::display;
use crate::text::{bytes, cut_shown_end, io_text, shown_str, thousands};

/// How long one query may run.
pub(crate) const QUERY_TIME: Duration = Duration::from_secs(5);
/// Largest database (with its `-wal` file) that is copied, in bytes.
pub(crate) const COPY_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Largest string or blob SQLite handles for a query, in bytes.
const LENGTH_LIMIT: i32 = 16 * 1024 * 1024;
/// Longest cell shown, in characters.
const CELL_CHARS: usize = 200;
/// The folder, in the data folder, that holds the copies of WAL databases.
const SNAPSHOT_FOLDER: &str = "sqlite-snapshots";
/// A copy left by a run that died is removed after this long.
const SNAPSHOT_MAX_AGE: Duration = Duration::from_secs(3_600);
/// The header every SQLite file starts with.
const HEADER: &[u8; 16] = b"SQLite format 3\0";

/// What a query is allowed.
#[derive(Debug, Clone, Copy)]
pub(crate) struct QueryLimits {
    /// How long it may run.
    pub time: Duration,
}

impl Default for QueryLimits {
    fn default() -> Self {
        Self { time: QUERY_TIME }
    }
}

/// Pragmas that only read, whatever argument they are given.
const READ_PRAGMAS: &[&str] = &[
    "table_info",
    "table_xinfo",
    "table_list",
    "index_list",
    "index_info",
    "index_xinfo",
    "foreign_key_list",
    "foreign_key_check",
    "database_list",
    "collation_list",
    "function_list",
    "module_list",
    "pragma_list",
    "compile_options",
    "integrity_check",
    "quick_check",
    "data_version",
    "freelist_count",
    "page_count",
];

/// Pragmas that read when given no value and change something when given
/// one.
const READ_ONLY_WITHOUT_VALUE: &[&str] = &[
    "user_version",
    "application_id",
    "schema_version",
    "page_size",
    "encoding",
    "journal_mode",
    "max_page_count",
    "auto_vacuum",
    "cache_size",
    "foreign_keys",
    "synchronous",
    "query_only",
];

/// Functions that reach outside the database.
const DENIED_FUNCTIONS: &[&str] = &[
    "load_extension",
    "fts3_tokenizer",
    "readfile",
    "writefile",
    "edit",
];

/// Why the authorizer refused something, if it did.
type Denied = Arc<Mutex<Option<String>>>;

fn authorize(ctx: &AuthContext<'_>, denied: &Denied) -> Authorization {
    let refuse = |what: String| {
        let mut d = denied
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if d.is_none() {
            *d = Some(what);
        }
        Authorization::Deny
    };
    match ctx.action {
        AuthAction::Select | AuthAction::Read { .. } | AuthAction::Recursive => {
            Authorization::Allow
        }
        AuthAction::Function { function_name } => {
            let name = function_name.to_ascii_lowercase();
            if DENIED_FUNCTIONS.contains(&name.as_str()) {
                refuse(format!("the function {function_name}"))
            } else {
                Authorization::Allow
            }
        }
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } => {
            let name = pragma_name.to_ascii_lowercase();
            if READ_PRAGMAS.contains(&name.as_str())
                || (pragma_value.is_none() && READ_ONLY_WITHOUT_VALUE.contains(&name.as_str()))
            {
                Authorization::Allow
            } else {
                refuse(format!("PRAGMA {pragma_name}"))
            }
        }
        AuthAction::Attach { .. } => refuse("ATTACH".into()),
        AuthAction::Detach { .. } => refuse("DETACH".into()),
        AuthAction::Insert { .. } => refuse("INSERT".into()),
        AuthAction::Update { .. } => refuse("UPDATE".into()),
        AuthAction::Delete { .. } => refuse("DELETE".into()),
        AuthAction::Transaction { .. } | AuthAction::Savepoint { .. } => {
            refuse("a transaction".into())
        }
        _ => refuse("a statement that changes the database".into()),
    }
}

/// A private folder holding the copy of a WAL database, removed when it is
/// dropped.
struct Snapshot {
    dir: PathBuf,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

static SNAPSHOT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// An open database and what keeps it alive.
struct Opened {
    conn: Connection,
    /// What the answer must say about how the file was opened.
    note: Option<String>,
    _snapshot: Option<Snapshot>,
    denied: Denied,
    timed_out: Arc<AtomicBool>,
    /// When the time for the whole call is over.
    deadline: Instant,
}

fn remove_old_snapshots(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > SNAPSHOT_MAX_AGE);
        if old {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Reads the first 100 bytes and says whether the file is a SQLite database
/// and whether it is in WAL mode.
fn header_of(path: &Path) -> Result<bool, String> {
    let shown = display(path);
    let meta =
        fs::metadata(path).map_err(|e| format!("Could not read {shown}: {}.", io_text(&e)))?;
    if !meta.is_file() {
        return Err(format!("{shown} is not a file."));
    }
    let mut head = [0u8; 100];
    let mut f =
        fs::File::open(path).map_err(|e| format!("Could not read {shown}: {}.", io_text(&e)))?;
    let n = f
        .read(&mut head)
        .map_err(|e| format!("Could not read {shown}: {}.", io_text(&e)))?;
    if n < 100 || &head[..16] != HEADER {
        return Err(format!("{shown} is not a SQLite database."));
    }
    // Bytes 18 and 19 are the file format versions: 2 means WAL.
    Ok(head[18] == 2 || head[19] == 2)
}

fn copy_snapshot(data_dir: &Path, path: &Path) -> Result<(Snapshot, PathBuf), String> {
    let shown = display(path);
    let root = data_dir.join(SNAPSHOT_FOLDER);
    fs::create_dir_all(&root).map_err(|e| {
        format!(
            "Galamay could not make a folder for the copy: {}.",
            io_text(&e)
        )
    })?;
    remove_old_snapshots(&root);
    let wal = {
        let mut s = path.as_os_str().to_owned();
        s.push("-wal");
        PathBuf::from(s)
    };
    let main_len = fs::metadata(path).map_or(0, |m| m.len());
    let wal_len = fs::metadata(&wal).map_or(0, |m| m.len());
    if main_len.saturating_add(wal_len) > COPY_MAX_BYTES {
        return Err(format!(
            "{shown} is in WAL mode, so Galamay would copy it ({}) to read it without writing next to it, and that is more than the {} it copies.",
            bytes(main_len.saturating_add(wal_len)),
            bytes(COPY_MAX_BYTES)
        ));
    }
    let id = SNAPSHOT_COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = root.join(format!("{}-{nanos}-{id}", std::process::id()));
    crate::fault::at("sqlite.snapshot", path)
        .and_then(|()| fs::create_dir(&dir))
        .map_err(|e| {
            format!(
                "Galamay could not make a folder for the copy: {}.",
                io_text(&e)
            )
        })?;
    let snapshot = Snapshot { dir: dir.clone() };
    let copy = dir.join("db.sqlite");
    fs::copy(path, &copy)
        .map_err(|e| format!("Could not copy {shown} to read it: {}.", io_text(&e)))?;
    if wal_len > 0 {
        fs::copy(&wal, dir.join("db.sqlite-wal"))
            .map_err(|e| format!("Could not copy the -wal file of {shown}: {}.", io_text(&e)))?;
    }
    Ok((snapshot, copy))
}

/// Windows gives a program only paths of up to 260 characters, unless they
/// are written in full; SQLite takes such a path through a file system of its
/// own that knows them.
#[cfg(windows)]
fn connect(file: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    // The names SQLite makes from it, as `-journal`, count too.
    if file.as_os_str().len() > 240
        && let Ok(full) = fs::canonicalize(file)
    {
        return Connection::open_with_flags_and_vfs(full, flags, c"win32-longpath");
    }
    Connection::open_with_flags(file, flags)
}

#[cfg(not(windows))]
fn connect(file: &Path, flags: OpenFlags) -> rusqlite::Result<Connection> {
    Connection::open_with_flags(file, flags)
}

/// What SQLite answered, or the failure a test asks for at `point`.
pub(crate) fn faulted<T>(
    r: rusqlite::Result<T>,
    point: &'static str,
    on: &Path,
) -> rusqlite::Result<T> {
    r.and_then(|v| {
        crate::fault::at(point, on)
            .map(|()| v)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
    })
}

fn open(data_dir: &Path, path: &Path, limits: QueryLimits) -> Result<Opened, String> {
    let shown = display(path);
    let wal = header_of(path)?;
    let (snapshot, file, note) = if wal {
        let (s, copy) = copy_snapshot(data_dir, path)?;
        (
            Some(s),
            copy,
            Some("The database is in WAL mode, so Galamay read a temporary copy of it with its -wal file; the original was not touched.".to_owned()),
        )
    } else {
        (None, path.to_path_buf(), None)
    };
    // Read-only, no URI handling, no create. The copy of a WAL database is
    // opened read-only too; SQLite makes its -shm file in the private folder.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = faulted(connect(&file, flags), "sqlite.connect", path)
        .map_err(|e| format!("Could not open {shown}: {}.", sqlite_words(&e)))?;
    let setup = |r: rusqlite::Result<()>| {
        faulted(r, "sqlite.setup", path).map_err(|e| {
            format!(
                "Could not set up the read-only connection: {}.",
                sqlite_words(&e)
            )
        })
    };
    setup(conn.busy_timeout(Duration::from_millis(500)))?;
    for (limit, value) in [
        (Limit::SQLITE_LIMIT_LENGTH, LENGTH_LIMIT),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 20_000),
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 50),
        (Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 1_000),
        (Limit::SQLITE_LIMIT_FUNCTION_ARG, 32),
    ] {
        setup(conn.set_limit(limit, value).map(|_| ()))?;
    }
    use rusqlite::config::DbConfig::{
        SQLITE_DBCONFIG_DEFENSIVE, SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER,
        SQLITE_DBCONFIG_ENABLE_TRIGGER, SQLITE_DBCONFIG_TRUSTED_SCHEMA,
    };
    for (cfg, on) in [
        (SQLITE_DBCONFIG_DEFENSIVE, true),
        (SQLITE_DBCONFIG_TRUSTED_SCHEMA, false),
        (SQLITE_DBCONFIG_ENABLE_TRIGGER, false),
        (SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false),
    ] {
        setup(conn.set_db_config(cfg, on).map(|_| ()))?;
    }
    // The pragma first: the authorizer refuses pragmas that are not reads.
    setup(conn.pragma_update(None, "query_only", true))?;
    let denied: Denied = Arc::new(Mutex::new(None));
    let d = denied.clone();
    setup(conn.authorizer(Some(move |ctx: AuthContext<'_>| authorize(&ctx, &d))))?;
    let timed_out = Arc::new(AtomicBool::new(false));
    let t = timed_out.clone();
    let deadline = Instant::now() + limits.time;
    let from = path.to_path_buf();
    setup(conn.progress_handler(
        1_000,
        Some(move || {
            // A test can say the time ran out while SQLite works.
            let over =
                Instant::now() >= deadline || crate::fault::at("sqlite.progress", &from).is_err();
            if over {
                t.store(true, Ordering::SeqCst);
            }
            over
        }),
    ))?;
    Ok(Opened {
        conn,
        note,
        _snapshot: snapshot,
        denied,
        timed_out,
        deadline,
    })
}

/// SQLite's own message, in plain text.
fn sqlite_words(e: &rusqlite::Error) -> String {
    let text = match e {
        rusqlite::Error::SqliteFailure(_, Some(m)) => m.clone(),
        rusqlite::Error::SqliteFailure(c, None) => c.to_string(),
        other => other.to_string(),
    };
    cut_shown_end(&shown_str(&text), 300).0
}

fn explain(o: &Opened, e: &rusqlite::Error, limits: QueryLimits) -> String {
    if o.timed_out.load(Ordering::SeqCst) {
        return format!(
            "The query ran longer than {} seconds and was stopped.",
            limits.time.as_secs().max(1)
        );
    }
    let denied = o
        .denied
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(what) = denied {
        return format!(
            "{what} is not allowed. Galamay runs one read-only query: SELECT, WITH, or a PRAGMA that only reads. Nothing was changed."
        );
    }
    format!("SQLite said: {}.", sqlite_words(e))
}

fn cell(v: ValueRef<'_>) -> String {
    match v {
        ValueRef::Null => "NULL".to_owned(),
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(t) => {
            let text = String::from_utf8_lossy(t);
            let head: String = text.chars().take(CELL_CHARS + 1).collect();
            let (shown, cut) = cut_shown_end(&shown_str(&head), CELL_CHARS);
            // Text is never shorter as shown, so this catches long text too.
            if cut {
                format!(
                    "{}… ({} characters)",
                    shown.trim_end_matches('…'),
                    thousands(text.chars().count() as u64)
                )
            } else {
                shown
            }
        }
        ValueRef::Blob(b) => {
            let first: String = b.iter().take(8).map(|x| format!("{x:02x}")).collect();
            format!("<blob {}: {first}>", bytes(b.len() as u64))
        }
    }
}

/// `sqlite.query`: one read-only statement, a page of rows from `offset`.
pub(crate) fn query(
    data_dir: &Path,
    path: &Path,
    sql: &str,
    offset: u64,
    rows: u64,
    limits: QueryLimits,
) -> Result<String, String> {
    let shown = display(path);
    let o = open(data_dir, path, limits)?;
    let mut stmt = match o.conn.prepare(sql) {
        Ok(s) => s,
        Err(rusqlite::Error::MultipleStatement) => {
            return Err("Give one statement only. Nothing was run.".into());
        }
        Err(e) => return Err(explain(&o, &e, limits)),
    };
    if !stmt.readonly() {
        return Err(
            "That statement is not read-only. Galamay runs SELECT, WITH, or a PRAGMA that only reads. Nothing was changed."
                .into(),
        );
    }
    let names: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|n| cut_shown_end(&shown_str(n), 80).0)
        .collect();
    if names.is_empty() {
        return Err(
            "There is no statement in that text, only blanks or a comment. Nothing was run.".into(),
        );
    }
    let mut result = stmt.query([]).map_err(|e| explain(&o, &e, limits))?;
    let mut skipped = 0u64;
    let mut lines: Vec<String> = Vec::new();
    let mut more = false;
    loop {
        let row = match faulted(result.next(), "sqlite.row", path) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) => return Err(explain(&o, &e, limits)),
        };
        if skipped < offset {
            skipped += 1;
            continue;
        }
        if lines.len() as u64 >= rows {
            more = true;
            break;
        }
        let mut parts = Vec::with_capacity(names.len());
        for i in 0..names.len() {
            match faulted(row.get_ref(i), "sqlite.cell", path) {
                Ok(v) => parts.push(cell(v)),
                Err(e) => return Err(explain(&o, &e, limits)),
            }
        }
        lines.push(format!(
            "{}| {}",
            thousands(offset + lines.len() as u64 + 1),
            parts.join(" | ")
        ));
    }
    drop(result);
    if lines.is_empty() {
        let mut out = if offset > 0 {
            format!(
                "{shown}: offset {offset} is past the end: the query returns {} rows.",
                thousands(skipped)
            )
        } else {
            format!(
                "{shown}: the query returned no rows. Columns: {}.",
                names.join(", ")
            )
        };
        if let Some(n) = &o.note {
            out.push('\n');
            out.push_str(n);
        }
        return Ok(out);
    }
    let notes: Vec<String> = o.note.iter().cloned().collect();
    let head_for = |count: u64, at: u64| {
        format!(
            "{shown}: columns {}. This page shows {} rows, from row {}. Each row is its number, then | and its cells.",
            names.join(", "),
            thousands(count),
            thousands(at + 1)
        )
    };
    let tail_for = |next: u64| {
        format!(
            "There are more rows: call sqlite.query again with the same sql and \"offset\": {next} to see the next ones."
        )
    };
    let big = offset.saturating_add(rows).saturating_add(1);
    let room = page_room(&head_for(big, big), &tail_for(big), &notes);
    let (page, n) = fill_page(&lines, room);
    let next = offset + n as u64;
    let tail = (more || n < lines.len()).then(|| tail_for(next));
    Ok(join_page(
        &head_for(n as u64, offset),
        &page,
        &notes,
        tail.as_deref(),
    ))
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Text of a row, with a mark in the place of bytes that are no text.
fn lossy(r: &rusqlite::Row<'_>, i: usize) -> rusqlite::Result<Option<String>> {
    Ok(match r.get_ref(i)? {
        ValueRef::Text(b) | ValueRef::Blob(b) => Some(String::from_utf8_lossy(b).into_owned()),
        _ => None,
    })
}

/// Every row of `sql`, each read by `read`.
fn rows_of<T>(
    conn: &Connection,
    sql: &str,
    read: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    conn.prepare(sql)
        .and_then(|mut stmt| stmt.query_map([], read).and_then(Iterator::collect))
}

/// The line for the column a row of `PRAGMA table_info` tells of.
fn column(r: &rusqlite::Row<'_>) -> rusqlite::Result<String> {
    let told = lossy(r, 1).and_then(|name| lossy(r, 2).map(|kind| (name, kind)));
    let flags = r
        .get::<_, i64>(3)
        .and_then(|notnull| r.get::<_, i64>(5).map(|pk| (notnull, pk)));
    told.and_then(|(name, kind)| {
        flags.map(|(notnull, pk)| {
            let ctype = kind.unwrap_or_default();
            let mut c = format!(
                "  {} {}",
                cut_shown_end(&shown_str(&name.unwrap_or_default()), 80).0,
                if ctype.is_empty() {
                    "(no type)".to_owned()
                } else {
                    cut_shown_end(&shown_str(&ctype), 40).0
                }
            );
            if pk > 0 {
                c.push_str(" primary key");
            }
            if notnull != 0 {
                c.push_str(" not null");
            }
            c
        })
    })
}

/// The line for an index on the columns `cols`; a column that is none of the
/// table's is an expression.
fn index_line(name: &str, unique: bool, cols: Vec<Option<String>>) -> String {
    let cols: Vec<String> = cols
        .into_iter()
        .map(|c| c.map_or_else(|| "(expression)".to_owned(), |c| shown_str(&c)))
        .collect();
    format!(
        "  index {}{} on ({})",
        cut_shown_end(&shown_str(name), 120).0,
        if unique { " (unique)" } else { "" },
        if cols.is_empty() {
            "columns that could not be read".to_owned()
        } else {
            cols.join(", ")
        }
    )
}

/// The lines for one table or view: itself, its columns and its indexes.
fn describe(conn: &Connection, name: &str, kind: &str) -> rusqlite::Result<Vec<String>> {
    let columns = format!("PRAGMA table_info({})", quote_ident(name));
    rows_of(conn, &columns, column).and_then(|cols| {
        let mut lines = vec![format!(
            "{kind} {} ({} columns)",
            cut_shown_end(&shown_str(name), 120).0,
            cols.len()
        )];
        lines.extend(cols);
        if kind != "table" {
            return Ok(lines);
        }
        let indexes = format!("PRAGMA index_list({})", quote_ident(name));
        let index = |r: &rusqlite::Row<'_>| {
            r.get::<_, i64>(2)
                .and_then(|unique| lossy(r, 1).map(|n| (n.unwrap_or_default(), unique != 0)))
        };
        rows_of(conn, &indexes, index).and_then(|found| {
            found.iter().try_fold(lines, |mut lines, (iname, unique)| {
                let of = format!("PRAGMA index_info({})", quote_ident(iname));
                rows_of(conn, &of, |r| lossy(r, 2)).map(|cols| {
                    lines.push(index_line(iname, *unique, cols));
                    lines
                })
            })
        })
    })
}

/// `sqlite.schema`: the tables and views with their columns and indexes.
pub(crate) fn schema(
    data_dir: &Path,
    path: &Path,
    table: Option<&str>,
    limits: QueryLimits,
) -> Result<String, String> {
    let shown = display(path);
    let o = open(data_dir, path, limits)?;
    let fail = |e: rusqlite::Error| explain(&o, &e, limits);
    let named = |r: &rusqlite::Row<'_>| {
        lossy(r, 0).and_then(|name| {
            lossy(r, 1).map(|kind| (name.unwrap_or_default(), kind.unwrap_or_default()))
        })
    };
    let mut objects = rows_of(
        &o.conn,
        "SELECT name, type FROM sqlite_schema WHERE type IN ('table','view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
        named,
    )
    .map_err(fail)?;
    objects.retain(|(name, _)| table.is_none_or(|t| t == name));
    if let Some(t) = table {
        if objects.is_empty() {
            return Err(format!(
                "{shown} has no table or view named {}.",
                cut_shown_end(&shown_str(t), 100).0
            ));
        }
    }
    let mut lines: Vec<String> = Vec::new();
    let mut late = false;
    for (name, kind) in &objects {
        // Views on views take long to look at, before a query runs.
        late = Instant::now() >= o.deadline || crate::fault::at("sqlite.describe", path).is_err();
        if late {
            break;
        }
        match describe(&o.conn, name, kind) {
            Ok(l) => lines.extend(l),
            Err(e) if o.timed_out.load(Ordering::SeqCst) => return Err(fail(e)),
            // One that cannot be looked at does not hide the others.
            Err(e) => lines.push(format!(
                "{kind} {} (it could not be read: {})",
                cut_shown_end(&shown_str(name), 120).0,
                sqlite_words(&e)
            )),
        }
    }
    let notes: Vec<String> = o.note.iter().cloned().collect();
    let tables = objects.iter().filter(|(_, k)| k == "table").count();
    let views = objects.len() - tables;
    let head = format!(
        "{shown}: {} tables and {} views.",
        thousands(tables as u64),
        thousands(views as u64)
    );
    let tail = if late {
        "The list stops here, because looking at the rest took too long. Ask for one table with the argument table."
    } else {
        "The list is cut here. Ask for one table with the argument table."
    };
    let room = page_room(&head, tail, &notes);
    let (page, n) = fill_page(&lines, room);
    Ok(join_page(
        &head,
        &page,
        &notes,
        (late || n < lines.len()).then_some(tail),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(dir: &Path, wal: bool) -> PathBuf {
        let p = dir.join("t.db");
        let c = Connection::open(&p).unwrap();
        if wal {
            c.pragma_update(None, "journal_mode", "WAL").unwrap();
        }
        c.execute_batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, bio TEXT);
             CREATE INDEX users_name ON users(name);
             CREATE VIEW names AS SELECT name FROM users;
             INSERT INTO users(name, bio) VALUES ('row-a', 'x'), ('row-b', NULL), ('row-c', 'y');",
        )
        .unwrap();
        if wal {
            // Keep the connection's WAL: leak it so the -wal file stays.
            std::mem::forget(c);
        }
        p
    }

    fn q(data: &Path, p: &Path, sql: &str) -> Result<String, String> {
        query(data, p, sql, 0, 50, QueryLimits::default())
    }

    #[test]
    fn a_select_returns_rows_and_the_file_is_not_changed() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let before = fs::read(&p).unwrap();
        let out = q(
            data.path(),
            &p,
            "SELECT id, name, bio FROM users ORDER BY id",
        )
        .unwrap();
        assert!(out.contains("columns id, name, bio"), "{out}");
        assert!(out.contains("1| 1 | row-a | x"), "{out}");
        assert!(out.contains("2| 2 | row-b | NULL"), "{out}");
        assert_eq!(fs::read(&p).unwrap(), before);
        let names: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["t.db"], "no file was made next to the database");
    }

    #[test]
    fn writes_ddl_attach_and_pragma_changes_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let other = d.path().join("other.db");
        for sql in [
            "INSERT INTO users(name) VALUES ('z')",
            "UPDATE users SET name='z'",
            "DELETE FROM users",
            "DROP TABLE users",
            "CREATE TABLE t2(x)",
            "ALTER TABLE users ADD COLUMN z",
            "PRAGMA user_version = 5",
            "PRAGMA journal_mode = WAL",
            "PRAGMA writable_schema = 1",
            "BEGIN",
            "VACUUM",
            "REINDEX",
            "SELECT load_extension('x')",
            &format!(
                "ATTACH DATABASE '{}' AS o",
                other.to_string_lossy().replace('\\', "/")
            ),
        ] {
            let r = q(data.path(), &p, sql);
            assert!(r.is_err(), "{sql}: {r:?}");
        }
        assert!(!other.exists(), "ATTACH made no file");
        let n = q(data.path(), &p, "SELECT count(*) FROM users").unwrap();
        assert!(n.contains("1| 3"), "{n}");
    }

    #[test]
    fn two_statements_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let e = q(data.path(), &p, "SELECT 1; DROP TABLE users").unwrap_err();
        assert!(
            e.contains("one statement") || e.contains("not allowed"),
            "{e}"
        );
        let e = q(data.path(), &p, "SELECT 1; SELECT 2").unwrap_err();
        assert!(e.contains("one statement"), "{e}");
        assert!(q(data.path(), &p, "SELECT count(*) FROM users").is_ok());
    }

    #[test]
    fn a_query_that_never_ends_is_stopped() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let t = Instant::now();
        let r = query(
            data.path(),
            &p,
            "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT count(*) FROM c",
            0,
            50,
            QueryLimits {
                time: Duration::from_millis(300),
            },
        );
        let e = r.unwrap_err();
        assert!(e.contains("was stopped"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_huge_blob_is_refused_and_a_small_one_is_shown_by_size() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("b.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE b(id INTEGER, data BLOB)")
            .unwrap();
        c.execute("INSERT INTO b VALUES (1, zeroblob(20000000))", [])
            .unwrap();
        c.execute("INSERT INTO b VALUES (2, x'0102030405')", [])
            .unwrap();
        drop(c);
        let e = q(data.path(), &p, "SELECT data FROM b WHERE id = 1").unwrap_err();
        assert!(e.to_lowercase().contains("too big"), "{e}");
        let ok = q(data.path(), &p, "SELECT data FROM b WHERE id = 2").unwrap();
        assert!(ok.contains("<blob 5 bytes: 0102030405>"), "{ok}");
    }

    #[test]
    fn long_text_is_cut_and_control_characters_are_escaped() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("c.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE c(v TEXT)").unwrap();
        c.execute("INSERT INTO c VALUES (?1)", [&"a".repeat(5_000)])
            .unwrap();
        c.execute("INSERT INTO c VALUES (?1)", ["x\u{202E}y\nz"])
            .unwrap();
        drop(c);
        let out = q(data.path(), &p, "SELECT v FROM c").unwrap();
        assert!(out.contains("(5,000 characters)"), "{out}");
        assert!(out.chars().count() < 1_000, "{}", out.chars().count());
        assert!(out.contains("x\\u{202E}y\\u{A}z"), "{out}");
    }

    #[test]
    fn rows_are_paged_with_the_offset_to_ask_for() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("p.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch(
            "CREATE TABLE n(i INTEGER); WITH RECURSIVE s(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM s WHERE x < 120) INSERT INTO n SELECT x FROM s;",
        )
        .unwrap();
        drop(c);
        let first = query(
            data.path(),
            &p,
            "SELECT i FROM n ORDER BY i",
            0,
            50,
            QueryLimits::default(),
        )
        .unwrap();
        assert!(first.contains("1| 1\n"), "{first}");
        assert!(first.contains("50| 50"), "{first}");
        assert!(first.contains("\"offset\": 50"), "{first}");
        let last = query(
            data.path(),
            &p,
            "SELECT i FROM n ORDER BY i",
            100,
            50,
            QueryLimits::default(),
        )
        .unwrap();
        assert!(last.contains("120| 120"), "{last}");
        assert!(!last.contains("There are more"), "{last}");
        let past = query(
            data.path(),
            &p,
            "SELECT i FROM n",
            500,
            50,
            QueryLimits::default(),
        )
        .unwrap();
        assert!(past.contains("past the end"), "{past}");
    }

    #[test]
    fn a_wide_result_is_cut_after_a_whole_row_and_says_where_to_go_on() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("w.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch("CREATE TABLE w(a TEXT)").unwrap();
        for _ in 0..100 {
            c.execute("INSERT INTO w VALUES (?1)", [&"z".repeat(190)])
                .unwrap();
        }
        drop(c);
        let out = query(
            data.path(),
            &p,
            "SELECT a FROM w",
            0,
            100,
            QueryLimits::default(),
        )
        .unwrap();
        assert!(
            out.chars().count() <= crate::tools::RESULT_BODY_CHARS,
            "{}",
            out.chars().count()
        );
        assert!(
            out.contains("There are more rows"),
            "{}",
            &out[out.len() - 200..]
        );
    }

    #[test]
    fn a_file_that_is_not_a_database_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("x.db");
        fs::write(&p, "just text, not a database at all, padded to be longer than one hundred bytes of header size .........").unwrap();
        let e = q(data.path(), &p, "SELECT 1").unwrap_err();
        assert!(e.contains("not a SQLite database"), "{e}");
        let tiny = d.path().join("tiny.db");
        fs::write(&tiny, "x").unwrap();
        assert!(
            q(data.path(), &tiny, "SELECT 1")
                .unwrap_err()
                .contains("not a SQLite")
        );
    }

    #[test]
    fn a_wal_database_is_read_from_a_copy_and_nothing_appears_next_to_it() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), true);
        let listing = |dir: &Path| {
            let mut v: Vec<(String, u64)> = fs::read_dir(dir)
                .unwrap()
                .map(|e| {
                    let e = e.unwrap();
                    (
                        e.file_name().to_string_lossy().into_owned(),
                        e.metadata().unwrap().len(),
                    )
                })
                .collect();
            v.sort();
            v
        };
        let before = listing(d.path());
        assert!(before.iter().any(|(n, _)| n == "t.db-wal"), "{before:?}");
        let out = q(data.path(), &p, "SELECT name FROM users ORDER BY id").unwrap();
        assert!(
            out.contains("1| row-a"),
            "rows still in the -wal file are seen: {out}"
        );
        assert!(out.contains("WAL mode"), "{out}");
        assert_eq!(
            listing(d.path()),
            before,
            "the original folder is unchanged"
        );
        let left: Vec<_> = fs::read_dir(data.path().join(SNAPSHOT_FOLDER))
            .unwrap()
            .collect();
        assert!(left.is_empty(), "the copy is removed");
    }

    #[test]
    fn a_text_without_a_statement_says_so() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("t.db");
        Connection::open(&p)
            .unwrap()
            .execute_batch("CREATE TABLE a(x);")
            .unwrap();
        for sql in ["", " ", ";", "-- only a remark", "/* x */"] {
            let e = query(data.path(), &p, sql, 0, 10, QueryLimits::default()).unwrap_err();
            assert!(e.contains("There is no statement"), "{sql:?}: {e}");
        }
    }

    #[test]
    fn a_listing_that_takes_too_long_shows_what_it_has() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("t.db");
        let c = Connection::open(&p).unwrap();
        // Each view stands for the one before it twice.
        let mut sql = "CREATE TABLE a(x); CREATE VIEW v0 AS SELECT x FROM a;".to_owned();
        for n in 1..=13 {
            let from = format!("SELECT x FROM v{}", n - 1);
            sql.push_str(&format!("CREATE VIEW v{n} AS {from} UNION ALL {from};"));
        }
        for n in 0..300 {
            sql.push_str(&format!("CREATE VIEW w{n} AS SELECT x FROM v13;"));
        }
        c.execute_batch(&sql).unwrap();
        drop(c);
        // The time runs out after two of them.
        let late = crate::fault::arm("sqlite.describe", d.path(), 2, std::io::ErrorKind::TimedOut);
        let out = schema(data.path(), &p, None, QueryLimits::default()).unwrap();
        assert_eq!(late.fired(), 1);
        assert!(out.contains("1 tables and 314 views"), "{out}");
        assert!(out.contains("table a (1 columns)"), "{out}");
        assert!(!out.contains("view w7"), "{out}");
        assert!(out.contains("looking at the rest took too long"), "{out}");
        drop(late);
        // One of them alone is shown.
        let one = schema(data.path(), &p, Some("w7"), QueryLimits::default()).unwrap();
        assert!(one.contains("view w7 (1 columns)"), "{one}");
        assert!(!one.contains("too long"), "{one}");
    }

    #[test]
    fn schema_lists_tables_columns_indexes_and_views() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let out = schema(data.path(), &p, None, QueryLimits::default()).unwrap();
        assert!(
            out.contains("1 tables and 1 views") || out.contains("1 tables and 1 views."),
            "{out}"
        );
        assert!(out.contains("table users (3 columns)"), "{out}");
        assert!(out.contains("id INTEGER primary key"), "{out}");
        assert!(out.contains("name TEXT not null"), "{out}");
        assert!(out.contains("index users_name on (name)"), "{out}");
        assert!(out.contains("view names"), "{out}");
        let one = schema(data.path(), &p, Some("users"), QueryLimits::default()).unwrap();
        assert!(!one.contains("view names"), "{one}");
        assert!(schema(data.path(), &p, Some("nope"), QueryLimits::default()).is_err());
    }

    #[test]
    fn a_pragma_that_only_reads_is_allowed() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = make(d.path(), false);
        let out = q(data.path(), &p, "PRAGMA table_info(users)").unwrap();
        assert!(out.contains("name"), "{out}");
        assert!(q(data.path(), &p, "PRAGMA user_version").is_ok());
    }
}

#[cfg(test)]
mod answer_tests {
    use super::*;

    fn database(dir: &Path, wal: bool, sql: &str) -> (PathBuf, Option<Connection>) {
        let p = dir.join("t.db");
        let c = Connection::open(&p).unwrap();
        if wal {
            c.pragma_update(None, "journal_mode", "WAL").unwrap();
        }
        c.execute_batch(sql).unwrap();
        (p, wal.then_some(c))
    }

    fn ask(data: &Path, p: &Path, sql: &str, offset: u64) -> Result<String, String> {
        query(data, p, sql, offset, 50, QueryLimits::default())
    }

    #[test]
    fn what_is_no_database_file_is_said() {
        let d = tempfile::tempdir().unwrap();
        for (path, words) in [
            (d.path().to_path_buf(), "is not a file"),
            (d.path().join("missing.db"), "Could not read"),
        ] {
            let e = ask(d.path(), &path, "SELECT 1", 0).unwrap_err();
            assert!(e.contains(words), "{e}");
        }
    }

    #[test]
    fn an_answer_without_rows_says_why_and_how_the_file_was_read() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, _open) = database(
            d.path(),
            true,
            "CREATE TABLE t(a, b); INSERT INTO t VALUES (1.5, 2)",
        );
        for (sql, offset, words) in [
            (
                "SELECT a FROM t WHERE a > 9",
                0,
                "returned no rows. Columns: a.",
            ),
            (
                "SELECT a FROM t",
                7,
                "past the end: the query returns 1 rows",
            ),
            ("SELECT a, b FROM t", 0, "1| 1.5 | 2"),
        ] {
            let out = ask(data.path(), &p, sql, offset).unwrap();
            assert!(out.contains(words), "{sql}: {out}");
            assert!(out.contains("WAL mode"), "{sql}: {out}");
        }
        // Without the note of a copy, nothing is added.
        let plain = tempfile::tempdir().unwrap();
        let (p, _) = database(plain.path(), false, "CREATE TABLE t(a)");
        for sql in ["SELECT a FROM t", "SELECT a FROM t WHERE 0"] {
            let out = ask(data.path(), &p, sql, 0).unwrap();
            assert!(!out.contains("WAL"), "{out}");
        }
    }

    #[test]
    fn every_kind_of_change_is_named_when_it_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(d.path(), false, "CREATE TABLE t(a)");
        for (sql, words) in [
            ("DETACH DATABASE o", "DETACH"),
            ("SAVEPOINT s", "a transaction"),
            ("RELEASE s", "a transaction"),
            ("ANALYZE", "is not allowed"),
            (
                "CREATE TRIGGER g AFTER INSERT ON t BEGIN SELECT 1; END",
                "is not allowed",
            ),
            (
                "SELECT missing FROM t",
                "SQLite said: no such column: missing",
            ),
            ("SELECT zeroblob(1) FROM t WHERE", "SQLite said"),
        ] {
            let e = ask(d.path(), &p, sql, 0).unwrap_err();
            assert!(e.contains(words), "{sql}: {e}");
        }
    }

    #[test]
    fn an_error_in_the_middle_of_the_rows_is_given() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(
            d.path(),
            false,
            "CREATE TABLE t(a); INSERT INTO t VALUES (1), ('x')",
        );
        let e = ask(d.path(), &p, "SELECT json(a) FROM t", 0).unwrap_err();
        assert!(e.contains("SQLite said"), "{e}");
    }

    #[test]
    fn the_schema_shows_columns_without_a_type_and_indexes_on_expressions() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(
            d.path(),
            false,
            "CREATE TABLE t(a, b INTEGER NOT NULL); CREATE UNIQUE INDEX i ON t(abs(a), b);",
        );
        let out = schema(d.path(), &p, None, QueryLimits::default()).unwrap();
        for words in [
            "a (no type)",
            "b INTEGER not null",
            "index i (unique) on ((expression), b)",
        ] {
            assert!(out.contains(words), "{words}: {out}");
        }
        let e = schema(d.path(), &p, Some("nope"), QueryLimits::default()).unwrap_err();
        assert!(e.contains("no table or view named nope"), "{e}");
    }

    #[test]
    fn a_long_schema_is_cut_and_says_how_to_ask_for_one_table() {
        let d = tempfile::tempdir().unwrap();
        let sql: String = (0..600)
            .map(|i| format!("CREATE TABLE table_with_a_long_name_number_{i:04}(column_a TEXT, column_b TEXT);"))
            .collect();
        let (p, _) = database(d.path(), false, &sql);
        let out = schema(d.path(), &p, None, QueryLimits::default()).unwrap();
        assert!(out.contains("600 tables and 0 views"), "{}", &out[..200]);
        assert!(
            out.contains("The list is cut here"),
            "{}",
            &out[out.len() - 200..]
        );
        assert!(out.chars().count() <= crate::tools::RESULT_BODY_CHARS);
    }

    #[test]
    fn a_database_too_large_to_copy_is_refused_before_it_is_copied() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, open) = database(d.path(), true, "CREATE TABLE t(a)");
        drop(open);
        let f = fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_len(COPY_MAX_BYTES + 1).unwrap();
        drop(f);
        let e = ask(data.path(), &p, "SELECT 1", 0).unwrap_err();
        assert!(e.contains("more than the"), "{e}");
        let kept = fs::read_dir(data.path().join(SNAPSHOT_FOLDER)).unwrap();
        assert_eq!(kept.count(), 0);
    }

    #[test]
    fn a_data_folder_that_takes_no_copy_is_said() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, _open) = database(d.path(), true, "CREATE TABLE t(a)");
        fs::write(data.path().join(SNAPSHOT_FOLDER), "in the way").unwrap();
        let e = ask(data.path(), &p, "SELECT 1", 0).unwrap_err();
        assert!(e.contains("could not make a folder"), "{e}");
    }

    fn set_old(dir: &Path) {
        let mut o = fs::OpenOptions::new();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // A folder is opened for writing its times only with this flag.
            o.write(true).custom_flags(0x0200_0000);
        }
        #[cfg(not(windows))]
        o.read(true);
        let when = SystemTime::now() - SNAPSHOT_MAX_AGE - Duration::from_secs(60);
        o.open(dir).unwrap().set_modified(when).unwrap();
    }

    #[test]
    fn a_copy_left_by_an_earlier_run_is_removed_once_it_is_old() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, _open) = database(d.path(), true, "CREATE TABLE t(a)");
        let root = data.path().join(SNAPSHOT_FOLDER);
        for name in ["old", "fresh"] {
            fs::create_dir_all(root.join(name)).unwrap();
            fs::write(root.join(name).join("db.sqlite"), "left behind").unwrap();
        }
        set_old(&root.join("old"));
        ask(data.path(), &p, "SELECT 1", 0).unwrap();
        assert!(!root.join("old").exists());
        assert!(root.join("fresh").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "its own copy went");
    }

    #[test]
    fn a_wal_database_that_was_closed_is_read_without_a_wal_file() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, open) = database(
            d.path(),
            true,
            "CREATE TABLE t(a); INSERT INTO t VALUES (7)",
        );
        drop(open);
        assert!(!d.path().join("t.db-wal").exists());
        let out = ask(data.path(), &p, "SELECT a FROM t", 0).unwrap();
        assert!(out.contains("1| 7") && out.contains("WAL mode"), "{out}");
    }

    #[test]
    fn a_statement_that_cannot_start_and_a_pragma_that_is_not_listed_are_said() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(d.path(), false, "CREATE TABLE t(a)");
        let e = ask(d.path(), &p, "SELECT ?1", 0).unwrap_err();
        assert!(e.starts_with("SQLite said: "), "{e}");
        let e = ask(d.path(), &p, "PRAGMA optimize", 0).unwrap_err();
        assert!(e.contains("is not allowed"), "{e}");
    }

    #[test]
    fn an_offset_at_the_number_of_rows_does_not_claim_the_query_returned_nothing() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(
            d.path(),
            false,
            "CREATE TABLE t(a); INSERT INTO t VALUES (1), (2)",
        );
        let out = ask(d.path(), &p, "SELECT a FROM t", 2).unwrap();
        assert!(!out.contains("returned no rows"), "{out}");
    }

    #[test]
    fn a_damaged_database_is_reported_in_sqlites_words() {
        let d = tempfile::tempdir().unwrap();
        let (p, _) = database(d.path(), false, "CREATE TABLE t(a)");
        let mut raw = fs::read(&p).unwrap();
        // The header stays; the page that lists the tables does not.
        raw[100..].fill(0xA5);
        fs::write(&p, raw).unwrap();
        let e = schema(d.path(), &p, None, QueryLimits::default()).unwrap_err();
        assert!(e.starts_with("SQLite said: "), "{e}");
        let e = ask(d.path(), &p, "SELECT a FROM t", 0).unwrap_err();
        assert!(e.starts_with("SQLite said: "), "{e}");
        let missing = d.path().join("missing.db");
        let e = schema(d.path(), &missing, None, QueryLimits::default()).unwrap_err();
        assert!(e.contains("Could not read"), "{e}");
    }

    #[cfg(windows)]
    #[test]
    fn a_database_or_wal_file_held_by_another_program_is_said() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let (p, open) = database(d.path(), true, "CREATE TABLE t(a)");
        drop(open);
        let wal = d.path().join("t.db-wal");
        fs::write(&wal, "not empty").unwrap();
        let mut hold = fs::OpenOptions::new();
        hold.read(true).share_mode(0);
        let held = hold.open(&wal).unwrap();
        let e = ask(data.path(), &p, "SELECT 1", 0).unwrap_err();
        assert!(e.contains("Could not copy the -wal file"), "{e}");
        drop(held);
        let _held = hold.open(&p).unwrap();
        let e = ask(data.path(), &p, "SELECT 1", 0).unwrap_err();
        assert!(e.starts_with("Could not read "), "{e}");
        assert!(e.contains("in use by another program"), "{e}");
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    fn database(dir: &Path, sql: &str) -> PathBuf {
        let p = dir.join("t.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch(sql).unwrap();
        p
    }

    fn ask(data: &Path, p: &Path, sql: &str) -> Result<String, String> {
        query(data, p, sql, 0, 50, QueryLimits::default())
    }

    fn list(p: &Path, table: Option<&str>) -> Result<String, String> {
        schema(p.parent().unwrap(), p, table, QueryLimits::default())
    }

    /// Puts bytes that are no UTF-8 text in place of `word`, wherever the
    /// schema writes it.
    fn garble(p: &Path, word: &str) {
        let c = Connection::open(p).unwrap();
        c.pragma_update(None, "writable_schema", true).unwrap();
        let bad = "CAST(x'ff41' AS TEXT)";
        for column in ["name", "tbl_name", "sql"] {
            c.execute_batch(&format!(
                "UPDATE sqlite_schema SET {column} = replace({column}, '{word}', {bad}) WHERE {column} IS NOT NULL"
            ))
            .unwrap();
        }
    }

    const TWO: &str = "CREATE TABLE good(a);
        CREATE TABLE bad(zzcol zztype);
        CREATE INDEX zzindex ON bad(zzcol);";

    #[test]
    fn a_column_or_index_name_that_is_no_text_does_not_stop_the_other_tables() {
        for word in ["zzcol", "zztype", "zzindex"] {
            let d = tempfile::tempdir().unwrap();
            let p = database(d.path(), TWO);
            garble(&p, word);
            let out = list(&p, Some("good")).unwrap();
            assert!(out.contains("table good (1 columns)"), "{word}: {out}");
            // The table with the odd name is answered in words.
            let bad = list(&p, Some("bad")).unwrap_or_else(|e| e);
            assert!(!bad.is_empty(), "{word}");
        }
    }

    #[test]
    fn a_table_name_that_is_no_text_is_answered_in_words() {
        let d = tempfile::tempdir().unwrap();
        let p = database(d.path(), "CREATE TABLE good(a); CREATE TABLE zzname(a);");
        garble(&p, "zzname");
        let answer = list(&p, None);
        assert!(
            answer.is_ok() || answer.clone().unwrap_err().starts_with("SQLite said: "),
            "{answer:?}"
        );
    }

    #[test]
    fn one_odd_table_or_view_does_not_hide_the_others() {
        for (sql, word) in [
            (TWO, Some("zzcol")),
            (
                "CREATE TABLE good(a); CREATE TABLE zzname(a);",
                Some("zzname"),
            ),
            (
                "CREATE TABLE good(a); CREATE TABLE gone(a);
                 CREATE VIEW broken AS SELECT a FROM gone; DROP TABLE gone;",
                None,
            ),
        ] {
            let d = tempfile::tempdir().unwrap();
            let p = database(d.path(), sql);
            if let Some(word) = word {
                garble(&p, word);
            }
            let out = list(&p, None).unwrap();
            assert!(out.contains("table good (1 columns)"), "{sql}: {out}");
        }
    }

    #[test]
    fn a_view_over_a_table_that_is_gone_is_named_with_what_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let p = database(
            d.path(),
            "CREATE TABLE gone(a); CREATE VIEW broken AS SELECT a FROM gone; DROP TABLE gone;",
        );
        let answer = list(&p, None).unwrap_or_else(|e| e);
        assert!(answer.contains("gone"), "{answer}");
    }

    #[test]
    fn a_view_that_would_load_a_library_is_never_run() {
        let d = tempfile::tempdir().unwrap();
        let p = database(
            d.path(),
            "CREATE TABLE t(a); CREATE VIEW v AS SELECT load_extension('x') AS y;",
        );
        let answer = list(&p, None).unwrap_or_else(|e| e);
        assert!(answer.contains("load_extension"), "{answer}");
        let e = ask(d.path(), &p, "SELECT y FROM v").unwrap_err();
        assert!(e.contains("load_extension"), "{e}");
    }

    #[test]
    fn text_that_grows_long_when_shown_is_cut_and_its_own_length_said() {
        let d = tempfile::tempdir().unwrap();
        let p = database(d.path(), "CREATE TABLE t(a)");
        // 150 characters, each shown as an escape of several.
        let out = ask(
            d.path(),
            &p,
            "SELECT replace(printf('%.150c', 'x'), 'x', char(1)) AS v",
        )
        .unwrap();
        assert!(out.contains("(150 characters)"), "{out}");
        let row = out.lines().find(|l| l.starts_with("1| ")).unwrap();
        assert!(row.chars().count() < 250, "{row}");
    }

    #[test]
    fn a_failure_without_a_message_is_still_described() {
        let e = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(5), None);
        assert!(!sqlite_words(&e).is_empty());
    }

    #[test]
    fn a_database_in_a_very_deep_folder_is_read() {
        let d = tempfile::tempdir().unwrap();
        let short = database(d.path(), "CREATE TABLE t(a); INSERT INTO t VALUES (7)");
        let mut deep = d.path().to_path_buf();
        for i in 0..12 {
            deep.push(format!("folder-number-{i:02}-of-many"));
        }
        fs::create_dir_all(&deep).unwrap();
        let p = deep.join("t.db");
        fs::rename(&short, &p).unwrap();
        let out = ask(d.path(), &p, "SELECT a FROM t").unwrap();
        assert!(out.contains("1| 7"), "{out}");
    }
}

#[cfg(test)]
mod failure_tests {
    use super::*;
    use std::io::ErrorKind::StorageFull;

    /// A database of one table with a row, in a folder of its own, and a
    /// folder for Galamay's copies.
    fn database(sql: &str) -> (tempfile::TempDir, tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let p = d.path().join("t.db");
        let c = Connection::open(&p).unwrap();
        c.execute_batch(sql).unwrap();
        (d, data, p)
    }

    const ONE_ROW: &str = "CREATE TABLE a(x); INSERT INTO a VALUES(1);";

    fn all(data: &Path, p: &Path, sql: &str) -> Result<String, String> {
        query(data, p, sql, 0, 50, QueryLimits::default())
    }

    #[test]
    fn a_connection_that_cannot_be_made_or_set_up_reads_nothing() {
        let (d, data, p) = database(ONE_ROW);
        let sql = "SELECT x FROM a";
        {
            let _no = crate::fault::arm("sqlite.connect", d.path(), 0, StorageFull);
            let why = all(data.path(), &p, sql).unwrap_err();
            assert!(why.starts_with("Could not open "), "{why}");
        }
        // Every step of making the connection read-only, one after the other.
        let mut steps = 0;
        loop {
            let at = crate::fault::arm("sqlite.setup", d.path(), steps, StorageFull);
            let got = all(data.path(), &p, sql);
            if at.fired() == 0 {
                assert!(got.unwrap().contains("1| 1"));
                break;
            }
            let why = got.unwrap_err();
            assert!(
                why.starts_with("Could not set up the read-only connection: "),
                "{steps}: {why}"
            );
            steps += 1;
        }
        assert_eq!(steps, 15);
    }

    #[test]
    fn a_row_or_a_cell_that_cannot_be_read_is_said_and_no_part_is_shown() {
        let (d, data, p) = database(ONE_ROW);
        for point in ["sqlite.row", "sqlite.cell"] {
            let _no = crate::fault::arm(point, d.path(), 0, StorageFull);
            let why = all(data.path(), &p, "SELECT x FROM a").unwrap_err();
            assert_eq!(why, format!("SQLite said: {point} failed (test)."));
        }
        // And an error SQLite itself meets while it works out a row.
        let why = all(data.path(), &p, "SELECT abs(-9223372036854775808) FROM a").unwrap_err();
        assert!(why.contains("integer overflow"), "{why}");
    }

    #[test]
    fn a_folder_for_the_copy_that_cannot_be_made_stops_the_read() {
        let (d, data, p) = database("PRAGMA journal_mode=WAL; CREATE TABLE a(x);");
        let _no = crate::fault::arm("sqlite.snapshot", d.path(), 0, StorageFull);
        let why = all(data.path(), &p, "SELECT x FROM a").unwrap_err();
        assert!(
            why.starts_with("Galamay could not make a folder for the copy: "),
            "{why}"
        );
    }

    /// Closing the last connection takes the -wal file away, so there is
    /// only the database to copy.
    #[test]
    fn a_wal_database_without_a_wal_file_is_read_from_its_copy() {
        let (_d, data, p) = database(&format!("PRAGMA journal_mode=WAL; {ONE_ROW}"));
        let mut wal = p.clone().into_os_string();
        wal.push("-wal");
        assert!(!Path::new(&wal).exists());
        let out = all(data.path(), &p, "SELECT x FROM a").unwrap();
        assert!(out.contains("1| 1"), "{out}");
        assert!(out.contains("temporary copy"), "{out}");
    }

    #[test]
    fn a_folder_of_copies_that_cannot_be_listed_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        remove_old_snapshots(&d.path().join("none"));
        assert!(!d.path().join("none").exists());
    }

    #[test]
    fn a_text_that_grows_long_when_shown_is_cut() {
        let (_d, data, p) = database(ONE_ROW);
        // Few characters, each shown as an escape of eight.
        let text = "\u{202E}".repeat(CELL_CHARS / 2);
        let out = all(data.path(), &p, &format!("SELECT '{text}' FROM a")).unwrap();
        assert!(
            out.contains(&format!("… ({} characters)", CELL_CHARS / 2)),
            "{out}"
        );
        assert!(!out.contains('\u{202E}'));
    }

    #[test]
    fn a_column_that_is_not_there_is_an_error_and_not_a_value() {
        let c = Connection::open_in_memory().unwrap();
        let why = rows_of(&c, "SELECT 1", |r| lossy(r, 5)).unwrap_err();
        assert!(
            matches!(why, rusqlite::Error::InvalidColumnIndex(5)),
            "{why}"
        );
    }

    #[test]
    fn a_listing_stopped_in_the_middle_of_a_table_says_that_it_ran_too_long() {
        // Enough columns that SQLite looks at the clock while it lists them.
        let columns: Vec<String> = (0..1_500).map(|i| format!("c{i}")).collect();
        let (d, data, p) = database(&format!("CREATE TABLE wide({});", columns.join(",")));
        let late = crate::fault::arm("sqlite.progress", d.path(), 0, std::io::ErrorKind::TimedOut);
        let why = schema(data.path(), &p, None, QueryLimits::default()).unwrap_err();
        assert!(late.fired() > 0);
        assert_eq!(why, "The query ran longer than 5 seconds and was stopped.");
    }

    #[test]
    fn a_cell_that_is_long_only_as_shown_says_its_length() {
        let text = "\u{1}".repeat(CELL_CHARS / 2);
        let shown = cell(ValueRef::Text(text.as_bytes()));
        assert!(
            shown.ends_with(&format!("… ({} characters)", CELL_CHARS / 2)),
            "{shown}"
        );
    }

    #[test]
    fn a_schema_whose_time_is_up_is_not_passed_off_as_whole() {
        let (_d, data, p) = database(ONE_ROW);
        let none = QueryLimits {
            time: Duration::ZERO,
        };
        let said = match schema(data.path(), &p, None, none) {
            Ok(text) | Err(text) => text,
        };
        assert!(!said.contains("(1 column"), "{said}");
    }

    /// Windows takes no long path as it is, so SQLite is given the whole one,
    /// which there is only for a file that exists.
    #[cfg(windows)]
    #[test]
    fn a_long_path_to_no_file_opens_nothing() {
        let d = tempfile::tempdir().unwrap();
        let long = d.path().join("a".repeat(120)).join("b".repeat(130));
        assert!(connect(&long, OpenFlags::SQLITE_OPEN_READ_ONLY).is_err());
    }
}

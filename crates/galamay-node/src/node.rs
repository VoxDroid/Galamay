//! The node: opening, scopes, plan, execute, undo and history.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::db::{Db, TaskState};
use crate::error::NodeError;
use crate::paths::{self, display, is_within};
use crate::policy::{self, PlanResult};
use crate::tools;
use crate::types::{
    Access, Approval, Checkpoint, JournalEntry, Outcome, Planned, RecoveryReport, Remember,
    Request, Scope, Status, TaskInfo, UndoReport, Verdict,
};

/// Most calls in one batch (section 4).
pub const MAX_CALLS: usize = 50;

/// A function told about checkpoints inside operations.
pub type CheckpointHook = Arc<dyn Fn(Checkpoint) + Send + Sync>;

/// Options for [`Node::open_with`].
#[derive(Clone)]
pub struct NodeOptions {
    /// The user's home folder, for `~`. Defaults to `USERPROFILE` on Windows
    /// and `HOME` elsewhere. `None` makes `~` paths fail with a message.
    pub home: Option<PathBuf>,
    /// Treat every move as crossing volumes (copy, verify, then remove the
    /// source) even when a rename would work. Slower; it exists so the
    /// cross-volume path can be exercised on a machine with one drive.
    pub force_copy_moves: bool,
    /// Called at each [`Checkpoint`]. For tracing and crash testing.
    pub checkpoint: Option<CheckpointHook>,
}

impl Default for NodeOptions {
    fn default() -> Self {
        Self {
            home: default_home(),
            force_copy_moves: false,
            checkpoint: None,
        }
    }
}

impl fmt::Debug for NodeOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeOptions")
            .field("home", &self.home)
            .field("force_copy_moves", &self.force_copy_moves)
            .field("checkpoint", &self.checkpoint.as_ref().map(|_| "set"))
            .finish()
    }
}

fn default_home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

#[derive(Debug, Clone)]
pub(crate) struct ScopeEntry {
    /// The database row.
    pub key: i64,
    /// The folder's identity on disk (section 7 item 2); `None` matches
    /// nothing.
    pub id: Option<String>,
    /// Where the folder was last seen; for messages only, never compared to
    /// decide whether a path is inside.
    pub root: PathBuf,
    pub access: Access,
    pub added_at: i64,
}

pub(crate) struct Inner {
    pub db: Db,
    pub data_dir: PathBuf,
    /// The data folder's identity on disk.
    pub data_id: String,
    pub trash: PathBuf,
    pub blobs: PathBuf,
    pub scopes: Vec<ScopeEntry>,
    /// Granted folders seen under a new name while planning, to be stored.
    pub renamed: RefCell<Vec<(i64, PathBuf)>>,
    /// Per task, the last plan shown for each call id, with a hash of the
    /// exact request, so an approval applies only to what was shown, and what
    /// the entries the call changes were at that moment.
    pub previews: HashMap<String, HashMap<String, Preview>>,
    pub opts: NodeOptions,
}

/// What `plan` showed for one call (section 7 item 12).
#[derive(Debug, Clone)]
pub(crate) struct Preview {
    pub planned: Planned,
    pub request_hash: String,
    pub stamps: Vec<(PathBuf, policy::Stamp)>,
}

/// SHA-256 of a request's tool and arguments, with the argument names sorted
/// so the order they arrive in does not matter. Only computed for requests
/// whose arguments passed the checks (flat objects), never for rejected ones.
fn request_hash(r: &Request) -> String {
    let mut text = serde_json::to_string(&r.tool).unwrap_or_default();
    match &r.args {
        serde_json::Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            for k in keys {
                text.push('\n');
                text.push_str(&serde_json::to_string(k).unwrap_or_default());
                text.push('=');
                text.push_str(&serde_json::to_string(&m[k]).unwrap_or_default());
            }
        }
        other => {
            text.push('\n');
            text.push_str(&serde_json::to_string(other).unwrap_or_default());
        }
    }
    crate::hash::hash_bytes(text.as_bytes())
}

fn access_word(a: Access) -> &'static str {
    match a {
        Access::Read => "read-only",
        Access::ReadWrite => "read and write",
    }
}

impl Inner {
    pub(crate) fn cp(&self, c: Checkpoint) {
        if let Some(h) = &self.opts.checkpoint {
            h(c);
        }
    }
}

/// The part of Galamay that decides whether a tool call may run, runs it,
/// journals how to reverse it first, and can undo it.
///
/// All methods take `&self`; calls are serialized internally, so one `Node`
/// can be shared between threads.
pub struct Node {
    inner: Mutex<Inner>,
}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node").finish_non_exhaustive()
    }
}

fn data_err(dir: &Path, e: &std::io::Error) -> NodeError {
    NodeError::DataDir {
        path: dir.display().to_string(),
        message: crate::text::io_text(e),
    }
}

impl Node {
    /// Opens or creates the node's data folder (journal, blob store, trash)
    /// with default options, and runs recovery.
    pub fn open(data_dir: impl AsRef<Path>) -> Result<(Node, RecoveryReport), NodeError> {
        Self::open_with(data_dir, NodeOptions::default())
    }

    /// Opens or creates the data folder and runs recovery (section 8): every
    /// interrupted step is examined on disk and marked done or failed. The
    /// report says what was found.
    pub fn open_with(
        data_dir: impl AsRef<Path>,
        opts: NodeOptions,
    ) -> Result<(Node, RecoveryReport), NodeError> {
        let dir = data_dir.as_ref();
        fs::create_dir_all(dir).map_err(|e| data_err(dir, &e))?;
        let data = fs::canonicalize(dir).map_err(|e| data_err(dir, &e))?;
        if data.to_str().is_none() {
            return Err(NodeError::DataDir {
                path: dir.display().to_string(),
                message: "its path is not valid Unicode".into(),
            });
        }
        let trash = data.join("trash");
        let blobs = data.join("blobs");
        for d in [&trash, &blobs] {
            fs::create_dir_all(d).map_err(|e| data_err(d, &e))?;
        }
        let db = Db::open(&data.join("journal.db"), &display(&data))?;
        let data_id = paths::identity(&data).map_err(|e| data_err(dir, &e))?;
        let mut inner = Inner {
            db,
            data_dir: data,
            data_id,
            trash,
            blobs,
            scopes: Vec::new(),
            renamed: RefCell::new(Vec::new()),
            previews: HashMap::new(),
            opts,
        };
        inner.load_scopes()?;
        let report = inner.recover()?;
        Ok((
            Node {
                inner: Mutex::new(inner),
            },
            report,
        ))
    }

    fn lock(&self) -> Result<MutexGuard<'_, Inner>, NodeError> {
        self.inner.lock().map_err(|_| {
            NodeError::Internal(
                "an earlier operation stopped unexpectedly; restart Galamay so it can check its journal"
                    .into(),
            )
        })
    }

    /// The data folder's real location, with `/` separators.
    pub fn data_dir(&self) -> Result<String, NodeError> {
        Ok(display(&self.lock()?.data_dir))
    }

    /// Grants a folder. The folder must exist; it is stored by its real
    /// location (links followed). Granting it again changes its access.
    pub fn add_scope(&self, path: &str, access: Access) -> Result<Scope, NodeError> {
        let mut inner = self.lock()?;
        let parsed = paths::parse(path, inner.opts.home.as_deref()).map_err(NodeError::Scope)?;
        let res = paths::resolve(&parsed).map_err(NodeError::Scope)?;
        let shown = display(&res.path);
        if !res.exists() {
            return Err(NodeError::Scope(format!(
                "The folder {shown} does not exist."
            )));
        }
        if !fs::metadata(&res.path).is_ok_and(|m| m.is_dir()) {
            return Err(NodeError::Scope(format!(
                "{shown} is a file, not a folder."
            )));
        }
        if res.path.parent().is_none() {
            return Err(NodeError::Scope(format!(
                "{shown} is a whole drive. Grant a folder instead; Galamay has no setting that allows everything."
            )));
        }
        if let Some(why) = paths::sensitive_reason(&res.path) {
            return Err(NodeError::Scope(format!(
                "{shown} cannot be granted: {why}."
            )));
        }
        if is_within(&res.path, &inner.data_dir)
            || inner.inside_data_dir(&res.path).map_err(NodeError::Scope)?
        {
            return Err(NodeError::Scope(format!(
                "{shown} is inside Galamay's own data folder and cannot be granted."
            )));
        }
        let key = res
            .path
            .to_str()
            .ok_or_else(|| NodeError::Scope(format!("{shown} is not valid Unicode.")))?
            .to_string();
        let ident = paths::stable_identity(&res.path).map_err(NodeError::Scope)?;
        // A grant is never replaced or removed automatically (section 7 item
        // 2). Another grant still listed under this name belongs to a folder
        // that was moved or renamed away unseen; dropping it could make that
        // folder writable through an outer grant.
        if let Some(old) = inner.scopes.iter().find(|s| {
            s.id.as_deref() != Some(ident.as_str()) && paths::same_name(&s.root, &res.path)
        }) {
            return Err(NodeError::Scope(format!(
                "An older grant ({}) is still listed under {shown}, for a folder that has since been moved, renamed or deleted. Remove that grant first, then grant this folder.",
                access_word(old.access)
            )));
        }
        let added_at = inner.db.grant_scope(&ident, &key, access)?;
        inner.load_scopes()?;
        Ok(Scope {
            path: shown,
            access,
            added_at,
        })
    }

    /// Removes a granted folder. Returns whether it was granted.
    pub fn remove_scope(&self, path: &str) -> Result<bool, NodeError> {
        let mut inner = self.lock()?;
        let parsed = paths::parse(path, inner.opts.home.as_deref()).map_err(NodeError::Scope)?;
        let lexical = parsed
            .comps
            .iter()
            .fold(parsed.root.clone(), |acc, c| acc.join(c));
        let resolved = paths::resolve(&parsed).ok();
        // The folder as the filesystem identifies it, whatever the spelling.
        let ident = resolved
            .as_ref()
            .filter(|r| r.exists())
            .and_then(|r| paths::identity(&r.path).ok());
        let resolved = resolved.map(|r| r.path);
        // The folder there now, by identity; failing that, a grant last seen
        // under this name (its folder may have moved, or be gone).
        let mut found: Vec<ScopeEntry> = inner
            .scopes
            .iter()
            .filter(|s| ident.is_some() && s.id == ident)
            .cloned()
            .collect();
        if found.is_empty() {
            found = inner
                .scopes
                .iter()
                .filter(|s| {
                    paths::same_name(&s.root, &lexical)
                        || resolved
                            .as_ref()
                            .is_some_and(|r| paths::same_name(&s.root, r))
                })
                .cloned()
                .collect();
        }
        // No folding or guessing: removing the wrong grant is not "safe", since
        // a read-only grant nested in a read-write one would make its folder
        // writable. A grant whose folder is gone is removed by the exact name
        // it is listed under.
        for s in &found {
            inner.db.delete_scope(s.key)?;
        }
        inner
            .scopes
            .retain(|s| !found.iter().any(|f| f.key == s.key));
        Ok(!found.is_empty())
    }

    /// The granted folders, each shown where it was last seen.
    pub fn scopes(&self) -> Result<Vec<Scope>, NodeError> {
        let mut inner = self.lock()?;
        inner.apply_scope_renames()?;
        let mut v: Vec<Scope> = inner
            .scopes
            .iter()
            .map(|s| Scope {
                path: display(&s.root),
                access: s.access,
                added_at: s.added_at,
            })
            .collect();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(v)
    }

    /// Plans a batch: for each call, allowed, needs approval or blocked, with
    /// a reason, kind, reversibility, summary and effects. Changes nothing.
    /// The plan is remembered so `execute` can check that what runs is what
    /// the user approved.
    pub fn plan(&self, task: &str, requests: &[Request]) -> Result<Vec<Planned>, NodeError> {
        let mut inner = self.lock()?;
        if let Some(reason) = batch_problem(task, requests) {
            return Ok(requests
                .iter()
                .map(|r| blocked_plan(r, reason.clone()))
                .collect());
        }
        let state = inner.db.task_state(task)?;
        let mut tainted = state.tainted;
        let mut seen: HashSet<&str> = HashSet::new();
        let mut out = Vec::with_capacity(requests.len());
        let mut previews: HashMap<String, Preview> = HashMap::new();
        for r in requests {
            if !seen.insert(r.id.as_str()) {
                out.push(blocked_plan(r, duplicate_reason(&r.id)));
                continue;
            }
            let PlanResult { planned: p, action } = inner.plan_one(r, &state, tainted);
            if r.tool == "fs.read" && p.verdict == Verdict::Allowed {
                tainted = true;
            }
            if let (Some(action), true) = (action, p.verdict != Verdict::Blocked) {
                previews.insert(
                    r.id.clone(),
                    Preview {
                        planned: p.clone(),
                        request_hash: request_hash(r),
                        stamps: policy::stamps(&action),
                    },
                );
            }
            out.push(p);
        }
        if inner.previews.len() > 1000 {
            inner.previews.clear();
        }
        inner.previews.insert(task.to_string(), previews);
        inner.apply_scope_renames()?;
        Ok(out)
    }

    /// Runs a batch in order. Each call is planned again right before it
    /// runs; a call that now needs approval and has none is `denied`, and an
    /// approved call whose paths or risk changed since the preview is
    /// `blocked`. After a call that does not succeed, the rest are `skipped`.
    pub fn execute(
        &self,
        task: &str,
        requests: &[Request],
        approvals: &[Approval],
    ) -> Result<Vec<Outcome>, NodeError> {
        let mut inner = self.lock()?;
        if let Some(reason) = batch_problem(task, requests) {
            return Ok(requests
                .iter()
                .map(|r| outcome(r, Status::Blocked, reason.clone(), None))
                .collect());
        }
        let previews = inner.previews.get(task).cloned().unwrap_or_default();
        let mut written: HashSet<PathBuf> = HashSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stop: Option<String> = None;
        let mut out = Vec::with_capacity(requests.len());
        for r in requests {
            if let Some(failed) = &stop {
                out.push(outcome(
                    r,
                    Status::Skipped,
                    format!("Not run, because call {failed} did not succeed."),
                    None,
                ));
                continue;
            }
            let o = if seen.insert(r.id.as_str()) {
                inner.execute_one(task, r, approvals, previews.get(&r.id), &mut written)
            } else {
                outcome(r, Status::Blocked, duplicate_reason(&r.id), None)
            };
            if o.status != Status::Ok {
                stop = Some(crate::text::quote(&r.id, 32));
            }
            out.push(o);
        }
        inner.apply_scope_renames()?;
        Ok(out)
    }

    /// Undoes a task's steps from newest to oldest, or one step. Each step is
    /// checked first; a step whose files changed since is left alone and
    /// reported.
    pub fn undo(&self, task: &str, step: Option<u32>) -> Result<UndoReport, NodeError> {
        self.lock()?.undo(task, step)
    }

    /// Every task the journal knows, newest first.
    pub fn tasks(&self) -> Result<Vec<TaskInfo>, NodeError> {
        self.lock()?.db.tasks()
    }

    /// One task's journal rows, in step order.
    pub fn journal(&self, task: &str) -> Result<Vec<JournalEntry>, NodeError> {
        let inner = self.lock()?;
        if !inner.db.task_exists(task)? {
            return Err(NodeError::UnknownTask(crate::text::quote(task, 64)));
        }
        Ok(inner
            .db
            .task_rows(task)?
            .into_iter()
            .map(|r| JournalEntry {
                step: r.step,
                call_id: r.call_id,
                tool: r.tool,
                status: r.status,
                summary: r.summary,
                paths: r
                    .record
                    .paths()
                    .into_iter()
                    .map(|p| display(Path::new(p)))
                    .collect(),
                note: r.note,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect())
    }
}

fn duplicate_reason(id: &str) -> String {
    format!(
        "Another call in this batch already uses the id `{}`. Each call needs its own id.",
        crate::text::quote(id, 32)
    )
}

fn batch_problem(task: &str, requests: &[Request]) -> Option<String> {
    if let Err(e) = tools::check_task_id(task) {
        return Some(e);
    }
    if requests.len() > MAX_CALLS {
        return Some(format!(
            "A batch may hold at most {MAX_CALLS} calls, and this one has {}. Nothing was run.",
            requests.len()
        ));
    }
    None
}

fn blocked_plan(r: &Request, reason: String) -> Planned {
    Planned {
        call_id: r.id.clone(),
        tool: r.tool.clone(),
        verdict: Verdict::Blocked,
        reason,
        kind: None,
        reversible: false,
        summary: crate::text::quote(&r.tool, 32),
        effects: Vec::new(),
    }
}

pub(crate) fn outcome(r: &Request, status: Status, body: String, step: Option<u32>) -> Outcome {
    Outcome {
        call_id: r.id.clone(),
        tool: r.tool.clone(),
        status,
        body,
        step,
    }
}

impl Inner {
    /// Loads the granted folders. Rows from an older format have no identity
    /// yet: their stored path is resolved once, and a folder found there
    /// gives the row its identity; a row whose folder is not found (or is now
    /// a link) stays stored and matches nothing.
    fn load_scopes(&mut self) -> Result<(), NodeError> {
        let mut rows = self.db.scopes()?;
        if rows.iter().any(|r| r.ident.is_none()) {
            for r in rows.iter().filter(|r| r.ident.is_none()) {
                let p = PathBuf::from(&r.path);
                let real_dir = fs::symlink_metadata(&p)
                    .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
                match paths::identity(&p) {
                    Ok(id) if real_dir && p.is_absolute() => {
                        self.db.set_scope_ident(r.key, &id)?;
                    }
                    _ => self.db.set_scope_unresolved(r.key)?,
                }
            }
            rows = self.db.scopes()?;
        }
        self.scopes = rows
            .into_iter()
            .map(|r| ScopeEntry {
                key: r.key,
                id: r.ident.filter(|i| !i.starts_with(crate::db::UNRESOLVED)),
                root: PathBuf::from(r.path),
                access: r.access,
                added_at: r.added_at,
            })
            .collect();
        Ok(())
    }

    /// Whether `path` or one of its existing parent folders is Galamay's data
    /// folder, by identity on disk.
    /// Whether `path` or one of its existing parent folders is Galamay's data
    /// folder, by identity on disk. A parent that cannot be checked is an
    /// error (the caller blocks), never a "no".
    pub(crate) fn inside_data_dir(&self, path: &Path) -> Result<bool, String> {
        let mut inside = false;
        paths::walk_folders(path, |_, id| {
            inside = id == self.data_id;
            inside
        })
        .map_err(|e| self.unchecked(path, &e))?;
        Ok(inside)
    }

    fn unchecked(&self, path: &Path, e: &std::io::Error) -> String {
        format!(
            "Galamay could not read the identity of {} or a folder above it ({}), so it cannot tell which granted folder it is in. Nothing was changed.",
            display(path),
            crate::text::io_text(e)
        )
    }

    /// The scope that governs `path` (section 7 item 2): walking up from the
    /// deepest existing folder, the first one whose identity on disk is a
    /// granted folder. Returns its index and where it is now. A folder on the
    /// way whose identity cannot be read, or a granted folder reached through
    /// another volume than the one it was granted on (see
    /// [`paths::volume_of`]), is an error: the walk never goes past it to let
    /// an outer grant decide.
    pub(crate) fn scope_of(&self, path: &Path) -> Result<Option<(usize, PathBuf)>, String> {
        if self.scopes.iter().all(|s| s.id.is_none()) {
            return Ok(None);
        }
        let volume = paths::volume_of(path);
        let mut found: Option<Result<(usize, PathBuf), String>> = None;
        paths::walk_folders(path, |a, id| {
            let Some(i) = self
                .scopes
                .iter()
                .position(|s| s.id.as_deref() == Some(id))
            else {
                return false;
            };
            found = Some(if paths::volume_of(&self.scopes[i].root) == volume {
                Ok((i, a.to_path_buf()))
            } else {
                Err(format!(
                    "{} is a granted folder reached another way than the one it was granted through ({}). Use the path it was granted under.",
                    display(a),
                    display(&self.scopes[i].root)
                ))
            });
            true
        })
        .map_err(|e| self.unchecked(path, &e))?;
        match found {
            None => Ok(None),
            Some(Err(why)) => Err(why),
            Some(Ok((i, a))) => {
                if self.scopes[i].root != a {
                    self.renamed
                        .borrow_mut()
                        .push((self.scopes[i].key, a.clone()));
                }
                Ok(Some((i, a)))
            }
        }
    }

    /// Stores the new names of granted folders seen while planning.
    pub(crate) fn apply_scope_renames(&mut self) -> Result<(), NodeError> {
        let seen: Vec<(i64, PathBuf)> = self.renamed.borrow_mut().drain(..).collect();
        for (key, path) in seen {
            if let Some(s) = self.scopes.iter_mut().find(|s| s.key == key) {
                if s.root != path {
                    if let Some(p) = path.to_str() {
                        self.db.set_scope_path(key, p)?;
                        s.root = path;
                    }
                }
            }
        }
        Ok(())
    }

    fn execute_one(
        &mut self,
        task: &str,
        r: &Request,
        approvals: &[Approval],
        preview: Option<&Preview>,
        written: &mut HashSet<PathBuf>,
    ) -> Outcome {
        let state: TaskState = match self.db.task_state(task) {
            Ok(s) => s,
            Err(e) => {
                return outcome(r, Status::Error, format!("Nothing was run: {e}"), None);
            }
        };
        let PlanResult { planned, action } = self.plan_one(r, &state, state.tainted);
        let Some(action) = action else {
            return outcome(r, Status::Blocked, planned.reason, None);
        };
        // Section 7 item 12: an approval counts only for the exact request
        // that was previewed, and only while what it changes is what the
        // preview showed.
        let previewed = preview.filter(|p| p.request_hash == request_hash(r));
        if let Some(p) = previewed {
            if planned.verdict != Verdict::Blocked {
                if let Err(why) = policy::check_stamps(&p.stamps, written) {
                    return outcome(r, Status::Blocked, why, None);
                }
            }
        }
        let mut changes = policy::changed_entries(&action);
        changes.extend(policy::made_entries(&action));
        let o = match planned.verdict {
            Verdict::Blocked => outcome(r, Status::Blocked, planned.reason, None),
            Verdict::Allowed => self.run(task, r, &planned, action),
            Verdict::NeedsApproval => {
                let Some(a) = approvals.iter().find(|a| a.call_id == r.id) else {
                    return outcome(
                        r,
                        Status::Denied,
                        format!(
                            "This call needs the user's approval ({}) and was not approved. Nothing was changed.",
                            planned.reason.trim_end_matches('.')
                        ),
                        None,
                    );
                };
                if !a.allow {
                    return outcome(
                        r,
                        Status::Denied,
                        "The user did not approve this call. Nothing was changed.".into(),
                        None,
                    );
                }
                match previewed {
                    Some(p) if policy::matches_preview(&p.planned, &planned) => {}
                    Some(_) => {
                        return outcome(
                            r,
                            Status::Blocked,
                            format!(
                                "This call no longer does what the user approved (it would now: {}). Nothing was changed; ask again.",
                                planned.summary
                            ),
                            None,
                        );
                    }
                    None => {
                        return outcome(
                            r,
                            Status::Denied,
                            "This exact call was not shown to the user, so the approval does not count for it. Nothing was changed."
                                .into(),
                            None,
                        );
                    }
                }
                if a.remember == Remember::Task {
                    if let Err(e) = self.db.remember(task, &r.tool) {
                        return outcome(r, Status::Error, format!("Nothing was run: {e}"), None);
                    }
                }
                self.run(task, r, &planned, action)
            }
        };
        if o.status == Status::Ok {
            written.extend(changes);
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Request, Verdict};

    fn write_call(path: &Path) -> Request {
        Request::new(
            "c1",
            "fs.write",
            serde_json::json!({"path": path.to_string_lossy().replace('\\', "/"), "content": "x"}),
        )
    }

    #[test]
    fn a_parent_whose_identity_cannot_be_read_blocks_the_call_instead_of_letting_an_outer_grant_decide()
     {
        let tmp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        let base = PathBuf::from(display_raw_for_test(&base));
        let outer = base.join("outer");
        let inner = outer.join("inner");
        fs::create_dir_all(inner.join("deeper")).unwrap();
        let (node, _) = Node::open(base.join("data")).unwrap();
        node.add_scope(&display(&outer), Access::ReadWrite).unwrap();
        node.add_scope(&display(&inner), Access::Read).unwrap();
        let target = inner.join("deeper").join("a.txt");
        let p = node.plan("t", &[write_call(&target)]).unwrap();
        assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].reason);

        // The read-only folder can no longer be identified: the outer
        // read-write grant must not decide in its place.
        paths::test_hook::fail_under(Some(fs::canonicalize(&inner).unwrap()));
        let p = node.plan("t", &[write_call(&target)]);
        paths::test_hook::fail_under(None);
        let p = p.unwrap();
        assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].reason);
        assert!(
            p[0].reason.contains("could not read the identity"),
            "{}",
            p[0].reason
        );

        // The same when only a folder below the grant cannot be identified.
        paths::test_hook::fail_under(Some(fs::canonicalize(inner.join("deeper")).unwrap()));
        let p = node.plan("t", &[write_call(&outer.join("b.txt"))]);
        let q = node.plan("t", &[write_call(&inner.join("deeper").join("c.txt"))]);
        paths::test_hook::fail_under(None);
        assert_eq!(p.unwrap()[0].verdict, Verdict::NeedsApproval);
        assert_eq!(q.unwrap()[0].verdict, Verdict::Blocked);

        // A folder that cannot be identified cannot be deleted or moved as a
        // whole either (it could be a granted folder).
        fs::create_dir_all(outer.join("box").join("sub")).unwrap();
        paths::test_hook::fail_under(Some(
            fs::canonicalize(outer.join("box").join("sub")).unwrap(),
        ));
        let del = Request::new(
            "c1",
            "fs.delete",
            serde_json::json!({"path": display(&outer.join("box"))}),
        );
        let p = node.plan("t", &[del]);
        paths::test_hook::fail_under(None);
        assert_eq!(p.unwrap()[0].verdict, Verdict::Blocked);
    }

    fn display_raw_for_test(p: &Path) -> String {
        paths::display_raw(p)
    }
}

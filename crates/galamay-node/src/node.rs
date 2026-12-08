//! The node: opening, scopes, plan, execute, undo and history.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::db::{Db, TaskState};
use crate::error::NodeError;
use crate::paths::{self, display, is_within, same_path};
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
    pub root: PathBuf,
    pub access: Access,
    pub added_at: i64,
}

pub(crate) struct Inner {
    pub db: Db,
    pub data_dir: PathBuf,
    pub trash: PathBuf,
    pub blobs: PathBuf,
    pub scopes: Vec<ScopeEntry>,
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
        let mut inner = Inner {
            db,
            data_dir: data,
            trash,
            blobs,
            scopes: Vec::new(),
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
        if is_within(&res.path, &inner.data_dir) {
            return Err(NodeError::Scope(format!(
                "{shown} is inside Galamay's own data folder and cannot be granted."
            )));
        }
        let key = res
            .path
            .to_str()
            .ok_or_else(|| NodeError::Scope(format!("{shown} is not valid Unicode.")))?
            .to_string();
        let added_at = inner.db.upsert_scope(&key, access)?;
        inner.scopes.retain(|s| s.root != res.path);
        inner.scopes.push(ScopeEntry {
            root: res.path.clone(),
            access,
            added_at,
        });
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
        let gone = resolved.as_ref().is_none_or(|r| !r.exists());
        let resolved = resolved.map(|r| r.path);
        let mut found: Vec<ScopeEntry> = inner
            .scopes
            .iter()
            .filter(|s| {
                same_path(&s.root, &lexical)
                    || resolved.as_ref().is_some_and(|r| same_path(&s.root, r))
            })
            .cloned()
            .collect();
        if found.is_empty() && gone {
            // The folder no longer exists, so the filesystem cannot say how it
            // was spelled. Removing a grant is the safe direction, so any
            // spelling that differs only in case is accepted here.
            let folded = |p: &Path| -> Vec<String> {
                p.components()
                    .map(|c| paths::fold(&c.as_os_str().to_string_lossy()))
                    .collect()
            };
            let want: Vec<Vec<String>> = std::iter::once(folded(&lexical))
                .chain(resolved.as_deref().map(folded))
                .collect();
            found = inner
                .scopes
                .iter()
                .filter(|s| want.contains(&folded(&s.root)))
                .cloned()
                .collect();
        }
        for s in &found {
            if let Some(k) = s.root.to_str() {
                inner.db.delete_scope(k)?;
            }
        }
        inner
            .scopes
            .retain(|s| !found.iter().any(|f| f.root == s.root));
        Ok(!found.is_empty())
    }

    /// The granted folders.
    pub fn scopes(&self) -> Result<Vec<Scope>, NodeError> {
        let inner = self.lock()?;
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
    fn load_scopes(&mut self) -> Result<(), NodeError> {
        self.scopes = self
            .db
            .scopes()?
            .into_iter()
            .map(|(p, access, added_at)| ScopeEntry {
                root: PathBuf::from(p),
                access,
                added_at,
            })
            .collect();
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
        let changes = policy::changed_entries(&action);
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

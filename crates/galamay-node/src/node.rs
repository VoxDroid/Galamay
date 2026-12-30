//! The node: opening, scopes, plan, execute, undo and history.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::db::{Db, TaskState};
use crate::error::NodeError;
use crate::paths::{self, display, display_full, is_within};
use crate::policy::{self, PlanResult};
use crate::tools;
use crate::types::{
    Access, AccessAfter, AllowedBy, Approval, Checkpoint, JournalEntry, Kind, OpenRun, Outcome,
    Planned, RecoveryReport, Remember, RemovalChange, Request, RunEnd, RunStart, Scope,
    ScopeRemoval, Status, StepStatus, TaskInfo, UndoReport, Verdict,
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
    /// Runs git for the git tools (section 6, "Git"); the node never starts
    /// a program itself. `None`: the git tools are blocked with a reason.
    pub git: Option<crate::git::GitRunner>,
    /// A new read and write grant, and a raise from read only to read and
    /// write, has commands on (section 6, "Commands"). A folder granted
    /// again with the access it has keeps what the user chose, and no grant
    /// changes until it is granted again. Off in the library; the desktop
    /// app sets it.
    pub commands_with_write: bool,
}

impl Default for NodeOptions {
    fn default() -> Self {
        Self {
            home: default_home(),
            force_copy_moves: false,
            checkpoint: None,
            git: None,
            commands_with_write: false,
        }
    }
}

impl fmt::Debug for NodeOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeOptions")
            .field("home", &self.home)
            .field("force_copy_moves", &self.force_copy_moves)
            .field("checkpoint", &self.checkpoint.as_ref().map(|_| "set"))
            .field("git", &self.git.as_ref().map(|_| "set"))
            .field("commands_with_write", &self.commands_with_write)
            .finish()
    }
}

fn default_home() -> Option<PathBuf> {
    home_on(cfg!(windows), |name| std::env::var_os(name))
}

/// The home folder a system that is Windows or not names in its environment.
fn home_on(windows: bool, var: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    var(if windows { "USERPROFILE" } else { "HOME" })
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
    /// Whether commands are on (section 7 item 15).
    pub commands: bool,
}

pub(crate) struct Inner {
    /// Whether Galamay runs with administrator rights, as the engine found
    /// out; until it says, commands are refused (fail closed).
    pub elevated: bool,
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
    /// Who let the call now running go ahead, for its journal row.
    pub allowing: Option<AllowedBy>,
    /// Steps that were undone while the journal could not take it, with the
    /// note of each. It is written before anything else is changed.
    pub reversed: Vec<(crate::db::Row, Option<String>)>,
    /// The chat of each task, as the engine last told it, for its journal
    /// rows.
    pub chats: ChatMap,
    /// What each chat last saw of each file (section 6, "Files that changed
    /// since the AI read them").
    pub seen: Arc<crate::seen::Seen>,
    /// Commands journaled by the `execute` now running, for the engine.
    pub run_starts: Vec<crate::types::RunStart>,
    /// The tools of connected servers the engine registered.
    pub external: Vec<crate::types::ExternalTool>,
    /// Server calls journaled in the current `execute`, for the engine.
    pub external_starts: Vec<crate::types::ExternalStart>,
    /// Files the call now running brings for the chat.
    pub cur_files: RefCell<Vec<crate::types::OutFile>>,
    /// Files brought by finished calls, by call id, until the engine takes
    /// them ([`Node::take_files`]).
    pub out_files: Vec<(String, Vec<crate::types::OutFile>)>,
    /// The skill folders in the data folder that tools may read (never
    /// write): each a real path directly under `<data folder>/skills`.
    pub skill_roots: Vec<PathBuf>,
    /// Servers the user set to Block: their tools are not registered, and a
    /// call of one says why it is refused.
    pub blocked_servers: Vec<String>,
    /// Connected servers that wait for the user to sign in.
    pub signin_servers: Vec<String>,
    /// The connected servers that are not reached now.
    pub failed_servers: Vec<String>,
    /// What the user set for the web tools.
    pub web: crate::web::WebPolicy,
    /// Which extra tools the user switched on.
    pub extras: galamay_protocol::extras::ExtraTools,
}

/// What `plan` showed for one call (section 7 item 12).
#[derive(Debug, Clone)]
pub(crate) struct Preview {
    pub planned: Planned,
    pub request_hash: String,
    pub stamps: Vec<(PathBuf, policy::Stamp)>,
    /// The real paths behind the effects shown (`policy::effect_paths`);
    /// the shown ones may be shortened.
    pub paths: Vec<PathBuf>,
}

/// SHA-256 of a request's tool and arguments, with the argument names sorted
/// so the order they arrive in does not matter. Only computed for requests
/// whose arguments passed the checks (flat objects), never for rejected ones.
fn request_hash(r: &Request) -> String {
    let mut text = serde_json::to_string(&r.tool).unwrap_or_default();
    if let Some(c) = &r.context {
        text.push_str(&format!("\n{c:?}"));
    }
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

/// What removing a grant by a name does (see [`Node::remove_scope`]).
#[derive(Debug, Clone)]
pub(crate) enum RemovalStep {
    /// The grant is removed. `now` is where its folder is, if known.
    Delete {
        grant: ScopeEntry,
        now: Option<PathBuf>,
    },
    /// The name was out of date: the grant's folder is at `now`, and only
    /// the list changes.
    Relist { grant: ScopeEntry, now: PathBuf },
}

/// How many entries the search for a moved granted folder looks at, in all.
const FIND_LIMIT: usize = 100_000;

/// What an outer grant of `access` at `at` leaves Galamay in a folder.
fn after_of(access: Access, at: &Path) -> AccessAfter {
    let through = display_full(at);
    match access {
        Access::Read => AccessAfter::Read { through },
        Access::ReadWrite => AccessAfter::ReadWrite { through },
    }
}

/// A [`ScopeRemoval`] from its parts, with the sentence for a path that
/// names no grant.
fn removal_report(path: &str, parts: Vec<(RemovalChange, String)>, done: bool) -> ScopeRemoval {
    if parts.is_empty() {
        let shown = display(Path::new(path));
        return ScopeRemoval {
            changes: Vec::new(),
            message: if done {
                format!("{shown} was not a granted folder, so nothing changed.")
            } else {
                format!("{shown} is not a granted folder; removing it changes nothing.")
            },
        };
    }
    let (changes, sentences): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
    ScopeRemoval {
        changes,
        message: sentences.join(" "),
    }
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
    /// The chat of each task, shared with `Inner` and locked only briefly,
    /// so the engine can set it while a long change holds the node.
    chats: ChatMap,
    /// What each chat last saw of each file, shared with `Inner`.
    seen: Arc<crate::seen::Seen>,
    /// The user's hooks, which the engine gives once; asked before a call
    /// runs, with the node's lock given up.
    hooks: Mutex<Option<Arc<dyn crate::hooks::CallHooks>>>,
}

/// The chat of each task, as the engine last told it.
pub(crate) type ChatMap = std::sync::Arc<Mutex<HashMap<String, galamay_protocol::wire::ChatLabel>>>;

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node").finish_non_exhaustive()
    }
}

fn data_err(dir: &Path, e: &std::io::Error) -> NodeError {
    NodeError::DataDir {
        path: display(dir),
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
        mut opts: NodeOptions,
    ) -> Result<(Node, RecoveryReport), NodeError> {
        // A home folder given by a short (8.3) name is used in its full form.
        opts.home = opts.home.map(|h| paths::full_form(&h));
        let dir = data_dir.as_ref();
        let data = fs::create_dir_all(dir)
            .and_then(|()| fs::canonicalize(dir))
            .map_err(|e| data_err(dir, &e))?;
        if data.to_str().is_none() {
            return Err(NodeError::DataDir {
                path: display(dir),
                message: "its path is not valid Unicode".into(),
            });
        }
        let trash = data.join("trash");
        let blobs = data.join("blobs");
        for d in [&trash, &blobs, &data.join("notes")] {
            fs::create_dir_all(d).map_err(|e| data_err(d, &e))?;
        }
        // The folder may lie inside a repository (a portable copy does, when it is
        // unpacked there): git then leaves all of it out, this file included.
        let ignore = data.join(".gitignore");
        if !ignore.exists() {
            fs::write(&ignore, "*\n").map_err(|e| data_err(&ignore, &e))?;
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
            allowing: None,
            reversed: Vec::new(),
            chats: ChatMap::default(),
            seen: Arc::default(),
            run_starts: Vec::new(),
            external: Vec::new(),
            external_starts: Vec::new(),
            cur_files: RefCell::new(Vec::new()),
            out_files: Vec::new(),
            skill_roots: Vec::new(),
            blocked_servers: Vec::new(),
            signin_servers: Vec::new(),
            failed_servers: Vec::new(),
            web: crate::web::WebPolicy::default(),
            extras: galamay_protocol::extras::ExtraTools::default(),
            elevated: true,
        };
        inner.load_scopes()?;
        let report = inner.recover()?;
        Ok((
            Node {
                chats: inner.chats.clone(),
                seen: inner.seen.clone(),
                hooks: Mutex::new(None),
                inner: Mutex::new(inner),
            },
            report,
        ))
    }

    pub(crate) fn lock(&self) -> Result<MutexGuard<'_, Inner>, NodeError> {
        self.inner.lock().map_err(|_| {
            NodeError::Internal(
                "an earlier operation stopped unexpectedly; restart Galamay so it can check its journal"
                    .into(),
            )
        })
    }

    /// The data folder's real location, with `/` separators.
    pub fn data_dir(&self) -> Result<String, NodeError> {
        Ok(display_full(&self.lock()?.data_dir))
    }

    /// The real location of a file or folder a watch may look at (the rules
    /// of a read: inside a granted folder, not protected, not a link), or
    /// the reason it may not. The engine asks again on every look, so a
    /// grant that was removed ends the watch.
    pub fn watch_root(&self, path: &str) -> Result<std::path::PathBuf, String> {
        let inner = self.lock().map_err(|e| e.to_string())?;
        inner.watch_root(path)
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
        let (key, ident) = res
            .path
            .to_str()
            .map(str::to_string)
            .ok_or(format!("{shown} is not valid Unicode."))
            .and_then(|key| {
                paths::check_grantable_volume(&res.path)
                    .and_then(|()| paths::stable_identity(&res.path))
                    .map(|ident| (key, ident))
            })
            .map_err(NodeError::Scope)?;
        // A grant is never replaced or removed automatically (section 7 item
        // 2). Another grant still listed under this name belongs to a folder
        // that was moved or renamed away unseen; dropping it could make that
        // folder writable through an outer grant.
        if let Some(old) = inner
            .scopes
            .iter()
            .find(|s| {
                s.id.as_deref() != Some(ident.as_str()) && paths::same_name(&s.root, &res.path)
            })
            .cloned()
        {
            return Err(NodeError::Scope(inner.older_grant_refusal(&old, &shown)));
        }
        let commands = inner.opts.commands_with_write;
        let added_at = inner.db.grant_scope(&ident, &key, access, commands)?;
        inner.load_scopes()?;
        let commands = inner
            .scopes
            .iter()
            .any(|s| s.id.as_deref() == Some(ident.as_str()) && s.commands);
        Ok(Scope {
            path: display_full(&res.path),
            access,
            added_at,
            commands,
        })
    }

    /// Removes a granted folder. Returns whether it was granted.
    ///
    /// The folder at `path` is found by its identity. Failing that, a grant
    /// listed under exactly that name is meant: if its folder can still be
    /// found inside the granted folders under another name, only the list is
    /// corrected (the folder keeps its grant, now listed where it is);
    /// otherwise the grant is removed. Call [`Node::scope_removal`] first
    /// to show the user what removing it would change, and use
    /// [`Node::remove_scope_report`] to learn what is true afterwards.
    pub fn remove_scope(&self, path: &str) -> Result<bool, NodeError> {
        Ok(!self.remove_scope_report(path)?.changes.is_empty())
    }

    /// What [`Node::remove_scope`] would change for `path`, for the user to
    /// read before confirming (section 7 item 2): for each grant the path
    /// names, whether it would be removed or only listed where its folder
    /// is now, and what Galamay could still do in that folder through
    /// another grant. Notably, removing a read-only grant inside a read and
    /// write one makes the folder writable, and this says so. Changes
    /// nothing.
    pub fn scope_removal(&self, path: &str) -> Result<ScopeRemoval, NodeError> {
        let inner = self.lock()?;
        let steps = inner.plan_scope_removal(path)?;
        let parts: Vec<(RemovalChange, String)> = steps
            .iter()
            .map(|s| inner.removal_change(s, false))
            .collect();
        Ok(removal_report(path, parts, false))
    }

    /// Removes a grant as [`Node::remove_scope`] does, and reports what is
    /// true now: what Galamay may still do in each folder concerned, read
    /// from the grants as they are after the removal.
    pub fn remove_scope_report(&self, path: &str) -> Result<ScopeRemoval, NodeError> {
        let mut inner = self.lock()?;
        let steps = inner.plan_scope_removal(path)?;
        for step in &steps {
            match step {
                RemovalStep::Delete { grant, .. } => {
                    inner.db.delete_scope(grant.key)?;
                }
                RemovalStep::Relist { grant, now } => {
                    if let Some(p) = now.to_str() {
                        inner.db.set_scope_path(grant.key, p)?;
                    }
                }
            }
        }
        inner.load_scopes()?;
        let parts: Vec<(RemovalChange, String)> = steps
            .iter()
            .map(|s| inner.removal_change(s, true))
            .collect();
        inner.apply_scope_renames()?;
        Ok(removal_report(path, parts, true))
    }

    /// What [`Node::remove_scope`] would change for `path`, in plain words,
    /// for the user to read before confirming; `None` when it would simply
    /// remove the grant (or find none). Notably it warns when the grant is
    /// read-only and removing it would make its folder writable through an
    /// outer read and write grant. Changes nothing.
    pub fn scope_removal_notice(&self, path: &str) -> Result<Option<String>, NodeError> {
        let inner = self.lock()?;
        let steps = inner.plan_scope_removal(path)?;
        let notes: Vec<String> = steps.iter().filter_map(|s| inner.removal_note(s)).collect();
        Ok(if notes.is_empty() {
            None
        } else {
            Some(notes.join(" "))
        })
    }
    /// The grant of the very folder `path` names, however it is spelled: the
    /// folder's identity decides, as for every grant (section 7 item 2).
    /// `None` when that folder has no grant of its own, or cannot be read.
    pub fn listed_scope(&self, path: &str) -> Option<Scope> {
        let inner = self.lock().ok()?;
        let ident = paths::parse(path, inner.opts.home.as_deref())
            .and_then(|parsed| paths::resolve(&parsed))
            .and_then(|res| paths::stable_identity(&res.path))
            .ok()?;
        inner
            .scopes
            .iter()
            .find(|s| s.id.as_deref() == Some(ident.as_str()))
            .map(|s| Scope {
                path: display_full(&s.root),
                access: s.access,
                added_at: s.added_at,
                commands: s.commands,
            })
    }

    /// The granted folders, each shown where it was last seen.
    pub fn scopes(&self) -> Result<Vec<Scope>, NodeError> {
        let mut inner = self.lock()?;
        inner.apply_scope_renames()?;
        crate::fault::at("node.scopes", &inner.data_dir)
            .map_err(|e| data_err(&inner.data_dir, &e))?;
        let mut v: Vec<Scope> = inner
            .scopes
            .iter()
            .map(|s| Scope {
                path: display_full(&s.root),
                access: s.access,
                added_at: s.added_at,
                commands: s.commands,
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
        let mut changed: HashSet<PathBuf> = HashSet::new();
        for r in requests {
            if !seen.insert(r.id.as_str()) {
                out.push(blocked_plan(r, duplicate_reason(&r.id)));
                continue;
            }
            let PlanResult { planned: p, action } = inner.plan_one(r, &state, tainted);
            let (mut p, action) = match builds_on(r, action.as_ref(), &changed) {
                Some(why) => (blocked_plan(r, why), None),
                None => (p, action),
            };
            p.tainted = tainted;
            if tools::taints(&r.tool) && p.verdict == Verdict::Allowed {
                tainted = true;
            }
            if let (Some(action), true) = (action, p.verdict != Verdict::Blocked) {
                changed.extend(policy::changed_entries(&action));
                // One walk gives the stamp of a folder and what the approval
                // shows of it.
                let (stamps, contents) = policy::stamps_and_contents(&action);
                if let Some(c) = &contents {
                    p.summary = format!("{}. {}", p.summary, policy::contents_words(c));
                    policy::bound_text(&mut p);
                }
                p.contents = contents;
                previews.insert(
                    r.id.clone(),
                    Preview {
                        planned: p.clone(),
                        request_hash: request_hash(r),
                        stamps,
                        paths: policy::effect_paths(&action),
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
        inner.cp(Checkpoint::Planned);
        Ok(out)
    }

    /// Runs a batch in order. Each call is planned again right before it
    /// runs; a call that now needs approval and has none is `denied`, and an
    /// approved call whose paths or risk changed since the preview is
    /// `blocked`. A call the user denied is `denied` whatever its verdict
    /// now, and a call that was offered for approval runs only with its own
    /// allow (section 7 item 12). `remember: task` is kept only for a call
    /// that creates something (section 7 item 7). After a change that does
    /// not succeed, the changes after it are `skipped`; reads still run, and
    /// a read that fails stops nothing (section 9).
    pub fn execute(
        &self,
        task: &str,
        requests: &[Request],
        approvals: &[Approval],
    ) -> Result<Vec<Outcome>, NodeError> {
        self.execute_inner(task, requests, approvals, false)
    }

    /// Runs the node's part of one `proc.run` call as `execute` does
    /// (approval, the checks of section 7 item 12, the journal row) and
    /// returns what the engine must start. The row stays `pending` until
    /// [`Node::run_started`] or [`Node::run_not_started`].
    pub fn execute_run(
        &self,
        task: &str,
        request: &Request,
        approvals: &[Approval],
    ) -> Result<(Outcome, Option<RunStart>), NodeError> {
        if request.tool != "proc.run" {
            return Err(NodeError::Invalid("execute_run runs proc.run only".into()));
        }
        let mut out = self.execute_inner(task, std::slice::from_ref(request), approvals, true)?;
        self.lock().and_then(|mut inner| {
            let start = inner.run_starts.pop();
            out.pop()
                .map(|o| (o, start))
                .ok_or(NodeError::Invalid("no outcome".into()))
        })
    }

    /// Runs the node's part of a `proc.run` the user asked for by a click in
    /// the desktop app (the Restart of a process): the same plan and checks
    /// as for the AI's call, with the click as the approval, and a journal
    /// row in `task`. It plans and runs in one step and does not touch the
    /// previews of a batch that waits for an answer in the same task. A call
    /// the checks block gives the reason as the outcome's body.
    pub fn execute_run_by_user(
        &self,
        task: &str,
        request: &Request,
    ) -> Result<(Outcome, Option<RunStart>), NodeError> {
        if request.tool != "proc.run" {
            return Err(NodeError::Invalid("only proc.run is run this way".into()));
        }
        let mut inner = self.lock()?;
        inner.run_starts.clear();
        if let Some(reason) = batch_problem(task, std::slice::from_ref(request)) {
            return Ok((outcome(request, Status::Blocked, reason, None), None));
        }
        let state = inner.db.task_state(task)?;
        let PlanResult { planned: p, action } = inner.plan_one(request, &state, state.tainted);
        let Some(action) = action.filter(|_| p.verdict != Verdict::Blocked) else {
            return Ok((outcome(request, Status::Blocked, p.reason, None), None));
        };
        let (stamps, _) = policy::stamps_and_contents(&action);
        let preview = Preview {
            planned: p,
            request_hash: request_hash(request),
            stamps,
            paths: policy::effect_paths(&action),
        };
        let approvals = [Approval::allow_once(request.id.clone())];
        let mut written = HashSet::new();
        let o = inner.execute_one(task, request, &approvals, Some(&preview), &mut written);
        inner.apply_scope_renames()?;
        let start = inner.run_starts.pop();
        Ok((o, start))
    }

    /// Runs a call of a connected server's tool up to the point where the
    /// engine sends it: approval, the check against its preview and the
    /// journal row. The row stays `pending` until [`Node::external_ended`].
    pub fn execute_external(
        &self,
        task: &str,
        request: &Request,
        approvals: &[Approval],
    ) -> Result<(Outcome, Option<crate::types::ExternalStart>), NodeError> {
        if !request
            .tool
            .starts_with(galamay_protocol::tools::SERVER_TOOL_PREFIX)
            && !crate::web::is_web_tool(&request.tool)
        {
            return Err(NodeError::Invalid(
                "execute_external runs tools of connected servers and the web tools only".into(),
            ));
        }
        let mut out = self.execute_inner(task, std::slice::from_ref(request), approvals, true)?;
        self.lock().and_then(|mut inner| {
            let start = inner.external_starts.pop();
            out.pop()
                .map(|o| (o, start))
                .ok_or(NodeError::Invalid("no outcome".into()))
        })
    }

    /// The notes kept for each granted folder that has any, with the
    /// folder's path as shown: for the start of a new chat (section 6,
    /// "Folder notes"). Each text is cut at the most notes may hold. A
    /// notes file that cannot be read is left out.
    pub fn folder_notes(&self) -> Vec<(String, String)> {
        let Ok(inner) = self.lock() else {
            return Vec::new();
        };
        inner
            .scopes
            .iter()
            .filter_map(|s| {
                let bytes = fs::read(inner.notes_file(&s.root)).ok()?;
                let text: String = String::from_utf8_lossy(&bytes)
                    .chars()
                    .take(crate::tools::NOTES_MAX)
                    .collect();
                (!text.trim().is_empty()).then(|| (display(&s.root), text))
            })
            .collect()
    }

    /// The files the finished call `call_id` brought for the chat, once: the
    /// image an `fs.read` read, or the file an `fs.attach` named. The node
    /// only reads them; whether they are attached is the engine's to decide.
    /// At most 16 calls' files are kept; the oldest go first.
    pub fn take_files(&self, call_id: &str) -> Vec<crate::types::OutFile> {
        let Ok(mut inner) = self.lock() else {
            return Vec::new();
        };
        match inner.out_files.iter().position(|(c, _)| c == call_id) {
            Some(i) => inner.out_files.remove(i).1,
            None => Vec::new(),
        }
    }

    /// Runs an extra tool the engine runs (`sys.info`, the clipboard, the
    /// screen) up to the point where the engine acts: switch, approval, the
    /// check against its preview and the journal row. The row stays
    /// `pending` until [`Node::external_ended`].
    pub fn execute_extra(
        &self,
        task: &str,
        request: &Request,
        approvals: &[Approval],
    ) -> Result<(Outcome, Option<crate::types::ExternalStart>), NodeError> {
        // A question to another chat is sent by the engine too (section 13).
        if !galamay_protocol::extras::runs_in_engine(&request.tool) && request.tool != "chat.ask" {
            return Err(NodeError::Invalid(
                "execute_extra runs the extra tools the engine runs only".into(),
            ));
        }
        let mut out = self.execute_inner(task, std::slice::from_ref(request), approvals, true)?;
        self.lock().and_then(|mut inner| {
            let start = inner.external_starts.pop();
            out.pop()
                .map(|o| (o, start))
                .ok_or(NodeError::Invalid("no outcome".into()))
        })
    }

    /// Runs the node's part of one `proc.write` call: approval, the check
    /// against its preview and the journal row. The engine then types the
    /// text. The row stays `pending` until [`Node::external_ended`].
    pub fn execute_input(
        &self,
        task: &str,
        request: &Request,
        approvals: &[Approval],
    ) -> Result<(Outcome, Option<crate::types::ExternalStart>), NodeError> {
        if request.tool != "proc.write" {
            return Err(NodeError::Invalid(
                "execute_input runs proc.write only".into(),
            ));
        }
        let mut out = self.execute_inner(task, std::slice::from_ref(request), approvals, true)?;
        self.lock().and_then(|mut inner| {
            let start = inner.external_starts.pop();
            out.pop()
                .map(|o| (o, start))
                .ok_or(NodeError::Invalid("no outcome".into()))
        })
    }

    /// Tells the node which extra tools the user switched on. A call of one
    /// that is off is blocked.
    pub fn set_extra_tools(
        &self,
        extras: galamay_protocol::extras::ExtraTools,
    ) -> Result<(), NodeError> {
        self.lock()?.extras = extras;
        Ok(())
    }

    /// The extra tools the user switched on.
    pub fn extra_tools(&self) -> Result<galamay_protocol::extras::ExtraTools, NodeError> {
        Ok(self.lock()?.extras)
    }

    /// Records how a server call ended: `ok`, or failed with `note`.
    pub fn external_ended(
        &self,
        task: &str,
        step: u32,
        ok: bool,
        note: &str,
    ) -> Result<(), NodeError> {
        let inner = self.lock()?;
        let note = crate::text::cut_middle(note, 500);
        let row = inner
            .db
            .task_rows(task)?
            .into_iter()
            .filter(|r| r.step == step)
            .find_map(|mut r| {
                let crate::db::OpRecord::External { end, .. } = &mut r.record else {
                    return None;
                };
                *end = Some(note.clone());
                Some(r)
            })
            .ok_or_else(|| NodeError::Invalid(format!("no server call at step {step}")))?;
        let status = if ok {
            StepStatus::Done
        } else {
            StepStatus::Failed
        };
        inner
            .db
            .update(row.id, status, &row.record, None, Some(&note))
    }

    /// Registers the tools of the connected servers (section 6, "Connected
    /// servers"), replacing the earlier list. A call of a tool not listed
    /// is blocked.
    pub fn set_external_tools(
        &self,
        tools: Vec<crate::types::ExternalTool>,
    ) -> Result<(), NodeError> {
        self.lock()?.external = tools;
        Ok(())
    }

    /// Registers the skill folders tools may read, replacing the earlier
    /// list: each is a folder directly under `<data folder>/skills`, found
    /// by its real location. Anything else in `roots` is left out, so the
    /// rest of the data folder stays closed. Reading is all a skill folder
    /// allows: nothing can be written, moved or deleted inside it.
    pub fn set_skill_roots(&self, roots: &[PathBuf]) -> Result<(), NodeError> {
        let mut inner = self.lock()?;
        let skills = inner.data_dir.join("skills");
        let skills = fs::canonicalize(&skills).unwrap_or(skills);
        inner.skill_roots = roots
            .iter()
            .filter_map(|r| fs::canonicalize(r).ok())
            .filter(|r| r.is_dir() && r.parent().is_some_and(|p| paths::same_path(p, &skills)))
            .collect();
        Ok(())
    }

    /// The real location of a folder the AI named, and of the granted folder
    /// that holds it, by the rules every read follows (section 7 items 1 to
    /// 5). The error says why the folder is not one the AI may use.
    pub fn resolve_folder(&self, path: &str) -> Result<(PathBuf, PathBuf), String> {
        let inner = self
            .lock()
            .map_err(|_| "Galamay's node stopped unexpectedly.".to_string())?;
        let c = inner.check_path_for_read(path)?;
        if !c.0.is_dir() {
            return Err(format!("{} is not a folder.", display(&c.0)));
        }
        Ok(c)
    }

    /// Registers the servers the user set to Block (section 6, "Connected
    /// servers"), replacing the earlier list.
    pub fn set_blocked_servers(&self, servers: Vec<String>) -> Result<(), NodeError> {
        self.lock()?.blocked_servers = servers;
        Ok(())
    }

    /// Registers the servers that wait for the user to sign in (section 6,
    /// "Connected servers"), replacing the earlier list. A call of one of
    /// their tools is refused with that reason.
    pub fn set_signin_servers(&self, servers: Vec<String>) -> Result<(), NodeError> {
        self.lock()?.signin_servers = servers;
        Ok(())
    }

    /// Registers the servers that could not be reached, replacing the earlier
    /// list. A call of one of their tools is refused with that reason.
    pub fn set_failed_servers(&self, servers: Vec<String>) -> Result<(), NodeError> {
        self.lock()?.failed_servers = servers;
        Ok(())
    }

    /// The `PATH` a connected server is started with: the folders programs
    /// are looked for in, without any the AI may write to.
    pub fn server_path(&self) -> Result<std::ffi::OsString, NodeError> {
        let path = crate::childenv::search_path();
        Ok(self.lock()?.without_write_grants(&path))
    }

    /// Sets what the user allows the web tools (section 6, "Web tools"),
    /// replacing the earlier policy. Until it is set, the tools are refused.
    pub fn set_web_policy(&self, policy: crate::web::WebPolicy) -> Result<(), NodeError> {
        self.lock()?.web = policy;
        Ok(())
    }

    fn execute_inner(
        &self,
        task: &str,
        requests: &[Request],
        approvals: &[Approval],
        engine_run: bool,
    ) -> Result<Vec<Outcome>, NodeError> {
        let mut inner = self.lock()?;
        inner.run_starts.clear();
        inner.external_starts.clear();
        if let Some(reason) = batch_problem(task, requests) {
            return Ok(requests
                .iter()
                .map(|r| outcome(r, Status::Blocked, reason.clone(), None))
                .collect());
        }
        let hooks = self
            .hooks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let previews = inner.previews.get(task).cloned().unwrap_or_default();
        let mut written: HashSet<PathBuf> = HashSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stop: Option<&str> = None;
        let mut out = Vec::with_capacity(requests.len());
        for r in requests {
            let change = !tools::reads_only(&r.tool);
            if let (Some(failed), true) = (stop, change) {
                out.push(skipped_outcome(r, failed));
                continue;
            }
            let by_engine_only = (r.tool.starts_with("proc.")
                && !(engine_run && matches!(r.tool.as_str(), "proc.run" | "proc.write")))
                || r.tool.starts_with("todo.")
                || r.tool == "project.instructions"
                || r.tool.starts_with("skills.")
                || r.tool.starts_with("plan.")
                || (galamay_protocol::extras::runs_in_engine(&r.tool) && !engine_run)
                || (r.tool.starts_with("chat.") && !(engine_run && r.tool == "chat.ask"))
                || ((r
                    .tool
                    .starts_with(galamay_protocol::tools::SERVER_TOOL_PREFIX)
                    || crate::web::is_web_tool(&r.tool))
                    && !engine_run);
            let o = if by_engine_only {
                outcome(
                    r,
                    Status::Blocked,
                    "Nothing was run: this tool is run by Galamay's engine.".into(),
                    None,
                )
            } else if seen.insert(r.id.as_str()) {
                let preview = previews.get(&r.id);
                let gated = match inner.gate_one(task, r, approvals, preview, &written) {
                    Err(o) => Err(o),
                    Ok(go) => match hooks.as_ref().filter(|h| h.wants(task, r)) {
                        None => Ok(go),
                        Some(h) => {
                            // The hooks run with no lock held. The call is
                            // checked again after them, and what it changes
                            // must still be as it was: a hook, or the user,
                            // may have changed a file or a grant meanwhile.
                            let (before, _) = policy::stamps_and_contents(&go.action);
                            let place = place_of(r, &go.action);
                            drop(inner);
                            let said = h.before(task, r, &place);
                            inner = self.lock()?;
                            for note in &said.notes {
                                let _ = inner.write_note(task, "hook.before", note);
                            }
                            if said.tainted {
                                let _ = inner.db.set_tainted(task);
                            }
                            match said.refusal {
                                Some(why) => Err(outcome(r, Status::Blocked, why, None)),
                                None => inner
                                    .gate_one(task, r, approvals, preview, &written)
                                    .and_then(|go| {
                                        match policy::check_stamps(&before, &HashSet::new()) {
                                            Ok(()) => Ok(go),
                                            Err(why) => Err(outcome(
                                                r,
                                                Status::Blocked,
                                                format!(
                                                    "Something changed while the user's hooks ran. {why}"
                                                ),
                                                None,
                                            )),
                                        }
                                    }),
                            }
                        }
                    },
                };
                match gated {
                    Err(o) => o,
                    Ok(go) => match hooks.as_ref().and_then(|h| h.halted(task, r)) {
                        Some(why) => outcome(r, Status::Blocked, why, None),
                        None => {
                            if let Some(h) = &hooks {
                                h.ran(task, r, &place_of(r, &go.action));
                            }
                            inner.run_gated(task, r, go, &mut written)
                        }
                    },
                }
            } else {
                outcome(r, Status::Blocked, duplicate_reason(&r.id), None)
            };
            // A change after the one that stopped the batch never gets here.
            if o.status != Status::Ok && change {
                stop = Some(&r.id);
            }
            out.push(o);
        }
        inner.apply_scope_renames()?;
        Ok(out)
    }

    /// Records that the command of `step` started, with its process id and
    /// log file (section 8). `detached` says whether it would survive
    /// Galamay quitting.
    pub fn run_started(
        &self,
        task: &str,
        step: u32,
        pid: u32,
        log: Option<String>,
        detached: bool,
    ) -> Result<(), NodeError> {
        let inner = self.lock()?;
        let row = inner.run_row(task, step, |p, l, d, _| {
            *p = Some(pid);
            l.clone_from(&log);
            *d = detached;
        })?;
        inner
            .db
            .update(row.id, StepStatus::Done, &row.record, None, None)
    }

    /// Records that the command of `step` could not start.
    pub fn run_not_started(&self, task: &str, step: u32, why: &str) -> Result<(), NodeError> {
        let inner = self.lock()?;
        let row = inner.run_row(task, step, |_, _, _, _| {})?;
        inner
            .db
            .update(row.id, StepStatus::Failed, &row.record, None, Some(why))
    }

    /// Records how the command of `step` ended, or that it was left
    /// running when Galamay quit.
    pub fn run_ended(&self, task: &str, step: u32, end: RunEnd) -> Result<(), NodeError> {
        let inner = self.lock()?;
        let note = end.state.clone();
        let row = inner.run_row(task, step, |_, _, _, e| *e = Some(end.clone()))?;
        inner
            .db
            .update(row.id, row.status, &row.record, None, Some(&note))
    }

    /// Commands from earlier runs of Galamay that the journal shows as never
    /// ended, started at most `max_age_secs` ago.
    pub fn open_runs(&self, max_age_secs: i64) -> Result<Vec<OpenRun>, NodeError> {
        let inner = self.lock()?;
        let since = crate::text::now_secs().saturating_sub(max_age_secs);
        Ok(inner
            .db
            .open_run_rows()?
            .into_iter()
            .filter(|r| r.created_at >= since)
            .map(|r| OpenRun {
                task: r.task,
                step: r.step,
                line: r.line,
                cwd: display_full(Path::new(&r.cwd)),
                pid: r.pid,
                log: r.log,
                may_run: r.left_running || r.detached,
                state: match (r.left_running, r.detached) {
                    (true, _) => "left running when Galamay quit; Galamay can no longer stop it".into(),
                    (false, true) => "Galamay stopped while it ran; it may still be running, and Galamay can no longer stop it".into(),
                    (false, false) => "ended when Galamay stopped".into(),
                },
                started_at: r.created_at,
            })
            .collect())
    }

    /// Tells the node whether Galamay runs with administrator rights. The
    /// node never starts a program, so it cannot find out itself; until the
    /// engine says no, every command is refused.
    pub fn set_elevated(&self, elevated: bool) -> Result<(), NodeError> {
        self.lock()?.elevated = elevated;
        Ok(())
    }

    /// Marks a task tainted (section 7 item 8), as reading a command's
    /// output does.
    pub fn set_tainted(&self, task: &str) -> Result<(), NodeError> {
        let inner = self.lock()?;
        inner.db.ensure_task(task)?;
        inner.db.set_tainted(task)
    }

    /// Switches commands on or off for the granted read and write folder at
    /// `path` (section 7 item 15).
    pub fn set_commands(&self, path: &str, on: bool) -> Result<Scope, NodeError> {
        let mut inner = self.lock()?;
        let s = inner.granted(path)?;
        if on && s.access != Access::ReadWrite {
            return Err(NodeError::Scope(format!(
                "{} is granted for reading only. Commands can be switched on only for a read and write folder.",
                display(&s.root)
            )));
        }
        inner.db.set_scope_commands(s.key, on)?;
        inner.load_scopes()?;
        Ok(Scope {
            path: display_full(&s.root),
            access: s.access,
            added_at: s.added_at,
            commands: on,
        })
    }

    /// Makes the granted folder at `path` read and write with commands on or
    /// off, in one step, so that a folder looked at only never has commands
    /// on unless they were asked for.
    /// Returns the grant as it was and as it is now.
    pub fn set_scope_write(&self, path: &str, commands: bool) -> Result<(Scope, Scope), NodeError> {
        let mut inner = self.lock()?;
        let s = inner.granted(path)?;
        inner.db.set_scope_write(s.key, commands)?;
        inner.load_scopes()?;
        let was = Scope {
            path: display_full(&s.root),
            access: s.access,
            added_at: s.added_at,
            commands: s.commands,
        };
        let now = Scope {
            access: Access::ReadWrite,
            commands,
            ..was.clone()
        };
        Ok((was, now))
    }

    /// Whether commands are on for some granted folder.
    pub fn commands_on(&self) -> Result<bool, NodeError> {
        Ok(self.lock()?.scopes.iter().any(|s| s.commands))
    }

    /// Undoes a task's steps from newest to oldest, or one step. Each step is
    /// checked first; a step whose files changed since is left alone and
    /// reported.
    pub fn undo(&self, task: &str, step: Option<u32>) -> Result<UndoReport, NodeError> {
        self.lock()?.undo(task, step)
    }

    /// Where `proc.run` would find a program given by bare name (section 7
    /// item 15): the folders of PATH, never the working folder, a PATH
    /// folder inside a read and write grant, or Galamay's own folder.
    /// `None` for a name with a folder in it, or when none is found. The
    /// path is shown without the `\\?\` prefix.
    pub fn find_program(&self, name: &str) -> Result<Option<String>, NodeError> {
        let name = name.trim();
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.chars().count() > 255 {
            return Ok(None);
        }
        let inner = self.lock()?;
        // A bare name never reaches the working folder; any folder will do.
        let found = inner.find_program(name, Path::new("C:\\"));
        Ok(found.ok().map(|p| crate::paths::shown_path(&p)))
    }

    /// Which chat `task` belongs to, for the journal rows it writes from
    /// now on (the title is the one at the time of each row). Kept for at
    /// most 1,000 tasks.
    pub fn set_task_chat(
        &self,
        task: &str,
        chat: galamay_protocol::wire::ChatLabel,
    ) -> Result<(), NodeError> {
        let mut chats = self
            .chats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if chats.len() >= 1_000 && !chats.contains_key(task) {
            chats.clear();
        }
        chats.insert(task.to_string(), chat);
        Ok(())
    }

    /// Writes a row that changed nothing into the journal, such as a
    /// message a control client sent into a chat, so History shows it.
    /// `task` need not exist yet. Returns the row's step.
    pub fn record_note(&self, task: &str, tool: &str, summary: &str) -> Result<u32, NodeError> {
        self.lock()?.write_note(task, tool, summary)
    }

    /// Gives the node the user's hooks. Only the engine calls it, once, as
    /// it starts.
    pub fn set_call_hooks(&self, hooks: Arc<dyn crate::hooks::CallHooks>) {
        *self
            .hooks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(hooks);
    }

    /// Drops what the node remembers of the files `chat` has read (section
    /// 6, "Files that changed since the AI read them"). The engine calls it
    /// when it drops the chat's own state.
    pub fn forget_chat(&self, chat: &str) {
        self.seen.forget_chat(chat);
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
            .map(JournalEntry::from)
            .collect())
    }

    /// The newest journal rows of all tasks, the newest first, each with its
    /// task.
    pub fn newest_steps(&self, most: u32) -> Result<Vec<(String, JournalEntry)>, NodeError> {
        let rows = self.lock()?.db.newest_rows(most)?;
        Ok(rows
            .into_iter()
            .map(|r| (r.task.clone(), JournalEntry::from(r)))
            .collect())
    }
}

impl From<crate::db::Row> for JournalEntry {
    fn from(r: crate::db::Row) -> Self {
        JournalEntry {
            class: match &r.record {
                crate::db::OpRecord::Run { class, .. } => class.clone(),
                _ => None,
            },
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
            allowed_by: r.allowed_by,
            chat: r.chat,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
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
    let mut p = Planned {
        call_id: r.id.clone(),
        tool: r.tool.clone(),
        verdict: Verdict::Blocked,
        reason,
        kind: None,
        reversible: false,
        summary: crate::text::quote(&r.tool, 32),
        effects: Vec::new(),
        contents: None,
        tainted: false,
        moves_folder: false,
        always_asks: false,
        critical: false,
        auto_allow: false,
        auto_run: None,
        content: None,
        command: None,
        external: None,
        run: None,
    };
    policy::bound_text(&mut p);
    p
}

/// The result of a change not run because `failed`, an earlier change of
/// its batch, did not succeed (section 9).
pub fn skipped_outcome(r: &Request, failed: &str) -> Outcome {
    Outcome {
        skipped_after: Some(failed.to_owned()),
        ..outcome(
            r,
            Status::Skipped,
            format!(
                "Not run, because call {} did not succeed.",
                crate::text::quote(failed, 32)
            ),
            None,
        )
    }
}

pub(crate) fn outcome(r: &Request, status: Status, body: String, step: Option<u32>) -> Outcome {
    Outcome {
        call_id: r.id.clone(),
        tool: r.tool.clone(),
        status,
        body,
        step,
        skipped_after: None,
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
                commands: r.commands,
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

    /// What removing the grant(s) named by `path` would do.
    fn plan_scope_removal(&self, path: &str) -> Result<Vec<RemovalStep>, NodeError> {
        let parsed = paths::parse(path, self.opts.home.as_deref()).map_err(NodeError::Scope)?;
        let lexical = parsed
            .comps
            .iter()
            .fold(parsed.root.clone(), |acc, c| acc.join(c));
        let resolved = paths::resolve(&parsed).ok().filter(|r| r.exists());
        // The folder there now, as the filesystem identifies it.
        if let Some(r) = &resolved {
            // A test can say the folder could not be identified this once.
            if let Ok(id) =
                crate::fault::at("node.identity", &r.path).and_then(|()| paths::identity(&r.path))
            {
                let by_id: Vec<RemovalStep> = self
                    .scopes
                    .iter()
                    .filter(|s| s.id.as_deref() == Some(id.as_str()))
                    .map(|s| RemovalStep::Delete {
                        grant: s.clone(),
                        now: Some(r.path.clone()),
                    })
                    .collect();
                if !by_id.is_empty() {
                    return Ok(by_id);
                }
            }
        }
        // Failing that, a grant listed under exactly this name. No folding
        // or guessing: removing the wrong grant could make a read-only folder
        // writable.
        let named: Vec<ScopeEntry> = self
            .scopes
            .iter()
            .filter(|s| {
                paths::same_name(&s.root, &lexical)
                    || resolved
                        .as_ref()
                        .is_some_and(|r| paths::same_name(&s.root, &r.path))
            })
            .cloned()
            .collect();
        Ok(named
            .into_iter()
            .map(|grant| match self.find_grant_folder(&grant) {
                Some(now) if !paths::same_name(&now, &grant.root) => {
                    RemovalStep::Relist { grant, now }
                }
                now => RemovalStep::Delete { grant, now },
            })
            .collect())
    }

    /// Where a grant's folder is now: at its listed place if that is still
    /// it, or else found by its identity inside the granted folders (breadth
    /// first, links not followed, at most [`FIND_LIMIT`] entries in all).
    fn find_grant_folder(&self, grant: &ScopeEntry) -> Option<PathBuf> {
        let want = grant.id.as_deref()?;
        let is_it = |p: &Path| {
            // A link is not a folder by its own metadata.
            fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
                && paths::identity(p).is_ok_and(|id| id == want)
        };
        if is_it(&grant.root) {
            return Some(grant.root.clone());
        }
        // Granted folders that are where they are listed.
        let mut queue: std::collections::VecDeque<PathBuf> = self
            .scopes
            .iter()
            .filter(|s| s.key != grant.key)
            .filter(|s| {
                s.id.as_deref()
                    .is_some_and(|id| paths::identity(&s.root).is_ok_and(|now| now == id))
            })
            .map(|s| s.root.clone())
            .collect();
        let mut seen = 0usize;
        while let Some(dir) = queue.pop_front() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                seen += 1;
                if seen > FIND_LIMIT {
                    return None;
                }
                if entry
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                {
                    let p = entry.path();
                    if is_it(&p) {
                        return Some(p);
                    }
                    queue.push_back(p);
                }
            }
        }
        None
    }

    /// The grant that would decide for `place` if the grant `key` were
    /// gone, and where its folder is.
    fn grant_without(&self, place: &Path, key: i64) -> std::io::Result<Option<(Access, PathBuf)>> {
        let mut found = None;
        paths::walk_folders(place, |a, id| {
            match self
                .scopes
                .iter()
                .find(|s| s.key != key && s.id.as_deref() == Some(id))
            {
                Some(s) => {
                    found = Some((s.access, a.to_path_buf()));
                    true
                }
                None => false,
            }
        })?;
        Ok(found)
    }

    /// A plain warning when removing `grant` would make `place` writable.
    fn writable_after_removal(&self, grant: &ScopeEntry, place: &Path) -> Option<String> {
        if grant.access != Access::Read {
            return None;
        }
        match self.grant_without(place, grant.key) {
            Ok(Some((Access::ReadWrite, outer))) => Some(format!(
                "Removing this read-only grant would make {} writable, because it is inside {}, which Galamay may read and change.",
                display(place),
                display(&outer)
            )),
            Ok(_) => None,
            Err(e) => Some(format!(
                "Galamay could not check whether removing this read-only grant would make {} writable ({}).",
                display(place),
                crate::text::io_text(&e)
            )),
        }
    }

    /// What Galamay may do in `place` under the grants as they are now.
    fn access_now(&self, place: &Path) -> (AccessAfter, Option<(Access, PathBuf)>) {
        match self.scope_of(place) {
            Ok(None) => (AccessAfter::None, None),
            Ok(Some((i, at))) => {
                let access = self.scopes[i].access;
                (after_of(access, &at), Some((access, at)))
            }
            Err(why) => (AccessAfter::Unknown { why: why.clone() }, None),
        }
    }

    /// One grant's part of a removal report, and its sentence. `done`: the
    /// removal happened, and the grants are as it left them.
    fn removal_change(&self, step: &RemovalStep, done: bool) -> (RemovalChange, String) {
        match step {
            RemovalStep::Relist { grant, now } => {
                let (old, new) = (display(&grant.root), display(now));
                let word = access_word(grant.access);
                let sentence = if done {
                    format!(
                        "{old} was out of date: the folder granted under that name ({word}) is at {new}. Only the list was corrected; {new} keeps its grant. To take the grant off that folder, remove {new}."
                    )
                } else {
                    format!(
                        "{old} is out of date: the folder granted under that name ({word}) is now at {new}. Removing it under the old name only updates the list; {new} keeps its grant."
                    )
                };
                (
                    RemovalChange::Relisted {
                        listed: display_full(&grant.root),
                        now: display_full(now),
                        access: grant.access,
                    },
                    sentence,
                )
            }
            RemovalStep::Delete {
                grant,
                now: Some(place),
            } => {
                let (after, outer) = if done {
                    self.access_now(place)
                } else {
                    match self.grant_without(place, grant.key) {
                        Ok(None) => (AccessAfter::None, None),
                        Ok(Some((access, at))) => (after_of(access, &at), Some((access, at))),
                        Err(e) => (
                            AccessAfter::Unknown {
                                why: self.unchecked(place, &e),
                            },
                            None,
                        ),
                    }
                };
                let f = display(place);
                let sentence = match (&outer, &after) {
                    (None, AccessAfter::Unknown { why }) => {
                        if done {
                            format!(
                                "The grant on {f} was removed. Galamay could not tell what it may still do there: {why}"
                            )
                        } else {
                            format!(
                                "The grant on {f} will be removed. Galamay could not tell what it could still do there: {why}"
                            )
                        }
                    }
                    (None, _) => {
                        if done {
                            format!("Galamay can no longer read or change {f}.")
                        } else {
                            format!("Galamay will no longer be able to read or change {f}.")
                        }
                    }
                    (Some((Access::Read, at)), _) => {
                        let t = display(at);
                        if done {
                            format!(
                                "Galamay can still read {f}, because it is inside {t}, which is granted read only."
                            )
                        } else {
                            format!(
                                "Galamay will still be able to read {f}, because it is inside {t}, which is granted read only."
                            )
                        }
                    }
                    (Some((Access::ReadWrite, at)), _) => {
                        let t = display(at);
                        match (grant.access, done) {
                            (Access::Read, true) => format!(
                                "{f} is now writable: it is inside {t}, which Galamay may read and change, and the read-only grant that kept it from being changed is gone."
                            ),
                            (Access::Read, false) => format!(
                                "Removing this read-only grant would make {f} writable, because it is inside {t}, which Galamay may read and change."
                            ),
                            (Access::ReadWrite, true) => format!(
                                "Galamay can still read and change {f}, because it is inside {t}, which is granted read and write."
                            ),
                            (Access::ReadWrite, false) => format!(
                                "Galamay will still be able to read and change {f}, because it is inside {t}, which is granted read and write."
                            ),
                        }
                    }
                };
                (
                    RemovalChange::Removed {
                        listed: display_full(&grant.root),
                        access: grant.access,
                        folder: Some(display_full(place)),
                        after,
                    },
                    sentence,
                )
            }
            RemovalStep::Delete { grant, now: None } => {
                let others = self.scopes.iter().any(|s| s.key != grant.key);
                let last = display(&grant.root);
                let (after, sentence) = if others {
                    let why = format!(
                        "Galamay could not find the folder this grant was for ({last} when last seen). If it still exists inside another granted folder, Galamay may still use it through that grant."
                    );
                    let sentence = if done {
                        format!("The grant listed as {last} was removed. {why}")
                    } else {
                        format!("The grant listed as {last} will be removed. {why}")
                    };
                    (AccessAfter::Unknown { why }, sentence)
                } else {
                    let sentence = if done {
                        format!(
                            "The grant listed as {last} was removed; Galamay has no other granted folder, so it can no longer use that folder."
                        )
                    } else {
                        format!(
                            "The grant listed as {last} will be removed; Galamay has no other granted folder, so it will no longer be able to use that folder."
                        )
                    };
                    (AccessAfter::None, sentence)
                };
                (
                    RemovalChange::Removed {
                        listed: display_full(&grant.root),
                        access: grant.access,
                        folder: None,
                        after,
                    },
                    sentence,
                )
            }
        }
    }

    fn removal_note(&self, step: &RemovalStep) -> Option<String> {
        match step {
            RemovalStep::Delete {
                grant,
                now: Some(place),
            } => self.writable_after_removal(grant, place),
            // The folder was not found (deleted, moved out of every granted
            // folder, or beyond the search). It may still be inside a folder
            // Galamay may change, unseen; say so for a read-only grant.
            RemovalStep::Delete { grant, now: None } => (grant.access == Access::Read
                && self
                    .scopes
                    .iter()
                    .any(|s| s.key != grant.key && s.access == Access::ReadWrite))
            .then(|| {
                format!(
                    "Galamay could not find the folder this read-only grant was for ({} when last seen), so removing it deletes the grant. If that folder still exists inside a folder Galamay may read and change, it becomes writable.",
                    display(&grant.root)
                )
            }),
            RemovalStep::Relist { grant, now } => {
                let mut s = format!(
                    "{} is out of date: the folder granted under that name ({}) is now at {}. Removing it under the old name only updates the list; {} keeps its grant.",
                    display(&grant.root),
                    access_word(grant.access),
                    display(now),
                    display(now)
                );
                if let Some(w) = self.writable_after_removal(grant, now) {
                    s.push_str(&format!(
                        " To take the grant off that folder itself, remove {}. {w}",
                        display(now)
                    ));
                }
                Some(s)
            }
        }
    }

    /// The grant of the folder at `path`, which must have one of its own.
    fn granted(&self, path: &str) -> Result<ScopeEntry, NodeError> {
        let parsed = paths::parse(path, self.opts.home.as_deref()).map_err(NodeError::Scope)?;
        let res = paths::resolve(&parsed).map_err(NodeError::Scope)?;
        let ident = paths::stable_identity(&res.path).map_err(NodeError::Scope)?;
        self.scopes
            .iter()
            .find(|s| s.id.as_deref() == Some(ident.as_str()))
            .cloned()
            .ok_or_else(|| {
                NodeError::Scope(format!("{} is not a granted folder.", display(&res.path)))
            })
    }

    /// Why granting a folder at `shown` is refused while `old` is listed
    /// there (section 7 item 2), with where `old`'s folder is now if it can
    /// be found and a warning if removing `old` would make it writable.
    fn older_grant_refusal(&self, old: &ScopeEntry, shown: &str) -> String {
        let word = access_word(old.access);
        match self.find_grant_folder(old) {
            Some(now) => {
                let mut s = format!(
                    "{shown} is still listed as a {word} grant, but that grant's folder was moved or renamed: it is now at {}. Remove that grant first, then grant this folder. Removing it under the name {shown} only updates the list; {} keeps its {word} grant.",
                    display(&now),
                    display(&now)
                );
                if let Some(w) = self.writable_after_removal(old, &now) {
                    s.push_str(&format!(
                        " Do not remove the grant on {} itself unless you mean to: {w}",
                        display(&now)
                    ));
                }
                s
            }
            None => {
                let mut s = format!(
                    "{shown} is still listed as a {word} grant for a folder that has since been moved, renamed or deleted, and Galamay could not find it inside your granted folders. Remove that grant first, then grant this folder."
                );
                if old.access == Access::Read {
                    s.push_str(" If that folder still exists inside a folder Galamay may change, removing its read-only grant makes it writable.");
                }
                s
            }
        }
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
        match self.gate_one(task, r, approvals, preview, written) {
            Err(o) => o,
            Ok(go) => self.run_gated(task, r, go, written),
        }
    }

    /// Every check a call goes through before it may run: the user's
    /// answer, the preview, the plan as it is now. `Err` is the outcome of
    /// a call that may not run; `Ok` is a call that may, and changes
    /// nothing yet.
    fn gate_one(
        &mut self,
        task: &str,
        r: &Request,
        approvals: &[Approval],
        preview: Option<&Preview>,
        written: &HashSet<PathBuf>,
    ) -> Result<Go, Outcome> {
        // Section 7 item 12: the user's answer for a call decides it. A deny
        // is final, whatever the call's verdict is now (a grant stored by an
        // earlier call of the batch may have made it allowed).
        let answer = approvals.iter().find(|a| a.call_id == r.id);
        if answer.is_some_and(|a| !a.allow) {
            return Err(outcome(
                r,
                Status::Denied,
                "The user did not approve this call. Nothing was changed.".into(),
                None,
            ));
        }
        let allowed = answer.filter(|a| a.allow);
        let state: TaskState = match self.db.task_state(task) {
            Ok(s) => s,
            Err(e) => {
                return Err(outcome(
                    r,
                    Status::Error,
                    format!("Nothing was run: {e}"),
                    None,
                ));
            }
        };
        let PlanResult { planned, action } = self.plan_one(r, &state, state.tainted);
        if let Some(why) = builds_on(r, action.as_ref(), written) {
            return Err(outcome(r, Status::Blocked, why, None));
        }
        // What the plan says comes first, and a blocked one is refused here and
        // nowhere else. A plan with nothing to do is refused with it.
        let (action, remembered) = match (planned.verdict, action) {
            (Verdict::Allowed, Some(action)) => (action, true),
            (Verdict::NeedsApproval, Some(action)) => (action, false),
            (Verdict::Blocked, _) | (_, None) => {
                return Err(outcome(r, Status::Blocked, planned.reason, None));
            }
        };
        // Section 7 item 12: an approval counts only for the exact request
        // that was previewed, and only while what it changes is what the
        // preview showed.
        let previewed = preview.filter(|p| p.request_hash == request_hash(r));
        if let Some(p) = previewed {
            if let Err(why) = policy::check_stamps(&p.stamps, written) {
                return Err(outcome(r, Status::Blocked, why, None));
            }
            // The name may stand for another program by now.
            let program = |p: &Planned| p.command.as_ref().map(|c| c.program.clone());
            if program(&p.planned) != program(&planned) {
                return Err(outcome(
                    r,
                    Status::Blocked,
                    "The program is no longer the one the preview showed. Nothing was run; ask again.".into(),
                    None,
                ));
            }
        }
        // A call that was offered for approval runs only if that same call
        // was allowed: it needs its own answer even when it would now be
        // allowed without one.
        let offered = preview.is_some_and(|p| p.planned.verdict == Verdict::NeedsApproval);
        if offered && allowed.is_none() {
            return Err(outcome(
                r,
                Status::Denied,
                "This call was offered for the user's approval and was not approved. Nothing was changed."
                    .into(),
                None,
            ));
        }
        let mut changes = policy::changed_entries(&action);
        changes.extend(policy::made_entries(&action));
        if remembered {
            return Ok(Go {
                planned,
                action,
                by: AllowedBy::Remembered,
                remember: false,
                changes,
            });
        }
        let Some(a) = allowed else {
            return Err(outcome(
                r,
                Status::Denied,
                format!(
                    "This call needs the user's approval ({}) and was not approved. Nothing was changed.",
                    planned.reason.trim_end_matches('.')
                ),
                None,
            ));
        };
        let fresh_paths = policy::effect_paths(&action);
        match previewed {
            Some(p) if policy::matches_preview(&p.planned, &p.paths, &planned, &fresh_paths) => {}
            Some(_) => {
                return Err(outcome(
                    r,
                    Status::Blocked,
                    format!(
                        "This call no longer does what the user approved (it would now: {}). Nothing was changed; ask again.",
                        planned.summary
                    ),
                    None,
                ));
            }
            None => {
                return Err(outcome(
                    r,
                    Status::Denied,
                    "This exact call was not shown to the user, so the approval does not count for it. Nothing was changed."
                        .into(),
                    None,
                ));
            }
        }
        // A rule of the Auto allow-list never lets a command that is
        // classed dangerous, or a call that is not a command, go
        // ahead. The engine does not offer such a decision, and the
        // node refuses it as well.
        if a.rule.is_some() {
            use galamay_protocol::wire::CommandClass::{Caution, Safe};
            let fine = planned.kind == Some(Kind::Run)
                && a.mode.is_some()
                && planned
                    .command
                    .as_ref()
                    .is_some_and(|c| matches!(c.class, Some(Safe | Caution)));
            if !fine {
                return Err(outcome(
                    r,
                    Status::Error,
                    "Nothing was run: no rule of the allow-list can allow this call.".into(),
                    None,
                ));
            }
        }
        let by = match (&a.mode, a.remember) {
            (Some(_), _) if a.rule.is_some() => {
                let (rule, text) = a.rule.clone().unwrap_or_default();
                AllowedBy::Rule { rule, text }
            }
            (Some(mode), _) => AllowedBy::Mode { mode: mode.clone() },
            (None, Remember::Task) => AllowedBy::UserForTask,
            (None, Remember::Once) => AllowedBy::User,
        };
        // Only a call that creates something is remembered for the
        // task (section 7 item 7): deletes, overwrites and moves of
        // a folder ask every time, and their tool must not stand for
        // the calls that may be remembered.
        let remember = a.remember == Remember::Task
            && planned.kind == Some(Kind::Write)
            && !planned.moves_folder
            && !planned.always_asks;
        Ok(Go {
            planned,
            action,
            by,
            remember,
            changes,
        })
    }

    /// Runs a call that passed [`Inner::gate_one`].
    fn run_gated(
        &mut self,
        task: &str,
        r: &Request,
        go: Go,
        written: &mut HashSet<PathBuf>,
    ) -> Outcome {
        if go.remember {
            if let Err(e) = self.db.remember(task, &r.tool) {
                return outcome(r, Status::Error, format!("Nothing was run: {e}"), None);
            }
        }
        let o = self.run(task, r, &go.planned, go.action, go.by);
        if o.status == Status::Ok {
            written.extend(go.changes);
        }
        o
    }

    /// Writes a row that changed nothing into the journal.
    pub(crate) fn write_note(
        &mut self,
        task: &str,
        tool: &str,
        summary: &str,
    ) -> Result<u32, NodeError> {
        let chat = self
            .chats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(task)
            .cloned();
        let text = crate::text::cut_middle(summary, 500);
        let rec = crate::db::OpRecord::Note { text: text.clone() };
        let (id, step) = self.db.insert_pending(crate::db::NewRow {
            task,
            call_id: "note",
            tool,
            summary: &text,
            record: &rec,
            progress: None,
            allowed_by: None,
            chat: chat.as_ref(),
        })?;
        self.db.update(id, StepStatus::Done, &rec, None, None)?;
        Ok(step)
    }
}

/// Where `action`, the plan of `r`, is about to act, for the user's hooks.
fn place_of(r: &Request, action: &policy::Action) -> crate::hooks::CallPlace {
    let run = match (action, &r.context) {
        (
            policy::Action::Run {
                program, cwd, args, ..
            },
            _,
        ) => Some(crate::hooks::CommandPlace {
            program: program.clone(),
            args: args.args.clone(),
            cwd: cwd.clone(),
        }),
        (
            _,
            Some(crate::types::CallContext::Input {
                program, args, cwd, ..
            }),
        ) => Some(crate::hooks::CommandPlace {
            program: program.clone(),
            args: args.clone(),
            cwd: cwd.clone(),
        }),
        _ => None,
    };
    let mut paths = policy::effect_paths(action);
    paths.extend(run.iter().map(|c| c.cwd.clone()));
    crate::hooks::CallPlace { paths, run }
}

/// A call that passed every check and may run.
struct Go {
    planned: Planned,
    action: policy::Action,
    by: AllowedBy,
    /// Whether the user's tool is remembered for the task.
    remember: bool,
    /// The entries a successful run changes or makes.
    changes: Vec<PathBuf>,
}

impl Inner {
    /// The journal row of a command.
    /// The journal row of the command of `step`, its process id, log file,
    /// whether it is detached and its end as `change` leaves them.
    fn run_row(
        &self,
        task: &str,
        step: u32,
        change: impl Fn(&mut Option<u32>, &mut Option<String>, &mut bool, &mut Option<RunEnd>),
    ) -> Result<crate::db::Row, NodeError> {
        self.db
            .task_rows(task)?
            .into_iter()
            .filter(|r| r.step == step)
            .find_map(|mut r| {
                let crate::db::OpRecord::Run {
                    pid,
                    log,
                    detached,
                    end,
                    ..
                } = &mut r.record
                else {
                    return None;
                };
                change(pid, log, detached, end);
                Some(r)
            })
            .ok_or_else(|| NodeError::Invalid(format!("task {task} has no command at step {step}")))
    }
}

/// Why an `fs.edit`, an `fs.restore` or an `fs.write` with `append` is blocked when an
/// earlier call of the same batch changes its file: its approval shows the
/// change against the file as it is before the batch, so it must come in a
/// later batch, against the file as it then is.
fn builds_on(
    r: &Request,
    action: Option<&policy::Action>,
    changed: &HashSet<PathBuf>,
) -> Option<String> {
    let builds = r.tool == "fs.edit"
        || r.tool == "fs.restore"
        || r.tool == "fs.replace"
        || r.tool == "fs.patch"
        || r.tool == "notebook.edit"
        || (r.tool == "fs.write" && r.args.get("append") == Some(&serde_json::Value::Bool(true)));
    let path = match action {
        Some(policy::Action::Write { path, .. }) => path,
        Some(policy::Action::Rewrite { files }) => files
            .iter()
            .map(|(p, _)| p)
            .find(|p| changed.contains(*p))?,
        Some(policy::Action::Changes { ops, .. }) => ops
            .iter()
            .map(policy::FileOp::path)
            .find(|p| changed.contains(*p))?,
        _ => return None,
    };
    if !builds || !changed.contains(path) {
        return None;
    }
    Some(format!(
        "An earlier call in this message changes {}. Change it again in your next message, once you have the result, so the approval shows the file as it will be.",
        crate::paths::display(path)
    ))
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

    #[test]
    fn a_folder_on_a_fat_or_exfat_volume_or_an_unknown_one_is_not_granted() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("stick");
        fs::create_dir(&dir).unwrap();
        let (node, _) = Node::open(tmp.path().join("data")).unwrap();
        for (t, says) in [
            ("exFAT", "FAT or exFAT"),
            ("FAT32", "FAT or exFAT"),
            ("", "could not tell"),
        ] {
            paths::test_hook::pretend_fs_type(Some(t));
            let r = node.add_scope(&display(&dir), Access::ReadWrite);
            paths::test_hook::pretend_fs_type(None);
            let err = r.unwrap_err().to_string();
            assert!(err.contains(says), "{t}: {err}");
        }
        assert!(node.scopes().unwrap().is_empty());
        node.add_scope(&display(&dir), Access::ReadWrite).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_identified_stops_the_start_and_is_not_granted() {
        let tmp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(tmp.path()).unwrap();
        let base = PathBuf::from(display_raw_for_test(&base));
        let outer = base.join("outer");
        let inner = outer.join("inner");
        fs::create_dir_all(&inner).unwrap();
        let data = base.join("data");
        let refusing = |under: &Path, run: &dyn Fn()| {
            paths::test_hook::fail_under(Some(fs::canonicalize(under).unwrap()));
            run();
            paths::test_hook::fail_under(None);
        };

        // Galamay's own folder cannot be told apart from others: no start.
        fs::create_dir(&data).unwrap();
        refusing(&data, &|| {
            let e = Node::open(&data).map(|_| ()).unwrap_err();
            assert!(matches!(e, NodeError::DataDir { .. }), "{e}");
        });

        let (node, _) = Node::open(&data).unwrap();
        node.add_scope(&display(&outer), Access::ReadWrite).unwrap();
        refusing(&inner, &|| {
            let e = node.add_scope(&display(&inner), Access::Read).unwrap_err();
            assert!(e.to_string().contains("could not read the identity"), "{e}");
        });
        assert_eq!(node.scopes().unwrap().len(), 1);
    }
}

/// What a node meets when a folder cannot be identified, the journal refuses,
/// or a caller inside it asks for what no engine may.
#[cfg(test)]
mod refusal_tests {
    use super::*;
    use crate::paths::test_hook::fail_under;
    use crate::types::Request;
    use std::io::ErrorKind::StorageFull;

    /// A node with a read and write grant holding a read-only one.
    fn nested() -> (tempfile::TempDir, Node, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(d.path()).unwrap();
        let base = PathBuf::from(paths::display_raw(&base));
        let outer = base.join("outer");
        let inner = outer.join("inner");
        fs::create_dir_all(&inner).unwrap();
        let (node, _) = Node::open(base.join("data")).unwrap();
        node.add_scope(&display(&outer), Access::ReadWrite).unwrap();
        node.add_scope(&display(&inner), Access::Read).unwrap();
        (d, node, outer, inner)
    }

    #[test]
    fn the_home_folder_comes_from_each_systems_own_variable() {
        let var = |name: &str| {
            let home = match name {
                "USERPROFILE" if cfg!(windows) => "C:\\windows-home",
                "USERPROFILE" => "/windows-home",
                "HOME" if cfg!(windows) => "C:\\other-home",
                "HOME" => "/other-home",
                _ => return None,
            };
            Some(std::ffi::OsString::from(home))
        };
        assert!(home_on(true, var).unwrap().ends_with("windows-home"));
        assert!(home_on(false, var).unwrap().ends_with("other-home"));
        assert_eq!(home_on(true, |_| Some("relative".into())), None);
        assert_eq!(home_on(false, |_| None), None);
    }

    /// The data folder is known by its identity, so that it is refused
    /// under any name it can be reached by.
    #[test]
    fn a_folder_that_is_the_data_folder_by_identity_is_not_granted() {
        let (_d, node, outer, _) = nested();
        let other = outer.parent().unwrap().join("other");
        fs::create_dir(&other).unwrap();
        node.lock().unwrap().data_id = paths::identity(&other).unwrap();
        let why = node
            .add_scope(&display(&other), Access::Read)
            .unwrap_err()
            .to_string();
        assert!(why.contains("inside Galamay's own data folder"), "{why}");
        assert_eq!(node.scopes().unwrap().len(), 2);
    }

    #[test]
    fn what_cannot_be_checked_is_said_when_a_grant_is_looked_at() {
        let (_d, node, outer, inside) = nested();
        let inner = node.lock().unwrap();
        let read_only = inner.scopes.iter().find(|s| s.access == Access::Read);
        let grant = read_only.unwrap().clone();
        fail_under(Some(outer.clone()));
        let warning = inner.writable_after_removal(&grant, &inside).unwrap();
        let (after, held) = inner.access_now(&inside);
        let step = RemovalStep::Delete {
            grant: grant.clone(),
            now: Some(inside.clone()),
        };
        let planned = inner.removal_change(&step, false).1;
        let done = inner.removal_change(&step, true).1;
        fail_under(None);
        assert!(
            warning.starts_with("Galamay could not check whether removing"),
            "{warning}"
        );
        assert!(matches!(after, AccessAfter::Unknown { .. }) && held.is_none());
        for (sentence, words) in [
            (
                planned,
                "will be removed. Galamay could not tell what it could still do there",
            ),
            (
                done,
                "was removed. Galamay could not tell what it may still do there",
            ),
        ] {
            assert!(sentence.contains(words), "{sentence}");
        }
    }

    #[test]
    fn a_grant_whose_folder_cannot_be_identified_once_is_removed_where_it_is_listed() {
        let (_d, node, _, inside) = nested();
        let real = fs::canonicalize(&inside).unwrap();
        let once = crate::fault::arm("node.identity", &real, 0, StorageFull);
        let report = node.remove_scope_report(&display(&inside)).unwrap();
        assert!(once.fired() > 0);
        assert_eq!(report.changes.len(), 1, "{report:?}");
        assert!(matches!(report.changes[0], RemovalChange::Removed { .. }));
        assert_eq!(node.scopes().unwrap().len(), 1);
    }

    #[test]
    fn a_new_name_for_a_grant_that_cannot_be_kept_is_passed_over() {
        let (_d, node, outer, _) = nested();
        let mut inner = node.lock().unwrap();
        // A name that is not text, and a grant that is gone by now.
        #[cfg(windows)]
        let unreadable = {
            use std::os::windows::ffi::OsStringExt as _;
            PathBuf::from(std::ffi::OsString::from_wide(&[0x43, 0x3a, 0x5c, 0xd800]))
        };
        #[cfg(unix)]
        let unreadable = {
            use std::os::unix::ffi::OsStringExt as _;
            PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', 0xff]))
        };
        let key = inner.scopes[0].key;
        let before: Vec<PathBuf> = inner.scopes.iter().map(|s| s.root.clone()).collect();
        inner.renamed.borrow_mut().push((key, unreadable));
        inner.renamed.borrow_mut().push((key + 1_000, outer));
        inner.apply_scope_renames().unwrap();
        let after: Vec<PathBuf> = inner.scopes.iter().map(|s| s.root.clone()).collect();
        assert_eq!(before, after);
    }

    #[test]
    fn a_tool_of_the_chat_that_no_engine_runs_is_not_run() {
        let (_d, node, ..) = nested();
        let request = Request::new("c", "chat.show", serde_json::json!({}));
        let out = node
            .execute_inner("t", std::slice::from_ref(&request), &[], true)
            .unwrap();
        assert_eq!(out[0].status, Status::Blocked, "{}", out[0].body);
    }

    #[test]
    fn a_denial_ends_a_call_before_anything_is_planned() {
        let (_d, node, outer, _) = nested();
        let request = Request::new(
            "c",
            "fs.mkdir",
            serde_json::json!({"path": display(&outer.join("new"))}),
        );
        let deny = Approval {
            allow: false,
            ..Approval::allow_once("c".to_owned())
        };
        let out =
            node.lock()
                .unwrap()
                .execute_one("t", &request, &[deny], None, &mut HashSet::new());
        assert_eq!(out.status, Status::Denied, "{}", out.body);
        assert!(!outer.join("new").exists());

        // Planning an edit reads the file, so this shows whether it was planned.
        fs::write(outer.join("f"), "old").unwrap();
        let edit = Request::new(
            "c",
            "fs.edit",
            serde_json::json!({
                "path": display(&outer.join("f")),
                "edits": [{"old": "old", "new": "new"}],
            }),
        );
        let planning = crate::fault::arm(
            "policy.read",
            &fs::canonicalize(&outer).unwrap(),
            0,
            StorageFull,
        );
        let deny = Approval {
            allow: false,
            ..Approval::allow_once("c".to_owned())
        };
        let run = |approvals: &[Approval]| {
            node.lock()
                .unwrap()
                .execute_one("t", &edit, approvals, None, &mut HashSet::new())
        };
        assert_eq!(run(&[deny]).status, Status::Denied);
        assert_eq!(planning.fired(), 0);
        let out = run(&[]);
        assert!(planning.fired() > 0, "{}", out.body);
        assert_eq!(out.status, Status::Blocked, "{}", out.body);
    }

    #[test]
    fn a_blocked_call_does_not_run_even_when_it_was_allowed() {
        let (_d, node, _, inner) = nested();
        let target = inner.join("new");
        let request = Request::new(
            "c",
            "fs.mkdir",
            serde_json::json!({"path": display(&target)}),
        );
        let planned = node
            .plan("t", std::slice::from_ref(&request))
            .unwrap()
            .remove(0);
        assert_eq!(planned.verdict, Verdict::Blocked, "{}", planned.reason);
        let allow = Approval::allow_once("c".to_owned());
        let out =
            node.lock()
                .unwrap()
                .execute_one("t", &request, &[allow], None, &mut HashSet::new());
        assert_eq!(out.status, Status::Blocked, "{}", out.body);
        assert_eq!(out.body, planned.reason);
        assert!(!target.exists());
    }

    #[test]
    fn a_grant_from_before_that_cannot_be_read_again_stops_the_start() {
        let (d, node, ..) = nested();
        let data = fs::canonicalize(d.path()).unwrap().join("data");
        drop(node);
        rusqlite::Connection::open(data.join("journal.db"))
            .unwrap()
            .execute("UPDATE grants SET ident = NULL", [])
            .unwrap();
        let why = {
            let _no = crate::fault::arm("db.scopes", &data, 1, StorageFull);
            Node::open(data.clone()).map(|_| ()).unwrap_err()
        };
        assert!(why.to_string().contains("db.scopes failed"), "{why}");
        // The start after it finds them by where they are.
        let (node, _) = Node::open(data).unwrap();
        assert_eq!(node.scopes().unwrap().len(), 2);
    }

    #[test]
    fn a_step_that_ran_no_command_takes_no_news_of_one() {
        let (_d, node, ..) = nested();
        let record = crate::db::OpRecord::Note { text: "n".into() };
        let (_, step) = node
            .lock()
            .unwrap()
            .db
            .insert_pending(crate::db::NewRow {
                task: "t",
                call_id: "c",
                tool: "note",
                summary: "s",
                record: &record,
                progress: None,
                allowed_by: None,
                chat: None,
            })
            .unwrap();
        assert!(node.run_not_started("t", step, "why").is_err());
    }
}

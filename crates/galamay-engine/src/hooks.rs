//! The user's own hooks: a program of the user's that runs before or after a
//! tool call, kept under a name.
//!
//! - Only the user makes, changes, switches on or removes one, in the
//!   desktop app ([`crate::Engine::set_hooks`]). Nothing on the link, no
//!   tool, no control tool, no tool server and no file in a granted folder
//!   has a way to.
//! - A hook is a program by its full path with a fixed list of arguments.
//!   There is no shell, and nothing of the call is put into the arguments:
//!   the call goes to the hook as one JSON document on its standard input.
//! - A hook starts in its program's own folder, never in the folder of the
//!   call: what the AI wrote there must not be picked up by the program. The
//!   folder of the call is in the document.
//! - A `before` hook runs after the call passed the rules and the user's
//!   answer, right before the tool runs. It can only make things stricter: a
//!   hook that does not end with exit code 0 in its time refuses the call.
//!   It cannot approve, skip an approval, change the call or grant anything.
//! - An `after` hook runs when the call has ended. Its exit code never
//!   changes the result; what it writes is added to the result as a note.
//! - Hooks run in every approval mode, Bypass too.
//! - Galamay's own bookkeeping tools are left out ([`is_bookkeeping`]), so a
//!   hook on every tool does not slow every chat.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use galamay_node::{BeforeAnswer, CallHooks, Node, Outcome, Request, Scope, Status};
use galamay_protocol::parse::Call;
use galamay_protocol::tools::{SERVER_TOOL_PREFIX, builtin_tools, tool_def};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

use crate::liststore::{Kind, ListStore};

/// The file in the data folder.
pub const HOOKS_FILE: &str = "hooks.json";
/// Most hooks kept.
pub const MAX_HOOKS: usize = 20;
/// How long a hook may run when the user says nothing.
pub const DEFAULT_TIMEOUT_SECS: u32 = 10;
/// The longest time limit a hook may have.
pub const MAX_TIMEOUT_SECS: u32 = 60;

const MAX_NAME: usize = 32;
const MAX_TOOLS: usize = 10;
const MAX_PATTERN: usize = 64;
const MAX_PROGRAM: usize = 1_000;
const MAX_ARGS: usize = 50;
const MAX_ARG: usize = 2_000;
/// What the hooks of one call may take together before the next one is not
/// started any more, so a chain of slow ones does not hold a chat for ever.
const CHAIN_SECS: u64 = 120;
/// Longest text of one string the hook is given in the call's arguments.
const STRING_MAX: usize = 8_000;
/// Most items of a list the hook is given in the call's arguments.
const ITEMS_MAX: usize = 200;
/// Most bytes of the arguments the hook is given.
const ARGS_MAX_BYTES: usize = 100_000;
/// Most characters of the result the hook is given.
const RESULT_TO_HOOK: usize = 8_000;
/// Bytes kept of each of a hook's outputs; the rest is read and dropped.
const KEEP_BYTES: usize = 32 * 1024;
/// What a refusal says of the hook's error output.
const REFUSAL_LINES: usize = 5;
const REFUSAL_CHARS: usize = 600;
/// What an after hook's output adds to a result, at most.
const NOTE_CHARS: usize = 3_000;
/// The time a hook's output is waited for after the hook ended.
const DRAIN: Duration = Duration::from_secs(2);
/// How often a running hook is looked at for a stop.
const STOP_LOOK: Duration = Duration::from_millis(50);
/// The line the instructions for the AI get while a before hook is on.
pub(crate) const INSTRUCTION_LINE: &str =
    "A call may be refused by a hook the user set up; then do not try another way around it.\n";

/// When a hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookWhen {
    /// Right before the tool runs; it can refuse the call.
    Before,
    /// When the call has ended; it can add a note to the result.
    After,
}

impl HookWhen {
    fn word(self) -> &'static str {
        match self {
            HookWhen::Before => "before",
            HookWhen::After => "after",
        }
    }
}

fn default_timeout() -> u32 {
    DEFAULT_TIMEOUT_SECS
}

/// One hook of the user's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedHook {
    /// The name, 1 to 32 of `a-z 0-9 - _`.
    pub name: String,
    /// Before or after the tool.
    pub when: HookWhen,
    /// The tools it is for: exact names (`fs.write`) or a prefix with a
    /// star at the end (`fs.*`, `*`).
    pub tools: Vec<String>,
    /// Only for calls inside this granted folder; `None` for all.
    #[serde(default)]
    pub folder: Option<String>,
    /// The program, by its full path.
    pub program: String,
    /// The arguments, each as it is given; nothing is put into them.
    #[serde(default)]
    pub args: Vec<String>,
    /// The time limit in seconds, 1 to 60.
    #[serde(default = "default_timeout")]
    pub timeout_secs: u32,
    /// Whether it runs.
    #[serde(default)]
    pub enabled: bool,
}

impl SavedHook {
    /// Whether the hook is for a call known by one of `names`, which touches
    /// the granted folders `folders`.
    fn matches(&self, names: &[&str], folders: &[String]) -> bool {
        self.is_for(names)
            && self
                .folder
                .as_deref()
                .is_none_or(|want| folders.iter().any(|got| norm(want) == norm(got)))
    }

    /// Whether one of the hook's patterns names one of `names`.
    fn is_for(&self, names: &[&str]) -> bool {
        self.tools
            .iter()
            .any(|p| names.iter().any(|n| pattern_matches(p, n)))
    }
}

/// The names a call of `tool` goes by: its own, and for a restart or a line
/// in a terminal also `proc.run`, as they start a program as it does. So a
/// hook on `proc.run` sees every program that is started.
fn names_of(tool: &str) -> Vec<&str> {
    match tool {
        "proc.restart" | "proc.shell" => vec![tool, "proc.run"],
        _ => vec![tool],
    }
}

/// Whether the tool pattern `pattern` names `tool`.
fn pattern_matches(pattern: &str, tool: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => tool.starts_with(prefix),
        None => pattern == tool,
    }
}

fn valid_pattern(p: &str) -> bool {
    let body = p.strip_suffix('*').unwrap_or(p);
    !p.is_empty()
        && p.chars().count() <= MAX_PATTERN
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

/// Tools Galamay runs for its own bookkeeping, which no hook is run for: the
/// help, the list of a server's tools, the task list, plan mode, skills and
/// project instructions, watches, and reading, listing, stopping and the
/// ports of processes that were started before.
pub fn is_bookkeeping(tool: &str) -> bool {
    matches!(
        tool,
        "galamay.help"
            | "tools.list"
            | "project.instructions"
            | "proc.read"
            | "proc.list"
            | "proc.stop"
            | "proc.ports"
    ) || ["todo.", "plan.", "skills.", "fs.watch"]
        .iter()
        .any(|p| tool.starts_with(p))
}

/// The rules of the list, as far as they can be told from the list alone.
/// What depends on the disk, the granted folders and the tools there are is
/// looked at when the user saves ([`save_problem`]).
fn check(list: &[SavedHook]) -> Result<(), String> {
    if list.len() > MAX_HOOKS {
        return Err(format!("at most {MAX_HOOKS} hooks can be kept"));
    }
    let mut seen = HashSet::new();
    for h in list {
        let n = &h.name;
        if n.is_empty()
            || n.len() > MAX_NAME
            || !n
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(format!(
                "a hook's name is 1 to {MAX_NAME} of a-z, 0-9, - and _"
            ));
        }
        if !seen.insert(n) {
            return Err(format!("two hooks are called {n}"));
        }
        if h.tools.is_empty() || h.tools.len() > MAX_TOOLS {
            return Err(format!(
                "the hook {n} needs 1 to {MAX_TOOLS} tools to be for"
            ));
        }
        if let Some(p) = h.tools.iter().find(|p| !valid_pattern(p)) {
            return Err(format!(
                "\"{}\" is not a tool name for the hook {n}: use a name such as fs.write, or a start with a star at the end such as fs.*",
                p.chars().take(MAX_PATTERN).collect::<String>()
            ));
        }
        let one_line = |what: &str, s: &str, max: usize| {
            if s.trim().is_empty() {
                Err(format!("the {what} of the hook {n} is empty"))
            } else if s.chars().count() > max {
                Err(format!(
                    "the {what} of the hook {n} is longer than {max} characters"
                ))
            } else if s.chars().any(char::is_control) {
                Err(format!("the {what} of the hook {n} must be one line"))
            } else {
                Ok(())
            }
        };
        one_line("program", &h.program, MAX_PROGRAM)?;
        if let Some(f) = &h.folder {
            one_line("folder", f, MAX_PROGRAM)?;
        }
        if !Path::new(&h.program).is_absolute() {
            return Err(format!(
                "the program of the hook {n} must be given by its full path, such as one that starts with a drive letter or a /"
            ));
        }
        if h.args.len() > MAX_ARGS {
            return Err(format!("the hook {n} has more than {MAX_ARGS} arguments"));
        }
        for a in &h.args {
            if a.chars().count() > MAX_ARG || a.chars().any(char::is_control) {
                return Err(format!(
                    "an argument of the hook {n} is longer than {MAX_ARG} characters or not one line"
                ));
            }
        }
        if h.timeout_secs == 0 || h.timeout_secs > MAX_TIMEOUT_SECS {
            return Err(format!(
                "the time limit of the hook {n} is 1 to {MAX_TIMEOUT_SECS} seconds"
            ));
        }
    }
    Ok(())
}

/// The user's hooks, shared by the engine's API and the runner.
pub(crate) type Hooks = ListStore<SavedHook>;

/// The kind of list they are.
pub(crate) static HOOKS: Kind<SavedHook> = Kind {
    what: "hooks",
    file: HOOKS_FILE,
    damaged: "hooks.damaged.json",
    check,
    starters: Vec::new,
};

// ---- paths -------------------------------------------------------------------

/// A path as it is compared: with `/`, without the `\\?\` prefix, without a
/// last `/`, and in lower case where file names are.
fn norm(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_owned();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    if cfg!(windows) { s.to_lowercase() } else { s }
}

fn inside(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| root.ends_with('/') || rest.starts_with('/'))
}

/// A granted folder as the runner keeps it.
#[derive(Debug, Clone)]
struct Granted {
    shown: String,
    norm: String,
    writable: bool,
}

fn granted(scopes: &[Scope]) -> Vec<Granted> {
    scopes
        .iter()
        .map(|s| Granted {
            shown: s.path.clone(),
            norm: norm(&s.path),
            writable: s.access == galamay_node::Access::ReadWrite,
        })
        .collect()
}

/// Whether the file `path` (or what a link there leads to) lies inside a
/// folder the AI may write to: it could then change the file, and what the
/// user made a hook of would be what the AI wrote.
fn in_writable_grant(grants: &[Granted], path: &Path) -> bool {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let (a, b) = (norm(&path.to_string_lossy()), norm(&real.to_string_lossy()));
    grants
        .iter()
        .filter(|g| g.writable)
        .any(|g| inside(&a, &g.norm) || inside(&b, &g.norm))
}

/// The folder a hook starts in: the one its program lies in.
fn home_of(h: &SavedHook) -> Option<PathBuf> {
    Path::new(&h.program).parent().map(Path::to_path_buf)
}

/// Why a hook may not be saved or run now, from what lies on disk: the
/// program must be a file, and neither it nor a file named in its arguments
/// may lie where the AI can write. This looks at the files the hook names,
/// not at what the program loads by itself.
fn program_problem(h: &SavedHook, grants: &[Granted]) -> Option<String> {
    let program = Path::new(&h.program);
    if !program.is_absolute() {
        return Some("its program is not given by its full path".into());
    }
    match std::fs::metadata(program) {
        Ok(m) if m.is_file() => {}
        Ok(_) => return Some("its program is not a file".into()),
        Err(_) => return Some("its program does not exist".into()),
    }
    if in_writable_grant(grants, program) {
        return Some(
            "its program lies in a folder the AI may write to, so the AI could change it; keep it in a folder the AI has no write access to".into(),
        );
    }
    let home = home_of(h);
    for a in &h.args {
        // An option may carry a file behind a `=`.
        let named = if a.starts_with('-') {
            a.split_once('=').map(|(_, v)| v)
        } else {
            Some(a.as_str())
        };
        let Some(named) = named.filter(|n| !n.is_empty()) else {
            continue;
        };
        let p = Path::new(named);
        let full = match &home {
            Some(c) if !p.is_absolute() => c.join(p),
            _ => p.to_path_buf(),
        };
        if full.is_file() && in_writable_grant(grants, &full) {
            return Some(format!(
                "a file in its arguments ({}) lies in a folder the AI may write to, so the AI could change it",
                named.chars().take(80).collect::<String>()
            ));
        }
    }
    None
}

/// Why a tool pattern of `h` names no tool a hook can run for.
fn tools_problem(h: &SavedHook) -> Option<String> {
    for p in &h.tools {
        // A server's tools are not known until it runs.
        if p.starts_with(SERVER_TOOL_PREFIX) {
            continue;
        }
        if p.starts_with("my.") {
            return Some(format!(
                "your own commands run as proc.run, so write proc.run in place of {p}"
            ));
        }
        match p.strip_suffix('*') {
            Some(start) => {
                let any = SERVER_TOOL_PREFIX.starts_with(start)
                    || builtin_tools()
                        .iter()
                        .any(|d| d.name().starts_with(start) && !is_bookkeeping(d.name()));
                if !any {
                    return Some(format!("no tool a hook can run for starts with {start}"));
                }
            }
            None if is_bookkeeping(p) => {
                return Some(format!(
                    "no hook runs for {p}: it is part of Galamay's own bookkeeping"
                ));
            }
            None if tool_def(p).is_none() => {
                return Some(format!("there is no tool called {p}"));
            }
            None => {}
        }
    }
    None
}

/// The hooks of `new` that are to be looked at against the disk before it is
/// saved: each that is new, was changed, or is switched on by it. One that
/// is only switched off, or left as it is, does not stand in the way of
/// saving another.
fn to_check<'a>(old: &[SavedHook], new: &'a [SavedHook]) -> Vec<&'a SavedHook> {
    new.iter()
        .filter(|h| match old.iter().find(|o| o.name == h.name) {
            None => true,
            Some(o) => {
                let same_but_switch = SavedHook {
                    enabled: h.enabled,
                    ..o.clone()
                } == **h;
                !same_but_switch || (h.enabled && !o.enabled)
            }
        })
        .collect()
}

/// What the user is told when `new` cannot take the place of `old`.
pub(crate) fn save_problem(
    old: &[SavedHook],
    new: &[SavedHook],
    scopes: &[Scope],
) -> Option<String> {
    if let Err(why) = check(new) {
        return Some(why);
    }
    let grants = granted(scopes);
    for h in to_check(old, new) {
        if let Some(f) = &h.folder
            && !grants.iter().any(|g| g.norm == norm(f))
        {
            return Some(format!(
                "the folder of the hook {} is not one you gave access to",
                h.name
            ));
        }
        if let Some(why) = tools_problem(h).or_else(|| program_problem(h, &grants)) {
            return Some(format!("the hook {}: {why}", h.name));
        }
    }
    None
}

/// What changed from `old` to `new`, one plain sentence each, for the
/// settings record; and whether the change lets more run (a hook added or
/// switched on, or a before hook changed, switched off or removed), so that
/// it is refused when it cannot be written down.
pub(crate) fn changes(old: &[SavedHook], new: &[SavedHook]) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut loosens = false;
    let state = |h: &SavedHook| if h.enabled { "on" } else { "off" };
    let guards = |h: &SavedHook| h.enabled && h.when == HookWhen::Before;
    for h in new {
        let what = format!("{} {}", h.when.word(), h.tools.join(", "));
        match old.iter().find(|o| o.name == h.name) {
            None => {
                lines.push(format!(
                    "The hook {} ({what}) was added, {}.",
                    h.name,
                    state(h)
                ));
                loosens |= h.enabled;
            }
            Some(o) if o == h => {}
            Some(o) => {
                if o.enabled != h.enabled {
                    lines.push(format!(
                        "The hook {} ({what}) was switched {}.",
                        h.name,
                        state(h)
                    ));
                }
                let only_switch = SavedHook {
                    enabled: h.enabled,
                    ..o.clone()
                } == *h;
                if !only_switch {
                    lines.push(format!("The hook {} ({what}) was changed.", h.name));
                }
                loosens |= h.enabled || guards(o);
            }
        }
    }
    for o in old {
        if !new.iter().any(|h| h.name == o.name) {
            lines.push(format!("The hook {} was removed.", o.name));
            loosens |= guards(o);
        }
    }
    let kept = |list: &[SavedHook], other: &[SavedHook]| -> Vec<String> {
        list.iter()
            .filter(|h| other.iter().any(|o| o.name == h.name))
            .map(|h| h.name.clone())
            .collect()
    };
    if kept(old, new) != kept(new, old) {
        lines.push("The order of the hooks was changed.".into());
    }
    (lines, loosens)
}

// ---- what a hook is given ----------------------------------------------------

/// What the runner knows of one call, set by the engine before the batch
/// runs: the AI's own tool name and arguments, and the granted folders the
/// call touches, the first one it names first.
#[derive(Debug, Clone)]
pub(crate) struct CallFacts {
    pub tool: String,
    pub args: Map<String, Value>,
    pub folders: Vec<String>,
}

/// The arguments that name a place.
const PLACES: [&str; 10] = [
    "cwd", "path", "from", "to", "other", "zip", "file", "dir", "folder", "paths",
];

/// The granted folders a call touches: those that hold a place it names, in
/// what the plan found (the real places) or in the arguments. A folder that
/// holds another granted one counts too.
pub(crate) fn folders_of(
    scopes: &[Scope],
    plan: Option<&galamay_node::Planned>,
    call: &Call,
) -> Vec<String> {
    let mut named: Vec<&str> = Vec::new();
    if let Some(p) = plan {
        for e in &p.effects {
            named.extend(e.from.iter().chain(&e.to).map(String::as_str));
        }
    }
    for key in PLACES {
        match call.args.get(key) {
            Some(Value::String(s)) => named.push(s),
            Some(Value::Array(a)) => named.extend(a.iter().filter_map(Value::as_str)),
            _ => {}
        }
    }
    let grants = granted(scopes);
    let mut out: Vec<String> = Vec::new();
    for place in named {
        let p = norm(place);
        let mut holds: Vec<&Granted> = grants.iter().filter(|g| inside(&p, &g.norm)).collect();
        holds.sort_by_key(|g| std::cmp::Reverse(g.norm.len()));
        for g in holds {
            if !out.contains(&g.shown) {
                out.push(g.shown.clone());
            }
        }
    }
    out
}

/// The arguments of a call as a hook gets them: masked, long texts and
/// lists cut. `cut` is set when anything was left out.
fn shrink(v: &Value, cut: &mut bool, depth: usize) -> Value {
    match v {
        Value::String(s) => {
            let (masked, _) = crate::mask::mask(s);
            if masked.chars().count() > STRING_MAX {
                *cut = true;
                Value::String(masked.chars().take(STRING_MAX).collect())
            } else {
                Value::String(masked)
            }
        }
        Value::Array(items) if depth < 8 => {
            if items.len() > ITEMS_MAX {
                *cut = true;
            }
            Value::Array(
                items
                    .iter()
                    .take(ITEMS_MAX)
                    .map(|i| shrink(i, cut, depth + 1))
                    .collect(),
            )
        }
        Value::Object(map) if depth < 8 => {
            if map.len() > ITEMS_MAX {
                *cut = true;
            }
            Value::Object(
                map.iter()
                    .take(ITEMS_MAX)
                    .map(|(k, v)| (k.clone(), shrink(v, cut, depth + 1)))
                    .collect(),
            )
        }
        Value::Array(_) | Value::Object(_) => {
            *cut = true;
            Value::Null
        }
        other => other.clone(),
    }
}

/// The one JSON document a hook is given on its standard input.
fn document(h: &SavedHook, call: &CallFacts, site: &str, ended: Option<&Outcome>) -> Vec<u8> {
    let mut cut = false;
    let mut args = shrink(&Value::Object(call.args.clone()), &mut cut, 0);
    if serde_json::to_vec(&args).map_or(true, |b| b.len() > ARGS_MAX_BYTES) {
        cut = true;
        args = Value::Null;
    }
    let mut doc = Map::new();
    doc.insert("event".into(), h.when.word().into());
    doc.insert("hook".into(), h.name.clone().into());
    doc.insert("tool".into(), call.tool.clone().into());
    doc.insert("args".into(), args);
    doc.insert("args_cut".into(), cut.into());
    doc.insert("site".into(), site.into());
    doc.insert(
        "folder".into(),
        call.folders
            .first()
            .cloned()
            .map_or(Value::Null, Value::String),
    );
    if let Some(o) = ended {
        let (masked, _) = crate::mask::mask(&o.body);
        let long = masked.chars().count() > RESULT_TO_HOOK;
        doc.insert("succeeded".into(), (o.status == Status::Ok).into());
        doc.insert("status".into(), o.status.as_str().into());
        doc.insert(
            "result".into(),
            masked
                .chars()
                .take(RESULT_TO_HOOK)
                .collect::<String>()
                .into(),
        );
        doc.insert("result_cut".into(), long.into());
    }
    serde_json::to_vec(&Value::Object(doc)).unwrap_or_default()
}

// ---- running one -------------------------------------------------------------

/// The switches that end a running hook: the task's and the call's own.
#[derive(Debug, Clone, Default)]
pub(crate) struct Stops(Vec<Arc<AtomicBool>>);

impl Stops {
    fn is_set(&self) -> bool {
        self.0.iter().any(|s| s.load(Ordering::SeqCst))
    }
}

/// How a hook ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ended {
    Exit(i32),
    TimedOut,
    /// The task or the call was stopped meanwhile.
    Stopped,
    /// It did not start, or was not allowed to.
    NotRun(String),
}

/// What running one hook gave.
#[derive(Debug, Clone)]
pub(crate) struct Ran {
    pub ended: Ended,
    pub stdout: String,
    pub stderr: String,
    pub took: Duration,
}

impl Ran {
    fn ok(&self) -> bool {
        self.ended == Ended::Exit(0)
    }

    fn not_run(why: String) -> Self {
        Self {
            ended: Ended::NotRun(why),
            stdout: String::new(),
            stderr: String::new(),
            took: Duration::ZERO,
        }
    }

    /// How it ended, in a few words.
    fn how(&self, limit: u32) -> String {
        match &self.ended {
            Ended::Exit(c) => format!("ended with exit code {c} after {}", secs(self.took)),
            Ended::TimedOut => format!("did not finish within {limit} s and was stopped"),
            Ended::Stopped => "was stopped with the call".to_owned(),
            Ended::NotRun(why) => format!("could not run: {why}"),
        }
    }
}

fn secs(d: Duration) -> String {
    format!("{:.1} s", d.as_secs_f64())
}

type Kept = Arc<Mutex<Vec<u8>>>;

/// Reads all of `r`, keeps the first `KEEP_BYTES` in `kept`, drops the rest.
async fn read_capped<R: AsyncRead + Unpin>(r: Option<R>, kept: Kept) {
    let Some(mut r) = r else {
        return;
    };
    let mut chunk = [0u8; 8 * 1024];
    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
                let room = KEEP_BYTES.saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
    }
}

fn text_of(kept: &Kept) -> String {
    String::from_utf8_lossy(&kept.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
}

/// Runs `h` once with `input` on its standard input. It starts in its
/// program's folder, without a shell and without a console window, with the
/// environment commands get, and is ended with everything it started when it
/// ends, at its time limit or when one of `stops` is set.
async fn run_one(h: &SavedHook, input: Vec<u8>, grants: &[Granted], stops: &Stops) -> Ran {
    use process_wrap::tokio::{KillOnDrop, TokioCommandWrap};

    if let Some(why) = program_problem(h, grants) {
        return Ran::not_run(why);
    }
    let started = Instant::now();
    let mut cmd = TokioCommandWrap::with_new(&h.program, |c| {
        c.args(&h.args);
        if let Some(d) = home_of(h) {
            c.current_dir(d);
        }
        c.stdin(Stdio::piped());
        c.stdout(Stdio::piped());
        c.stderr(Stdio::piped());
        crate::procs::child_env(c.as_std_mut());
    });
    let mark = crate::procs::together(&mut cmd);
    cmd.wrap(KillOnDrop);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return Ran::not_run(e.to_string()),
    };
    let stdin = child.stdin().take();
    let stdout = child.stdout().take();
    let stderr = child.stderr().take();
    let mut program = crate::procs::Together::new(child, true, mark);
    // The hook may never read its input; the time limit still ends it.
    let writer = tokio::spawn(async move {
        if let Some(mut w) = stdin {
            let _ = w.write_all(&input).await;
            let _ = w.shutdown().await;
        }
    });
    let (out_kept, err_kept) = (Kept::default(), Kept::default());
    let mut out = tokio::spawn(read_capped(stdout, out_kept.clone()));
    let mut err = tokio::spawn(read_capped(stderr, err_kept.clone()));
    let limit = Duration::from_secs(u64::from(h.timeout_secs));
    let ended = {
        // The first process only: what it left running is ended below and
        // does not count as the hook still running.
        let wait = program.child().inner_mut().wait();
        tokio::pin!(wait);
        let end = tokio::time::sleep(limit);
        tokio::pin!(end);
        loop {
            tokio::select! {
                r = &mut wait => break match r {
                    Ok(status) => Ended::Exit(status.code().unwrap_or(-1)),
                    Err(e) => Ended::NotRun(e.to_string()),
                },
                () = &mut end => break Ended::TimedOut,
                () = tokio::time::sleep(STOP_LOOK) => {
                    if stops.is_set() {
                        break Ended::Stopped;
                    }
                }
            }
        }
    };
    // Whatever the hook started and left running ends with it.
    program.end_all();
    let _ = tokio::time::timeout(DRAIN, program.child().inner_mut().wait()).await;
    drop(program);
    writer.abort();
    if tokio::time::timeout(DRAIN, &mut out).await.is_err() {
        out.abort();
    }
    if tokio::time::timeout(DRAIN, &mut err).await.is_err() {
        err.abort();
    }
    Ran {
        ended,
        stdout: text_of(&out_kept),
        stderr: text_of(&err_kept),
        took: started.elapsed(),
    }
}

// ---- what the AI is told -----------------------------------------------------

/// `text` masked, without control characters but line breaks, cut to
/// `lines` lines and `chars` characters.
fn short(text: &str, lines: usize, chars: usize) -> String {
    let (masked, _) = crate::mask::mask(text);
    let kept: Vec<String> = masked
        .lines()
        .map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>())
        .map(|l| l.trim_end().to_owned())
        .filter(|l| !l.is_empty())
        .take(lines)
        .collect();
    let joined = kept.join("\n");
    if joined.chars().count() > chars {
        let mut cut: String = joined.chars().take(chars).collect();
        cut.push('…');
        cut
    } else {
        joined
    }
}

/// What a hook said of why it refused: its error output, or else its output.
fn said(ran: &Ran) -> String {
    let from = if ran.stderr.trim().is_empty() {
        &ran.stdout
    } else {
        &ran.stderr
    };
    short(from, REFUSAL_LINES, REFUSAL_CHARS)
}

const ASK_THE_USER: &str =
    "\nDo not try it another way. Tell the user what you wanted to do, and ask what they want.";

/// What the AI is told when a before hook refused its call.
fn refusal_text(h: &SavedHook, ran: &Ran) -> String {
    let name = &h.name;
    let mut out = match &ran.ended {
        Ended::Exit(c) => format!(
            "The user's own hook {name} refused this call (exit code {c}). Nothing was run."
        ),
        Ended::TimedOut => format!(
            "The user's own hook {name} did not finish within {} s, so it refused this call. Nothing was run.",
            h.timeout_secs
        ),
        Ended::Stopped => {
            format!("The call was stopped while the user's own hook {name} ran. Nothing was run.")
        }
        Ended::NotRun(_) => format!(
            "The user's own hook {name} could not run, so it refused this call. Nothing was run."
        ),
    };
    let said = said(ran);
    if !said.is_empty() {
        out.push_str("\nThe hook said:\n");
        out.push_str(&said);
    }
    out.push_str(ASK_THE_USER);
    out
}

/// The line of the journal for one run.
fn journal_line(h: &SavedHook, tool: &str, ran: &Ran) -> String {
    let more = if h.when == HookWhen::Before && !ran.ok() {
        "; the call was not run"
    } else {
        ""
    };
    format!(
        "Your hook {} ({} {tool}) {}{more}.",
        h.name,
        h.when.word(),
        ran.how(h.timeout_secs)
    )
}

/// What an after hook adds to a result: nothing when it succeeded and said
/// nothing. The second part is whether the note holds the hook's own words.
fn after_note(h: &SavedHook, ran: &Ran) -> Option<(String, bool)> {
    let both = format!("{}\n{}", ran.stdout.trim_end(), ran.stderr.trim_end());
    let said = short(&both, usize::MAX, NOTE_CHARS);
    let head = format!("From your hook {}", h.name);
    let why = match &ran.ended {
        Ended::Exit(0) => {
            return (!said.is_empty()).then(|| (format!("{head}:\n{said}"), true));
        }
        Ended::Exit(c) => format!("it failed (exit code {c})"),
        Ended::TimedOut => {
            format!(
                "it did not finish within {} s and was stopped",
                h.timeout_secs
            )
        }
        Ended::Stopped => "it was stopped with the call".to_owned(),
        Ended::NotRun(_) => "it could not run".to_owned(),
    };
    Some(if said.is_empty() {
        (format!("{head}: {why}."), false)
    } else {
        (format!("{head}: {why}.\n{said}"), true)
    })
}

// ---- the runner --------------------------------------------------------------

/// Why a call of this tool with these arguments may not run now.
pub(crate) type StillAllowed = Box<dyn Fn(&str, &Value) -> Option<String> + Send + Sync>;

/// What the engine tells the runner of one batch.
pub(crate) struct Batch {
    /// The chat site's name.
    pub site: String,
    pub scopes: Vec<Scope>,
    /// What is known of each call, by its id.
    pub calls: HashMap<String, CallFacts>,
    /// Set when the task is stopped.
    pub stop: Arc<AtomicBool>,
    /// Set when one call is stopped, by its id.
    pub call_stops: HashMap<String, Arc<AtomicBool>>,
    /// The chat's limit, looked at again after a before hook.
    pub still_allowed: StillAllowed,
}

struct Running {
    batch: Arc<Batch>,
    /// The calls the node let run.
    ran: HashSet<String>,
}

/// Runs the user's hooks for the batches of the engine. One for the engine;
/// the node asks it before a call, and the engine's batch runner after.
pub(crate) struct HookRunner {
    list: Hooks,
    batches: Mutex<HashMap<String, Running>>,
}

impl HookRunner {
    pub(crate) fn new(list: Hooks) -> Self {
        Self {
            list,
            batches: Mutex::new(HashMap::new()),
        }
    }

    /// A runner with no hooks and no file.
    pub(crate) fn none() -> Self {
        Self::new(Hooks::none(&HOOKS))
    }

    fn batches(&self) -> std::sync::MutexGuard<'_, HashMap<String, Running>> {
        self.batches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether a before hook is on, so that a call may be refused.
    pub(crate) fn may_refuse(&self) -> bool {
        self.list
            .list()
            .iter()
            .any(|h| h.enabled && h.when == HookWhen::Before)
    }

    /// The hooks that are on for a `when` of a call known by `names`, in
    /// whatever folder.
    fn wanted(&self, names: &[&str], when: HookWhen) -> Vec<SavedHook> {
        self.list
            .list()
            .into_iter()
            .filter(|h| h.enabled && h.when == when && h.is_for(names))
            .collect()
    }

    /// Tells the runner what the batch of `task` holds.
    pub(crate) fn begin(&self, task: &str, batch: Batch) {
        self.batches().insert(
            task.to_owned(),
            Running {
                batch: Arc::new(batch),
                ran: HashSet::new(),
            },
        );
    }

    /// The batch of `task` has ended.
    pub(crate) fn end(&self, task: &str) {
        self.batches().remove(task);
    }

    fn batch(&self, task: &str) -> Option<Arc<Batch>> {
        self.batches().get(task).map(|r| r.batch.clone())
    }

    /// The hooks that run for a call, with what they are told of it.
    fn hooks_for(
        &self,
        when: HookWhen,
        batch: Option<&Batch>,
        request: &Request,
    ) -> (Vec<SavedHook>, CallFacts) {
        let call = batch
            .and_then(|b| b.calls.get(&request.id))
            .cloned()
            .unwrap_or_else(|| CallFacts {
                tool: request.tool.clone(),
                args: request.args.as_object().cloned().unwrap_or_default(),
                folders: Vec::new(),
            });
        if is_bookkeeping(&call.tool) {
            return (Vec::new(), call);
        }
        // The AI's name of the call and the node's: a restart is run as the
        // `proc.run` it is.
        let mut names = names_of(&call.tool);
        names.push(&request.tool);
        let hooks = self
            .list
            .list()
            .into_iter()
            .filter(|h| h.enabled && h.when == when && h.matches(&names, &call.folders))
            .collect();
        (hooks, call)
    }

    /// Runs `h` here, on a thread that may wait.
    fn run(&self, h: &SavedHook, input: Vec<u8>, batch: Option<&Batch>, stops: &Stops) -> Ran {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return Ran::not_run("Galamay's engine is not running".into());
        };
        let grants = batch.map(|b| granted(&b.scopes)).unwrap_or_default();
        handle.block_on(run_one(h, input, &grants, stops))
    }

    /// The after hooks for a call that ended with `out`: the outcome with
    /// what they wrote added as a note. The result's status never changes.
    pub(crate) fn after(&self, node: &Node, task: &str, out: Outcome) -> Outcome {
        let (batch, ran_tool) = match self.batches().get(task) {
            Some(r) => (r.batch.clone(), r.ran.contains(&out.call_id)),
            None => return out,
        };
        if !ran_tool || matches!(out.status, Status::Blocked | Status::Denied) {
            return out;
        }
        let request = Request::new(out.call_id.clone(), &out.tool, Value::Null);
        let (hooks, call) = self.hooks_for(HookWhen::After, Some(&batch), &request);
        let stops = stops_of(Some(&batch), &out.call_id);
        let started = Instant::now();
        let mut notes: Vec<String> = Vec::new();
        let mut words = false;
        for h in hooks {
            if stops.is_set() {
                break;
            }
            if started.elapsed() > Duration::from_secs(CHAIN_SECS) {
                notes.push("The rest of your hooks were not run: they had taken too long.".into());
                break;
            }
            let input = document(&h, &call, &batch.site, Some(&out));
            let ran = self.run(&h, input, Some(&batch), &stops);
            let _ = node.record_note(task, "hook.after", &journal_line(&h, &call.tool, &ran));
            if let Some((note, own)) = after_note(&h, &ran) {
                notes.push(note);
                words |= own;
            }
        }
        if notes.is_empty() {
            return out;
        }
        // What a hook writes may quote files: the calls after this one are
        // planned as after any content from outside.
        if words {
            let _ = node.set_tainted(task);
        }
        let note = notes.join("\n\n");
        let mut out = out;
        // At the end of the result; when that would make it too long to be
        // shown whole, at its start, where a cut does not reach.
        let room = galamay_node::result_body_limit();
        if out.body.chars().count() + note.chars().count() + 2 <= room {
            out.body = format!("{}\n\n{note}", out.body.trim_end());
        } else {
            out.body = format!("{note}\n\n{}", out.body);
        }
        out
    }
}

fn stops_of(batch: Option<&Batch>, id: &str) -> Stops {
    Stops(
        batch
            .map(|b| {
                std::iter::once(b.stop.clone())
                    .chain(b.call_stops.get(id).cloned())
                    .collect()
            })
            .unwrap_or_default(),
    )
}

impl CallHooks for HookRunner {
    fn wants(&self, task: &str, request: &Request) -> bool {
        let batch = self.batch(task);
        let tool = batch
            .as_deref()
            .and_then(|b| b.calls.get(&request.id))
            .map_or(request.tool.as_str(), |c| c.tool.as_str());
        if is_bookkeeping(tool) {
            return false;
        }
        let mut names = names_of(tool);
        names.push(&request.tool);
        !self.wanted(&names, HookWhen::Before).is_empty()
    }

    fn before(&self, task: &str, request: &Request) -> BeforeAnswer {
        let batch = self.batch(task);
        let (hooks, call) = self.hooks_for(HookWhen::Before, batch.as_deref(), request);
        let mut answer = BeforeAnswer::default();
        if hooks.is_empty() {
            return answer;
        }
        let stops = stops_of(batch.as_deref(), &request.id);
        let site = batch.as_ref().map_or("", |b| b.site.as_str());
        let stopped =
            "The call was stopped before the user's own hooks had passed it. Nothing was run.";
        let started = Instant::now();
        for h in hooks {
            if stops.is_set() {
                answer.refusal = Some(stopped.to_owned());
                return answer;
            }
            if started.elapsed() > Duration::from_secs(CHAIN_SECS) {
                answer.notes.push(
                    "The rest of your hooks were not run: they had taken too long, so the call was not run."
                        .into(),
                );
                answer.refusal = Some(format!(
                    "The user's own hooks took too long together, so this call was not run.{ASK_THE_USER}"
                ));
                return answer;
            }
            let input = document(&h, &call, site, None);
            let ran = self.run(&h, input, batch.as_deref(), &stops);
            answer.notes.push(journal_line(&h, &call.tool, &ran));
            if !ran.ok() {
                answer.tainted = !said(&ran).is_empty();
                answer.refusal = Some(refusal_text(&h, &ran));
                return answer;
            }
        }
        // The user may have stopped the task or lowered the chat's level
        // while the hooks ran.
        answer.refusal = if stops.is_set() {
            Some(stopped.to_owned())
        } else {
            batch.and_then(|b| (b.still_allowed)(&call.tool, &Value::Object(call.args.clone())))
        };
        answer
    }

    fn ran(&self, task: &str, request: &Request) {
        if let Some(r) = self.batches().get_mut(task) {
            r.ran.insert(request.id.clone());
        }
    }
}

#[cfg(test)]
mod tests;

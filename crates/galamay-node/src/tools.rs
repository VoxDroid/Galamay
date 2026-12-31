//! The tools of section 6 and strict checking of their arguments.

use serde_json::{Map, Value};

use crate::text::{quote, thousands};

/// Every tool, in the order the instructions list them.
pub const TOOLS: &[&str] = &[
    "galamay.help",
    "fs.list",
    "fs.stat",
    "fs.read",
    "fs.find",
    "fs.search",
    "fs.mkdir",
    "fs.outline",
    "fs.tree",
    "fs.count",
    "fs.hash",
    "fs.attach",
    "fs.write",
    "fs.edit",
    "fs.replace",
    "fs.copy",
    "fs.move",
    "fs.delete",
    "fs.diff",
    "fs.restore",
    "git.status",
    "git.diff",
    "git.log",
    "git.commit",
    "git.worktree_add",
    "git.worktree_remove",
    "fs.zip",
    "fs.unzip",
    "notes.read",
    "notes.write",
    "fs.patch",
    "notebook.read",
    "notebook.edit",
    "fs.watch",
    "fs.watch.read",
    "fs.watch.stop",
    "todo.write",
    "todo.read",
    "proc.run",
    "proc.shell",
    "proc.write",
    "proc.restart",
    "proc.read",
    "proc.stop",
    "proc.list",
    "proc.ports",
    "tools.list",
    "project.instructions",
    "skills.list",
    "skills.read",
    "web.fetch",
    "web.search",
    "http.request",
    "plan.enter",
    "plan.submit",
    "chat.list",
    "chat.ask",
    "chat.answer",
];

/// Largest arguments of a call to a connected server's tool, as JSON.
pub const EXTERNAL_ARGUMENTS_MAX: usize = 200_000;

/// Whether `tool` names no tool Galamay has built in.
pub(crate) fn is_unknown_tool(tool: &str) -> bool {
    !TOOLS.contains(&tool)
}

/// Why a call of an unknown tool is blocked, with the names closest to it.
pub(crate) fn unknown_tool_reason(tool: &str, names: &[&str]) -> String {
    let near = near_names(tool, names);
    let mut out = format!("There is no tool named `{}`.", quote(tool, 64));
    if near.is_empty() {
        let mut all: Vec<&str> = names.to_vec();
        all.truncate(40);
        out.push_str(&format!(" The tools are: {}.", all.join(", ")));
    } else {
        out.push_str(&format!(" Did you mean {}?", near.join(" or ")));
    }
    out
}

/// Up to three of `names` close to `tool`: the same last part after a dot,
/// or at most a third of the letters different.
pub(crate) fn near_names<'a>(tool: &str, names: &[&'a str]) -> Vec<&'a str> {
    let tool_l = tool.to_lowercase();
    let last = |s: &str| s.rsplit('.').next().unwrap_or("").to_string();
    let tool_last = last(&tool_l);
    let mut scored: Vec<(usize, &str)> = names
        .iter()
        .filter_map(|&n| {
            let n_l = n.to_lowercase();
            let d = edit_distance(&tool_l, &n_l);
            let limit = (tool_l.chars().count().max(3)) / 3;
            if d <= limit {
                Some((d, n))
            } else if !tool_last.is_empty() && last(&n_l) == tool_last {
                Some((limit + 1, n))
            } else {
                None
            }
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(3).map(|(_, n)| n).collect()
}

/// The number of one-letter changes from `a` to `b`; both are cut to 128
/// letters first, so the cost stays small.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().take(128).collect();
    let b: Vec<char> = b.chars().take(128).collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Whether `tool` only reads, by the tool registry
/// ([`galamay_protocol::tools`]). A read that fails does not stop the calls
/// after it in its batch; any other call that does not succeed, a change or
/// an unknown tool, stops the changes after it (section 9).
pub fn reads_only(tool: &str) -> bool {
    galamay_protocol::tools::reads_only(tool)
}

/// Whether an allowed call of `tool` can bring content to the AI, so the
/// calls after it in a batch are planned as tainted (section 7 item 8).
pub(crate) fn taints(tool: &str) -> bool {
    galamay_protocol::tools::tool_def(tool).is_some_and(|d| d.taints)
}

/// The old fixed number of entries per `fs.list` page. Pages are now as
/// long as fits in [`RESULT_BODY_CHARS`]; this is no longer used and is kept
/// only so code that names it still builds.
pub const LIST_PAGE_SIZE: u64 = 200;
/// Longest result body the node returns, in characters (Unicode scalar
/// values). Section 5 cuts a body after 8,000 characters; every body the
/// node makes fits, so the cut never hides part of a result. It must equal
/// `galamay_protocol::text::MAX_BODY_CHARS`; the engine, which depends on
/// both crates, checks that when it is compiled.
pub const RESULT_BODY_CHARS: usize = 8_000;
/// Fewest characters a result body can be limited to for a site (section 5,
/// "Result size per site"). It must equal
/// `galamay_protocol::text::MIN_BODY_CHARS`; the engine checks that when it
/// is compiled.
pub const RESULT_BODY_MIN_CHARS: usize = 4_000;

thread_local! {
    static BODY_LIMIT: std::cell::Cell<usize> = const { std::cell::Cell::new(RESULT_BODY_CHARS) };
}

/// Runs `f` with every result body the node makes on this thread limited to
/// `chars` characters instead of [`RESULT_BODY_CHARS`] (brought into the range
/// [`RESULT_BODY_MIN_CHARS`] to [`RESULT_BODY_CHARS`]). A page of a listing,
/// a search, a diff or a read is then made to fit, and its last line still
/// gives the exact offset to ask for next: paging works as it does at the
/// full size, only with shorter pages. The limit applies to the calls `f`
/// makes, on this thread, and is put back when `f` ends, also by a panic.
pub fn with_result_limit<R>(chars: usize, f: impl FnOnce() -> R) -> R {
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            BODY_LIMIT.with(|c| c.set(self.0));
        }
    }
    let was = BODY_LIMIT.with(|c| c.replace(chars.clamp(RESULT_BODY_MIN_CHARS, RESULT_BODY_CHARS)));
    let _restore = Restore(was);
    f()
}

/// The longest result body now being made on this thread, in characters:
/// [`RESULT_BODY_CHARS`] unless [`with_result_limit`] says less.
pub fn result_body_limit() -> usize {
    BODY_LIMIT.with(std::cell::Cell::get)
}

/// The most bytes of a file one `fs.read` returns, for the limit in force:
/// its header and notes take the rest. With the full size it is 6,200, so the
/// most the tool allows ([`READ_MAX`]) is unchanged.
pub(crate) fn read_bytes_cap() -> u64 {
    result_body_limit().saturating_sub(1_800) as u64
}
/// Most entries named in [`crate::FolderContents::sample`].
pub const CONTENTS_SAMPLE: usize = 20;
/// Longest path shown in a plan, in characters: each effect path, each
/// sample path and each path inside a summary or reason. A longer one keeps
/// its start and end around `…` and ends with a note giving its full length
/// in characters. Only what is shown is shortened; the call acts on the real
/// path.
pub const PREVIEW_PATH_CHARS: usize = 512;
/// Longest summary, and longest reason, of a plan, in characters. A longer
/// one loses its middle, replaced by a note saying how much was left out.
pub const PREVIEW_TEXT_CHARS: usize = 2_048;
/// Most characters of text in one [`crate::Planned`]: its summary, reason,
/// effects (one per call with an operation name and up to two paths, or one
/// `overwrite` with one path per file of a several-file change) and folder
/// sample together. The call id and tool name are not counted; they are
/// returned exactly as they were received.
pub const PLANNED_TEXT_MAX: usize = 2 * PREVIEW_TEXT_CHARS
    + galamay_protocol::wire::MAX_PREVIEW_EFFECTS * (16 + PREVIEW_PATH_CHARS)
    + CONTENTS_SAMPLE * PREVIEW_PATH_CHARS;
const _: () = assert!(
    galamay_protocol::wire::MAX_PREVIEW_EFFECTS * (16 + PREVIEW_PATH_CHARS)
        >= 16 + 2 * PREVIEW_PATH_CHARS
);
/// Default `max_bytes` for `fs.read`.
pub const READ_DEFAULT: u64 = 6_000;
/// Largest `max_bytes` for `fs.read` (a result body holds at most 8,000
/// characters).
pub const READ_MAX: u64 = 6_000;
/// Largest `offset` accepted for `fs.read`.
const OFFSET_MAX: u64 = i64::MAX as u64;
/// Default `lines` for `fs.read` by lines.
pub const READ_LINES_DEFAULT: u64 = 400;
/// Largest `lines` for `fs.read` by lines.
pub const READ_LINES_MAX: u64 = 2_000;
/// Most files and folders one `fs.zip` names; with the archive itself they
/// fill the five effects of a preview.
pub const ZIP_SOURCES_MAX: usize = 4;
/// Most bytes of the notes kept for one granted folder.
pub const NOTES_MAX: usize = 6_000;
/// Most files of one `fs.read` with `paths`.
pub const READ_PATHS_MAX: usize = 5;
/// Default `max_bytes` of `fs.read` with `hex`.
pub const HEX_DEFAULT: u64 = 512;
/// Largest `max_bytes` of `fs.read` with `hex`: 64 lines of 16 bytes.
pub const HEX_MAX: u64 = 1_024;
/// Most edits in one `fs.edit`.
pub const EDITS_MAX: usize = 20;
/// Most files one `fs.replace` or several-file `fs.edit` changes: one
/// `overwrite` effect each (section 3, `MAX_PREVIEW_EFFECTS`).
pub const REWRITE_FILES_MAX: usize = galamay_protocol::wire::MAX_PREVIEW_EFFECTS;
/// Longest `old` or `new` of `fs.replace`, in bytes.
pub const REPLACE_TEXT_MAX: usize = 100_000;
/// Default `depth` of `fs.tree`.
pub const TREE_DEPTH_DEFAULT: u64 = 3;
/// Largest `depth` of `fs.tree`.
pub const TREE_DEPTH_MAX: u64 = 8;
/// Default `depth` for `fs.find` and `fs.search`.
pub const FIND_DEPTH_DEFAULT: u64 = 8;
/// Largest `depth` for `fs.find` and `fs.search`.
pub const FIND_DEPTH_MAX: u64 = 32;
/// Longest `pattern` of `fs.find` and `fs.search`, and longest `text` of
/// `fs.search`, in characters.
pub const FIND_TEXT_MAX: usize = 200;
/// Largest `content` for `fs.write`, in bytes.
pub const WRITE_MAX: usize = 10 * 1024 * 1024;
/// The answer to an `fs.list` call that still passes `page`. Pages counted
/// from the start could skip an entry when the length of a line changed
/// between two calls, so only `offset` is accepted.
const LIST_PAGE_GONE: &str = "fs.list has no argument `page`. Use `offset` instead: leave it out to start at the beginning, and to continue, pass the number from the last line of the previous result, as in \"offset\": 105.";

/// A call whose arguments passed the checks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ToolCall {
    Run(RunArgs),
    Proc(ProcCall),
    ToolsList {
        server: String,
        offset: u64,
    },
    /// `galamay.help`: the long guidance for a tool or a topic.
    Help {
        topic: Option<String>,
    },
    List {
        path: String,
        /// The entry to start at (from 0) in the listing's order.
        offset: u64,
    },
    Stat {
        path: String,
    },
    Read {
        path: String,
        offset: u64,
        max_bytes: u64,
    },
    ReadLines {
        path: String,
        /// The first line to return, from 1.
        line: u64,
        lines: u64,
    },
    ReadMany {
        paths: Vec<String>,
        max_bytes: u64,
    },
    NotesRead {
        path: String,
    },
    Zip {
        paths: Vec<String>,
        to: String,
    },
    Unzip {
        path: String,
        to: String,
    },
    NotesWrite {
        path: String,
        content: String,
        append: bool,
    },
    ReadTail {
        path: String,
        lines: u64,
    },
    ReadHex {
        path: String,
        offset: u64,
        max_bytes: u64,
    },
    Count {
        path: String,
        pattern: Option<String>,
        depth: u64,
        all: bool,
    },
    Hash {
        path: String,
        sha512: bool,
    },
    Attach {
        path: String,
    },
    Find {
        path: String,
        pattern: Option<String>,
        depth: u64,
        offset: u64,
        all: bool,
    },
    Search {
        path: String,
        text: String,
        pattern: Option<String>,
        ignore_case: bool,
        regex: bool,
        depth: u64,
        offset: u64,
    },
    Outline {
        path: String,
        name: Option<String>,
        pattern: Option<String>,
        depth: u64,
        offset: u64,
    },
    Tree {
        path: String,
        depth: u64,
        all: bool,
        offset: u64,
    },
    Replace {
        path: String,
        old: String,
        new: String,
        regex: bool,
        ignore_case: bool,
        pattern: Option<String>,
        depth: u64,
    },
    EditMany {
        /// Each file and its edits, in the order given.
        files: Vec<FileEdits>,
    },
    Mkdir {
        path: String,
    },
    Diff {
        path: String,
        other: Option<String>,
        /// Compare with the version before Galamay's latest change, not its
        /// first, in this task.
        last: bool,
        offset: u64,
    },
    Restore {
        path: String,
        last: bool,
    },
    Git(GitCall),
    Write {
        path: String,
        content: String,
        overwrite: bool,
        append: bool,
    },
    Edit {
        path: String,
        /// Each `(old, new)` pair, in the order given.
        edits: Vec<(String, String)>,
    },
    Copy {
        from: String,
        to: String,
    },
    Move {
        from: String,
        to: String,
    },
    Delete {
        path: String,
    },
    /// `fs.patch`: a unified diff, already parsed. `root` is the folder its
    /// relative paths start from.
    Patch {
        root: Option<String>,
        files: Vec<crate::patch::FilePatch>,
    },
    /// `notebook.read`.
    NotebookRead {
        path: String,
        offset: u64,
        cell: Option<u64>,
    },
    /// `notebook.edit`.
    NotebookEdit {
        path: String,
        edits: Vec<crate::notebook::CellEdit>,
    },
    /// `fs.watch`, `fs.watch.read` and `fs.watch.stop`, which the engine runs.
    Watch(WatchCall),
}

/// A call of a watch tool (section 6, "Watching"): the engine keeps the
/// watches, the node only checks the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchCall {
    /// `fs.watch`.
    Start {
        /// The file or folder, as given.
        path: String,
        /// Whether everything below a folder is watched.
        recursive: bool,
    },
    /// `fs.watch.read`.
    Read {
        /// The watch id, such as w3.
        id: String,
    },
    /// `fs.watch.stop`.
    Stop {
        /// The watch id.
        id: String,
    },
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "a number",
        Value::String(_) => "text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

struct Args<'a> {
    tool: &'a str,
    map: Option<&'a Map<String, Value>>,
}

impl<'a> Args<'a> {
    fn get(&self, key: &str) -> Option<&'a Value> {
        self.map.and_then(|m| m.get(key))
    }

    fn string(&self, key: &str) -> Result<&'a str, String> {
        match self.get(key) {
            None | Some(Value::Null) => {
                Err(format!("{} needs the argument `{key}` (text).", self.tool))
            }
            Some(Value::String(s)) => Ok(s),
            Some(v) => Err(format!(
                "Argument `{key}` of {} must be text, but it is {}.",
                self.tool,
                type_name(v)
            )),
        }
    }

    /// Optional text of 1 to `max` characters with no control characters.
    fn opt_text(&self, key: &str, max: usize) -> Result<Option<String>, String> {
        match self.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(_)) => self.text(key, max).map(Some),
            Some(v) => Err(format!(
                "Argument `{key}` of {} must be text, but it is {}.",
                self.tool,
                type_name(v)
            )),
        }
    }

    /// Text of 1 to `max` characters with no control characters.
    fn text(&self, key: &str, max: usize) -> Result<String, String> {
        let s = self.string(key)?;
        let n = s.chars().count();
        if n == 0 || n > max || s.chars().any(char::is_control) {
            return Err(format!(
                "Argument `{key}` of {} must be 1 to {max} characters on one line.",
                self.tool
            ));
        }
        Ok(s.to_string())
    }

    fn opt_bool(&self, key: &str, default: bool) -> Result<bool, String> {
        match self.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(v) => Err(format!(
                "Argument `{key}` of {} must be true or false, but it is {}.",
                self.tool,
                type_name(v)
            )),
        }
    }

    fn opt_uint(&self, key: &str, default: u64, min: u64, max: u64) -> Result<u64, String> {
        Ok(self.maybe_uint(key, min, max)?.unwrap_or(default))
    }

    /// A whole number from `min` to `max`, or `None` when it is absent or
    /// null.
    fn maybe_uint(&self, key: &str, min: u64, max: u64) -> Result<Option<u64>, String> {
        match self.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(v) if (min..=max).contains(&v) => Ok(Some(v)),
                _ => Err(format!(
                    "Argument `{key}` of {} must be a whole number from {} to {}.",
                    self.tool,
                    thousands(min),
                    thousands(max)
                )),
            },
            Some(v) => Err(format!(
                "Argument `{key}` of {} must be a whole number, but it is {}.",
                self.tool,
                type_name(v)
            )),
        }
    }
}

/// Names a model was seen to use for the arguments of `fs.copy` and
/// `fs.move`: each is read as the argument named first.
const ALIASES: &[(&str, &[&str])] = &[
    ("from", &["source", "src"]),
    ("to", &["destination", "dst"]),
];

/// The arguments of `fs.copy` or `fs.move` with an alias (`source`, `src`,
/// `destination`, `dst`) read as `from` or `to`. A value given under two
/// names that differ is refused instead of choosing one: the call could
/// otherwise copy or move to a place the AI did not mean.
fn rename_aliases(tool: &str, map: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = map.clone();
    for (name, aliases) in ALIASES {
        let mut given: Vec<(&str, &Value)> = Vec::new();
        for key in std::iter::once(name).chain(aliases.iter()) {
            if let Some(v) = map.get(*key).filter(|v| !v.is_null()) {
                given.push((*key, v));
            }
        }
        for alias in *aliases {
            out.remove(*alias);
        }
        if let Some((first_key, first)) = given.first() {
            if let Some((other_key, _)) = given.iter().find(|(_, v)| v != first) {
                return Err(format!(
                    "{tool} got `{first_key}` and `{other_key}` with different values. They name the same argument: give `{name}` once."
                ));
            }
            out.insert((*name).to_string(), (*first).clone());
        }
    }
    Ok(out)
}

/// Checks a tool name and its arguments. Unknown tools, unknown or missing
/// arguments and wrong types are refused with a plain message that never
/// echoes more than a short piece of the input.
pub(crate) fn parse_call(tool: &str, args: &Value) -> Result<ToolCall, String> {
    let allowed: &[&str] = match tool {
        "galamay.help" => &["topic"],
        "fs.list" => &["path", "offset"],
        "fs.stat" | "fs.mkdir" | "fs.delete" | "fs.attach" => &["path"],
        "fs.read" => &[
            "path",
            "paths",
            "offset",
            "max_bytes",
            "line",
            "lines",
            "tail",
            "hex",
        ],
        "fs.count" => &["path", "pattern", "depth", "all"],
        "fs.hash" => &["path", "algorithm"],
        "fs.find" => &["path", "pattern", "depth", "offset", "all"],
        "fs.search" => &[
            "path",
            "text",
            "pattern",
            "ignore_case",
            "regex",
            "depth",
            "offset",
        ],
        "fs.outline" => &["path", "name", "pattern", "depth", "offset"],
        "fs.tree" => &["path", "depth", "all", "offset"],
        "fs.write" => &["path", "content", "overwrite", "append"],
        "fs.edit" => &["path", "edits", "files"],
        "fs.replace" => &[
            "path",
            "old",
            "new",
            "regex",
            "ignore_case",
            "pattern",
            "depth",
        ],
        "fs.copy" | "fs.move" => &["from", "to"],
        "fs.diff" => &["path", "other", "before", "offset"],
        "fs.restore" => &["path", "before"],
        "git.status" => &["path"],
        "git.diff" => &["path", "staged", "commit", "offset"],
        "git.log" => &["path", "count", "offset"],
        "git.commit" => &["paths", "message"],
        "git.worktree_add" | "git.worktree_remove" => &["path", "name"],
        "fs.zip" => &["paths", "to"],
        "fs.unzip" => &["path", "to"],
        "notes.read" => &["path"],
        "notes.write" => &["path", "content", "append"],
        "fs.patch" => &["root", "patch"],
        "notebook.read" => &["path", "offset", "cell"],
        "notebook.edit" => &["path", "edits"],
        "fs.watch" => &["path", "recursive"],
        "fs.watch.read" | "fs.watch.stop" => &["id"],
        "todo.write" => &["items", "todos"],
        "todo.read" => &[],
        "plan.enter" => &[],
        "plan.submit" => &["text"],
        "chat.list" => &[],
        "chat.ask" => &["to", "text"],
        "chat.answer" => &["id", "wait_secs"],
        "proc.run" => &[
            "program",
            "args",
            "cwd",
            "background",
            "wait_secs",
            "until",
            "at_limit",
            "limit_secs",
            "input",
        ],
        "proc.shell" => &[
            "command",
            "cwd",
            "terminal",
            "shell",
            "fresh",
            "wait_secs",
            "at_limit",
        ],
        "proc.write" => &["id", "text", "enter", "end", "wait_secs", "until"],
        "proc.read" => &[
            "id",
            "tail",
            "line",
            "lines",
            "search",
            "ignore_case",
            "wait_secs",
            "until",
        ],
        "proc.stop" | "proc.restart" => &["id"],
        "proc.list" => &[],
        "proc.ports" => &["stop"],
        "tools.list" => &["server", "offset"],
        "project.instructions" => &["path"],
        "skills.list" => &[],
        "skills.read" => &["name"],
        _ => {
            return Err(format!(
                "There is no tool named `{}`. The tools are: {}.",
                quote(tool, 64),
                TOOLS.join(", ")
            ));
        }
    };
    let map = match args {
        Value::Null => None,
        Value::Object(m) => Some(m),
        other => {
            return Err(format!(
                "The arguments of {tool} must be an object, but they are {}.",
                type_name(other)
            ));
        }
    };
    let renamed;
    let map = match map {
        Some(m) if matches!(tool, "fs.copy" | "fs.move") => {
            renamed = rename_aliases(tool, m)?;
            Some(&renamed)
        }
        other => other,
    };
    if let Some(m) = map {
        if tool == "fs.list" && m.contains_key("page") {
            return Err(LIST_PAGE_GONE.into());
        }
        if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "{tool} has no argument `{}`. Its arguments are: {}.",
                quote(k, 64),
                allowed.join(", ")
            ));
        }
    }
    let a = Args { tool, map };
    Ok(match tool {
        "fs.list" => {
            let path = a.string("path")?.to_string();
            let offset = a.opt_uint("offset", 0, 0, OFFSET_MAX)?;
            ToolCall::List { path, offset }
        }
        "fs.stat" => ToolCall::Stat {
            path: a.string("path")?.to_string(),
        },
        "fs.read" if a.get("paths").is_some() => {
            if ["path", "offset", "line", "lines", "tail", "hex"]
                .iter()
                .any(|k| a.get(k).is_some())
            {
                return Err("fs.read with paths takes only max_bytes besides; read one file with path for offset, lines, tail or hex.".into());
            }
            let paths = match a.get("paths") {
                Some(Value::Array(v)) if (2..=READ_PATHS_MAX).contains(&v.len()) => v
                    .iter()
                    .map(|p| p.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>(),
                _ => None,
            }
            .ok_or_else(|| {
                format!(
                    "Argument `paths` of fs.read must be a list of 2 to {READ_PATHS_MAX} paths."
                )
            })?;
            ToolCall::ReadMany {
                paths,
                max_bytes: a.opt_uint("max_bytes", READ_DEFAULT, 1, READ_MAX)?,
            }
        }
        "fs.read" if a.get("tail").is_some() => {
            if ["offset", "max_bytes", "line", "lines", "hex"]
                .iter()
                .any(|k| a.get(k).is_some())
            {
                return Err("fs.read with tail takes only path.".into());
            }
            ToolCall::ReadTail {
                path: a.string("path")?.to_string(),
                lines: a.opt_uint("tail", READ_LINES_DEFAULT, 1, READ_LINES_MAX)?,
            }
        }
        "fs.read" if a.opt_bool("hex", false)? => {
            if a.get("line").is_some() || a.get("lines").is_some() {
                return Err(
                    "fs.read with hex reads by bytes (offset, max_bytes), not by lines.".into(),
                );
            }
            ToolCall::ReadHex {
                path: a.string("path")?.to_string(),
                offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
                max_bytes: a.opt_uint("max_bytes", HEX_DEFAULT, 1, HEX_MAX)?,
            }
        }
        "fs.count" => ToolCall::Count {
            path: a.string("path")?.to_string(),
            pattern: a.opt_text("pattern", FIND_TEXT_MAX)?,
            depth: a.opt_uint("depth", FIND_DEPTH_MAX, 1, FIND_DEPTH_MAX)?,
            all: a.opt_bool("all", false)?,
        },
        "fs.attach" => ToolCall::Attach {
            path: a.string("path")?.to_string(),
        },
        "fs.hash" => ToolCall::Hash {
            path: a.string("path")?.to_string(),
            sha512: match a.opt_text("algorithm", 16)?.as_deref() {
                None | Some("sha256") => false,
                Some("sha512") => true,
                Some(other) => {
                    return Err(format!(
                        "fs.hash knows sha256 and sha512, not `{}`.",
                        quote(other, 16)
                    ));
                }
            },
        },
        "fs.read" if a.get("line").is_some() || a.get("lines").is_some() => {
            if a.get("offset").is_some() || a.get("max_bytes").is_some() {
                return Err("fs.read reads either by bytes (offset, max_bytes) or by lines (line, lines), not both in one call.".into());
            }
            ToolCall::ReadLines {
                path: a.string("path")?.to_string(),
                line: a.opt_uint("line", 1, 1, OFFSET_MAX)?,
                lines: a.opt_uint("lines", READ_LINES_DEFAULT, 1, READ_LINES_MAX)?,
            }
        }
        "fs.read" => ToolCall::Read {
            path: a.string("path")?.to_string(),
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            max_bytes: a.opt_uint("max_bytes", READ_DEFAULT, 1, READ_MAX)?,
        },
        "fs.find" => ToolCall::Find {
            path: a.string("path")?.to_string(),
            pattern: a.opt_text("pattern", FIND_TEXT_MAX)?,
            depth: a.opt_uint("depth", FIND_DEPTH_DEFAULT, 1, FIND_DEPTH_MAX)?,
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            all: a.opt_bool("all", false)?,
        },
        "fs.search" => {
            let text = a.text("text", FIND_TEXT_MAX)?;
            let ignore_case = a.opt_bool("ignore_case", false)?;
            let regex = a.opt_bool("regex", false)?;
            if regex {
                build_regex(&text, ignore_case, "fs.search")?;
            }
            ToolCall::Search {
                path: a.string("path")?.to_string(),
                text,
                pattern: a.opt_text("pattern", FIND_TEXT_MAX)?,
                ignore_case,
                regex,
                depth: a.opt_uint("depth", FIND_DEPTH_DEFAULT, 1, FIND_DEPTH_MAX)?,
                offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            }
        }
        "fs.outline" => ToolCall::Outline {
            path: a.string("path")?.to_string(),
            name: a.opt_text("name", FIND_TEXT_MAX)?,
            pattern: a.opt_text("pattern", FIND_TEXT_MAX)?,
            depth: a.opt_uint("depth", FIND_DEPTH_DEFAULT, 1, FIND_DEPTH_MAX)?,
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
        },
        "fs.tree" => ToolCall::Tree {
            path: a.string("path")?.to_string(),
            depth: a.opt_uint("depth", TREE_DEPTH_DEFAULT, 1, TREE_DEPTH_MAX)?,
            all: a.opt_bool("all", false)?,
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
        },
        "fs.replace" => {
            let old = a.string("old")?.to_string();
            let new = a.string("new")?.to_string();
            if old.is_empty() {
                return Err("The old text of fs.replace is empty; it must be text to find.".into());
            }
            if old.len() > REPLACE_TEXT_MAX || new.len() > REPLACE_TEXT_MAX {
                return Err(format!(
                    "old and new of fs.replace may be at most {} bytes each.",
                    thousands(REPLACE_TEXT_MAX as u64)
                ));
            }
            let ignore_case = a.opt_bool("ignore_case", false)?;
            let regex = a.opt_bool("regex", false)?;
            if regex {
                build_regex(&old, ignore_case, "fs.replace")?;
            }
            ToolCall::Replace {
                path: a.string("path")?.to_string(),
                old,
                new,
                regex,
                ignore_case,
                pattern: a.opt_text("pattern", FIND_TEXT_MAX)?,
                depth: a.opt_uint("depth", FIND_DEPTH_DEFAULT, 1, FIND_DEPTH_MAX)?,
            }
        }
        "fs.mkdir" => ToolCall::Mkdir {
            path: a.string("path")?.to_string(),
        },
        "fs.zip" => ToolCall::Zip {
            paths: match a.get("paths") {
                Some(Value::Array(v)) if (1..=ZIP_SOURCES_MAX).contains(&v.len()) => v
                    .iter()
                    .map(|p| p.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>(),
                _ => None,
            }
            .ok_or_else(|| {
                format!(
                    "Argument `paths` of fs.zip must be a list of 1 to {ZIP_SOURCES_MAX} paths."
                )
            })?,
            to: a.string("to")?.to_string(),
        },
        "fs.unzip" => ToolCall::Unzip {
            path: a.string("path")?.to_string(),
            to: a.string("to")?.to_string(),
        },
        "notes.read" => ToolCall::NotesRead {
            path: a.string("path")?.to_string(),
        },
        "notes.write" => {
            let content = a.string("content")?;
            if content.len() > NOTES_MAX {
                return Err(format!(
                    "Notes hold at most {} bytes; this content has {}.",
                    thousands(NOTES_MAX as u64),
                    thousands(content.len() as u64)
                ));
            }
            ToolCall::NotesWrite {
                path: a.string("path")?.to_string(),
                content: content.to_string(),
                append: a.opt_bool("append", false)?,
            }
        }
        "fs.write" => {
            let content = a.string("content")?;
            if content.len() > WRITE_MAX {
                return Err(format!(
                    "The content for fs.write is too large ({} bytes; at most {} are accepted).",
                    thousands(content.len() as u64),
                    thousands(WRITE_MAX as u64)
                ));
            }
            let overwrite = a.opt_bool("overwrite", false)?;
            let append = a.opt_bool("append", false)?;
            if overwrite && append {
                return Err("fs.write takes overwrite or append, not both: overwrite replaces the file, append adds to its end.".into());
            }
            ToolCall::Write {
                path: a.string("path")?.to_string(),
                content: content.to_string(),
                overwrite,
                append,
            }
        }
        "fs.patch" => {
            let text = a.string("patch")?;
            ToolCall::Patch {
                root: a.opt_text("root", 32_768)?,
                files: crate::patch::parse(text)?,
            }
        }
        "notebook.read" => ToolCall::NotebookRead {
            path: a.string("path")?.to_string(),
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            cell: a.maybe_uint("cell", 0, OFFSET_MAX)?,
        },
        "notebook.edit" => ToolCall::NotebookEdit {
            path: a.string("path")?.to_string(),
            edits: crate::notebook::parse_edits(a.get("edits"))?,
        },
        "fs.watch" => ToolCall::Watch(WatchCall::Start {
            path: a.string("path")?.to_string(),
            recursive: a.opt_bool("recursive", false)?,
        }),
        "fs.watch.read" => ToolCall::Watch(WatchCall::Read { id: watch_id(&a)? }),
        "fs.watch.stop" => ToolCall::Watch(WatchCall::Stop { id: watch_id(&a)? }),
        "proc.run" => ToolCall::Run(run_args(&a)?),
        "galamay.help" => ToolCall::Help {
            topic: a.opt_text("topic", 64)?,
        },
        "tools.list" => ToolCall::ToolsList {
            server: a.string("server")?.to_string(),
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
        },
        "proc.read" | "proc.stop" | "proc.list" | "proc.restart" | "proc.ports" | "proc.shell"
        | "proc.write" => ToolCall::Proc(proc_args(tool, &a)?),
        "todo.write" => {
            let (items, note) = parse_todos(a.get("items").or_else(|| a.get("todos")))?;
            ToolCall::Proc(ProcCall::TodoWrite { items, note })
        }
        "todo.read" => ToolCall::Proc(ProcCall::TodoRead),
        "project.instructions" => ToolCall::Proc(ProcCall::ProjectInstructions {
            path: a.opt_text("path", 32_768)?,
        }),
        "skills.list" => ToolCall::Proc(ProcCall::SkillsList),
        "skills.read" => ToolCall::Proc(ProcCall::SkillsRead {
            name: a.text("name", SKILL_NAME_MAX)?,
        }),
        "plan.enter" => ToolCall::Proc(ProcCall::PlanEnter),
        "plan.submit" => ToolCall::Proc(ProcCall::PlanSubmit {
            text: plan_text(&a)?,
        }),
        "fs.diff" => ToolCall::Diff {
            path: a.string("path")?.to_string(),
            other: a.opt_text("other", 32_768)?,
            last: parse_before(&a)?,
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
        },
        "fs.restore" => ToolCall::Restore {
            path: a.string("path")?.to_string(),
            last: parse_before(&a)?,
        },
        "git.status" => ToolCall::Git(GitCall::Status {
            path: a.string("path")?.to_string(),
        }),
        "git.diff" => {
            let commit = a.opt_text("commit", 200)?;
            if let Some(c) = &commit {
                check_revision(c)?;
            }
            let staged = a.opt_bool("staged", false)?;
            if staged && commit.is_some() {
                return Err("git.diff takes staged or commit, not both.".into());
            }
            ToolCall::Git(GitCall::Diff {
                path: a.string("path")?.to_string(),
                staged,
                commit,
                offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            })
        }
        "git.log" => ToolCall::Git(GitCall::Log {
            path: a.string("path")?.to_string(),
            count: a.opt_uint("count", 20, 1, 100)?,
            offset: a.opt_uint("offset", 0, 0, 1_000_000)?,
        }),
        "git.worktree_add" => ToolCall::Git(GitCall::WorktreeAdd {
            path: a.string("path")?.to_string(),
            name: a.string("name")?.to_string(),
        }),
        "git.worktree_remove" => ToolCall::Git(GitCall::WorktreeRemove {
            path: a.string("path")?.to_string(),
            name: a.string("name")?.to_string(),
        }),
        "git.commit" => {
            let message = a.string("message")?.replace("\r\n", "\n");
            if message.trim().is_empty() {
                return Err("The message of git.commit is empty.".into());
            }
            if message.chars().count() > COMMIT_MESSAGE_MAX
                || message
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t')
            {
                return Err(format!(
                    "The message of git.commit must be at most {COMMIT_MESSAGE_MAX} characters, with no control characters but line breaks and tabs."
                ));
            }
            let paths = match a.get("paths") {
                Some(Value::Array(v)) if !v.is_empty() && v.len() <= COMMIT_PATHS_MAX => v
                    .iter()
                    .map(|p| p.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>(),
                _ => None,
            }
            .ok_or_else(|| {
                format!("Argument `paths` of git.commit must be a list of 1 to {COMMIT_PATHS_MAX} paths.")
            })?;
            ToolCall::Git(GitCall::Commit { paths, message })
        }
        "fs.edit" => {
            match (a.get("files"), a.get("path"), a.get("edits")) {
                (Some(files), None, None) => ToolCall::EditMany {
                    files: parse_file_edits(files)?,
                },
                (None, Some(_), _) => ToolCall::Edit {
                    path: a.string("path")?.to_string(),
                    edits: parse_edits(a.get("edits"))?,
                },
                (Some(_), _, _) => {
                    return Err("fs.edit takes path and edits for one file, or files for several, not both.".into());
                }
                (None, None, _) => {
                    return Err("fs.edit needs path and edits, or files.".into());
                }
            }
        }
        "fs.copy" => ToolCall::Copy {
            from: a.string("from")?.to_string(),
            to: a.string("to")?.to_string(),
        },
        "fs.move" => ToolCall::Move {
            from: a.string("from")?.to_string(),
            to: a.string("to")?.to_string(),
        },
        "fs.delete" => ToolCall::Delete {
            path: a.string("path")?.to_string(),
        },
        // Never one of the tools above by accident.
        _ => return Err(unknown_tool_reason(tool, TOOLS)),
    })
}

/// The `id` of `fs.watch.read` and `fs.watch.stop`: w and a number.
fn watch_id(a: &Args<'_>) -> Result<String, String> {
    let id = a.text("id", 16)?;
    let valid = id.len() >= 2 && id.starts_with('w') && id[1..].bytes().all(|b| b.is_ascii_digit());
    if !valid {
        return Err(format!(
            "`{}` is not a watch id. Watch ids look like w2; fs.watch returns them.",
            quote(&id, 16)
        ));
    }
    Ok(id)
}

/// Checks the arguments of a watch tool, as the node does when it plans the
/// call.
pub fn parse_watch_call(tool: &str, args: &Value) -> Result<WatchCall, String> {
    match parse_call(tool, args)? {
        ToolCall::Watch(w) => Ok(w),
        _ => Err(format!("{} is not a watch tool.", quote(tool, 64))),
    }
}

/// Longest `program` of `proc.run`, in characters.
pub const PROGRAM_MAX: usize = 1_024;
/// Most `args` of `proc.run`.
pub const RUN_ARGS_MAX: usize = 100;
/// Longest wait of a command in the foreground, in seconds.
pub const WAIT_MAX: u64 = 3_600;
/// Longest first wait of a command started in the background, in seconds.
pub const BACKGROUND_WAIT_MAX: u64 = 60;
/// Most lines one `proc.read` returns.
pub const PROC_READ_LINES_MAX: u64 = 400;

/// The arguments of `proc.run` (section 6, "Commands").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunArgs {
    /// The program, as given.
    pub program: String,
    /// The arguments.
    pub args: Vec<String>,
    /// The working folder, as given.
    pub cwd: String,
    /// Whether it starts in the background.
    pub background: bool,
    /// The wait, in seconds, when given.
    pub wait_secs: Option<u64>,
    /// A text that ends the wait.
    pub until: Option<String>,
    /// Whether it is stopped when the wait ends.
    pub stop_at_limit: bool,
    /// When it is stopped at the latest, in seconds.
    pub limit_secs: Option<u64>,
    /// Whether its standard input stays open.
    pub input: bool,
}

/// Longest `command` of `proc.shell`, in characters.
pub const SHELL_COMMAND_MAX: usize = 6_000;
/// Longest `text` of `proc.write`, in characters.
pub const INPUT_TEXT_MAX: usize = 4_000;
/// Longest name of a terminal, in characters.
pub const TERMINAL_NAME_MAX: usize = 32;

/// The arguments of `proc.shell` (section 6, "Terminals").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCall {
    /// The line, or lines, to run.
    pub command: String,
    /// The folder, when given.
    pub cwd: Option<String>,
    /// The terminal's name.
    pub terminal: String,
    /// The shell, when given: one of [`SHELLS`].
    pub shell: Option<String>,
    /// Whether the terminal starts over.
    pub fresh: bool,
    /// The wait, in seconds, when given.
    pub wait_secs: Option<u64>,
    /// Whether the line is stopped when the wait ends.
    pub stop_at_limit: bool,
}

/// The shells `proc.shell` runs on this system, the usual one first.
pub const SHELLS: &[&str] = if cfg!(windows) {
    &["powershell", "pwsh"]
} else {
    &["bash", "zsh", "sh"]
};

/// What `proc.read` returns (section 6, "Commands").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadForm {
    /// The new lines since this chat last read.
    New,
    /// The last lines.
    Tail(u64),
    /// A range of lines, from 1.
    Range {
        /// The first line.
        line: u64,
        /// How many.
        lines: u64,
    },
    /// The lines that contain a text.
    Search {
        /// The text.
        text: String,
        /// Whether letter case is ignored.
        ignore_case: bool,
        /// The line to start from.
        line: u64,
    },
}

/// A call of `proc.read`, `proc.stop` or `proc.list`, which the engine runs
/// itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProcCall {
    /// `proc.read`.
    Read {
        /// The process id.
        id: String,
        /// What to return.
        form: ReadForm,
        /// How long to wait for new output, in seconds.
        wait_secs: u64,
        /// A text that ends the wait.
        until: Option<String>,
    },
    /// `proc.stop`.
    Stop {
        /// The process id.
        id: String,
    },
    /// `proc.restart`. The node never runs it: the engine turns it into a
    /// `proc.run` of what the process ran.
    Restart {
        /// The process id.
        id: String,
    },
    /// `proc.shell`. The node never sees it: the engine turns it into the
    /// `proc.run` of the shell.
    Shell(ShellCall),
    /// `proc.write`.
    Write {
        /// The process id.
        id: String,
        /// The text.
        text: String,
        /// Whether a line end follows it.
        enter: bool,
        /// Whether the input is closed after it.
        end: bool,
        /// How long to wait for output, in seconds, when given.
        wait_secs: Option<u64>,
        /// A text that ends the wait.
        until: Option<String>,
    },
    /// `proc.list`.
    List,
    /// `proc.ports`: the ports of the chat's processes, or with `stop` the
    /// process that holds that port is stopped.
    Ports {
        /// The port to free.
        stop: Option<u16>,
    },
    /// `todo.write`: each item's text and status.
    TodoWrite {
        /// The items, in order.
        items: Vec<(String, String)>,
        /// What had to be cut or left out, for the AI.
        note: Option<String>,
    },
    /// `todo.read`.
    TodoRead,
    /// `project.instructions`: the instruction files of a folder inside a
    /// granted folder, or of every granted folder.
    ProjectInstructions {
        /// The folder, as the AI wrote it.
        path: Option<String>,
    },
    /// `skills.list`.
    SkillsList,
    /// `skills.read`.
    SkillsRead {
        /// The skill's name.
        name: String,
    },
    /// `plan.enter`: turns on plan mode for the chat.
    PlanEnter,
    /// `plan.submit`: the plan text, for the user to approve or reject.
    PlanSubmit {
        /// The plan.
        text: String,
    },
}

/// A call of a git tool (section 6, "Git").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitCall {
    /// `git.status`.
    Status { path: String },
    /// `git.diff`.
    Diff {
        path: String,
        staged: bool,
        commit: Option<String>,
        offset: u64,
    },
    /// `git.log`.
    Log {
        path: String,
        count: u64,
        offset: u64,
    },
    /// `git.commit`.
    Commit { paths: Vec<String>, message: String },
    /// `git.worktree_add`.
    WorktreeAdd { path: String, name: String },
    /// `git.worktree_remove`.
    WorktreeRemove { path: String, name: String },
}

/// Longest message of `git.commit`, in characters.
pub const COMMIT_MESSAGE_MAX: usize = 5_000;
/// Most paths of one `git.commit`.
pub const COMMIT_PATHS_MAX: usize = 100;
/// Most items of `todo.write`.
pub const TODO_ITEMS_MAX: usize = 50;
/// Longest text of one `todo.write` item, in characters.
pub const TODO_TEXT_MAX: usize = 300;
/// The items `todo.write` keeps, and what had to be changed to keep them.
type TodoWritten = (Vec<(String, String)>, Option<String>);
/// Longest skill name `skills.read` accepts, in characters (a longer one
/// names no skill).
pub const SKILL_NAME_MAX: usize = 64;
/// Longest plan of `plan.submit`, in characters.
pub const PLAN_TEXT_MAX: usize = 12_000;

/// `before` of `fs.diff` and `fs.restore`: `first` (the default) or `last`.
fn parse_before(a: &Args<'_>) -> Result<bool, String> {
    match a.opt_text("before", 16)?.as_deref() {
        None | Some("first") => Ok(false),
        Some("last") => Ok(true),
        Some(other) => Err(format!(
            "before must be \"first\" or \"last\", not \"{}\".",
            quote(other, 16)
        )),
    }
}

/// A revision for `git.diff`: a commit id, branch or tag name, with `~`
/// and `^` suffixes; never an option, a range or a path.
fn check_revision(r: &str) -> Result<(), String> {
    let ok = !r.is_empty()
        && !r.starts_with('-')
        && !r.contains("..")
        && !r.contains(':')
        && r.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/~^-@".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{}` is not a commit, branch or tag name git.diff accepts (letters, digits and . _ / ~ ^ - @).",
            quote(r, 64)
        ))
    }
}

/// The `text` of `plan.submit`: 1 to [`PLAN_TEXT_MAX`] characters; line
/// breaks and tabs are fine, other control characters are not.
fn plan_text(a: &Args<'_>) -> Result<String, String> {
    let s = a.string("text")?;
    let n = s.chars().count();
    if s.trim().is_empty() || n > PLAN_TEXT_MAX {
        return Err(format!(
            "Argument `text` of plan.submit must be your plan, 1 to {} characters.",
            thousands(PLAN_TEXT_MAX as u64)
        ));
    }
    if s.chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("The plan holds a control character, which is not allowed.".into());
    }
    Ok(s.to_owned())
}

/// The `items` of `todo.write`: each item's text and status, and what had to
/// be changed to keep them.
///
/// The shapes other tools use are taken too (`content` or `title` for the
/// text, `pending`, `in_progress` and `completed` for the status, more keys
/// than these, an item that is only its text), and what does not fit is cut
/// and said, not refused. Only a list with nothing to show is refused.
fn parse_todos(v: Option<&Value>) -> Result<TodoWritten, String> {
    let shape = format!(
        "Argument `items` of todo.write must be a list of 1 to {TODO_ITEMS_MAX} objects, each {{\"text\": text, \"status\": \"todo\", \"doing\" or \"done\"}}."
    );
    let Some(Value::Array(items)) = v else {
        return Err(shape);
    };
    let mut out = Vec::with_capacity(items.len().min(TODO_ITEMS_MAX));
    let (mut cut, mut unknown, mut empty, mut more) = (0usize, 0usize, 0usize, 0usize);
    for item in items {
        let (text, status) = match item {
            Value::String(s) => (s.as_str(), None),
            Value::Object(m) => (
                ["text", "content", "title"]
                    .iter()
                    .filter_map(|k| m.get(*k).and_then(Value::as_str))
                    .find(|s| !s.trim().is_empty())
                    .unwrap_or_default(),
                m.get("status"),
            ),
            _ => ("", None),
        };
        let line = todo_line(text);
        if line.is_empty() {
            empty += 1;
            continue;
        }
        if out.len() == TODO_ITEMS_MAX {
            more += 1;
            continue;
        }
        let status = todo_status(status).unwrap_or_else(|| {
            unknown += 1;
            "todo"
        });
        let line = if line.chars().count() > TODO_TEXT_MAX {
            cut += 1;
            line.chars()
                .take(TODO_TEXT_MAX - 1)
                .chain(['\u{2026}'])
                .collect()
        } else {
            line
        };
        out.push((line, status.to_string()));
    }
    if out.is_empty() {
        return Err(shape);
    }
    let note: Vec<String> = [
        (
            more,
            format!("Only the first {TODO_ITEMS_MAX} items are kept; left out: {more}."),
        ),
        (
            cut,
            format!("Items cut to {TODO_TEXT_MAX} characters: {cut}."),
        ),
        (empty, format!("Items with no text, left out: {empty}.")),
        (
            unknown,
            format!("Items whose status is not todo, doing or done, listed as todo: {unknown}."),
        ),
    ]
    .into_iter()
    .filter_map(|(n, said)| (n > 0).then_some(said))
    .collect();
    Ok((out, (!note.is_empty()).then(|| note.join(" "))))
}

/// An item's text on one line: line ends and other control characters become
/// one space, so no text can add a row of its own to the list.
fn todo_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The status of an item in Galamay's three words; `todo` when none is
/// given, and `None` for a word that means none of them.
fn todo_status(v: Option<&Value>) -> Option<&'static str> {
    let Some(v) = v.filter(|v| !v.is_null()) else {
        return Some("todo");
    };
    let word = v
        .as_str()?
        .trim()
        .to_ascii_lowercase()
        .replace(['-', ' '], "_");
    match word.as_str() {
        "todo" | "to_do" | "pending" => Some("todo"),
        "doing" | "in_progress" => Some("doing"),
        "done" | "completed" => Some("done"),
        _ => None,
    }
}

/// Checks the arguments of `proc.read`, `proc.stop` or `proc.list`, as the
/// node does when it plans the call.
pub fn parse_proc_call(tool: &str, args: &Value) -> Result<ProcCall, String> {
    match parse_call(tool, args)? {
        ToolCall::Proc(p) => Ok(p),
        _ => Err(format!("{} is not run by the engine.", quote(tool, 64))),
    }
}

fn process_id(a: &Args<'_>) -> Result<String, String> {
    let id = a.text("id", 16)?;
    let valid = id.len() >= 2 && id.starts_with('p') && id[1..].bytes().all(|b| b.is_ascii_digit());
    if !valid {
        return Err(format!(
            "`{}` is not a process id. Process ids look like p3; proc.list shows yours.",
            quote(&id, 16)
        ));
    }
    Ok(id)
}

fn run_args(a: &Args<'_>) -> Result<RunArgs, String> {
    let program = a.text("program", PROGRAM_MAX)?;
    let args = match a.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            if items.len() > RUN_ARGS_MAX {
                return Err(format!(
                    "proc.run takes at most {RUN_ARGS_MAX} arguments in `args`."
                ));
            }
            let mut out = Vec::with_capacity(items.len());
            for (i, v) in items.iter().enumerate() {
                let Value::String(s) = v else {
                    return Err(format!(
                        "Item {} of `args` of proc.run must be text, but it is {}.",
                        i + 1,
                        type_name(v)
                    ));
                };
                if s.contains('\0') {
                    return Err(format!(
                        "Item {} of `args` of proc.run holds a zero character, which no program can receive.",
                        i + 1
                    ));
                }
                out.push(s.clone());
            }
            out
        }
        Some(v) => {
            return Err(format!(
                "Argument `args` of proc.run must be a list of texts, but it is {}.",
                type_name(v)
            ));
        }
    };
    let cwd = a.string("cwd")?.to_string();
    let background = a.opt_bool("background", false)?;
    let until = a.opt_text("until", 200)?;
    let input = a.opt_bool("input", false)?;
    if input && !background {
        return Err(
            "input is for a command started with background true: then proc.write types into it."
                .into(),
        );
    }
    let (wait_secs, stop_at_limit, limit_secs) = if background {
        if a.get("at_limit").is_some_and(|v| !v.is_null()) {
            return Err("at_limit is for a command in the foreground; a command started with background true keeps running until it ends, is stopped, or reaches limit_secs.".into());
        }
        (
            a.maybe_uint("wait_secs", 0, BACKGROUND_WAIT_MAX)?,
            false,
            a.maybe_uint("limit_secs", 60, 86_400)?,
        )
    } else {
        if a.get("limit_secs").is_some_and(|v| !v.is_null()) {
            return Err("limit_secs is for a command started with background true.".into());
        }
        let stop = match a.opt_text("at_limit", 20)?.as_deref() {
            None | Some("background") => false,
            Some("stop") => true,
            Some(_) => {
                return Err(
                    "Argument `at_limit` of proc.run must be \"background\" or \"stop\".".into(),
                );
            }
        };
        (a.maybe_uint("wait_secs", 1, WAIT_MAX)?, stop, None)
    };
    Ok(RunArgs {
        program,
        args,
        cwd,
        background,
        wait_secs,
        until,
        stop_at_limit,
        limit_secs,
        input,
    })
}

fn shell_call(a: &Args<'_>) -> Result<ShellCall, String> {
    let command = a.string("command")?.replace("\r\n", "\n");
    if command.trim().is_empty() {
        return Err("Argument `command` of proc.shell is empty.".into());
    }
    if command.contains('\0') {
        return Err(
            "Argument `command` of proc.shell holds a zero character, which no shell can receive."
                .into(),
        );
    }
    if command.chars().count() > SHELL_COMMAND_MAX
        || command
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(format!(
            "Argument `command` of proc.shell must be 1 to {SHELL_COMMAND_MAX} characters, with no control characters but line breaks and tabs."
        ));
    }
    let terminal = a
        .opt_text("terminal", TERMINAL_NAME_MAX)?
        .unwrap_or_else(|| "main".into());
    if !terminal
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(
            "Argument `terminal` of proc.shell may hold only letters, digits, _ and -.".into(),
        );
    }
    let shell = a.opt_text("shell", 16)?;
    if let Some(s) = &shell {
        if !SHELLS.contains(&s.as_str()) {
            return Err(format!(
                "Argument `shell` of proc.shell must be one of {}. For another shell use proc.run.",
                SHELLS.join(", ")
            ));
        }
    }
    let stop_at_limit = match a.opt_text("at_limit", 20)?.as_deref() {
        None | Some("background") => false,
        Some("stop") => true,
        Some(_) => {
            return Err(
                "Argument `at_limit` of proc.shell must be \"background\" or \"stop\".".into(),
            );
        }
    };
    Ok(ShellCall {
        command,
        cwd: match a.get("cwd") {
            None | Some(Value::Null) => None,
            Some(_) => Some(a.string("cwd")?.to_string()),
        },
        terminal,
        shell,
        fresh: a.opt_bool("fresh", false)?,
        wait_secs: a.maybe_uint("wait_secs", 1, WAIT_MAX)?,
        stop_at_limit,
    })
}

fn write_call(a: &Args<'_>) -> Result<ProcCall, String> {
    let id = process_id(a)?;
    let end = a.opt_bool("end", false)?;
    let text = match a.get("text") {
        None | Some(Value::Null) => None,
        Some(_) => Some(a.string("text")?.to_string()),
    };
    if text.is_none() && !end {
        return Err(
            "proc.write needs `text` (what to type), or `end` true to close the input.".into(),
        );
    }
    // Without text there is nothing to end with a line end.
    let enter = a.opt_bool("enter", text.is_some())?;
    let text = text.unwrap_or_default();
    if text.chars().count() > INPUT_TEXT_MAX {
        return Err(format!(
            "Argument `text` of proc.write must have at most {} characters.",
            crate::text::thousands(INPUT_TEXT_MAX as u64)
        ));
    }
    Ok(ProcCall::Write {
        id,
        text,
        enter,
        end,
        wait_secs: a.maybe_uint("wait_secs", 0, WAIT_MAX)?,
        until: a.opt_text("until", 200)?,
    })
}

fn proc_args(tool: &str, a: &Args<'_>) -> Result<ProcCall, String> {
    match tool {
        "proc.stop" => Ok(ProcCall::Stop { id: process_id(a)? }),
        "proc.restart" => Ok(ProcCall::Restart { id: process_id(a)? }),
        "proc.list" => Ok(ProcCall::List),
        "proc.shell" => Ok(ProcCall::Shell(shell_call(a)?)),
        "proc.write" => write_call(a),
        "proc.ports" => Ok(ProcCall::Ports {
            stop: a
                .maybe_uint("stop", 1, 65_535)?
                .map(|n| u16::try_from(n).unwrap_or(u16::MAX)),
        }),
        _ => {
            let id = process_id(a)?;
            let tail = a.maybe_uint("tail", 1, PROC_READ_LINES_MAX)?;
            let line = a.maybe_uint("line", 1, u64::from(u32::MAX))?;
            let lines = a.maybe_uint("lines", 1, PROC_READ_LINES_MAX)?;
            let search = a.opt_text("search", 200)?;
            let ignore_case = a.opt_bool("ignore_case", false)?;
            let wait_secs = a.maybe_uint("wait_secs", 0, WAIT_MAX)?;
            let until = a.opt_text("until", 200)?;
            let form = match (tail, search) {
                (Some(_), Some(_)) => {
                    return Err("proc.read takes tail or search, not both.".into());
                }
                (Some(n), None) => {
                    if line.is_some() || lines.is_some() {
                        return Err("proc.read takes tail or line and lines, not both.".into());
                    }
                    ReadForm::Tail(n)
                }
                (None, Some(text)) => {
                    if lines.is_some() {
                        return Err(
                            "proc.read with search takes line (where to start), not lines.".into(),
                        );
                    }
                    ReadForm::Search {
                        text,
                        ignore_case,
                        line: line.unwrap_or(1),
                    }
                }
                (None, None) if line.is_some() || lines.is_some() => ReadForm::Range {
                    line: line.unwrap_or(1),
                    lines: lines.unwrap_or(100),
                },
                (None, None) => ReadForm::New,
            };
            if form != ReadForm::New && (wait_secs.is_some() || until.is_some()) {
                return Err("wait_secs and until work only when proc.read returns new lines (without tail, line, lines or search).".into());
            }
            if until.is_some() && wait_secs.is_none() {
                return Err(
                    "until needs wait_secs: how long to wait for a line that contains it.".into(),
                );
            }
            Ok(ProcCall::Read {
                id,
                form,
                wait_secs: wait_secs.unwrap_or(0),
                until,
            })
        }
    }
}

/// A regular expression of `fs.search` or `fs.replace`: Rust syntax, `^`
/// and `$` at line ends, bounded in size so it always runs in linear time.
pub(crate) fn build_regex(
    text: &str,
    ignore_case: bool,
    tool: &str,
) -> Result<regex::Regex, String> {
    regex::RegexBuilder::new(text)
        .case_insensitive(ignore_case)
        .multi_line(true)
        .crlf(true)
        .size_limit(1 << 20)
        .dfa_size_limit(1 << 20)
        .build()
        .map_err(|e| {
            let why = e.to_string();
            let first = why.lines().last().unwrap_or("").trim();
            format!(
                "The regular expression of {tool} is not valid ({}). Use Rust regex syntax, or leave regex out to search for plain text.",
                quote(first, 200)
            )
        })
}

/// One file of a several-file `fs.edit`: its path and its edits.
pub(crate) type FileEdits = (String, Vec<(String, String)>);

/// The `files` of a several-file `fs.edit`: 1 to [`REWRITE_FILES_MAX`]
/// objects `{path, edits}`, no path twice.
fn parse_file_edits(v: &Value) -> Result<Vec<FileEdits>, String> {
    let shape = format!(
        "Argument `files` of fs.edit must be a list of 1 to {REWRITE_FILES_MAX} objects, each {{\"path\": path, \"edits\": [...]}}."
    );
    let Value::Array(items) = v else {
        return Err(shape);
    };
    if items.is_empty() || items.len() > REWRITE_FILES_MAX {
        return Err(shape);
    }
    let mut out: Vec<FileEdits> = Vec::new();
    let mut size = 0usize;
    for item in items {
        let Value::Object(m) = item else {
            return Err(shape);
        };
        let (Some(Value::String(path)), Some(edits), 2) = (m.get("path"), m.get("edits"), m.len())
        else {
            return Err(shape);
        };
        if out.iter().any(|(p, _)| p == path) {
            return Err(format!(
                "{} is listed twice in files of fs.edit; put all its edits in one entry.",
                quote(path, 200)
            ));
        }
        let edits = parse_edits(Some(edits))?;
        size += edits.iter().map(|(o, n)| o.len() + n.len()).sum::<usize>();
        out.push((path.clone(), edits));
    }
    if size > WRITE_MAX {
        return Err(format!(
            "The edits for fs.edit are too large (at most {} bytes in all are accepted).",
            thousands(WRITE_MAX as u64)
        ));
    }
    Ok(out)
}

/// The `edits` of `fs.edit`: 1 to [`EDITS_MAX`] objects with exactly the
/// text fields `old` (not empty) and `new`.
fn parse_edits(v: Option<&Value>) -> Result<Vec<(String, String)>, String> {
    const SHAPE: &str = "Argument `edits` of fs.edit must be a list of 1 to 20 objects, each {\"old\": text, \"new\": text}.";
    let Some(Value::Array(items)) = v else {
        return Err(SHAPE.into());
    };
    if items.is_empty() || items.len() > EDITS_MAX {
        return Err(SHAPE.into());
    }
    let mut out = Vec::with_capacity(items.len());
    let mut size = 0usize;
    for (i, item) in items.iter().enumerate() {
        let Value::Object(m) = item else {
            return Err(SHAPE.into());
        };
        if m.len() != 2 {
            return Err(format!(
                "Edit {} of fs.edit must have exactly the fields old and new.",
                i + 1
            ));
        }
        let (Some(Value::String(old)), Some(Value::String(new))) = (m.get("old"), m.get("new"))
        else {
            return Err(format!(
                "Edit {} of fs.edit must have the text fields old and new.",
                i + 1
            ));
        };
        if old.is_empty() {
            return Err(format!(
                "The old text of edit {} of fs.edit is empty; it must be text found in the file.",
                i + 1
            ));
        }
        size += old.len() + new.len();
        out.push((old.clone(), new.clone()));
    }
    if size > WRITE_MAX {
        return Err(format!(
            "The edits for fs.edit are too large (at most {} bytes in all are accepted).",
            thousands(WRITE_MAX as u64)
        ));
    }
    Ok(out)
}

/// Checks a call id: 1 to 32 characters from `A-Z a-z 0-9 _ -` (section 4).
pub(crate) fn check_call_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!(
            "The call id `{}` is not valid: use 1 to 32 letters, digits, `_` or `-`.",
            quote(id, 40)
        ));
    }
    Ok(())
}

/// Checks a task id from the engine: 1 to 128 characters, no control characters.
pub(crate) fn check_task_id(task: &str) -> Result<(), String> {
    if task.is_empty() || task.len() > 128 || task.chars().any(char::is_control) {
        return Err(format!("The task id `{}` is not valid.", quote(task, 40)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_planned_elsewhere_is_never_read_as_another_one() {
        for tool in ["chat.list", "chat.ask", "chat.answer"] {
            let why = parse_call(tool, &json!({})).unwrap_err();
            assert!(why.contains("no tool named"), "{why}");
        }
        let gone = parse_call("fs.delete", &json!({"path": "a"}));
        assert!(matches!(gone, Ok(ToolCall::Delete { path }) if path == "a"));
    }

    #[test]
    fn near_names_suggest_the_closest_tools() {
        let names = [
            "fs.read",
            "fs.write",
            "mcp.git.create_issue",
            "mcp.git.list_issues",
        ];
        assert_eq!(near_names("fs.raed", &names), ["fs.read"]);
        assert_eq!(
            near_names("mcp.git.create_isue", &names),
            ["mcp.git.create_issue"]
        );
        assert_eq!(
            near_names("mcp.github.list_issues", &names),
            ["mcp.git.list_issues"]
        );
        assert!(near_names("zzz", &names).is_empty());
        let r = unknown_tool_reason("fs.raed", &names);
        assert!(r.contains("Did you mean fs.read?"), "{r}");
        let r = unknown_tool_reason("zzz", &names);
        assert!(r.contains("The tools are: fs.read"), "{r}");
    }
    use serde_json::json;

    #[test]
    fn unknown_tool_is_refused_and_lists_the_tools() {
        let e = parse_call("fs.format", &json!({})).unwrap_err();
        assert!(e.contains("no tool named `fs.format`"));
        assert!(e.contains("fs.list"));
    }

    #[test]
    fn missing_args_mean_empty_object() {
        let e = parse_call("fs.list", &Value::Null).unwrap_err();
        assert!(e.contains("needs the argument `path`"), "{e}");
    }

    #[test]
    fn args_must_be_an_object() {
        let e = parse_call("fs.list", &json!(["C:/"])).unwrap_err();
        assert!(e.contains("must be an object"), "{e}");
    }

    #[test]
    fn unknown_arguments_are_refused() {
        let e = parse_call("fs.delete", &json!({"path": "/x", "recursive": true})).unwrap_err();
        assert!(e.contains("no argument `recursive`"), "{e}");
    }

    #[test]
    fn wrong_types_name_the_argument() {
        let cases = [
            ("fs.list", json!({"path": 1})),
            ("fs.list", json!({"path": "/x", "page": 2})),
            ("fs.list", json!({"path": "/x", "page": null})),
            ("fs.list", json!({"path": "/x", "offset": -1})),
            ("fs.list", json!({"path": "/x", "offset": "10"})),
            ("fs.list", json!({"path": "/x", "offset": 2.5})),
            ("fs.read", json!({"path": "/x", "max_bytes": 6_001})),
            ("fs.read", json!({"path": "/x", "max_bytes": 0})),
            ("fs.read", json!({"path": "/x", "max_bytes": true})),
            ("fs.read", json!({"path": "/x", "offset": -1})),
            ("fs.read", json!({"path": "/x", "offset": "0"})),
            ("fs.read", json!({"path": "/x", "offset": 1.5})),
            ("fs.write", json!({"path": "/x", "content": 5})),
            (
                "fs.write",
                json!({"path": "/x", "content": "a", "overwrite": "yes"}),
            ),
            ("fs.copy", json!({"from": "/x", "to": ["/y"]})),
            ("fs.move", json!({"from": {"a": 1}, "to": "/y"})),
            ("fs.stat", json!({"path": null})),
        ];
        for (tool, args) in cases {
            let e = parse_call(tool, &args).unwrap_err();
            assert!(e.contains('`'), "{tool} {args}: {e}");
        }
    }

    #[test]
    fn defaults_apply() {
        assert_eq!(
            parse_call("fs.read", &json!({"path": "/x"})).unwrap(),
            ToolCall::Read {
                path: "/x".into(),
                offset: 0,
                max_bytes: READ_DEFAULT
            }
        );
        assert_eq!(
            parse_call("fs.list", &json!({"path": "/x"})).unwrap(),
            ToolCall::List {
                path: "/x".into(),
                offset: 0
            }
        );
        assert_eq!(
            parse_call("fs.list", &json!({"path": "/x", "offset": 105})).unwrap(),
            ToolCall::List {
                path: "/x".into(),
                offset: 105
            }
        );
        for args in [
            json!({"path": "/x", "page": 2}),
            json!({"path": "/x", "page": 1, "offset": 0}),
        ] {
            let e = parse_call("fs.list", &args).unwrap_err();
            assert!(e.contains("has no argument `page`. Use `offset`"), "{e}");
        }
        assert_eq!(
            parse_call("fs.write", &json!({"path": "/x", "content": ""})).unwrap(),
            ToolCall::Write {
                path: "/x".into(),
                content: String::new(),
                overwrite: false,
                append: false,
            }
        );
    }

    #[test]
    fn oversized_content_is_refused() {
        let big = "a".repeat(WRITE_MAX + 1);
        let e = parse_call("fs.write", &json!({"path": "/x", "content": big})).unwrap_err();
        assert!(e.contains("too large"));
        assert!(e.len() < 200);
    }

    #[test]
    fn call_ids_follow_section_4() {
        assert!(check_call_id("c1").is_ok());
        assert!(check_call_id("A_b-9").is_ok());
        assert!(check_call_id("").is_err());
        assert!(check_call_id(&"a".repeat(33)).is_err());
        assert!(check_call_id("a b").is_err());
        assert!(check_call_id("é").is_err());
    }

    #[test]
    fn an_empty_revision_names_nothing() {
        // The argument check refuses empty text first; this holds for any
        // other caller too.
        assert!(check_revision("").is_err());
        assert!(check_revision("HEAD~2").is_ok());
    }
}

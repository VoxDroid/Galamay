//! Planning: turning a request into a verdict, a preview and a resolved action
//! (section 7). Planning reads the disk and the journal but changes nothing.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::db::TaskState;
use crate::node::Inner;
// Every path in a plan's text (summary, reason, effects) is shown shortened
// when it is very long, so one plan has a fixed largest size; decisions use
// the real paths, never this text.
use crate::paths::{self, Parsed, Resolved, display, fold, is_within};
use crate::text::{bytes, cut_shown_end, shown_str, thousands};
use crate::tools::{self, ToolCall};
use crate::types::{Access, CallContext, Effect, FolderContents, Kind, Planned, Request, Verdict};

/// Most entries examined below a folder before moving or deleting it.
pub(crate) const SUBTREE_LIMIT: usize = 100_000;

/// A call with every path resolved to its real location, ready to run.
#[derive(Debug, Clone)]
pub(crate) enum Action {
    /// `sqlite.query` or `sqlite.schema` on a database file.
    Sqlite(crate::extras::SqliteAction),
    /// An extra tool the engine runs (`sys.info`, the clipboard, the
    /// screen): `arguments` is what it needs, `note` what the journal keeps
    /// of it.
    Extra {
        tool: String,
        arguments: Value,
        note: String,
    },
    /// A call of a connected server's tool, for the engine to make.
    External {
        server: String,
        tool: String,
        arguments: Value,
    },
    /// `tools.list`: answered from the registered tools.
    ToolsList {
        server: String,
        offset: u64,
    },
    /// `galamay.help`: answered from the help pages of the protocol crate.
    Help {
        topic: Option<String>,
    },
    /// A command for the engine to start (section 6, "Commands").
    Run {
        program: PathBuf,
        line: String,
        cwd: PathBuf,
        args: crate::tools::RunArgs,
    },
    /// `proc.read`, `proc.stop` or `proc.list`, which the engine runs.
    Proc,
    List {
        path: PathBuf,
        offset: u64,
    },
    Stat {
        path: PathBuf,
    },
    Read {
        path: PathBuf,
        offset: u64,
        max_bytes: u64,
    },
    ReadLines {
        path: PathBuf,
        line: u64,
        lines: u64,
    },
    Find {
        path: PathBuf,
        pattern: Option<String>,
        depth: u64,
        offset: u64,
        all: bool,
    },
    ReadMany {
        paths: Vec<PathBuf>,
        max_bytes: u64,
    },
    NotesRead {
        file: PathBuf,
        scope: PathBuf,
    },
    Zip {
        sources: Vec<PathBuf>,
        to: PathBuf,
    },
    Unzip {
        zip: PathBuf,
        to: PathBuf,
    },
    ReadTail {
        path: PathBuf,
        lines: u64,
    },
    ReadHex {
        path: PathBuf,
        offset: u64,
        max_bytes: u64,
    },
    Count {
        path: PathBuf,
        pattern: Option<String>,
        depth: u64,
        all: bool,
    },
    Hash {
        path: PathBuf,
        sha512: bool,
    },
    /// `fs.attach`: a file for the engine to attach to the next message.
    Attach {
        path: PathBuf,
    },
    Search {
        path: PathBuf,
        text: String,
        pattern: Option<String>,
        ignore_case: bool,
        regex: bool,
        depth: u64,
        offset: u64,
    },
    /// `fs.outline`: the lines that define something, or `name`.
    Outline {
        path: PathBuf,
        name: Option<String>,
        pattern: Option<String>,
        depth: u64,
        offset: u64,
    },
    Tree {
        path: PathBuf,
        depth: u64,
        all: bool,
        offset: u64,
    },
    /// `fs.diff`: `path` against `other`, or against a version Galamay
    /// saved (its blob, and words naming it).
    Diff {
        path: PathBuf,
        other: Option<PathBuf>,
        base: Option<(String, String)>,
        offset: u64,
    },
    /// A git tool, run in the repository's top folder.
    Git(GitAction),
    /// Replaces the whole text of several existing files (`fs.replace`,
    /// `fs.edit` with `files`): each path with its new content.
    Rewrite {
        files: Vec<(PathBuf, String)>,
    },
    Mkdir {
        path: PathBuf,
        create: Vec<PathBuf>,
    },
    Write {
        path: PathBuf,
        content: String,
        replace: bool,
    },
    Copy {
        from: PathBuf,
        to: PathBuf,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
        case_rename: bool,
    },
    Delete {
        path: PathBuf,
    },
    /// `notebook.read`.
    NotebookRead {
        path: PathBuf,
        offset: u64,
        cell: Option<u64>,
    },
    /// Changes to several files that happen together or not at all
    /// (`fs.patch`, `notebook.edit`); `intro` starts the result.
    Changes {
        intro: String,
        ops: Vec<FileOp>,
    },
}

/// One file of [`Action::Changes`], with its new content ready.
#[derive(Debug, Clone)]
pub(crate) enum FileOp {
    /// An existing file gets new content.
    Modify {
        path: PathBuf,
        content: String,
        stat: String,
    },
    /// A new file.
    Create {
        path: PathBuf,
        content: String,
        stat: String,
    },
    /// A file goes to Galamay's trash.
    Remove { path: PathBuf, stat: String },
}

impl FileOp {
    pub(crate) fn path(&self) -> &Path {
        match self {
            FileOp::Modify { path, .. }
            | FileOp::Create { path, .. }
            | FileOp::Remove { path, .. } => path,
        }
    }

    /// What the call did to this file, in words.
    pub(crate) fn stat(&self) -> &str {
        match self {
            FileOp::Modify { stat, .. }
            | FileOp::Create { stat, .. }
            | FileOp::Remove { stat, .. } => stat,
        }
    }
}

/// A git tool with its repository: `top` is the repository's top folder,
/// paths are relative to it.
#[derive(Debug, Clone)]
pub(crate) enum GitAction {
    Status {
        top: PathBuf,
        rel: String,
    },
    Diff {
        top: PathBuf,
        rel: String,
        staged: bool,
        commit: Option<String>,
        offset: u64,
    },
    Log {
        top: PathBuf,
        rel: String,
        count: u64,
        offset: u64,
    },
    Commit {
        top: PathBuf,
        rels: Vec<String>,
        message: String,
    },
    /// A branch and a worktree of it, from `commit`.
    WorktreeAdd {
        top: PathBuf,
        /// The repository's git folder.
        common: PathBuf,
        name: String,
        commit: String,
        /// Where it branches from, in words.
        from: String,
    },
    WorktreeRemove {
        top: PathBuf,
        name: String,
        /// The branch checked out there; `None` when detached.
        branch: Option<String>,
    },
}

pub(crate) struct PlanResult {
    pub planned: Planned,
    pub action: Option<Action>,
}

/// A path that passed every rule, with the scope that governs it.
pub(crate) struct Checked {
    parsed: Parsed,
    pub(crate) res: Resolved,
    scope_root: PathBuf,
    /// Inside a skill folder (not a granted folder): readable, never
    /// writable, and it has no notes.
    skill: bool,
}

/// A skill folder is not a granted folder: it keeps no notes.
fn no_skill_notes(c: &Checked) -> Result<(), String> {
    if c.skill {
        return Err("A skill folder keeps no notes.".into());
    }
    Ok(())
}

pub(crate) fn blocked(
    req: &Request,
    kind: Option<Kind>,
    summary: String,
    reason: String,
) -> PlanResult {
    PlanResult {
        planned: Planned {
            call_id: req.id.clone(),
            tool: req.tool.clone(),
            verdict: Verdict::Blocked,
            reason,
            kind,
            reversible: false,
            summary,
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
        },
        action: None,
    }
}

/// A git tool that changes the repository: it always asks and is never
/// undone.
fn git_change(tool: &str) -> bool {
    matches!(
        tool,
        "git.commit" | "git.worktree_add" | "git.worktree_remove"
    )
}

/// Section 7 item 9: a call may pass through links, but the entry it writes
/// to, moves, copies onto or deletes must not itself be a link.
fn refuse_link(c: &Checked, doing: &str) -> Result<(), String> {
    match &c.res.link {
        None => Ok(()),
        Some(link) => Err(format!(
            "{} is a link (a symlink or junction) that leads to {}. Galamay version 1 changes real files and folders only, so it will not {doing} a link.",
            display(link),
            display(&c.res.path)
        )),
    }
}

/// Section 7 item 11 for one name the call would create.
fn refuse_hidden_name(name: &str) -> Result<(), String> {
    if name.chars().any(crate::text::is_hidden_char) {
        return Err(format!(
            "The name `{}` contains a control character or a character that changes the direction of text, which can make a name read as something it is not. Galamay does not create such names.",
            paths::q(name)
        ));
    }
    Ok(())
}

/// Section 7 item 11 for the names below the deepest existing folder, which
/// are the ones the call would create.
fn refuse_hidden_new_names(c: &Checked) -> Result<(), String> {
    let n = c.parsed.comps.len();
    for name in &c.parsed.comps[n.saturating_sub(c.res.missing)..] {
        refuse_hidden_name(name)?;
    }
    Ok(())
}

pub(crate) fn effect(op: &str, from: Option<&Path>, to: Option<&Path>) -> Effect {
    Effect {
        op: op.to_string(),
        from: from.map(display),
        to: to.map(display),
    }
}

fn kind_of(call: &ToolCall) -> Kind {
    match call {
        ToolCall::Run(_)
        | ToolCall::Proc(crate::tools::ProcCall::Shell(_) | crate::tools::ProcCall::Write { .. }) => {
            Kind::Run
        }
        ToolCall::List { .. }
        | ToolCall::Stat { .. }
        | ToolCall::Read { .. }
        | ToolCall::ReadLines { .. }
        | ToolCall::Find { .. }
        | ToolCall::Search { .. }
        | ToolCall::Outline { .. }
        | ToolCall::Tree { .. }
        | ToolCall::ReadMany { .. }
        | ToolCall::NotesRead { .. }
        | ToolCall::ReadTail { .. }
        | ToolCall::ReadHex { .. }
        | ToolCall::Count { .. }
        | ToolCall::Hash { .. }
        | ToolCall::Attach { .. }
        | ToolCall::Diff { .. }
        | ToolCall::Git(
            tools::GitCall::Status { .. }
            | tools::GitCall::Diff { .. }
            | tools::GitCall::Log { .. },
        )
        | ToolCall::Proc(_)
        | ToolCall::NotebookRead { .. }
        | ToolCall::Watch(_)
        | ToolCall::ToolsList { .. }
        | ToolCall::Help { .. } => Kind::Read,
        ToolCall::Delete { .. } => Kind::Delete,
        ToolCall::Edit { .. }
        | ToolCall::EditMany { .. }
        | ToolCall::Patch { .. }
        | ToolCall::NotebookEdit { .. }
        | ToolCall::Replace { .. }
        | ToolCall::Restore { .. } => Kind::Overwrite,
        ToolCall::Write {
            overwrite, append, ..
        } if *overwrite || *append => Kind::Overwrite,
        _ => Kind::Write,
    }
}

/// A short, safe description of a call whose arguments could not be used.
pub(crate) fn rough_summary(req: &Request) -> String {
    let path = match &req.args {
        Value::Object(m) => m
            .get("path")
            .or_else(|| m.get("from"))
            .and_then(Value::as_str)
            .map(paths::q),
        _ => None,
    };
    match path {
        Some(p) => format!("{} {}", crate::text::quote(&req.tool, 32), p),
        None => crate::text::quote(&req.tool, 32),
    }
}

/// The paths of a several-file change, as a summary lists them.
fn shown_list(files: &[(PathBuf, String)]) -> String {
    files
        .iter()
        .map(|(p, _)| display(p))
        .collect::<Vec<_>>()
        .join(", ")
}

/// What `fs.replace` found: each file it changes with its new text, how
/// many replacements in all, and how many files it could not look at.
struct ReplaceFound {
    files: Vec<(PathBuf, String)>,
    count: u64,
    skipped: u64,
}

/// Most files one `fs.replace` reads to find what it changes.
const REPLACE_FILES_READ_MAX: u64 = 20_000;
/// Most bytes one `fs.replace` reads to find what it changes.
const REPLACE_BYTES_READ_MAX: u64 = 256 * 1024 * 1024;

/// The text of `old` replaced in `text`, with the number of replacements;
/// `any_case` ignores the letter case of a plain `old`.
fn replace_in(
    text: &str,
    re: Option<&regex::Regex>,
    any_case: bool,
    old: &str,
    new: &str,
) -> (String, u64) {
    match re {
        Some(re) => {
            let n = re.find_iter(text).count() as u64;
            if n == 0 {
                return (text.to_string(), 0);
            }
            (re.replace_all(text, new).into_owned(), n)
        }
        None => {
            let (old, new) = if crate::content::all_crlf(text) {
                (crate::content::to_crlf(old), crate::content::to_crlf(new))
            } else {
                (old.to_string(), new.to_string())
            };
            if any_case {
                return replace_any_case(text, &old, &new);
            }
            let n = text.matches(old.as_str()).count() as u64;
            if n == 0 {
                return (text.to_string(), 0);
            }
            (text.replace(old.as_str(), &new), n)
        }
    }
}

/// A letter without its case. The dotless i stays another letter than i.
fn without_case(c: char) -> char {
    fn one(mut it: impl Iterator<Item = char>, c: char) -> char {
        match (it.next(), it.next()) {
            (Some(x), None) => x,
            _ => c,
        }
    }
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    if c == '\u{131}' {
        return c;
    }
    let up = one(c.to_uppercase(), c);
    one(up.to_lowercase(), up)
}

/// [`replace_in`] for a plain text (not empty) in any letter case. The time
/// is linear in both texts (Knuth, Morris and Pratt).
fn replace_any_case(text: &str, old: &str, new: &str) -> (String, u64) {
    let want: Vec<char> = old.chars().map(without_case).collect();
    // How much of the start of `want` still fits when the next one does not.
    let step = |back: &[usize], mut k: usize, c: char| {
        while k > 0 && want[k] != c {
            k = back[k - 1];
        }
        if want[k] == c { k + 1 } else { 0 }
    };
    let mut back = vec![0; want.len()];
    for i in 1..want.len() {
        back[i] = step(&back, back[i - 1], want[i]);
    }
    let (mut out, mut kept, mut n, mut k) = (String::new(), 0, 0, 0);
    for (at, c) in text.char_indices() {
        k = step(&back, k, without_case(c));
        if k == want.len() {
            let end = at + c.len_utf8();
            let start = text[..end]
                .char_indices()
                .nth_back(want.len() - 1)
                .map_or(0, |(i, _)| i);
            out.push_str(&text[kept..start]);
            out.push_str(new);
            (kept, n, k) = (end, n + 1, 0);
        }
    }
    out.push_str(&text[kept..]);
    (out, n)
}

/// Whether the text a call would write holds the text that stands in for a
/// masked value (`fs.write`, `fs.edit` and `fs.replace`: the content, or
/// the old and new text of each edit).
fn holds_masked_text(call: &ToolCall) -> bool {
    let masked = |s: &str| s.contains(crate::seen::MASK_TEXT);
    match call {
        ToolCall::Write { content, .. } => masked(content),
        ToolCall::Edit { edits, .. } => edits.iter().any(|(o, n)| masked(o) || masked(n)),
        ToolCall::EditMany { files } => files
            .iter()
            .any(|(_, edits)| edits.iter().any(|(o, n)| masked(o) || masked(n))),
        ToolCall::Replace { old, new, .. } => masked(old) || masked(new),
        ToolCall::Patch { files, .. } => files.iter().any(|f| {
            f.hunks
                .iter()
                .any(|h| h.lines.iter().any(|l| masked(&l.text)))
        }),
        ToolCall::NotebookEdit { edits, .. } => edits.iter().any(|e| match e {
            crate::notebook::CellEdit::Replace { source, .. }
            | crate::notebook::CellEdit::Insert { source, .. } => masked(source),
            _ => false,
        }),
        _ => false,
    }
}

/// The path of one file of a patch as `check_path` takes it: an absolute
/// path as it is, a relative one below `root`. A path that goes up with `..`
/// is refused here, before any other check.
fn patch_input_path(root: Option<&str>, name: &str) -> Result<String, String> {
    if name.split(['/', '\\']).any(|c| c == "..") {
        return Err(format!(
            "The patch names {}, which goes up with `..`. A patch may name files inside the folders you granted only.",
            paths::q(name)
        ));
    }
    let bytes = name.as_bytes();
    let absolute = name.starts_with(['/', '\\', '~'])
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
    if absolute {
        return Ok(name.to_string());
    }
    let Some(root) = root else {
        return Err(format!(
            "The patch names the relative path {}. Give root: the folder it starts from.",
            paths::q(name)
        ));
    };
    Ok(format!("{}/{}", root.trim_end_matches(['/', '\\']), name))
}

/// The whole text of an existing file for `fs.edit` and `fs.write` with
/// `append`: at most [`tools::WRITE_MAX`] bytes of valid UTF-8.
fn read_text(p: &Path) -> Result<String, String> {
    let shown = display(p);
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_file() => {
            if m.len() > tools::WRITE_MAX as u64 {
                return Err(format!(
                    "{shown} is larger than {} bytes, the most Galamay edits.",
                    thousands(tools::WRITE_MAX as u64)
                ));
            }
        }
        Ok(_) => return Err(format!("{shown} is not a file.")),
        Err(_) => {
            return Err(format!(
                "{shown} does not exist. Use fs.write to create it."
            ));
        }
    }
    let data = crate::fault::at("policy.read", p)
        .and_then(|()| fs::read(p))
        .map_err(|e| format!("Could not read {shown}: {}.", crate::text::io_text(&e)))?;
    String::from_utf8(data).map_err(|_| {
        format!("{shown} is not a UTF-8 text file, so Galamay does not edit or add to it.")
    })
}

impl Inner {
    /// Plans one call. `tainted` is the task's taint as it will be when this
    /// call runs (earlier reads in the same batch count).
    pub(crate) fn plan_one(&self, req: &Request, state: &TaskState, tainted: bool) -> PlanResult {
        let mut r = self.plan_unbounded(req, state, tainted);
        bound_text(&mut r.planned);
        r
    }

    fn plan_unbounded(&self, req: &Request, state: &TaskState, tainted: bool) -> PlanResult {
        if let Err(e) = tools::check_call_id(&req.id) {
            return blocked(req, None, rough_summary(req), e);
        }
        if req
            .tool
            .starts_with(galamay_protocol::tools::SERVER_TOOL_PREFIX)
        {
            return self.plan_external(req, state);
        }
        if crate::web::is_web_tool(&req.tool) {
            return self.plan_web(req);
        }
        if let Some(switch) = galamay_protocol::extras::switch_of(&req.tool) {
            return self.plan_extra(req, switch, tainted);
        }
        if req.tool.starts_with("chat.") {
            return self.plan_chat(req);
        }
        let call = match tools::parse_call(&req.tool, &req.args) {
            Ok(c) => c,
            Err(e) => {
                let e = if tools::is_unknown_tool(&req.tool) {
                    let mut names: Vec<&str> = tools::TOOLS.to_vec();
                    names.extend(self.external.iter().map(|t| t.name.as_str()));
                    tools::unknown_tool_reason(&req.tool, &names)
                } else {
                    e
                };
                return blocked(req, None, rough_summary(req), e);
            }
        };
        let kind = kind_of(&call);
        // A value Galamay masked in a result is never written back.
        if holds_masked_text(&call) {
            return blocked(
                req,
                Some(kind),
                rough_summary(req),
                crate::seen::MASKED_TEXT.to_owned(),
            );
        }
        match self.plan_call(req, &call, state, tainted) {
            Ok(r) => r,
            Err((summary, reason)) => blocked(req, Some(kind), summary, reason),
        }
    }

    /// Plans a call of a connected server's tool (section 6, "Connected
    /// servers"): it asks in every mode but Bypass, unless the user allowed
    /// that tool, and it can never be allowed for the task.
    fn plan_external(&self, req: &Request, _state: &TaskState) -> PlanResult {
        let rough = rough_summary(req);
        // A blocked server comes first: whatever else was set for its tools
        // (even a tool the user allowed), no call of them goes ahead.
        if let Some(server) = self
            .blocked_servers
            .iter()
            .find(|s| req.tool.starts_with(&format!("mcp.{s}.")))
        {
            return blocked(
                req,
                Some(Kind::External),
                rough,
                format!(
                    "The user blocked the server {} on the Tools page in Galamay, so none of its tools can be called.",
                    crate::text::quote(server, 32)
                ),
            );
        }
        if let Some(server) = self
            .signin_servers
            .iter()
            .find(|s| req.tool.starts_with(&format!("mcp.{s}.")))
        {
            return blocked(
                req,
                Some(Kind::External),
                rough,
                format!(
                    "The server {} asks for a sign-in. Only the user can do that: in Galamay, open Tools and press Sign in.",
                    crate::text::quote(server, 32)
                ),
            );
        }
        if let Some(server) = self
            .failed_servers
            .iter()
            .find(|s| req.tool.starts_with(&format!("mcp.{s}.")))
        {
            return blocked(
                req,
                Some(Kind::External),
                rough,
                format!(
                    "The server {} is added but not connected now. Galamay tries to connect it again; if it stays so, ask the user to look at Tools in Galamay.",
                    crate::text::quote(server, 32)
                ),
            );
        }
        let Some(t) = self.external.iter().find(|t| t.name == req.tool) else {
            let names: Vec<&str> = self.external.iter().map(|t| t.name.as_str()).collect();
            let mut reason = tools::unknown_tool_reason(&req.tool, &names);
            reason.push_str(
                " A connected server's tools are listed in the instructions, or by tools.list.",
            );
            return blocked(req, None, rough, reason);
        };
        let arguments = match &req.args {
            Value::Null => Value::Object(serde_json::Map::new()),
            Value::Object(_) => req.args.clone(),
            _ => {
                return blocked(
                    req,
                    Some(Kind::External),
                    rough,
                    format!(
                        "The arguments of {} must be an object.",
                        crate::text::quote(&req.tool, 64)
                    ),
                );
            }
        };
        let pretty = serde_json::to_string_pretty(&arguments).unwrap_or_default();
        if pretty.len() > tools::EXTERNAL_ARGUMENTS_MAX {
            return blocked(
                req,
                Some(Kind::External),
                rough,
                format!(
                    "The arguments are too large ({} bytes; at most {} are sent to a server).",
                    thousands(pretty.len() as u64),
                    thousands(tools::EXTERNAL_ARGUMENTS_MAX as u64)
                ),
            );
        }
        let max = galamay_protocol::wire::MAX_EXTERNAL_ARGUMENTS_CHARS;
        let complete = pretty.chars().count() <= max;
        let shown = if complete {
            pretty
        } else {
            let mut s: String = pretty.chars().take(max - 60).collect();
            s.push_str("\n… (the rest is not shown)");
            s
        };
        let (verdict, reason) = if t.allow {
            (
                Verdict::Allowed,
                format!(
                    "You let {} run without asking on the Tools page.",
                    crate::text::quote(&t.name, 64)
                ),
            )
        } else if t.server_allow {
            (
                Verdict::NeedsApproval,
                format!(
                    "You set the server {} to Allow on the Tools page, so Auto mode runs its tools without asking; every other mode asks. It can act outside the granted folders, and Galamay cannot undo what it does.",
                    crate::text::quote(&t.server, 32)
                ),
            )
        } else {
            (
                Verdict::NeedsApproval,
                format!(
                    "This is a tool of {}, a server you connected. It can act outside the granted folders, and Galamay cannot undo what it does, so it needs your approval.",
                    crate::text::quote(&t.server, 32)
                ),
            )
        };
        let summary = format!(
            "Call {} on {}",
            crate::text::quote(&t.tool, 64),
            crate::text::quote(&t.server, 32)
        );
        PlanResult {
            planned: Planned {
                call_id: req.id.clone(),
                tool: req.tool.clone(),
                verdict,
                reason,
                kind: Some(Kind::External),
                reversible: false,
                summary,
                effects: vec![Effect {
                    op: "call".into(),
                    from: Some(format!("{}/{}", t.server, t.tool)),
                    to: None,
                }],
                contents: None,
                tainted: true,
                moves_folder: false,
                always_asks: false,
                critical: false,
                auto_allow: t.server_allow && !t.allow,
                auto_run: None,
                content: None,
                command: None,
                external: Some(galamay_protocol::wire::ExternalPreview {
                    server: t.server.clone(),
                    tool: t.tool.clone(),
                    arguments: shown,
                    complete,
                    read_only: t.read_only,
                    destructive: t.destructive,
                }),
                run: None,
            },
            action: Some(Action::External {
                server: t.server.clone(),
                tool: t.tool.clone(),
                arguments,
            }),
        }
    }

    fn plan_call(
        &self,
        req: &Request,
        call: &ToolCall,
        state: &TaskState,
        tainted: bool,
    ) -> Result<PlanResult, (String, String)> {
        let rough = || rough_summary(req);
        let mut command = None;
        let mut run_facts = None;
        let mut critical = false;
        let (kind, action, summary, effects): (Kind, Action, String, Vec<Effect>) = match call {
            ToolCall::Run(a) => {
                let c = self.check_path(&a.cwd, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "run a command in").map_err(|e| (rough(), e))?;
                if !c.res.exists() {
                    return Err((
                        rough(),
                        format!("The folder {} does not exist.", display(&c.res.path)),
                    ));
                }
                let cwd = c.res.path;
                let outside = String::from("The folder is outside the granted folders.");
                let (program, line, preview, listed) = self
                    .scope_of(&cwd)
                    .and_then(|found| found.ok_or(outside))
                    .and_then(|(index, _)| {
                        self.plan_run(a, cwd.clone(), index, req.context.as_ref())
                    })
                    .map_err(|e| (rough(), e))?;
                let name = program
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut shown_args = a.args.join(" ");
                if shown_args.chars().count() > 300 {
                    shown_args = format!("{}…", shown_args.chars().take(299).collect::<String>());
                }
                let how = if a.background {
                    " in the background"
                } else {
                    ""
                };
                let summary = if let Some(CallContext::Terminal { name: t, .. }) = &req.context {
                    let text = a.args.last().map(String::as_str).unwrap_or_default();
                    let (text, _) = cut_shown_end(&shown_str(text), 300);
                    format!(
                        "Run in the terminal {t} ({name}): {text}, in {}",
                        display(&cwd)
                    )
                } else if shown_args.is_empty() {
                    format!("Run {name}{how} in {}", display(&cwd))
                } else {
                    format!("Run {name} {shown_args}{how} in {}", display(&cwd))
                };
                // What a word means in a terminal depends on its earlier
                // lines, so no rule of the Auto allow-list covers its lines.
                // A program with its input open does what is typed later.
                if req.context.is_none() && !a.input {
                    run_facts = Some(self.run_facts(a, &program, &preview));
                }
                command = Some(preview);
                critical = listed;
                let eff = vec![effect("run", Some(&cwd), None)];
                (
                    Kind::Run,
                    Action::Run {
                        program,
                        line,
                        cwd,
                        args: a.clone(),
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Proc(crate::tools::ProcCall::Restart { id }) => {
                // The engine runs a restart as a `proc.run` of what the
                // process ran; a restart that reaches the node as it is
                // has no process to restart.
                return Err((
                    format!("Restart process {id}"),
                    format!(
                        "{id} cannot be restarted: only a process of this chat that runs in the background can."
                    ),
                ));
            }
            ToolCall::Proc(crate::tools::ProcCall::Shell(_)) => {
                return Err((
                    "Run a line in a terminal".into(),
                    "Nothing was run: this terminal cannot take a line now.".into(),
                ));
            }
            ToolCall::Proc(crate::tools::ProcCall::Write {
                id,
                text,
                enter,
                end,
                ..
            }) => {
                let Some(CallContext::Input {
                    program,
                    cwd,
                    pending,
                    ..
                }) = &req.context
                else {
                    return Err((
                        format!("Type into process {id}"),
                        format!(
                            "{id} takes no input: only a process of this chat that runs and was started with input true does."
                        ),
                    ));
                };
                let (preview, listed) = self
                    .plan_input(id, program, cwd, pending, text)
                    .map_err(|e| (rough(), e))?;
                let name = program
                    .file_name()
                    .map(|n| shown_str(&n.to_string_lossy()))
                    .unwrap_or_default();
                let mut summary = if text.is_empty() && !*enter {
                    format!("Close the input of {id} ({name})")
                } else if text.is_empty() {
                    format!("Press Enter in {id} ({name})")
                } else {
                    let (shown, _) = cut_shown_end(&shown_str(text), 300);
                    format!("Type into {id} ({name}): {shown}")
                };
                if !text.is_empty() && !*enter {
                    summary.push_str(", without Enter");
                }
                if *end && !(text.is_empty() && !*enter) {
                    summary.push_str(", then close its input");
                }
                if !pending.is_empty() {
                    summary.push_str(", after text typed before without Enter");
                }
                let (note, _) = crate::extras::shown_text(text, 4_000);
                command = Some(preview);
                critical = listed;
                (
                    Kind::Run,
                    Action::Extra {
                        tool: req.tool.clone(),
                        arguments: req.args.clone(),
                        note,
                    },
                    summary,
                    vec![effect("run", Some(cwd), None)],
                )
            }
            ToolCall::Proc(p) => {
                let summary = match p {
                    crate::tools::ProcCall::Read { id, .. } => {
                        format!("Read the output of process {id}")
                    }
                    crate::tools::ProcCall::Stop { id } => format!("Stop process {id}"),
                    // Restarting, running a line and typing are planned
                    // above and never come here.
                    crate::tools::ProcCall::List
                    | crate::tools::ProcCall::Restart { .. }
                    | crate::tools::ProcCall::Shell(_)
                    | crate::tools::ProcCall::Write { .. } => "List your processes".to_string(),
                    crate::tools::ProcCall::Ports { stop: None } => {
                        "List the TCP ports your processes listen on".to_string()
                    }
                    crate::tools::ProcCall::Ports { stop: Some(n) } => {
                        format!("Stop the process of yours that listens on TCP port {n}")
                    }
                    crate::tools::ProcCall::TodoWrite { items, .. } => format!(
                        "Update the task list: {} {}",
                        items.len(),
                        if items.len() == 1 { "item" } else { "items" }
                    ),
                    crate::tools::ProcCall::TodoRead => "Read the task list".to_string(),
                    crate::tools::ProcCall::ProjectInstructions { .. } => {
                        "Read the user's instruction files".to_string()
                    }
                    crate::tools::ProcCall::SkillsList => "List the skills".to_string(),
                    crate::tools::ProcCall::SkillsRead { name } => {
                        format!("Read the skill {}", crate::text::quote(name, 64))
                    }
                    crate::tools::ProcCall::PlanEnter => "Turn on plan mode".to_string(),
                    crate::tools::ProcCall::PlanSubmit { .. } => {
                        "Send a plan for the user to approve".to_string()
                    }
                };
                (Kind::Read, Action::Proc, summary, Vec::new())
            }
            ToolCall::Help { topic } => (
                Kind::Read,
                Action::Help {
                    topic: topic.clone(),
                },
                match topic {
                    Some(t) => format!("Read the help for {}", crate::text::quote(t, 64)),
                    None => "Read the list of help topics".to_string(),
                },
                Vec::new(),
            ),
            ToolCall::ToolsList { server, offset } => {
                if !self.external.iter().any(|t| &t.server == server) {
                    let mut names: Vec<&str> =
                        self.external.iter().map(|t| t.server.as_str()).collect();
                    names.dedup();
                    let list = if names.is_empty() {
                        "No server is connected now.".to_string()
                    } else {
                        format!("The connected servers are: {}.", names.join(", "))
                    };
                    return Err((
                        rough(),
                        format!(
                            "No connected server is named {}. {list}",
                            crate::text::quote(server, 32)
                        ),
                    ));
                }
                (
                    Kind::Read,
                    Action::ToolsList {
                        server: server.clone(),
                        offset: *offset,
                    },
                    format!("List the tools of {}", crate::text::quote(server, 32)),
                    Vec::new(),
                )
            }
            ToolCall::List { path, offset } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = if *offset == 0 {
                    format!("List {}", display(&p))
                } else {
                    format!("List {} from offset {offset}", display(&p))
                };
                let eff = vec![effect("list", Some(&p), None)];
                (
                    Kind::Read,
                    Action::List {
                        path: p,
                        offset: *offset,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Stat { path } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Get details of {}", display(&p));
                let eff = vec![effect("stat", Some(&p), None)];
                (Kind::Read, Action::Stat { path: p }, summary, eff)
            }
            ToolCall::Read {
                path,
                offset,
                max_bytes,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = if *offset > 0 {
                    format!("Read {} from byte {}", display(&p), thousands(*offset))
                } else {
                    format!("Read {}", display(&p))
                };
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Read {
                        path: p,
                        offset: *offset,
                        max_bytes: *max_bytes,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::ReadLines { path, line, lines } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Read {} from line {}", display(&p), thousands(*line));
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::ReadLines {
                        path: p,
                        line: *line,
                        lines: *lines,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Find {
                path,
                pattern,
                depth,
                offset,
                all,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = match pattern {
                    Some(pat) => format!(
                        "Find names matching {} in {}",
                        crate::text::quote(pat, 64),
                        display(&p)
                    ),
                    None => format!("Find everything in {}", display(&p)),
                };
                let eff = vec![effect("list", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Find {
                        path: p,
                        pattern: pattern.clone(),
                        depth: *depth,
                        offset: *offset,
                        all: *all,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Search {
                path,
                text,
                pattern,
                ignore_case,
                regex,
                depth,
                offset,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Search {} for {}{}",
                    display(&p),
                    if *regex {
                        "the regular expression "
                    } else {
                        ""
                    },
                    crate::text::quote(text, 64)
                );
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Search {
                        path: p,
                        text: text.clone(),
                        pattern: pattern.clone(),
                        ignore_case: *ignore_case,
                        regex: *regex,
                        depth: *depth,
                        offset: *offset,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Outline {
                path,
                name,
                pattern,
                depth,
                offset,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = match name {
                    Some(n) => format!(
                        "Find where {} is defined in {}",
                        crate::text::quote(n, 64),
                        display(&p)
                    ),
                    None => format!("Outline {}", display(&p)),
                };
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Outline {
                        path: p,
                        name: name.clone(),
                        pattern: pattern.clone(),
                        depth: *depth,
                        offset: *offset,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Tree {
                path,
                depth,
                all,
                offset,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Show the tree of {}", display(&p));
                let eff = vec![effect("list", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Tree {
                        path: p,
                        depth: *depth,
                        all: *all,
                        offset: *offset,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::ReadMany { paths, max_bytes } => {
                let mut ps: Vec<PathBuf> = Vec::new();
                for path in paths {
                    let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                    ps.push(c.res.path);
                }
                let summary = format!(
                    "Read the start of {}",
                    ps.iter().map(|p| display(p)).collect::<Vec<_>>().join(", ")
                );
                let eff = ps.iter().map(|p| effect("read", Some(p), None)).collect();
                (
                    Kind::Read,
                    Action::ReadMany {
                        paths: ps,
                        max_bytes: *max_bytes,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Zip { paths, to } => {
                let mut sources: Vec<PathBuf> = Vec::new();
                for p in paths {
                    let c = self.check_path(p, false).map_err(|e| (rough(), e))?;
                    sources.push(c.res.path);
                }
                let t = self.check_path(to, true).map_err(|e| (rough(), e))?;
                refuse_link(&t, "write").map_err(|e| (rough(), e))?;
                refuse_hidden_new_names(&t).map_err(|e| (rough(), e))?;
                let to = t.res.path;
                let summary = format!(
                    "Make the zip archive {} from {}",
                    display(&to),
                    sources
                        .iter()
                        .map(|p| display(p))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if !to
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                {
                    return Err((summary, "The archive's name must end with .zip.".into()));
                }
                if sources.iter().any(|s| is_within(&to, s)) {
                    return Err((
                        summary,
                        "The archive cannot go inside a folder it is made from.".into(),
                    ));
                }
                let mut eff: Vec<Effect> = sources
                    .iter()
                    .map(|p| effect("read", Some(p), None))
                    .collect();
                eff.push(effect("write", None, Some(&to)));
                (Kind::Write, Action::Zip { sources, to }, summary, eff)
            }
            ToolCall::Unzip { path, to } => {
                let z = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let t = self.check_path(to, true).map_err(|e| (rough(), e))?;
                refuse_link(&t, "extract into").map_err(|e| (rough(), e))?;
                refuse_hidden_new_names(&t).map_err(|e| (rough(), e))?;
                let (zip, to) = (z.res.path, t.res.path);
                let summary = format!(
                    "Extract the zip archive {} into the new folder {}",
                    display(&zip),
                    display(&to)
                );
                let eff = vec![
                    effect("read", Some(&zip), None),
                    effect("mkdir", None, Some(&to)),
                ];
                (Kind::Write, Action::Unzip { zip, to }, summary, eff)
            }
            ToolCall::NotesRead { path } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                no_skill_notes(&c).map_err(|e| (rough(), e))?;
                let scope = c.scope_root;
                let file = self.notes_file(&scope);
                let summary = format!("Read the notes kept for {}", display(&scope));
                let eff = vec![effect("read", Some(&file), None)];
                (Kind::Read, Action::NotesRead { file, scope }, summary, eff)
            }
            ToolCall::NotesWrite {
                path,
                content,
                append,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                no_skill_notes(&c).map_err(|e| (rough(), e))?;
                let scope = c.scope_root;
                let file = self.notes_file(&scope);
                let exists = fs::symlink_metadata(&file).is_ok();
                let summary = format!(
                    "{} the notes kept for {}",
                    if *append { "Add to" } else { "Replace" },
                    display(&scope)
                );
                let old = if exists {
                    read_text(&file).map_err(|e| (summary.clone(), e))?
                } else {
                    String::new()
                };
                let new = if *append {
                    let sep = if old.is_empty() || old.ends_with('\n') {
                        ""
                    } else {
                        "\n"
                    };
                    format!("{old}{sep}{content}")
                } else {
                    content.clone()
                };
                if new.len() > tools::NOTES_MAX {
                    return Err((
                        summary,
                        format!(
                            "The notes would grow to {} bytes, and they hold at most {}. Replace them with a shorter text instead.",
                            thousands(new.len() as u64),
                            thousands(tools::NOTES_MAX as u64)
                        ),
                    ));
                }
                let (kind, op) = if exists {
                    (Kind::Overwrite, "overwrite")
                } else {
                    (Kind::Write, "write")
                };
                let eff = vec![effect(op, None, Some(&file))];
                (
                    kind,
                    Action::Write {
                        path: file,
                        content: new,
                        replace: exists,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::ReadTail { path, lines } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Read the last {} lines of {}",
                    thousands(*lines),
                    display(&p)
                );
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::ReadTail {
                        path: p,
                        lines: *lines,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::ReadHex {
                path,
                offset,
                max_bytes,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Read bytes of {} as hex from offset {offset}", display(&p));
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::ReadHex {
                        path: p,
                        offset: *offset,
                        max_bytes: *max_bytes,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Count {
                path,
                pattern,
                depth,
                all,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Count what is in {}", display(&p));
                let eff = vec![effect("list", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Count {
                        path: p,
                        pattern: pattern.clone(),
                        depth: *depth,
                        all: *all,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Hash { path, sha512 } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Compute the {} checksum of {}",
                    if *sha512 { "SHA-512" } else { "SHA-256" },
                    display(&p)
                );
                let eff = vec![effect("stat", Some(&p), None)];
                (
                    Kind::Read,
                    Action::Hash {
                        path: p,
                        sha512: *sha512,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Attach { path } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Attach {} to the chat", display(&p));
                let eff = vec![effect("read", Some(&p), None)];
                (Kind::Read, Action::Attach { path: p }, summary, eff)
            }
            ToolCall::Diff {
                path,
                other,
                last,
                offset,
            } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let mut eff = vec![effect("read", Some(&p), None)];
                let (other, base, summary) = match other {
                    Some(o) => {
                        let oc = self.check_path(o, false).map_err(|e| (rough(), e))?;
                        let op = oc.res.path;
                        eff.push(effect("read", Some(&op), None));
                        let summary = format!("Compare {} with {}", display(&p), display(&op));
                        (Some(op), None, summary)
                    }
                    None => {
                        let (hash, words) = self
                            .saved_version(&state.task, &p, *last)
                            .map_err(|e| (rough(), e))?;
                        let summary = format!("Compare {} with the version {words}", display(&p));
                        (None, Some((hash, words)), summary)
                    }
                };
                (
                    Kind::Read,
                    Action::Diff {
                        path: p,
                        other,
                        base,
                        offset: *offset,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Restore { path, last } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "restore").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let (hash, words) = self
                    .saved_version(&state.task, &p, *last)
                    .map_err(|e| (rough(), e))?;
                let summary = format!("Restore {} to the version {words}", display(&p));
                let saved = self
                    .blob_path(&hash)
                    .and_then(|b| fs::read(b).ok())
                    .ok_or_else(|| {
                        (
                            summary.clone(),
                            "The saved version is no longer in Galamay's store.".to_string(),
                        )
                    })?;
                let content = String::from_utf8(saved).map_err(|_| {
                    (
                        summary.clone(),
                        "The saved version is not UTF-8 text, so fs.restore cannot put it back; undo the change instead."
                            .to_string(),
                    )
                })?;
                let exists = fs::symlink_metadata(&p).is_ok();
                if exists {
                    let now = read_text(&p).map_err(|e| (summary.clone(), e))?;
                    if now == content {
                        return Err((
                            summary,
                            format!("{} is already as it was then.", display(&p)),
                        ));
                    }
                    let eff = vec![effect("overwrite", None, Some(&p))];
                    (
                        Kind::Overwrite,
                        Action::Write {
                            path: p,
                            content,
                            replace: true,
                        },
                        summary,
                        eff,
                    )
                } else {
                    let eff = vec![effect("write", None, Some(&p))];
                    (
                        Kind::Write,
                        Action::Write {
                            path: p,
                            content,
                            replace: false,
                        },
                        summary,
                        eff,
                    )
                }
            }
            ToolCall::Git(g) => self.plan_git(g).map_err(|e| (rough(), e))?,
            ToolCall::EditMany { files } => {
                let mut out: Vec<(PathBuf, String)> = Vec::new();
                for (path, edits) in files {
                    let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                    refuse_link(&c, "edit").map_err(|e| (rough(), e))?;
                    let p = c.res.path;
                    if out.iter().any(|(q, _)| *q == p) {
                        return Err((
                            rough(),
                            format!(
                                "{} is listed twice in files of fs.edit; put all its edits in one entry.",
                                display(&p)
                            ),
                        ));
                    }
                    let old = read_text(&p).map_err(|e| (rough(), e))?;
                    self.stale(&state.task, &p, Some(&old))
                        .map_err(|e| (rough(), e))?;
                    let new = crate::content::apply_edits(&old, edits)
                        .map_err(|e| (rough(), format!("In {}: {e}", display(&p))))?;
                    if new == old {
                        return Err((
                            rough(),
                            format!(
                                "The edits for {} change nothing: each new text equals its old text.",
                                display(&p)
                            ),
                        ));
                    }
                    if new.len() > tools::WRITE_MAX {
                        return Err((
                            rough(),
                            format!(
                                "{} would grow past {} bytes, the most Galamay writes.",
                                display(&p),
                                thousands(tools::WRITE_MAX as u64)
                            ),
                        ));
                    }
                    out.push((p, new));
                }
                let summary = format!("Edit {} files: {}", out.len(), shown_list(&out));
                let eff = out
                    .iter()
                    .map(|(p, _)| effect("overwrite", None, Some(p)))
                    .collect();
                (
                    Kind::Overwrite,
                    Action::Rewrite { files: out },
                    summary,
                    eff,
                )
            }
            ToolCall::Replace {
                path,
                old,
                new,
                regex,
                ignore_case,
                pattern,
                depth,
            } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "change").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let what = format!(
                    "{}{} with {}{}",
                    if *regex {
                        "the regular expression "
                    } else {
                        ""
                    },
                    crate::text::quote(old, 64),
                    crate::text::quote(new, 64),
                    if *ignore_case {
                        ", letter case ignored"
                    } else {
                        ""
                    }
                );
                let rough_r = format!("Replace {what} in {}", display(&p));
                let found = self
                    .replace_plan(
                        &p,
                        old,
                        new,
                        *regex,
                        *ignore_case,
                        pattern.as_deref(),
                        *depth,
                    )
                    .map_err(|e| (rough_r.clone(), e))?;
                for (f, _) in &found.files {
                    self.stale(&state.task, f, None)
                        .map_err(|e| (rough_r.clone(), e))?;
                }
                let mut summary = format!(
                    "Replace {what} in {}: {} {} in {} {}",
                    display(&p),
                    thousands(found.count),
                    if found.count == 1 {
                        "replacement"
                    } else {
                        "replacements"
                    },
                    found.files.len(),
                    if found.files.len() == 1 {
                        "file"
                    } else {
                        "files"
                    }
                );
                if found.files.len() > 1 || found.files.first().is_some_and(|(f, _)| *f != p) {
                    summary.push_str(&format!(" ({})", shown_list(&found.files)));
                }
                if found.skipped > 0 {
                    summary.push_str(&format!(
                        ". {} files were not looked at: larger than {}, binary, or not UTF-8 text",
                        thousands(found.skipped),
                        crate::text::bytes(tools::WRITE_MAX as u64)
                    ));
                }
                let eff = found
                    .files
                    .iter()
                    .map(|(f, _)| effect("overwrite", None, Some(f)))
                    .collect();
                (
                    Kind::Overwrite,
                    Action::Rewrite { files: found.files },
                    summary,
                    eff,
                )
            }
            ToolCall::Patch { root, files } => {
                let shown_files = files
                    .iter()
                    .map(|f| crate::text::quote(&f.path, 80))
                    .collect::<Vec<_>>()
                    .join(", ");
                let rough_p = format!(
                    "Apply a patch to {} {}: {shown_files}",
                    files.len(),
                    if files.len() == 1 { "file" } else { "files" }
                );
                if files.len() > tools::REWRITE_FILES_MAX {
                    return Err((
                        rough_p,
                        format!(
                            "This patch changes {} files. fs.patch changes at most {} files in one call: split it.",
                            files.len(),
                            tools::REWRITE_FILES_MAX
                        ),
                    ));
                }
                let mut ops: Vec<FileOp> = Vec::new();
                for fp in files {
                    let input = patch_input_path(root.as_deref(), &fp.path)
                        .map_err(|e| (rough_p.clone(), e))?;
                    let c = self
                        .check_path(&input, true)
                        .map_err(|e| (rough_p.clone(), e))?;
                    refuse_link(&c, "patch").map_err(|e| (rough_p.clone(), e))?;
                    let created_missing = c.res.missing;
                    let existed = c.res.exists();
                    let p = c.res.path.clone();
                    if ops.iter().any(|o| o.path() == p.as_path()) {
                        return Err((
                            rough_p,
                            format!(
                                "{} is in the patch twice; put all its hunks under one header.",
                                display(&p)
                            ),
                        ));
                    }
                    let name = display(&p);
                    let fail = |e: String| (rough_p.clone(), e);
                    let counts = |a: &crate::patch::Applied| {
                        format!(
                            "{} {} applied, {} added, {} removed",
                            a.hunks,
                            if a.hunks == 1 { "hunk" } else { "hunks" },
                            a.added,
                            a.removed
                        )
                    };
                    match fp.change {
                        crate::patch::Change::Modify => {
                            let old = read_text(&p).map_err(fail)?;
                            self.stale(&state.task, &p, Some(&old)).map_err(fail)?;
                            let a = crate::patch::apply(&old, fp, &name).map_err(fail)?;
                            if a.text == old {
                                return Err(fail(format!("The patch changes nothing in {name}.")));
                            }
                            if a.text.len() > tools::WRITE_MAX {
                                return Err(fail(format!(
                                    "{name} would grow past {} bytes, the most Galamay writes.",
                                    thousands(tools::WRITE_MAX as u64)
                                )));
                            }
                            ops.push(FileOp::Modify {
                                stat: counts(&a),
                                content: a.text,
                                path: p,
                            });
                        }
                        crate::patch::Change::Create => {
                            refuse_hidden_new_names(&c).map_err(fail)?;
                            if existed {
                                return Err(fail(format!(
                                    "{name} already exists, but the patch creates it. Galamay never replaces a file silently: make the patch change it instead."
                                )));
                            }
                            if created_missing > 1 {
                                return Err(fail(format!(
                                    "The folder for {name} does not exist. Create it with fs.mkdir in an earlier message, then send the patch."
                                )));
                            }
                            let a = crate::patch::apply("", fp, &name).map_err(fail)?;
                            if a.text.len() > tools::WRITE_MAX {
                                return Err(fail(format!(
                                    "{name} would be larger than {} bytes, the most Galamay writes.",
                                    thousands(tools::WRITE_MAX as u64)
                                )));
                            }
                            ops.push(FileOp::Create {
                                stat: format!("created, {} lines added", a.added),
                                content: a.text,
                                path: p,
                            });
                        }
                        crate::patch::Change::Delete => {
                            let old = read_text(&p).map_err(fail)?;
                            self.stale(&state.task, &p, Some(&old)).map_err(fail)?;
                            let a = crate::patch::apply(&old, fp, &name).map_err(fail)?;
                            if !a.text.is_empty() {
                                return Err(fail(format!(
                                    "The patch deletes {name} but does not remove all its lines, so Galamay does not delete it."
                                )));
                            }
                            ops.push(FileOp::Remove {
                                stat: format!(
                                    "deleted, {} lines removed (moved to Galamay's trash)",
                                    a.removed
                                ),
                                path: p,
                            });
                        }
                    }
                }
                let rank = |o: &FileOp| match o {
                    FileOp::Modify { .. } => 0,
                    FileOp::Create { .. } => 1,
                    FileOp::Remove { .. } => 2,
                };
                ops.sort_by_key(rank);
                let kind = if ops.iter().any(|o| matches!(o, FileOp::Remove { .. })) {
                    Kind::Delete
                } else {
                    Kind::Overwrite
                };
                let eff = ops
                    .iter()
                    .map(|o| match o {
                        FileOp::Modify { path, .. } => effect("overwrite", None, Some(path)),
                        FileOp::Create { path, .. } => effect("write", None, Some(path)),
                        FileOp::Remove { path, .. } => effect("delete", Some(path), None),
                    })
                    .collect();
                let list = ops
                    .iter()
                    .map(|o| display(o.path()))
                    .collect::<Vec<_>>()
                    .join(", ");
                let summary = format!(
                    "Apply a patch to {} {}: {list}",
                    ops.len(),
                    if ops.len() == 1 { "file" } else { "files" }
                );
                let intro = format!(
                    "Applied the patch to {} {}.",
                    ops.len(),
                    if ops.len() == 1 { "file" } else { "files" }
                );
                (kind, Action::Changes { intro, ops }, summary, eff)
            }
            ToolCall::NotebookRead { path, offset, cell } => {
                let c = self.check_path(path, false).map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Read the notebook {}", display(&p));
                let eff = vec![effect("read", Some(&p), None)];
                (
                    Kind::Read,
                    Action::NotebookRead {
                        path: p,
                        offset: *offset,
                        cell: *cell,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::NotebookEdit { path, edits } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "edit").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Edit the notebook {}: {} {}",
                    display(&p),
                    edits.len(),
                    if edits.len() == 1 {
                        "change"
                    } else {
                        "changes"
                    }
                );
                let old = read_text(&p).map_err(|e| (summary.clone(), e))?;
                self.stale(&state.task, &p, Some(&old))
                    .map_err(|e| (summary.clone(), e))?;
                let done = crate::notebook::edit(&old, edits).map_err(|e| (summary.clone(), e))?;
                if done.text == old {
                    return Err((summary, "These edits change nothing.".into()));
                }
                if done.text.len() > tools::WRITE_MAX {
                    return Err((
                        summary,
                        format!(
                            "{} would grow past {} bytes, the most Galamay writes.",
                            display(&p),
                            thousands(tools::WRITE_MAX as u64)
                        ),
                    ));
                }
                let stat = format!(
                    "{} {} made; the notebook had {} cells and has {} now",
                    edits.len(),
                    if edits.len() == 1 { "edit" } else { "edits" },
                    done.cells_before,
                    done.cells_after
                );
                let eff = vec![effect("overwrite", None, Some(&p))];
                (
                    Kind::Overwrite,
                    Action::Changes {
                        intro: "Edited the notebook. Nothing was run.".into(),
                        ops: vec![FileOp::Modify {
                            path: p,
                            content: done.text,
                            stat,
                        }],
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Watch(w) => {
                use crate::tools::WatchCall;
                match w {
                    WatchCall::Start { path, recursive } => {
                        let p = self.watch_root(path).map_err(|e| (rough(), e))?;
                        let summary = format!(
                            "Watch {}{} for changes",
                            display(&p),
                            if *recursive {
                                " and everything below it"
                            } else {
                                ""
                            }
                        );
                        (
                            Kind::Read,
                            Action::Proc,
                            summary,
                            vec![effect("read", Some(&p), None)],
                        )
                    }
                    WatchCall::Read { id } => (
                        Kind::Read,
                        Action::Proc,
                        format!("Read the changes seen by watch {id}"),
                        Vec::new(),
                    ),
                    WatchCall::Stop { id } => (
                        Kind::Read,
                        Action::Proc,
                        format!("Stop watch {id}"),
                        Vec::new(),
                    ),
                }
            }
            ToolCall::Mkdir { path } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "create a folder at").map_err(|e| (rough(), e))?;
                let p = c.res.path.clone();
                let create = refuse_hidden_new_names(&c)
                    .and_then(|()| folders_to_create(&p, c.res.missing, &c.scope_root))
                    .map_err(|e| (rough(), e))?;
                let summary = format!("Create folder {}", display(&p));
                let eff = vec![effect("mkdir", None, Some(&p))];
                (Kind::Write, Action::Mkdir { path: p, create }, summary, eff)
            }
            ToolCall::Write {
                path,
                content,
                append: true,
                ..
            } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "write to").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Add {} to the end of {}",
                    bytes(content.len() as u64),
                    display(&p)
                );
                let old = read_text(&p).map_err(|e| (summary.clone(), e))?;
                self.stale(&state.task, &p, Some(&old))
                    .map_err(|e| (summary.clone(), e))?;
                let new = format!("{old}{content}");
                if new.len() > tools::WRITE_MAX {
                    return Err((
                        summary,
                        format!(
                            "{} would grow past {} bytes, the most fs.write writes.",
                            display(&p),
                            thousands(tools::WRITE_MAX as u64)
                        ),
                    ));
                }
                let eff = vec![effect("overwrite", None, Some(&p))];
                (
                    Kind::Overwrite,
                    Action::Write {
                        path: p,
                        content: new,
                        replace: true,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Edit { path, edits } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "edit").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!(
                    "Edit {}: {} {}",
                    display(&p),
                    edits.len(),
                    if edits.len() == 1 {
                        "change"
                    } else {
                        "changes"
                    }
                );
                let old = read_text(&p).map_err(|e| (summary.clone(), e))?;
                self.stale(&state.task, &p, Some(&old))
                    .map_err(|e| (summary.clone(), e))?;
                let new =
                    crate::content::apply_edits(&old, edits).map_err(|e| (summary.clone(), e))?;
                if new == old {
                    return Err((
                        summary,
                        "These edits change nothing: each new text equals its old text.".into(),
                    ));
                }
                if new.len() > tools::WRITE_MAX {
                    return Err((
                        summary,
                        format!(
                            "{} would grow past {} bytes, the most fs.write writes.",
                            display(&p),
                            thousands(tools::WRITE_MAX as u64)
                        ),
                    ));
                }
                let eff = vec![effect("overwrite", None, Some(&p))];
                (
                    Kind::Overwrite,
                    Action::Write {
                        path: p,
                        content: new,
                        replace: true,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Write {
                path,
                content,
                overwrite,
                ..
            } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "write to").map_err(|e| (rough(), e))?;
                refuse_hidden_new_names(&c).map_err(|e| (rough(), e))?;
                let existed = c.res.exists();
                let p = c.res.path;
                let is_file = existed && fs::symlink_metadata(&p).is_ok_and(|m| m.is_file());
                let replace = *overwrite && is_file;
                let n = bytes(content.len() as u64);
                if replace {
                    let summary = format!("Replace the content of {} ({n})", display(&p));
                    self.stale(&state.task, &p, None)
                        .map_err(|e| (summary.clone(), e))?;
                    let eff = vec![effect("overwrite", None, Some(&p))];
                    (
                        Kind::Overwrite,
                        Action::Write {
                            path: p,
                            content: content.clone(),
                            replace: true,
                        },
                        summary,
                        eff,
                    )
                } else {
                    let summary = format!("Write {n} to new file {}", display(&p));
                    let eff = vec![effect("write", None, Some(&p))];
                    (
                        Kind::Write,
                        Action::Write {
                            path: p,
                            content: content.clone(),
                            replace: false,
                        },
                        summary,
                        eff,
                    )
                }
            }
            ToolCall::Copy { from, to } => {
                let f = self.check_path(from, false).map_err(|e| (rough(), e))?;
                let t = self.check_path(to, true).map_err(|e| (rough(), e))?;
                refuse_link(&t, "copy onto").map_err(|e| (rough(), e))?;
                refuse_hidden_new_names(&t).map_err(|e| (rough(), e))?;
                let summary = format!("Copy {} to {}", display(&f.res.path), display(&t.res.path));
                // Refused here, not only when it runs, so the user is never
                // asked to approve a folder copy that cannot happen.
                if fs::metadata(&f.res.path).is_ok_and(|m| m.is_dir()) {
                    return Err((
                        summary,
                        format!(
                            "fs.copy copies one file, and {} is a folder. Create the new folder with fs.mkdir and copy the files one by one.",
                            display(&f.res.path)
                        ),
                    ));
                }
                let eff = vec![effect("copy", Some(&f.res.path), Some(&t.res.path))];
                (
                    Kind::Write,
                    Action::Copy {
                        from: f.res.path,
                        to: t.res.path,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Move { from, to } => {
                let f = self.check_path(from, true).map_err(|e| (rough(), e))?;
                let t = self.check_path(to, true).map_err(|e| (rough(), e))?;
                refuse_link(&f, "move").map_err(|e| (rough(), e))?;
                refuse_link(&t, "move onto").map_err(|e| (rough(), e))?;
                refuse_hidden_new_names(&t).map_err(|e| (rough(), e))?;
                let rough_move =
                    format!("Move {} to {}", display(&f.res.path), display(&t.res.path));
                if fs::symlink_metadata(&f.res.path).is_ok_and(|m| m.is_file()) {
                    self.stale(&state.task, &f.res.path, None)
                        .map_err(|e| (rough_move.clone(), e))?;
                }
                self.check_subtree(&f.res.path)
                    .map_err(|e| (rough_move.clone(), e))?;
                // A rename that only changes letter case: on Windows and macOS
                // the target "exists" because it is the same entry.
                let mut target = t.res.path.clone();
                let mut case_rename = false;
                // A name that differs only in case, in the same folder, is the
                // same entry: the move gives it the new spelling.
                let same_folder = t.res.path.parent().filter(|to| {
                    f.res.exists()
                        && t.res.exists()
                        && paths::same_entry(&f.res.path, &t.res.path)
                        && f.res
                            .path
                            .parent()
                            .is_some_and(|from| paths::same_entry(from, to))
                });
                let respelt = t
                    .parsed
                    .last_name()
                    .zip(t.res.path.file_name().and_then(|n| n.to_str()))
                    .filter(|(literal, on_disk)| {
                        literal != on_disk && fold(literal) == fold(on_disk)
                    });
                if let Some((parent, (literal, _))) = same_folder.zip(respelt) {
                    refuse_hidden_name(literal).map_err(|e| (rough(), e))?;
                    target = parent.join(literal);
                    case_rename = true;
                }

                // The same place under another name, such as its short one.
                if !case_rename && f.res.exists() && f.res.path == target {
                    return Err((
                        rough_move,
                        format!(
                            "{} already exists. fs.move never replaces anything. Nothing was changed.",
                            display(&target)
                        ),
                    ));
                }
                let summary = if case_rename {
                    format!("Rename {} to {}", display(&f.res.path), display(&target))
                } else {
                    rough_move
                };
                let eff = vec![effect("move", Some(&f.res.path), Some(&target))];
                (
                    Kind::Write,
                    Action::Move {
                        from: f.res.path,
                        to: target,
                        case_rename,
                    },
                    summary,
                    eff,
                )
            }
            ToolCall::Delete { path } => {
                let c = self.check_path(path, true).map_err(|e| (rough(), e))?;
                refuse_link(&c, "delete").map_err(|e| (rough(), e))?;
                let p = c.res.path;
                let summary = format!("Delete {} (move it to Galamay's trash)", display(&p));
                if fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
                    self.stale(&state.task, &p, None)
                        .map_err(|e| (summary.clone(), e))?;
                }
                self.check_subtree(&p).map_err(|e| (summary.clone(), e))?;
                let eff = vec![effect("delete", Some(&p), None)];
                (Kind::Delete, Action::Delete { path: p }, summary, eff)
            }
        };

        // A source that is not there now is not a folder; if one appears
        // before the call runs, the plan made then asks again.
        let moves_folder = matches!(&action, Action::Move { from, .. }
            if fs::symlink_metadata(from).is_ok_and(|m| m.is_dir()));
        let auto_run = self.auto_run_of(&action);
        let (mut verdict, mut reason) = decide(kind, &req.tool, state, tainted, moves_folder);
        if req.tool == "notes.write" {
            verdict = Verdict::NeedsApproval;
            reason = "Notes go into every later chat about this folder, so a change to them needs your approval, in every approval mode but Bypass.".into();
        }
        // A patch changes or deletes files, so it always needs approval.
        if req.tool == "fs.patch" {
            reason = if kind == Kind::Delete {
                "This patch deletes a file, so it needs your approval. Changed files are saved first, deleted ones go to Galamay's trash, and one undo puts everything back.".into()
            } else {
                "A patch changes your files, so it needs your approval. The old content is saved first, and one undo puts everything back.".into()
            };
        }
        if req.tool == "git.commit" {
            verdict = Verdict::NeedsApproval;
            reason = "A commit needs your approval, in every approval mode but Bypass. Galamay cannot undo it.".into();
        }
        if matches!(
            req.tool.as_str(),
            "git.worktree_add" | "git.worktree_remove"
        ) {
            verdict = Verdict::NeedsApproval;
            reason = "A git worktree needs your approval, in every approval mode but Bypass. Galamay cannot undo it.".into();
        }
        // What the approval shows of the text the call writes.
        let content = match (&action, verdict) {
            (
                Action::Write {
                    path,
                    content,
                    replace,
                },
                Verdict::NeedsApproval,
            ) => Some(if *replace {
                match read_text(path) {
                    Ok(old) => crate::content::diff(&old, content),
                    Err(_) => crate::content::summary(),
                }
            } else {
                crate::content::new_file(content)
            }),
            (Action::Rewrite { files }, Verdict::NeedsApproval) => {
                let olds: Result<Vec<String>, String> =
                    files.iter().map(|(p, _)| read_text(p)).collect();
                Some(match olds {
                    Ok(olds) => {
                        let sides: Vec<(String, &str, &str)> = files
                            .iter()
                            .zip(&olds)
                            .map(|((p, new), old)| (display(p), old.as_str(), new.as_str()))
                            .collect();
                        crate::content::diff_files(&sides)
                    }
                    Err(_) => crate::content::summary(),
                })
            }
            (Action::Changes { ops, .. }, Verdict::NeedsApproval) => {
                let olds: Result<Vec<String>, String> = ops
                    .iter()
                    .map(|o| match o {
                        FileOp::Create { .. } => Ok(String::new()),
                        _ => read_text(o.path()),
                    })
                    .collect();
                Some(match olds {
                    Ok(olds) => {
                        let sides: Vec<(String, &str, &str)> = ops
                            .iter()
                            .zip(&olds)
                            .map(|(o, old)| match o {
                                FileOp::Modify { path, content, .. }
                                | FileOp::Create { path, content, .. } => {
                                    (display(path), old.as_str(), content.as_str())
                                }
                                FileOp::Remove { path, .. } => (display(path), old.as_str(), ""),
                            })
                            .collect();
                        crate::content::diff_files(&sides)
                    }
                    Err(_) => crate::content::summary(),
                })
            }
            _ => None,
        };
        let mut summary = summary;
        if content
            .as_ref()
            .is_some_and(|c| c.kind == galamay_protocol::wire::ContentKind::Summary)
        {
            summary.push_str(". The change is too large, or the file is not text, so it is not shown line by line");
        }
        // A command's approval starts with how risky the command is.
        let classed = command
            .as_ref()
            .and_then(|c| c.class.map(|class| (c, class)));
        if let Some((c, class)) = classed {
            let why = c.class_why.as_deref().unwrap_or_default();
            reason = format!("{}: {why}. {reason}", class.label());
            if critical {
                reason.push_str(" It asks in every approval mode, Bypass included.");
            } else if class == galamay_protocol::wire::CommandClass::Dangerous {
                reason.push_str(" A dangerous command asks in every approval mode except Bypass.");
            }
        }
        if let (Some(name), true, Verdict::NeedsApproval) = (&auto_run, tainted, verdict) {
            reason = format!(
                "{reason} It goes into {}, a place where programs run or load files by themselves, so it asks in every approval mode except Bypass.",
                crate::text::quote(name, 64)
            );
        }
        Ok(PlanResult {
            planned: Planned {
                call_id: req.id.clone(),
                tool: req.tool.clone(),
                verdict,
                reason,
                kind: Some(kind),
                reversible: !matches!(kind, Kind::Read | Kind::Run) && !git_change(&req.tool),
                summary,
                effects,
                contents: None,
                tainted,
                moves_folder,
                always_asks: git_change(&req.tool) || req.tool == "notes.write",
                critical,
                auto_allow: false,
                auto_run,
                content,
                command,
                external: None,
                run: run_facts,
            },
            action: Some(action),
        })
    }

    /// The real path of a file or folder a watch may look at: the rules of a
    /// read, and not a link.
    pub(crate) fn watch_root(&self, input: &str) -> Result<PathBuf, String> {
        let c = self.check_path(input, false)?;
        refuse_link(&c, "watch")?;
        if !c.res.exists() {
            return Err(format!(
                "{} does not exist, so there is nothing to watch.",
                display(&c.res.path)
            ));
        }
        Ok(c.res.path)
    }

    /// The real location of a path to read (section 7 items 1 to 5).
    pub(crate) fn check_read_path(&self, input: &str) -> Result<PathBuf, String> {
        self.check_path(input, false).map(|c| c.res.path)
    }

    /// Section 7 items 1 to 5 for one path argument.
    pub(crate) fn check_path(&self, input: &str, need_write: bool) -> Result<Checked, String> {
        let parsed = paths::parse(input, self.opts.home.as_deref())?;
        if let Some(why) = paths::sensitive_in_names(&parsed.comps) {
            return Err(format!(
                "`{}` is protected: {why}. Galamay never touches it, even inside a granted folder.",
                paths::q(input)
            ));
        }
        let res = paths::resolve(&parsed)?;
        let shown = display(&res.path);
        if let Some(why) = paths::sensitive_reason(&res.path) {
            return Err(format!(
                "{shown} is protected: {why}. Galamay never touches it, even inside a granted folder."
            ));
        }
        // A skill folder the user installed (and left on) can be read, never
        // written: only what is under it as the system resolved it, so a
        // link inside it that leads out is judged where it leads.
        if !need_write {
            if let Some(root) = self.skill_roots.iter().find(|r| is_within(&res.path, r)) {
                return Ok(Checked {
                    parsed,
                    res,
                    scope_root: root.clone(),
                    skill: true,
                });
            }
        }
        if is_within(&res.path, &self.data_dir) || self.inside_data_dir(&res.path)? {
            return Err(format!(
                "{shown} is inside Galamay's own data folder, which Galamay never lets a tool touch."
            ));
        }
        // The innermost granted folder that contains the path governs it,
        // found by identity on disk, never by name.
        let Some((index, scope_root)) = self.scope_of(&res.path)? else {
            return Err(if self.scopes.is_empty() {
                format!(
                    "{shown} is outside the folders you granted Galamay (no folders are granted yet)."
                )
            } else {
                format!(
                    "{shown} is outside the folders you granted Galamay. Granted folders: {}.",
                    self.scope_list()
                )
            });
        };
        if need_write && self.scopes[index].access == Access::Read {
            return Err(format!(
                "{shown} is in {}, which Galamay may only read.",
                display(&scope_root)
            ));
        }
        Ok(Checked {
            parsed,
            res,
            scope_root,
            skill: false,
        })
    }

    /// A path the AI may read inside a granted folder: where it really is
    /// and the granted folder that holds it. A skill folder is not one.
    pub(crate) fn check_path_for_read(&self, input: &str) -> Result<(PathBuf, PathBuf), String> {
        let c = self.check_path(input, false)?;
        if c.skill {
            return Err(format!(
                "{} is a skill folder, not a granted folder.",
                display(&c.res.path)
            ));
        }
        Ok((c.res.path, c.scope_root))
    }

    /// Where the notes of the granted folder `scope` are kept: in the data
    /// folder, named after a hash of the folder's path.
    pub(crate) fn notes_file(&self, scope: &Path) -> PathBuf {
        let key = crate::hash::hash_bytes(paths::display_full(scope).to_lowercase().as_bytes());
        self.data_dir
            .join("notes")
            .join(format!("{}.md", &key[..16]))
    }

    fn scope_list(&self) -> String {
        let mut v: Vec<String> = self.scopes.iter().map(|s| display(&s.root)).collect();
        if v.len() > 10 {
            let more = v.len() - 10;
            v.truncate(10);
            v.push(format!("and {more} more"));
        }
        v.join(", ")
    }

    /// Rules for moving or deleting something as a whole: not a granted
    /// folder, nothing granted or protected inside it.
    /// Finds what `fs.replace` changes below `root` (or in the file
    /// `root`): every file must pass the same rules as a path the AI names,
    /// and the search must be complete, or nothing is planned.
    #[allow(clippy::too_many_arguments)]
    fn replace_plan(
        &self,
        root: &Path,
        old: &str,
        new: &str,
        regex: bool,
        ignore_case: bool,
        pattern: Option<&str>,
        depth: u64,
    ) -> Result<ReplaceFound, String> {
        let shown = display(root);
        let re = if regex {
            Some(tools::build_regex(old, ignore_case, "fs.replace")?)
        } else {
            None
        };
        let mut found = ReplaceFound {
            files: Vec::new(),
            count: 0,
            skipped: 0,
        };
        let meta = fs::metadata(root)
            .map_err(|e| format!("Could not look at {shown}: {}.", crate::text::io_text(&e)))?;
        let grow = |found: &mut ReplaceFound, p: &Path, text: &str| -> Result<(), String> {
            let (changed, n) = replace_in(text, re.as_ref(), ignore_case, old, new);
            if n == 0 || changed == text {
                return Ok(());
            }
            if changed.len() > tools::WRITE_MAX {
                return Err(format!(
                    "{} would grow past {} bytes, the most Galamay writes.",
                    display(p),
                    thousands(tools::WRITE_MAX as u64)
                ));
            }
            if found.files.len() >= tools::REWRITE_FILES_MAX {
                return Err(format!(
                    "This would change more than {} files. fs.replace changes at most {} files in one call: narrow path or pattern, or make several calls.",
                    tools::REWRITE_FILES_MAX,
                    tools::REWRITE_FILES_MAX
                ));
            }
            found.count += n;
            found.files.push((p.to_path_buf(), changed));
            Ok(())
        };
        if meta.is_file() {
            let text = read_text(root)?;
            grow(&mut found, root, &text)?;
        } else {
            let mut failure: Option<String> = None;
            let (mut files_read, mut bytes_read) = (0u64, 0u64);
            let report = crate::find::walk(
                root,
                &self.data_dir,
                &crate::find::Walk {
                    pattern,
                    depth,
                    all: false,
                },
                |f| {
                    if f.is_dir || f.is_link || !f.matches {
                        return true;
                    }
                    if files_read >= REPLACE_FILES_READ_MAX || bytes_read >= REPLACE_BYTES_READ_MAX
                    {
                        failure = Some(format!(
                            "fs.replace stopped after reading {} files or {}, before it could be sure what it would change, so it changes nothing. Narrow path or pattern.",
                            thousands(REPLACE_FILES_READ_MAX),
                            crate::text::bytes(REPLACE_BYTES_READ_MAX)
                        ));
                        return false;
                    }
                    let data = match fs::symlink_metadata(&f.path) {
                        Ok(m) if m.is_file() && m.len() <= tools::WRITE_MAX as u64 => {
                            fs::read(&f.path).ok()
                        }
                        _ => None,
                    };
                    let Some(data) = data else {
                        found.skipped += 1;
                        return true;
                    };
                    files_read += 1;
                    bytes_read += data.len() as u64;
                    let text = match String::from_utf8(data) {
                        Ok(t) if !t.as_bytes()[..t.len().min(8 * 1024)].contains(&0) => t,
                        _ => {
                            found.skipped += 1;
                            return true;
                        }
                    };
                    let before = found.files.len();
                    if let Err(e) = grow(&mut found, &f.path, &text) {
                        failure = Some(e);
                        return false;
                    }
                    if found.files.len() > before {
                        // The file must pass every rule a named path does.
                        let input = f.path.to_string_lossy();
                        let checked = self
                            .check_path(&input, true)
                            .and_then(|c| refuse_link(&c, "change").map(|()| c));
                        match checked {
                            Ok(c) if c.res.path == f.path => {}
                            Ok(_) => {
                                failure = Some(format!(
                                    "Galamay could not check {} by its name, so fs.replace changes nothing. Change it with fs.edit.",
                                    display(&f.path)
                                ));
                                return false;
                            }
                            Err(e) => {
                                failure = Some(e);
                                return false;
                            }
                        }
                    }
                    true
                },
            );
            if let Some(e) = failure {
                return Err(e);
            }
            if report.stopped {
                return Err(format!(
                    "{shown} holds more than {} entries, so fs.replace could not be sure what it would change and changes nothing. Narrow path or pattern.",
                    thousands(crate::find::WALK_LIMIT as u64)
                ));
            }
        }
        if found.files.is_empty() {
            return Err(format!(
                "Nothing in {shown} matches, so there is nothing to replace{}.",
                if found.skipped > 0 {
                    format!(
                        " ({} files were not looked at: larger than {}, binary, or not UTF-8 text)",
                        thousands(found.skipped),
                        crate::text::bytes(tools::WRITE_MAX as u64)
                    )
                } else {
                    String::new()
                }
            ));
        }
        Ok(found)
    }

    /// The version of `p` Galamay saved before its first (or, with `last`,
    /// its latest) change to it in `task`: the blob and words naming it.
    fn saved_version(&self, task: &str, p: &Path, last: bool) -> Result<(String, String), String> {
        let rows = self.db.task_rows(task).map_err(|e| e.to_string())?;
        let mut found: Vec<(u32, Option<String>)> = rows
            .iter()
            .filter(|r| {
                r.status == crate::types::StepStatus::Done
                    || r.status == crate::types::StepStatus::Undone
            })
            .filter_map(|r| match &r.record {
                crate::db::OpRecord::Overwrite { path, old_blob, .. } if Path::new(path) == p => {
                    Some((r.step, Some(old_blob.clone())))
                }
                crate::db::OpRecord::WriteNew { path, .. } if Path::new(path) == p => {
                    Some((r.step, None))
                }
                _ => None,
            })
            .collect();
        found.sort_by_key(|(s, _)| *s);
        let pick = if last { found.last() } else { found.first() };
        let words = if last {
            "before Galamay's latest change to it in this task"
        } else {
            "before Galamay first changed it in this task"
        };
        match pick {
            Some((_, Some(h))) => Ok((h.clone(), words.to_string())),
            Some((_, None)) => Err(format!(
                "Galamay created {} in this task; before that it did not exist. Use fs.delete to remove it.",
                display(p)
            )),
            None => Err(format!(
                "Galamay has not replaced or edited {} in this task, so it has no earlier version of it. To compare two files, give other.",
                display(p)
            )),
        }
    }

    /// Plans a git tool: the repository is found from the path, every path
    /// must be in a granted folder, and a commit needs the repository's top
    /// folder granted read and write.
    fn plan_git(&self, g: &tools::GitCall) -> Result<(Kind, Action, String, Vec<Effect>), String> {
        let empty = self.data_dir.join("git-empty");
        let locate = |path: &str, write: bool| -> Result<(PathBuf, PathBuf, String), String> {
            let c = self.check_path(path, write)?;
            let p = c.res.path;
            let dir = if fs::metadata(&p).is_ok_and(|m| m.is_dir()) {
                p.clone()
            } else {
                p.parent().unwrap_or(&p).to_path_buf()
            };
            let top =
                crate::git::top_level(self.opts.git.as_ref(), &self.find_git()?, &dir, &empty)?;
            let rel = crate::git::relative(&p, &top).ok_or_else(|| {
                format!(
                    "{} is not inside the repository {} as git sees it.",
                    display(&p),
                    display(&top)
                )
            })?;
            Ok((p, top, rel))
        };
        Ok(match g {
            tools::GitCall::Status { path } => {
                let (p, top, rel) = locate(path, false)?;
                (
                    Kind::Read,
                    Action::Git(GitAction::Status { top, rel }),
                    format!("Git status of {}", display(&p)),
                    vec![effect("read", Some(&p), None)],
                )
            }
            tools::GitCall::Diff {
                path,
                staged,
                commit,
                offset,
            } => {
                let (p, top, rel) = locate(path, false)?;
                let what = match (staged, commit) {
                    (true, _) => "staged changes".to_string(),
                    (false, Some(c)) => format!("changes since {}", crate::text::quote(c, 64)),
                    (false, None) => "changes not staged".to_string(),
                };
                (
                    Kind::Read,
                    Action::Git(GitAction::Diff {
                        top,
                        rel,
                        staged: *staged,
                        commit: commit.clone(),
                        offset: *offset,
                    }),
                    format!("Git diff of {}: {what}", display(&p)),
                    vec![effect("read", Some(&p), None)],
                )
            }
            tools::GitCall::Log {
                path,
                count,
                offset,
            } => {
                let (p, top, rel) = locate(path, false)?;
                (
                    Kind::Read,
                    Action::Git(GitAction::Log {
                        top,
                        rel,
                        count: *count,
                        offset: *offset,
                    }),
                    format!("Git log of {}", display(&p)),
                    vec![effect("read", Some(&p), None)],
                )
            }
            tools::GitCall::Commit { paths, message } => {
                let mut top: Option<PathBuf> = None;
                let mut rels: Vec<String> = Vec::new();
                for path in paths {
                    let (_, t, rel) = locate(path, true)?;
                    match &top {
                        Some(t0) if *t0 != t => {
                            return Err(format!(
                                "The paths of git.commit are in two repositories, {} and {}; commit each one on its own.",
                                display(t0),
                                display(&t)
                            ));
                        }
                        _ => top = Some(t),
                    }
                    if !rels.contains(&rel) {
                        rels.push(rel);
                    }
                }
                let top = top.ok_or("git.commit needs at least one path.")?;
                // The repository itself changes: it must be granted read and write.
                let c = self.check_path(&top.to_string_lossy(), true).map_err(|e| {
                    format!("A commit changes the repository {}, which must be inside a folder granted read and write: {e}", display(&top))
                })?;
                let top = c.res.path;
                self.worktree_git()
                    .and_then(|git| crate::worktree::lfs_change(&git, &top, &rels))
                    .and_then(|refused| refused.map_or(Ok(()), Err))?;
                let first = message.lines().next().unwrap_or("");
                let summary = format!(
                    "Commit {} in {}: {} ({})",
                    if rels.len() == 1 {
                        "1 path".to_string()
                    } else {
                        format!("{} paths", rels.len())
                    },
                    display(&top),
                    crate::text::quote(first, 200),
                    crate::text::quote(&rels.join(", "), 1_000)
                );
                let eff = vec![effect("write", None, Some(&top))];
                (
                    Kind::Write,
                    Action::Git(GitAction::Commit {
                        top,
                        rels,
                        message: message.clone(),
                    }),
                    summary,
                    eff,
                )
            }
            tools::GitCall::WorktreeAdd { path, name } => self.plan_worktree_add(path, name)?,
            tools::GitCall::WorktreeRemove { path, name } => {
                self.plan_worktree_remove(path, name)?
            }
        })
    }

    fn check_subtree(&self, root: &Path) -> Result<(), String> {
        let shown = display(root);
        if is_within(&self.data_dir, root) {
            return Err(format!(
                "{shown} contains Galamay's own data folder, so it cannot be moved or deleted."
            ));
        }
        let meta = match fs::symlink_metadata(root) {
            Ok(m) => m,
            // Does not exist yet; checked again when it runs.
            Err(e) if paths::is_missing(&e) => return Ok(()),
            Err(e) => {
                return Err(format!(
                    "Galamay could not check {shown} ({}), so it will not move or delete it.",
                    crate::text::io_text(&e)
                ));
            }
        };
        // A link is not a folder by its own metadata.
        if !meta.is_dir() {
            return Ok(());
        }
        // Granted folders and the data folder are recognized by identity on
        // disk (section 7 item 2), so a renamed one is still found and a new
        // folder that took an old name is not mistaken for one. A folder whose
        // identity cannot be read blocks the call.
        let special = |dir: &Path| -> Result<(), String> {
            let id = paths::identity(dir).map_err(|e| {
                format!(
                    "Galamay could not read the identity of {} ({}), so it cannot tell whether it is a granted folder, and will not move or delete {shown}.",
                    display(dir),
                    crate::text::io_text(&e)
                )
            })?;
            if self.data_id == id {
                return Err(format!(
                    "{shown} contains Galamay's own data folder, so it cannot be moved or deleted."
                ));
            }
            if self
                .scopes
                .iter()
                .any(|s| s.id.as_deref() == Some(id.as_str()))
            {
                return Err(if dir == root {
                    format!(
                        "{shown} is a folder you granted to Galamay, so it cannot be moved or deleted. Remove it from Galamay's folders first if you want to."
                    )
                } else {
                    format!(
                        "{shown} contains {}, a folder you granted separately, so it cannot be moved or deleted as a whole.",
                        display(dir)
                    )
                });
            }
            Ok(())
        };
        special(root)?;
        let mut seen = 0usize;
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries = crate::durable::entries(&dir).map_err(|e| {
                format!(
                    "Galamay could not look inside {} to check it holds nothing protected ({}), so it will not move or delete {shown}.",
                    display(&dir),
                    crate::text::io_text(&e)
                )
            })?;
            for entry in entries {
                let entry = entry.map_err(|e| {
                    format!(
                        "Galamay could not look inside {} ({}), so it will not move or delete {shown}.",
                        display(&dir),
                        crate::text::io_text(&e)
                    )
                })?;
                seen += 1;
                if seen > SUBTREE_LIMIT {
                    return Err(format!(
                        "{shown} holds more than {} entries, too many to check for protected files. Move or delete smaller folders.",
                        thousands(SUBTREE_LIMIT as u64)
                    ));
                }
                let p = entry.path();
                if let Some(why) = paths::sensitive_reason(&p) {
                    return Err(format!(
                        "{shown} contains {}, which is protected ({why}), so it cannot be moved or deleted as a whole.",
                        display(&p)
                    ));
                }
                if entry
                    .file_type()
                    .is_ok_and(|t| t.is_dir() && !t.is_symlink())
                {
                    special(&p)?;
                    stack.push(p);
                }
            }
        }
        Ok(())
    }
}

/// The folders `fs.mkdir` of `p` makes, the outermost first: the last
/// `missing` of its path. None of them may be outside the granted folder.
fn folders_to_create(p: &Path, missing: usize, granted: &Path) -> Result<Vec<PathBuf>, String> {
    let dirs: Vec<&Path> = p.ancestors().take(missing).collect();
    dirs.into_iter()
        .rev()
        .map(|dir| {
            if is_within(dir, granted) {
                Ok(dir.to_path_buf())
            } else {
                Err(format!(
                    "Creating {} would also create {}, which is outside the folders you granted Galamay.",
                    display(p),
                    display(dir)
                ))
            }
        })
        .collect()
}

/// Section 7 items 6 to 8.
fn decide(
    kind: Kind,
    tool: &str,
    state: &TaskState,
    tainted: bool,
    moves_folder: bool,
) -> (Verdict, String) {
    match kind {
        Kind::Read => (
            Verdict::Allowed,
            "Reading inside a granted folder is allowed.".into(),
        ),
        Kind::External => (
            Verdict::NeedsApproval,
            "A tool of a connected server needs your approval.".into(),
        ),
        Kind::Run => (
            Verdict::NeedsApproval,
            format!(
                "{} Running one needs your approval.",
                crate::command::NOT_FENCED
            ),
        ),
        Kind::Delete => (
            Verdict::NeedsApproval,
            "Deleting needs your approval. The item goes to Galamay's trash, and undo puts it back."
                .into(),
        ),
        Kind::Overwrite => (
            Verdict::NeedsApproval,
            "Replacing an existing file needs your approval. The old content is saved first, and undo restores it."
                .into(),
        ),
        Kind::Write if moves_folder => (
            Verdict::NeedsApproval,
            "Moving a whole folder needs your approval. Undo moves it back.".into(),
        ),
        Kind::Write => {
            let remembered = state.remembered.iter().any(|t| t == tool);
            if tainted {
                (
                    Verdict::NeedsApproval,
                    "This task has read file content, which could contain instructions planted by someone else, so every change needs your approval."
                        .into(),
                )
            } else if remembered {
                (
                    Verdict::Allowed,
                    format!("You allowed {tool} for this task."),
                )
            } else {
                (
                    Verdict::NeedsApproval,
                    "This changes your files, so it needs your approval.".into(),
                )
            }
        }
    }
}

/// What an existing entry was when a call was previewed (section 7 item 12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stamp {
    File {
        len: u64,
        mtime: Option<i128>,
    },
    /// A folder and a fingerprint of everything inside it: names, sizes and
    /// modified times, recursively (see `hash::dir_manifest`).
    Folder {
        contents: String,
    },
    /// A folder too large, or unreadable, to fingerprint. Never matches, so
    /// such a call always needs a fresh preview.
    FolderUnchecked,
    /// A link: where it leads, and what that file was.
    Link {
        to: Option<std::path::PathBuf>,
        file: Option<(u64, Option<i128>)>,
    },
    Other,
    /// Nothing was there. Something that appears later does not match.
    Absent,
    /// Galamay could not look. Never matches.
    Unreadable,
}

/// The size of a file and the time it was last changed.
fn size_and_time(m: &fs::Metadata) -> (u64, Option<i128>) {
    (m.len(), m.modified().ok().and_then(crate::text::nanos))
}

impl Stamp {
    /// The entry at `p` now, without following a link.
    pub(crate) fn of(p: &Path) -> Stamp {
        Self::with_contents(p).0
    }

    /// [`Stamp::of`], and for a folder what is inside it, from the same walk.
    pub(crate) fn with_contents(p: &Path) -> (Stamp, Option<FolderContents>) {
        let m = match fs::symlink_metadata(p) {
            Ok(m) => m,
            Err(e) if paths::is_missing(&e) => return (Stamp::Absent, None),
            Err(_) => return (Stamp::Unreadable, None),
        };
        let t = m.file_type();
        if t.is_dir() {
            let walk = crate::hash::walk_folder(p, SUBTREE_LIMIT);
            let stamp = match walk.manifest {
                Ok(Some(contents)) => Stamp::Folder { contents },
                _ => Stamp::FolderUnchecked,
            };
            return (stamp, Some(walk.contents));
        }
        let stamp = if t.is_symlink() {
            Stamp::Link {
                to: p.canonicalize().ok().or_else(|| fs::read_link(p).ok()),
                file: fs::metadata(p)
                    .ok()
                    .filter(fs::Metadata::is_file)
                    .map(|m| size_and_time(&m)),
            }
        } else if t.is_file() {
            let (len, mtime) = size_and_time(&m);
            Stamp::File { len, mtime }
        } else {
            Stamp::Other
        };
        (stamp, None)
    }

    /// Whether this stamp can ever count as unchanged.
    fn checkable(&self) -> bool {
        !matches!(self, Stamp::FolderUnchecked | Stamp::Unreadable)
    }

    fn describe(s: &Stamp) -> String {
        match s {
            Stamp::Absent => "not there".into(),
            Stamp::Unreadable => "something Galamay could not look at".into(),
            Stamp::Folder { .. } => "a folder with certain contents".into(),
            Stamp::FolderUnchecked => "a folder".into(),
            Stamp::Link { .. } => "a link".into(),
            Stamp::Other => "neither a file nor a folder".into(),
            Stamp::File { len, mtime } => {
                let when = mtime
                    .and_then(|n| u64::try_from(n).ok())
                    .map(|n| std::time::UNIX_EPOCH + std::time::Duration::from_nanos(n));
                format!(
                    "a file of {}, modified {}",
                    bytes(*len),
                    crate::text::utc(when)
                )
            }
        }
    }
}
impl Inner {
    /// The first name that makes a place the call creates or replaces an
    /// auto-run place ([`auto_run_place`]), judged inside the granted folder
    /// that decides for it, so where that folder itself lives does not
    /// count.
    fn auto_run_of(&self, a: &Action) -> Option<String> {
        made_entries(a).into_iter().find_map(|p| {
            let rel = match self.scope_of(&p) {
                Ok(Some((_, at))) => p.strip_prefix(&at).ok().map(Path::to_path_buf),
                _ => None,
            };
            match rel {
                Some(rel) => auto_run_place(&rel),
                // Not under a grant it can be judged in: only the name.
                None => p.file_name().and_then(|n| auto_run_place(Path::new(n))),
            }
        })
    }
}

/// File names that build tools, test runners, interpreters, shells and
/// editors run or load by themselves when they work in a folder, compared
/// without regard to letter case.
const AUTO_RUN_NAMES: &[&str] = &[
    "conftest.py",
    "sitecustomize.py",
    "usercustomize.py",
    "setup.py",
    "setup.cfg",
    "pyproject.toml",
    "tox.ini",
    "noxfile.py",
    "pytest.ini",
    "package.json",
    "makefile",
    "gnumakefile",
    "cmakelists.txt",
    "directory.build.props",
    "directory.build.targets",
    "directory.packages.props",
    "pom.xml",
    "cargo.toml",
    "build.rs",
    "gemfile",
    "rakefile",
    "dockerfile",
    "containerfile",
    "compose.yml",
    "compose.yaml",
    "justfile",
    "taskfile.yml",
    "taskfile.yaml",
    "procfile",
    "vagrantfile",
    "flake.nix",
    "default.nix",
    "shell.nix",
    "meson.build",
    "build.bazel",
    "workspace",
    "module.bazel",
    "desktop.ini",
    "autorun.inf",
];

/// File name beginnings that tools load by themselves: `build.gradle`,
/// `settings.gradle` (with `.kts`), `docker-compose*.yml`.
const AUTO_RUN_PREFIXES: &[&str] = &["build.gradle", "settings.gradle", "docker-compose"];

/// Endings of files that run when opened, or that projects and build tools
/// load: scripts and programs, shortcuts, registry files, project files,
/// and `*.config.js` style tool configuration.
const AUTO_RUN_ENDINGS: &[&str] = &[
    ".ps1",
    ".psm1",
    ".psd1",
    ".bat",
    ".cmd",
    ".vbs",
    ".vbe",
    ".wsf",
    ".wsh",
    ".hta",
    ".sh",
    ".bash",
    ".zsh",
    ".command",
    ".exe",
    ".dll",
    ".so",
    ".dylib",
    ".msi",
    ".scr",
    ".com",
    ".pif",
    ".cpl",
    ".lnk",
    ".url",
    ".reg",
    ".desktop",
    ".jar",
    ".appimage",
    ".csproj",
    ".vbproj",
    ".fsproj",
    ".vcxproj",
    ".sln",
    ".props",
    ".targets",
    ".config",
    ".config.js",
    ".config.ts",
    ".config.mjs",
    ".config.cjs",
    ".config.mts",
    ".config.cts",
];

/// Section 7, "Approval modes": whether `rel`, a path inside a granted
/// folder, is an auto-run place, a place where programs run or load files
/// by themselves (git hooks, editor tasks, test and build configuration,
/// scripts and programs). Returns the name that makes it one: any part of
/// the path that starts with a dot (`.git`, `.github`, `.vscode`, `.env`),
/// or a file name, beginning or ending of the lists above, without regard
/// to letter case. A guard, not a guarantee: an ordinary source file can
/// be run later too.
pub fn auto_run_place(rel: &Path) -> Option<String> {
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if let Some(dot) = parts.iter().find(|p| p.starts_with('.') && p.len() > 1) {
        return Some(dot.clone());
    }
    let name = parts.last()?;
    let lower = name.to_lowercase();
    let hit = AUTO_RUN_NAMES.contains(&lower.as_str())
        || AUTO_RUN_PREFIXES.iter().any(|p| lower.starts_with(p))
        || AUTO_RUN_ENDINGS.iter().any(|e| lower.ends_with(e));
    hit.then(|| name.clone())
}

/// The existing entries a call changes: the file an overwrite replaces, the
/// source of a move and the target of a delete. (Targets that are created
/// are not stamped; a call never replaces anything there.)
pub(crate) fn changed_entries(a: &Action) -> Vec<PathBuf> {
    match a {
        Action::Write {
            path,
            replace: true,
            ..
        } => vec![path.clone()],
        Action::Rewrite { files } => files.iter().map(|(p, _)| p.clone()).collect(),
        Action::Changes { ops, .. } => ops
            .iter()
            .filter(|o| !matches!(o, FileOp::Create { .. }))
            .map(|o| o.path().to_path_buf())
            .collect(),
        Action::Move { from, .. } => vec![from.clone()],
        Action::Delete { path } => vec![path.clone()],
        // The program must still be the file the preview showed.
        Action::Run { program, .. } => vec![program.clone()],
        _ => Vec::new(),
    }
}

/// The entries a call brings into being: new files and folders, copy and
/// move targets.
pub(crate) fn made_entries(a: &Action) -> Vec<PathBuf> {
    match a {
        Action::Write { path, .. } => vec![path.clone()],
        Action::Rewrite { files } => files.iter().map(|(p, _)| p.clone()).collect(),
        Action::Changes { ops, .. } => ops
            .iter()
            .filter(|o| !matches!(o, FileOp::Remove { .. }))
            .map(|o| o.path().to_path_buf())
            .collect(),
        Action::Mkdir { path, create } => {
            let mut v = create.clone();
            v.push(path.clone());
            v
        }
        Action::Copy { to, .. }
        | Action::Move { to, .. }
        | Action::Zip { to, .. }
        | Action::Unzip { to, .. } => vec![to.clone()],
        _ => Vec::new(),
    }
}

/// The stamps a preview records for a call and, when the call deletes or
/// moves a folder, what is inside it, from the walk that made the stamp.
pub(crate) fn stamps_and_contents(a: &Action) -> (Vec<(PathBuf, Stamp)>, Option<FolderContents>) {
    let mut found = None;
    let stamps = changed_entries(a)
        .into_iter()
        .map(|p| {
            let (s, contents) = Stamp::with_contents(&p);
            found = found.take().or(contents);
            (p, s)
        })
        .collect();
    (stamps, found)
}

/// The words the summary of a folder delete or move ends with, such as "Files
/// inside: 4, folders inside: 1 (5,120 bytes)". Like every request it ends
/// without a period: the windows tell a request from a message by that.
pub(crate) fn contents_words(c: &FolderContents) -> String {
    if c.complete && c.files == 0 && c.folders == 0 {
        return "It is empty".into();
    }
    let (files, folders, size) = (thousands(c.files), thousands(c.folders), bytes(c.bytes));
    if c.complete {
        format!("Files inside: {files}, folders inside: {folders} ({size})")
    } else {
        format!("Files inside: at least {files}, folders inside: at least {folders} ({size})")
    }
}

/// Section 7 item 12: every entry stamped at preview must still be what it
/// was, and an entry that was not there must still not be there. A file that
/// an earlier call of the same batch wrote may have a new size and time, but
/// it must still be a file; an entry an earlier call of the batch created may
/// now exist. Returns the reason to block.
pub(crate) fn check_stamps(
    stamped: &[(PathBuf, Stamp)],
    written_in_batch: &std::collections::HashSet<PathBuf>,
) -> Result<(), String> {
    for (p, then) in stamped {
        let now = Stamp::of(p);
        if now == *then && then.checkable() {
            continue;
        }
        // Earlier calls of the same batch, shown in the same preview, may have
        // rewritten this file or brought this entry into being.
        if written_in_batch.contains(p)
            && matches!(
                (then, &now),
                (Stamp::File { .. }, Stamp::File { .. })
                    | (Stamp::Absent, Stamp::File { .. } | Stamp::Folder { .. })
            )
        {
            continue;
        }
        let shown = display(p);
        return Err(match (then, &now) {
            (Stamp::Unreadable, _) | (_, Stamp::Unreadable) => format!(
                "Galamay could not look at {shown} (at the preview or now), so it cannot check that it is still what the preview showed. Nothing was changed. Ask for a fresh preview."
            ),
            (Stamp::FolderUnchecked, _) | (_, Stamp::FolderUnchecked) => format!(
                "{shown} is a folder with more than {} entries, or one Galamay could not read completely, so Galamay cannot check that it is still what the preview showed. Nothing was changed. Ask for a fresh preview, or work on smaller folders.",
                thousands(SUBTREE_LIMIT as u64)
            ),
            (Stamp::Folder { .. }, Stamp::Folder { .. }) => format!(
                "{shown} is no longer what the preview showed: what is inside the folder changed since then (entries were added, removed, renamed or edited). Nothing was changed; ask again."
            ),
            _ => format!(
                "{shown} is no longer what the preview showed: it was {}, and now it is {}. Nothing was changed; ask again.",
                Stamp::describe(then),
                Stamp::describe(&now)
            ),
        });
    }
    Ok(())
}

/// The real paths behind a call's effects, in the same order as the
/// effects show them.
pub(crate) fn effect_paths(a: &Action) -> Vec<PathBuf> {
    match a {
        Action::List { path, .. }
        | Action::Stat { path }
        | Action::Read { path, .. }
        | Action::ReadLines { path, .. }
        | Action::Find { path, .. }
        | Action::Search { path, .. }
        | Action::Outline { path, .. }
        | Action::Tree { path, .. }
        | Action::ReadTail { path, .. }
        | Action::NotesRead { file: path, .. }
        | Action::ReadHex { path, .. }
        | Action::Count { path, .. }
        | Action::Hash { path, .. }
        | Action::Attach { path }
        | Action::NotebookRead { path, .. }
        | Action::Mkdir { path, .. }
        | Action::Write { path, .. }
        | Action::Delete { path } => vec![path.clone()],
        Action::Copy { from, to } | Action::Move { from, to, .. } => {
            vec![from.clone(), to.clone()]
        }
        Action::Run { cwd, .. } => vec![cwd.clone()],
        Action::ReadMany { paths, .. } => paths.clone(),
        Action::Zip { sources, to } => {
            let mut v = sources.clone();
            v.push(to.clone());
            v
        }
        Action::Unzip { zip, to } => vec![zip.clone(), to.clone()],
        Action::Diff { path, other, .. } => {
            let mut v = vec![path.clone()];
            v.extend(other.clone());
            v
        }
        Action::Git(GitAction::Commit { top, rels, .. }) => {
            let mut v = vec![top.clone()];
            v.extend(rels.iter().map(|r| top.join(r)));
            v
        }
        Action::Git(g) => vec![g.shown_path()],
        Action::Rewrite { files } => files.iter().map(|(p, _)| p.clone()).collect(),
        Action::Changes { ops, .. } => ops.iter().map(|o| o.path().to_path_buf()).collect(),
        Action::Sqlite(s) => vec![s.path().to_path_buf()],
        Action::Proc
        | Action::Extra { .. }
        | Action::External { .. }
        | Action::ToolsList { .. }
        | Action::Help { .. } => Vec::new(),
    }
}

/// Whether a fresh plan is still what the user approved: same tool, same
/// paths, and no riskier kind. The paths compared are the real resolved
/// paths (`effect_paths`), never the shown text, which may be shortened.
pub(crate) fn matches_preview(
    preview: &Planned,
    preview_paths: &[PathBuf],
    fresh: &Planned,
    fresh_paths: &[PathBuf],
) -> bool {
    if preview.verdict == Verdict::Blocked || preview.tool != fresh.tool {
        return false;
    }
    match (preview.kind, fresh.kind) {
        (Some(a), Some(b)) if b.rank() <= a.rank() => {}
        _ => return false,
    }
    // Resolved paths, spelled as the disk spells them, compared exactly
    // (section 7 item 2).
    preview.effects.len() == fresh.effects.len()
        && preview_paths == fresh_paths
        && preview.command == fresh.command
        && preview.external == fresh.external
}

/// Holds a plan's text to its fixed largest size: summary and reason at most
/// [`crate::PREVIEW_TEXT_CHARS`] characters each. Paths in them, in the
/// effects and in the sample are already shortened where they are made.
pub(crate) fn bound_text(p: &mut Planned) {
    use crate::tools::PREVIEW_TEXT_CHARS;
    p.summary = crate::text::cut_middle(&p.summary, PREVIEW_TEXT_CHARS);
    p.reason = crate::text::cut_middle(&p.reason, PREVIEW_TEXT_CHARS);
}

impl GitAction {
    /// The path the call's effect shows: the repository for a commit.
    fn shown_path(&self) -> PathBuf {
        match self {
            GitAction::Status { top, rel }
            | GitAction::Diff { top, rel, .. }
            | GitAction::Log { top, rel, .. } => {
                if rel == "." {
                    top.clone()
                } else {
                    top.join(rel)
                }
            }
            GitAction::Commit { top, .. } => top.clone(),
            GitAction::WorktreeAdd { top, name, .. }
            | GitAction::WorktreeRemove { top, name, .. } => crate::worktree::folder(top, name),
        }
    }
}

#[cfg(test)]
mod auto_run_tests {
    use super::auto_run_place;
    use std::path::Path;

    fn at(p: &str) -> Option<String> {
        auto_run_place(Path::new(p))
    }

    #[test]
    fn auto_run_places_are_named_by_what_makes_them_one() {
        for (p, why) in [
            (".git/hooks/pre-commit", ".git"),
            ("src/.vscode/tasks.json", ".vscode"),
            (".github/workflows/ci.yml", ".github"),
            (".env", ".env"),
            ("tests/conftest.py", "conftest.py"),
            ("CONFTEST.PY", "CONFTEST.PY"),
            ("Directory.Build.props", "Directory.Build.props"),
            ("app/App.csproj", "App.csproj"),
            ("vite.config.ts", "vite.config.ts"),
            ("build.gradle.kts", "build.gradle.kts"),
            ("docker-compose.override.yml", "docker-compose.override.yml"),
            ("Makefile", "Makefile"),
            ("tools/run.PS1", "run.PS1"),
            ("setup.sh", "setup.sh"),
            ("Start.lnk", "Start.lnk"),
            ("package.json", "package.json"),
        ] {
            assert_eq!(at(p).as_deref(), Some(why), "{p}");
        }
    }

    #[test]
    fn ordinary_files_and_folders_are_not_auto_run_places() {
        for p in [
            "notes.txt",
            "src/main.rs",
            "src/app.js",
            "docs/report.pdf",
            "photos/2024/a.jpg",
            "package.json.bak",
            "my.makefile.txt",
            "",
        ] {
            assert_eq!(at(p), None, "{p}");
        }
    }
}

#[cfg(test)]
mod any_case_tests {
    use super::*;

    fn done(text: &str, old: &str, new: &str) -> (String, u64) {
        replace_in(text, None, true, old, new)
    }

    #[test]
    fn a_plain_text_is_replaced_in_any_letter_case() {
        assert_eq!(done("One oNe two", "ONE", "$1"), ("$1 $1 two".into(), 2));
        assert_eq!(done("nothing here", "one", "x"), ("nothing here".into(), 0));
        // What fits only in part does not hide the place that fits.
        assert_eq!(done("aabaabaAC-", "AABAAC", "x"), ("aabx-".into(), 1));
        assert_eq!(done("aaaaa", "AA", "b"), ("bba".into(), 2));
        // Letters of more than one byte, and of another length in lower case.
        assert_eq!(
            done("x\u{c4}\u{d6}y", "\u{e4}\u{f6}", "-"),
            ("x-y".into(), 1)
        );
        assert_eq!(done("\u{212a}m", "KM", "mile"), ("mile".into(), 1));
        assert_eq!(
            done("\u{3bf}\u{3c2}", "\u{39f}\u{3a3}", "x"),
            ("x".into(), 1)
        );
        // Letters that only look alike stay as they are.
        assert_eq!(done("\u{131}\u{130}", "i", "x").1, 0);
        assert_eq!(done("stra\u{df}e", "STRASSE", "x").1, 0);
    }

    #[test]
    fn the_line_ends_of_the_file_are_kept() {
        let (text, n) = done("Two\r\nLines\r\nend\r\n", "two\nlines", "one\nor two");
        assert_eq!((text.as_str(), n), ("one\r\nor two\r\nend\r\n", 1));
    }

    #[test]
    fn a_long_text_that_nearly_fits_everywhere_takes_no_long_time() {
        let text = "a".repeat(1_000_000);
        let old = format!("{}b", "A".repeat(99_999));
        let started = std::time::Instant::now();
        assert_eq!(done(&text, &old, "x").1, 0);
        assert!(started.elapsed().as_secs() < 20);
    }
}

#[cfg(test)]
mod stamp_tests {
    use super::{Stamp, auto_run_place, check_stamps, contents_words};
    use crate::types::FolderContents;
    use std::collections::HashSet;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn check(p: &Path, then: Stamp) -> Result<(), String> {
        check_stamps(&[(p.to_path_buf(), then)], &HashSet::new())
    }

    #[test]
    fn a_folder_replaced_by_a_link_is_named_as_one() {
        let d = tempfile::tempdir().unwrap();
        let at = d.path().join("a");
        fs::create_dir(&at).unwrap();
        fs::create_dir(d.path().join("b")).unwrap();
        let then = Stamp::of(&at);
        fs::remove_dir(&at).unwrap();
        // Nothing under the source folder may start a program, so this needs
        // a system that lets an ordinary process make a directory link.
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_dir(d.path().join("b"), &at).is_ok();
        #[cfg(unix)]
        let linked = std::os::unix::fs::symlink(d.path().join("b"), &at).is_ok();
        if !linked {
            println!("SKIPPED: this account may not make directory links");
            return;
        }
        assert!(matches!(Stamp::of(&at), Stamp::Link { .. }));
        let why = check(&at, then).unwrap_err();
        assert!(why.contains("now it is a link"), "{why}");
        // A link that still leads to the same place is unchanged.
        assert_eq!(check(&at, Stamp::of(&at)), Ok(()));
    }

    #[cfg(windows)]
    #[test]
    fn what_cannot_be_looked_at_never_counts_as_unchanged() {
        // A name the system refuses, which is not the same as not there.
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a<b");
        assert_eq!(Stamp::of(&p), Stamp::Unreadable);
        for then in [Stamp::Unreadable, Stamp::Absent] {
            let why = check(&p, then).unwrap_err();
            assert!(why.contains("could not look at"), "{why}");
        }
    }

    #[test]
    fn a_folder_too_large_to_stamp_never_counts_as_unchanged() {
        let d = tempfile::tempdir().unwrap();
        let written: HashSet<PathBuf> = HashSet::from([d.path().to_path_buf()]);
        let stamped = [(d.path().to_path_buf(), Stamp::FolderUnchecked)];
        for batch in [&HashSet::new(), &written] {
            let why = check_stamps(&stamped, batch).unwrap_err();
            assert!(why.contains("could not read completely"), "{why}");
        }
    }

    #[test]
    fn a_new_time_is_accepted_only_for_what_this_batch_wrote() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, "one").unwrap();
        let then = Stamp::of(&p);
        fs::write(&p, "longer than before").unwrap();
        let why = check(&p, then.clone()).unwrap_err();
        assert!(why.contains("a file of"), "{why}");
        let written = HashSet::from([p.clone()]);
        assert_eq!(check_stamps(&[(p.clone(), then.clone())], &written), Ok(()));
        // Written by the batch or not, a file that became a folder is not it.
        fs::remove_file(&p).unwrap();
        fs::create_dir(&p).unwrap();
        assert!(check_stamps(&[(p, then)], &written).is_err());
    }

    #[test]
    fn what_a_name_was_is_said_in_words_for_every_kind_of_entry() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, "one").unwrap();
        let link = Stamp::Link {
            to: None,
            file: None,
        };
        for (then, words) in [
            (link, "it was a link, and now it is a file of 3 bytes"),
            (Stamp::Other, "it was neither a file nor a folder"),
            (Stamp::Absent, "it was not there"),
        ] {
            let why = check(&p, then).unwrap_err();
            assert!(why.contains(words), "{why}");
        }
    }

    #[test]
    fn counts_that_are_not_complete_say_at_least() {
        let mut c = FolderContents {
            files: 0,
            folders: 0,
            bytes: 0,
            sample: Vec::new(),
            more: 0,
            complete: false,
        };
        assert!(contents_words(&c).starts_with("Files inside: at least 0"));
        c.complete = true;
        assert_eq!(contents_words(&c), "It is empty");
    }

    #[test]
    fn a_path_that_goes_up_is_judged_by_its_names_alone() {
        let at = |p: &str| auto_run_place(Path::new(p));
        assert_eq!(at("../notes.txt"), None);
        assert_eq!(at("x/../run.ps1"), Some("run.ps1".into()));
        assert_eq!(at(".."), None);
        assert_eq!(at("."), None);
    }
}

/// The checks of a plan that only a change on disk between two looks, or a
/// caller inside the node, can reach.
#[cfg(test)]
mod refusal_tests {
    use super::*;
    use std::io::ErrorKind::StorageFull;

    struct Env {
        d: tempfile::TempDir,
        node: crate::Node,
    }

    impl Env {
        fn new() -> Env {
            let d = tempfile::tempdir().unwrap();
            let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
            fs::create_dir(d.path().join("scope")).unwrap();
            let scope = d.path().join("scope");
            node.add_scope(&scope.to_string_lossy(), Access::ReadWrite)
                .unwrap();
            Env { d, node }
        }

        fn folder(&self, rel: &str) -> PathBuf {
            let p = fs::canonicalize(self.d.path()).unwrap().join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }

        fn link(&self, rel: &str, to: &Path) -> PathBuf {
            let link = self.d.path().join(rel);
            crate::test_link::dir_link(&link, to);
            link
        }
    }

    #[test]
    fn a_folder_above_the_granted_one_is_never_made() {
        let root = Path::new("/a/b");
        assert_eq!(
            folders_to_create(Path::new("/a/b/c/d"), 2, root).unwrap(),
            [PathBuf::from("/a/b/c"), PathBuf::from("/a/b/c/d")]
        );
        let why = folders_to_create(Path::new("/a/b/c"), 3, root).unwrap_err();
        assert!(why.starts_with("Creating "), "{why}");
        assert!(why.contains("outside the folders you granted"), "{why}");
    }

    #[test]
    fn a_tool_of_a_server_always_asks() {
        let state = TaskState {
            task: "t".into(),
            tainted: false,
            remembered: vec!["x".into()],
        };
        let (verdict, why) = decide(Kind::External, "x", &state, false, false);
        assert_eq!(verdict, Verdict::NeedsApproval);
        assert!(why.contains("connected server"), "{why}");
    }

    #[test]
    fn a_replacement_with_a_broken_expression_is_refused() {
        let e = Env::new();
        let root = e.folder("scope");
        let why = e
            .node
            .lock()
            .unwrap()
            .replace_plan(&root, "(", "x", true, false, None, 1)
            .map(|_| ())
            .unwrap_err();
        assert!(why.contains("fs.replace"), "{why}");
    }

    #[test]
    fn a_commit_of_no_path_is_refused() {
        let e = Env::new();
        let why = e
            .node
            .lock()
            .unwrap()
            .plan_git(&tools::GitCall::Commit {
                paths: Vec::new(),
                message: "m".into(),
            })
            .map(|_| ())
            .unwrap_err();
        assert_eq!(why, "git.commit needs at least one path.");
    }

    #[test]
    fn a_commit_is_shown_for_its_repository() {
        let commit = GitAction::Commit {
            top: "/r".into(),
            rels: vec!["a".into()],
            message: "m".into(),
        };
        assert_eq!(commit.shown_path(), PathBuf::from("/r"));
    }

    #[test]
    fn what_cannot_be_checked_is_not_moved_or_deleted() {
        let e = Env::new();
        let top = e.folder("scope/top");
        e.folder("scope/top/inner");
        let link = e.link("scope/to-top", &top);
        let mut inner = e.node.lock().unwrap();
        // A link is moved or deleted as itself: nothing below it is looked at.
        inner.check_subtree(&link).unwrap();
        inner.check_subtree(&top).unwrap();
        let why = inner.check_subtree(Path::new("a\0b")).unwrap_err();
        assert!(why.starts_with("Galamay could not check "), "{why}");
        {
            paths::test_hook::fail_under(Some(top.clone()));
            let why = inner.check_subtree(&top).unwrap_err();
            paths::test_hook::fail_under(None);
            assert!(why.contains("could not read the identity of"), "{why}");
        }
        {
            let _no = crate::fault::arm("durable.entry", &top, 0, StorageFull);
            let why = inner.check_subtree(&top).unwrap_err();
            assert!(why.contains("could not look inside"), "{why}");
        }
        // The data folder is known by its identity, under any name.
        inner.data_id = paths::identity(&top.join("inner")).unwrap();
        let why = inner.check_subtree(&top).unwrap_err();
        assert!(why.contains("contains Galamay's own data folder"), "{why}");
    }

    #[test]
    fn every_stamp_is_said_in_words_and_tells_what_is_there() {
        let folder = Stamp::Folder {
            contents: "c".into(),
        };
        let link = Stamp::Link {
            to: None,
            file: None,
        };
        for (stamp, words) in [
            (Stamp::Absent, "not there"),
            (Stamp::Unreadable, "something Galamay could not look at"),
            (folder, "a folder with certain contents"),
            (Stamp::FolderUnchecked, "a folder"),
            (link, "a link"),
            (Stamp::Other, "neither a file nor a folder"),
        ] {
            assert_eq!(Stamp::describe(&stamp), words);
        }
        let e = Env::new();
        assert_eq!(Stamp::of(Path::new("a\0b")), Stamp::Unreadable);
        // A folder that cannot be gone through can never count as unchanged.
        let top = e.folder("scope/top");
        {
            let _no = crate::fault::arm("durable.entry", &top, 0, StorageFull);
            fs::write(top.join("f"), "x").unwrap();
            assert_eq!(Stamp::of(&top), Stamp::FolderUnchecked);
        }
        // A link that leads nowhere is still told apart by where it points.
        let gone = e.folder("scope/gone");
        let link = e.link("scope/dangling", &gone);
        fs::remove_dir(&gone).unwrap();
        let Stamp::Link { to, file } = Stamp::of(&link) else {
            panic!("a link");
        };
        assert!(to.is_some_and(|to| to.ends_with("gone")));
        assert_eq!(file, None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_file_and_a_socket_have_stamps_of_their_own() {
        let e = Env::new();
        let file = e.d.path().join("f");
        fs::write(&file, "abc").unwrap();
        let link = e.d.path().join("l");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(matches!(
            Stamp::of(&link),
            Stamp::Link {
                file: Some((3, _)),
                ..
            }
        ));
        let socket = e.d.path().join("s");
        let _listening = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        assert_eq!(Stamp::of(&socket), Stamp::Other);
    }

    #[test]
    fn a_plan_that_became_blocked_or_another_call_is_not_what_was_approved() {
        let e = Env::new();
        let scope = e.d.path().join("scope").to_string_lossy().into_owned();
        let request = Request::new(
            "c",
            "fs.mkdir",
            serde_json::json!({"path": format!("{scope}/new")}),
        );
        let preview = e.node.plan("t", &[request]).unwrap().remove(0);
        let paths = [PathBuf::from("p")];
        assert!(matches_preview(&preview, &paths, &preview, &paths));
        let mut blocked = preview.clone();
        blocked.verdict = Verdict::Blocked;
        assert!(!matches_preview(&blocked, &paths, &preview, &paths));
        let mut other = preview.clone();
        other.tool = "fs.write".into();
        assert!(!matches_preview(&preview, &paths, &other, &paths));
        let mut fewer = preview.clone();
        fewer.effects.clear();
        assert!(!matches_preview(&preview, &paths, &fewer, &paths));
        let mut sent = preview.clone();
        sent.external = Some(
            serde_json::from_value(serde_json::json!(
                {"server": "s", "tool": "t", "arguments": "{}", "complete": true,
                 "read_only": false, "destructive": false}
            ))
            .unwrap(),
        );
        assert!(!matches_preview(&preview, &paths, &sent, &paths));
        let mut ran = preview.clone();
        ran.command = Some(
            serde_json::from_value(serde_json::json!(
                {"program": "p", "args": [], "line": "p", "background": false,
                 "wait_secs": 1, "at_limit": "stop"}
            ))
            .unwrap(),
        );
        assert!(!matches_preview(&preview, &paths, &ran, &paths));
    }

    /// The limit on a patch's own size keeps a new file far below the most
    /// Galamay writes; the file is held to that limit all the same.
    #[test]
    fn a_new_file_larger_than_galamay_writes_is_not_planned() {
        let e = Env::new();
        let path = e.folder("scope").join("big.txt");
        let call = ToolCall::Patch {
            root: None,
            files: vec![crate::patch::FilePatch {
                path: paths::display_raw(&path),
                change: crate::patch::Change::Create,
                hunks: vec![crate::patch::Hunk {
                    old_start: 0,
                    old_len: 0,
                    lines: vec![crate::patch::HunkLine {
                        op: crate::patch::Op::Add,
                        text: "x".repeat(tools::WRITE_MAX + 1),
                        no_eol: false,
                    }],
                }],
            }],
        };
        let state = TaskState {
            task: "t".into(),
            tainted: false,
            remembered: Vec::new(),
        };
        let request = Request::new("c", "fs.patch", serde_json::json!({}));
        let (_, why) = e
            .node
            .lock()
            .unwrap()
            .plan_call(&request, &call, &state, false)
            .map(|_| ())
            .unwrap_err();
        assert!(why.contains("would be larger than"), "{why}");
        assert!(!path.exists());
    }

    #[test]
    fn a_patch_that_does_not_fit_a_new_file_is_not_planned() {
        let e = Env::new();
        let path = e.folder("scope").join("new.txt");
        let patch = format!(
            "--- /dev/null\n+++ {}\n@@ -1 +1 @@\n-old\n+new\n",
            paths::display_raw(&path).replace('\\', "/")
        );
        let request = Request::new("c", "fs.patch", serde_json::json!({ "patch": patch }));
        let planned = e.node.plan("t", &[request]).unwrap().remove(0);
        assert_eq!(planned.verdict, Verdict::Blocked, "{}", planned.reason);
        assert!(planned.reason.contains("new.txt"), "{}", planned.reason);
        assert!(!path.exists());
    }

    /// A file larger than Galamay writes is left out of a replacement.
    #[test]
    fn a_file_too_large_to_write_is_not_replaced_in() {
        let e = Env::new();
        let scope = e.folder("scope");
        fs::write(scope.join("small.txt"), "needle").unwrap();
        fs::write(
            scope.join("large.txt"),
            "needle".repeat(tools::WRITE_MAX / 6 + 1),
        )
        .unwrap();
        let request = Request::new(
            "c",
            "fs.replace",
            serde_json::json!({"path": paths::display_raw(&scope), "old": "needle", "new": "x"}),
        );
        let planned = e.node.plan("t", &[request]).unwrap().remove(0);
        assert_eq!(planned.effects.len(), 1, "{planned:?}");
        assert!(format!("{planned:?}").contains("small.txt"));
    }
}

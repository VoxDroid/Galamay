//! The tool registry (section 6): every tool Galamay offers, with what the
//! instruction block shows of it and the properties the rules read from it.
//!
//! The batch rule (section 9), the taint rule (section 7 item 8), undo
//! (section 8) and the instruction block (section 5) read a tool's
//! properties from here instead of matching tool names. Tools from other
//! sources (an MCP server, later) take their place in the same list with
//! [`ToolSource::Mcp`], and the same rules then apply to them.

use std::sync::OnceLock;

use crate::text::{ParamKind, ParamSpec, ToolSpec};

/// What a tool does, for the rules that treat calls by class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads and changes nothing: never skipped after a failed change, and a
    /// read that fails skips nothing (section 9).
    Read,
    /// Changes files inside the granted folders.
    Change,
    /// Runs something that is not fenced by the granted folders.
    Run,
    /// Controls something Galamay started (stopping a process); treated like
    /// a read by the batch rule.
    Control,
}

/// Where a tool comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolSource {
    /// Built into Galamay (section 6).
    Builtin,
    /// Offered by an MCP server, named by its id. Not used yet.
    Mcp {
        /// The server's id.
        server: String,
    },
}

/// When the instruction block lists a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShownWhen {
    /// Always.
    Always,
    /// Only while commands are switched on for some granted folder.
    CommandsOn,
    /// Only while some connected server offers tools (section 6,
    /// "Connected servers").
    ServersOn,
    /// Only while the user has web access switched on (the web tools).
    WebOn,
    /// Never listed: the tool is named in another tool's line and help page
    /// and stays callable.
    Folded,
    /// Only while the user switched this extra tool on (section 6, "Extra
    /// tools"). The default instruction block lists none of them.
    Extra(crate::extras::ExtraSwitch),
    /// Only in a chat the user let ask other chats, while another chat takes
    /// work (section 13). The engine lists them; no block has them by
    /// itself.
    Chats,
}

/// One tool in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDef {
    /// Name, parameters and description, as the instruction block shows them.
    pub spec: ToolSpec,
    /// Its class.
    pub kind: ToolKind,
    /// Where it comes from.
    pub source: ToolSource,
    /// Whether Galamay can undo what it changes (reads change nothing, so
    /// they count as undoable).
    pub undoable: bool,
    /// Whether returning its result can bring file content (or other data
    /// from the computer) to the AI, which taints the task (section 7 item 8).
    pub taints: bool,
    /// When the instruction block lists it.
    pub shown_when: ShownWhen,
}

impl ToolDef {
    /// The tool's name.
    pub fn name(&self) -> &str {
        &self.spec.name
    }

    /// Whether the batch rule treats it as a read: it is never skipped, and
    /// its failure skips nothing (section 9).
    pub fn reads_only(&self) -> bool {
        matches!(self.kind, ToolKind::Read | ToolKind::Control)
    }
}

fn builtin(
    name: &str,
    kind: ToolKind,
    taints: bool,
    params: Vec<ParamSpec>,
    description: &str,
) -> ToolDef {
    ToolDef {
        spec: ToolSpec {
            name: name.to_owned(),
            params,
            description: description.to_owned(),
        },
        kind,
        source: ToolSource::Builtin,
        undoable: true,
        taints,
        shown_when: ShownWhen::Always,
    }
}

/// The built-in tools, in the order the instruction block lists them.
pub fn builtin_tools() -> &'static [ToolDef] {
    static TOOLS: OnceLock<Vec<ToolDef>> = OnceLock::new();
    TOOLS.get_or_init(make_builtin)
}

/// The registry entry of a tool, or `None` for a name that is not a tool.
pub fn tool_def(name: &str) -> Option<&'static ToolDef> {
    builtin_tools().iter().find(|d| d.name() == name)
}

/// Whether the batch rule treats `tool` as a read (section 9). An unknown
/// tool is not a read: it counts as a change that did not succeed.
pub fn reads_only(tool: &str) -> bool {
    tool_def(tool).is_some_and(ToolDef::reads_only)
}

/// The tools the instruction block lists: every tool shown always, and the
/// command tools too when `commands_on`.
pub fn shown_tools(commands_on: bool) -> Vec<ToolSpec> {
    builtin_tools()
        .iter()
        .filter(|d| match d.shown_when {
            ShownWhen::Always => true,
            ShownWhen::CommandsOn => commands_on,
            ShownWhen::ServersOn | ShownWhen::WebOn | ShownWhen::Folded | ShownWhen::Extra(_) => {
                false
            }
            ShownWhen::Chats => false,
        })
        .map(|d| d.spec.clone())
        .collect()
}

/// The tools the instruction block lists, also `tools.list` when
/// `servers_on`: some connected server offers tools.
pub fn shown_tools_for(commands_on: bool, servers_on: bool) -> Vec<ToolSpec> {
    shown_tools_with(
        commands_on,
        servers_on,
        false,
        &crate::extras::ExtraTools::default(),
    )
}

/// The tools the instruction block lists: [`shown_tools_for`], the web tools
/// when `web_on` (the user has web access switched on), and the extra tools
/// whose switch is on in `extras`.
pub fn shown_tools_with(
    commands_on: bool,
    servers_on: bool,
    web_on: bool,
    extras: &crate::extras::ExtraTools,
) -> Vec<ToolSpec> {
    builtin_tools()
        .iter()
        .filter(|d| match d.shown_when {
            ShownWhen::Always => true,
            ShownWhen::CommandsOn => commands_on,
            ShownWhen::ServersOn => servers_on,
            ShownWhen::WebOn => web_on,
            ShownWhen::Folded => false,
            ShownWhen::Extra(s) => extras.on(s),
            ShownWhen::Chats => false,
        })
        .map(|d| d.spec.clone())
        .collect()
}

/// The prefix of every tool of a connected server: `mcp.<server>.<tool>`.
pub const SERVER_TOOL_PREFIX: &str = "mcp.";

/// A command tool (section 6, "Commands"): listed only while commands are
/// on for some folder, and never undoable.
fn command_tool(
    name: &str,
    kind: ToolKind,
    taints: bool,
    params: Vec<ParamSpec>,
    description: &str,
) -> ToolDef {
    let mut d = builtin(name, kind, taints, params, description);
    d.undoable = false;
    d.shown_when = ShownWhen::CommandsOn;
    d
}

/// A tool that hands work to another chat (section 13): listed by the engine
/// only, and nothing of it can be undone.
fn chat_tool(
    name: &str,
    kind: ToolKind,
    taints: bool,
    params: Vec<ParamSpec>,
    description: &str,
) -> ToolDef {
    let mut d = builtin(name, kind, taints, params, description);
    d.undoable = false;
    d.shown_when = ShownWhen::Chats;
    d
}

/// The tools of section 13, in order.
pub fn chat_tools() -> Vec<ToolSpec> {
    builtin_tools()
        .iter()
        .filter(|d| d.shown_when == ShownWhen::Chats)
        .map(|d| d.spec.clone())
        .collect()
}

fn make_builtin() -> Vec<ToolDef> {
    use ParamKind::{
        Array, Boolean, Edits, FileEdits, Number, Object, Path, Paths, String as Text, Strings,
        Todos,
    };
    use ToolKind::{Change, Control, Read, Run};
    let req = ParamSpec::required;
    let opt = ParamSpec::optional;
    vec![
        builtin(
            "galamay.help",
            Read,
            false,
            vec![opt("topic", Text)],
            "The long guidance for a tool or a topic (format, results, paging, limits). Without topic: the list.",
        ),
        builtin(
            "fs.list",
            Read,
            false,
            vec![req("path", Path), opt("offset", Number)],
            "List a folder, a page at a time.",
        ),
        builtin(
            "fs.stat",
            Read,
            false,
            vec![req("path", Path)],
            "Whether an entry exists; its type, size and time.",
        ),
        builtin(
            "fs.read",
            Read,
            true,
            vec![
                opt("path", Path),
                opt("paths", Paths),
                opt("offset", Number),
                opt("max_bytes", Number),
                opt("line", Number),
                opt("lines", Number),
                opt("tail", Number),
                opt("hex", Boolean),
            ],
            "Read a text file (bytes, lines, tail, several files, hex), a PDF or an image. See help.",
        ),
        builtin(
            "fs.find",
            Read,
            false,
            vec![
                req("path", Path),
                opt("pattern", Text),
                opt("depth", Number),
                opt("offset", Number),
                opt("all", Boolean),
            ],
            "Find names matching pattern (* and ?) below a folder.",
        ),
        builtin(
            "fs.search",
            Read,
            true,
            vec![
                req("path", Path),
                req("text", Text),
                opt("pattern", Text),
                opt("ignore_case", Boolean),
                opt("regex", Boolean),
                opt("depth", Number),
                opt("offset", Number),
            ],
            "Lines with text, in a file or folder. Code: see fs.outline.",
        ),
        {
            let mut d = builtin(
                "fs.outline",
                Read,
                true,
                vec![
                    req("path", Path),
                    opt("name", Text),
                    opt("pattern", Text),
                    opt("depth", Number),
                    opt("offset", Number),
                ],
                "Functions and types of code files; or where name is defined.",
            );
            d.shown_when = ShownWhen::Folded;
            d
        },
        builtin(
            "fs.tree",
            Read,
            false,
            vec![
                req("path", Path),
                opt("depth", Number),
                opt("all", Boolean),
                opt("offset", Number),
            ],
            "Show a folder as a tree.",
        ),
        builtin(
            "fs.mkdir",
            Change,
            false,
            vec![req("path", Path)],
            "Create a folder.",
        ),
        builtin(
            "fs.write",
            Change,
            false,
            vec![
                req("path", Path),
                req("content", Text),
                opt("overwrite", Boolean),
                opt("append", Boolean),
            ],
            "Create a text file; overwrite or append to replace or extend one.",
        ),
        builtin(
            "fs.edit",
            Change,
            false,
            vec![
                opt("path", Path),
                opt("edits", Edits),
                opt("files", FileEdits),
            ],
            "Replace old text (copied exactly, found once) with new; files edits several files.",
        ),
        builtin(
            "fs.replace",
            Change,
            false,
            vec![
                req("path", Path),
                req("old", Text),
                req("new", Text),
                opt("regex", Boolean),
                opt("ignore_case", Boolean),
                opt("pattern", Text),
                opt("depth", Number),
            ],
            "Replace every occurrence of old, in a file or below a folder.",
        ),
        builtin(
            "fs.copy",
            Change,
            false,
            vec![req("from", Path), req("to", Path)],
            "Copy a file. Fails if to exists.",
        ),
        builtin(
            "fs.move",
            Change,
            false,
            vec![req("from", Path), req("to", Path)],
            "Move or rename. Fails if to exists.",
        ),
        builtin(
            "fs.delete",
            Change,
            false,
            vec![req("path", Path)],
            "Move to Galamay's trash; the user can restore it.",
        ),
        builtin(
            "fs.count",
            Read,
            false,
            vec![
                req("path", Path),
                opt("pattern", Text),
                opt("depth", Number),
                opt("all", Boolean),
            ],
            "Count files, size, lines and words without showing content.",
        ),
        builtin(
            "fs.hash",
            Read,
            false,
            vec![req("path", Path), opt("algorithm", Text)],
            "sha256 (default) or sha512 of a file.",
        ),
        builtin(
            "fs.attach",
            Read,
            true,
            vec![req("path", Path)],
            "Attach a file to your next message.",
        ),
        builtin(
            "fs.diff",
            Read,
            true,
            vec![
                req("path", Path),
                opt("other", Path),
                opt("before", Text),
                opt("offset", Number),
            ],
            "Unified diff of two files, or of a file now and before Galamay changed it.",
        ),
        builtin(
            "fs.restore",
            Change,
            false,
            vec![req("path", Path), opt("before", Text)],
            "Put a file back as it was before Galamay changed it.",
        ),
        builtin(
            "git.status",
            Read,
            false,
            vec![req("path", Path)],
            "Branch and changes. Own copy: git.worktree_add.",
        ),
        builtin(
            "git.diff",
            Read,
            true,
            vec![
                req("path", Path),
                opt("staged", Boolean),
                opt("commit", Text),
                opt("offset", Number),
            ],
            "Changes below path: unstaged, staged, or since a commit.",
        ),
        builtin(
            "git.log",
            Read,
            true,
            vec![
                req("path", Path),
                opt("count", Number),
                opt("offset", Number),
            ],
            "Latest commits that touch path.",
        ),
        {
            let mut d = builtin(
                "git.commit",
                Change,
                false,
                vec![req("paths", Paths), req("message", Text)],
                "Commit exactly these files. The user approves every time; it cannot be undone.",
            );
            d.undoable = false;
            d
        },
        {
            let mut d = builtin(
                "git.worktree_add",
                Change,
                false,
                vec![req("path", Path), req("name", Text)],
                "A new branch with its own copy of the files. The user approves every time.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::Folded;
            d
        },
        {
            let mut d = builtin(
                "git.worktree_remove",
                Change,
                false,
                vec![req("path", Path), req("name", Text)],
                "Remove such a copy when it is clean; its branch stays.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::Folded;
            d
        },
        {
            let mut d = builtin(
                "todo.write",
                Control,
                false,
                vec![req("items", Todos)],
                "Task list the user sees (todo, doing, done). Keep one for 3+ steps; mark done after an ok.",
            );
            d.undoable = false;
            d
        },
        {
            let mut d = builtin("todo.read", Control, false, Vec::new(), "Your task list.");
            d.undoable = false;
            d
        },
        builtin(
            "fs.zip",
            Change,
            false,
            vec![req("paths", Paths), req("to", Path)],
            "Make a new zip archive from paths.",
        ),
        builtin(
            "fs.unzip",
            Change,
            false,
            vec![req("path", Path), req("to", Path)],
            "Extract a zip archive into a new folder.",
        ),
        builtin(
            "notes.read",
            Read,
            true,
            vec![req("path", Path)],
            "Notes kept for the granted folder that holds path.",
        ),
        builtin(
            "notes.write",
            Change,
            false,
            vec![
                req("path", Path),
                req("content", Text),
                opt("append", Boolean),
            ],
            "Replace those notes, or append. The user approves every time.",
        ),
        builtin(
            "fs.patch",
            Change,
            false,
            vec![opt("root", Path), req("patch", Text)],
            "Apply a unified diff to files.",
        ),
        builtin(
            "notebook.read",
            Read,
            true,
            vec![
                req("path", Path),
                opt("offset", Number),
                opt("cell", Number),
            ],
            "Read a notebook as cells.",
        ),
        builtin(
            "notebook.edit",
            Change,
            false,
            vec![req("path", Path), req("edits", Array)],
            "Edit notebook cells.",
        ),
        builtin(
            "fs.watch",
            Read,
            false,
            vec![req("path", Path), opt("recursive", Boolean)],
            "Watch a path; fs.watch.read and fs.watch.stop use its id.",
        ),
        {
            let mut d = builtin(
                "fs.watch.read",
                Read,
                false,
                vec![req("id", Text)],
                "Changes since the last read.",
            );
            d.shown_when = ShownWhen::Folded;
            d
        },
        {
            let mut d = builtin(
                "fs.watch.stop",
                Control,
                false,
                vec![req("id", Text)],
                "Stop a watch.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::Folded;
            d
        },
        command_tool(
            "proc.run",
            Run,
            true,
            vec![
                req("program", Text),
                opt("args", Strings),
                req("cwd", Path),
                opt("background", Boolean),
                opt("wait_secs", Number),
                opt("until", Text),
                opt("at_limit", Text),
                opt("limit_secs", Number),
                opt("input", Boolean),
            ],
            "Run one program in a folder marked commands, no shell; proc.write types into it. See help.",
        ),
        command_tool(
            "proc.shell",
            Run,
            true,
            vec![
                req("command", Text),
                opt("cwd", Path),
                opt("terminal", Text),
                opt("shell", Text),
                opt("fresh", Boolean),
                opt("wait_secs", Number),
                opt("at_limit", Text),
            ],
            "Run a shell line; folder and environment stay. See help.",
        ),
        {
            let mut d = command_tool(
                "proc.write",
                Run,
                true,
                vec![
                    req("id", Text),
                    opt("text", Text),
                    opt("enter", Boolean),
                    opt("end", Boolean),
                    opt("wait_secs", Number),
                    opt("until", Text),
                ],
                "Type into a process started with input true. See help.",
            );
            d.shown_when = ShownWhen::Folded;
            d
        },
        command_tool(
            "proc.restart",
            Run,
            true,
            vec![req("id", Text)],
            "Restart a background process. See help.",
        ),
        command_tool(
            "proc.read",
            Read,
            true,
            vec![
                req("id", Text),
                opt("tail", Number),
                opt("line", Number),
                opt("lines", Number),
                opt("search", Text),
                opt("ignore_case", Boolean),
                opt("wait_secs", Number),
                opt("until", Text),
            ],
            "Output of your process: new lines, tail, range or search.",
        ),
        command_tool(
            "proc.stop",
            Control,
            false,
            vec![req("id", Text)],
            "Stop one of your processes.",
        ),
        command_tool(
            "proc.list",
            Read,
            false,
            vec![],
            "Your processes and their state.",
        ),
        command_tool(
            "proc.ports",
            Control,
            false,
            vec![opt("stop", Number)],
            "The ports your processes use, or stop one.",
        ),
        {
            let mut d = builtin(
                "tools.list",
                Read,
                false,
                vec![req("server", Text), opt("offset", Number)],
                "The tools of one connected server, a page at a time.",
            );
            d.shown_when = ShownWhen::ServersOn;
            d
        },
        {
            let mut d = builtin(
                "plan.enter",
                Control,
                false,
                Vec::new(),
                "Turn on plan mode for this chat. See help.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::Folded;
            d
        },
        {
            let mut d = builtin(
                "plan.submit",
                Control,
                false,
                vec![req("text", Text)],
                "Send your plan for approval; plan.enter() starts plan mode.",
            );
            d.undoable = false;
            d
        },
        {
            let mut d = builtin(
                "project.instructions",
                Read,
                true,
                vec![opt("path", Path)],
                "The user's instruction files.",
            );
            d.undoable = false;
            d
        },
        {
            let mut d = builtin(
                "skills.list",
                Read,
                false,
                vec![],
                "The skills the user installed.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::Folded;
            d
        },
        {
            let mut d = builtin(
                "skills.read",
                Read,
                true,
                vec![req("name", Text)],
                "One skill's instructions; skills.list() names them.",
            );
            d.undoable = false;
            d
        },
        {
            let mut d = builtin(
                "web.fetch",
                Read,
                true,
                vec![req("url", Text), opt("offset", Number)],
                "Fetch a web page. See help.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::WebOn;
            d
        },
        {
            let mut d = builtin(
                "web.search",
                Read,
                true,
                vec![req("query", Text), opt("count", Number), opt("site", Text)],
                "Search the web. See help.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::WebOn;
            d
        },
        {
            let mut d = builtin(
                "http.request",
                Run,
                true,
                vec![
                    req("method", Text),
                    req("url", Text),
                    opt("headers", Object),
                    opt("body", Text),
                ],
                "Send an HTTP request. See help.",
            );
            d.undoable = false;
            d.shown_when = ShownWhen::WebOn;
            d
        },
        chat_tool(
            "chat.list",
            Read,
            true,
            Vec::new(),
            "The other chats that take work, by name.",
        ),
        chat_tool(
            "chat.ask",
            Change,
            false,
            vec![req("to", Text), req("text", Text)],
            "Ask the AI in another chat to do part of the work.",
        ),
        chat_tool(
            "chat.answer",
            Read,
            true,
            vec![req("id", Text), opt("wait_secs", Number)],
            "Its answer. Wait for it before you finish your reply.",
        ),
    ]
    .into_iter()
    .chain(crate::extras::tools())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_every_read_is_a_read() {
        let names: Vec<&str> = builtin_tools().iter().map(ToolDef::name).collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len());
        for read in ["fs.list", "fs.stat", "fs.read", "fs.find", "fs.search"] {
            assert!(reads_only(read), "{read}");
        }
        for change in [
            "fs.mkdir",
            "fs.write",
            "fs.edit",
            "fs.copy",
            "fs.move",
            "fs.delete",
            "fs.nope",
        ] {
            assert!(!reads_only(change), "{change}");
        }
    }

    #[test]
    fn only_content_tools_taint() {
        let tainting: Vec<&str> = builtin_tools()
            .iter()
            .filter(|d| d.taints && !matches!(d.shown_when, ShownWhen::Extra(_)))
            .map(ToolDef::name)
            .collect();
        assert_eq!(
            tainting,
            [
                "fs.read",
                "fs.search",
                "fs.outline",
                "fs.attach",
                "fs.diff",
                "git.diff",
                "git.log",
                "notes.read",
                "notebook.read",
                "proc.run",
                "proc.shell",
                "proc.write",
                "proc.restart",
                "proc.read",
                "project.instructions",
                "skills.read",
                "web.fetch",
                "web.search",
                "http.request",
                "chat.list",
                "chat.answer"
            ]
        );
    }

    #[test]
    fn file_tools_are_always_shown_and_undoable_command_tools_never_undoable() {
        let commands: Vec<&str> = builtin_tools()
            .iter()
            .filter(|d| d.shown_when == ShownWhen::CommandsOn)
            .map(ToolDef::name)
            .collect();
        assert_eq!(
            commands,
            [
                "proc.run",
                "proc.shell",
                "proc.restart",
                "proc.read",
                "proc.stop",
                "proc.list",
                "proc.ports"
            ]
        );
        let web: Vec<&str> = builtin_tools()
            .iter()
            .filter(|d| d.shown_when == ShownWhen::WebOn)
            .map(ToolDef::name)
            .collect();
        assert_eq!(web, ["web.fetch", "web.search", "http.request"]);
        // The web tools are listed only while web access is on.
        let folded = builtin_tools()
            .iter()
            .filter(|d| d.shown_when == ShownWhen::Folded)
            .count();
        let extras = builtin_tools()
            .iter()
            .filter(|d| matches!(d.shown_when, ShownWhen::Extra(_)))
            .count();
        // The chat tools are listed by the engine only, chat by chat.
        let chats = chat_tools().len();
        assert_eq!(chats, 3);
        let plain = builtin_tools().len() - commands.len() - web.len() - folded - extras - chats;
        assert_eq!(shown_tools(false).len(), plain - 1);
        assert_eq!(shown_tools_for(false, true).len(), plain);
        assert_eq!(shown_tools(true).len(), plain + commands.len() - 1);
        assert_eq!(shown_tools_for(true, true).len(), plain + commands.len());
        let on = crate::extras::ExtraTools {
            sys_info: true,
            sqlite: true,
            clipboard: true,
            screen: true,
        };
        let off = crate::extras::ExtraTools::default();
        assert_eq!(
            shown_tools_with(false, false, true, &off).len(),
            plain - 1 + web.len()
        );
        // The extra tools are listed only while their switch is on.
        assert_eq!(
            shown_tools_with(false, false, false, &on).len(),
            plain - 1 + extras
        );
        assert_eq!(
            shown_tools_with(true, true, true, &on).len(),
            builtin_tools().len() - folded - chats
        );
        for d in builtin_tools() {
            assert_eq!(d.source, ToolSource::Builtin);
            let never = [
                "git.commit",
                "git.worktree_add",
                "git.worktree_remove",
                "todo.write",
                "todo.read",
                "project.instructions",
                "skills.list",
                "skills.read",
                "web.fetch",
                "web.search",
                "http.request",
                "plan.enter",
                "plan.submit",
                "fs.watch.stop",
            ]
            .contains(&d.name())
                || matches!(d.shown_when, ShownWhen::Extra(_) | ShownWhen::Chats);
            assert_eq!(
                d.undoable,
                d.shown_when != ShownWhen::CommandsOn && d.name() != "proc.write" && !never,
                "{}",
                d.name()
            );
        }
    }
}

//! The tools another program is offered: a fixed list of Galamay's own, with
//! their schemas and descriptions taken from the tool registry, and the
//! user's commands. A dot of a name is written `_`, since many programs
//! refuse dots.

use galamay_protocol::help::TOOL_HELP;
use galamay_protocol::text::{ParamKind, ParamSpec};
use galamay_protocol::tools::{ShownWhen, ToolDef, tool_def};
use serde_json::{Map, Value, json};

use crate::mycommands::SavedCommand;

/// The tool that waits again for a call that has no answer yet.
pub(super) const WAIT_TOOL: &str = "galamay_wait";

/// The built-in tools a program may call. Anything not listed here does not
/// exist for it: tools of connected servers (no loops), everything that needs
/// a chat page, the clipboard and the screen, the AI's task list and plan
/// mode. A new tool is offered only when it is added here.
const OFFERED: [&str; 46] = [
    "fs.list",
    "fs.stat",
    "fs.read",
    "fs.find",
    "fs.search",
    "fs.outline",
    "fs.tree",
    "fs.mkdir",
    "fs.write",
    "fs.edit",
    "fs.replace",
    "fs.copy",
    "fs.move",
    "fs.delete",
    "fs.count",
    "fs.hash",
    "fs.diff",
    "fs.restore",
    "fs.zip",
    "fs.unzip",
    "fs.patch",
    "fs.watch",
    "fs.watch.read",
    "fs.watch.stop",
    "git.status",
    "git.diff",
    "git.log",
    "git.commit",
    "git.worktree_add",
    "git.worktree_remove",
    "notes.read",
    "notes.write",
    "notebook.read",
    "notebook.edit",
    "project.instructions",
    "proc.run",
    "proc.shell",
    "proc.write",
    "proc.restart",
    "proc.read",
    "proc.stop",
    "proc.list",
    "proc.ports",
    "web.fetch",
    "web.search",
    "http.request",
];

/// What decides which of them are listed.
pub(crate) struct Switches {
    /// Commands are on for some granted folder.
    pub(crate) commands_on: bool,
    /// The user has web access on.
    pub(crate) web_on: bool,
    /// The user's own commands.
    pub(crate) mine: Vec<SavedCommand>,
}

fn offered() -> impl Iterator<Item = &'static ToolDef> {
    OFFERED.iter().filter_map(|n| tool_def(n))
}

fn wire_name(tool: &str) -> String {
    tool.replace('.', "_")
}

/// The name Galamay knows a program's tool by; `None` for a tool that does
/// not exist for programs. A tool that is switched off now (a command tool
/// with commands off, a web tool with the web off) is still one: its call is
/// refused as a chat's is, with the reason.
pub(super) fn tool_of(name: &str, switches: &Switches) -> Option<String> {
    if let Some(d) = offered().find(|d| wire_name(d.name()) == name) {
        return Some(d.name().to_owned());
    }
    let mine = name.strip_prefix("my_")?;
    switches
        .mine
        .iter()
        .any(|c| c.name == mine)
        .then(|| format!("my.{mine}"))
}

fn kind_schema(kind: ParamKind) -> Value {
    let string = json!({"type": "string"});
    let edit = json!({
        "type": "object",
        "properties": {"old": {"type": "string"}, "new": {"type": "string"}},
        "required": ["old", "new"]
    });
    match kind {
        ParamKind::Path | ParamKind::String => string,
        ParamKind::Number => json!({"type": "number"}),
        ParamKind::Boolean => json!({"type": "boolean"}),
        ParamKind::Edits => json!({"type": "array", "items": edit}),
        ParamKind::Strings | ParamKind::Paths => json!({"type": "array", "items": string}),
        ParamKind::FileEdits => json!({"type": "array", "items": {
            "type": "object",
            "properties": {"path": string, "edits": {"type": "array", "items": edit}},
            "required": ["path", "edits"]
        }}),
        ParamKind::Todos | ParamKind::Array => json!({"type": "array"}),
        ParamKind::Object => json!({"type": "object"}),
        ParamKind::Any => json!({}),
    }
}

fn schema(params: &[ParamSpec]) -> Value {
    let properties: Map<String, Value> = params
        .iter()
        .map(|p| (p.name.clone(), kind_schema(p.kind)))
        .collect();
    let required: Vec<&str> = params
        .iter()
        .filter(|p| !p.optional)
        .map(|p| p.name.as_str())
        .collect();
    let mut s = json!({"type": "object", "properties": properties});
    if !required.is_empty() {
        s["required"] = json!(required);
    }
    s
}

/// The long page of a tool when it has one, else its one line.
fn description(d: &ToolDef) -> &str {
    TOOL_HELP
        .iter()
        .find(|(name, _)| *name == d.name())
        .map_or(d.spec.description.as_str(), |(_, page)| page)
}

fn entry(name: &str, description: &str, schema: Value) -> Value {
    json!({"name": name, "description": description, "inputSchema": schema})
}

/// What `tools/list` answers with.
pub(super) fn list(switches: &Switches) -> Vec<Value> {
    let mut out: Vec<Value> = offered()
        .filter(|d| match d.shown_when {
            ShownWhen::CommandsOn => switches.commands_on,
            ShownWhen::WebOn => switches.web_on,
            // `proc.write` is a command tool that a chat hears of from
            // `proc.run`'s page.
            _ => switches.commands_on || !d.name().starts_with("proc."),
        })
        .map(|d| entry(&wire_name(d.name()), description(d), schema(&d.spec.params)))
        .collect();
    if switches.commands_on {
        for c in &switches.mine {
            let mut params: Vec<ParamSpec> = c
                .values()
                .iter()
                .map(|v| ParamSpec::required(v, ParamKind::String))
                .collect();
            params.push(ParamSpec::optional("background", ParamKind::Boolean));
            params.push(ParamSpec::optional("wait_secs", ParamKind::Number));
            params.push(ParamSpec::optional("until", ParamKind::String));
            out.push(entry(
                &format!("my_{}", c.name),
                &format!(
                    "A command the user made for this work; it runs as proc_run does and is approved like it. {}",
                    c.description.trim()
                ),
                schema(&params),
            ));
        }
    }
    out.push(entry(
        WAIT_TOOL,
        "Waits again for a call that was not finished, for up to 45 seconds. id is the one the answer of that call named. Nothing runs again.",
        schema(&[ParamSpec::required("id", ParamKind::String)]),
    ));
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use galamay_protocol::tools::builtin_tools;

    /// Every built-in tool is offered to programs or left out on purpose: a
    /// new tool makes this fail until it is put in one of the two lists.
    const LEFT_OUT: [&str; 7] = [
        "galamay.help",
        "fs.attach",
        "tools.list",
        "todo.write",
        "todo.read",
        "plan.enter",
        "plan.submit",
    ];

    #[test]
    fn every_tool_is_offered_or_left_out_on_purpose() {
        for d in builtin_tools() {
            let name = d.name();
            let extra = matches!(d.shown_when, ShownWhen::Extra(_));
            let skill = name.starts_with("skills.");
            // A program has no chat page to ask from or be asked in.
            let chats = d.shown_when == ShownWhen::Chats;
            let offered = OFFERED.contains(&name);
            assert!(
                offered != (LEFT_OUT.contains(&name) || extra || skill || chats),
                "{name}"
            );
        }
        for name in OFFERED {
            assert!(tool_def(name).is_some(), "{name}");
        }
    }

    #[test]
    fn names_have_no_dots_and_map_back() {
        let switches = Switches {
            commands_on: true,
            web_on: true,
            mine: vec![SavedCommand {
                name: "run-test".into(),
                description: "Runs one test".into(),
                program: "cargo".into(),
                args: vec!["test".into(), "{name}".into()],
                cwd: "C:/work".into(),
            }],
        };
        let tools = list(&switches);
        for t in &tools {
            let name = t["name"].as_str().unwrap();
            assert!(
                name.len() <= 64
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                "{name}"
            );
            assert!(!t["description"].as_str().unwrap().is_empty());
            if name != WAIT_TOOL {
                assert!(tool_of(name, &switches).is_some(), "{name}");
            }
        }
        assert_eq!(
            tool_of("fs_watch_read", &switches).as_deref(),
            Some("fs.watch.read")
        );
        assert_eq!(
            tool_of("my_run-test", &switches).as_deref(),
            Some("my.run-test")
        );
        for gone in [
            "fs.read",
            "fs_attach",
            "todo_write",
            "plan_enter",
            "plan_submit",
            "tools_list",
            "clipboard_read",
            "screen_capture",
            "mcp_server_tool",
            "mcp.server.tool",
            "galamay_help",
            "my_other",
        ] {
            assert_eq!(tool_of(gone, &switches), None, "{gone}");
        }
    }

    #[test]
    fn switched_off_tools_are_not_listed() {
        let none = Switches {
            commands_on: false,
            web_on: false,
            mine: Vec::new(),
        };
        let names: Vec<String> = list(&none)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        assert!(names.iter().any(|n| n == "fs_read"));
        assert!(
            names
                .iter()
                .all(|n| !n.starts_with("proc_") && !n.starts_with("web_") && n != "http_request")
        );
        let read = &list(&none)[2];
        assert_eq!(read["name"], "fs_read");
        assert_eq!(read["inputSchema"]["properties"]["path"]["type"], "string");
        assert_eq!(read["inputSchema"].get("required"), None);
    }

    #[test]
    fn a_parameter_of_any_kind_is_not_narrowed() {
        assert_eq!(kind_schema(ParamKind::Any), json!({}));
    }
}

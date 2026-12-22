//! The access level of a chat and the class of every tool (section 7,
//! "Access level per chat").
//!
//! A chat has a ceiling the user sets in the desktop app: `read_only`,
//! `read_write` or `full`. Every tool has a class, the lowest level at which
//! it may run, and a call whose class is above the ceiling is refused with
//! a message for the AI. The table of classes is the one place that says
//! which tool is which; a test fails when a tool of the registry has no
//! entry here, so a new tool cannot be added without a decision.

use serde::{Deserialize, Serialize};

use crate::tools::SERVER_TOOL_PREFIX;

/// How much a chat may do. Ordered: a level allows every class up to its
/// own.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AccessLevel {
    /// Only tools that change nothing: reads, lists, searches, git status,
    /// diff and log, and checks. Anything else is refused.
    ReadOnly,
    /// Also file changes inside the granted folders; no commands, no
    /// processes started, no tools of connected servers.
    ReadWrite,
    /// Everything the granted folders, the approval mode and the user's
    /// settings allow. The default.
    #[default]
    Full,
}

impl AccessLevel {
    /// Every level, strictest first.
    pub const ALL: [AccessLevel; 3] = [
        AccessLevel::ReadOnly,
        AccessLevel::ReadWrite,
        AccessLevel::Full,
    ];

    /// The level as it appears on the wire and in files.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::ReadWrite => "read_write",
            Self::Full => "full",
        }
    }

    /// The level's name for people.
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read only",
            Self::ReadWrite => "Read and write",
            Self::Full => "Full",
        }
    }

    /// The stricter of two levels: how a chat's ceiling and a mode that
    /// limits it combine.
    pub fn stricter(self, other: AccessLevel) -> AccessLevel {
        self.min(other)
    }
}

/// The class of every built-in tool: the lowest level at which it may run.
///
/// - `ReadOnly`: changes nothing on the computer. `todo.write` only
///   replaces the AI's own task list, which Galamay keeps; `plan.enter` and
///   `plan.submit` only ask for plan mode and show a plan; `proc.read` and
///   `proc.list` read what a process already wrote; `proc.ports` only lists
///   ports (with `stop` the call needs what `proc.stop` needs, see
///   [`required_level_for`]); `galamay.help` shows text.
/// - `ReadWrite`: changes files inside the granted folders (`git.commit`,
///   the two git worktree tools and `notes.write` too), or stops a process Galamay started, which can
///   start nothing.
/// - `Full`: runs a program (`proc.run`, `proc.shell`, and `proc.restart`,
///   which starts the same program again), types into one (`proc.write`), or
///   can run code through a connected server.
///
/// A tool of a connected server (`mcp.<server>.<tool>`) is `Full` whatever
/// the server says about it, and so is a name that is no tool.
pub const TOOL_CLASSES: &[(&str, AccessLevel)] = &[
    ("fs.list", AccessLevel::ReadOnly),
    ("fs.stat", AccessLevel::ReadOnly),
    ("fs.read", AccessLevel::ReadOnly),
    ("fs.find", AccessLevel::ReadOnly),
    ("fs.search", AccessLevel::ReadOnly),
    ("fs.outline", AccessLevel::ReadOnly),
    ("fs.tree", AccessLevel::ReadOnly),
    ("fs.mkdir", AccessLevel::ReadWrite),
    ("fs.write", AccessLevel::ReadWrite),
    ("fs.edit", AccessLevel::ReadWrite),
    ("fs.replace", AccessLevel::ReadWrite),
    ("fs.copy", AccessLevel::ReadWrite),
    ("fs.move", AccessLevel::ReadWrite),
    ("fs.delete", AccessLevel::ReadWrite),
    ("fs.count", AccessLevel::ReadOnly),
    ("fs.hash", AccessLevel::ReadOnly),
    ("fs.diff", AccessLevel::ReadOnly),
    ("fs.restore", AccessLevel::ReadWrite),
    ("git.status", AccessLevel::ReadOnly),
    ("git.diff", AccessLevel::ReadOnly),
    ("git.log", AccessLevel::ReadOnly),
    ("git.commit", AccessLevel::ReadWrite),
    ("git.worktree_add", AccessLevel::ReadWrite),
    ("git.worktree_remove", AccessLevel::ReadWrite),
    ("todo.write", AccessLevel::ReadOnly),
    ("todo.read", AccessLevel::ReadOnly),
    ("fs.zip", AccessLevel::ReadWrite),
    ("fs.unzip", AccessLevel::ReadWrite),
    ("notes.read", AccessLevel::ReadOnly),
    ("notes.write", AccessLevel::ReadWrite),
    ("proc.run", AccessLevel::Full),
    ("proc.read", AccessLevel::ReadOnly),
    ("proc.stop", AccessLevel::ReadWrite),
    ("proc.list", AccessLevel::ReadOnly),
    ("proc.restart", AccessLevel::Full),
    ("proc.ports", AccessLevel::ReadOnly),
    ("proc.write", AccessLevel::Full),
    ("proc.shell", AccessLevel::Full),
    ("galamay.help", AccessLevel::ReadOnly),
    ("tools.list", AccessLevel::ReadOnly),
    ("plan.enter", AccessLevel::ReadOnly),
    ("plan.submit", AccessLevel::ReadOnly),
    ("fs.attach", AccessLevel::ReadOnly),
    ("project.instructions", AccessLevel::ReadOnly),
    ("skills.list", AccessLevel::ReadOnly),
    ("skills.read", AccessLevel::ReadOnly),
    ("web.fetch", AccessLevel::ReadOnly),
    ("web.search", AccessLevel::ReadOnly),
    ("http.request", AccessLevel::Full),
    ("fs.patch", AccessLevel::ReadWrite),
    ("notebook.read", AccessLevel::ReadOnly),
    ("notebook.edit", AccessLevel::ReadWrite),
    ("fs.watch", AccessLevel::ReadOnly),
    ("fs.watch.read", AccessLevel::ReadOnly),
    ("fs.watch.stop", AccessLevel::ReadOnly),
    ("sys.info", AccessLevel::ReadOnly),
    ("sqlite.query", AccessLevel::ReadOnly),
    ("sqlite.schema", AccessLevel::ReadOnly),
    ("clipboard.read", AccessLevel::Full),
    ("clipboard.write", AccessLevel::Full),
    ("screen.capture", AccessLevel::Full),
    // Section 13: a chat needs no more than to read to ask another one. The
    // question itself is approved by the user, and the helper gets no more
    // than the asking chat.
    ("chat.list", AccessLevel::ReadOnly),
    ("chat.ask", AccessLevel::ReadOnly),
    ("chat.answer", AccessLevel::ReadOnly),
];

/// A group of tools the user can switch off in one chat (section 7, "Tools
/// per chat"). The tools for files in granted folders, the task list, help
/// and plans belong to no group: the access level limits those.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolGroup {
    /// `proc.*`.
    Commands,
    /// `git.*`.
    Git,
    /// `web.fetch`, `web.search` and `http.request`.
    Web,
    /// The tools of connected servers, and `tools.list`.
    Servers,
    /// `sys.info`, the clipboard and the screen.
    Computer,
    /// `sqlite.*`.
    Databases,
}

impl ToolGroup {
    /// Every group, in the order the app lists them.
    pub const ALL: [ToolGroup; 6] = [
        ToolGroup::Commands,
        ToolGroup::Git,
        ToolGroup::Web,
        ToolGroup::Servers,
        ToolGroup::Computer,
        ToolGroup::Databases,
    ];

    /// The group's name in a sentence for the AI.
    pub fn words(self) -> &'static str {
        match self {
            Self::Commands => "commands",
            Self::Git => "Git",
            Self::Web => "the web",
            Self::Servers => "connected servers",
            Self::Computer => "this computer (system information, clipboard, screen)",
            Self::Databases => "databases",
        }
    }

    /// The group `tool` belongs to, if any.
    pub fn of(tool: &str) -> Option<ToolGroup> {
        if tool.starts_with(SERVER_TOOL_PREFIX) {
            return Some(Self::Servers);
        }
        match tool.split('.').next().unwrap_or_default() {
            "proc" => Some(Self::Commands),
            "git" => Some(Self::Git),
            "web" | "http" => Some(Self::Web),
            "tools" => Some(Self::Servers),
            "sys" | "clipboard" | "screen" => Some(Self::Computer),
            "sqlite" => Some(Self::Databases),
            _ => None,
        }
    }
}

/// The groups switched off in a chat.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroupsOff(u8);

impl GroupsOff {
    /// Switches `group` on or off.
    pub fn set(&mut self, group: ToolGroup, on: bool) {
        let bit = 1 << group as u8;
        if on {
            self.0 &= !bit;
        } else {
            self.0 |= bit;
        }
    }

    /// Whether `group` is off.
    pub fn has(self, group: ToolGroup) -> bool {
        self.0 & (1 << group as u8) != 0
    }

    /// Whether every group is on.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The groups that are off, in the app's order.
    pub fn list(self) -> Vec<ToolGroup> {
        ToolGroup::ALL
            .into_iter()
            .filter(|g| self.has(*g))
            .collect()
    }

    /// Whether `tool` is in a group that is off.
    pub fn covers(self, tool: &str) -> bool {
        ToolGroup::of(tool).is_some_and(|g| self.has(g))
    }
}

/// What the AI is told when a call is refused because its group of tools is
/// off in the chat.
pub fn group_refusal(tool: &str, group: ToolGroup) -> String {
    format!(
        "Not run: the user switched off the tools for {} in this chat, and `{tool}` is one of them. \
         Only the user can switch them on again, in the Galamay app. Tell them what you need and why, or do it another way.",
        group.words()
    )
}

/// The lowest level at which `tool` may run. A tool of a connected server
/// and any name this table does not know need `Full`.
pub fn required_level(tool: &str) -> AccessLevel {
    if tool.starts_with(SERVER_TOOL_PREFIX) {
        return AccessLevel::Full;
    }
    TOOL_CLASSES
        .iter()
        .find(|(name, _)| *name == tool)
        .map_or(AccessLevel::Full, |(_, level)| *level)
}

/// The lowest level at which this call may run. It is the class of the
/// tool, except that `proc.ports` with a `stop` argument stops a process and
/// then needs what `proc.stop` needs; listing the ports only reads. Any
/// `stop` that is present and not null counts, so a malformed one is never
/// cheaper than a real one.
pub fn required_level_for(tool: &str, args: &serde_json::Value) -> AccessLevel {
    let base = required_level(tool);
    if tool == "proc.ports" && args.get("stop").is_some_and(|v| !v.is_null()) {
        return base.max(required_level("proc.stop"));
    }
    base
}

/// Whether the call of `tool` with `args` may run in a chat whose ceiling is
/// `ceiling`.
pub fn allows(ceiling: AccessLevel, tool: &str, args: &serde_json::Value) -> bool {
    required_level_for(tool, args) <= ceiling
}

/// Whether `tool` is a read: changes nothing, so it runs in plan mode and in
/// a read only chat.
pub fn is_read_class(tool: &str, args: &serde_json::Value) -> bool {
    required_level_for(tool, args) == AccessLevel::ReadOnly
}

/// What the AI is told when a call is refused because of the chat's access
/// level or plan mode. Plain words; names only what the AI can act on.
/// `plan` is whether plan mode is on in the chat.
pub fn refusal(tool: &str, ceiling: AccessLevel, plan: bool) -> String {
    if plan {
        return format!(
            "Not run: plan mode is on in this chat, so only tools that read run, and `{tool}` is not one of them. \
             Look at what you need with reads, then call plan.submit with your plan and wait for the user's decision. \
             Only the user can end plan mode."
        );
    }
    let may = match ceiling {
        AccessLevel::ReadOnly => "read only: only tools that read can run",
        AccessLevel::ReadWrite => {
            "read and write: tools can read and change files in the granted folders, but not run commands, \
             start processes or call tools of connected servers"
        }
        AccessLevel::Full => "full",
    };
    format!(
        "Not run: the user set this chat to {may}, and `{tool}` needs more than that. \
         Only the user can change it, in the Galamay app. Tell them what you need and why, or do what is allowed."
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::tools::builtin_tools;

    #[test]
    fn every_tool_has_exactly_one_class_and_every_class_names_a_tool() {
        for def in builtin_tools() {
            let n = TOOL_CLASSES
                .iter()
                .filter(|(name, _)| *name == def.name())
                .count();
            assert_eq!(
                n,
                1,
                "tool `{}` needs exactly one entry in TOOL_CLASSES (src/access.rs): say at which access level it may run",
                def.name()
            );
        }
        for (name, _) in TOOL_CLASSES {
            assert!(
                builtin_tools().iter().any(|d| d.name() == *name),
                "TOOL_CLASSES names `{name}`, which is no tool"
            );
        }
    }

    #[test]
    fn a_tool_that_reads_is_read_class_and_one_that_changes_or_runs_is_not() {
        use crate::tools::ToolKind;
        for def in builtin_tools() {
            let level = required_level(def.name());
            match def.kind {
                // A read may be class ReadOnly; nothing that is not a read
                // or a control may be.
                // The tools that always ask (the clipboard and the screen)
                // reach what is on the user's own screen, so they need Full
                // even when they only read.
                ToolKind::Read if crate::extras::asks_always(def.name()) => {
                    assert_eq!(level, AccessLevel::Full, "{}", def.name())
                }
                ToolKind::Read => assert_eq!(level, AccessLevel::ReadOnly, "{}", def.name()),
                // A question to another chat changes nothing here: the
                // user approves it, and the helper gets no more than the
                // asking chat (section 13).
                ToolKind::Change if def.name() == "chat.ask" => {
                    assert_eq!(level, AccessLevel::ReadOnly)
                }
                ToolKind::Change => assert!(level >= AccessLevel::ReadWrite, "{}", def.name()),
                ToolKind::Run => assert_eq!(level, AccessLevel::Full, "{}", def.name()),
                ToolKind::Control => {}
            }
        }
    }

    #[test]
    fn the_classes_are_the_ones_the_levels_promise() {
        let read_only: Vec<&str> = TOOL_CLASSES
            .iter()
            .filter(|(_, l)| *l == AccessLevel::ReadOnly)
            .map(|(n, _)| *n)
            .collect();
        for must in [
            "fs.list",
            "fs.read",
            "fs.search",
            "git.status",
            "git.diff",
            "git.log",
            "tools.list",
            "plan.submit",
        ] {
            assert!(read_only.contains(&must), "{must}");
        }
        for must_not in [
            "fs.write",
            "fs.delete",
            "git.commit",
            "git.worktree_add",
            "git.worktree_remove",
            "notes.write",
            "proc.run",
            "proc.stop",
            "fs.zip",
            "fs.unzip",
            "fs.restore",
        ] {
            assert!(!read_only.contains(&must_not), "{must_not}");
        }
        assert_eq!(required_level("proc.run"), AccessLevel::Full);
        assert_eq!(required_level("fs.write"), AccessLevel::ReadWrite);
        let none = serde_json::Value::Null;
        assert!(allows(AccessLevel::ReadWrite, "fs.write", &none));
        assert!(!allows(AccessLevel::ReadWrite, "proc.run", &none));
        assert!(!allows(AccessLevel::ReadOnly, "fs.write", &none));
        assert!(allows(AccessLevel::ReadOnly, "fs.read", &none));
        assert!(allows(AccessLevel::Full, "proc.run", &none));
    }

    #[test]
    fn every_tool_that_can_be_switched_off_is_in_its_group() {
        let mut seen = GroupsOff::default();
        for def in builtin_tools() {
            match ToolGroup::of(def.name()) {
                Some(g) => seen.set(g, false),
                None => {
                    let first = def.name().split('.').next().unwrap();
                    assert!(
                        [
                            "fs", "todo", "notes", "galamay", "plan", "project", "skills",
                            "notebook", "chat"
                        ]
                        .contains(&first),
                        "say in ToolGroup::of whether `{}` can be switched off",
                        def.name()
                    );
                }
            }
        }
        assert_eq!(seen.list(), ToolGroup::ALL, "a group without a tool");
        let mut off = GroupsOff::default();
        off.set(ToolGroup::Servers, false);
        assert!(off.covers("mcp.blender.run") && off.covers("tools.list"));
        assert!(!off.covers("proc.run") && !off.covers("fs.read"));
        off.set(ToolGroup::Servers, true);
        assert!(off.is_empty());
    }

    #[test]
    fn restarting_a_process_runs_a_program_so_it_needs_the_full_level() {
        let none = serde_json::Value::Null;
        assert_eq!(required_level("proc.restart"), AccessLevel::Full);
        assert_eq!(required_level("proc.restart"), required_level("proc.run"));
        assert!(!allows(
            AccessLevel::ReadWrite,
            "proc.restart",
            &serde_json::json!({"id": "p1"})
        ));
        assert!(allows(AccessLevel::Full, "proc.restart", &none));
    }

    #[test]
    fn the_help_page_reads_and_listing_ports_reads_but_stopping_one_needs_what_stopping_a_process_needs()
     {
        use serde_json::json;
        assert_eq!(required_level("galamay.help"), AccessLevel::ReadOnly);
        assert!(is_read_class("galamay.help", &json!({"topic": "format"})));
        // Listing only reads.
        for args in [json!({}), serde_json::Value::Null, json!({"stop": null})] {
            assert!(allows(AccessLevel::ReadOnly, "proc.ports", &args), "{args}");
            assert!(is_read_class("proc.ports", &args), "{args}");
        }
        // Stopping needs at least the level of proc.stop, whatever the
        // value is: a malformed one is never cheaper than a real one.
        for args in [
            json!({"stop": 3000}),
            json!({"stop": "3000"}),
            json!({"stop": 0}),
            json!({"stop": false}),
            json!({"stop": {}}),
        ] {
            assert!(
                !allows(AccessLevel::ReadOnly, "proc.ports", &args),
                "{args}"
            );
            assert!(!is_read_class("proc.ports", &args), "{args}");
            assert!(
                allows(AccessLevel::ReadWrite, "proc.ports", &args),
                "{args}"
            );
            assert_eq!(
                required_level_for("proc.ports", &args),
                required_level("proc.stop")
            );
        }
        assert!(AccessLevel::ReadWrite >= required_level("proc.stop"));
    }

    #[test]
    fn a_server_tool_or_an_unknown_name_needs_the_full_level() {
        for tool in [
            "mcp.github.create_issue",
            "mcp.x.list_things",
            "mcp.",
            "fs.nope",
            "",
            "FS.READ",
            "fs.read ",
        ] {
            assert_eq!(required_level(tool), AccessLevel::Full, "{tool:?}");
            assert!(
                !allows(AccessLevel::ReadWrite, tool, &serde_json::Value::Null),
                "{tool:?}"
            );
        }
    }

    #[test]
    fn levels_are_ordered_and_the_stricter_wins() {
        assert!(AccessLevel::ReadOnly < AccessLevel::ReadWrite);
        assert!(AccessLevel::ReadWrite < AccessLevel::Full);
        assert_eq!(
            AccessLevel::Full.stricter(AccessLevel::ReadOnly),
            AccessLevel::ReadOnly
        );
        assert_eq!(AccessLevel::default(), AccessLevel::Full);
        for l in AccessLevel::ALL {
            let v = serde_json::to_value(l).unwrap();
            assert_eq!(v, serde_json::json!(l.as_str()));
            assert_eq!(serde_json::from_value::<AccessLevel>(v).unwrap(), l);
        }
        assert!(serde_json::from_value::<AccessLevel>(serde_json::json!("Full")).is_err());
        assert!(serde_json::from_value::<AccessLevel>(serde_json::json!("admin")).is_err());
    }

    #[test]
    fn the_refusal_names_the_tool_and_who_can_change_it() {
        let t = refusal("fs.write", AccessLevel::ReadOnly, false);
        assert!(t.contains("`fs.write`") && t.contains("read only") && t.contains("Galamay app"));
        let t = refusal("proc.run", AccessLevel::ReadWrite, false);
        assert!(t.contains("not run commands"));
        let t = refusal("fs.write", AccessLevel::Full, true);
        assert!(t.contains("plan mode") && t.contains("plan.submit"));
        assert!(!t.contains('\n'));
    }
}

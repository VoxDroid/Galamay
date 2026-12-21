//! The extra tools (section 6, "Extra tools"): system information, SQLite
//! read-only queries, the clipboard and screenshots.
//!
//! They are optional. Each has its own switch in the desktop app, all off by
//! default, and a tool is listed to the AI (and answered) only while its
//! switch is on, so the default instruction block does not grow. The switches
//! are set by the user in the desktop app only.
//!
//! The tools are declared here, in the registry's own types, and the registry
//! ([`crate::tools::builtin_tools`]) appends them after the tools that are
//! always there.

use serde::{Deserialize, Serialize};

use crate::text::{ParamKind, ParamSpec, ToolSpec};
use crate::tools::{ShownWhen, ToolDef, ToolKind, ToolSource};

/// Which switch of "Extra tools" a tool belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExtraSwitch {
    /// `sys.info`.
    SysInfo,
    /// `sqlite.query` and `sqlite.schema`.
    Sqlite,
    /// `clipboard.read` and `clipboard.write`.
    Clipboard,
    /// `screen.capture`.
    Screen,
}

impl ExtraSwitch {
    /// Every switch, in the order the app lists them.
    pub const ALL: [ExtraSwitch; 4] = [
        ExtraSwitch::SysInfo,
        ExtraSwitch::Sqlite,
        ExtraSwitch::Clipboard,
        ExtraSwitch::Screen,
    ];
}

/// The user's "Extra tools" settings: which extra tools are on. All off by
/// default. Only the desktop app changes them; no message from the extension
/// and no control tool can.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraTools {
    /// `sys.info`.
    #[serde(default)]
    pub sys_info: bool,
    /// `sqlite.query` and `sqlite.schema`.
    #[serde(default)]
    pub sqlite: bool,
    /// `clipboard.read` and `clipboard.write`.
    #[serde(default)]
    pub clipboard: bool,
    /// `screen.capture`.
    #[serde(default)]
    pub screen: bool,
}

impl ExtraTools {
    /// Whether the switch is on.
    pub fn on(&self, switch: ExtraSwitch) -> bool {
        match switch {
            ExtraSwitch::SysInfo => self.sys_info,
            ExtraSwitch::Sqlite => self.sqlite,
            ExtraSwitch::Clipboard => self.clipboard,
            ExtraSwitch::Screen => self.screen,
        }
    }

    /// Whether any switch is on.
    pub fn any(&self) -> bool {
        ExtraSwitch::ALL.iter().any(|s| self.on(*s))
    }
}

/// The names of the extra tools, in the order they are listed.
pub const EXTRA_TOOLS: &[&str] = &[
    "sys.info",
    "sqlite.query",
    "sqlite.schema",
    "clipboard.read",
    "clipboard.write",
    "screen.capture",
];

/// The switch a tool belongs to, or `None` for a tool that is not an extra.
pub fn switch_of(tool: &str) -> Option<ExtraSwitch> {
    match tool {
        "sys.info" => Some(ExtraSwitch::SysInfo),
        "sqlite.query" | "sqlite.schema" => Some(ExtraSwitch::Sqlite),
        "clipboard.read" | "clipboard.write" => Some(ExtraSwitch::Clipboard),
        "screen.capture" => Some(ExtraSwitch::Screen),
        _ => None,
    }
}

/// Whether `tool` is one of the extra tools.
pub fn is_extra_tool(tool: &str) -> bool {
    switch_of(tool).is_some()
}

/// Whether the engine runs `tool` (it needs the computer's system, which the
/// node never touches): every extra tool but the two SQLite tools, which the
/// node runs.
pub fn runs_in_engine(tool: &str) -> bool {
    is_extra_tool(tool) && switch_of(tool) != Some(ExtraSwitch::Sqlite)
}

/// Whether `tool` asks the user on every call, in every approval mode
/// including Auto and Bypass, with no list of allowed tools and no "for the
/// rest of the task".
pub fn asks_always(tool: &str) -> bool {
    matches!(
        tool,
        "clipboard.read" | "clipboard.write" | "screen.capture"
    )
}

/// Whether only the desktop app can answer the approval of `tool`: it shows
/// what only the app may see (the clipboard's content, a picture of the
/// screen), so the extension cannot allow it.
pub fn app_only(tool: &str) -> bool {
    matches!(tool, "clipboard.read" | "screen.capture")
}

/// Most characters `clipboard.write` puts on the clipboard.
pub const CLIPBOARD_MAX_CHARS: usize = 100_000;
/// Most characters `clipboard.read` hands to the AI; what is longer is cut
/// and the result says so.
pub const CLIPBOARD_READ_CHARS: usize = 6_000;
/// Most rows one `sqlite.query` page holds.
pub const SQLITE_ROWS_MAX: u64 = 500;
/// Default rows of one `sqlite.query` page.
pub const SQLITE_ROWS_DEFAULT: u64 = 50;
/// Longest SQL statement, in characters.
pub const SQLITE_SQL_MAX: usize = 20_000;
/// The longest side, in pixels, of a picture `screen.capture` sends.
pub const SCREEN_MAX_SIDE: u32 = 2_560;
/// The largest picture `screen.capture` sends, in bytes.
pub const SCREEN_MAX_BYTES: usize = 4 * 1024 * 1024;

fn extra(
    name: &str,
    kind: ToolKind,
    taints: bool,
    switch: ExtraSwitch,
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
        undoable: false,
        taints,
        shown_when: ShownWhen::Extra(switch),
    }
}

/// The extra tools' registry entries, in [`EXTRA_TOOLS`] order.
pub fn tools() -> Vec<ToolDef> {
    use ExtraSwitch::{Clipboard, Screen, Sqlite, SysInfo};
    use ParamKind::{Number, Path, String as Text};
    use ToolKind::{Change, Read};
    let req = ParamSpec::required;
    let opt = ParamSpec::optional;
    vec![
        extra(
            "sys.info",
            Read,
            false,
            SysInfo,
            vec![],
            "System, CPU, memory, disks and developer tool versions. No names or addresses.",
        ),
        extra(
            "sqlite.query",
            Read,
            true,
            Sqlite,
            vec![
                req("path", Path),
                req("sql", Text),
                opt("offset", Number),
                opt("rows", Number),
            ],
            "Run one read-only SELECT on a SQLite file in a granted folder. See help.",
        ),
        extra(
            "sqlite.schema",
            Read,
            true,
            Sqlite,
            vec![req("path", Path), opt("table", Text)],
            "Tables, columns and indexes of a SQLite file.",
        ),
        extra(
            "clipboard.read",
            Read,
            true,
            Clipboard,
            vec![],
            "The clipboard text. The user sees it first and can refuse.",
        ),
        extra(
            "clipboard.write",
            Change,
            false,
            Clipboard,
            vec![req("text", Text)],
            "Put text on the clipboard. The user approves every time.",
        ),
        extra(
            "screen.capture",
            Read,
            true,
            Screen,
            vec![opt("target", Text)],
            "A picture of screen N (\"screen 1\") or of a window the user picks (\"window\"). The user sees it first.",
        ),
    ]
}

/// The long pages of the extra tools, for `galamay.help`: `(name, text)`.
pub const HELP: &[(&str, &str)] = &[
    (
        "sys.info",
        "The operating system and its version, the processor architecture, the CPU model and core count, total and free memory, each disk with its total and free space, and the versions of git, node, python, cargo, rustc, go, java and docker where they are installed. It never returns the user name, the computer's name, the home folder, environment variables, network addresses, serial numbers or running programs.",
    ),
    (
        "sqlite.query",
        "Runs one SELECT (or a WITH query, or a read-only PRAGMA such as table_info) on a SQLite database file inside a granted folder. The file is opened read-only: nothing can be written, attached or loaded, and a query that runs longer than 5 seconds is stopped. rows (default 50, at most 500) is the page size and offset the number of rows to skip, as in the paging topic: add an ORDER BY so pages are steady. Text longer than 200 characters is cut, a blob is shown as its size. A database in WAL mode is copied with its -wal file into a private temporary folder and the copy is queried, so the original and its folder are never written.",
    ),
    (
        "sqlite.schema",
        "Lists the tables and views of a SQLite database file inside a granted folder, each with its columns (type, not null, primary key) and its indexes. With table, only that table. The file is opened read-only, as sqlite.query opens it.",
    ),
    (
        "clipboard.read",
        "Reads the text on the user's clipboard. The user sees the text in Galamay before it comes to you, and can refuse; it asks every time, in every approval mode. Only text; longer text is cut. Secrets in it are masked.",
    ),
    (
        "clipboard.write",
        "Puts text (at most 100,000 characters) on the user's clipboard, replacing what is there. The user sees the text and approves every time, in every approval mode.",
    ),
    (
        "screen.capture",
        "target is \"screen N\" (screen 1 is the main one) or \"window\". For a window the user picks which one in Galamay; you cannot choose a window by its title. A single window can be captured on Windows only; on Linux and macOS ask for the screen (\"screen 1\"). The user sees a small picture of exactly what will be sent and approves every time, in every approval mode. The picture is attached to the next message as a PNG, and the result gives its size in pixels. Large pictures are scaled down. Needs the attachment setting in Galamay to be on.",
    ),
];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_names_match_the_registry_entries_and_the_switches() {
        let defs = tools();
        let names: Vec<&str> = defs.iter().map(ToolDef::name).collect();
        assert_eq!(names, EXTRA_TOOLS);
        for d in &defs {
            assert!(is_extra_tool(d.name()));
            assert_eq!(d.shown_when, ShownWhen::Extra(switch_of(d.name()).unwrap()));
            assert!(!d.undoable, "{}", d.name());
        }
        assert!(!is_extra_tool("fs.read"));
        assert!(!is_extra_tool("mcp.server.sys.info"));
        for (n, _) in HELP {
            assert!(EXTRA_TOOLS.contains(n), "{n}");
        }
        assert_eq!(HELP.len(), EXTRA_TOOLS.len());
    }

    #[test]
    fn clipboard_and_screen_ask_every_time_and_the_others_never_ask() {
        for t in ["clipboard.read", "clipboard.write", "screen.capture"] {
            assert!(asks_always(t), "{t}");
        }
        for t in ["sys.info", "sqlite.query", "sqlite.schema", "fs.read"] {
            assert!(!asks_always(t), "{t}");
        }
        assert!(app_only("clipboard.read") && app_only("screen.capture"));
        assert!(!app_only("clipboard.write") && !app_only("sys.info"));
        assert!(runs_in_engine("sys.info") && runs_in_engine("screen.capture"));
        assert!(!runs_in_engine("sqlite.query") && !runs_in_engine("fs.list"));
    }

    #[test]
    fn every_switch_starts_off_and_counts_by_itself() {
        let off = ExtraTools::default();
        assert!(!off.any());
        for s in ExtraSwitch::ALL {
            assert!(!off.on(s));
        }
        let t = ExtraTools {
            clipboard: true,
            ..ExtraTools::default()
        };
        assert!(t.any() && t.on(ExtraSwitch::Clipboard) && !t.on(ExtraSwitch::Screen));
        let back: ExtraTools = serde_json::from_str("{}").unwrap();
        assert_eq!(back, off);
    }
}

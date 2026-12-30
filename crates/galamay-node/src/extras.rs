//! Planning the extra tools (section 6, "Extra tools"): the checks of their
//! arguments, whether their switch is on, and what each one shows the user.
//!
//! `sqlite.*` run in the node (a read inside a granted folder). The others
//! (`sys.info`, the clipboard, the screen) need the computer's system, which
//! the node never touches: the node plans and journals them, and the engine
//! runs them, as it runs the tools of a connected server.

use std::path::{Path, PathBuf};

use galamay_protocol::extras::{
    CLIPBOARD_MAX_CHARS, ExtraSwitch, SQLITE_ROWS_DEFAULT, SQLITE_ROWS_MAX, SQLITE_SQL_MAX,
};
use galamay_protocol::wire::{ExternalPreview, MAX_EXTERNAL_ARGUMENTS_CHARS};
use serde_json::{Map, Value};

use crate::node::Inner;
use crate::paths::display;
use crate::policy::{Action, PlanResult, blocked, effect, rough_summary};
use crate::text::{cut_shown_end, quote, shown_str, thousands};
use crate::types::{Kind, Planned, Request, Verdict};

/// What `sqlite.query` and `sqlite.schema` do.
#[derive(Debug, Clone)]
pub(crate) enum SqliteAction {
    /// One read-only statement, a page of rows.
    Query {
        path: PathBuf,
        sql: String,
        offset: u64,
        rows: u64,
    },
    /// Tables, columns and indexes.
    Schema {
        path: PathBuf,
        table: Option<String>,
    },
}

impl SqliteAction {
    /// The database file.
    pub(crate) fn path(&self) -> &Path {
        match self {
            SqliteAction::Query { path, .. } | SqliteAction::Schema { path, .. } => path,
        }
    }
}

/// The text the approval of `clipboard.write` shows: at most this many
/// characters of it.
const WRITE_SHOWN_CHARS: usize = 4_000;

/// The name the approval gives the "server" of a built-in extra tool.
pub(crate) const EXTRA_SERVER: &str = "Galamay";

pub(crate) fn map_of<'a>(
    req: &'a Request,
    allowed: &[&str],
) -> Result<Option<&'a Map<String, Value>>, String> {
    let map = match &req.args {
        Value::Null => None,
        Value::Object(m) => Some(m),
        _ => {
            return Err(format!("The arguments of {} must be an object.", req.tool));
        }
    };
    if let Some(m) = map {
        if let Some(k) = m.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "{} has no argument `{}`. {}",
                req.tool,
                quote(k, 64),
                if allowed.is_empty() {
                    "It takes no arguments.".to_owned()
                } else {
                    format!("Its arguments are: {}.", allowed.join(", "))
                }
            ));
        }
    }
    Ok(map)
}

pub(crate) fn text_arg(
    m: Option<&Map<String, Value>>,
    tool: &str,
    key: &str,
    required: bool,
) -> Result<Option<String>, String> {
    match m.and_then(|m| m.get(key)) {
        None | Some(Value::Null) if !required => Ok(None),
        None | Some(Value::Null) => Err(format!("{tool} needs the argument `{key}` (text).")),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("Argument `{key}` of {tool} must be text.")),
    }
}

pub(crate) fn uint_arg(
    m: Option<&Map<String, Value>>,
    tool: &str,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<u64, String> {
    match m.and_then(|m| m.get(key)) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(v) if (min..=max).contains(&v) => Ok(v),
            _ => Err(format!(
                "Argument `{key}` of {tool} must be a whole number from {} to {}.",
                thousands(min),
                thousands(max)
            )),
        },
        Some(_) => Err(format!(
            "Argument `{key}` of {tool} must be a whole number."
        )),
    }
}

/// Which picture `screen.capture` was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenTarget {
    /// Screen number N, counted from 1.
    Screen(u32),
    /// A window the user picks in the app.
    Window,
}

/// Reads the `target` of `screen.capture`: `screen`, `screen N` or
/// `window`, letter case ignored. Nothing else is accepted, so the AI can
/// never name a window.
pub fn parse_screen_target(text: &str) -> Result<ScreenTarget, String> {
    let t = text.trim().to_ascii_lowercase();
    if t == "window" {
        return Ok(ScreenTarget::Window);
    }
    let rest = t.strip_prefix("screen").map(str::trim);
    match rest {
        Some("") => Ok(ScreenTarget::Screen(1)),
        Some(n) => match n.parse::<u32>() {
            Ok(n) if (1..=16).contains(&n) => Ok(ScreenTarget::Screen(n)),
            _ => Err("target must be \"screen N\" with N from 1 to 16, or \"window\".".to_owned()),
        },
        None => Err(
            "target must be \"screen N\" (for example \"screen 1\") or \"window\". The AI cannot name a window: the user picks it in Galamay."
                .to_owned(),
        ),
    }
}

/// `text` as the approval shows it: line breaks and tabs kept, the rest as
/// every other shown text is (section 7 item 11), cut to `max` characters
/// with the full size stated.
pub fn shown_text(text: &str, max: usize) -> (String, bool) {
    let total = text.chars().count();
    let cut: String = text.chars().take(max).collect();
    let mut out = String::new();
    for part in cut.split_inclusive(['\n', '\t']) {
        let line = part.strip_suffix(['\n', '\t']).unwrap_or(part);
        out.push_str(&shown_str(line));
        out.push_str(&part[line.len()..]);
    }
    let complete = total <= max;
    if !complete {
        out.push_str(&format!(
            "\n… ({} characters in all; the rest is not shown)",
            thousands(total as u64)
        ));
    }
    (out, complete)
}

fn off_message(tool: &str) -> String {
    format!(
        "{tool} is switched off. Only the user can switch it on, in the Galamay app, on the Tools page, under Extra tools."
    )
}

impl Inner {
    /// Plans a call of an extra tool.
    pub(crate) fn plan_extra(
        &self,
        req: &Request,
        switch: ExtraSwitch,
        tainted: bool,
    ) -> PlanResult {
        let rough = rough_summary(req);
        if !self.extras.on(switch) {
            return blocked(req, Some(Kind::Read), rough, off_message(&req.tool));
        }
        match self.plan_extra_on(req, tainted) {
            Ok(r) => r,
            Err(why) => blocked(req, Some(Kind::Read), rough, why),
        }
    }

    fn allowed(
        &self,
        req: &Request,
        summary: String,
        effects: Vec<crate::types::Effect>,
        action: Action,
    ) -> PlanResult {
        PlanResult {
            planned: Planned {
                call_id: req.id.clone(),
                tool: req.tool.clone(),
                verdict: Verdict::Allowed,
                reason: String::new(),
                kind: Some(Kind::Read),
                reversible: false,
                summary,
                effects,
                contents: None,
                tainted: false,
                moves_folder: false,
                always_asks: false,
                critical: false,
                auto_allow: false,
                auto_run: None,
                run: None,
                content: None,
                command: None,
                external: None,
            },
            action: Some(action),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn asks(
        &self,
        req: &Request,
        summary: String,
        reason: &str,
        shown: String,
        complete: bool,
        read_only: bool,
        tainted: bool,
        action: Action,
    ) -> PlanResult {
        PlanResult {
            planned: Planned {
                call_id: req.id.clone(),
                tool: req.tool.clone(),
                verdict: Verdict::NeedsApproval,
                reason: reason.to_owned(),
                kind: Some(Kind::External),
                reversible: false,
                summary,
                effects: vec![crate::types::Effect {
                    op: "call".into(),
                    from: Some(format!("{EXTRA_SERVER}/{}", req.tool)),
                    to: None,
                }],
                contents: None,
                tainted,
                moves_folder: false,
                always_asks: true,
                critical: false,
                auto_allow: false,
                auto_run: None,
                run: None,
                content: None,
                command: None,
                external: Some(ExternalPreview {
                    server: EXTRA_SERVER.to_owned(),
                    tool: req.tool.clone(),
                    arguments: shown,
                    complete,
                    read_only,
                    destructive: !read_only,
                }),
            },
            action: Some(action),
        }
    }

    fn plan_extra_on(&self, req: &Request, tainted: bool) -> Result<PlanResult, String> {
        const ASKS: &str = "This tool asks you every time, in every approval mode, and cannot be allowed for a task or in advance.";
        match req.tool.as_str() {
            "sys.info" => {
                map_of(req, &[])?;
                Ok(self.allowed(
                    req,
                    "Read system information".into(),
                    Vec::new(),
                    Action::Extra {
                        tool: req.tool.clone(),
                        arguments: Value::Object(Map::new()),
                        note: String::new(),
                    },
                ))
            }
            "sqlite.query" => {
                let m = map_of(req, &["path", "sql", "offset", "rows"])?;
                let path = text_arg(m, &req.tool, "path", true)?.unwrap_or_default();
                let sql = text_arg(m, &req.tool, "sql", true)?.unwrap_or_default();
                if sql.trim().is_empty() {
                    return Err("Argument `sql` of sqlite.query is empty.".into());
                }
                if sql.chars().count() > SQLITE_SQL_MAX {
                    return Err(format!(
                        "Argument `sql` of sqlite.query must have at most {} characters.",
                        thousands(SQLITE_SQL_MAX as u64)
                    ));
                }
                let offset = uint_arg(m, &req.tool, "offset", 0, 0, i64::MAX as u64)?;
                let rows = uint_arg(
                    m,
                    &req.tool,
                    "rows",
                    SQLITE_ROWS_DEFAULT,
                    1,
                    SQLITE_ROWS_MAX,
                )?;
                let p = self.check_read_path(&path)?;
                let shown_sql = cut_shown_end(&shown_str(sql.trim()), 200).0;
                Ok(self.allowed(
                    req,
                    format!("Query {} (read-only): {shown_sql}", display(&p)),
                    vec![effect("read", Some(&p), None)],
                    Action::Sqlite(SqliteAction::Query {
                        path: p,
                        sql,
                        offset,
                        rows,
                    }),
                ))
            }
            "sqlite.schema" => {
                let m = map_of(req, &["path", "table"])?;
                let path = text_arg(m, &req.tool, "path", true)?.unwrap_or_default();
                let table = text_arg(m, &req.tool, "table", false)?;
                let p = self.check_read_path(&path)?;
                Ok(self.allowed(
                    req,
                    format!("List the tables of {}", display(&p)),
                    vec![effect("read", Some(&p), None)],
                    Action::Sqlite(SqliteAction::Schema { path: p, table }),
                ))
            }
            "clipboard.read" => {
                map_of(req, &[])?;
                Ok(self.asks(
                    req,
                    "Read the text on your clipboard".into(),
                    ASKS,
                    "The AI asks to read the text on your clipboard. The Galamay app shows you the text before anything is sent; the browser extension cannot answer this.".into(),
                    true,
                    true,
                    tainted,
                    Action::Extra {
                        tool: req.tool.clone(),
                        arguments: Value::Object(Map::new()),
                        note: String::new(),
                    },
                ))
            }
            "clipboard.write" => {
                let m = map_of(req, &["text"])?;
                let text = text_arg(m, &req.tool, "text", true)?.unwrap_or_default();
                let n = text.chars().count();
                if n == 0 {
                    return Err("Argument `text` of clipboard.write is empty.".into());
                }
                if n > CLIPBOARD_MAX_CHARS {
                    return Err(format!(
                        "Argument `text` of clipboard.write has {} characters; at most {} fit.",
                        thousands(n as u64),
                        thousands(CLIPBOARD_MAX_CHARS as u64)
                    ));
                }
                let (shown, complete) = shown_text(
                    &text,
                    WRITE_SHOWN_CHARS.min(MAX_EXTERNAL_ARGUMENTS_CHARS - 200),
                );
                Ok(self.asks(
                    req,
                    format!(
                        "Put {} characters on your clipboard, replacing what is there",
                        thousands(n as u64)
                    ),
                    ASKS,
                    shown,
                    complete,
                    false,
                    false,
                    Action::Extra {
                        tool: req.tool.clone(),
                        arguments: serde_json::json!({ "text": text }),
                        note: format!("{} characters", thousands(n as u64)),
                    },
                ))
            }
            "screen.capture" => {
                let m = map_of(req, &["target"])?;
                let target = match text_arg(m, &req.tool, "target", false)? {
                    None => ScreenTarget::Screen(1),
                    Some(t) => parse_screen_target(&t)?,
                };
                let (summary, shown, args) = match target {
                    ScreenTarget::Screen(n) => (
                        format!("Take a picture of screen {n} and send it to the AI"),
                        format!("The AI asks for a picture of screen {n}. The Galamay app shows you a small picture of exactly what would be sent; the browser extension cannot answer this."),
                        serde_json::json!({ "screen": n }),
                    ),
                    ScreenTarget::Window => (
                        "Take a picture of a window you choose and send it to the AI".to_owned(),
                        "The AI asks for a picture of a window. You pick the window in the Galamay app, which shows you a small picture of exactly what would be sent; the browser extension cannot answer this.".to_owned(),
                        serde_json::json!({ "window": true }),
                    ),
                };
                Ok(self.asks(
                    req,
                    summary,
                    ASKS,
                    shown,
                    true,
                    true,
                    tainted,
                    Action::Extra {
                        tool: req.tool.clone(),
                        arguments: args,
                        note: match target {
                            ScreenTarget::Screen(n) => format!("screen {n}"),
                            ScreenTarget::Window => "a window".to_owned(),
                        },
                    },
                ))
            }
            _ => Err(format!(
                "There is no tool named `{}`.",
                quote(&req.tool, 64)
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_target_is_a_screen_number_or_the_word_window() {
        assert_eq!(parse_screen_target("screen 2"), Ok(ScreenTarget::Screen(2)));
        assert_eq!(parse_screen_target(" Screen "), Ok(ScreenTarget::Screen(1)));
        assert_eq!(parse_screen_target("WINDOW"), Ok(ScreenTarget::Window));
        for bad in [
            "window: Bank - Browser",
            "Bank",
            "screen 0",
            "screen 99",
            "screen -1",
            "screen 1 and window",
            "",
            "windows",
        ] {
            assert!(parse_screen_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn shown_text_escapes_what_draws_nothing_and_piled_marks() {
        let (s, _) = shown_text("a\u{E0100}\u{E01EF}b\nc\u{34F}\t\u{2764}\u{FE0F}", 100);
        assert_eq!(s, "a\\u{E0100}\\u{E01EF}b\nc\\u{34F}\t\u{2764}\u{FE0F}");
        let (s, _) = shown_text("e\u{301}\u{301}\u{301}\u{301}\u{301}", 100);
        assert_eq!(s, "e\u{301}\u{301}\u{301}\\u{301}\\u{301}");
        // Text that only looks like an escape is told apart.
        assert_eq!(shown_text("\\u{202E}", 100).0, "\\u{5C}u{202E}");
    }

    #[test]
    fn shown_text_keeps_lines_escapes_the_rest_and_states_the_size() {
        let (s, complete) = shown_text("a\nb\tc\u{202E}d\u{7}", 100);
        assert_eq!(s, "a\nb\tc\\u{202E}d\\u{7}");
        assert!(complete);
        let (s, complete) = shown_text(&"x".repeat(50), 10);
        assert!(!complete);
        assert!(s.starts_with(&"x".repeat(10)));
        assert!(s.contains("50 characters in all"), "{s}");
    }

    /// Only the extra tools are planned here; anything else is refused.
    #[test]
    fn a_tool_that_is_no_extra_is_not_planned() {
        let d = tempfile::tempdir().unwrap();
        let (node, _) = crate::Node::open(d.path().join("data")).unwrap();
        let request: Request =
            serde_json::from_value(serde_json::json!({"id": "c1", "tool": "sys.nothing"})).unwrap();
        let why = node.lock().unwrap().plan_extra_on(&request, false);
        assert_eq!(
            why.err().as_deref(),
            Some("There is no tool named `sys.nothing`.")
        );
    }
}

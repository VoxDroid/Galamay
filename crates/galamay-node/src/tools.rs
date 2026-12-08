//! The tools of section 6 and strict checking of their arguments.

use serde_json::{Map, Value};

use crate::text::{quote, thousands};

/// Every tool, in the order the instructions list them.
pub const TOOLS: &[&str] = &[
    "fs.list",
    "fs.stat",
    "fs.read",
    "fs.mkdir",
    "fs.write",
    "fs.copy",
    "fs.move",
    "fs.delete",
];

/// Entries per `fs.list` page.
pub const LIST_PAGE_SIZE: u64 = 200;
/// Default `max_bytes` for `fs.read`.
pub const READ_DEFAULT: u64 = 6_000;
/// Largest `max_bytes` for `fs.read` (a result body holds at most 8,000
/// characters).
pub const READ_MAX: u64 = 6_000;
/// Largest `offset` accepted for `fs.read`.
const OFFSET_MAX: u64 = i64::MAX as u64;
/// Largest `content` for `fs.write`, in bytes.
pub const WRITE_MAX: usize = 10 * 1024 * 1024;
/// Largest page number accepted (far beyond any real folder).
const PAGE_MAX: u64 = 100_000_000;

/// A call whose arguments passed the checks.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ToolCall {
    List {
        path: String,
        page: u64,
    },
    Stat {
        path: String,
    },
    Read {
        path: String,
        offset: u64,
        max_bytes: u64,
    },
    Mkdir {
        path: String,
    },
    Write {
        path: String,
        content: String,
        overwrite: bool,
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
        match self.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Number(n)) => match n.as_u64() {
                Some(v) if (min..=max).contains(&v) => Ok(v),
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

/// Checks a tool name and its arguments. Unknown tools, unknown or missing
/// arguments and wrong types are refused with a plain message that never
/// echoes more than a short piece of the input.
pub(crate) fn parse_call(tool: &str, args: &Value) -> Result<ToolCall, String> {
    let allowed: &[&str] = match tool {
        "fs.list" => &["path", "page"],
        "fs.stat" | "fs.mkdir" | "fs.delete" => &["path"],
        "fs.read" => &["path", "offset", "max_bytes"],
        "fs.write" => &["path", "content", "overwrite"],
        "fs.copy" | "fs.move" => &["from", "to"],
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
    if let Some(m) = map {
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
        "fs.list" => ToolCall::List {
            path: a.string("path")?.to_string(),
            page: a.opt_uint("page", 1, 1, PAGE_MAX)?,
        },
        "fs.stat" => ToolCall::Stat {
            path: a.string("path")?.to_string(),
        },
        "fs.read" => ToolCall::Read {
            path: a.string("path")?.to_string(),
            offset: a.opt_uint("offset", 0, 0, OFFSET_MAX)?,
            max_bytes: a.opt_uint("max_bytes", READ_DEFAULT, 1, READ_MAX)?,
        },
        "fs.mkdir" => ToolCall::Mkdir {
            path: a.string("path")?.to_string(),
        },
        "fs.write" => {
            let content = a.string("content")?;
            if content.len() > WRITE_MAX {
                return Err(format!(
                    "The content for fs.write is too large ({} bytes; at most {} are accepted).",
                    thousands(content.len() as u64),
                    thousands(WRITE_MAX as u64)
                ));
            }
            ToolCall::Write {
                path: a.string("path")?.to_string(),
                content: content.to_string(),
                overwrite: a.opt_bool("overwrite", false)?,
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
        _ => ToolCall::Delete {
            path: a.string("path")?.to_string(),
        },
    })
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
            ("fs.list", json!({"path": "/x", "page": "2"})),
            ("fs.list", json!({"path": "/x", "page": 0})),
            ("fs.list", json!({"path": "/x", "page": 1.5})),
            ("fs.list", json!({"path": "/x", "page": -1})),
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
                page: 1
            }
        );
        assert_eq!(
            parse_call("fs.write", &json!({"path": "/x", "content": ""})).unwrap(),
            ToolCall::Write {
                path: "/x".into(),
                content: String::new(),
                overwrite: false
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
}

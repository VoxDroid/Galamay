//! The user's own commands (section 6, "Your own commands"): a program with
//! its arguments and folder, kept under a name, which the AI calls as
//! `my.<name>`. Such a call is turned into the `proc.run` it stands for
//! before anything plans, shows, approves or journals it, so everything that
//! guards a command guards it too. Only the user adds or changes one, in the
//! desktop app.

use std::collections::HashSet;

use galamay_protocol::parse::Call;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::liststore::{Kind, ListStore};

/// The file in the data folder.
pub const COMMANDS_FILE: &str = "commands.json";
/// How a call of one starts.
const PREFIX: &str = "my.";
/// Most commands kept.
pub const MAX_COMMANDS: usize = 30;
const MAX_NAME: usize = 32;
const MAX_DESCRIPTION: usize = 160;
const MAX_PROGRAM: usize = 1_000;
const MAX_ARGS: usize = 50;
const MAX_ARG: usize = 2_000;
/// The longest value the AI may give for an argument.
const MAX_VALUE: usize = 2_000;
/// Arguments of `proc.run` the AI may add to a call: how it waits, nothing
/// about what runs.
const PASSED_ON: [&str; 3] = ["background", "wait_secs", "until"];

/// One command of the user's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedCommand {
    /// The name, 1 to 32 of `a-z 0-9 - _`; the AI calls `my.<name>`.
    pub name: String,
    /// What it does, in one line, for the AI.
    pub description: String,
    /// The program, as `proc.run` takes it.
    pub program: String,
    /// The arguments. `{word}` in one is a value the AI gives.
    pub args: Vec<String>,
    /// The folder it runs in, as `proc.run` takes it.
    pub cwd: String,
}

impl SavedCommand {
    /// The names of the values the AI gives, in order, each once.
    pub fn values(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for part in self.args.iter().flat_map(|a| parts(a)) {
            if let Part::Value(v) = part
                && !out.iter().any(|o| o == v)
            {
                out.push(v.to_owned());
            }
        }
        out
    }

    /// The `proc.run` arguments of a call with `given`, or why it cannot be.
    fn filled(&self, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        let wanted = self.values();
        for k in given.keys() {
            if !wanted.contains(k) && !PASSED_ON.contains(&k.as_str()) {
                return Err(format!(
                    "it takes no argument \"{k}\"; it takes: {}",
                    or_none(&wanted)
                ));
            }
        }
        let mut values: Vec<(&str, String)> = Vec::new();
        for w in &wanted {
            let v = match given.get(w) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => n.to_string(),
                Some(_) => return Err(format!("\"{w}\" must be text")),
                None => return Err(format!("\"{w}\" is missing")),
            };
            if v.is_empty() {
                return Err(format!("\"{w}\" is empty"));
            }
            if v.chars().count() > MAX_VALUE {
                return Err(format!("\"{w}\" is longer than {MAX_VALUE} characters"));
            }
            if v.chars().any(char::is_control) {
                return Err(format!(
                    "\"{w}\" holds a line break or another control character"
                ));
            }
            values.push((w, v));
        }
        let mut args = Vec::with_capacity(self.args.len());
        for a in &self.args {
            let mut text = String::new();
            for part in parts(a) {
                match part {
                    Part::Text(t) => text.push_str(t),
                    Part::Value(name) => {
                        let v = values
                            .iter()
                            .find(|(n, _)| *n == name)
                            .map(|(_, v)| v.as_str())
                            .unwrap_or_default();
                        text.push_str(v);
                    }
                }
            }
            // The user left a place for a value there, not for an option.
            // A lone `-` in front of a value is no option of the user's either.
            let own = a.starts_with("--") || (a.starts_with('-') && !a.starts_with("-{"));
            let made = text.starts_with('-') && !a.starts_with('-');
            if made || (text.starts_with("--") && !own) {
                return Err(format!(
                    "the argument {a} may not start with -, as the program would take it for an option"
                ));
            }
            args.push(Value::String(text));
        }
        let mut out = Map::new();
        out.insert("program".into(), Value::String(self.program.clone()));
        out.insert("args".into(), Value::Array(args));
        out.insert("cwd".into(), Value::String(self.cwd.clone()));
        for k in PASSED_ON {
            if let Some(v) = given.get(k)
                && !wanted.iter().any(|w| w == k)
            {
                out.insert(k.into(), v.clone());
            }
        }
        Ok(out)
    }
}

enum Part<'a> {
    Text(&'a str),
    Value(&'a str),
}

fn is_word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_NAME
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// An argument split at its `{word}`s. Any other brace is text.
fn parts(arg: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let (mut start, mut at) = (0, 0);
    while let Some(open) = arg[at..].find('{').map(|i| at + i) {
        let rest = &arg[open + 1..];
        match rest.find('}') {
            Some(len) if is_word(&rest[..len]) => {
                if open > start {
                    out.push(Part::Text(&arg[start..open]));
                }
                out.push(Part::Value(&rest[..len]));
                start = open + len + 2;
                at = start;
            }
            _ => at = open + 1,
        }
    }
    if start < arg.len() {
        out.push(Part::Text(&arg[start..]));
    }
    out
}

fn or_none(names: &[String]) -> String {
    if names.is_empty() {
        "nothing".into()
    } else {
        names.join(", ")
    }
}

/// The rules of the list.
fn check(list: &[SavedCommand]) -> Result<(), String> {
    if list.len() > MAX_COMMANDS {
        return Err(format!("at most {MAX_COMMANDS} commands can be kept"));
    }
    let mut seen = HashSet::new();
    for c in list {
        let n = &c.name;
        if n.is_empty()
            || n.len() > MAX_NAME
            || !n
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            return Err(format!(
                "a command's name is 1 to {MAX_NAME} of a-z, 0-9, - and _"
            ));
        }
        if !seen.insert(n) {
            return Err(format!("two commands are called {n}"));
        }
        let one_line = |what: &str, s: &str, max: usize| {
            if s.trim().is_empty() {
                Err(format!("the {what} of {n} is empty"))
            } else if s.chars().count() > max {
                Err(format!("the {what} of {n} is longer than {max} characters"))
            } else if s.chars().any(char::is_control) {
                Err(format!("the {what} of {n} must be one line"))
            } else {
                Ok(())
            }
        };
        one_line("description", &c.description, MAX_DESCRIPTION)?;
        one_line("program", &c.program, MAX_PROGRAM)?;
        one_line("folder", &c.cwd, MAX_PROGRAM)?;
        if c.args.len() > MAX_ARGS {
            return Err(format!("{n} has more than {MAX_ARGS} arguments"));
        }
        for a in &c.args {
            if a.chars().count() > MAX_ARG || a.chars().any(char::is_control) {
                return Err(format!(
                    "an argument of {n} is longer than {MAX_ARG} characters or not one line"
                ));
            }
        }
        if let Some(v) = c.values().iter().find(|v| PASSED_ON.contains(&v.as_str())) {
            return Err(format!(
                "{n} cannot ask for a value called {v}: commands use that word already"
            ));
        }
    }
    Ok(())
}

/// The user's commands, shared by the engine's API and its core.
pub(crate) type MyCommands = ListStore<SavedCommand>;

/// The kind of list they are.
pub(crate) static COMMANDS: Kind<SavedCommand> = Kind {
    what: "saved commands",
    file: COMMANDS_FILE,
    damaged: "commands.damaged.json",
    check,
    starters: Vec::new,
};

/// What the AI is told of them at the start of a chat; empty without any.
pub(crate) fn block(list: &[SavedCommand]) -> String {
    if list.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "Commands the user made for this work. Call one like a tool; it runs as proc.run does and is approved like it. Give every value as text.\n[commands]\n",
    );
    for c in list {
        out.push_str(&format!(
            "{PREFIX}{}({}): {}\n",
            c.name,
            c.values().join(", "),
            c.description.trim()
        ));
    }
    out.push_str("[/commands]\n");
    out
}

/// Turns a call of `my.<name>` into the `proc.run` it stands for. `Some` is
/// why it could not be: the call then stays as it is, and no tool of that
/// name exists, so nothing runs.
pub(crate) fn resolve(list: &[SavedCommand], call: &mut Call) -> Option<String> {
    let name = call.tool.strip_prefix(PREFIX)?;
    let Some(c) = list.iter().find(|c| c.name == name) else {
        let known: Vec<String> = list.iter().map(|c| format!("{PREFIX}{}", c.name)).collect();
        return Some(format!(
            "The user has no command of that name. The user's commands: {}.",
            or_none(&known)
        ));
    };
    match c.filled(&call.args) {
        Ok(args) => {
            call.tool = "proc.run".into();
            call.args = args;
            None
        }
        Err(why) => Some(format!("{PREFIX}{name} did not run: {why}.")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use galamay_protocol::CallId;
    use serde_json::json;

    fn command(name: &str, args: &[&str]) -> SavedCommand {
        SavedCommand {
            name: name.into(),
            description: "Runs one test file".into(),
            program: "cargo".into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: "C:/work".into(),
        }
    }

    fn call(tool: &str, args: Value) -> Call {
        Call {
            id: CallId::new("a").unwrap(),
            tool: tool.into(),
            args: args.as_object().unwrap().clone(),
        }
    }

    #[test]
    fn a_word_too_long_to_be_a_name_is_text() {
        let long = format!("{{{}}}", "a".repeat(MAX_NAME + 1));
        let fits = format!("{{{}}}", "a".repeat(MAX_NAME));
        let c = command("t", &[&long, &fits]);
        assert_eq!(c.values(), ["a".repeat(MAX_NAME)]);
    }

    #[test]
    fn a_word_the_command_asks_for_is_not_passed_on_to_the_run_as_well() {
        // Saving refuses such a command; one that got here another way uses
        // the value once, where the user left the place.
        let c = command("t", &["{until}"]);
        let given = json!({"until": "ready"});
        let args = c.filled(given.as_object().unwrap()).unwrap();
        assert_eq!(args["args"], json!(["ready"]));
        assert!(!args.contains_key("until"));
    }

    #[test]
    fn a_call_becomes_the_command_it_stands_for() {
        let list = [command(
            "test",
            &["test", "--test={file}", "{name}", "{\"a\": {}}"],
        )];
        let mut c = call(
            "my.test",
            json!({"file": "web", "name": "two words; rm", "wait_secs": 60}),
        );
        assert_eq!(resolve(&list, &mut c), None);
        assert_eq!(c.tool, "proc.run");
        assert_eq!(
            Value::Object(c.args),
            json!({
                "program": "cargo",
                "args": ["test", "--test=web", "two words; rm", "{\"a\": {}}"],
                "cwd": "C:/work",
                "wait_secs": 60
            })
        );
        // Another tool is left alone.
        let mut other = call("fs.read", json!({"path": "x"}));
        assert_eq!(resolve(&list, &mut other), None);
        assert_eq!(other.tool, "fs.read");
    }

    #[test]
    fn a_call_that_does_not_fit_stays_as_it_is_and_says_why() {
        let list = [
            command("test", &["test", "{name}"]),
            command("lone", &["-{name}"]),
        ];
        for (tool, args, why) in [
            ("my.other", json!({}), "my.test"),
            ("my.test", json!({}), "is missing"),
            ("my.test", json!({"name": ["x"]}), "must be text"),
            (
                "my.test",
                json!({"name": "--config=evil"}),
                "may not start with -",
            ),
            ("my.test", json!({"name": ""}), "is empty"),
            (
                "my.lone",
                json!({"name": "-config=evil"}),
                "may not start with",
            ),
            ("my.test", json!({"name": "a\nb"}), "line break"),
            (
                "my.test",
                json!({"name": "a", "program": "evil"}),
                "takes no argument",
            ),
            (
                "my.test",
                json!({"name": "a", "cwd": "C:/"}),
                "takes no argument",
            ),
            ("my.test", json!({"name": "x".repeat(2_001)}), "longer"),
        ] {
            let mut c = call(tool, args);
            let said = resolve(&list, &mut c).unwrap();
            assert!(said.contains(why), "{said}");
            assert_eq!(c.tool, tool);
        }
    }

    #[test]
    fn a_list_that_breaks_a_rule_is_refused() {
        check(&[command("a", &["{x}", "{x}-{y_2}"])]).unwrap();
        let with = |f: fn(&mut SavedCommand)| {
            let mut c = command("a", &[]);
            f(&mut c);
            check(&[c]).unwrap_err()
        };
        with(|c| c.name = "A".into());
        with(|c| c.name = String::new());
        with(|c| c.description = " ".into());
        with(|c| c.description = "a\nb".into());
        with(|c| c.program = String::new());
        with(|c| c.cwd = String::new());
        with(|c| c.args = vec!["{until}".into()]);
        with(|c| c.args = vec!["x".into(); 51]);
        check(&[command("a", &[]), command("a", &[])]).unwrap_err();
    }

    #[test]
    fn the_ai_is_told_names_and_values_and_not_the_command_line() {
        assert_eq!(block(&[]), "");
        let b = block(&[command("test", &["--token=abc", "{name}"])]);
        assert!(b.contains("\nmy.test(name): Runs one test file\n"), "{b}");
        assert!(!b.contains("abc") && !b.contains("cargo"), "{b}");
    }
}

#[cfg(test)]
mod rest_tests;

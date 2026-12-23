//! Every argument of every tool is checked by itself (section 6): a wrong one
//! is named in the refusal, a needed one that is missing is asked for, and
//! the forms the engine runs are read as they were written.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{
    PROC_READ_LINES_MAX, ProcCall, ReadForm, SHELLS, Verdict, parse_proc_call, parse_watch_call,
};
use serde_json::{Map, Value, json};

/// What an argument must be.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Flag,
    Number,
}

use Kind::{Flag, Number, Text};

impl Kind {
    /// A value of another kind.
    fn wrong(self) -> Value {
        match self {
            Text => json!(5),
            Flag => json!("yes"),
            Number => json!("five"),
        }
    }

    fn words(self) -> &'static str {
        match self {
            Text => "must be text, but it is a number.",
            Flag => "must be true or false, but it is text.",
            Number => "must be a whole number, but it is text.",
        }
    }
}

/// A tool, a call of it that is well formed, the arguments it needs and the
/// ones it may have, each with its kind.
struct Form {
    tool: &'static str,
    base: Value,
    needs: &'static [(&'static str, Kind)],
    may: &'static [(&'static str, Kind)],
}

fn form(
    tool: &'static str,
    base: Value,
    needs: &'static [(&'static str, Kind)],
    may: &'static [(&'static str, Kind)],
) -> Form {
    Form {
        tool,
        base,
        needs,
        may,
    }
}

fn reason(e: &Env, tool: &str, args: Value) -> String {
    let p = e
        .plan("t", &[req("c", tool, args.clone())])
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
    p.reason
}

fn check(forms: &[Form]) {
    let e = Env::new();
    for f in forms {
        let base = f.base.as_object().cloned().unwrap_or_else(Map::new);
        for (name, kind) in f.needs.iter().chain(f.may) {
            let mut args = base.clone();
            args.insert((*name).to_string(), kind.wrong());
            let why = reason(&e, f.tool, Value::Object(args));
            let want = format!("Argument `{name}` of {} {}", f.tool, kind.words());
            assert_eq!(why, want);
        }
        for (name, kind) in f.needs {
            let mut args = base.clone();
            args.remove(*name);
            let why = reason(&e, f.tool, Value::Object(args));
            // A number is never needed; a text that is missing is asked for.
            assert!(matches!(kind, Text), "{name}");
            assert_eq!(
                why,
                format!("{} needs the argument `{name}` (text).", f.tool)
            );
        }
    }
}

#[test]
fn a_wrong_or_missing_argument_of_a_reading_tool_is_named() {
    check(&[
        form(
            "fs.list",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("offset", Number)],
        ),
        form("fs.stat", json!({"path": "a"}), &[("path", Text)], &[]),
        form(
            "fs.read",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("offset", Number), ("max_bytes", Number), ("hex", Flag)],
        ),
        form(
            "fs.read",
            json!({"path": "a", "tail": 3}),
            &[("path", Text)],
            &[("tail", Number)],
        ),
        form(
            "fs.read",
            json!({"path": "a", "hex": true}),
            &[("path", Text)],
            &[("offset", Number), ("max_bytes", Number)],
        ),
        form(
            "fs.read",
            json!({"path": "a", "line": 1}),
            &[("path", Text)],
            &[("line", Number), ("lines", Number)],
        ),
        form(
            "fs.read",
            json!({"paths": ["a", "b"]}),
            &[],
            &[("max_bytes", Number)],
        ),
        form(
            "fs.count",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("pattern", Text), ("depth", Number), ("all", Flag)],
        ),
        form("fs.attach", json!({"path": "a"}), &[("path", Text)], &[]),
        form(
            "fs.hash",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("algorithm", Text)],
        ),
        form(
            "fs.find",
            json!({"path": "a"}),
            &[("path", Text)],
            &[
                ("pattern", Text),
                ("depth", Number),
                ("offset", Number),
                ("all", Flag),
            ],
        ),
        form(
            "fs.search",
            json!({"path": "a", "text": "x"}),
            &[("path", Text), ("text", Text)],
            &[
                ("pattern", Text),
                ("ignore_case", Flag),
                ("regex", Flag),
                ("depth", Number),
                ("offset", Number),
            ],
        ),
        form(
            "fs.outline",
            json!({"path": "a"}),
            &[("path", Text)],
            &[
                ("name", Text),
                ("pattern", Text),
                ("depth", Number),
                ("offset", Number),
            ],
        ),
        form(
            "fs.tree",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("depth", Number), ("all", Flag), ("offset", Number)],
        ),
        form(
            "fs.diff",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("other", Text), ("before", Text), ("offset", Number)],
        ),
        form("notes.read", json!({"path": "a"}), &[("path", Text)], &[]),
        form(
            "notebook.read",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("offset", Number), ("cell", Number)],
        ),
        form("git.status", json!({"path": "a"}), &[("path", Text)], &[]),
        form(
            "git.diff",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("commit", Text), ("staged", Flag), ("offset", Number)],
        ),
        form(
            "git.log",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("count", Number), ("offset", Number)],
        ),
    ]);
}

#[test]
fn a_wrong_or_missing_argument_of_a_changing_tool_is_named() {
    check(&[
        form("fs.mkdir", json!({"path": "a"}), &[("path", Text)], &[]),
        form("fs.delete", json!({"path": "a"}), &[("path", Text)], &[]),
        form(
            "fs.replace",
            json!({"path": "a", "old": "x", "new": "y"}),
            &[("path", Text), ("old", Text), ("new", Text)],
            &[
                ("ignore_case", Flag),
                ("regex", Flag),
                ("pattern", Text),
                ("depth", Number),
            ],
        ),
        form(
            "fs.zip",
            json!({"paths": ["a"], "to": "a.zip"}),
            &[("to", Text)],
            &[],
        ),
        form(
            "fs.unzip",
            json!({"path": "a.zip", "to": "a"}),
            &[("path", Text), ("to", Text)],
            &[],
        ),
        form(
            "fs.copy",
            json!({"from": "a", "to": "b"}),
            &[("from", Text), ("to", Text)],
            &[],
        ),
        form(
            "fs.move",
            json!({"from": "a", "to": "b"}),
            &[("from", Text), ("to", Text)],
            &[],
        ),
        form(
            "notes.write",
            json!({"path": "a", "content": "x"}),
            &[("path", Text), ("content", Text)],
            &[("append", Flag)],
        ),
        form(
            "fs.write",
            json!({"path": "a", "content": "x"}),
            &[("path", Text), ("content", Text)],
            &[("overwrite", Flag), ("append", Flag)],
        ),
        form(
            "fs.patch",
            json!({"patch": "x"}),
            &[("patch", Text)],
            &[("root", Text)],
        ),
        form(
            "notebook.edit",
            json!({"path": "a.ipynb", "edits": []}),
            &[("path", Text)],
            &[],
        ),
        form(
            "fs.restore",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("before", Text)],
        ),
        form(
            "git.worktree_add",
            json!({"path": "a", "name": "n"}),
            &[("path", Text), ("name", Text)],
            &[],
        ),
        form(
            "git.worktree_remove",
            json!({"path": "a", "name": "n"}),
            &[("path", Text), ("name", Text)],
            &[],
        ),
        form(
            "git.commit",
            json!({"message": "m", "paths": ["a"]}),
            &[("message", Text)],
            &[],
        ),
        form(
            "fs.edit",
            json!({"path": "a", "edits": [{"old": "a", "new": "b"}]}),
            &[],
            &[("path", Text)],
        ),
    ]);
}

#[test]
fn a_wrong_or_missing_argument_of_the_other_tools_is_named() {
    let run = json!({"program": "p", "cwd": "."});
    let back = json!({"program": "p", "cwd": ".", "background": true});
    check(&[
        form(
            "fs.watch",
            json!({"path": "a"}),
            &[("path", Text)],
            &[("recursive", Flag)],
        ),
        form("fs.watch.read", json!({"id": "w1"}), &[("id", Text)], &[]),
        form("fs.watch.stop", json!({"id": "w1"}), &[("id", Text)], &[]),
        form(
            "tools.list",
            json!({"server": "s"}),
            &[("server", Text)],
            &[("offset", Number)],
        ),
        form("galamay.help", json!({}), &[], &[("topic", Text)]),
        form("project.instructions", json!({}), &[], &[("path", Text)]),
        form("skills.read", json!({"name": "n"}), &[("name", Text)], &[]),
        form(
            "plan.submit",
            json!({"text": "a plan"}),
            &[("text", Text)],
            &[],
        ),
        form(
            "proc.run",
            run.clone(),
            &[("program", Text), ("cwd", Text)],
            &[
                ("background", Flag),
                ("until", Text),
                ("input", Flag),
                ("wait_secs", Number),
                ("at_limit", Text),
            ],
        ),
        form(
            "proc.run",
            back,
            &[],
            &[("wait_secs", Number), ("limit_secs", Number)],
        ),
        form(
            "proc.shell",
            json!({"command": "echo a"}),
            &[("command", Text)],
            &[
                ("terminal", Text),
                ("shell", Text),
                ("at_limit", Text),
                ("cwd", Text),
                ("fresh", Flag),
                ("wait_secs", Number),
            ],
        ),
        form(
            "proc.write",
            json!({"id": "p1", "text": "a"}),
            &[("id", Text)],
            &[
                ("end", Flag),
                ("text", Text),
                ("enter", Flag),
                ("wait_secs", Number),
                ("until", Text),
            ],
        ),
        form(
            "proc.read",
            json!({"id": "p1"}),
            &[("id", Text)],
            &[
                ("tail", Number),
                ("line", Number),
                ("lines", Number),
                ("search", Text),
                ("ignore_case", Flag),
                ("wait_secs", Number),
                ("until", Text),
            ],
        ),
        form("proc.stop", json!({"id": "p1"}), &[("id", Text)], &[]),
        form("proc.restart", json!({"id": "p1"}), &[("id", Text)], &[]),
        form("proc.ports", json!({}), &[], &[("stop", Number)]),
    ]);
}

#[test]
fn limits_of_lists_and_commands_hold() {
    let e = Env::new();
    let edit = json!({"old": "a", "new": "b"});
    let twenty_one = vec![edit.clone(); 21];
    let why = reason(&e, "fs.edit", json!({"path": "a", "edits": twenty_one}));
    assert!(why.contains("a list of 1 to 20 objects"), "{why}");

    let files: Vec<Value> = (0..201)
        .map(|i| json!({"path": format!("f{i}"), "edits": [edit.clone()]}))
        .collect();
    let why = reason(&e, "fs.edit", json!({ "files": files }));
    assert!(why.starts_with("Argument `files` of fs.edit"), "{why}");

    let paths = vec!["a"; 101];
    let why = reason(&e, "git.commit", json!({"message": "m", "paths": paths}));
    assert!(why.contains("a list of 1 to 100 paths"), "{why}");

    // A zero character cannot be given to any shell.
    reason(&e, "proc.shell", json!({"command": "echo a\u{0}b"}));
    let why = reason(&e, "proc.shell", json!({"command": "  "}));
    assert_eq!(why, "Argument `command` of proc.shell is empty.");
    let why = reason(&e, "proc.shell", json!({"command": "a", "terminal": "a b"}));
    assert!(why.contains("only letters, digits, _ and -"), "{why}");
    let why = reason(&e, "proc.shell", json!({"command": "a", "shell": "fish"}));
    assert!(why.contains("must be one of"), "{why}");
}

#[test]
fn an_unknown_tool_is_answered_with_the_nearest_names() {
    let e = Env::new();
    let why = reason(&e, "files.stat", json!({}));
    assert!(why.contains("Did you mean fs.stat?"), "{why}");
    // A name that ends in a dot has no last part to compare.
    let why = reason(&e, "fs.", json!({}));
    assert!(why.contains("The tools are: "), "{why}");
}

#[test]
fn the_engine_reads_its_calls_as_they_were_written() {
    let shell = |args: Value| match parse_proc_call("proc.shell", &args).unwrap() {
        ProcCall::Shell(s) => s,
        other => panic!("{other:?}"),
    };
    let s = shell(json!({"command": "echo a"}));
    assert_eq!((s.terminal.as_str(), s.shell, s.cwd), ("main", None, None));
    assert!(!s.stop_at_limit && !s.fresh && s.wait_secs.is_none());
    let s = shell(json!({
        "command": "echo a", "terminal": "build-2_a", "shell": SHELLS[0],
        "at_limit": "stop", "fresh": true, "wait_secs": 3, "cwd": "x",
    }));
    assert_eq!(s.terminal, "build-2_a");
    assert_eq!(s.shell.as_deref(), Some(SHELLS[0]));
    assert_eq!(s.cwd.as_deref(), Some("x"));
    assert!(s.stop_at_limit && s.fresh);
    assert_eq!(s.wait_secs, Some(3));
    assert!(!shell(json!({"command": "a", "at_limit": "background", "cwd": null})).stop_at_limit);

    let read = |args: Value| match parse_proc_call("proc.read", &args).unwrap() {
        ProcCall::Read {
            form,
            wait_secs,
            until,
            ..
        } => (form, wait_secs, until),
        other => panic!("{other:?}"),
    };
    assert_eq!(read(json!({"id": "p1"})), (ReadForm::New, 0, None));
    assert_eq!(
        read(json!({"id": "p1", "tail": PROC_READ_LINES_MAX})).0,
        ReadForm::Tail(PROC_READ_LINES_MAX)
    );
    assert_eq!(
        read(json!({"id": "p1", "search": "error"})).0,
        ReadForm::Search {
            text: "error".into(),
            ignore_case: false,
            line: 1
        }
    );
    assert_eq!(
        read(json!({"id": "p1", "search": "e", "line": 4, "ignore_case": true})).0,
        ReadForm::Search {
            text: "e".into(),
            ignore_case: true,
            line: 4
        }
    );
    assert_eq!(
        read(json!({"id": "p1", "lines": 7})).0,
        ReadForm::Range { line: 1, lines: 7 }
    );
    assert_eq!(
        read(json!({"id": "p1", "line": 9})).0,
        ReadForm::Range {
            line: 9,
            lines: 100
        }
    );
    assert_eq!(
        read(json!({"id": "p1", "wait_secs": 5, "until": "ready"})),
        (ReadForm::New, 5, Some("ready".into()))
    );

    for (args, port) in [(json!({}), None), (json!({"stop": 8080}), Some(8080))] {
        assert_eq!(
            parse_proc_call("proc.ports", &args).unwrap(),
            ProcCall::Ports { stop: port }
        );
    }
    assert_eq!(
        parse_proc_call("proc.write", &json!({"id": "p1", "end": true})).unwrap(),
        ProcCall::Write {
            id: "p1".into(),
            text: String::new(),
            enter: false,
            end: true,
            wait_secs: None,
            until: None,
        }
    );
    // A call of the wrong family, or one that is not well formed, says so.
    for tool in ["fs.stat", "proc.run"] {
        let e = parse_proc_call(tool, &json!({"path": "a", "program": "p", "cwd": "."}));
        assert!(e.is_err(), "{tool}");
    }
    assert_eq!(
        parse_proc_call("fs.stat", &json!({"path": "a"})).unwrap_err(),
        "fs.stat is not run by the engine."
    );
    assert_eq!(
        parse_watch_call("fs.stat", &json!({"path": "a"})).unwrap_err(),
        "fs.stat is not a watch tool."
    );
    let e = parse_watch_call("fs.watch.read", &json!({"id": "x1"})).unwrap_err();
    assert!(e.contains("is not a watch id"), "{e}");
    let e = parse_watch_call("fs.watch.read", &json!({})).unwrap_err();
    assert_eq!(e, "fs.watch.read needs the argument `id` (text).");
    let e = parse_proc_call("proc.stop", &json!({"id": "w2"})).unwrap_err();
    assert!(e.contains("is not a process id"), "{e}");
}

/// Section 6: "Runs one or more lines in a shell".
#[test]
fn a_shell_command_may_have_several_lines() {
    let args = json!({"command": "cd src\n\tdir"});
    match parse_proc_call("proc.shell", &args).unwrap() {
        ProcCall::Shell(s) => assert_eq!(s.command, "cd src\n\tdir"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_tool_named_after_another_group_is_answered_with_the_one_meant() {
    let e = Env::new();
    let said = reason(&e, "filesystem.read", json!({}));
    assert!(said.contains("fs.read"), "{said}");
    let said = reason(&e, "fs.read", json!({"path": null}));
    assert!(said.contains("path"), "{said}");
    let said = reason(&e, "proc.run", json!({"program": "x", "args": [null]}));
    assert!(said.contains("Item 1 of `args`"), "{said}");
    for tool in [
        "todo.read",
        "plan.enter",
        "chat.list",
        "chat.ask",
        "chat.answer",
    ] {
        let said = reason(&e, tool, json!({"odd": 1}));
        assert!(said.contains("odd"), "{tool}: {said}");
    }
    for command in [
        "a\u{0}b".to_string(),
        "x".repeat(200_000),
        "a\u{7}".to_string(),
    ] {
        let said = reason(&e, "proc.shell", json!({"command": command}));
        assert!(said.contains("proc.shell"), "{said}");
    }
}

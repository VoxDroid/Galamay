//! Arguments that are refused before the user is asked (section 6): each
//! refusal says which argument is wrong and what it must be.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{Verdict, parse_proc_call, parse_watch_call};
use serde_json::{Value, json};

/// Every call is blocked, with a reason that holds its words.
fn refused(cases: &[(&str, Value, &str)]) {
    let e = Env::new();
    for (tool, args, words) in cases {
        let p = e.plan("t", &[req("c", tool, args.clone())]).remove(0);
        let shown: String = args.to_string().chars().take(200).collect();
        assert_eq!(p.verdict, Verdict::Blocked, "{tool} {shown}: {}", p.summary);
        assert!(p.reason.contains(words), "{tool} {shown}: {}", p.reason);
    }
}

/// Some calls of `tool`, all refused for the same reason.
fn all<'a>(tool: &'a str, words: &'a str, args: Vec<Value>) -> Vec<(&'a str, Value, &'a str)> {
    args.into_iter().map(|a| (tool, a, words)).collect()
}

#[test]
fn the_shape_of_the_arguments_and_their_names_are_checked() {
    refused(&[
        (
            "fs.nothing",
            json!({}),
            "There is no tool named `fs.nothing`.",
        ),
        (
            "fs.stat",
            json!([1]),
            "must be an object, but they are a list.",
        ),
        (
            "fs.stat",
            json!("x"),
            "must be an object, but they are text.",
        ),
        ("fs.stat", json!(3), "but they are a number."),
        ("fs.stat", json!(true), "but they are true or false."),
        ("fs.stat", Value::Null, "needs the argument `path` (text)."),
        (
            "fs.stat",
            json!({"path": null}),
            "needs the argument `path`",
        ),
        (
            "fs.stat",
            json!({"path": 1}),
            "must be text, but it is a number.",
        ),
        ("fs.stat", json!({"path": {}}), "but it is an object."),
        (
            "fs.stat",
            json!({"path": "a", "x": 1}),
            "has no argument `x`.",
        ),
        ("fs.list", json!({"path": "a", "page": 2}), "offset"),
    ]);
}

#[test]
fn numbers_flags_and_short_texts_are_checked() {
    let path = "a.txt";
    refused(&[
        (
            "fs.list",
            json!({"path": path, "offset": -1}),
            "must be a whole number from 0",
        ),
        (
            "fs.list",
            json!({"path": path, "offset": 1.5}),
            "must be a whole number from 0",
        ),
        (
            "fs.list",
            json!({"path": path, "offset": "2"}),
            "whole number, but it is text.",
        ),
        (
            "fs.read",
            json!({"path": path, "hex": 1}),
            "must be true or false, but it is a number.",
        ),
        (
            "fs.read",
            json!({"path": path, "max_bytes": 0}),
            "from 1 to",
        ),
        ("fs.read", json!({"path": path, "line": 0}), "from 1 to"),
        (
            "fs.read",
            json!({"path": path, "line": 1, "offset": 0}),
            "not both in one call",
        ),
        (
            "fs.read",
            json!({"path": path, "lines": 1, "max_bytes": 5}),
            "not both in one call",
        ),
        (
            "fs.read",
            json!({"path": path, "tail": 1, "line": 2}),
            "with tail takes only path",
        ),
        (
            "fs.read",
            json!({"path": path, "hex": true, "line": 1}),
            "with hex reads by bytes",
        ),
        (
            "fs.read",
            json!({"path": path, "hex": true, "lines": 1}),
            "with hex reads by bytes",
        ),
        (
            "fs.read",
            json!({"paths": ["a", "b"], "path": "c"}),
            "paths",
        ),
        ("fs.read", json!({"paths": ["a"]}), "a list of 2 to"),
        ("fs.read", json!({"paths": ["a", 2]}), "a list of 2 to"),
        ("fs.read", json!({"paths": "a"}), "a list of 2 to"),
        (
            "fs.hash",
            json!({"path": path, "algorithm": "md5"}),
            "knows sha256 and sha512, not `md5`.",
        ),
        (
            "fs.hash",
            json!({"path": path, "algorithm": 1}),
            "must be text",
        ),
        (
            "fs.search",
            json!({"path": path}),
            "needs the argument `text`",
        ),
        (
            "fs.search",
            json!({"path": path, "text": ""}),
            "characters on one line",
        ),
        (
            "fs.search",
            json!({"path": path, "text": "a\nb"}),
            "characters on one line",
        ),
        (
            "fs.search",
            json!({"path": path, "text": "(", "regex": true}),
            "regular expression of fs.search is not valid",
        ),
        (
            "fs.find",
            json!({"path": path, "pattern": ""}),
            "characters on one line",
        ),
        (
            "fs.find",
            json!({"path": path, "pattern": ["*"]}),
            "must be text, but it is a list.",
        ),
        ("fs.find", json!({"path": path, "depth": 0}), "from 1 to"),
        (
            "fs.replace",
            json!({"path": path, "old": "", "new": "x"}),
            "is empty",
        ),
        (
            "fs.replace",
            json!({"path": path, "old": "(", "new": "x", "regex": true}),
            "regular expression of fs.replace is not valid",
        ),
        (
            "fs.replace",
            json!({"path": path, "old": "a".repeat(1_100_000), "new": "x"}),
            "at most",
        ),
        (
            "fs.replace",
            json!({"path": path, "old": "a", "new": "x".repeat(1_100_000)}),
            "at most",
        ),
        (
            "fs.diff",
            json!({"path": path, "before": "never"}),
            "before must be \"first\" or \"last\", not \"never\".",
        ),
        (
            "fs.restore",
            json!({"path": path, "before": 1}),
            "must be text",
        ),
    ]);
}

#[test]
fn what_a_change_takes_is_checked() {
    let big = "x".repeat(10 * 1024 * 1024 + 1);
    refused(&[
        (
            "fs.write",
            json!({"path": "a", "content": big}),
            "too large",
        ),
        (
            "fs.write",
            json!({"path": "a", "content": "x", "overwrite": true, "append": true}),
            "not both",
        ),
        ("fs.zip", json!({"to": "a.zip"}), "must be a list of 1 to"),
        (
            "fs.zip",
            json!({"paths": [], "to": "a.zip"}),
            "must be a list of 1 to",
        ),
        (
            "fs.zip",
            json!({"paths": [1], "to": "a.zip"}),
            "must be a list of 1 to",
        ),
        (
            "fs.zip",
            json!({"paths": "a", "to": "a.zip"}),
            "must be a list of 1 to",
        ),
        (
            "fs.copy",
            json!({"from": "a", "src": "b", "to": "c"}),
            "They name the same argument",
        ),
        (
            "fs.move",
            json!({"from": "a", "to": "b", "destination": "c"}),
            "They name the same argument",
        ),
        ("fs.edit", json!({"path": "a", "files": []}), "not both"),
        ("fs.edit", json!({"files": [], "edits": []}), "not both"),
        ("fs.edit", json!({}), "needs path and edits, or files."),
        (
            "fs.edit",
            json!({"edits": []}),
            "needs path and edits, or files.",
        ),
        ("fs.edit", json!({"path": "a"}), "a list of 1 to 20 objects"),
        (
            "fs.edit",
            json!({"path": "a", "edits": []}),
            "a list of 1 to 20 objects",
        ),
        (
            "fs.edit",
            json!({"path": "a", "edits": ["x"]}),
            "a list of 1 to 20 objects",
        ),
        (
            "fs.edit",
            json!({"path": "a", "edits": [{"old": "a"}]}),
            "Edit 1 of fs.edit must have exactly the fields old and new.",
        ),
        (
            "fs.edit",
            json!({"path": "a", "edits": [{"old": "a", "new": 1}]}),
            "Edit 1 of fs.edit must have the text fields",
        ),
        (
            "fs.edit",
            json!({"path": "a", "edits": [{"old": "", "new": "b"}]}),
            "The old text of edit 1 of fs.edit is empty",
        ),
        (
            "fs.edit",
            json!({"path": "a", "edits": [{"old": "a", "new": big}]}),
            "too large",
        ),
    ]);
}

#[test]
fn several_files_of_one_edit_are_checked() {
    let one = json!([{"old": "a", "new": "b"}]);
    let big = "x".repeat(6 * 1024 * 1024);
    let half = json!([{"old": "a", "new": big}]);
    refused(&[
        ("fs.edit", json!({"files": "a"}), "files"),
        ("fs.edit", json!({"files": []}), "files"),
        ("fs.edit", json!({"files": [1]}), "files"),
        ("fs.edit", json!({"files": [{"path": "a"}]}), "files"),
        (
            "fs.edit",
            json!({"files": [{"path": "a", "edits": one, "x": 1}]}),
            "files",
        ),
        (
            "fs.edit",
            json!({"files": [{"path": "a", "edits": one}, {"path": "a", "edits": one}]}),
            "listed twice",
        ),
        (
            "fs.edit",
            json!({"files": [{"path": "a", "edits": []}]}),
            "a list of 1 to 20 objects",
        ),
        (
            "fs.edit",
            json!({"files": [{"path": "a", "edits": half}, {"path": "b", "edits": half}]}),
            "too large",
        ),
    ]);
}

#[test]
fn what_the_git_tools_take_is_checked() {
    let mut cases = all(
        "git.diff",
        "is not a commit, branch or tag name",
        vec![
            json!({"path": "a", "commit": "-x"}),
            json!({"path": "a", "commit": "a..b"}),
            json!({"path": "a", "commit": "HEAD:secret"}),
            json!({"path": "a", "commit": "a b"}),
        ],
    );
    cases.extend([
        (
            "git.diff",
            json!({"path": "a", "commit": "HEAD", "staged": true}),
            "staged or commit, not both",
        ),
        ("git.log", json!({"path": "a", "count": 0}), "from 1 to 100"),
        (
            "git.log",
            json!({"path": "a", "count": 101}),
            "from 1 to 100",
        ),
        (
            "git.commit",
            json!({"message": " \n", "paths": ["a"]}),
            "The message of git.commit is empty.",
        ),
        (
            "git.commit",
            json!({"message": "a\u{7}b", "paths": ["a"]}),
            "no control characters",
        ),
        (
            "git.commit",
            json!({"message": "x".repeat(100_000), "paths": ["a"]}),
            "at most",
        ),
        (
            "git.commit",
            json!({"message": "m"}),
            "Argument `paths` of git.commit",
        ),
        (
            "git.commit",
            json!({"message": "m", "paths": []}),
            "Argument `paths` of git.commit",
        ),
        (
            "git.commit",
            json!({"message": "m", "paths": [null]}),
            "Argument `paths` of git.commit",
        ),
    ]);
    refused(&cases);
}

#[test]
fn what_the_engines_tools_take_is_checked() {
    let item = json!({"text": "a", "status": "todo"});
    let shape = "Argument `items` of todo.write";
    let mut cases = all(
        "todo.write",
        shape,
        vec![
            json!({}),
            json!({"items": []}),
            json!({"items": vec![item.clone(); 200]}),
            json!({"items": ["a"]}),
            json!({"items": [{"text": "a"}]}),
            json!({"items": [{"text": "a", "status": "todo", "x": 1}]}),
            json!({"items": [{"text": "a", "status": "later"}]}),
        ],
    );
    cases.extend(all(
        "todo.write",
        "characters on one line",
        vec![
            json!({"items": [{"text": "  ", "status": "todo"}]}),
            json!({"items": [{"text": "a\nb", "status": "todo"}]}),
            json!({"items": [{"text": "a".repeat(301), "status": "todo"}]}),
        ],
    ));
    cases.extend([
        ("plan.submit", json!({"text": "  "}), "must be your plan"),
        (
            "plan.submit",
            json!({"text": "a".repeat(12_001)}),
            "must be your plan",
        ),
        (
            "plan.submit",
            json!({"text": "a\u{1b}[0m"}),
            "control character",
        ),
        (
            "skills.read",
            json!({"name": "a".repeat(65)}),
            "characters on one line",
        ),
        ("proc.stop", json!({"id": "1"}), "is not a process id"),
        ("proc.stop", json!({"id": "p"}), "is not a process id"),
        ("proc.restart", json!({"id": "pé"}), "is not a process id"),
        ("fs.watch.read", json!({"id": "p1"}), "is not a watch id"),
        ("fs.watch.stop", json!({"id": "w"}), "is not a watch id"),
        (
            "proc.read",
            json!({"id": "p1", "tail": 1, "search": "a"}),
            "tail or search, not both",
        ),
        (
            "proc.read",
            json!({"id": "p1", "tail": 1, "line": 1}),
            "tail or line and lines, not both",
        ),
        (
            "proc.read",
            json!({"id": "p1", "tail": 1, "lines": 1}),
            "tail or line and lines, not both",
        ),
        (
            "proc.read",
            json!({"id": "p1", "search": "a", "lines": 1}),
            "not lines",
        ),
        (
            "proc.read",
            json!({"id": "p1", "tail": 1, "wait_secs": 1}),
            "work only when proc.read returns new lines",
        ),
        (
            "proc.read",
            json!({"id": "p1", "line": 1, "until": "a"}),
            "work only when proc.read returns new lines",
        ),
        (
            "proc.read",
            json!({"id": "p1", "until": "a"}),
            "until needs wait_secs",
        ),
        (
            "proc.run",
            json!({"cwd": "."}),
            "needs the argument `program`",
        ),
        (
            "proc.run",
            json!({"program": "p"}),
            "needs the argument `cwd`",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "args": "a"}),
            "must be a list of texts, but it is text.",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "args": ["a", 1]}),
            "Item 2 of `args`",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "args": ["a\u{0}b"]}),
            "zero character",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "args": vec!["a"; 101]}),
            "at most 100 arguments",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "input": true}),
            "input is for a command started with background true",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "background": true, "at_limit": "stop"}),
            "at_limit is for a command in the foreground",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "limit_secs": 90}),
            "limit_secs is for a command started with background true.",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "at_limit": "later"}),
            "must be \"background\" or \"stop\"",
        ),
        (
            "proc.run",
            json!({"program": "p", "cwd": ".", "wait_secs": 0}),
            "from 1 to",
        ),
        ("proc.shell", json!({"command": "   "}), "is empty"),
        (
            "proc.shell",
            json!({"command": "a", "terminal": "a b"}),
            "only letters, digits, _ and -",
        ),
        (
            "proc.shell",
            json!({"command": "a", "shell": "fish"}),
            "must be one of",
        ),
        (
            "proc.shell",
            json!({"command": "a", "at_limit": "later"}),
            "must be \"background\" or \"stop\"",
        ),
        (
            "proc.shell",
            json!({"command": "a", "cwd": 1}),
            "must be text",
        ),
        ("proc.write", json!({"id": "p1"}), "needs `text`"),
        (
            "proc.write",
            json!({"id": "p1", "end": false}),
            "needs `text`",
        ),
        ("proc.write", json!({"id": "p1", "text": 1}), "must be text"),
        (
            "proc.write",
            json!({"id": "p1", "text": "x".repeat(100_000)}),
            "at most",
        ),
    ]);
    refused(&cases);
}

#[test]
fn a_tool_of_another_kind_is_not_taken_for_an_engines_tool() {
    let why = parse_proc_call("fs.stat", &json!({"path": "a"})).unwrap_err();
    assert_eq!(why, "fs.stat is not run by the engine.");
    let why = parse_watch_call("fs.stat", &json!({"path": "a"})).unwrap_err();
    assert_eq!(why, "fs.stat is not a watch tool.");
    assert!(parse_proc_call("proc.list", &Value::Null).is_ok());
    assert!(parse_watch_call("fs.watch.stop", &json!({"id": "w12"})).is_ok());
}

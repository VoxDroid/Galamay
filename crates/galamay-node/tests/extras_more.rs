//! Arguments of the extra tools that are not what the tool takes: each is
//! refused at planning, with what is wrong, and nothing is asked of the user.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{ExtraTools, Verdict};
use serde_json::{Value, json};

#[test]
fn an_argument_the_tool_does_not_take_blocks_the_call_and_says_which_it_takes() {
    let e = Env::new();
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            sqlite: true,
            clipboard: true,
            screen: true,
        })
        .unwrap();
    let db = e.p("a.db");
    let cases: Vec<(&str, Value, &str)> = vec![
        ("sys.info", json!([1]), "must be an object"),
        ("sys.info", json!({"x": 1}), "It takes no arguments."),
        ("clipboard.read", json!({"x": 1}), "It takes no arguments."),
        (
            "sqlite.schema",
            json!({"path": db, "x": 1}),
            "Its arguments are: path, table.",
        ),
        ("sqlite.schema", json!({}), "needs the argument `path`"),
        (
            "sqlite.schema",
            json!({"path": 5}),
            "`path` of sqlite.schema must be text",
        ),
        (
            "sqlite.schema",
            json!({"path": db, "table": 5}),
            "`table` of sqlite.schema must be text",
        ),
        (
            "sqlite.query",
            json!({"path": db}),
            "needs the argument `sql`",
        ),
        ("sqlite.query", json!({"path": db, "sql": " "}), "is empty"),
        (
            "sqlite.query",
            json!({"path": db, "sql": "x".repeat(20_001)}),
            "at most 20,000 characters",
        ),
        (
            "sqlite.query",
            json!({"path": db, "sql": "select 1", "rows": 0}),
            "a whole number from 1 to 500",
        ),
        (
            "sqlite.query",
            json!({"path": db, "sql": "select 1", "offset": -1}),
            "a whole number from 0 to",
        ),
        (
            "sqlite.query",
            json!({"path": db, "sql": "select 1", "offset": "2"}),
            "`offset` of sqlite.query must be a whole number",
        ),
        ("clipboard.write", json!({}), "needs the argument `text`"),
        ("clipboard.write", json!({"text": ""}), "is empty"),
        (
            "clipboard.write",
            json!({"text": "x".repeat(100_001)}),
            "has 100,001 characters; at most 100,000 fit",
        ),
        (
            "screen.capture",
            json!({"target": "screen 17"}),
            "N from 1 to 16",
        ),
        (
            "screen.capture",
            json!({"target": "screen one"}),
            "N from 1 to 16",
        ),
        (
            "screen.capture",
            json!({"target": "My window title"}),
            "The AI cannot name a window",
        ),
        ("screen.capture", json!({"target": 1}), "must be text"),
    ];
    for (tool, args, words) in cases {
        let p = e.plan("t", &[req("c", tool, args.clone())]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
        assert!(p.reason.contains(words), "{tool} {args}: {}", p.reason);
    }
    // No arguments at all is fine where none is needed.
    for tool in ["sys.info", "clipboard.read", "screen.capture"] {
        let p = e.plan("t", &[req("c", tool, Value::Null)]).remove(0);
        assert_ne!(p.verdict, Verdict::Blocked, "{tool}: {}", p.reason);
    }
}

//! `chat.list`, `chat.answer` and `chat.ask` in the node: what is asked for,
//! what is refused and what the engine is handed. No test talks to a chat.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{Approval, Planned, Status, Verdict};
use serde_json::{Value, json};

fn plan(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

#[test]
fn listing_and_reading_need_no_approval_and_asking_always_does() {
    let e = Env::new();
    let p = plan(&e, "chat.list", json!({}));
    assert_eq!(p.verdict, Verdict::Allowed, "{}", p.reason);
    assert_eq!(p.summary, "List the chats that take work");
    let p = plan(&e, "chat.answer", json!({"id": "q1", "wait_secs": 10}));
    assert_eq!(p.verdict, Verdict::Allowed, "{}", p.reason);
    assert_eq!(p.summary, "Read the answer to question q1");
    let p = plan(&e, "chat.ask", json!({"to": "writer", "text": "line one"}));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.always_asks && !p.auto_allow && !p.reversible);
    assert_eq!(p.summary, "Ask writer: 8 characters");
    let sent = p.external.unwrap();
    assert_eq!(sent.arguments, "line one");
    assert!(sent.complete && !sent.read_only);
}

#[test]
fn a_bad_argument_of_a_chat_tool_blocks_the_call_and_says_which() {
    let e = Env::new();
    let long = "n".repeat(33);
    for (tool, args, words) in [
        ("chat.list", json!({"all": true}), "all"),
        ("chat.answer", json!({}), "id"),
        ("chat.answer", json!({"id": ""}), "1 to 32 characters"),
        ("chat.answer", json!({"id": long}), "1 to 32 characters"),
        (
            "chat.answer",
            json!({"id": "q", "wait_secs": 3601}),
            "wait_secs",
        ),
        ("chat.ask", json!({"text": "x"}), "to"),
        ("chat.ask", json!({"to": "w"}), "text"),
        ("chat.ask", json!({"to": "w", "text": " \n "}), "1 to 6,000"),
        (
            "chat.ask",
            json!({"to": "w", "text": "x".repeat(6001)}),
            "1 to 6,000",
        ),
        (
            "chat.ask",
            json!({"to": "w", "text": "\u{202E}".repeat(6000)}),
            "cannot be shown",
        ),
        ("chat.shout", json!({}), "no tool named `chat.shout`"),
    ] {
        let p = plan(&e, tool, args);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.reason);
        assert!(p.reason.contains(words), "{tool}: {}", p.reason);
    }
}

#[test]
fn only_the_engine_runs_a_chat_tool_and_a_question_is_journaled_without_its_text() {
    let e = Env::new();
    for (tool, args) in [
        ("chat.list", json!({})),
        ("chat.ask", json!({"to": "w", "text": "private words"})),
    ] {
        let o = e.run1("t", tool, args);
        assert_eq!(o.status, Status::Blocked, "{tool}: {}", o.body);
        assert!(o.body.contains("engine"), "{}", o.body);
    }
    let r = req("c", "chat.ask", json!({"to": "w", "text": "private words"}));
    e.plan("t", std::slice::from_ref(&r));
    let (o, start) = e
        .node
        .execute_extra("t", &r, &[Approval::allow_once("c")])
        .unwrap();
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let start = start.unwrap();
    assert_eq!(start.tool, "chat.ask");
    let row = e.node.journal("t").unwrap().remove(0);
    assert!(!format!("{row:?}").contains("private words"), "{row:?}");
    let undone = e.node.undo("t", None).unwrap();
    assert_eq!(undone.restored, 0, "{undone:?}");
}

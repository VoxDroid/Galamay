//! The tools that reach another chat, called with an argument they do not
//! take.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::Verdict;
use serde_json::json;

#[test]
fn an_argument_a_chat_tool_does_not_take_blocks_the_call_and_is_named() {
    let e = Env::new();
    for (tool, args) in [
        ("chat.answer", json!({"id": "q1", "extra": 1})),
        ("chat.ask", json!({"to": "c2", "text": "hello", "extra": 1})),
    ] {
        let p = e.plan("t", &[req("c", tool, args)]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}");
        assert!(p.reason.contains("extra"), "{tool}: {}", p.reason);
    }
}

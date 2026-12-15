//! A change to a file that changed since the chat last read it is refused
//! (section 6, "Files that changed since the AI read them"), seen through
//! the engine with two chats.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode};
use serde_json::json;

const SAID: &str = "This file changed after you last read it. Read it again, then make the change.";

fn edit(env: &Env, id: &str, old: &str, new: &str) -> serde_json::Value {
    json!({"id": id, "tool": "fs.edit", "args": {"path": env.at("a.txt"), "edits": [{"old": old, "new": new}]}})
}

#[tokio::test]
async fn one_chats_write_makes_the_other_chats_edit_refuse() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.put("a.txt", "one\ntwo\n");
    let mut c = env.ready(1).await;
    c.chat_ready(2).await;
    let read = json!([{"id": "r", "tool": "fs.read", "args": {"path": env.at("a.txt")}}]);
    c.step(1, 1, read.clone()).await;
    c.step(2, 1, read.clone()).await;
    // Chat 2 changes the file.
    let st = c.step(2, 2, json!([edit(&env, "e", "two", "2")])).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "e"), "ok");
    // Chat 1 is refused, in its results, and nothing is written.
    let st = c.step(1, 2, json!([edit(&env, "e", "one", "1")])).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "e"), "blocked", "{text}");
    assert!(result_of(text, "e").contains(SAID), "{text}");
    assert_eq!(
        std::fs::read_to_string(env.path("a.txt")).unwrap(),
        "one\n2\n"
    );
    // Reading again clears it.
    c.step(1, 3, read).await;
    let st = c.step(1, 4, json!([edit(&env, "e", "one", "1")])).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "e"), "ok");
    assert_eq!(
        std::fs::read_to_string(env.path("a.txt")).unwrap(),
        "1\n2\n"
    );
    // The user's own program changes it while chat 2's edit waits for approval.
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    c.step(
        2,
        3,
        json!([{"id": "r", "tool": "fs.read", "args": {"path": env.at("a.txt")}}]),
    )
    .await;
    c.calls(2, 4, json!([edit(&env, "e", "2", "two")])).await;
    let ap = c.approval(2).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    env.put("a.txt", "1\n2\nadded outside\n");
    c.decide(&task, &["e"], true, "once").await;
    let st = c.send_text(2).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "e"), "blocked", "{text}");
    assert!(result_of(text, "e").contains(SAID), "{text}");
    assert_eq!(
        std::fs::read_to_string(env.path("a.txt")).unwrap(),
        "1\n2\nadded outside\n"
    );
    env.stop().await;
}

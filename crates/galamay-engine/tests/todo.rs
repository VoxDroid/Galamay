//! todo.write and todo.read (section 6): one task list per chat; and git
//! through the engine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::Access;
use serde_json::json;

#[tokio::test]
async fn each_chat_keeps_its_own_task_list() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "w", "tool": "todo.write", "args": {"items": [
                    {"text": "Read the code", "status": "done"},
                    {"text": "Fix the bug", "status": "doing"}
                ]}},
                {"id": "r", "tool": "todo.read"}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "ok", "{text}");
    assert!(
        result_of(text, "r").contains("2. [>] Fix the bug"),
        "{text}"
    );
    c.chat_ready(2).await;
    let st = c
        .step(2, 1, json!([{"id": "r", "tool": "todo.read"}]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(result_of(text, "r").contains("no task list"), "{text}");
    let st = c
        .step(
            2,
            2,
            json!([{"id": "w", "tool": "todo.write", "args": {"items": [{"text": "x", "status": "maybe"}]}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "blocked", "{text}");
    env.stop().await;
}

/// The engine gives the node its git runner (section 6, "Git").
#[tokio::test]
async fn git_status_runs_through_the_engine() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let dir = std::path::PathBuf::from(env.dir());
    let inited = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&dir)
        .status()
        .is_ok_and(|s| s.success());
    if !inited {
        env.stop().await;
        return;
    }
    std::fs::write(dir.join("a.txt"), "x").unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([{"id": "g", "tool": "git.status", "args": {"path": env.dir()}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "g"), "ok", "{text}");
    assert!(result_of(text, "g").contains("?? a.txt"), "{text}");
    env.stop().await;
}

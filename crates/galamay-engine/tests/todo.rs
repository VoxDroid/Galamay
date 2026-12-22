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

/// A worktree through the engine's own runner, which also feeds git its
/// input (the check of which files need a filter).
#[tokio::test]
async fn a_git_worktree_is_made_through_the_engine() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let dir = std::path::PathBuf::from(env.dir());
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&dir)
            .status()
            .is_ok_and(|s| s.success())
    };
    if !git(&["init", "-q"]) {
        env.stop().await;
        return;
    }
    // Enough files that git answers while its input is still being written.
    for i in 0..1_500 {
        let name = format!("a-file-with-a-rather-long-name-{i:05}.txt");
        std::fs::write(dir.join(name), "x").unwrap();
    }
    assert!(git(&["add", "-A"]));
    assert!(git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-q",
        "-m",
        "First",
    ]));
    let mut c = env.ready(1).await;
    // Many starts of git on many files: a busy computer takes its time.
    let long = std::time::Duration::from_secs(180);
    let args = json!({"path": env.dir(), "name": "one"});
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "git.worktree_add", "args": args}]),
    )
    .await;
    let asked = c
        .expect_within(long, "approval", |v| v["type"] == "approval")
        .await;
    let task = asked["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], true, "once").await;
    let st = c
        .expect_within(long, "send_text", |v| v["type"] == "send_text")
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "ok", "{text}");
    assert!(dir.join(".galamay/worktrees/one/.git").is_file());
    c.deliver(&st).await;
    c.calls(
        1,
        2,
        json!([{"id": "d", "tool": "git.worktree_remove", "args": args}]),
    )
    .await;
    let asked = c
        .expect_within(long, "approval", |v| v["type"] == "approval")
        .await;
    let task = asked["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["d"], true, "once").await;
    let st = c
        .expect_within(long, "send_text", |v| v["type"] == "send_text")
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "d"), "ok", "{text}");
    assert!(!dir.join(".galamay/worktrees/one").exists());
    env.stop().await;
}

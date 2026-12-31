//! What the window is told about each call that waits, beside its preview:
//! whether it can only be allowed once, and how many later changes of the
//! reply do not run when it is denied.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, PendingApproval};
use serde_json::{Value, json};

async fn ready_env() -> Env {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    std::fs::write(env.at("d.txt"), "x").unwrap();
    env
}

fn mkdir(env: &Env, id: &str, name: &str) -> Value {
    json!({"id": id, "tool": "fs.mkdir", "args": {"path": env.at(name)}})
}

async fn waiting(env: &Env) -> PendingApproval {
    env.engine()
        .pending_approvals()
        .await
        .unwrap()
        .pop()
        .unwrap()
}

fn listed(p: &PendingApproval) -> Vec<&str> {
    p.calls.iter().map(|c| c.call_id.as_str()).collect()
}

#[tokio::test]
async fn a_denial_counts_the_later_changes_that_the_list_does_not_show() {
    let mut env = ready_env().await;
    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "d", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
            mkdir(&env, "a", "A"),
            {"id": "r", "tool": "fs.list", "args": {"path": env.dir()}},
            mkdir(&env, "b", "B"),
        ]),
    )
    .await;
    c.approval(1).await;
    let p = waiting(&env).await;
    // The mode allowed both folders, and a read is not held back.
    assert_eq!(listed(&p), ["d"]);
    assert_eq!(p.later, [2]);
    assert_eq!(p.every_time, [true]);
    env.stop().await;
}

#[tokio::test]
async fn a_change_that_is_blocked_or_denied_ends_the_count() {
    let mut env = ready_env().await;
    let mut c = env.ready(1).await;
    let outside = tempfile::tempdir().unwrap();
    c.calls(
        1,
        1,
        json!([
            mkdir(&env, "a", "A"),
            mkdir(&env, "b", "B"),
            mkdir(&env, "c", "C"),
            {"id": "x", "tool": "fs.mkdir", "args": {"path": format!("{}/X", outside.path().display())}},
            mkdir(&env, "e", "E"),
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    let p = waiting(&env).await;
    assert_eq!(listed(&p), ["a", "b", "c"]);
    assert_eq!(p.later, [2, 1, 0]);
    assert_eq!(p.every_time, [false, false, false]);
    // A later one allowed on its own is still held back by the first.
    c.decide(&task, &["c"], true, "once").await;
    c.sync().await;
    let p = waiting(&env).await;
    assert_eq!(p.later, [2, 1]);
    // Once "b" is denied, what follows it is skipped whatever "a" gets.
    c.decide(&task, &["b"], false, "once").await;
    c.sync().await;
    let p = waiting(&env).await;
    assert_eq!(listed(&p), ["a"]);
    assert_eq!(p.later, [0]);
    env.stop().await;
}

#[tokio::test]
async fn a_change_listed_behind_a_denied_one_holds_nothing_back_itself() {
    let mut env = ready_env().await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            mkdir(&env, "a", "A"),
            mkdir(&env, "b", "B"),
            mkdir(&env, "c", "C")
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["a"], false, "once").await;
    c.sync().await;
    let p = waiting(&env).await;
    assert_eq!(listed(&p), ["b", "c"]);
    assert_eq!(p.later, [0, 0]);
    env.stop().await;
}

#[tokio::test]
async fn a_change_of_the_folder_notes_can_only_be_allowed_once() {
    let mut env = ready_env().await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "n", "tool": "notes.write", "args": {"path": env.dir(), "content": "Use tabs.\n"}},
            mkdir(&env, "a", "A"),
        ]),
    )
    .await;
    c.approval(1).await;
    let p = waiting(&env).await;
    // Both write, but the engine remembers only the second.
    assert_eq!(p.every_time, [true, false]);
    env.stop().await;
}

//! The chosen model's name from `chat_page`: shown with the chat and the
//! task, said when it changes while a task runs, and the setting that pauses
//! the task then.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::{Client, Env};
use galamay_engine::{Access, EngineEvent, SafetySettings};
use serde_json::{Value, json};

const CHANGED: &str = "The model changed from Alpha to Beta.";

async fn page(c: &mut Client, model: Option<&str>) {
    let chat = c.chat(1);
    let mut m = json!({"type": "chat_page", "tab": 1, "chat": chat, "hidden": false});
    if let Some(model) = model {
        m["model"] = json!(model);
    }
    c.send(m).await;
    c.sync().await;
}

async fn pause_on_change(env: &Env, on: bool) {
    env.engine()
        .set_safety_settings(SafetySettings {
            pause_on_model_change: on,
            ..SafetySettings::default()
        })
        .await
        .unwrap();
}

async fn model_of_chat(env: &Env) -> Option<String> {
    env.engine().chats().await.unwrap()[0].chat.model.clone()
}

/// A task that has run one step and waits for the AI's next reply.
async fn running_task(env: &mut Env) -> Client {
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    page(&mut c, Some("Alpha")).await;
    let dir = env.dir();
    c.step(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": dir}}]),
    )
    .await;
    c.task_state("running").await;
    c
}

async fn nothing_paused(c: &mut Client) {
    let seen: Vec<Value> = c.quiet(Duration::from_millis(300)).await;
    assert!(
        !seen.iter().any(|m| m["state"] == "paused"),
        "paused: {seen:?}"
    );
}

#[tokio::test]
async fn the_model_is_shown_with_the_chat_and_a_report_without_one_keeps_it() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    assert_eq!(model_of_chat(&env).await, None);
    page(&mut c, Some("Alpha")).await;
    assert_eq!(model_of_chat(&env).await.as_deref(), Some("Alpha"));
    page(&mut c, None).await;
    assert_eq!(model_of_chat(&env).await.as_deref(), Some("Alpha"));
    // A name that is not one short line is refused.
    let chat = c.chat(1);
    for bad in ["x".repeat(65), "two\nlines".to_owned(), String::new()] {
        c.send(json!({"type": "chat_page", "tab": 1, "chat": chat, "hidden": false, "model": bad}))
            .await;
        c.error("bad_message").await;
    }
    assert_eq!(model_of_chat(&env).await.as_deref(), Some("Alpha"));
    // A new conversation in the tab has its own.
    c.new_chat(1, "chat1b").await;
    c.sync().await;
    assert_eq!(model_of_chat(&env).await, None);
    env.stop().await;
}

#[tokio::test]
async fn a_change_while_a_task_runs_is_said_and_pauses_only_with_the_setting() {
    let mut env = Env::new().await;
    let mut c = running_task(&mut env).await;
    page(&mut c, Some("Beta")).await;
    env.event(|e| matches!(e, EngineEvent::Warning { message } if message == CHANGED))
        .await;
    // The app's list of chats and the task carry the new name.
    assert_eq!(model_of_chat(&env).await.as_deref(), Some("Beta"));
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live[0].state, galamay_engine::TaskState::Running);
    assert_eq!(live[0].chat.model.as_deref(), Some("Beta"));
    nothing_paused(&mut c).await;
    env.stop().await;
}

#[tokio::test]
async fn an_idle_task_pauses_at_once_and_goes_on_with_continue() {
    let mut env = Env::new().await;
    pause_on_change(&env, true).await;
    let mut c = running_task(&mut env).await;
    // The same name again is no change.
    page(&mut c, Some("Alpha")).await;
    nothing_paused(&mut c).await;
    let chat = c.chat(1);
    c.send(json!({"type": "chat_page", "tab": 1, "chat": chat, "hidden": false, "model": "Beta"}))
        .await;
    let paused = c.task_state("paused").await;
    assert_eq!(paused["reason"], CHANGED);
    // Calls of the AI's next reply do not run.
    let dir = env.dir();
    c.calls(
        1,
        2,
        json!([{"id": "l2", "tool": "fs.list", "args": {"path": dir}}]),
    )
    .await;
    c.none_of("send_text").await;
    c.send(json!({"type": "resume", "task": paused["task"]}))
        .await;
    c.task_state("running").await;
    env.stop().await;
}

#[tokio::test]
async fn a_step_in_progress_is_finished_before_the_pause() {
    let mut env = Env::new().await;
    pause_on_change(&env, true).await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    page(&mut c, Some("Alpha")).await;
    let new = env.at("new");
    c.calls(
        1,
        1,
        json!([{"id": "m", "tool": "fs.mkdir", "args": {"path": new}}]),
    )
    .await;
    let approval = c.approval(1).await;
    let task = approval["task"].as_str().unwrap().to_owned();
    let chat = c.chat(1);
    c.send(json!({"type": "chat_page", "tab": 1, "chat": chat, "hidden": false, "model": "Beta"}))
        .await;
    // The request still waits for the user's answer.
    nothing_paused(&mut c).await;
    c.decide(&task, &["m"], true, "once").await;
    let results = c.send_text(1).await;
    c.deliver(&results).await;
    let paused = c.task_state("paused").await;
    assert_eq!(paused["reason"], CHANGED);
    env.stop().await;
}

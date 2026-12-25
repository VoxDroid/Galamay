//! What the engine sends right after `welcome` (section 3, "After
//! welcome"): the extension's view of tasks is made the engine's without
//! the extension asking, and `synced` closes the list. Nothing runs again
//! because of a reconnect.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, TASKS_FILE};
use serde_json::{Value, json};

fn types(msgs: &[Value]) -> Vec<String> {
    msgs.iter()
        .map(|m| m["type"].as_str().unwrap().to_owned())
        .collect()
}

/// A new session on the stored key, and what came after its `welcome`.
async fn reconnect(env: &mut Env) -> (Client, Vec<Value>, Value) {
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c.hello(env.port(), &env.token.unwrap()).await.unwrap();
    let (before, synced) = c.after_welcome().await;
    (c, before, synced)
}

fn two_folders(env: &Env) -> Value {
    json!([
        {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
        {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("B")}},
    ])
}

/// The messages after `welcome` can far outnumber the frames a connection
/// may have waiting (with the default 1,024: 100 ended tasks of 2,000 cards
/// of several kilobytes each already need more). They must all arrive, and
/// `synced` after them; here with a queue of 16 and 30 open tasks, which
/// need 61 frames.
#[tokio::test]
async fn a_history_larger_than_the_send_queue_still_reaches_synced() {
    let limits = galamay_engine::Limits {
        outbound_queue: 16,
        ..galamay_engine::Limits::default()
    };
    let mut env = Env::with(galamay_engine::NodeOptions::default(), limits).await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.session().await;
    let tabs: Vec<i64> = (1..=30).collect();
    for &tab in &tabs {
        c.chat_ready(tab).await;
        c.step(
            tab,
            1,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    }
    c.sync().await;
    c.close().await;

    let (_c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 30);
    let t = types(&before);
    assert_eq!(t.iter().filter(|x| *x == "task_state").count(), 30, "{t:?}");
    assert_eq!(t.iter().filter(|x| *x == "cards").count(), 30, "{t:?}");
    env.stop().await;
}

#[tokio::test]
async fn a_fresh_data_folder_sends_only_synced() {
    let mut env = Env::new().await;
    env.pair().await;
    let (_c, before, synced) = reconnect(&mut env).await;
    assert!(before.is_empty(), "{before:?}");
    assert_eq!(synced["tasks"], 0);
    env.stop().await;
}

#[tokio::test]
async fn a_reconnect_offers_only_the_undecided_calls_again_and_runs_nothing() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(1, 1, two_folders(&env)).await;
    let first = c.approval(1).await;
    let task = first["task"].as_str().unwrap().to_owned();
    let p2 = first["calls"][1]["preview"].clone();
    c.decide(&task, &["c1"], true, "once").await;
    c.sync().await;
    c.close().await;

    let (mut c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 1);
    assert_eq!(
        types(&before),
        ["task_state", "cards", "approval"],
        "{before:?}"
    );
    assert_eq!(before[0]["task"], task.as_str());
    assert_eq!(before[0]["state"], "waiting_approval");
    let cards = before[1]["cards"].as_array().unwrap();
    assert_eq!(cards.len(), 2);
    let ap = &before[2];
    assert_eq!(ap["task"], task.as_str());
    assert_eq!(ap["calls"].as_array().unwrap().len(), 1, "{ap}");
    assert_eq!(ap["calls"][0]["call_id"], "c2");
    assert_eq!(ap["calls"][0]["preview"], p2, "the same preview token");
    assert!(ap.get("part").is_none());
    // Nothing ran on the way, and the tab's `chat_ready` sends none of it
    // again.
    assert!(!env.path("A").exists() && !env.path("B").exists());
    c.chat_ready(1).await;
    c.none_of("approval").await;
    // Deciding the last call runs the step, once.
    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    assert!(env.path("A").is_dir() && env.path("B").is_dir());
    c.deliver(&st).await;
    c.none_of("send_text").await;
    env.stop().await;
}

#[tokio::test]
async fn a_running_task_comes_back_with_its_cards_and_its_text_is_typed_once() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let st = c.send_text(1).await;
    let task = st["task"].as_str().unwrap().to_owned();
    c.close().await;

    let (mut c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 1);
    assert_eq!(types(&before), ["task_state", "cards"], "{before:?}");
    assert_eq!(before[0]["task"], task.as_str());
    assert_eq!(before[0]["state"], "running");
    assert_eq!(before[1]["cards"][0]["status"], "done");
    // The held text goes out again once the tab is back, with its seq.
    c.chat_ready(1).await;
    let again = c.send_text(1).await;
    assert_eq!(again["seq"], st["seq"]);
    c.deliver(&again).await;
    c.none_of("send_text").await;
    env.stop().await;
}

#[tokio::test]
async fn ended_tasks_are_named_with_their_state_and_reason() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(1, 1, two_folders(&env)).await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    // Stopped while the extension is away: it learns it on reconnect.
    c.close().await;
    env.engine().stop_task(&task).await.unwrap();

    let (_c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 1);
    assert_eq!(types(&before), ["task_state", "cards"], "{before:?}");
    assert_eq!(before[0]["state"], "stopped");
    let reason = before[0]["reason"].as_str().unwrap();
    assert!(reason.starts_with("Stopped by the user."), "{reason}");
    // Told again after a new `welcome`, it is no news: the page is left alone.
    assert!(before[0].get("by_user").is_none(), "{}", before[0]);
    assert!(
        before[1]["cards"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["status"] == "failed"),
        "{before:?}"
    );
    assert!(!env.path("A").exists() && !env.path("B").exists());
    env.stop().await;
}

#[tokio::test]
async fn after_an_orderly_restart_the_task_is_stopped_and_its_approval_gone() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(1, 1, two_folders(&env)).await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c1"], true, "once").await;
    c.sync().await;
    env.restart().await;

    let (mut c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 1);
    assert_eq!(types(&before), ["task_state"], "{before:?}");
    assert_eq!(before[0]["task"], task.as_str());
    assert_eq!(before[0]["state"], "stopped");
    assert_eq!(
        before[0]["reason"],
        "Galamay was closed while this task was open."
    );
    // The old approval decides nothing now.
    c.decide(&task, &["c2"], true, "once").await;
    c.error("unknown_task").await;
    assert!(!env.path("A").exists() && !env.path("B").exists());
    env.stop().await;
}

#[tokio::test]
async fn at_most_a_hundred_ended_tasks_are_named_the_newest() {
    let mut env = Env::new().await;
    env.pair().await;
    let mut body = String::new();
    for i in 0..150 {
        let r = json!({"task": format!("t-old{i:03}"), "tab": 1, "goal": "g", "state": "done",
            "started_at": i, "at": i});
        body.push_str(&r.to_string());
        body.push('\n');
    }
    std::fs::write(env.data.path().join(TASKS_FILE), body).unwrap();
    env.restart().await;
    let (_c, before, synced) = reconnect(&mut env).await;
    assert_eq!(synced["tasks"], 100);
    assert_eq!(before.len(), 100);
    assert!(
        before
            .iter()
            .all(|m| m["type"] == "task_state" && m["state"] == "done")
    );
    assert_eq!(before[0]["task"], "t-old149");
    assert_eq!(before[99]["task"], "t-old050");
    env.stop().await;
}

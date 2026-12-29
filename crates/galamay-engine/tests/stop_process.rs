//! `stop_process` (section 3): the side panel stops one program of the chat
//! its tab shows, and nothing else.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode};
use serde_json::{Value, json};

/// The next `processes` of `tab` in which the first entry is as `running`.
async fn listed(c: &mut Client, tab: i64, running: bool) -> Value {
    let found = c
        .expect("processes", |v| {
            v["type"] == "processes" && v["tab"] == tab && v["list"][0]["running"] == running
        })
        .await;
    found["list"][0].clone()
}

async fn refused(c: &mut Client, tab: i64, process: &str, code: &str) {
    let id = c
        .send(json!({"type": "stop_process", "tab": tab, "process": process}))
        .await;
    let answer = c
        .expect(code, |v| v["type"] == "error" && v["re"] == id.as_str())
        .await;
    assert_eq!(answer["code"], code, "{answer}");
}

#[tokio::test]
async fn the_side_panel_stops_only_a_running_process_of_the_tabs_own_chat() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (program, args) = native(
        "cmd",
        &[
            "/c".into(),
            "echo started& ping -n 60 127.0.0.1 >nul".into(),
        ],
    );
    c.step(
        1,
        1,
        json!([{"id": "r", "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 30, "until": "started"
        }}]),
    )
    .await;
    let entry = listed(&mut c, 1, true).await;
    assert_eq!(entry["ended"], Value::Null, "{entry}");
    c.chat_ready(2).await;

    // Another chat's tab, a tab nobody reported, a program's tab, and an id
    // that names nothing: all refused, and the program goes on.
    refused(&mut c, 2, "p1", "not_waiting").await;
    refused(&mut c, 9, "p1", "unknown_tab").await;
    refused(&mut c, -1, "p1", "unknown_tab").await;
    refused(&mut c, 1, "p9", "not_waiting").await;
    assert_eq!(env.engine().processes().await.unwrap()[0].running, true);

    c.send(json!({"type": "stop_process", "tab": 1, "process": "p1"}))
        .await;
    let entry = listed(&mut c, 1, false).await;
    assert_eq!(entry["state"], "stopped by you", "{entry}");
    assert_eq!(entry["ended"], "stopped", "{entry}");
    // It has ended now, so there is nothing to stop.
    refused(&mut c, 1, "p1", "not_waiting").await;
    env.stop().await;
}

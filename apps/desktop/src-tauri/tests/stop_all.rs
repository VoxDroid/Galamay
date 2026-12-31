//! "Stop everything": the programs of tasks that have ended too, and what one
//! failure leaves of the rest.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{Client, Env, WAIT};
use galamay_engine::{Access, ApprovalMode, EngineEvent, TaskState};
use galamay_node::fault;
use serde_json::json;

/// Two commands run in the background for a task that has since ended.
async fn two_programs_of_an_ended_task() -> (Env, Client) {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.core.set_commands(&env.dir(), true).await.unwrap();
    env.core.set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.user(1, "Run them").await;
    let (program, args) = if cfg!(windows) {
        ("cmd", vec!["/c", "ping -n 60 127.0.0.1 >nul"])
    } else {
        ("sh", vec!["-c", "sleep 60"])
    };
    let run = |id: &str| {
        json!({"id": id, "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 1
        }})
    };
    c.calls(1, 1, json!([run("a"), run("b")])).await;
    c.deliver_next(1).await;
    // A reply that asks for nothing ends the task; its programs go on.
    c.send(json!({"type": "assistant_done", "tab": 1, "chat": "chat1", "turn": 2, "text": "Done.", "complete": true}))
        .await;
    env.engine_event(|e| {
        matches!(
            e,
            EngineEvent::Task {
                state: TaskState::Done,
                ..
            }
        )
    })
    .await;
    assert_eq!(env.core.running_processes().await, 2);
    (env, c)
}

async fn none_runs(env: &Env) {
    tokio::time::timeout(WAIT, async {
        while env.core.running_processes().await > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("every program stops");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_whose_task_has_ended_is_stopped_too() {
    let (env, _c) = two_programs_of_an_ended_task().await;
    assert_eq!(env.core.stop_all().await, Ok(()));
    none_runs(&env).await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_cannot_be_stopped_or_listed_is_told_and_the_rest_are_still_tried() {
    let (env, _c) = two_programs_of_an_ended_task().await;
    // The programs cannot be listed: that is not "everything stopped".
    let trap = fault::arm("engine.step", env.data.path(), 0, std::io::ErrorKind::Other);
    assert!(env.core.stop_all().await.is_err());
    assert_eq!(trap.fired(), 1);
    drop(trap);
    // The list comes and every stop fails: each program is tried.
    let trap = fault::arm("engine.step", env.data.path(), 1, std::io::ErrorKind::Other);
    assert!(env.core.stop_all().await.is_err());
    assert_eq!(trap.fired(), 2);
    drop(trap);
    assert_eq!(env.core.stop_all().await, Ok(()));
    none_runs(&env).await;
    env.stop().await;
}

//! The work in hand: one Stop for all of it, the task list of one task, how
//! far History says it came, and the page a program of the AI serves.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::{Client, Env};
use galamay_desktop::error::AppError;
use galamay_desktop::model::HistoryState;
use galamay_engine::{Access, ApprovalMode, TodoCount};
use serde_json::{Value, json};

async fn until(mut f: impl AsyncFnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    while !f().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition never held"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// A command that runs until it is stopped, and says `started` first.
fn waits() -> (&'static str, Vec<&'static str>) {
    if cfg!(windows) {
        ("cmd", vec!["/c", "echo started& ping -n 60 127.0.0.1 >nul"])
    } else {
        ("sh", vec!["-c", "echo started; sleep 60"])
    }
}

/// A chat where nothing asks and commands are on.
async fn open_chat(env: &mut Env) -> Client {
    env.grant(Access::ReadWrite).await;
    env.core.set_commands(&env.dir(), true).await.unwrap();
    env.core.set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.user(1, "Run it").await;
    c
}

#[tokio::test(flavor = "multi_thread")]
async fn one_stop_ends_every_task_and_every_program() {
    let mut env = Env::new().await;
    let mut c = open_chat(&mut env).await;
    let (program, args) = waits();
    c.calls(
        1,
        1,
        json!([{"id": "r", "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 30, "until": "started"
        }}]),
    )
    .await;
    c.deliver_next(1).await;
    // A second chat whose change waits for an answer.
    env.core.set_mode(ApprovalMode::Manual).await.unwrap();
    c.chat_ready(2).await;
    c.user(2, "Write it").await;
    c.calls(
        2,
        1,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}]),
    )
    .await;
    until(async || env.core.waiting().await == 1).await;
    assert_eq!(env.core.running_processes().await, 1);

    env.core.stop_all().await.unwrap();
    until(async || env.core.running_processes().await == 0).await;
    let history = env.core.history().await.unwrap();
    assert_eq!(history.len(), 2);
    for row in &history {
        assert_eq!(row.state, HistoryState::Stopped, "{row:?}");
        assert!(!row.live);
    }
    assert!(env.core.approvals().await.unwrap().is_empty());
    assert!(!env.path("a.txt").exists());
    // With nothing left to stop it does nothing.
    env.core.stop_all().await.unwrap();
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_keeps_its_list_and_its_row_says_how_far_it_came_and_what_can_be_undone() {
    let mut env = Env::new().await;
    let mut c = open_chat(&mut env).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "t", "tool": "todo.write", "args": {"items": [
                {"text": "Write it", "status": "done"},
                {"text": "Check it", "status": "doing"}
            ]}},
            {"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}
        ]),
    )
    .await;
    let results: Value = c.expect("results", |v| v["type"] == "send_text").await;
    let task = results["task"].as_str().unwrap().to_owned();

    let list = env.core.task_todo(&task).await.unwrap().unwrap();
    assert_eq!(list.task.as_deref(), Some(task.as_str()));
    assert_eq!(list.items.len(), 2);
    assert_eq!(env.core.task_todo("none").await.unwrap(), None);
    assert!(matches!(
        env.core.task_todo("no such/task").await,
        Err(AppError::Invalid(_))
    ));
    let row = env.core.history().await.unwrap().remove(0);
    assert_eq!(row.todo, Some(TodoCount { done: 1, total: 2 }));
    assert_eq!(row.undoable, 1);
    env.core.undo(&task, None).await.unwrap();
    let row = env.core.history().await.unwrap().remove(0);
    assert_eq!(row.undoable, 0);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_cannot_be_stopped_does_not_keep_the_others_from_being_tried() {
    let mut env = Env::new().await;
    let mut c = open_chat(&mut env).await;
    let (program, args) = waits();
    let run = |id: &str| {
        json!({"id": id, "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 30, "until": "started"
        }})
    };
    let calls = json!([run("one"), run("two")]);
    c.calls(1, 1, calls).await;
    c.deliver_next(1).await;
    // The task ends, its programs go on.
    c.send(json!({"type": "assistant_done", "tab": 1, "chat": "chat1", "turn": 2, "text": "Done.", "complete": true}))
        .await;
    until(async || {
        let history = env.core.history().await.unwrap();
        history.iter().all(|row| !row.live)
    })
    .await;
    assert_eq!(env.core.running_processes().await, 2);
    // The list of programs cannot be read: that is told.
    let unread =
        galamay_node::fault::arm("engine.step", env.data.path(), 0, std::io::ErrorKind::Other);
    assert!(env.core.stop_all().await.is_err());
    assert_eq!(unread.fired(), 1);
    drop(unread);
    // The list of programs is read, and then each stop fails.
    let armed =
        galamay_node::fault::arm("engine.step", env.data.path(), 1, std::io::ErrorKind::Other);
    assert!(env.core.stop_all().await.is_err());
    assert_eq!(armed.fired(), 2);
    drop(armed);
    env.core.stop_all().await.unwrap();
    until(async || env.core.running_processes().await == 0).await;
    env.stop().await;
}

/// A program that listens on a free port of this computer and prints
/// `port N`.
fn listener() -> (&'static str, [&'static str; 3]) {
    if !cfg!(windows) {
        let script = "import socket,time;l=socket.create_server(('127.0.0.1',0));print('port',l.getsockname()[1],flush=True);time.sleep(120)";
        return ("python3", ["-u", "-c", script]);
    }
    let script = "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();'port '+$l.LocalEndpoint.Port;Start-Sleep 120";
    ("powershell", ["-NoProfile", "-Command", script])
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_port_a_program_of_the_ai_listens_on_has_a_page_to_open() {
    let mut env = Env::new().await;
    let mut c = open_chat(&mut env).await;
    // Another program's port is not the AI's to open.
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let theirs = other.local_addr().unwrap().port();
    let refused = Err(AppError::Changed(
        "No program the AI started listens on that port now.".into(),
    ));
    assert_eq!(env.core.port_address(theirs).await, refused);

    let (program, args) = listener();
    c.calls(
        1,
        1,
        json!([{"id": "r", "tool": "proc.run", "args": {
            "program": program, "args": args, "cwd": env.dir(),
            "background": true, "wait_secs": 60, "until": "port "
        }}]),
    )
    .await;
    c.deliver_next(1).await;
    let mut port = 0;
    until(async || {
        let all = env.core.processes().await.unwrap();
        port = all[0].ports.first().map_or(0, |p| p.port);
        port != 0
    })
    .await;
    assert_eq!(
        env.core.port_address(port).await,
        Ok(format!("http://localhost:{port}/"))
    );
    assert_eq!(env.core.port_address(theirs).await, refused);
    env.core.stop_all().await.unwrap();
    until(async || env.core.running_processes().await == 0).await;
    assert_eq!(env.core.port_address(port).await, refused);
    env.stop().await;
}

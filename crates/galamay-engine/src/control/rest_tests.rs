//! The control server when the engine stops under it, when its own start
//! fails, and when the journal cannot be read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::ErrorKind;

use galamay_protocol::wire::{AdapterState, ApprovalMode, PathStyle};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::tools::{self, Outcome};
use super::*;
use crate::config::Limits;
use crate::core::{ChatInfo, EngineStatus};

struct Rig {
    ctx: Arc<ControlCtx>,
    core: mpsc::Receiver<CoreMsg>,
    dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let (node, _) = Node::open(&data).unwrap();
    let node = Arc::new(node);
    let (pairing, _) = crate::pairing::Pairing::load(&data);
    let (tasks, _) = crate::taskstore::TaskStore::open(&data);
    let (events, _) = tokio::sync::broadcast::channel(8);
    let shared = Arc::new(Shared::new(
        Arc::new(crate::clock::ManualClock::new()),
        Limits::default(),
        1,
        "9.9.9-test".into(),
        pairing,
        tasks,
        events,
    ));
    let (procs, _) = Procs::open(&data, shared.clone(), node.clone(), Some(false));
    let (core_tx, core) = mpsc::channel(8);
    let ctx = Arc::new(ControlCtx::new(
        shared,
        node,
        core_tx,
        procs,
        Arc::new(Mutex::new(ControlSettings {
            allow_send: true,
            ..ControlSettings::default()
        })),
        Arc::default(),
    ));
    Rig { ctx, core, dir }
}

fn status() -> EngineStatus {
    EngineStatus {
        port: 1,
        connected: false,
        ext_version: None,
        paired_origin: None,
        pairing: None,
        other_browser: None,
        pairing_open: false,
        pairing_lock: None,
        open_tasks: 0,
        path_style: PathStyle::Windows,
        mode: ApprovalMode::Manual,
        default_access: Default::default(),
        plans_on: 0,
    }
}

fn chat() -> ChatInfo {
    ChatInfo {
        tab: 1,
        chat: "c".into(),
        site: None,
        site_name: None,
        title: None,
        state: AdapterState::Ready,
        present: true,
        hidden: false,
        mode: None,
        model: None,
        task: None,
        last_user: None,
        last_assistant: None,
    }
}

/// A core that answers the first `answers` requests and then stops
/// answering.
fn core_that_stops(mut core: mpsc::Receiver<CoreMsg>, answers: usize) {
    tokio::spawn(async move {
        let mut left = answers;
        while let Some(msg) = core.recv().await {
            if left == 0 {
                continue;
            }
            left -= 1;
            match msg {
                CoreMsg::Api(Api::Status { reply }) => {
                    let _ = reply.send(status());
                }
                CoreMsg::Api(Api::LiveTasks { reply }) => {
                    let _ = reply.send(Vec::new());
                }
                CoreMsg::Api(Api::Chats { reply }) => {
                    let _ = reply.send(vec![chat()]);
                }
                _ => panic!("not expected"),
            }
        }
    });
}

async fn failure(ctx: &ControlCtx, tool: &str, args: Value) -> String {
    match tools::call(ctx, tool, &args).await {
        Outcome::Failed(why) => why,
        Outcome::Done(v) => panic!("{tool} answered {v}"),
        Outcome::Unknown => panic!("{tool} is unknown"),
    }
}

#[tokio::test]
async fn a_tool_says_that_the_engine_stopped_wherever_it_was() {
    let stopped = "The engine has stopped.";
    for (tool, args, answers) in [
        ("galamay_status", json!({}), 0),
        ("galamay_status", json!({}), 1),
        ("galamay_status", json!({}), 2),
        ("galamay_chats", json!({}), 0),
        ("galamay_probe", json!({"tab": 1}), 0),
        ("galamay_tasks", json!({}), 0),
        ("galamay_task", json!({"task": "t"}), 0),
        ("galamay_chat_read", json!({"tab": 1}), 0),
        ("galamay_chat_mode", json!({"tab": 1, "mode": "chat"}), 1),
    ] {
        let rig = rig();
        core_that_stops(rig.core, answers);
        assert_eq!(
            failure(&rig.ctx, tool, args).await,
            stopped,
            "{tool} {answers}"
        );
    }
    // The core is gone altogether.
    let Rig {
        ctx,
        core,
        dir: _dir,
    } = rig();
    drop(core);
    assert_eq!(failure(&ctx, "galamay_chats", json!({})).await, stopped);
}

#[tokio::test]
async fn a_message_that_never_reached_the_core_does_not_use_up_a_send() {
    let rig = rig();
    // The chat is read twice; the message itself is never taken.
    tokio::spawn({
        let mut core = rig.core;
        async move {
            while let Some(msg) = core.recv().await {
                if let CoreMsg::Api(Api::Chats { reply }) = msg {
                    let _ = reply.send(vec![chat()]);
                }
            }
        }
    });
    for _ in 0..2 {
        let why = failure(
            &rig.ctx,
            "galamay_chat_send",
            json!({"tab": 1, "text": "hi"}),
        )
        .await;
        assert_eq!(why, "The engine has stopped.");
    }
}

#[tokio::test]
async fn work_that_broke_off_and_a_journal_that_cannot_be_read_are_said() {
    assert_eq!(
        tools::blocking(|| panic!("it broke off")).await,
        Err::<(), _>("The engine stopped.".to_owned())
    );
    let rig = rig();
    let data = rig.ctx.node.data_dir().unwrap();
    let _armed = galamay_node::fault::arm("control.journal", Path::new(&data), 0, ErrorKind::Other);
    let why = failure(&rig.ctx, "galamay_history", json!({})).await;
    assert!(why.contains("journal could not be read"), "{why}");
}

/// One request to the running server.
async fn post(endpoint: &ControlEndpoint, body: Value) -> String {
    let address = endpoint.url.strip_prefix("http://").unwrap();
    let address = address.strip_suffix("/mcp").unwrap();
    let body = body.to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        endpoint.token,
        body.len()
    );
    let mut sock = TcpStream::connect(address).await.unwrap();
    sock.write_all(request.as_bytes()).await.unwrap();
    let mut said = String::new();
    sock.read_to_string(&mut said).await.unwrap();
    said
}

#[tokio::test]
async fn the_server_starts_once_and_says_why_it_cannot() {
    let rig = rig();
    let dir = rig.dir.path().join("data");
    let control = Control::new(rig.ctx.clone(), dir.clone());
    for (point, said) in [
        ("control.listen", "could not listen"),
        ("control.token", "control.token"),
    ] {
        let _armed = galamay_node::fault::arm(point, &dir, 0, ErrorKind::Other);
        let why = control.apply(true).await.unwrap_err().to_string();
        assert!(why.contains(said), "{why}");
        assert!(control.endpoint().is_none());
    }

    control.apply(false).await.unwrap();
    control.apply(true).await.unwrap();
    let first = control.endpoint().unwrap();
    control.apply(true).await.unwrap();
    assert_eq!(control.endpoint().unwrap().token, first.token);

    // A call without arguments has none.
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "galamay_processes"}});
    let said = post(&first, call).await;
    assert!(said.starts_with("HTTP/1.1 200"), "{said}");
    assert!(said.contains("\"content\""), "{said}");
    control.stop().await;
    assert!(control.endpoint().is_none());
}

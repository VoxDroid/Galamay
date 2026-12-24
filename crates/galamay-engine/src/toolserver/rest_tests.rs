//! Calls whose connection ends, requests taken back with an unusable id, and
//! a port that cannot be kept.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use tokio::sync::{mpsc, watch};

use super::*;
use crate::config::Limits;
use crate::core::Answer;

fn state() -> (ServerState, mpsc::Receiver<CoreMsg>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (pairing, _) = crate::pairing::Pairing::load(dir.path());
    let (tasks, _) = crate::taskstore::TaskStore::open(dir.path());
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
    let (core_tx, core_rx) = mpsc::channel(8);
    let gate = Arc::new(Gate::new(
        shared.clone(),
        1,
        "0".repeat(64),
        ("tool server", "tools"),
        &[Method::POST],
        MAX_IN_FLIGHT,
    ));
    let state = ServerState {
        shared,
        core_tx,
        gate,
        held: Mutex::default(),
    };
    (state, core_rx, dir)
}

#[tokio::test]
async fn a_call_whose_connection_ends_is_said_to_have_ended() {
    let (state, core_rx, _dir) = state();
    let (answer_tx, answer_rx) = watch::channel::<Option<Answer>>(None);
    drop(answer_tx);
    let (text, failed) = wait(&state, "s", "c".into(), answer_rx).await;
    assert_eq!(text, "This connection ended before the call did.");
    assert!(failed);
    drop(core_rx);
}

#[tokio::test]
async fn only_a_request_with_a_text_or_number_id_is_taken_back() {
    let (state, mut core_rx, _dir) = state();
    for params in [
        json!({}),
        json!({"requestId": {}}),
        json!({"requestId": null}),
    ] {
        cancel(&state, "s".into(), &params).await;
        assert!(core_rx.try_recv().is_err(), "{params}");
    }
    let take = async {
        let Some(CoreMsg::Api(Api::Program(ProgramRequest::Cancel { request, reply, .. }))) =
            core_rx.recv().await
        else {
            panic!("nothing was taken back");
        };
        let _ = reply.send(());
        request
    };
    let params = json!({"requestId": 7});
    let ((), request) = tokio::join!(cancel(&state, "s".into(), &params), take);
    assert_eq!(request, json!(7));
}

#[tokio::test]
async fn with_no_core_left_a_connection_is_not_seen() {
    let (state, core_rx, _dir) = state();
    drop(core_rx);
    assert!(!seen(&state, "s").await);
    let answered: Option<bool> = state
        .ask(|reply| ProgramRequest::Seen {
            session: "s".into(),
            reply,
        })
        .await;
    assert_eq!(answered, None);
}

#[tokio::test]
async fn a_call_of_a_connection_the_core_does_not_know_is_told_so() {
    let (state, mut core_rx, _dir) = state();
    // The connection is there when it is looked up and gone when the call
    // reaches the core.
    let answer = async {
        let Some(CoreMsg::Api(Api::Program(ProgramRequest::Switches { reply, .. }))) =
            core_rx.recv().await
        else {
            panic!("the switches were not asked for");
        };
        let _ = reply.send(Some(catalogue::Switches {
            commands_on: false,
            web_on: false,
            mine: Vec::new(),
        }));
        let Some(CoreMsg::Api(Api::Program(ProgramRequest::Wait { reply, .. }))) =
            core_rx.recv().await
        else {
            panic!("nothing was asked for");
        };
        let _ = reply.send(Started::NoSession);
    };
    let params = json!({"name": "galamay_wait", "arguments": {"id": "c1"}});
    let asked = rpc(&state, 0, "s".into(), json!(1), "tools/call", &params);
    let (reply, ()) = tokio::join!(asked, answer);
    assert_eq!(reply.status(), unknown_session().status());
}

#[tokio::test]
async fn a_request_named_by_a_text_is_taken_back() {
    let (state, mut core_rx, _dir) = state();
    let take = async {
        let Some(CoreMsg::Api(Api::Program(ProgramRequest::Cancel { request, reply, .. }))) =
            core_rx.recv().await
        else {
            panic!("nothing was taken back");
        };
        let _ = reply.send(());
        request
    };
    let params = json!({"requestId": "seven"});
    let ((), request) = tokio::join!(cancel(&state, "s".into(), &params), take);
    assert_eq!(request, json!("seven"));
}

#[test]
fn a_connection_keeps_its_count_until_its_last_request_is_answered() {
    let (state, _core_rx, _dir) = state();
    let count = || lock(&state.held).get("s").copied();
    let first = state.hold("s").unwrap();
    let second = state.hold("s").unwrap();
    assert_eq!(count(), Some(2));
    drop(first);
    assert_eq!(count(), Some(1));
    drop(second);
    assert_eq!(count(), None);
}

fn tool_server(dir: &Path) -> (ToolServer, mpsc::Receiver<CoreMsg>) {
    let (state, core_rx, _made) = state();
    let server = ToolServer::new(state.shared, state.core_tx, dir.to_path_buf());
    (server, core_rx)
}

/// A core that says yes to closing every program.
fn closing(mut core: mpsc::Receiver<CoreMsg>) {
    tokio::spawn(async move {
        while let Some(msg) = core.recv().await {
            if let CoreMsg::Api(Api::Program(ProgramRequest::CloseAll { reply, .. })) = msg {
                let _ = reply.send(());
            }
        }
    });
}

#[tokio::test]
async fn a_token_that_cannot_be_made_or_kept_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let (server, _core_rx) = tool_server(dir.path());
    server.new_token().await.unwrap();
    let first = server.token().await.unwrap();
    server.new_token().await.unwrap();
    assert_ne!(server.token().await.unwrap(), first);

    let armed =
        galamay_node::fault::arm("toolserver.token", dir.path(), 0, std::io::ErrorKind::Other);
    let why = server.new_token().await.unwrap_err().to_string();
    assert!(why.contains("toolserver.token"), "{why}");
    drop(armed);

    let tmp = dir.path().join(format!("{TOOL_SERVER_TOKEN_FILE}.tmp"));
    std::fs::create_dir(tmp).unwrap();
    let why = server.new_token().await.unwrap_err().to_string();
    assert!(why.contains("the token could not be saved"), "{why}");
}

#[tokio::test]
async fn a_server_that_cannot_listen_or_keep_its_port_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let (server, core_rx) = tool_server(dir.path());
    closing(core_rx);
    let arm = || {
        galamay_node::fault::arm(
            "toolserver.listen",
            dir.path(),
            0,
            std::io::ErrorKind::AddrInUse,
        )
    };
    let armed = arm();
    let status = server.set_enabled(true).await.unwrap();
    let why = status.problem.unwrap();
    assert!(why.contains("it could not listen"), "{why}");
    assert!(!status.port_taken);
    drop(armed);

    // Once a port is kept, the same failure is about that port.
    server.set_enabled(false).await.unwrap();
    assert!(server.set_enabled(true).await.unwrap().problem.is_none());
    server.set_enabled(false).await.unwrap();
    let armed = arm();
    let status = server.set_enabled(true).await.unwrap();
    assert!(status.port_taken);
    assert!(status.problem.unwrap().starts_with("Port "));
    drop(armed);

    // The port picked at the first start cannot be written down.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(TOOL_SERVER_SETTINGS_FILE),
        r#"{"enabled": true}"#,
    )
    .unwrap();
    let tmp = dir.path().join(format!("{TOOL_SERVER_SETTINGS_FILE}.tmp"));
    std::fs::create_dir(tmp).unwrap();
    let (server, _core_rx) = tool_server(dir.path());
    let why = server.start_if_enabled().await.unwrap();
    assert!(why.contains("settings could not be saved"), "{why}");
}

#[tokio::test]
async fn a_server_is_switched_off_although_the_core_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let (server, core_rx) = tool_server(dir.path());
    assert!(server.set_enabled(true).await.unwrap().url.is_some());
    drop(core_rx);
    let status = server.set_enabled(false).await.unwrap();
    assert!(status.url.is_none() && status.problem.is_none());
}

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

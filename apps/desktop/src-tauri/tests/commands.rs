//! The command layer against a real engine over a temporary data folder,
//! with a real WebSocket client playing the extension.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::Duration;

use common::{Client, Env, ORIGIN, core_at, fwd};
use galamay_desktop::error::AppError;
use galamay_desktop::model::{
    ControlStatus, DecideInput, EngineView, FailureKind, HistoryState, ShownCall, UiEvent,
};
use galamay_desktop::store::{CloseWindow, OLD_TASKS_FILE};
use galamay_engine::{
    Access, ApprovalMode, CONTROL_FILE, CONTROL_SETTINGS_FILE, CallPreview, ControlSettings,
    EngineEvent, PAIRING_FILE, PairingClosedCause, PathStyle, Remember, Risk, SAFETY_SETTINGS_FILE,
    SafetySettings, StepStatus, TASKS_FILE, TOOL_SERVER_TOKEN_FILE, TaskState, USER_FILE_MAX_CHARS,
    WORKSTYLE_SETTINGS_FILE, WorkStyleSettings,
};
use serde_json::json;
use tokio::sync::broadcast;

/// What the window sends for calls it showed: the call id, the preview
/// token and the risk of each.
fn shown(calls: &[CallPreview]) -> Vec<ShownCall> {
    calls
        .iter()
        .map(|c| ShownCall {
            call_id: c.call_id.clone(),
            preview: c.preview.to_text(),
            risk: c.risk,
            effects: c
                .effects
                .iter()
                .map(|e| serde_json::to_value(e).unwrap())
                .collect(),
            contents: c
                .contents
                .as_ref()
                .map(|x| serde_json::to_value(x).unwrap()),
        })
        .collect()
}

fn input(task: &str, calls: Vec<CallPreview>, allow: bool) -> DecideInput {
    DecideInput {
        task: task.to_owned(),
        calls: shown(&calls),
        allow,
        remember: Remember::Once,
    }
}

/// A session with tab 1 ready and a goal typed.
async fn chat(env: &mut Env, goal: &str) -> Client {
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.user(1, goal).await;
    c
}

async fn pending(env: &Env, task: &str) -> Vec<CallPreview> {
    env.core
        .approvals()
        .await
        .unwrap()
        .into_iter()
        .find(|p| p.task == task)
        .map(|p| p.calls)
        .unwrap_or_default()
}

/// Waits until `f` holds, polling.
async fn until(mut f: impl AsyncFnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !f().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition never held"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn first_start_shows_an_empty_unpaired_app() {
    let env = Env::new().await;
    let s = env.core.snapshot().await;
    assert_eq!(s.engine, EngineView::Running);
    let status = s.status.unwrap();
    assert!(status.port > 0);
    assert!(!status.connected);
    assert!(status.paired_origin.is_none());
    assert!(status.pairing.is_none());
    assert!(s.scopes.is_empty());
    assert!(s.approvals.is_empty());
    assert!(s.history.is_empty());
    assert!(s.recovery.steps.is_empty());
    assert_eq!(s.close_window, CloseWindow::Ask);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_data_folder_that_is_a_file_fails_with_a_plain_reason_and_can_be_retried() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("data");
    std::fs::write(&path, b"not a folder").unwrap();
    let core = core_at(&path);
    let err = core.start().await.unwrap_err();
    assert!(matches!(err, AppError::EngineDown(_)));
    match core.engine_view().await {
        EngineView::Failed { kind, message, .. } => {
            assert_eq!(kind, FailureKind::DataFolder);
            assert!(message.contains("data folder"), "{message}");
            assert!(message.contains("Try again"), "{message}");
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    // Commands answer that the engine is not running.
    assert!(matches!(core.status().await, Err(AppError::EngineDown(_))));
    assert!(matches!(
        core.add_folder(if cfg!(windows) { "C:/x" } else { "/x" }, Access::Read)
            .await,
        Err(AppError::EngineDown(_))
    ));
    // The user fixes it and presses Try again.
    std::fs::remove_file(&path).unwrap();
    core.start().await.unwrap();
    assert_eq!(core.engine_view().await, EngineView::Running);
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_fails_with_a_plain_reason() {
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let d = tempfile::tempdir().unwrap();
    let core = galamay_desktop::core::AppCore::new(
        d.path(),
        galamay_desktop::core::CoreOptions {
            port: Some(port),
            ..Default::default()
        },
    );
    assert!(core.start().await.is_err());
    match core.engine_view().await {
        EngineView::Failed { kind, message, .. } => {
            assert_eq!(kind, FailureKind::Ports);
            assert!(message.contains(&port.to_string()), "{message}");
        }
        other => panic!("expected a failure, got {other:?}"),
    }
    drop(taken);
    core.start().await.unwrap();
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_copy_on_the_same_data_folder_is_told_so() {
    let env = Env::new().await;
    let second = core_at(env.data.path());
    assert!(second.start().await.is_err());
    match second.engine_view().await {
        EngineView::Failed { kind, .. } => assert_eq!(kind, FailureKind::InUse),
        other => panic!("expected a failure, got {other:?}"),
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_releases_the_data_folder_and_is_idempotent() {
    let env = Env::new().await;
    let dir = env.data.path().to_owned();
    env.core.shutdown().await;
    env.core.shutdown().await;
    assert_eq!(env.core.engine_view().await, EngineView::Stopped);
    // Quitting is final: the core does not start again.
    assert!(env.core.start().await.is_err());
    let again = core_at(&dir);
    again.start().await.unwrap();
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_shows_the_code_until_the_extension_pairs_then_unpair_forgets_it() {
    let mut env = Env::new().await;
    let view = env.core.start_pairing().await.unwrap();
    assert_eq!(view.code.len(), 6);
    assert!(view.code.chars().all(|c| c.is_ascii_digit()));
    assert!(view.expires_in_ms <= 120_000 && view.expires_in_ms > 100_000);
    let status = env.core.status().await.unwrap();
    assert_eq!(status.pairing.unwrap().code, view.code);

    let port = env.port().await;
    let mut c = Client::connect(port).await;
    c.pair(port, &view.code).await;
    env.engine_event(|e| matches!(e, EngineEvent::Paired { .. }))
        .await;
    let status = env.core.status().await.unwrap();
    assert!(status.pairing.is_none(), "the used code is gone");
    assert_eq!(status.paired_origin.as_deref(), Some(common::ORIGIN));

    assert!(env.core.unpair().await.unwrap());
    let status = env.core.status().await.unwrap();
    assert!(status.paired_origin.is_none());
    assert!(!env.core.unpair().await.unwrap(), "nothing left to unpair");
    env.stop().await;
}

/// The pairing events the window has been sent so far, in order.
fn pairing_events(env: &mut Env) -> Vec<String> {
    let mut seen = Vec::new();
    loop {
        match env.events.try_recv() {
            Ok(UiEvent::Engine {
                event: EngineEvent::Paired { origin },
            }) => seen.push(format!("paired {origin}")),
            Ok(UiEvent::Engine {
                event: EngineEvent::PairingClosed { cause, .. },
            }) => seen.push(format!("closed {cause:?}")),
            Ok(_) | Err(broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => return seen,
        }
    }
}

/// A right tag only makes the pairing pending: the window keeps showing the
/// code and no pairing until the first session confirms the key, and then
/// hears `paired` right before the code ends as `paired`.
#[tokio::test(flavor = "multi_thread")]
async fn a_good_pairing_is_shown_only_once_its_first_session_confirms_it() {
    let mut env = Env::new().await;
    let view = env.core.start_pairing().await.unwrap();
    let port = env.port().await;
    let _ = pairing_events(&mut env);
    let mut c = Client::connect(port).await;
    let key = c.pair_exchange(port, &view.code).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(pairing_events(&mut env), Vec::<String>::new());
    let status = env.core.status().await.unwrap();
    assert!(
        status.paired_origin.is_none(),
        "not paired before the session"
    );
    assert_eq!(status.pairing.map(|p| p.code), Some(view.code.clone()));

    c.hello(port, &key).await;
    until(async || env.core.status().await.unwrap().pairing.is_none()).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        pairing_events(&mut env),
        [format!("paired {ORIGIN}"), "closed Paired".to_owned()]
    );
    let status = env.core.status().await.unwrap();
    assert_eq!(status.paired_origin.as_deref(), Some(ORIGIN));
    env.stop().await;
}

/// A pairing dropped before its first session ends the code as
/// `unfinished`; the earlier pairing stays shown and keeps working.
#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_dropped_before_its_first_session_keeps_the_earlier_one() {
    let mut env = Env::new().await;
    let old = env.pair().await;
    let view = env.core.start_pairing().await.unwrap();
    let port = env.port().await;
    let _ = pairing_events(&mut env);
    let mut c = Client::connect(port).await;
    let new = c.pair_exchange(port, &view.code).await;
    assert_ne!(new, old);
    drop(c);
    let EngineEvent::PairingClosed { cause, reason } = env
        .engine_event(|e| matches!(e, EngineEvent::PairingClosed { .. }))
        .await
    else {
        unreachable!()
    };
    assert_eq!(cause, PairingClosedCause::Unfinished);
    assert!(!reason.is_empty());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        pairing_events(&mut env),
        Vec::<String>::new(),
        "no paired event"
    );
    let status = env.core.status().await.unwrap();
    assert_eq!(status.paired_origin.as_deref(), Some(ORIGIN));
    assert!(status.pairing.is_none(), "the code is gone");

    // The earlier key still opens a session; the dropped one does not.
    let mut c = Client::connect(port).await;
    c.hello(port, &old).await;
    let mut c = Client::connect(port).await;
    let ne = common::nonce();
    let id = c
        .send(json!({"type": "hello", "nonce": common::b64(&ne), "ext_version": "1.2.3"}))
        .await;
    let ch = c.answer_to(&id).await;
    assert_eq!(ch["type"], "challenge", "{ch}");
    assert!(!galamay_protocol::auth::verify(
        &new,
        galamay_protocol::auth::Label::LinkEngine,
        port,
        &ne,
        &galamay_protocol::auth::decode_b64(ch["nonce"].as_str().unwrap()).unwrap(),
        &galamay_protocol::auth::decode_b64(ch["proof"].as_str().unwrap()).unwrap(),
    ));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_pairing_voids_the_code() {
    let mut env = Env::new().await;
    let view = env.core.start_pairing().await.unwrap();
    assert!(env.core.cancel_pairing().await.unwrap());
    assert!(env.core.status().await.unwrap().pairing.is_none());
    let _ = view;
    let mut c = Client::connect(env.port().await).await;
    let nonce = galamay_protocol::auth::encode_b64(&common::nonce());
    let id = c.send(json!({"type": "pair", "nonce": nonce})).await;
    let e = c.answer_to(&id).await;
    assert_eq!(e["type"], "error");
    assert_eq!(e["code"], "pairing_closed");
    let EngineEvent::PairingClosed { cause, .. } = env
        .engine_event(|e| matches!(e, EngineEvent::PairingClosed { .. }))
        .await
    else {
        unreachable!()
    };
    assert_eq!(cause, PairingClosedCause::Cancelled);
    env.stop().await;
}

/// Five exchanges that were started and never finished use up the code
/// (protocol section 2, "Attempts"): the engine reports it as soon as the
/// last of them ends, with the cause `attempts`, and the code leaves the
/// window at once, without any further try.
#[tokio::test(flavor = "multi_thread")]
async fn five_unfinished_pairings_void_the_code() {
    let mut env = Env::new().await;
    let view = env.core.start_pairing().await.unwrap();
    let port = env.port().await;
    let begun = std::time::Instant::now();
    for _ in 0..5 {
        let mut c = Client::connect(port).await;
        let _ = c.pair_to_reply(port, &view.code).await;
        drop(c);
    }
    let EngineEvent::PairingClosed { reason, cause, .. } = env
        .engine_event(|e| matches!(e, EngineEvent::PairingClosed { .. }))
        .await
    else {
        unreachable!()
    };
    assert_eq!(cause, PairingClosedCause::Attempts);
    assert!(!reason.is_empty());
    assert!(env.core.status().await.unwrap().pairing.is_none());
    assert!(
        begun.elapsed() < Duration::from_secs(12),
        "{:?}",
        begun.elapsed()
    );
    // A later try finds pairing closed.
    let mut c = Client::connect(port).await;
    let nonce = galamay_protocol::auth::encode_b64(&common::nonce());
    let id = c.send(json!({"type": "pair", "nonce": nonce})).await;
    let e = c.answer_to(&id).await;
    assert_eq!(e["code"], "pairing_closed", "{e}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rapid_unpair_clicks_unpair_once() {
    let mut env = Env::new().await;
    env.pair().await;
    let core = env.core.clone();
    let results = futures_util::future::join_all((0..5).map(|_| {
        let core = core.clone();
        async move { core.unpair().await }
    }))
    .await;
    let unpaired = results.iter().filter(|r| matches!(r, Ok(true))).count();
    assert_eq!(unpaired, 1, "{results:?}");
    assert!(
        results
            .iter()
            .all(|r| matches!(r, Ok(_) | Err(AppError::Busy(_))))
    );
    assert!(env.core.status().await.unwrap().paired_origin.is_none());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_are_granted_changed_and_removed() {
    let env = Env::new().await;
    let s = env.core.add_folder(&env.dir(), Access::Read).await.unwrap();
    assert_eq!(s.access, Access::Read);
    let scopes = env.core.scopes().await.unwrap();
    assert_eq!(scopes.len(), 1);
    assert!(scopes[0].exists);
    let path = scopes[0].path.clone();

    let s = env
        .core
        .set_folder_access(&path, Access::ReadWrite)
        .await
        .unwrap();
    assert_eq!(s.access, Access::ReadWrite);
    let scopes = env.core.scopes().await.unwrap();
    assert_eq!(
        scopes.len(),
        1,
        "changing access does not add a second grant"
    );
    assert_eq!(scopes[0].access, Access::ReadWrite);

    let before = env.core.folder_removal(&path).await.unwrap();
    assert_eq!(before.changes.len(), 1);
    assert!(!before.message.is_empty());
    assert_eq!(
        env.core.scopes().await.unwrap().len(),
        1,
        "asking changes nothing"
    );
    let report = env.core.remove_folder(&path).await.unwrap();
    assert_eq!(report.changes.len(), 1);
    assert!(!report.message.is_empty());
    assert!(env.core.scopes().await.unwrap().is_empty());
    assert!(matches!(
        env.core.remove_folder(&path).await,
        Err(AppError::Changed(_))
    ));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn folder_input_is_checked() {
    let env = Env::new().await;
    for bad in ["", "   ", "relative/path", "C:/a\nC:/b", "C:/a\u{0}"] {
        assert!(
            matches!(
                env.core.add_folder(bad, Access::Read).await,
                Err(AppError::Invalid(_))
            ),
            "{bad:?}"
        );
    }
    let long = format!("C:/{}", "a".repeat(40_000));
    assert!(matches!(
        env.core.add_folder(&long, Access::Read).await,
        Err(AppError::Invalid(_))
    ));
    // A folder that does not exist, a file, a sensitive place: refused by
    // the engine with its reason.
    let missing = env.at("nope");
    assert!(matches!(
        env.core.add_folder(&missing, Access::Read).await,
        Err(AppError::Refused(_))
    ));
    std::fs::write(env.path("f.txt"), "x").unwrap();
    assert!(matches!(
        env.core.add_folder(&env.at("f.txt"), Access::Read).await,
        Err(AppError::Refused(_))
    ));
    std::fs::create_dir(env.path(".ssh")).unwrap();
    assert!(matches!(
        env.core.add_folder(&env.at(".ssh"), Access::Read).await,
        Err(AppError::Refused(_))
    ));
    // Its own data folder cannot be granted.
    assert!(matches!(
        env.core
            .add_folder(&fwd(env.data.path()), Access::ReadWrite)
            .await,
        Err(AppError::Refused(_))
    ));
    // Only listed folders can be changed or removed.
    assert!(matches!(
        env.core.set_folder_access(&env.dir(), Access::Read).await,
        Err(AppError::Changed(_))
    ));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_disappears_is_shown_missing_and_can_be_removed() {
    let env = Env::new().await;
    let sub = env.path("granted");
    std::fs::create_dir(&sub).unwrap();
    env.core
        .add_folder(&fwd(&sub), Access::ReadWrite)
        .await
        .unwrap();
    let path = env.core.scopes().await.unwrap()[0].path.clone();
    std::fs::remove_dir(&sub).unwrap();
    let scopes = env.core.scopes().await.unwrap();
    assert!(!scopes[0].exists);
    assert!(matches!(
        env.core.set_folder_access(&path, Access::Read).await,
        Err(AppError::Refused(_))
    ));
    assert_eq!(
        env.core.remove_folder(&path).await.unwrap().changes.len(),
        1
    );
    assert!(env.core.scopes().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_allowed_write_changes_the_file_shows_in_history_and_undoes_byte_for_byte() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let original: Vec<u8> = (0u8..=255).chain(b"\r\nend\n".iter().copied()).collect();
    std::fs::write(env.path("notes.txt"), &original).unwrap();
    let mut c = chat(&mut env, "Tidy my notes <script>alert(1)</script>").await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.write", "args": {"path": env.at("notes.txt"), "content": "tidied", "overwrite": true}},
            {"id": "c2", "tool": "fs.write", "args": {"path": env.at("new.txt"), "content": "new file"}}
        ]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    assert_eq!(calls.len(), 2);
    env.core.decide(input(&task, calls, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || std::fs::read(env.path("new.txt")).is_ok()).await;
    assert_eq!(std::fs::read(env.path("notes.txt")).unwrap(), b"tidied");

    let history = env.core.history().await.unwrap();
    let row = history.iter().find(|h| h.task == task).unwrap();
    assert_eq!(
        row.goal.as_deref(),
        Some("Tidy my notes <script>alert(1)</script>")
    );
    assert_eq!(row.done, 2);
    let journal = env.core.journal(&task).await.unwrap();
    assert_eq!(journal.len(), 2);
    assert!(journal.iter().all(|j| j.status == StepStatus::Done));

    let out = env.core.undo(&task, None).await.unwrap();
    assert_eq!(out.report.restored, 2);
    assert!(out.report.failed.is_empty());
    assert!(out.journal.iter().all(|j| j.status == StepStatus::Undone));
    assert_eq!(std::fs::read(env.path("notes.txt")).unwrap(), original);
    assert!(!env.path("new.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn undo_of_one_step_and_a_report_of_what_was_not_restored() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Make two files").await;
    c.calls(
        1,
        1,
        json!([
            {"id": "a", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "A"}},
            {"id": "b", "tool": "fs.write", "args": {"path": env.at("b.txt"), "content": "B"}}
        ]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    env.core.decide(input(&task, calls, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.path("b.txt").exists()).await;
    let journal = env.core.journal(&task).await.unwrap();
    let step_b = journal.iter().find(|j| j.call_id == "b").unwrap().step;
    let step_a = journal.iter().find(|j| j.call_id == "a").unwrap().step;

    // The user edits a.txt after Galamay made it.
    std::fs::write(env.path("a.txt"), "changed by me").unwrap();

    let out = env.core.undo(&task, Some(step_b)).await.unwrap();
    assert_eq!(out.report.restored, 1);
    assert!(!env.path("b.txt").exists());
    assert!(env.path("a.txt").exists());

    let out = env.core.undo(&task, Some(step_a)).await.unwrap();
    assert_eq!(out.report.restored, 0);
    assert_eq!(out.report.failed.len(), 1);
    assert_eq!(out.report.failed[0].step, step_a);
    assert!(!out.report.failed[0].reason.is_empty());
    assert_eq!(
        std::fs::read_to_string(env.path("a.txt")).unwrap(),
        "changed by me"
    );
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_denied_call_changes_nothing() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Delete my report").await;
    std::fs::write(env.path("report.pdf"), "pdf").unwrap();
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.delete", "args": {"path": env.at("report.pdf")}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    assert_eq!(calls[0].risk, galamay_protocol::wire::Risk::Delete);
    env.core.decide(input(&task, calls, false)).await.unwrap();
    let text = c.deliver_next(1).await;
    assert!(text.contains("status=denied"), "{text}");
    assert!(env.path("report.pdf").exists());
    assert!(pending(&env, &task).await.is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn remembering_a_delete_for_the_task_is_refused() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Delete").await;
    std::fs::write(env.path("x.txt"), "x").unwrap();
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.delete", "args": {"path": env.at("x.txt")}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    let mut i = input(&task, calls, true);
    i.remember = Remember::Task;
    assert!(matches!(
        env.core.decide(i).await,
        Err(AppError::Invalid(_))
    ));
    assert!(env.path("x.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_withdrawn_approval_is_never_applied_to_its_replacement() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Write a file").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("first.txt"), "content": "1"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let shown = pending(&env, &task).await;

    // The user writes in the chat: the approval is withdrawn. The AI then
    // asks again in the same task, with the same call id, for another file.
    c.user(1, "Actually, use another name").await;
    env.engine_event(|e| matches!(e, EngineEvent::ApprovalClosed { .. }))
        .await;
    c.calls(
        1,
        2,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("second.txt"), "content": "2"}}]),
    )
    .await;
    let again = env.pending_task().await;
    assert_eq!(again, task, "same task");
    let now = pending(&env, &task).await;
    assert_eq!(now[0].call_id, shown[0].call_id);
    assert_ne!(now[0], shown[0]);

    assert_ne!(now[0].preview, shown[0].preview);

    // Allow, as the user clicked on the old card: the engine sees the old
    // preview token, decides nothing, and the user is told the request
    // changed.
    let r = env.core.decide(input(&task, shown, true)).await;
    assert_eq!(r, Err(AppError::request_changed()));
    assert_eq!(pending(&env, &task).await, now, "the new call still waits");
    assert!(!env.path("first.txt").exists());
    assert!(!env.path("second.txt").exists());

    // The new card, once shown and allowed, works.
    env.core.decide(input(&task, now, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.path("second.txt").exists()).await;
    assert!(!env.path("first.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_approvals_at_once_are_decided_separately() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.chat_ready(2).await;
    c.user(1, "First").await;
    c.user(2, "Second").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("one.txt"), "content": "1"}}]),
    )
    .await;
    let t1 = env.pending_task().await;
    c.calls(
        2,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("two.txt"), "content": "2"}}]),
    )
    .await;
    let t2 = env.pending_task().await;
    assert_ne!(t1, t2);
    let all = env.core.approvals().await.unwrap();
    assert_eq!(all.len(), 2);

    // The preview of task 2 cannot be used to decide task 1.
    let p2 = pending(&env, &t2).await;
    assert!(matches!(
        env.core.decide(input(&t1, p2.clone(), true)).await,
        Err(AppError::Changed(_))
    ));

    env.core.decide(input(&t2, p2, false)).await.unwrap();
    c.deliver_next(2).await;
    let left = env.core.approvals().await.unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].task, t1);
    let p1 = pending(&env, &t1).await;
    env.core.decide(input(&t1, p1, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.path("one.txt").exists()).await;
    assert!(!env.path("two.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn calls_decided_in_the_extension_leave_the_window_and_a_late_answer_decides_nothing() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Write three files").await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "a"}},
            {"id": "c2", "tool": "fs.write", "args": {"path": env.at("b.txt"), "content": "b"}},
            {"id": "c3", "tool": "fs.write", "args": {"path": env.at("c.txt"), "content": "c"}}
        ]),
    )
    .await;
    let task = env.pending_task().await;
    let shown = pending(&env, &task).await;
    assert_eq!(shown.len(), 3);
    let offered = c.expect_type("approval").await;
    let c1_preview = offered["calls"][0]["preview"].clone();
    assert_eq!(offered["calls"][0]["call_id"], "c1");

    // The user allows c1 in the side panel. The window is told the calls
    // still waiting, with the previews it already shows.
    c.send(json!({"type": "decision", "task": task, "calls": [{"call_id": "c1", "preview": c1_preview}], "allow": true, "remember": "once"}))
        .await;
    match env
        .engine_event(
            |e| matches!(e, EngineEvent::ApprovalPending { calls, .. } if calls.len() == 2),
        )
        .await
    {
        EngineEvent::ApprovalPending { calls, .. } => assert_eq!(calls, shown[1..].to_vec()),
        _ => unreachable!(),
    }
    assert_eq!(pending(&env, &task).await, shown[1..].to_vec());

    // The window's answer for c1 comes too late: nothing is decided.
    assert_eq!(
        env.core
            .decide(input(&task, shown[..1].to_vec(), false))
            .await,
        Err(AppError::approval_changed())
    );
    assert_eq!(pending(&env, &task).await, shown[1..].to_vec());

    // The window decides c2; the extension is offered c3 alone.
    env.core
        .decide(input(&task, shown[1..2].to_vec(), true))
        .await
        .unwrap();
    let again = c
        .expect("the smaller approval", |v| {
            v["type"] == "approval" && v["calls"].as_array().is_some_and(|a| a.len() == 1)
        })
        .await;
    assert_eq!(again["calls"][0]["call_id"], "c3");
    assert_eq!(pending(&env, &task).await, shown[2..].to_vec());

    // The last call runs the batch.
    env.core
        .decide(input(&task, shown[2..].to_vec(), true))
        .await
        .unwrap();
    c.deliver_next(1).await;
    until(async || env.path("c.txt").exists()).await;
    assert!(env.path("a.txt").exists() && env.path("b.txt").exists());
    assert!(env.core.approvals().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_extension_disconnecting_during_an_approval_keeps_it_answerable() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Write while I am away").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("away.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    c.close().await;
    env.engine_event(|e| {
        matches!(
            e,
            EngineEvent::Connection {
                connected: false,
                ..
            }
        )
    })
    .await;
    assert!(!env.core.status().await.unwrap().connected);
    assert_eq!(pending(&env, &task).await, calls, "still waiting");

    env.core.decide(input(&task, calls, true)).await.unwrap();
    until(async || env.path("away.txt").exists()).await;

    // The results are delivered once the extension is back.
    let mut c = env.session().await;
    c.chat_ready(1).await;
    let text = c.deliver_next(1).await;
    assert!(text.contains("status=ok"), "{text}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rapid_allow_clicks_decide_once() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Once").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("once.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    let results = futures_util::future::join_all((0..8).map(|_| {
        let core = env.core.clone();
        let i = input(&task, calls.clone(), true);
        async move { core.decide(i).await }
    }))
    .await;
    let ok = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(ok, 1, "{results:?}");
    assert!(
        results
            .iter()
            .all(|r| matches!(r, Ok(()) | Err(AppError::Busy(_) | AppError::Changed(_))))
    );
    c.deliver_next(1).await;
    until(async || env.path("once.txt").exists()).await;
    assert_eq!(env.core.journal(&task).await.unwrap().len(), 1);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rapid_undo_clicks_undo_once() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Undo me").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("u.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    env.core.decide(input(&task, calls, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.path("u.txt").exists()).await;
    let results = futures_util::future::join_all((0..6).map(|_| {
        let core = env.core.clone();
        let t = task.clone();
        async move { core.undo(&t, None).await }
    }))
    .await;
    let restored: u32 = results
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(|o| o.report.restored)
        .sum();
    assert_eq!(restored, 1, "{results:?}");
    assert!(
        results
            .iter()
            .all(|r| r.is_ok() || matches!(r, Err(AppError::Busy(_))))
    );
    assert!(!env.path("u.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ids_and_steps_are_checked() {
    let env = Env::new().await;
    for bad in ["", "../t1", "t 1", "<b>", &"t".repeat(65)] {
        assert!(matches!(
            env.core.journal(bad).await,
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            env.core.undo(bad, None).await,
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            env.core.stop_task(bad).await,
            Err(AppError::Invalid(_))
        ));
    }
    assert!(matches!(
        env.core.undo("t1", Some(0)).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.undo("tunknown", None).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.decide(input("t1", Vec::new(), true)).await,
        Err(AppError::Invalid(_))
    ));
    let token = "A".repeat(43);
    let decide = |call_id: &str, preview: &str| DecideInput {
        task: "t1".into(),
        calls: vec![ShownCall {
            call_id: call_id.into(),
            preview: preview.into(),
            risk: Risk::Write,
            effects: Vec::new(),
            contents: None,
        }],
        allow: true,
        remember: Remember::Once,
    };
    assert!(matches!(
        env.core.decide(decide("c 1", &token)).await,
        Err(AppError::Invalid(_))
    ));
    // A preview token that is not 43 base64url characters is refused before
    // the engine is asked.
    for bad in ["", "short", &"A".repeat(44), &"*".repeat(43)] {
        assert!(matches!(
            env.core.decide(decide("c1", bad)).await,
            Err(AppError::Invalid(_))
        ));
    }
    // Nothing waits, so a well-formed decision is "changed", not applied.
    assert!(matches!(
        env.core.decide(decide("c1", &token)).await,
        Err(AppError::Changed(_))
    ));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_delete_shows_what_the_folder_holds() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    std::fs::create_dir_all(env.path("old/photos/2019")).unwrap();
    std::fs::write(env.path("old/a.txt"), b"12345").unwrap();
    std::fs::write(env.path("old/photos/b.jpg"), b"123").unwrap();
    std::fs::write(env.path("old/photos/2019/c.jpg"), b"12").unwrap();
    let mut c = chat(&mut env, "Clear out the old folder").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.delete", "args": {"path": env.at("old")}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    let contents = calls[0].contents.clone().expect("contents of the folder");
    assert_eq!(contents.files, 3);
    assert_eq!(contents.folders, 2);
    assert_eq!(contents.bytes, 10);
    assert!(contents.complete);
    assert_eq!(contents.more, 0);
    assert!(
        contents.sample.iter().any(|p| p == "photos/"),
        "{contents:?}"
    );
    assert!(contents.sample.iter().any(|p| p == "a.txt"), "{contents:?}");
    // The window gets the contents with the approval.
    let snap = env.core.snapshot().await;
    let v = serde_json::to_value(&snap.approvals).unwrap();
    assert_eq!(v[0]["calls"][0]["contents"]["files"], 3);
    env.core.decide(input(&task, calls, false)).await.unwrap();
    assert!(env.path("old/a.txt").exists());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_too_large_reaches_the_window() {
    let mut env = Env::new().await;
    let mut c = chat(&mut env, "Write a very long answer").await;
    c.oversize(1, 1, 170_001).await;
    let ev = env
        .engine_event(|e| matches!(e, EngineEvent::ReplyTooLarge { .. }))
        .await;
    let v = serde_json::to_value(UiEvent::Engine { event: ev }).unwrap();
    assert_eq!(v["kind"], "engine");
    assert_eq!(v["event"]["event"], "reply_too_large");
    assert_eq!(v["event"]["chars"], 170_001);
    assert_eq!(v["event"]["limit"], 170_000);
    // Nothing ran; the chat is told.
    let text = c.deliver_next(1).await;
    assert!(text.contains("too large"), "{text}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_path_style_comes_from_the_engine() {
    let env = Env::new().await;
    let s = env.core.snapshot().await;
    assert_eq!(s.path_style, PathStyle::native());
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["path_style"], PathStyle::native().as_str());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_from_an_earlier_link_version_asks_to_pair_again() {
    for old in [
        json!({"version": 1, "origin": ORIGIN, "token_sha256": "ab".repeat(32)}),
        json!({"version": 2, "origin": ORIGIN, "link_key": "ab".repeat(32)}),
    ] {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join(PAIRING_FILE),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        let core = core_at(d.path());
        core.start().await.unwrap();
        let s = core.snapshot().await;
        assert!(
            s.status.unwrap().paired_origin.is_none(),
            "not paired: {old}"
        );
        assert!(
            s.warnings
                .iter()
                .any(|w| w.contains("earlier version of Galamay")
                    && w.contains("Pair the extension again")),
            "{old}: {:?}",
            s.warnings
        );
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_old_task_notes_file_is_left_alone_and_unused() {
    let d = tempfile::tempdir().unwrap();
    let old = br#"{"tasks":{"t00000000000000a1":{"goal":"From the old app","state":"done","first_seen":1700000000,"updated":1700000000}}}"#;
    std::fs::write(d.path().join(OLD_TASKS_FILE), old).unwrap();
    let core = core_at(d.path());
    core.start().await.unwrap();
    assert!(core.history().await.unwrap().is_empty());
    core.shutdown().await;
    assert_eq!(std::fs::read(d.path().join(OLD_TASKS_FILE)).unwrap(), old);
}

#[tokio::test(flavor = "multi_thread")]
async fn history_keeps_goals_and_states_across_a_restart() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Remember this goal").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("g.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let calls = pending(&env, &task).await;
    env.core.decide(input(&task, calls, true)).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.path("g.txt").exists()).await;
    // A prose reply ends the task.
    c.send(json!({"type": "assistant_done", "tab": 1, "chat": "chat1", "turn": 2, "text": "All done.", "complete": true}))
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
    until(async || {
        env.core
            .history()
            .await
            .unwrap()
            .iter()
            .any(|h| h.task == task && h.state == HistoryState::Done)
    })
    .await;
    c.close().await;

    let dir = env.data.path().to_owned();
    env.core.shutdown().await;
    let again = core_at(&dir);
    again.start().await.unwrap();
    let history = again.history().await.unwrap();
    let row = history.iter().find(|h| h.task == task).unwrap();
    assert_eq!(row.goal.as_deref(), Some("Remember this goal"));
    assert_eq!(row.state, HistoryState::Done);
    assert!(!row.live);
    assert_eq!(row.done, 1);
    // Still undoable after the restart.
    let out = again.undo(&task, None).await.unwrap();
    assert_eq!(out.report.restored, 1);
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_task_open_when_the_app_closes_shows_as_stopped_with_the_reason() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Interrupted").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("i.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    until(async || {
        env.core
            .history()
            .await
            .unwrap()
            .iter()
            .any(|h| h.task == task && h.state == HistoryState::WaitingApproval)
    })
    .await;
    let dir = env.data.path().to_owned();
    env.core.shutdown().await;
    drop(c);
    let again = core_at(&dir);
    again.start().await.unwrap();
    let history = again.history().await.unwrap();
    let row = history.iter().find(|h| h.task == task).unwrap();
    assert_eq!(row.state, HistoryState::Stopped);
    assert!(
        row.reason.as_deref().is_some_and(|r| r.contains("closed")),
        "{row:?}"
    );
    assert_eq!(row.goal.as_deref(), Some("Interrupted"));
    assert!(!row.live);
    assert!(again.approvals().await.unwrap().is_empty());
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn five_hundred_history_entries_come_newest_first() {
    let d = tempfile::tempdir().unwrap();
    // The engine's task record, one line per task, as section 9 keeps it.
    let mut lines = String::new();
    for i in 0..500_i64 {
        let ms = (1_700_000_000 + i * 60) * 1000;
        let state = if i % 7 == 0 { "failed" } else { "done" };
        let mut line = json!({
            "task": format!("t{i:016x}"), "tab": 1, "goal": format!("Goal number {i}"),
            "state": state, "started_at": ms, "at": ms + 5000
        });
        if state == "failed" {
            line["reason"] = json!(format!("Reason number {i}"));
        }
        lines.push_str(&line.to_string());
        lines.push('\n');
    }
    std::fs::write(d.path().join(TASKS_FILE), lines).unwrap();
    let core = core_at(d.path());
    core.start().await.unwrap();
    let started = std::time::Instant::now();
    let history = core.history().await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(history.len(), 500);
    assert_eq!(history[0].goal.as_deref(), Some("Goal number 499"));
    assert_eq!(history[499].goal.as_deref(), Some("Goal number 0"));
    assert_eq!(history[499].state, HistoryState::Failed);
    assert_eq!(history[499].reason.as_deref(), Some("Reason number 0"));
    assert_eq!(history[0].state, HistoryState::Done);
    assert_eq!(history[499].started_at, 1_700_000_000);
    assert!(
        history
            .windows(2)
            .all(|w| w[0].started_at >= w[1].started_at)
    );
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_closing_the_window_does_is_kept_across_a_restart() {
    let env = Env::new().await;
    assert_eq!(env.core.close_window(), CloseWindow::Ask);
    env.core.set_close_window(CloseWindow::Quit).unwrap();
    assert_eq!(env.core.snapshot().await.close_window, CloseWindow::Quit);
    let dir = env.data.path().to_owned();
    env.core.shutdown().await;
    let again = core_at(&dir);
    assert_eq!(again.close_window(), CloseWindow::Quit);
    again.set_close_window(CloseWindow::Ask).unwrap();
    assert_eq!(core_at(&dir).close_window(), CloseWindow::Ask);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mode_is_counted_set_and_bypass_is_noted_for_the_next_start() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    assert_eq!(env.core.status().await.unwrap().mode, ApprovalMode::Manual);
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.user(1, "Write one").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("one.txt"), "content": "1"}}]),
    )
    .await;
    env.pending_task().await;
    // A new file in a task that read nothing: Accept edits lets it run.
    assert_eq!(
        env.core
            .mode_would_run(ApprovalMode::AcceptEdits)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        env.core.mode_would_run(ApprovalMode::Manual).await.unwrap(),
        0
    );
    assert_eq!(
        env.core.set_mode(ApprovalMode::Bypass).await.unwrap(),
        ApprovalMode::Bypass
    );
    c.deliver_next(1).await;
    assert!(env.core.approvals().await.unwrap().is_empty());
    assert_eq!(env.core.status().await.unwrap().mode, ApprovalMode::Bypass);
    assert!(!env.core.snapshot().await.bypass_ended);
    c.close().await;

    let dir = env.data.path().to_owned();
    env.core.shutdown().await;
    let again = core_at(&dir);
    again.start().await.unwrap();
    let s = again.snapshot().await;
    assert!(s.bypass_ended, "the window says once that Bypass ended");
    assert_eq!(s.status.unwrap().mode, ApprovalMode::Manual);
    again.dismiss_bypass_ended();
    assert!(!again.snapshot().await.bypass_ended);
    again.shutdown().await;

    let third = core_at(&dir);
    third.start().await.unwrap();
    assert!(!third.snapshot().await.bypass_ended, "only once");
    // A mode below Bypass is kept by the engine, and says nothing.
    third.set_mode(ApprovalMode::Auto).await.unwrap();
    third.shutdown().await;
    let fourth = core_at(&dir);
    fourth.start().await.unwrap();
    let s = fourth.snapshot().await;
    assert!(!s.bypass_ended);
    assert_eq!(s.status.unwrap().mode, ApprovalMode::Auto);
    fourth.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_a_whole_folder_is_never_allowed_for_the_task() {
    let env = Env::new().await;
    let token = "A".repeat(43);
    let input = DecideInput {
        task: "t1".into(),
        calls: vec![ShownCall {
            call_id: "c1".into(),
            preview: token,
            risk: Risk::Write,
            effects: vec![json!({"op": "move", "from": "a", "to": "b"})],
            contents: Some(json!({"files": 1})),
        }],
        allow: true,
        remember: Remember::Task,
    };
    match env.core.decide(input).await {
        Err(AppError::Invalid(m)) => assert!(m.contains("moving a folder"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn commands_turn_on_for_a_read_and_write_folder_and_the_process_settings_are_kept() {
    let env = Env::new().await;
    env.grant(Access::Read).await;
    // A read-only grant never has commands.
    assert!(env.core.set_commands(&env.dir(), true).await.is_err());
    // The folder as the list names it, which is what the window passes: where the temp folder has a short
    // 8.3 name (as on a CI runner) the list holds the long one.
    let listed = env.core.scopes().await.unwrap()[0].path.clone();
    env.core
        .set_folder_access(&listed, Access::ReadWrite)
        .await
        .unwrap();
    let on = env.core.set_commands(&listed, true).await.unwrap();
    assert!(on.commands);
    assert!(env.core.scopes().await.unwrap()[0].commands);
    let off = env.core.set_commands(&listed, false).await.unwrap();
    assert!(!off.commands);

    assert!(env.core.processes().await.unwrap().is_empty());
    assert_eq!(env.core.running_processes().await, 0);
    let s = env.core.process_settings().await.unwrap();
    assert_eq!(s.max_wait_secs, 600);
    let mut changed = s;
    changed.on_quit = galamay_engine::OnQuit::LeaveRunning;
    changed.max_wait_secs = 1200;
    let now = env.core.set_process_settings(changed).await.unwrap();
    assert_eq!(now, changed);
    assert_eq!(env.core.snapshot().await.process_settings, Some(changed));
    assert_eq!(env.core.clear_process_logs().await.unwrap(), 0);
}

#[tokio::test]
async fn a_process_is_named_by_a_short_id_and_its_log_must_be_the_engines() {
    let env = Env::new().await;
    for bad in ["", "p1/../x", "p12345678901234567"] {
        assert!(matches!(
            env.core.stop_process(bad).await,
            Err(AppError::Invalid(_))
        ));
    }
    for bad in ["", "p1/../x", "p12345678901234567"] {
        assert!(matches!(
            env.core.restart_process(bad).await,
            Err(AppError::Invalid(_))
        ));
    }
    // A process Galamay does not have is not started.
    assert!(matches!(
        env.core.restart_process("p9").await,
        Err(AppError::Refused(_))
    ));
    assert!(matches!(
        env.core.process_output("p9", 1, 10).await,
        Err(AppError::Refused(_))
    ));
    // No process of that step: nothing is opened.
    assert!(matches!(
        env.core.process_log("t1", 1).await,
        Err(AppError::Refused(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pairing_says_when_it_paired_and_takes_a_name_from_the_user() {
    let mut env = Env::new().await;
    assert!(env.core.status().await.unwrap().paired.is_none());
    assert!(matches!(
        env.core.rename_pairing(Some("Work laptop")).await,
        Err(AppError::Changed(_))
    ));
    let c = env.session().await;
    let paired = env.core.status().await.unwrap().paired.unwrap();
    assert_eq!(paired.origin, ORIGIN);
    assert_eq!(paired.name, None);
    assert!(paired.paired_at > 0);
    assert!(paired.last_connected_at.is_some());
    assert_eq!(paired.ext_version.as_deref(), Some("1.2.3"));

    assert_eq!(
        env.core
            .rename_pairing(Some("  Work laptop  "))
            .await
            .unwrap()
            .as_deref(),
        Some("Work laptop")
    );
    let named = env.core.status().await.unwrap().paired.unwrap();
    assert_eq!(named.name.as_deref(), Some("Work laptop"));
    assert!(matches!(
        env.core.rename_pairing(Some(&"a".repeat(41))).await,
        Err(AppError::Invalid(_))
    ));
    assert_eq!(
        env.core
            .status()
            .await
            .unwrap()
            .paired
            .unwrap()
            .name
            .as_deref(),
        Some("Work laptop"),
        "a refused name changes nothing"
    );
    assert_eq!(env.core.rename_pairing(Some(" ")).await.unwrap(), None);
    assert_eq!(env.core.status().await.unwrap().paired.unwrap().name, None);
    c.close().await;
    env.stop().await;
}

/// The AI's watches (`fs.watch`) are listed with their chat, come with the
/// snapshot, and the user can stop one.
#[tokio::test(flavor = "multi_thread")]
async fn the_ais_watches_are_listed_in_the_snapshot_and_can_be_stopped() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.session().await;
    c.chat_ready_on(1, "grok", "Grok", "Fix the importer").await;
    assert!(env.core.watches().await.unwrap().is_empty());
    c.user(1, "Watch the folder").await;
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "fs.watch", "args": {"path": env.dir(), "recursive": true}}]),
    )
    .await;
    until(async || !env.core.watches().await.unwrap().is_empty()).await;
    let list = env.core.watches().await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].chat.site_name.as_deref(), Some("Grok"));
    assert!(list[0].recursive);
    assert_eq!(env.core.snapshot().await.watches, list);
    assert!(env.core.stop_watch("w99").await.is_err());
    env.core.stop_watch(&list[0].id).await.unwrap();
    assert!(env.core.watches().await.unwrap().is_empty());
    c.close().await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tasks_approvals_and_task_lists_carry_the_site_and_title_of_their_chat() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.session().await;
    c.chat_ready_on(1, "grok", "Grok", "Fix the importer").await;
    c.chat_ready_on(2, "gemini", "Gemini", "Plan the release")
        .await;
    c.user(1, "Write the notes").await;
    c.user(2, "List the steps").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("notes.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let waiting = env.core.approvals().await.unwrap();
    let p = waiting.iter().find(|p| p.task == task).unwrap();
    assert_eq!(p.chat.site_name.as_deref(), Some("Grok"));
    assert_eq!(p.chat.title.as_deref(), Some("Fix the importer"));

    c.calls(
        2,
        1,
        json!([{"id": "w", "tool": "todo.write", "args": {"items": [
            {"text": "Tag the build", "status": "done"},
            {"text": "Write the notes", "status": "doing"},
            {"text": "Publish", "status": "todo"}
        ]}}]),
    )
    .await;
    until(async || !env.core.todo_lists().await.unwrap().is_empty()).await;
    let lists = env.core.todo_lists().await.unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].chat.chat, "chat2");
    assert_eq!(lists[0].chat.site_name.as_deref(), Some("Gemini"));
    let items: Vec<(&str, &str)> = lists[0]
        .items
        .iter()
        .map(|i| (i.text.as_str(), i.status.as_str()))
        .collect();
    assert_eq!(
        items,
        [
            ("Tag the build", "done"),
            ("Write the notes", "doing"),
            ("Publish", "todo")
        ]
    );
    assert_eq!(env.core.snapshot().await.todo_lists, lists);

    let history = env.core.history().await.unwrap();
    let grok = history.iter().find(|h| h.task == task).unwrap();
    let label = grok.chat.as_ref().unwrap();
    assert_eq!(label.chat, "chat1");
    assert_eq!(label.site.as_deref(), Some("grok"));
    assert_eq!(label.site_name.as_deref(), Some("Grok"));
    assert_eq!(label.title.as_deref(), Some("Fix the importer"));
    assert_eq!(grok.tab, Some(1));
    let gemini = history
        .iter()
        .find(|h| h.goal.as_deref() == Some("List the steps"))
        .unwrap();
    assert_eq!(
        gemini.chat.as_ref().unwrap().site_name.as_deref(),
        Some("Gemini")
    );
    c.close().await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_live_task_says_what_galamay_is_doing_and_a_new_chat_title_reaches_its_waiting_request() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.session().await;
    c.chat_ready_on(1, "grok", "Grok", "New chat").await;
    c.user(1, "Write the notes").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("notes.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    let history = env.core.history().await.unwrap();
    let row = history.iter().find(|h| h.task == task).unwrap();
    let activity = row.activity.as_ref().unwrap();
    assert_eq!(activity.kind, galamay_engine::ActivityKind::WaitingApproval);
    assert!(!activity.text.trim().is_empty());

    // The page names the chat after its first message, while the request waits.
    c.send(json!({"type": "chat_title", "tab": 1, "chat": "chat1", "title": "Fix the importer"}))
        .await;
    env.engine_event(|e| {
        matches!(e, EngineEvent::Task { chat, .. } if chat.title.as_deref() == Some("Fix the importer"))
    })
    .await;
    let waiting = env.core.approvals().await.unwrap();
    let p = waiting.iter().find(|p| p.task == task).unwrap();
    assert_eq!(p.chat.title.as_deref(), Some("Fix the importer"));
    assert_eq!(p.calls.len(), 1, "the request itself is unchanged");
    c.close().await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn continue_and_stopping_a_call_are_refused_in_plain_words_when_there_is_nothing_to_do() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Write the notes").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("notes.txt"), "content": "x"}}]),
    )
    .await;
    let task = env.pending_task().await;
    match env.core.resume_task(&task).await {
        Err(AppError::Changed(m)) => assert_eq!(
            m,
            "This task is not paused any more, so there is nothing to continue."
        ),
        other => panic!("{other:?}"),
    }
    match env.core.stop_call(&task, "c1").await {
        Err(AppError::Changed(m)) => assert_eq!(
            m,
            "This call is no longer running, so there is nothing to stop."
        ),
        other => panic!("{other:?}"),
    }
    for bad in ["", "t1; x", "../t"] {
        assert!(matches!(
            env.core.resume_task(bad).await,
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            env.core.stop_call(bad, "c1").await,
            Err(AppError::Invalid(_))
        ));
    }
    assert!(matches!(
        env.core.stop_call(&task, "<b>").await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.resume_task("t0000000000000000").await,
        Err(AppError::Invalid(_))
    ));
    c.close().await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_is_found_by_name_alone_and_nothing_else_is_looked_up() {
    let env = Env::new().await;
    // Present on every Windows system, in a folder of PATH.
    #[cfg(windows)]
    {
        let found = env.core.find_program("cmd").await.unwrap().unwrap();
        assert!(found.to_lowercase().ends_with("cmd.exe"), "{found}");
        assert!(std::path::Path::new(&found).is_absolute(), "{found}");
    }
    assert_eq!(
        env.core
            .find_program("galamay-no-such-program-here")
            .await
            .unwrap(),
        None
    );
    for bad in ["", "tools/node", "..\\node", "C:node"] {
        assert!(matches!(
            env.core.find_program(bad).await,
            Err(AppError::Invalid(_))
        ));
    }
    assert!(env.core.mcp_config().await.unwrap().servers.is_empty());
    assert!(env.core.snapshot().await.running_calls.is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn masking_is_on_by_default_and_the_choice_is_kept_by_the_engine() {
    let env = Env::new().await;
    assert_eq!(
        env.core.safety_settings().await.unwrap(),
        SafetySettings::default()
    );
    assert_eq!(
        env.core.snapshot().await.safety_settings,
        Some(SafetySettings::default())
    );
    let off = SafetySettings {
        mask_secrets: false,
        ..SafetySettings::default()
    };
    assert_eq!(env.core.set_safety_settings(off).await.unwrap(), off);
    assert_eq!(env.core.snapshot().await.safety_settings, Some(off));
    let kept = std::fs::read_to_string(env.data.path().join(SAFETY_SETTINGS_FILE)).unwrap();
    assert!(kept.contains("\"mask_secrets\": false"), "{kept}");
    let on = SafetySettings::default();
    assert_eq!(env.core.set_safety_settings(on).await.unwrap(), on);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_auto_allow_list_is_set_in_the_app_shown_in_the_snapshot_and_kept() {
    use galamay_engine::{COMMAND_RULES_FILE, RuleDraft, RuleScope};
    let env = Env::new().await;
    assert!(env.core.snapshot().await.command_rules.is_empty());
    let draft = |program: &str, scope, args: &[&str]| RuleDraft {
        program: program.into(),
        scope,
        args: args.iter().map(|s| (*s).to_string()).collect(),
    };
    let a = env
        .core
        .add_command_rule(draft("Hostname", RuleScope::Any, &[]))
        .await
        .unwrap();
    // Names differ in letter case everywhere but on Windows.
    let kept = if cfg!(windows) {
        "hostname"
    } else {
        "Hostname"
    };
    assert_eq!((a.id.as_str(), a.program.as_str()), ("r1", kept));
    let b = env
        .core
        .add_command_rule(draft("git", RuleScope::Prefix, &["status"]))
        .await
        .unwrap();
    assert_eq!(env.core.snapshot().await.command_rules, [a.clone(), b]);
    assert!(env.data.path().join(COMMAND_RULES_FILE).is_file());
    // What is not a rule this app makes is refused with a sentence.
    for bad in [
        draft("", RuleScope::Any, &[]),
        draft("powershell", RuleScope::Any, &[]),
        draft("git", RuleScope::Prefix, &[]),
        draft("lint.exe", RuleScope::Exact, &["a\0b"]),
        draft("./lint.exe", RuleScope::Any, &[]),
    ] {
        let e = env.core.add_command_rule(bad.clone()).await.unwrap_err();
        assert!(matches!(e, AppError::Refused(_)), "{bad:?}: {e:?}");
    }
    assert_eq!(env.core.command_rules().await.unwrap().len(), 2);
    // A rule id is checked before the engine is asked.
    for bad in ["", "1", "r", "rx", "r1; drop", "../r1"] {
        assert!(
            matches!(
                env.core.remove_command_rule(bad).await,
                Err(AppError::Invalid(_))
            ),
            "{bad}"
        );
    }
    assert!(!env.core.remove_command_rule("r9").await.unwrap());
    assert!(env.core.remove_command_rule("r1").await.unwrap());
    assert_eq!(env.core.command_rules().await.unwrap().len(), 1);
    // Nothing waits for an answer, so no rule is made from a command.
    let e = env
        .core
        .allow_command_always("t-none", "c1", &"A".repeat(43), false)
        .await
        .unwrap_err();
    assert!(
        matches!(
            e,
            AppError::Invalid(_)
                | AppError::Refused(_)
                | AppError::Changed(_)
                | AppError::Failed(_)
        ),
        "{e:?}"
    );
    let e = env
        .core
        .allow_command_always("t-none", "c1", "short", false)
        .await
        .unwrap_err();
    assert!(matches!(e, AppError::Invalid(_)), "{e:?}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn instruction_files_are_on_by_default_and_what_a_chat_was_given_is_listed() {
    let mut env = Env::new().await;
    std::fs::write(env.path("GALAMAY.md"), "Run the tests first.").unwrap();
    env.grant(Access::ReadWrite).await;
    let on = WorkStyleSettings {
        project_instructions: true,
        disabled_skills: vec![],
    };
    assert_eq!(env.core.workstyle_settings().await.unwrap(), on);
    assert_eq!(env.core.snapshot().await.workstyle_settings, Some(on));
    assert_eq!(env.core.user_instructions().await.unwrap(), "");

    let mut c = env.session().await;
    c.chat_ready(1).await;
    let uses = env.core.instruction_uses().await.unwrap();
    assert_eq!(uses.len(), 1);
    assert_eq!(uses[0].chat.chat, "chat1");
    assert_eq!(uses[0].files.len(), 1);
    assert!(uses[0].files[0].path.ends_with("/GALAMAY.md"));
    assert_eq!(env.core.snapshot().await.instruction_uses, uses);

    // The user-wide file: kept by the engine, at most 12,000 characters.
    env.core.set_user_instructions("Be brief.").await.unwrap();
    assert_eq!(env.core.user_instructions().await.unwrap(), "Be brief.");
    let file = env.core.user_instructions_file().await.unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Be brief.");
    assert!(matches!(
        env.core
            .set_user_instructions(&"x".repeat(USER_FILE_MAX_CHARS + 1))
            .await,
        Err(AppError::Invalid(_))
    ));
    assert_eq!(env.core.user_instructions().await.unwrap(), "Be brief.");

    // Off is kept by the engine across a restart.
    let off = WorkStyleSettings {
        project_instructions: false,
        disabled_skills: vec!["b".into(), "a".into()],
    };
    let kept = env.core.set_workstyle_settings(off).await.unwrap();
    assert!(!kept.project_instructions);
    assert_eq!(kept.disabled_skills, ["a", "b"]);
    let saved = std::fs::read_to_string(env.data.path().join(WORKSTYLE_SETTINGS_FILE)).unwrap();
    assert!(saved.contains("\"project_instructions\": false"), "{saved}");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn skills_are_listed_and_only_a_listed_folder_can_be_opened() {
    let env = Env::new().await;
    let dir = env.data.path().join("skills").join("review");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: review\ndescription: How to review.\n---\nCheck the tests.\n",
    )
    .unwrap();
    let broken = env.data.path().join("skills").join("broken");
    std::fs::create_dir_all(&broken).unwrap();
    std::fs::write(broken.join("SKILL.md"), "no front matter").unwrap();

    let skills = env.core.skills().await.unwrap();
    assert_eq!(skills.len(), 2);
    let good = skills.iter().find(|s| s.name == "review").unwrap();
    assert!(good.enabled && !good.broken && good.problem.is_none());
    assert_eq!(good.description, "How to review.");
    let bad = skills.iter().find(|s| s.name == "broken").unwrap();
    assert!(bad.broken && bad.problem.is_some());

    assert!(env.core.skills_folder().await.unwrap().ends_with("skills"));
    let folder = env.core.skill_folder(&good.folder).await.unwrap();
    assert!(folder.ends_with("review"));
    for bad in [
        fwd(env.data.path()),
        fwd(env.root.path()),
        format!("{}/skills/..", fwd(env.data.path())),
        String::new(),
        "x".repeat(40_000),
    ] {
        assert!(env.core.skill_folder(&bad).await.is_err(), "{bad}");
    }

    // Switching one off is a setting the engine keeps and reports.
    let set = env
        .core
        .set_workstyle_settings(WorkStyleSettings {
            project_instructions: true,
            disabled_skills: vec!["review".into()],
        })
        .await
        .unwrap();
    assert_eq!(set.disabled_skills, ["review"]);
    let again = env.core.skills().await.unwrap();
    assert!(!again.iter().find(|s| s.name == "review").unwrap().enabled);
    // A list too long, or a name too long, is refused before the engine.
    assert!(matches!(
        env.core
            .set_workstyle_settings(WorkStyleSettings {
                project_instructions: true,
                disabled_skills: vec!["x".repeat(65)],
            })
            .await,
        Err(AppError::Invalid(_))
    ));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_control_server_is_off_until_turned_on_and_has_an_endpoint_only_while_it_runs() {
    let env = Env::new().await;
    let off = env.core.control_status().await.unwrap();
    assert_eq!(
        off,
        ControlStatus {
            enabled: false,
            allow_send: false,
            allow_mode_switch: true,
            endpoint: None
        }
    );
    assert_eq!(env.core.snapshot().await.control, Some(off));
    assert!(!env.data.path().join(CONTROL_FILE).exists());

    let on = env
        .core
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert!(on.enabled && !on.allow_send);
    let first = on.endpoint.clone().expect("an endpoint while it runs");
    assert!(first.url.starts_with("http://127.0.0.1:"), "{}", first.url);
    assert!(!first.token.is_empty());
    assert_eq!(env.core.snapshot().await.control, Some(on.clone()));
    assert!(env.data.path().join(CONTROL_FILE).exists());
    // Showing the status in a log never shows the token.
    assert!(!format!("{on:?}").contains(&first.token));
    assert!(!format!("{:?}", env.core.snapshot().await).contains(&first.token));

    // Sending is its own choice, kept while the server runs.
    let sending = env
        .core
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert!(sending.enabled && sending.allow_send);
    assert_eq!(sending.endpoint, Some(first.clone()));
    let kept = std::fs::read_to_string(env.data.path().join(CONTROL_SETTINGS_FILE)).unwrap();
    assert!(kept.contains("\"allow_send\": true"), "{kept}");

    // Turning the server off turns sending off with it, and drops the endpoint.
    let stopped = env
        .core
        .set_control_settings(ControlSettings {
            enabled: false,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert_eq!(
        stopped,
        ControlStatus {
            enabled: false,
            allow_send: false,
            allow_mode_switch: true,
            endpoint: None
        }
    );
    assert!(!env.data.path().join(CONTROL_FILE).exists());
    assert_eq!(env.core.snapshot().await.control, Some(stopped));

    // Sending cannot be on while the server is off, whatever the window sends.
    let still_off = env
        .core
        .set_control_settings(ControlSettings {
            enabled: false,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert!(!still_off.allow_send && still_off.endpoint.is_none());

    // The next start has a new token.
    let again = env
        .core
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert_ne!(again.endpoint.expect("an endpoint").token, first.token);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tool_server_is_off_until_turned_on_and_its_token_is_only_asked_for() {
    let env = Env::new().await;
    let off = env.core.tool_server().await.unwrap();
    assert!(!off.status.enabled && off.status.url.is_none() && off.programs.is_empty());
    assert_eq!(env.core.snapshot().await.tool_server, Some(off));
    assert!(!env.data.path().join(TOOL_SERVER_TOKEN_FILE).exists());

    let on = env.core.set_tool_server(true).await.unwrap();
    let url = on.status.url.clone().expect("an address while it runs");
    assert!(url.starts_with("http://127.0.0.1:"), "{url}");
    // The control server is another switch and stays off.
    assert!(!env.core.control_status().await.unwrap().enabled);
    let token = env.core.tool_server_token().await.unwrap();
    assert_eq!(token.len(), 64);
    // The window gets the token only when it asks for it.
    let snapshot = env.core.snapshot().await;
    assert!(!serde_json::to_string(&snapshot).unwrap().contains(&token));
    assert_eq!(serde_json::to_value(&on).unwrap()["url"], url.as_str());

    let renewed = env.core.new_tool_server_token().await.unwrap();
    assert_eq!(renewed.status.url.as_deref(), Some(url.as_str()));
    assert_ne!(env.core.tool_server_token().await.unwrap(), token);
    assert!(env.core.disconnect_program("a\nb").await.is_err());
    assert!(
        env.core
            .disconnect_program("program:gone")
            .await
            .unwrap()
            .programs
            .is_empty()
    );
    let off = env.core.set_tool_server(false).await.unwrap();
    assert!(!off.status.enabled && off.status.url.is_none());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_self_check_tries_each_part_and_asks_the_open_page() {
    use galamay_desktop::selfcheck::{CheckKind as K, CheckState as S};
    let mut env = Env::new().await;
    let found = env.core.self_check().await.unwrap();
    let states: Vec<_> = found.iter().map(|l| (l.check, l.state)).collect();
    assert_eq!(
        states,
        [
            (K::Storage, S::Ok),
            (K::Extension, S::Todo),
            (K::Folders, S::Todo),
            (K::Page, S::Todo)
        ]
    );
    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Look at my folder").await;
    for ok in [true, false] {
        let core = env.core.clone();
        let asked = tokio::spawn(async move { core.self_check().await });
        let probe = c.expect_type("probe").await;
        c.send(json!({
            "type": "probe_result", "re": probe["id"], "tab": 1, "provider": "chatgpt", "ok": ok,
            "checks": [], "busy": false, "composer_chars": 0
        }))
        .await;
        let found = asked.await.unwrap().unwrap();
        assert_eq!(found[2].state, S::Ok, "{found:?}");
        assert_eq!(
            found[3].state,
            if ok { S::Ok } else { S::Problem },
            "{found:?}"
        );
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_check_reaches_the_window_and_no_answer_is_not_an_error() {
    let mut env = Env::new().await;
    // A tab the engine has never heard of, and one that cannot exist.
    assert_eq!(env.core.probe_chat(7).await.unwrap(), None);
    assert!(matches!(
        env.core.probe_chat(-1).await,
        Err(AppError::Invalid(_))
    ));

    env.grant(Access::ReadWrite).await;
    let mut c = chat(&mut env, "Write the notes").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("notes.txt"), "content": "x"}}]),
    )
    .await;
    env.pending_task().await;
    let core = env.core.clone();
    let asked = tokio::spawn(async move { core.probe_chat(1).await });
    let probe = c.expect_type("probe").await;
    assert_eq!(probe["tab"], 1);
    c.send(json!({
        "type": "probe_result", "re": probe["id"], "tab": 1, "provider": "chatgpt", "ok": false,
        "checks": [{"name": "composer", "found": 0}, {"name": "chat_id", "found": 1}],
        "busy": false, "composer_chars": 0
    }))
    .await;
    let report = asked.await.unwrap().unwrap().expect("the answer");
    assert!(!report.ok);
    assert_eq!(report.tab, 1);
    assert_eq!(report.provider, "chatgpt");
    match env
        .engine_event(|e| matches!(e, EngineEvent::ProbeReport { .. }))
        .await
    {
        EngineEvent::ProbeReport { report: r } => assert_eq!(r, report),
        _ => unreachable!(),
    }
    // A window that opens or reloads starts from the report of each chat it lists.
    let snap = env.core.snapshot().await;
    assert_eq!(snap.probes, vec![report]);

    // After the browser is gone, nothing answers: that is "no answer", not a failure.
    c.close().await;
    until(async || !env.core.status().await.unwrap().connected).await;
    assert_eq!(env.core.probe_chat(1).await.unwrap(), None);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn access_levels_plan_mode_and_site_sizes_are_set_here_and_kept_by_the_engine() {
    use galamay_engine::{AccessLevel, SITE_SETTINGS_FILE};

    let mut env = Env::new().await;
    assert_eq!(
        env.core.snapshot().await.status.unwrap().default_access,
        AccessLevel::Full
    );

    // A chat with a tab is listed and takes the level the user sets.
    let mut c = env.session().await;
    c.chat_ready(1).await;
    let listed = env.core.chat_access().await.unwrap();
    assert!(
        listed
            .iter()
            .any(|a| a.chat.chat == "chat1" && !a.own && !a.plan)
    );
    env.core
        .set_chat_access("chat1", AccessLevel::ReadOnly)
        .await
        .unwrap();
    let snap = env.core.snapshot().await;
    let row = snap
        .chat_access
        .iter()
        .find(|a| a.chat.chat == "chat1")
        .unwrap();
    assert_eq!(row.access, AccessLevel::ReadOnly);
    assert!(row.own);

    // Plan mode, and the plan switch of a chat with no name, which is refused.
    env.core.set_plan_mode("chat1", true).await.unwrap();
    assert_eq!(env.core.snapshot().await.status.unwrap().plans_on, 1);
    assert!(matches!(
        env.core.set_plan_mode("", true).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.set_chat_access("a\nb", AccessLevel::Full).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core
            .answer_plan("chat1", 1, false, Some("a\u{0}b"))
            .await,
        Err(AppError::Invalid(_))
    ));
    env.core.set_plan_mode("chat1", false).await.unwrap();

    // The level of new chats.
    env.core
        .set_default_access(AccessLevel::ReadWrite)
        .await
        .unwrap();
    assert_eq!(
        env.core.snapshot().await.status.unwrap().default_access,
        AccessLevel::ReadWrite
    );

    // The size of a result for a site: kept, bounded, and put back.
    let sizes = env
        .core
        .set_site_result_chars("chatgpt", Some(5_000))
        .await
        .unwrap();
    assert_eq!(
        sizes
            .iter()
            .find(|s| s.site == "chatgpt")
            .unwrap()
            .result_chars,
        5_000
    );
    assert!(env.data.path().join(SITE_SETTINGS_FILE).exists());
    for bad in [3_999, 8_001] {
        assert!(
            env.core
                .set_site_result_chars("chatgpt", Some(bad))
                .await
                .is_err()
        );
    }
    assert!(matches!(
        env.core
            .set_site_result_chars("Not A Site", Some(5_000))
            .await,
        Err(AppError::Invalid(_))
    ));
    let sizes = env
        .core
        .set_site_result_chars("chatgpt", None)
        .await
        .unwrap();
    assert_eq!(
        sizes
            .iter()
            .find(|s| s.site == "chatgpt")
            .unwrap()
            .result_chars,
        8_000
    );
    drop(c);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sites_screen_lists_what_the_extension_said_and_opens_only_those() {
    let mut env = Env::new().await;
    // No extension: nothing is listed, and nothing can be opened.
    let none = env.core.sites_overview().await.unwrap();
    assert!(none.sites.is_empty() && none.chats.is_empty() && none.probes.is_empty());
    assert!(env.core.site_address("chatgpt").await.is_err());

    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.send(json!({"type": "sites", "sites": [
        {"id": "chatgpt", "name": "ChatGPT", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com/"},
        {"id": "claudeai", "name": "claude.ai", "origins": ["https://claude.ai"], "new_chat_url": "https://claude.ai/new"}
    ]}))
    .await;
    until(async || env.core.sites_overview().await.unwrap().sites.len() == 2).await;
    let view = env.core.sites_overview().await.unwrap();
    assert_eq!(
        view.sites.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["chatgpt", "claudeai"]
    );
    // The window is not given the addresses, only ids and names.
    assert!(!serde_json::to_string(&view).unwrap().contains("https://"));
    assert_eq!(view.chats.len(), 1);
    assert!(view.chats[0].present && !view.chats[0].hidden);
    assert_eq!(view.chats[0].chat.site.as_deref(), Some("chatgpt"));

    // The address comes from the list, by id.
    assert_eq!(
        env.core.site_address("claudeai").await.unwrap(),
        "https://claude.ai/new"
    );
    // Anything that is not a listed id is refused, whatever it looks like.
    for bad in [
        "",
        "gemini",
        "https://evil.example/",
        "chatgpt/../claudeai",
        "ChatGPT",
        "chatgpt ",
    ] {
        assert!(
            matches!(env.core.site_address(bad).await, Err(AppError::Invalid(_))),
            "{bad:?}"
        );
    }

    // A list with an address off the site's origin is not kept by the engine.
    c.send(json!({"type": "sites", "sites": [
        {"id": "evil", "name": "Evil", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com.evil.example/"}
    ]}))
    .await;
    c.send(json!({"type": "ping"})).await;
    c.expect_type("pong").await;
    assert!(env.core.site_address("evil").await.is_err());
    assert_eq!(env.core.sites_overview().await.unwrap().sites.len(), 2);

    // The page's report shows in the chats, and the browser leaving empties the list.
    c.send(json!({"type": "chat_page", "tab": 1, "chat": "chat1", "hidden": true, "mode": "task"}))
        .await;
    until(async || env.core.sites_overview().await.unwrap().chats[0].hidden).await;
    let chat = &env.core.sites_overview().await.unwrap().chats[0];
    assert_eq!(chat.mode, Some(galamay_engine::SiteMode::Task));
    c.close().await;
    until(async || env.core.sites_overview().await.unwrap().sites.is_empty()).await;
    assert!(env.core.site_address("chatgpt").await.is_err());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_the_chats_reaches_the_window_as_an_event() {
    let mut env = Env::new().await;
    let mut c = env.session().await;
    c.chat_ready(1).await;
    env.engine_event(|e| matches!(e, EngineEvent::ChatsChanged {}))
        .await;
    c.close().await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_mode_switch_setting_is_kept_and_defaults_on() {
    let env = Env::new().await;
    assert!(env.core.control_status().await.unwrap().allow_mode_switch);
    let off = env
        .core
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    assert!(!off.allow_mode_switch);
    assert!(!env.core.snapshot().await.control.unwrap().allow_mode_switch);
    let on = env
        .core
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert!(on.allow_mode_switch);
    env.stop().await;
}

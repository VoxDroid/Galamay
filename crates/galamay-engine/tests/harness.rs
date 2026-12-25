//! The harness loop end to end: a real engine, a real node over a temporary
//! folder, and a real WebSocket client in the role of the extension.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, Bytes32, DecidedCall, EngineError, EngineEvent, Limits, NodeOptions, Remember,
    StepStatus,
};
use galamay_node::Checkpoint;
use galamay_protocol::wire::TaskState;
use serde_json::{Value, json};

fn task_of(v: &Value) -> String {
    v["task"].as_str().unwrap().to_owned()
}

fn text_of(v: &Value) -> String {
    v["text"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn organize_downloads_then_undo_restores_every_byte() {
    let mut env = Env::new().await;
    env.put("a.jpg", "jpeg bytes a");
    env.put("b.jpg", "jpeg bytes b");
    env.put("notes.txt", "keep me");
    let before = snapshot(env.root.path());
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.user(1, "Sort my Downloads folder by file type.").await;

    // Step 1: look.
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let running = c.task_state("running").await;
    let task = task_of(&running);
    c.card("c1", "done").await;
    let st = c.send_text(1).await;
    assert_eq!(st["task"], task.as_str());
    assert_eq!(st["seq"], 1);
    let text = text_of(&st);
    assert!(text.starts_with("[galamay results]"), "{text}");
    assert_eq!(status_of(&text, "c1"), "ok");
    assert!(result_of(&text, "c1").contains("a.jpg"));
    c.deliver(&st).await;

    // Step 2: make a folder, approved for the rest of the task.
    c.calls(
        1,
        2,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("Images")}}]),
    )
    .await;
    let ap = c.approval(1).await;
    assert_eq!(ap["task"], task.as_str());
    assert_eq!(ap["calls"][0]["call_id"], "c1");
    assert_eq!(ap["calls"][0]["risk"], "write");
    assert_eq!(ap["calls"][0]["effects"][0]["op"], "mkdir");
    c.task_state("waiting_approval").await;
    c.decide(&task, &["c1"], true, "task").await;
    let st = c.send_text(1).await;
    assert_eq!(st["seq"], 2);
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    c.deliver(&st).await;

    // Step 3: two moves, approved in one decision.
    c.calls(
        1,
        3,
        json!([
            {"id": "m1", "tool": "fs.move", "args": {"from": env.at("a.jpg"), "to": env.at("Images/a.jpg")}},
            {"id": "m2", "tool": "fs.move", "args": {"from": env.at("b.jpg"), "to": env.at("Images/b.jpg")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    assert_eq!(ap["calls"].as_array().unwrap().len(), 2);
    assert_eq!(ap["calls"][0]["effects"][0]["op"], "move");
    c.decide(&task, &["m1", "m2"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(st["seq"], 3);
    let text = text_of(&st);
    assert_eq!(status_of(&text, "m1"), "ok");
    assert_eq!(status_of(&text, "m2"), "ok");
    c.deliver(&st).await;
    assert!(env.path("Images/a.jpg").exists());
    assert!(!env.path("a.jpg").exists());

    // Prose ends the task.
    c.reply(1, 4, "All images are now in Images.").await;
    let done = c.task_state("done").await;
    assert_eq!(done["task"], task.as_str());
    assert!(env.engine().live_tasks().await.unwrap().is_empty());

    // Undo from the side panel.
    let undo_id = c.send(json!({"type": "undo", "task": task})).await;
    let report = c.expect_type("undo_report").await;
    assert_eq!(report["re"], undo_id.as_str());
    assert_eq!(report["restored"], 3);
    assert_eq!(report["failed"], json!([]));
    c.card("m1", "undone").await;
    assert_eq!(snapshot(env.root.path()), before);
    let journal = env.engine().journal(&task).await.unwrap();
    assert_eq!(journal.len(), 3);
    assert!(journal.iter().all(|j| j.status == StepStatus::Undone));
    env.stop().await;
}

#[tokio::test]
async fn reading_a_file_taints_the_task_so_writes_need_approval_again() {
    let mut env = Env::new().await;
    env.put("notes.txt", "some text");
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;

    c.calls(1, 1, json!([{"id": "w1", "tool": "fs.write", "args": {"path": env.at("one.txt"), "content": "1"}}]))
        .await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["w1"], true, "task").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;

    // Remembered for the task: no approval.
    c.calls(1, 2, json!([{"id": "w2", "tool": "fs.write", "args": {"path": env.at("two.txt"), "content": "2"}}]))
        .await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "w2"), "ok");
    c.deliver(&st).await;

    c.step(
        1,
        3,
        json!([{"id": "r1", "tool": "fs.read", "args": {"path": env.at("notes.txt")}}]),
    )
    .await;

    // Tainted: approval again, whatever was remembered.
    c.calls(1, 4, json!([{"id": "w3", "tool": "fs.write", "args": {"path": env.at("three.txt"), "content": "3"}}]))
        .await;
    let ap = c.approval(1).await;
    assert_eq!(ap["calls"][0]["call_id"], "w3");
    assert!(!env.path("three.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_denied_call_is_denied_and_the_changes_after_it_are_skipped() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.list", "args": {"path": env.dir()}},
            {"id": "c3", "tool": "fs.mkdir", "args": {"path": env.at("B")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    assert_eq!(
        ap["calls"].as_array().unwrap().len(),
        2,
        "c1 and c3 need approval"
    );
    let task = task_of(&ap);
    c.decide(&task, &["c1"], false, "once").await;
    c.decide(&task, &["c3"], true, "once").await;
    c.card("c1", "denied").await;
    let skipped = c.card("c3", "skipped").await;
    assert!(skipped["detail"]["text"].as_str().unwrap().contains("c1"));
    assert_eq!(skipped["skipped_after"], "c1", "{skipped}");
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "denied");
    assert_eq!(status_of(&text, "c2"), "ok", "a read after it still runs");
    assert_eq!(status_of(&text, "c3"), "skipped");
    assert!(!env.path("A").exists() && !env.path("B").exists());
    env.stop().await;
}

#[tokio::test]
async fn decisions_can_come_in_parts_and_the_batch_runs_after_the_last() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("B")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = task_of(&ap);
    assert_eq!(ap["calls"].as_array().unwrap().len(), 2);
    c.decide(&task, &["c1"], true, "once").await;
    c.card("c1", "waiting").await;
    // The approval is sent again with only the call still waiting.
    let left = c.approval(1).await;
    assert_eq!(left["calls"].as_array().unwrap().len(), 1);
    assert_eq!(left["calls"][0]["call_id"], "c2");
    assert_eq!(left["calls"][0]["preview"], ap["calls"][1]["preview"]);
    c.none_of("send_text").await;
    assert!(
        !env.path("A").exists(),
        "nothing runs before every call is decided"
    );
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].calls.len(), 1);
    assert_eq!(pending[0].calls[0].call_id, "c2");

    // Deciding c1 again decides nothing: it is no longer waiting.
    let again = c.decide(&task, &["c1"], false, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], again.as_str());

    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "ok");
    assert_eq!(status_of(&text, "c2"), "ok");
    assert!(env.path("A").is_dir() && env.path("B").is_dir());
    env.stop().await;
}

/// The previews the desktop app is shown for `task`, by call id.
async fn app_previews(env: &Env, task: &str) -> Vec<(String, Bytes32)> {
    env.engine()
        .pending_approvals()
        .await
        .unwrap()
        .into_iter()
        .filter(|p| p.task == task)
        .flat_map(|p| p.calls)
        .map(|c| (c.call_id, c.preview))
        .collect()
}

fn pending_ids(e: &EngineEvent) -> Option<(String, Vec<String>)> {
    match e {
        EngineEvent::ApprovalPending { task, calls, .. } => Some((
            task.clone(),
            calls.iter().map(|c| c.call_id.clone()).collect(),
        )),
        _ => None,
    }
}

#[tokio::test]
async fn calls_decided_in_the_app_are_withdrawn_from_the_extension() {
    let mut env = Env::new().await;
    env.put("a.txt", "a");
    env.put("b.txt", "b");
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "m1", "tool": "fs.mkdir", "args": {"path": env.at("New")}},
            {"id": "mv1", "tool": "fs.move", "args": {"from": env.at("a.txt"), "to": env.at("New/a.txt")}},
            {"id": "d1", "tool": "fs.delete", "args": {"path": env.at("b.txt")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = task_of(&ap);
    assert_eq!(ap["calls"].as_array().unwrap().len(), 3);
    c.task_state("waiting_approval").await;
    c.sync().await;
    let _ = c.quiet(QUIET).await;

    // The app allows m1 and mv1, with the previews it was shown.
    let shown = app_previews(&env, &task).await;
    let calls: Vec<DecidedCall> = shown
        .iter()
        .filter(|(id, _)| id != "d1")
        .map(|(id, p)| DecidedCall {
            call_id: id.clone(),
            preview: *p,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    env.engine()
        .decide(&task, calls, true, Remember::Once)
        .await
        .unwrap();

    // The extension gets the cards of the decided calls, then an approval
    // with only d1, carrying the preview it was first offered with.
    let got = c.quiet(QUIET).await;
    let types: Vec<&str> = got.iter().map(|v| v["type"].as_str().unwrap()).collect();
    assert_eq!(types, ["cards", "approval"], "{got:#?}");
    let cards = got[0]["cards"].as_array().unwrap();
    let mut decided: Vec<&str> = cards
        .iter()
        .map(|c| c["call_id"].as_str().unwrap())
        .collect();
    decided.sort_unstable();
    assert_eq!(decided, ["m1", "mv1"]);
    assert!(cards.iter().all(|c| c["status"] == "waiting"));
    let left = &got[1];
    assert_eq!(left["task"], task.as_str());
    assert_eq!(left["tab"], 1);
    assert!(left.get("part").is_none() && left.get("parts").is_none());
    assert_eq!(left["calls"].as_array().unwrap().len(), 1);
    assert_eq!(left["calls"][0]["call_id"], "d1");
    assert_eq!(left["calls"][0]["preview"], ap["calls"][2]["preview"]);
    assert_eq!(left["calls"][0], ap["calls"][2]);
    // The app is told the same.
    let ev = env
        .event(|e| pending_ids(e).is_some_and(|(_, ids)| ids == ["d1"]))
        .await;
    assert_eq!(pending_ids(&ev).unwrap().0, task);

    // The extension's Deny of m1, sent before it saw that, decides nothing
    // and is answered with a code it can word plainly.
    let late = c.decide(&task, &["m1"], false, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], late.as_str());
    assert!(e["message"].as_str().unwrap().contains("m1"), "{e}");
    c.none_of("cards").await;
    let still = app_previews(&env, &task).await;
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].0, "d1");
    // A decision that mixes the late call with the waiting one decides
    // neither.
    c.decide(&task, &["m1", "d1"], false, "once").await;
    c.error("not_waiting").await;
    assert_eq!(app_previews(&env, &task).await.len(), 1);

    // Deciding the last call runs the step as decided.
    c.decide(&task, &["d1"], false, "once").await;
    c.task_state("running").await;
    env.event(|e| matches!(e, EngineEvent::ApprovalClosed { task: t } if *t == task))
        .await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "m1"), "ok");
    assert_eq!(status_of(&text, "mv1"), "ok");
    assert_eq!(status_of(&text, "d1"), "denied");
    assert!(env.path("New/a.txt").exists() && env.path("b.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn calls_decided_in_the_extension_are_withdrawn_from_the_app() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("B")}}
        ]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    env.event(|e| pending_ids(e).is_some_and(|(_, ids)| ids == ["c1", "c2"]))
        .await;
    let shown = app_previews(&env, &task).await;
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[0].0.as_str(), shown[1].0.as_str()), ("c1", "c2"));

    // The extension allows c1: the app is told only c2 still waits, with
    // the preview it already shows.
    c.decide(&task, &["c1"], true, "once").await;
    let ev = env
        .event(|e| matches!(e, EngineEvent::ApprovalPending { .. }))
        .await;
    let EngineEvent::ApprovalPending { task: t, calls, .. } = ev else {
        unreachable!()
    };
    assert_eq!(t, task);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].call_id, "c2");
    assert_eq!(calls[0].preview, shown[1].1);
    assert_eq!(app_previews(&env, &task).await, vec![shown[1].clone()]);

    // The app's answer for c1, made before it saw that, decides nothing.
    let e = env
        .engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "c1".into(),
                preview: shown[0].1,
            }],
            false,
            Remember::Once,
        )
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::Refused(_)), "{e}");
    assert!(e.to_string().contains("no longer waiting"), "{e}");
    c.card("c1", "waiting").await;
    c.none_of("send_text").await;

    // The app allows c2: the approval closes and the step runs.
    env.engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "c2".into(),
                preview: shown[1].1,
            }],
            true,
            Remember::Once,
        )
        .await
        .unwrap();
    env.event(|e| matches!(e, EngineEvent::ApprovalClosed { task: t } if *t == task))
        .await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    assert_eq!(status_of(&text_of(&st), "c2"), "ok");
    assert!(env.path("A").is_dir() && env.path("B").is_dir());
    env.stop().await;
}

/// Decides `ids` of `task` in the desktop app, with the previews it shows.
async fn app_decide(env: &Env, task: &str, ids: &[&str], allow: bool, remember: Remember) {
    let calls: Vec<DecidedCall> = app_previews(env, task)
        .await
        .into_iter()
        .filter(|(id, _)| ids.contains(&id.as_str()))
        .map(|(call_id, preview)| DecidedCall { call_id, preview })
        .collect();
    assert_eq!(calls.len(), ids.len());
    env.engine()
        .decide(task, calls, allow, remember)
        .await
        .unwrap();
}

/// Three folder makes offered together, then answered in two decisions on
/// one surface, in the order given. Returns the results text.
async fn answer_in_two(
    extension: bool,
    first: (&[&str], bool, &str),
    second: (&[&str], bool, &str),
) -> (Env, String, String) {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("B")}},
            {"id": "c3", "tool": "fs.mkdir", "args": {"path": env.at("C")}}
        ]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    for (ids, allow, remember) in [first, second] {
        if extension {
            c.decide(&task, ids, allow, remember).await;
        } else {
            let remember = if remember == "task" {
                Remember::Task
            } else {
                Remember::Once
            };
            app_decide(&env, &task, ids, allow, remember).await;
        }
    }
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    (env, task, text_of(&st))
}

#[tokio::test]
async fn a_denied_call_never_runs_whatever_another_call_of_the_batch_remembered() {
    for extension in [true, false] {
        let on = if extension { "extension" } else { "app" };
        // Allow c1 and c3 for the task, then deny c2.
        let (env, _, text) = answer_in_two(
            extension,
            (&["c1", "c3"], true, "task"),
            (&["c2"], false, "once"),
        )
        .await;
        assert_eq!(status_of(&text, "c1"), "ok", "{on}: {text}");
        assert_eq!(status_of(&text, "c2"), "denied", "{on}: {text}");
        assert_eq!(status_of(&text, "c3"), "skipped", "{on}: {text}");
        assert!(env.path("A").is_dir(), "{on}");
        assert!(!env.path("B").exists() && !env.path("C").exists(), "{on}");
        env.stop().await;

        // Deny c1 first, then allow the others for the task: nothing runs
        // and nothing is remembered.
        let (env, task, text) = answer_in_two(
            extension,
            (&["c1"], false, "once"),
            (&["c2", "c3"], true, "task"),
        )
        .await;
        assert_eq!(status_of(&text, "c1"), "denied", "{on}: {text}");
        assert_eq!(status_of(&text, "c2"), "skipped", "{on}: {text}");
        assert_eq!(status_of(&text, "c3"), "skipped", "{on}: {text}");
        assert!(!env.path("A").exists() && !env.path("B").exists(), "{on}");
        let tasks = env.engine().tasks().await.unwrap();
        let t = tasks.iter().find(|t| t.id == task).unwrap();
        let remembered = t.journal.as_ref().map(|j| j.remembered.clone());
        assert!(
            remembered.as_ref().is_none_or(Vec::is_empty),
            "{on}: {remembered:?}"
        );
        env.stop().await;

        // Allow all for the task in one decision, deny none: all run.
        let (env, _, text) = answer_in_two(
            extension,
            (&["c1", "c2"], true, "task"),
            (&["c3"], true, "once"),
        )
        .await;
        for id in ["c1", "c2", "c3"] {
            assert_eq!(status_of(&text, id), "ok", "{on}: {text}");
        }
        env.stop().await;

        // Deny all.
        let (env, _, text) = answer_in_two(
            extension,
            (&["c2", "c3"], false, "once"),
            (&["c1"], false, "once"),
        )
        .await;
        assert_eq!(status_of(&text, "c1"), "denied", "{on}: {text}");
        assert!(!env.path("A").exists() && !env.path("B").exists() && !env.path("C").exists());
        env.stop().await;
    }
}

#[tokio::test]
async fn a_delete_or_an_overwrite_cannot_be_allowed_for_the_rest_of_the_task() {
    let mut env = Env::new().await;
    env.put("a.txt", "a");
    env.put("b.txt", "b");
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "w1", "tool": "fs.write", "args": {"path": env.at("b.txt"), "content": "B", "overwrite": true}},
            {"id": "d1", "tool": "fs.delete", "args": {"path": env.at("a.txt")}},
            {"id": "m1", "tool": "fs.mkdir", "args": {"path": env.at("M")}}
        ]),
    )
    .await;
    let task = task_of(&c.approval(1).await);

    // Over the link: refused as a whole, nothing decided.
    for ids in [&["w1"][..], &["d1"], &["m1", "w1"]] {
        let id = c.decide(&task, ids, true, "task").await;
        let e = c.error("bad_message").await;
        assert_eq!(e["re"], id.as_str());
        assert!(e["message"].as_str().unwrap().contains("every time"), "{e}");
    }
    assert_eq!(app_previews(&env, &task).await.len(), 3);
    // In the app: the same.
    let shown = app_previews(&env, &task).await;
    let e = env
        .engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "w1".into(),
                preview: shown[0].1,
            }],
            true,
            Remember::Task,
        )
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::Refused(_)), "{e}");
    assert_eq!(app_previews(&env, &task).await.len(), 3);

    // A creating call may be allowed for the task; a denial with `task`
    // is taken as a denial and remembers nothing.
    c.decide(&task, &["m1"], true, "task").await;
    c.card("m1", "waiting").await;
    c.decide(&task, &["w1", "d1"], false, "task").await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "w1"), "denied", "{text}");
    c.deliver(&st).await;
    assert_eq!(std::fs::read_to_string(env.path("b.txt")).unwrap(), "b");
    let tasks = env.engine().tasks().await.unwrap();
    let t = tasks.iter().find(|t| t.id == task).unwrap();
    let remembered = t.journal.as_ref().map(|j| j.remembered.clone());
    assert!(
        remembered.as_ref().is_none_or(Vec::is_empty),
        "{remembered:?}"
    );
    env.stop().await;
}

/// A call blocked when the batch was planned stays not run, and the calls
/// after it are skipped, even if it would be allowed by the time the batch
/// runs (here: its folder was granted while the approval waited).
#[tokio::test]
async fn a_call_blocked_at_planning_stays_blocked_when_the_batch_runs() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("secret.txt"), "s").unwrap();
    let other_dir = fwd(other.path());
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.list", "args": {"path": other_dir}},
            {"id": "c3", "tool": "fs.mkdir", "args": {"path": format!("{other_dir}/X")}},
            {"id": "c4", "tool": "fs.mkdir", "args": {"path": env.at("B")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = task_of(&ap);
    // The blocked read c2 holds nothing back; the blocked change c3 holds
    // back the change after it.
    let offered: Vec<&str> = ap["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(offered, ["c1"], "{ap}");
    c.card("c2", "blocked").await;
    env.engine()
        .add_scope(&other_dir, Access::ReadWrite)
        .await
        .unwrap();
    c.decide(&task, &["c1"], true, "once").await;
    let skipped = c.card("c4", "skipped").await;
    assert_eq!(skipped["skipped_after"], "c3", "{skipped}");
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "ok", "{text}");
    assert_eq!(status_of(&text, "c2"), "blocked", "{text}");
    assert!(!result_of(&text, "c2").contains("secret.txt"), "{text}");
    assert_eq!(status_of(&text, "c3"), "blocked", "{text}");
    assert_eq!(status_of(&text, "c4"), "skipped", "{text}");
    assert!(result_of(&text, "c4").contains("call c3"), "{text}");
    assert!(!other.path().join("X").exists());
    assert!(!env.path("B").exists());
    env.stop().await;
}

/// A different reply under a turn whose call ids were already accepted (a
/// regenerated or edited reply, or the same conversation in a second tab)
/// runs nothing and is answered `turn_used`; the desktop app gets
/// `ReplyIgnored`. The very same reply sent again gets no answer.
#[tokio::test]
async fn a_new_reply_reusing_an_accepted_turn_runs_nothing_and_is_answered_turn_used() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let first = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    c.step(1, 1, first.clone()).await;
    c.sync().await;
    let _ = c.quiet(QUIET).await;

    // The same reply again: ignored without an answer.
    c.calls(1, 1, first).await;
    env.event(|e| matches!(e, EngineEvent::ReplyIgnored { turn: 1, .. }))
        .await;
    let got = c.quiet(QUIET).await;
    assert!(got.is_empty(), "no answer to the same reply: {got:#?}");

    // A different reply for the same turn that reuses call id c1.
    let regenerated = json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]);
    let id = c.calls(1, 1, regenerated.clone()).await;
    let ev = env
        .event(|e| matches!(e, EngineEvent::ReplyIgnored { turn: 1, .. }))
        .await;
    let EngineEvent::ReplyIgnored { reason, .. } = ev else {
        unreachable!()
    };
    assert!(reason.contains("already accepted"), "{reason}");
    let got = c.quiet(QUIET).await;
    assert_eq!(got.len(), 1, "exactly one answer: {got:#?}");
    let e = &got[0];
    assert_eq!(e["type"], "error");
    assert_eq!(e["code"], "turn_used");
    assert_eq!(e["re"], id.as_str());
    assert!(e.get("cause").is_none());
    assert!(e["message"].as_str().unwrap().contains("turn 1"), "{e}");
    assert!(!env.path("A").exists());

    // That regenerated reply reported again: now the same reply, no answer.
    c.calls(1, 1, regenerated).await;
    env.event(|e| matches!(e, EngineEvent::ReplyIgnored { turn: 1, .. }))
        .await;
    let got = c.quiet(QUIET).await;
    assert!(got.is_empty(), "{got:#?}");

    // The task goes on with the next turn.
    let st = c
        .step(
            1,
            2,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    assert!(!env.path("A").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_decision_after_the_approval_closed_is_not_waiting() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    let shown = app_previews(&env, &task).await;
    // The app decides the only call; the extension's answer comes late.
    env.engine()
        .decide(
            &task,
            vec![DecidedCall {
                call_id: "c1".into(),
                preview: shown[0].1,
            }],
            true,
            Remember::Once,
        )
        .await
        .unwrap();
    let late = c.decide(&task, &["c1"], false, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], late.as_str());
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    c.deliver(&st).await;

    // So is one for a task that has ended.
    c.reply(1, 2, "Done.").await;
    c.task_state("done").await;
    c.decide(&task, &["c1"], false, "once").await;
    c.error("not_waiting").await;
    env.stop().await;
}

#[tokio::test]
async fn approvals_can_be_answered_through_the_api() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = task_of(&ap);
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending[0].task, task);
    // The API's preview is the one the extension was shown.
    let preview = pending[0].calls[0].preview;
    assert_eq!(ap["calls"][0]["preview"], preview.to_text().as_str());
    let decided = |p: Bytes32| {
        vec![DecidedCall {
            call_id: "c1".into(),
            preview: p,
        }]
    };
    // A wrong preview decides nothing.
    let e = env
        .engine()
        .decide(&task, decided(Bytes32::new([9; 32])), true, Remember::Once)
        .await
        .unwrap_err();
    assert!(matches!(e, EngineError::PreviewMismatch { .. }), "{e}");
    assert_eq!(env.engine().pending_approvals().await.unwrap().len(), 1);
    assert!(!env.path("A").exists());
    env.engine()
        .decide(&task, decided(preview), true, Remember::Once)
        .await
        .unwrap();
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    assert!(
        env.engine()
            .decide(&task, decided(preview), true, Remember::Once)
            .await
            .is_err()
    );
    assert!(
        env.engine()
            .decide("t-none", decided(preview), true, Remember::Once)
            .await
            .is_err()
    );
    env.stop().await;
}

#[tokio::test]
async fn a_preview_is_bound_to_its_step_so_an_old_one_cannot_decide_a_new_call() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let mkdir = json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]);
    c.calls(1, 1, mkdir.clone()).await;
    let first = c.approval(1).await;
    let task = task_of(&first);
    let old = first["calls"][0]["preview"].clone();
    // The user speaks: the approval is cancelled. The AI asks again with
    // the same call id in the next turn.
    c.user(1, "wait").await;
    c.task_state("running").await;
    c.calls(1, 2, mkdir).await;
    let second = c.approval(1).await;
    assert_ne!(
        second["calls"][0]["preview"], old,
        "same preview in a new step"
    );
    c.decide_raw(
        &task,
        json!([{"call_id": "c1", "preview": old}]),
        true,
        "once",
    )
    .await;
    c.error("preview_mismatch").await;
    assert!(!env.path("A").exists());
    c.decide(&task, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    env.stop().await;
}

#[tokio::test]
async fn an_oversize_reply_is_answered_counted_and_reported() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let chat = c.chat(1);
    // The extension's form: no text, the size and the limit.
    c.send(
        json!({"type": "assistant_done", "tab": 1, "chat": chat, "turn": 1,
        "oversize": {"chars": 250_000, "limit": 170_000}, "complete": true}),
    )
    .await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert!(
        text.contains("Your reply was too large for Galamay to read: it has 250000 characters and the limit is 170000."),
        "{text}"
    );
    let ev = env
        .event(|e| matches!(e, EngineEvent::ReplyTooLarge { .. }))
        .await;
    assert_eq!(
        ev,
        EngineEvent::ReplyTooLarge {
            tab: 1,
            turn: 1,
            chars: 250_000,
            limit: 170_000
        }
    );
    c.deliver(&st).await;
    // A text over the limit is treated the same; it is the second format
    // error in a row, so the task pauses.
    let big = format!(
        "{}\n{}",
        block(json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}])),
        "x".repeat(170_001)
    );
    c.reply(1, 2, &big).await;
    let st = c.send_text(1).await;
    assert!(text_of(&st).contains("too large"));
    c.deliver(&st).await;
    let paused = c.task_state("paused").await;
    assert!(paused["reason"].as_str().unwrap().contains("too large"));
    assert!(!env.path("A").exists(), "nothing of an oversize reply runs");
    env.stop().await;
}

/// The user goes on with something else while a task is open: the approval
/// names what they wrote last.
#[tokio::test]
async fn an_approval_names_what_the_user_asked_last() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.user(1, "Run the tests").await;
    c.step(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.user(1, "Now make a folder B").await;
    c.calls(
        1,
        2,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("B")}}]),
    )
    .await;
    c.approval(1).await;
    let live = env.engine().live_tasks().await.unwrap();
    let waiting = env.engine().pending_approvals().await.unwrap();
    assert_eq!(live[0].goal, "Run the tests");
    assert_eq!(waiting[0].asked.as_deref(), Some("Now make a folder B"));
    env.stop().await;
}

#[tokio::test]
async fn task_goal_and_state_survive_a_restart() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.user(1, "Make a folder A").await;
    c.step(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.reply(1, 2, "Done.").await;
    let done = task_of(&c.task_state("done").await);
    c.chat_ready(2).await;
    c.user(2, "Make a folder B").await;
    c.calls(
        2,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("B")}}]),
    )
    .await;
    let waiting = task_of(&c.approval(2).await);
    // The request that started the task is the one the calls are for.
    assert_eq!(
        env.engine().pending_approvals().await.unwrap()[0].asked,
        None
    );
    c.close().await;
    env.restart().await;
    let tasks = env.engine().tasks().await.unwrap();
    let find = |id: &str| tasks.iter().find(|t| t.id == id).unwrap().clone();
    let d = find(&done);
    assert_eq!(d.goal, "Make a folder A");
    assert_eq!(d.state, Some(TaskState::Done));
    assert_eq!(d.tab, Some(1));
    assert!(d.journal.is_some() || d.state.is_some());
    let w = find(&waiting);
    assert_eq!(w.goal, "Make a folder B");
    assert_eq!(w.state, Some(TaskState::Stopped));
    assert!(w.reason.unwrap().contains("closed"));
    // Newest first. (A task cut off by a crash is in the galamayd tests,
    // which can kill the process.)
    assert_eq!(tasks[0].id, waiting);
    env.stop().await;
}

#[tokio::test]
async fn a_change_outside_every_scope_is_blocked_and_later_changes_skipped() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let outside = tempfile::tempdir().unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": format!("{}/X", fwd(outside.path()))}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c3", "tool": "fs.list", "args": {"path": env.dir()}}
        ]),
    )
    .await;
    let planned = c
        .expect("the planned cards", |v| {
            v["type"] == "cards"
                && v["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x["call_id"] == "c1" && x["status"] == "blocked")
        })
        .await;
    let of = |id: &str| {
        planned["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["call_id"] == id)
            .unwrap()
            .clone()
    };
    assert!(of("c1")["detail"]["text"].as_str().is_some());
    let waiting = of("c2");
    assert_eq!(waiting["status"], "waiting", "{waiting}");
    assert!(
        waiting["detail"]["text"]
            .as_str()
            .unwrap()
            .contains("call c1"),
        "{waiting}"
    );
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "blocked");
    assert_eq!(status_of(&text, "c2"), "skipped");
    assert_eq!(status_of(&text, "c3"), "ok", "a read after it still runs");
    assert!(
        !c.inbox.iter().any(|v| v["type"] == "approval"),
        "a change after a blocked change is not offered"
    );
    assert!(!env.path("A").exists());
    env.stop().await;
}

/// Section 9: a read that fails or is blocked holds nothing back; the calls
/// after it are offered and run.
#[tokio::test]
async fn a_blocked_or_failed_read_holds_nothing_back() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let outside = tempfile::tempdir().unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.list", "args": {"path": fwd(outside.path())}},
            {"id": "c2", "tool": "fs.read", "args": {"path": env.at("missing.txt")}},
            {"id": "c3", "tool": "fs.stat", "args": {"path": env.at("missing.txt")}},
            {"id": "c4", "tool": "fs.mkdir", "args": {"path": env.at("A")}}
        ]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = task_of(&ap);
    assert_eq!(ap["calls"][0]["call_id"], "c4", "{ap}");
    c.decide(&task, &["c4"], true, "once").await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "blocked", "{text}");
    assert_eq!(status_of(&text, "c2"), "error", "{text}");
    assert_eq!(status_of(&text, "c3"), "ok", "{text}");
    assert!(result_of(&text, "c3").contains("exists: no"), "{text}");
    assert_eq!(status_of(&text, "c4"), "ok", "{text}");
    assert!(env.path("A").is_dir());
    env.stop().await;
}

#[tokio::test]
async fn two_format_errors_in_a_row_pause_the_task_until_the_user_speaks() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let bad = "```galamay\n{\"calls\": [ {\"id\": \"c1\", \"tool\": \n```";
    c.reply(1, 1, bad).await;
    let st1 = c.send_text(1).await;
    let task = task_of(&st1);
    assert_eq!(st1["seq"], 1);
    assert!(text_of(&st1).contains("Nothing was run. Your tool call could not be read"));
    c.deliver(&st1).await;

    c.reply(1, 2, bad).await;
    let st2 = c.send_text(1).await;
    // Same text, new text: a new seq.
    assert_eq!(st2["text"], st1["text"]);
    assert_eq!(st2["seq"], 2);
    c.deliver(&st2).await;
    let paused = c.task_state("paused").await;
    assert_eq!(paused["task"], task.as_str());

    // While paused nothing runs.
    c.calls(
        1,
        3,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.none_of("send_text").await;

    // The user speaks: the task goes on.
    c.user(1, "Go on.").await;
    c.task_state("running").await;
    let st = c
        .step(
            1,
            4,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    assert_eq!(st["task"], task.as_str());
    assert_eq!(st["seq"], 3);
    env.stop().await;
}

#[tokio::test]
async fn a_step_that_parses_resets_the_format_error_count() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let bad = "```galamay\n{not json\n```";
    c.reply(1, 1, bad).await;
    c.task_state("running").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.step(
        1,
        2,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.reply(1, 3, bad).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.none_of("task_state").await;
    env.stop().await;
}

#[tokio::test]
async fn the_step_limit_pauses_the_task_after_forty_steps() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    let mut task = String::new();
    for turn in 1..=40u64 {
        let st = c.step(1, turn, list.clone()).await;
        assert_eq!(st["seq"], turn);
        task = task_of(&st);
    }
    let paused = c.task_state("paused").await;
    assert_eq!(paused["task"], task.as_str());
    assert!(paused["reason"].as_str().unwrap().contains("40"));
    c.calls(1, 41, list.clone()).await;
    c.none_of("send_text").await;
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live[0].steps, 40);
    c.user(1, "Keep going.").await;
    c.task_state("running").await;
    let st = c.step(1, 42, list).await;
    assert_eq!(st["task"], task.as_str());
    assert_eq!(env.engine().live_tasks().await.unwrap()[0].steps, 1);
    env.stop().await;
}

/// A node hook that holds the first call at its `pending` checkpoint until
/// released.
fn gate() -> (NodeOptions, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached_tx, reached_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let reached = Mutex::new(reached_tx);
    let release = Mutex::new(release_rx);
    let once = AtomicBool::new(false);
    let opts = NodeOptions {
        checkpoint: Some(Arc::new(move |cp: Checkpoint| {
            if cp == Checkpoint::Pending && !once.swap(true, Ordering::SeqCst) {
                let _ = reached.lock().unwrap().send(());
                let _ = release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(30));
            }
        })),
        ..NodeOptions::default()
    };
    (opts, reached_rx, release_tx)
}

#[tokio::test]
async fn stop_during_a_batch_lets_the_running_call_finish_and_starts_no_other() {
    let (opts, reached, release) = gate();
    let mut env = Env::with(opts, Limits::default()).await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": env.at("B")}}
        ]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["c1", "c2"], true, "once").await;
    tokio::task::spawn_blocking(move || reached.recv_timeout(Duration::from_secs(20)))
        .await
        .unwrap()
        .unwrap();
    c.card("c1", "running").await;
    c.send(json!({"type": "stop", "task": task})).await;
    let stopped = c.task_state("stopped").await;
    assert_eq!(stopped["task"], task.as_str());
    release.send(()).unwrap();
    c.card("c1", "done").await;
    let c2 = c.card("c2", "failed").await;
    assert!(
        c2["detail"]["text"]
            .as_str()
            .unwrap()
            .contains("task ended")
    );
    c.none_of("send_text").await;
    assert!(env.path("A").is_dir());
    assert!(!env.path("B").exists());
    env.stop().await;
}

#[tokio::test]
async fn the_user_speaking_during_an_approval_cancels_the_batch() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.user(1, "Wait, not that folder.").await;
    let card = c.card("c1", "denied").await;
    assert!(
        card["detail"]["text"]
            .as_str()
            .unwrap()
            .contains("cancelled")
    );
    c.task_state("running").await;
    c.none_of("send_text").await;
    c.decide(&task, &["c1"], true, "once").await;
    c.error("not_waiting").await;
    assert!(!env.path("A").exists());

    // The task stays open for the next step.
    let st = c
        .step(
            1,
            2,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    assert_eq!(st["task"], task.as_str());
    assert_eq!(st["seq"], 1);
    env.stop().await;
}

#[tokio::test]
async fn a_repeated_assistant_done_runs_nothing_twice() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let calls = json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("x.txt"), "content": "once"}}]);
    c.calls(1, 1, calls.clone()).await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["c1"], true, "task").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;

    // The same reply again, as after a page reload.
    c.calls(1, 1, calls.clone()).await;
    // Same turn and call id in a different reply.
    c.reply(1, 1, &format!("Again:\n{}", block(calls))).await;
    let got = c.quiet(QUIET).await;
    assert!(
        !got.iter()
            .any(|v| v["type"] == "send_text" || v["type"] == "approval"),
        "{got:#?}"
    );
    assert_eq!(env.engine().journal(&task).await.unwrap().len(), 1);
    assert_eq!(std::fs::read_to_string(env.path("x.txt")).unwrap(), "once");
    env.stop().await;
}

#[tokio::test]
async fn two_tabs_have_separate_tasks_and_seqs() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.chat_ready(2).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    c.calls(1, 1, list.clone()).await;
    c.calls(2, 1, list.clone()).await;
    let a = c.send_text(1).await;
    let b = c.send_text(2).await;
    assert_ne!(a["task"], b["task"]);
    assert_eq!(a["seq"], 1);
    assert_eq!(b["seq"], 1);
    c.deliver(&a).await;
    c.deliver(&b).await;
    // Ending one leaves the other open.
    c.reply(1, 2, "Done here.").await;
    c.task_state("done").await;
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].tab, 2);
    env.stop().await;
}

#[tokio::test]
async fn results_held_over_a_lost_connection_are_sent_again_with_the_same_seq() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    c.close().await;

    let mut c = env.session().await;
    c.none_of("send_text").await;
    c.tab_state(1, "ready").await;
    let again = c.send_text(1).await;
    assert_eq!(again["seq"], first["seq"]);
    assert_eq!(again["task"], first["task"]);
    assert_eq!(again["text"], first["text"]);
    assert_ne!(again["id"], first["id"]);
    // The task and its cards came back first.
    let state = c.task_state("running").await;
    assert_eq!(state["task"], first["task"]);
    c.card("c1", "done").await;
    c.deliver(&again).await;
    c.reply(1, 2, "Finished.").await;
    c.task_state("done").await;
    env.stop().await;
}

#[tokio::test]
async fn an_approval_waiting_over_a_lost_connection_is_offered_again() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.close().await;
    let mut c = env.ready(1).await;
    let ap = c.approval(1).await;
    assert_eq!(ap["task"], task.as_str());
    c.decide(&task, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    env.stop().await;
}

#[tokio::test]
async fn a_second_session_replaces_the_first() {
    let mut env = Env::new().await;
    let mut a = env.session().await;
    let _b = env.session().await;
    assert_eq!(a.closed_with().await, Some(1000));
    env.stop().await;
}

#[tokio::test]
async fn a_task_whose_tab_does_not_return_within_ten_minutes_fails() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let task = task_of(&c.send_text(1).await);
    c.close().await;
    env.advance(Duration::from_secs(599)).await;
    assert_eq!(env.engine().live_tasks().await.unwrap().len(), 1);
    env.advance(Duration::from_secs(2)).await;
    let ev = env
        .event(|e| {
            matches!(
                e,
                EngineEvent::Task {
                    state: TaskState::Failed,
                    ..
                }
            )
        })
        .await;
    let EngineEvent::Task { task: t, .. } = ev else {
        unreachable!()
    };
    assert_eq!(t, task);
    assert!(env.engine().live_tasks().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn a_tab_that_returns_in_time_keeps_its_task() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    c.close().await;
    env.advance(Duration::from_secs(300)).await;
    let mut c = env.ready(1).await;
    let again = c.send_text(1).await;
    assert_eq!(again["task"], first["task"]);
    c.deliver(&again).await;
    c.sync().await;
    // Ten minutes after the first loss; the tab came back in between.
    env.advance(Duration::from_secs(400)).await;
    assert_eq!(env.engine().live_tasks().await.unwrap().len(), 1);
    env.stop().await;
}

#[tokio::test]
async fn closing_the_chat_tab_stops_its_task() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.step(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.send(json!({"type": "chat_closed", "tab": 1})).await;
    let s = c.task_state("stopped").await;
    assert!(s["reason"].as_str().is_some());
    env.stop().await;
}

#[tokio::test]
async fn an_old_task_can_be_undone_after_the_engine_restarts() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let before = snapshot(env.root.path());
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A/B")}}]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["c1"], true, "once").await;
    c.send_text(1).await;
    c.close().await;
    env.restart().await;
    assert!(env.engine().live_tasks().await.unwrap().is_empty());
    assert!(
        env.engine()
            .tasks()
            .await
            .unwrap()
            .iter()
            .any(|t| t.id == task)
    );
    // Over the link, with the key from before the restart.
    let mut c = env.session().await;
    c.send(json!({"type": "undo", "task": task})).await;
    let report = c.expect_type("undo_report").await;
    assert_eq!(report["restored"], 1);
    assert_eq!(snapshot(env.root.path()), before);
    env.stop().await;
}

/// A read step is under way in the chat: its results were typed, and the AI
/// is writing its next reply.
async fn ai_at_work() -> (Env, common::Client, String) {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    let task = task_of(&st);
    (env, c, task)
}

fn one_more(env: &Env, id: &str) -> serde_json::Value {
    json!([{"id": id, "tool": "fs.mkdir", "args": {"path": env.at("A")}}])
}

#[tokio::test]
async fn after_a_stop_the_reply_the_ai_was_writing_starts_nothing() {
    let (mut env, mut c, task) = ai_at_work().await;
    env.engine().stop_task(&task).await.unwrap();
    let s = c.task_state("stopped").await;
    // The page is told to stop the AI too.
    assert_eq!(s["by_user"], true, "{s}");
    // It finished all the same.
    c.calls(1, 2, one_more(&env, "c2")).await;
    env.event(|e| matches!(e, EngineEvent::ReplyIgnored { turn: 2, reason, .. } if reason.starts_with("Stopped by the user.")))
        .await;
    // Nor does a reply it writes unasked, or one that cannot be read.
    c.calls(1, 3, one_more(&env, "c3")).await;
    c.reply(1, 4, "```galamay\n{\"calls\":\n```").await;
    c.none_of("approval").await;
    c.none_of("send_text").await;
    assert_eq!(env.engine().tasks().await.unwrap().len(), 1);
    // The user writes: the chat works again.
    c.user(1, "Go on, please.").await;
    c.calls(1, 5, one_more(&env, "c5")).await;
    let ask = c.approval(1).await;
    assert_ne!(task_of(&ask), task);
    env.stop().await;
}

#[tokio::test]
async fn a_stop_from_the_extension_and_an_undo_hold_the_same_way() {
    let (env, mut c, task) = ai_at_work().await;
    c.send(json!({"type": "stop", "task": task})).await;
    assert_eq!(c.task_state("stopped").await["by_user"], true);
    c.calls(1, 2, one_more(&env, "c2")).await;
    c.none_of("approval").await;
    env.stop().await;

    let (env, mut c, task) = ai_at_work().await;
    env.engine().undo(&task, None).await.unwrap();
    assert_eq!(c.task_state("stopped").await["by_user"], true);
    c.calls(1, 2, one_more(&env, "c2")).await;
    c.none_of("approval").await;
    env.stop().await;
}

#[tokio::test]
async fn a_stop_belongs_to_the_conversation_and_not_to_its_tab() {
    let (mut env, mut c, task) = ai_at_work().await;
    let chat = c.chat(1);
    env.engine().stop_task(&task).await.unwrap();
    c.task_state("stopped").await;
    // Another conversation in the tab is not the one that was stopped.
    c.new_chat(1, "another").await;
    c.calls(1, 1, one_more(&env, "n1")).await;
    c.approval(1).await;
    // Back in the first one, and in a second tab that shows it: still stopped.
    c.new_chat(1, &chat).await;
    c.reply_in(1, &chat, 2, &block(one_more(&env, "c2"))).await;
    c.new_chat(2, &chat).await;
    c.reply_in(2, &chat, 3, &block(one_more(&env, "c3"))).await;
    c.none_of("approval").await;
    // Also after a restart.
    env.restart().await;
    let mut c = env.session().await;
    c.new_chat(1, &chat).await;
    c.reply_in(1, &chat, 4, &block(one_more(&env, "c4"))).await;
    c.none_of("approval").await;
    c.user(1, "Go on, please.").await;
    c.reply_in(1, &chat, 5, &block(one_more(&env, "c5"))).await;
    c.approval(1).await;
    env.stop().await;
}

#[tokio::test]
async fn a_stop_that_comes_when_the_task_has_ended_still_holds() {
    let (env, mut c, task) = ai_at_work().await;
    // Work in another chat has nothing to do with it.
    c.chat_ready(2).await;
    c.calls(2, 1, one_more(&env, "other")).await;
    c.approval(2).await;
    c.reply(1, 2, "One moment.").await;
    c.task_state("done").await;
    env.engine().stop_task(&task).await.unwrap();
    c.calls(1, 3, one_more(&env, "c3")).await;
    c.none_of("approval").await;
    // Not while newer work of the user's goes on there.
    c.user(1, "Something else.").await;
    c.calls(1, 4, one_more(&env, "c4")).await;
    let ask = c.approval(1).await;
    env.engine().stop_task(&task).await.unwrap();
    c.decide(&task_of(&ask), &["c4"], false, "once").await;
    c.send_text(1).await;
    env.stop().await;
}

#[tokio::test]
async fn a_task_that_ended_by_itself_leaves_the_chat_as_it_was() {
    let (env, mut c, _) = ai_at_work().await;
    c.reply(1, 2, "All done.").await;
    let s = c.task_state("done").await;
    assert!(s.get("by_user").is_none(), "{s}");
    c.calls(1, 3, one_more(&env, "c3")).await;
    c.approval(1).await;
    env.stop().await;
}

#[tokio::test]
async fn undo_through_the_api_stops_an_open_task_first() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let report = env.engine().undo(&task, None).await.unwrap();
    assert_eq!(report.restored, 1);
    c.task_state("stopped").await;
    c.card("c1", "undone").await;
    assert!(!env.path("A").exists());
    env.stop().await;
}

#[tokio::test]
async fn send_text_seq_goes_up_by_one_per_new_text_in_a_task() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    for turn in 1..=3u64 {
        let st = c.step(1, turn, list.clone()).await;
        assert_eq!(st["seq"], turn);
    }
    env.stop().await;
}

#[tokio::test]
async fn two_identical_texts_in_a_row_get_different_seqs() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    let a = c.step(1, 1, list.clone()).await;
    let b = c.step(1, 2, list).await;
    assert_eq!(a["text"], b["text"]);
    assert_eq!(a["seq"], 1);
    assert_eq!(b["seq"], 2);
    env.stop().await;
}

/// Fails the attempt `st` (failure number `n`) and every later attempt
/// until the sixth failure, which pauses the task. Retries after the first
/// wait a little longer each time.
async fn fail_until_paused(env: &Env, c: &mut Client, mut st: Value, error: &str, mut n: u32) {
    loop {
        c.fail_delivery(&st, error).await;
        c.sync().await;
        if n == 6 {
            return;
        }
        env.advance(Duration::from_secs(25)).await;
        let next = c.send_text(1).await;
        assert_eq!(next["seq"], st["seq"]);
        st = next;
        n += 1;
    }
}

#[tokio::test]
async fn a_failed_delivery_is_sent_once_more_with_the_same_seq_then_pauses() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    c.fail_delivery(&first, "composer_not_found").await;
    let second = c.send_text(1).await;
    assert_eq!(second["seq"], first["seq"]);
    assert_eq!(second["text"], first["text"]);
    assert_ne!(second["id"], first["id"]);
    fail_until_paused(&env, &mut c, second, "composer_not_found", 2).await;
    let paused = c.task_state("paused").await;
    assert!(
        paused["reason"]
            .as_str()
            .unwrap()
            .contains("composer_not_found")
    );
    c.none_of("send_text").await;
    env.stop().await;
}

#[tokio::test]
async fn a_missing_delivery_answer_counts_as_a_failure_after_thirty_seconds() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.task_state("running").await;
    let first = c.send_text(1).await;
    env.advance(Duration::from_secs(29)).await;
    c.none_of("send_text").await;
    env.advance(Duration::from_secs(2)).await;
    let second = c.send_text(1).await;
    assert_eq!(second["seq"], first["seq"]);
    // An answer to the first attempt still counts.
    c.deliver(&first).await;
    c.sync().await;
    env.advance(Duration::from_secs(25)).await;
    c.none_of("send_text").await;
    c.none_of("task_state").await;
    env.stop().await;
}

/// Results name the chat they belong to. When the tab showed another one
/// before they were sent, they are not sent again by themselves, and Continue
/// types them once more.
#[tokio::test]
async fn results_name_their_chat_and_a_changed_chat_is_final() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    assert_eq!(first["chat"], json!("chat1"), "{first}");
    c.fail_delivery(&first, "chat_changed").await;
    let paused = c.task_state("paused").await;
    let reason = paused["reason"].as_str().unwrap();
    assert!(reason.contains("another chat"), "{reason}");
    c.none_of("send_text").await;
    c.user(1, "Go on.").await;
    c.task_state("running").await;
    env.stop().await;
}

/// The site turned the text into an attachment, which the extension
/// removed: nothing was sent, and sending it again would do the same. The
/// task pauses at once, in plain words, and the text is not sent again.
#[tokio::test]
async fn pasted_as_attachment_is_final_and_pauses_in_plain_words() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    c.fail_delivery(&first, "pasted_as_attachment").await;
    let paused = c.task_state("paused").await;
    let reason = paused["reason"].as_str().unwrap();
    assert!(reason.contains("attached file"), "{reason}");
    assert!(!reason.contains("pasted_as_attachment"), "{reason}");
    let ev = env
        .event(|e| {
            matches!(
                e,
                EngineEvent::Task {
                    state: TaskState::Paused,
                    ..
                }
            )
        })
        .await;
    let EngineEvent::Task { reason: shown, .. } = ev else {
        unreachable!()
    };
    assert_eq!(shown.as_deref(), Some(reason));
    c.none_of("send_text").await;
    // Not after a reconnect either.
    c.close().await;
    let mut c = env.ready(1).await;
    c.none_of("send_text").await;
    // The user's message lets the task go on.
    c.user(1, "Go on.").await;
    c.task_state("running").await;
    env.stop().await;
}

/// Nothing was typed: the same text is sent once more, with the same seq;
/// if that fails too, the task pauses in plain words.
#[tokio::test]
async fn not_inserted_and_not_recorded_are_sent_once_more_then_pause_in_plain_words() {
    for (error, words) in [
        ("not_inserted", "message box"),
        ("not_recorded", "could not record"),
    ] {
        let mut env = Env::new().await;
        env.grant(Access::Read).await;
        let mut c = env.ready(1).await;
        c.calls(
            1,
            1,
            json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
        let first = c.send_text(1).await;
        c.fail_delivery(&first, error).await;
        let second = c.send_text(1).await;
        assert_eq!(second["seq"], first["seq"], "{error}");
        assert_eq!(second["text"], first["text"], "{error}");
        fail_until_paused(&env, &mut c, second, error, 2).await;
        let paused = c.task_state("paused").await;
        let reason = paused["reason"].as_str().unwrap();
        assert!(reason.contains(words), "{error}: {reason}");
        assert!(reason.contains("nothing was"), "{error}: {reason}");
        assert!(!reason.contains(error), "{error}: {reason}");
        c.none_of("send_text").await;
        env.stop().await;
    }
}

#[tokio::test]
async fn no_resend_after_page_left_during_send() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let first = c.send_text(1).await;
    c.fail_delivery(&first, "page_left_during_send").await;
    let paused = c.task_state("paused").await;
    assert!(paused["reason"].as_str().unwrap().contains("chat"));
    c.none_of("send_text").await;
    // Not after a reconnect either.
    c.close().await;
    let mut c = env.ready(1).await;
    c.none_of("send_text").await;
    env.stop().await;
}

#[tokio::test]
async fn text_is_held_while_the_adapter_is_not_ready() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.tab_state(1, "captcha").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.task_state("running").await;
    c.card("c1", "done").await;
    c.none_of("send_text").await;
    env.advance(Duration::from_secs(45)).await;
    c.none_of("task_state").await;
    c.tab_state(1, "busy").await;
    let st = c.send_text(1).await;
    assert_eq!(st["seq"], 1);
    env.stop().await;
}

#[tokio::test]
async fn instructions_are_sent_again_when_the_scopes_change() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let dir = env.dir();
    env.grant(Access::ReadWrite).await;
    let ins = c.expect_type("instructions").await;
    let text = text_of(&ins);
    assert!(text.starts_with("[galamay instructions]"));
    let leaf = dir.rsplit('/').next().unwrap();
    assert!(text.contains(leaf), "{text}");
    env.engine().remove_scope(&dir).await.unwrap();
    let ins = c.expect_type("instructions").await;
    assert!(!text_of(&ins).contains(leaf));
    env.stop().await;
}

#[tokio::test]
async fn an_edit_then_a_move_of_the_same_file_in_one_batch_both_run() {
    let mut env = Env::new().await;
    env.put("draft.txt", "old");
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "w", "tool": "fs.write", "args": {"path": env.at("draft.txt"), "content": "new and longer", "overwrite": true}},
            {"id": "m", "tool": "fs.move", "args": {"from": env.at("draft.txt"), "to": env.at("final.txt")}}
        ]),
    )
    .await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["w", "m"], true, "once").await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "w"), "ok", "{text}");
    assert_eq!(status_of(&text, "m"), "ok", "{text}");
    assert_eq!(
        std::fs::read_to_string(env.path("final.txt")).unwrap(),
        "new and longer"
    );
    env.stop().await;
}

#[tokio::test]
async fn the_goal_is_the_latest_user_message() {
    let mut env = Env::new().await;
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;
    c.user(1, "first").await;
    c.user(1, &"x".repeat(800)).await;
    c.step(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live[0].goal, "x".repeat(500));
    env.stop().await;
}

#[tokio::test]
async fn a_new_chat_in_the_same_tab_restarting_turns_at_one_runs_its_calls() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.step(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    c.calls(
        1,
        2,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("Old")}}]),
    )
    .await;
    let old = task_of(&c.approval(1).await);

    // The user opens a new conversation in the same tab.
    c.new_chat(1, "second-chat").await;
    let stopped = c
        .expect("old task stopped", |v| {
            v["type"] == "task_state" && v["state"] == "stopped" && v["task"] == old.as_str()
        })
        .await;
    assert!(stopped["reason"].as_str().unwrap().contains("conversation"));
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    c.decide(&old, &["c1"], true, "once").await;
    c.error("not_waiting").await;

    // Turns start at 1 again, with the same call ids: they run.
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("New")}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let new = task_of(&ap);
    assert_ne!(new, old);
    c.decide(&new, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(st["task"], new.as_str());
    assert_eq!(st["seq"], 1);
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    assert!(env.path("New").is_dir());
    assert!(!env.path("Old").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_reload_of_the_same_chat_runs_nothing_twice() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let calls = json!([{"id": "c1", "tool": "fs.write", "args": {"path": env.at("x.txt"), "content": "once"}}]);
    c.calls(1, 1, calls.clone()).await;
    let task = task_of(&c.approval(1).await);
    c.decide(&task, &["c1"], true, "task").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.sync().await;

    // The page reloads: same chat, the same turns reported again.
    c.chat_ready(1).await;
    c.calls(1, 1, calls).await;
    let got = c.quiet(QUIET).await;
    assert!(
        !got.iter().any(|v| v["type"] == "send_text"
            || v["type"] == "approval"
            || (v["type"] == "task_state" && v["state"] == "stopped")),
        "{got:#?}"
    );
    assert_eq!(env.engine().journal(&task).await.unwrap().len(), 1);
    assert_eq!(env.engine().live_tasks().await.unwrap()[0].task, task);
    env.stop().await;
}

#[tokio::test]
async fn a_reply_from_another_chat_than_the_tab_shows_is_refused() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let id = c
        .reply_in(
            1,
            "some-other-chat",
            1,
            &block(json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}])),
        )
        .await;
    let e = c.error("bad_message").await;
    assert_eq!(e["re"], id.as_str());
    c.none_of("approval").await;
    assert!(env.engine().live_tasks().await.unwrap().is_empty());
    // A chat value outside the allowed characters is refused by decoding.
    c.reply_in(1, "bad chat!", 1, "hello").await;
    c.error("bad_message").await;
    env.stop().await;
}

#[tokio::test]
async fn a_folder_that_would_make_the_instruction_block_too_long_is_not_granted() {
    let env = Env::new().await;
    let before = env.engine().scopes().await.unwrap().len();
    let name = "f".repeat(150);
    let mut refused = None;
    for i in 0..2_000 {
        let dir = env.path(&format!("{name}{i:04}"));
        std::fs::create_dir(&dir).unwrap();
        match env.engine().add_scope(&fwd(&dir), Access::Read).await {
            Ok(_) => {}
            Err(EngineError::Refused(m)) => {
                refused = Some((i, m));
                break;
            }
            Err(e) => panic!("{e}"),
        }
    }
    // Section 3, "Frame size": the block stays at most 100,000 characters,
    // so `instructions` always fits one frame.
    let (granted, why) = refused.expect("a folder was refused");
    assert!(why.contains("100000 characters"), "{why}");
    let scopes = env.engine().scopes().await.unwrap();
    assert_eq!(
        scopes.len(),
        before + granted,
        "the refused folder is not kept"
    );
    assert!(granted > 300);
    env.stop().await;
}

/// Item 17: text for the AI writes the home folder as `~`: the folder list
/// and the result bodies Galamay writes, but never the content a file read
/// returns. Cards and the journal keep full paths. The setting turns it off.
#[tokio::test]
async fn the_home_folder_is_written_as_tilde_for_the_ai_only() {
    let root_parent = tempfile::tempdir().unwrap();
    // The canonical path, as the node writes it: a temporary folder may be
    // reached by a short 8.3 name (a CI runner's `RUNNER~1`) or a link.
    let home = std::fs::canonicalize(root_parent.path()).unwrap();
    let home = std::path::PathBuf::from(fwd(&home).trim_start_matches("//?/"));
    let opts = NodeOptions {
        home: Some(home.clone()),
        ..NodeOptions::default()
    };
    let mut env = Env::with(opts, Limits::default()).await;
    // The granted folder inside that home.
    let granted = home.join("Work");
    std::fs::create_dir(&granted).unwrap();
    let full = fwd(&granted);
    std::fs::write(granted.join("a.txt"), format!("see {full}/b.txt")).unwrap();
    let mut c = env.ready(1).await;
    env.engine()
        .add_scope(&full, Access::ReadWrite)
        .await
        .unwrap();
    let ins = text_of(&c.expect_type("instructions").await);
    assert!(ins.contains("\"~/Work\" (read and write)"), "{ins}");
    assert!(!ins.contains(&full), "{ins}");

    let read = json!([
        {"id": "r", "tool": "fs.read", "args": {"path": format!("{full}/a.txt")}},
        {"id": "s", "tool": "fs.stat", "args": {"path": "~/Work/missing.txt"}},
    ]);
    c.calls(1, 1, read.clone()).await;
    let st = c.send_text(1).await;
    let text = text_of(&st);
    let r = result_of(&text, "r");
    assert!(r.contains("\n~/Work/a.txt has"), "{r}");
    assert!(
        r.contains(&format!("see {full}/b.txt")),
        "the file's content is kept: {r}"
    );
    assert!(
        result_of(&text, "s").contains("\n~/Work/missing.txt\nexists: no"),
        "{text}"
    );
    // The card shows the result with the full path.
    let card = c.card("s", "done").await;
    assert!(card.to_string().contains(&full), "{card}");
    c.deliver(&st).await;

    // Off: every path in full.
    drop(c);
    env.home_as_tilde = false;
    env.restart().await;
    let mut c = env.session().await;
    let ins = text_of(&c.chat_ready(2).await);
    assert!(ins.contains(&full), "{ins}");
    c.calls(2, 1, read).await;
    let text = text_of(&c.send_text(2).await);
    assert!(
        result_of(&text, "r").contains(&format!(
            "
{full}/a.txt has"
        )),
        "{text}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_busy_chat_holds_the_results_and_a_reply_to_the_user_is_not_their_delivery() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    c.calls(1, 1, list.clone()).await;
    let mut st = c.send_text(1).await;
    let task = task_of(&st);
    // The AI still writes: the results wait, however long, and nothing
    // pauses (it used to pause after two failures).
    for _ in 0..10 {
        c.fail_delivery(&st, "chat_busy").await;
        c.sync().await;
        c.expect("waiting for the chat", |v| {
            v["type"] == "task_state" && v["activity"]["kind"] == "waiting_for_chat"
        })
        .await;
        env.advance(Duration::from_secs(3)).await;
        let next = c.send_text(1).await;
        assert_eq!(next["text"], st["text"]);
        assert_eq!(next["seq"], st["seq"]);
        st = next;
    }
    c.deliver(&st).await;

    // The user speaks while the results are typed, and the AI answers the
    // user before the delivery is confirmed: that answer is not taken as
    // the results' delivery, and it does not end the task.
    c.calls(1, 2, list.clone()).await;
    let st2 = c.send_text(1).await;
    c.user(1, "Wait, one thing first.").await;
    c.reply(1, 3, "Sure, go ahead.").await;
    c.none_of("send_text").await;
    c.deliver(&st2).await;
    let st4 = c.step(1, 4, list).await;
    assert_eq!(st4["task"], task.as_str());
    assert!(
        !c.quiet(Duration::from_millis(200))
            .await
            .iter()
            .any(|v| v["type"] == "task_state" && v["state"] == "paused")
    );
    env.stop().await;
}

#[tokio::test]
async fn results_that_could_not_be_typed_are_typed_again_on_continue() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": env.dir()}}]);
    c.calls(1, 1, list).await;
    let mut st = c.send_text(1).await;
    let task = task_of(&st);
    for _ in 0..5 {
        c.fail_delivery(&st, "not_inserted").await;
        c.sync().await;
        env.advance(Duration::from_secs(25)).await;
        st = c.send_text(1).await;
    }
    c.fail_delivery(&st, "not_inserted").await;
    let paused = c.task_state("paused").await;
    let what = paused["activity"]["text"].as_str().unwrap();
    assert_eq!(paused["activity"]["kind"], "paused");
    assert!(
        what.contains("Press Continue to type the results again"),
        "{what}"
    );
    c.send(json!({"type": "resume", "task": task})).await;
    c.task_state("running").await;
    let again = c.send_text(1).await;
    assert_eq!(again["text"], st["text"]);
    c.deliver(&again).await;
    c.send(json!({"type": "resume", "task": task})).await;
    c.error("not_waiting").await;
    env.stop().await;
}

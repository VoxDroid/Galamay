//! The task list as people see it (section 6, "Task list"): kept per chat and
//! per task, sent to the side panel in `task_state.todo`, shown while the
//! changes of its reply still wait, and never marked done by a reply whose
//! change failed or was denied.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, SafetySettings, TodoCount};
use serde_json::{Value, json};

fn list(id: &str, items: &[(&str, &str)]) -> Value {
    let items: Vec<Value> = items
        .iter()
        .map(|(text, status)| json!({"text": text, "status": status}))
        .collect();
    json!({"id": id, "tool": "todo.write", "args": {"items": items}})
}

fn write(env: &Env, id: &str, name: &str) -> Value {
    json!({"id": id, "tool": "fs.write", "args": {"path": env.at(name), "content": "x"}})
}

/// The next `task_state` that carries a list.
async fn told(c: &mut Client) -> Value {
    c.expect("a task_state with a list", |v| {
        v["type"] == "task_state" && v["todo"].is_object()
    })
    .await
}

fn texts(env_list: &galamay_engine::TodoList) -> Vec<(&str, &str)> {
    env_list
        .items
        .iter()
        .map(|i| (i.text.as_str(), i.status.as_str()))
        .collect()
}

#[tokio::test]
async fn each_task_keeps_its_own_list_and_history_says_how_far_it_came() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                list("t", &[("Read", "done"), ("Write", "doing")]),
                write(&env, "w", "a.txt"),
            ]),
        )
        .await;
    let first = st["task"].as_str().unwrap().to_owned();
    let state = told(&mut c).await;
    assert_eq!(state["task"], first.as_str());
    assert_eq!(state["state"], "running");
    assert_eq!(state["by_user"], Value::Null);
    assert_eq!(
        state["todo"],
        json!({"items": [
            {"text": "Read", "status": "done"},
            {"text": "Write", "status": "doing"},
        ]})
    );
    c.reply(1, 2, "Done.").await;
    c.task_state("done").await;

    c.user(1, "And more.").await;
    let st = c
        .step(1, 3, json!([list("t", &[("Look again", "todo")])]))
        .await;
    let second = st["task"].as_str().unwrap().to_owned();
    assert_ne!(first, second);
    let engine = env.engine();
    assert_eq!(
        texts(&engine.task_todo(&first).unwrap()),
        [("Read", "done"), ("Write", "doing")]
    );
    let now = engine.task_todo(&second).unwrap();
    assert_eq!(now.task.as_deref(), Some(second.as_str()));
    assert_eq!(texts(&now), [("Look again", "todo")]);
    assert_eq!(engine.task_todo("no-such-task"), None);
    // The chat's list is the latest, and says which task wrote it.
    assert_eq!(engine.todo_lists().await.unwrap(), [now]);

    let tasks = engine.tasks().await.unwrap();
    let of = |id: &str| tasks.iter().find(|t| t.id == id).unwrap();
    assert_eq!(of(&first).todo, Some(TodoCount { done: 1, total: 2 }));
    assert_eq!(of(&second).todo, Some(TodoCount { done: 0, total: 1 }));
    let undoable = |id: &str| of(id).journal.as_ref().map_or(0, |j| j.undoable);
    assert_eq!(undoable(&first), 1);
    assert_eq!(undoable(&second), 0);
    engine.undo(&first, None).await.unwrap();
    let tasks = engine.tasks().await.unwrap();
    let undone = tasks.iter().find(|t| t.id == first).unwrap();
    assert_eq!(undone.journal.as_ref().unwrap().undoable, 0);
    env.stop().await;
}

#[tokio::test]
async fn the_ai_is_told_what_was_changed_to_keep_its_list() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let st = c
        .step(1, 1, json!([list("t", &[("Ship it", "soon")])]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(
        result_of(text, "t")
            .contains("Items whose status is not todo, doing or done, listed as todo: 1."),
        "{text}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_list_is_not_written_after_a_change_that_did_not_succeed() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    // A read that fails holds nothing back.
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "r", "tool": "fs.read", "args": {"path": env.at("none.txt")}},
                list("t", &[("Write it", "doing")]),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "t"), "ok", "{text}");
    let task = st["task"].as_str().unwrap().to_owned();
    let st = c
        .step(
            1,
            2,
            json!([
                {"id": "e", "tool": "fs.edit", "args": {"path": env.at("none.txt"), "edits": [{"old": "a", "new": "b"}]}},
                list("t", &[("Write it", "done")]),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "t"), "skipped", "{text}");
    assert!(
        result_of(text, "t").contains(
            "The task list was not changed, because call e did not succeed. Send it again with what is really done."
        ),
        "{text}"
    );
    assert_eq!(
        texts(&env.engine().task_todo(&task).unwrap()),
        [("Write it", "doing")]
    );
    env.stop().await;
}

#[tokio::test]
async fn the_list_before_the_changes_shows_while_they_wait_and_a_denial_keeps_it() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            list("a", &[("Write a", "doing")]),
            write(&env, "w", "a.txt"),
            list("b", &[("Write a", "done")]),
        ]),
    )
    .await;
    let state = told(&mut c).await;
    assert_eq!(state["todo"]["items"][0]["status"], "doing", "{state}");
    let approval = c.approval(1).await;
    let task = approval["task"].as_str().unwrap().to_owned();
    assert_eq!(state["task"], task.as_str());
    let chat_list = env.engine().todo_lists().await.unwrap();
    assert_eq!(texts(&chat_list[0]), [("Write a", "doing")]);

    c.decide(&task, &["w"], false, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "a"), "ok", "{text}");
    assert_eq!(status_of(text, "w"), "denied", "{text}");
    assert_eq!(status_of(text, "b"), "skipped", "{text}");
    assert_eq!(
        texts(&env.engine().task_todo(&task).unwrap()),
        [("Write a", "doing")]
    );
    env.stop().await;
}

#[tokio::test]
async fn a_list_that_cannot_be_read_and_one_after_a_change_are_not_written_early() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "bad", "tool": "todo.write", "args": {"items": []}},
            write(&env, "w", "a.txt"),
            list("after", &[("Later", "todo")]),
        ]),
    )
    .await;
    c.approval(1).await;
    assert!(env.engine().todo_lists().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn the_list_is_told_again_after_welcome_with_secrets_masked() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let secret = "PASSWORD=hunter2hunter2";
    c.step(1, 1, json!([list("t", &[(secret, "todo")])])).await;
    let state = told(&mut c).await;
    let task = state["task"].as_str().unwrap().to_owned();
    let masked = state["todo"]["items"][0]["text"].as_str().unwrap();
    assert!(!masked.contains("hunter2"), "{masked}");
    assert!(masked.contains("[masked by Galamay]"), "{masked}");
    // The desktop app keeps the real text.
    assert_eq!(
        texts(&env.engine().task_todo(&task).unwrap()),
        [(secret, "todo")]
    );
    c.close().await;

    for (mask, want) in [(true, masked.to_owned()), (false, secret.to_owned())] {
        let settings = SafetySettings {
            mask_secrets: mask,
            ..env.engine().safety_settings()
        };
        env.engine().set_safety_settings(settings).await.unwrap();
        let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
        c.hello(env.port(), &env.token.unwrap()).await.unwrap();
        let (before, _) = c.after_welcome().await;
        let state = before
            .iter()
            .find(|m| m["type"] == "task_state" && m["task"] == task.as_str())
            .unwrap();
        assert_eq!(state["todo"]["items"][0]["text"], want.as_str(), "{state}");
        c.close().await;
    }
    env.stop().await;
}

fn over(env: &Env, id: &str, name: &str) -> Value {
    json!({"id": id, "tool": "fs.write", "args": {"path": env.at(name), "content": "y", "overwrite": true}})
}

#[tokio::test]
async fn a_list_between_two_writes_of_one_file_is_written() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    std::fs::write(env.path("a.txt"), "old").unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                over(&env, "w", "a.txt"),
                list("t", &[("Write twice", "doing")]),
                {"id": "r", "tool": "todo.read", "args": {}},
                over(&env, "again", "a.txt"),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    for id in ["w", "t", "r", "again"] {
        assert_eq!(status_of(text, id), "ok", "{text}");
    }
    assert!(result_of(text, "r").contains("Write twice"), "{text}");
    let task = st["task"].as_str().unwrap();
    assert_eq!(
        texts(&env.engine().task_todo(task).unwrap()),
        [("Write twice", "doing")]
    );
    env.stop().await;
}

#[tokio::test]
async fn a_list_between_two_writes_of_one_file_is_left_out_when_the_first_fails() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    std::fs::write(env.path("a.txt"), "old").unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            over(&env, "w", "a.txt"),
            list("t", &[("Write twice", "done")]),
            {"id": "r", "tool": "todo.read", "args": {}},
            over(&env, "again", "a.txt"),
        ]),
    )
    .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    // The file is not the one that was shown any more.
    std::fs::write(env.path("a.txt"), "changed meanwhile").unwrap();
    c.decide(&task, &["w", "again"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_ne!(status_of(text, "w"), "ok", "{text}");
    assert_eq!(status_of(text, "t"), "skipped", "{text}");
    assert!(
        result_of(text, "t").contains("call w did not succeed"),
        "{text}"
    );
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    assert_eq!(env.engine().task_todo(&task), None);
    env.stop().await;
}

#[tokio::test]
async fn a_list_among_writes_left_out_by_an_earlier_failure_is_left_out_too() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    std::fs::write(env.path("a.txt"), "old").unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "no", "tool": "fs.edit", "args": {"path": env.at("a.txt"), "edits": [{"old": "not there", "new": "x"}]}},
                over(&env, "w", "a.txt"),
                list("t", &[("Write twice", "done")]),
                {"id": "r", "tool": "todo.read", "args": {}},
                over(&env, "again", "a.txt"),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_ne!(status_of(text, "no"), "ok", "{text}");
    for id in ["w", "t", "again"] {
        assert_eq!(status_of(text, id), "skipped", "{text}");
    }
    assert!(
        result_of(text, "t").contains("call no did not succeed"),
        "{text}"
    );
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    assert_eq!(env.engine().task_todo(st["task"].as_str().unwrap()), None);
    env.stop().await;
}

/// A command that runs for longer than the call waits for it.
fn slow(env: &Env, id: &str) -> Value {
    let (program, args) = if cfg!(windows) {
        ("ping", json!(["-n", "30", "127.0.0.1"]))
    } else {
        ("sleep", json!(["30"]))
    };
    json!({"id": id, "tool": "proc.run", "args": {
        "program": program, "args": args, "cwd": env.dir(), "wait_secs": 1
    }})
}

#[tokio::test]
async fn a_list_after_a_command_that_still_runs_is_written_and_says_so() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([slow(&env, "p"), list("t", &[("Install", "doing")])]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "p"), "running", "{text}");
    assert_eq!(status_of(text, "t"), "ok", "{text}");
    assert!(
        result_of(text, "t")
            .contains("Call p still runs: mark its step done only once it has ended."),
        "{text}"
    );
    let task = st["task"].as_str().unwrap().to_owned();
    assert_eq!(
        texts(&env.engine().task_todo(&task).unwrap()),
        [("Install", "doing")]
    );
    // A change left out because of it did not happen, so the list waits.
    let st = c
        .step(
            1,
            2,
            json!([
                slow(&env, "q"),
                write(&env, "w", "a.txt"),
                list("t", &[("Install", "done")]),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "skipped", "{text}");
    assert_eq!(status_of(text, "t"), "skipped", "{text}");
    assert!(
        result_of(text, "t").contains("call w did not succeed"),
        "{text}"
    );
    env.engine().stop_task(&task).await.unwrap();
    env.stop().await;
}

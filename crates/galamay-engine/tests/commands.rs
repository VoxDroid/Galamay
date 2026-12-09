//! Commands (section 6, "Commands"): the per-folder switch, approval of
//! every `proc.run`, a command in the foreground and in the background,
//! reading, listing and stopping it, and the process news in results.

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, LocalTime, ProcessSettings};
use serde_json::json;

fn run(env: &Env, id: &str, args: serde_json::Value) -> serde_json::Value {
    let mut a = args;
    a["cwd"] = json!(env.dir());
    json!({"id": id, "tool": "proc.run", "args": a})
}

#[tokio::test]
async fn commands_are_off_until_the_user_turns_them_on_for_a_folder() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([run(
                &env,
                "r",
                json!({"program": "cmd", "args": ["/c", "echo hi"]})
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "blocked", "{text}");
    // The switch is per read and write folder.
    let scope = env.engine().set_commands(&env.dir(), true).await.unwrap();
    assert!(scope.commands);
    env.stop().await;
}

#[tokio::test]
async fn a_command_asks_every_time_and_cannot_be_allowed_for_the_task() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([run(
            &env,
            "r",
            json!({"program": "cmd", "args": ["/c", "echo hi"]})
        )]),
    )
    .await;
    let ap = c.approval(1).await;
    let call = &ap["calls"][0];
    assert_eq!(call["risk"], "run", "{ap}");
    assert_eq!(call["reversible"], false);
    assert!(
        call["command"]["line"]
            .as_str()
            .unwrap()
            .contains("echo hi")
    );
    assert!(call.get("content").is_none());
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["r"], true, "task").await;
    c.error("bad_message").await;
    c.decide(&task, &["r"], true, "once").await;
    // The card says how the command ended, then its last output.
    let card = c.card("r", "done").await;
    let detail = card["detail"]["text"].as_str().unwrap();
    assert!(detail.starts_with("Exit code 0 after "), "{detail}");
    assert!(detail.contains("\n\nhi"), "{detail}");
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    assert!(result_of(text, "r").contains("hi"), "{text}");
    assert!(text.contains("Local time: "), "{text}");
    c.deliver(&st).await;
    env.stop().await;
}

#[tokio::test]
async fn background_processes_are_read_listed_stopped_and_reported() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.engine()
        .set_process_settings(ProcessSettings {
            local_time: LocalTime::Off,
            ..env.engine().process_settings()
        })
        .await
        .unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([run(
                &env,
                "r",
                json!({
                    "program": "cmd",
                    "args": ["/c", "echo started& ping -n 60 127.0.0.1 >nul"],
                    "background": true,
                    "wait_secs": 10,
                    "until": "started"
                })
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    let body = result_of(text, "r");
    assert!(body.contains("process: p1"), "{body}");
    assert!(body.contains("state: running"), "{body}");
    assert!(!text.contains("Local time: "), "{text}");

    let st = c
        .step(
            1,
            2,
            json!([
                {"id": "l", "tool": "proc.list"},
                {"id": "t", "tool": "proc.read", "args": {"id": "p1", "tail": 5}},
                {"id": "s", "tool": "proc.stop", "args": {"id": "p1"}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(result_of(text, "l").contains("p1"), "{text}");
    assert!(result_of(text, "t").contains("started"), "{text}");
    assert!(result_of(text, "s").contains("stopped by you"), "{text}");

    let list = env.engine().processes().await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].running);
    assert_eq!(list[0].stopped_by.as_deref(), Some("ai"));
    // Paths people and the AI read carry no verbatim prefix.
    for shown in [&list[0].program, &list[0].cwd, &list[0].line] {
        assert!(!shown.contains("?\\"), "{shown}");
        assert!(!shown.contains("//?/"), "{shown}");
    }
    assert!(!list[0].cwd.contains('\\'), "{}", list[0].cwd);
    assert!(!result_of(text, "t").contains("?\\"), "{text}");

    // Another chat cannot touch it.
    c.chat_ready(2).await;
    let st = c
        .step(
            2,
            1,
            json!([{"id": "x", "tool": "proc.read", "args": {"id": "p1"}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "x"), "error", "{text}");
    assert!(result_of(text, "x").contains("not a process of this chat"));
    env.stop().await;
}

#[tokio::test]
async fn a_background_command_that_ends_later_updates_its_card() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([run(
                &env,
                "r",
                json!({
                    "program": "cmd",
                    "args": ["/c", "echo started& ping -n 3 127.0.0.1 >nul& echo finished"],
                    "background": true,
                    "wait_secs": 10,
                    "until": "started"
                })
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    let update = c
        .expect("the card's ending", |v| {
            v["type"] == "cards"
                && v["cards"].as_array().unwrap().iter().any(|c| {
                    c["call_id"] == "r"
                        && c["detail"]["text"]
                            .as_str()
                            .is_some_and(|t| t.starts_with("Exit code 0 after "))
                })
        })
        .await;
    let card = &update["cards"][0];
    assert_eq!(card["status"], "done", "{card}");
    assert!(
        card["detail"]["text"]
            .as_str()
            .unwrap()
            .contains("finished"),
        "{card}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_foreground_command_past_its_wait_goes_on_in_the_background() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                run(&env, "r", json!({"program": "ping", "args": ["-n", "4", "127.0.0.1"], "wait_secs": 1})),
                {"id": "m", "tool": "fs.mkdir", "args": {"path": env.at("after")}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "running", "{text}");
    assert_eq!(status_of(text, "m"), "skipped", "{text}");
    // When it ends, the next results carry the news.
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    let st = c
        .step(
            1,
            2,
            json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(text.contains("[processes]\np1 "), "{text}");
    assert!(text.contains("exited with code 0"), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn find_program_searches_path_as_proc_run_does() {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let cmd = env.engine().find_program("cmd").await.unwrap().unwrap();
    assert!(
        cmd.to_ascii_lowercase().ends_with("/system32/cmd.exe"),
        "{cmd}"
    );
    assert!(!cmd.contains('?'), "{cmd}");
    assert_eq!(
        env.engine().find_program("cmd.exe").await.unwrap(),
        Some(cmd)
    );
    assert_eq!(
        env.engine()
            .find_program("galamay-no-such-program")
            .await
            .unwrap(),
        None
    );
    // Only bare names; never the working folder.
    assert_eq!(
        env.engine()
            .find_program("C:/Windows/notepad.exe")
            .await
            .unwrap(),
        None
    );
    assert_eq!(env.engine().find_program("./x").await.unwrap(), None);
    // A program in a granted folder that is not on PATH is not found.
    env.put("here.cmd", "@echo off");
    assert_eq!(env.engine().find_program("here").await.unwrap(), None);
    env.stop().await;
}

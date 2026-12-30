//! Commands (section 6, "Commands"): the per-folder switch, approval of
//! every `proc.run`, a command in the foreground and in the background,
//! reading, listing and stopping it, and the process news in results.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, LocalTime, ProcessSettings, SavedCommand};
use serde_json::json;

fn run(env: &Env, id: &str, args: serde_json::Value) -> serde_json::Value {
    let mut a = args;
    let given: Vec<String> = serde_json::from_value(a["args"].clone()).unwrap_or_default();
    let (program, args) = native(a["program"].as_str().unwrap(), &given);
    a["program"] = json!(program);
    a["args"] = json!(args);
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
    // To the AI "you" is the AI; the user's list says who it was.
    assert_eq!(list[0].state, "stopped by the AI");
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
async fn the_user_tells_the_ai_about_a_process_in_its_own_chat_only() {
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
                    "args": ["/c", "echo started& ping -n 60 127.0.0.1 >nul"],
                    "background": true, "wait_secs": 10, "until": "started"
                })
            )]),
        )
        .await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "r"), "ok");
    // Until the engine has read the delivery, the chat counts as busy.
    c.sync().await;
    let engine = env.engine();

    // The message names the process and how it stands, and holds none of its output.
    for (note, want) in [
        (
            "  Use port 5000 instead.  ",
            "About process p1 (it is still running): Use port 5000 instead.",
        ),
        (
            "",
            "Look at process p1 (it is still running): read its output with proc.read, tell me how it is going, and say what you would do if something is wrong.",
        ),
    ] {
        let answer = async {
            let say = c.expect_type("say").await;
            c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
                .await;
            say
        };
        let (told, say) = tokio::join!(engine.tell_about_process("p1", note), answer);
        told.unwrap();
        assert_eq!(say["tab"], 1);
        assert_eq!(say["text"], want);
        assert_eq!(say["chat"], c.chat(1));
    }

    // Nothing is sent for a process that is not there, a message that cannot be typed, or a long one.
    for (id, note) in [
        ("p9", "x".to_owned()),
        ("p1", "a\u{1b}b".to_owned()),
        ("p1", "x".repeat(2_001)),
    ] {
        engine.tell_about_process(id, &note).await.unwrap_err();
    }
    // Nor into another chat that took its tab.
    c.new_chat(1, "another-chat").await;
    let refused = engine.tell_about_process("p1", "x").await.unwrap_err();
    assert!(refused.to_string().contains("another chat"), "{refused}");
    let after = c.quiet(std::time::Duration::from_millis(100)).await;
    assert!(after.iter().all(|m| m["type"] != "say"), "{after:?}");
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
    let (name, end) = if cfg!(windows) {
        ("cmd", "/system32/cmd.exe")
    } else {
        ("sh", "/bin/sh")
    };
    let cmd = env.engine().find_program(name).await.unwrap().unwrap();
    assert!(cmd.to_ascii_lowercase().ends_with(end), "{cmd}");
    assert!(!cmd.contains('?'), "{cmd}");
    #[cfg(windows)]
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

/// The `cards` update that carries a running card for `call` with an
/// `ends_at` for which `pred` holds.
async fn running_card(c: &mut Client, call: &str, pred: impl Fn(i64) -> bool) -> serde_json::Value {
    let found = c
        .expect("a running card with ends_at", |v| {
            v["type"] == "cards"
                && v["cards"].as_array().unwrap().iter().any(|k| {
                    k["call_id"] == call
                        && k["status"] == "running"
                        && k["ends_at"].as_i64().is_some_and(&pred)
                })
        })
        .await;
    found["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["call_id"] == call && k["ends_at"].as_i64().is_some_and(&pred))
        .unwrap()
        .clone()
}

#[tokio::test]
async fn the_card_of_a_foreground_command_shows_when_its_wait_ends() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([run(
            &env,
            "r",
            json!({"program": "ping", "args": ["-n", "60", "127.0.0.1"], "wait_secs": 20})
        )]),
    )
    .await;
    let card = running_card(&mut c, "r", |_| true).await;
    let started = card["started_at"].as_i64().unwrap();
    let ends = card["ends_at"].as_i64().unwrap();
    // The wait is 20 seconds from the start of the command.
    assert!(
        (ends - started - 20_000).abs() < 4_000,
        "started {started}, ends {ends}"
    );
    // The user gives it 30 more seconds: the card follows.
    env.engine().more_time("p1", 30).await.unwrap();
    let card = running_card(&mut c, "r", |e| e > ends + 25_000).await;
    let ends2 = card["ends_at"].as_i64().unwrap();
    assert!((ends2 - ends - 30_000).abs() < 2_000, "{ends} -> {ends2}");
    // A limit that comes sooner than the wait is the end the card shows.
    env.engine()
        .set_process_limit("p1", Some(30))
        .await
        .unwrap();
    let card = running_card(&mut c, "r", |e| e < ends2 - 10_000).await;
    assert!(card["ends_at"].as_i64().unwrap() - started < 34_000);
    env.engine().stop_process("p1").await.unwrap();
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    env.stop().await;
}

#[tokio::test]
async fn the_card_of_a_background_command_shows_an_end_only_when_it_has_a_limit() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    // With a limit.
    c.calls(
        1,
        1,
        json!([run(
            &env,
            "r",
            json!({"program": "ping", "args": ["-n", "200", "127.0.0.1"],
                "background": true, "wait_secs": 5, "limit_secs": 600, "until": "Pinging"})
        )]),
    )
    .await;
    let card = running_card(&mut c, "r", |_| true).await;
    let started = card["started_at"].as_i64().unwrap();
    assert!(
        (card["ends_at"].as_i64().unwrap() - started - 600_000).abs() < 4_000,
        "{card}"
    );
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    env.engine().stop_process("p1").await.unwrap();
    // Without one: no card of the call ever carries an end.
    c.calls(
        1,
        2,
        json!([run(
            &env,
            "q",
            json!({"program": "ping", "args": ["-n", "200", "127.0.0.1"],
                "background": true, "wait_secs": 5, "until": "Pinging"})
        )]),
    )
    .await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let cards: Vec<serde_json::Value> = c
        .inbox
        .iter()
        .filter(|v| v["type"] == "cards")
        .flat_map(|v| v["cards"].as_array().unwrap().clone())
        .filter(|k| k["call_id"] == "q")
        .collect();
    assert!(!cards.is_empty());
    assert!(
        cards
            .iter()
            .all(|k| k.get("ends_at").is_none_or(serde_json::Value::is_null)),
        "{cards:?}"
    );
    env.engine().stop_process("p2").await.unwrap();
    env.stop().await;
}

/// The refusal for an engine that runs with administrator rights. The other
/// tests of this file say "not elevated" (the harness does), so they do not
/// depend on who runs them; this one says "elevated" and checks the refusal.
#[tokio::test]
async fn an_engine_that_runs_as_administrator_runs_no_commands() {
    let mut env = Env::new().await;
    if let Some(e) = env.engine.take() {
        e.stop().await;
    }
    let mut cfg = config(
        env.data.path(),
        env.clock.clone(),
        env.node_options.clone(),
        env.limits.clone(),
    );
    cfg.elevated = Some(true);
    let e = galamay_engine::Engine::start(cfg).await.unwrap();
    env.events = e.subscribe();
    env.engine = Some(e);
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
                json!({"program": "cmd", "args": ["/c", "echo hi"]})
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "blocked", "{text}");
    assert!(
        result_of(text, "r").contains("administrator rights"),
        "{text}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_token_in_a_commands_output_and_command_line_is_masked_on_both_paths() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let secret = "abcdefgh12345678";
    let st = c
        .step(
            1,
            1,
            json!([run(
                &env,
                "r",
                json!({
                    "program": "cmd",
                    "args": ["/c", format!("echo started& ping -n 3 127.0.0.1 >nul& echo TOKEN={secret}")],
                    "background": true,
                    "wait_secs": 10,
                    "until": "started"
                })
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    // The result of the call shows the command line.
    assert!(!text.contains(secret), "{text}");
    assert!(text.contains("TOKEN=[masked by Galamay]"), "{text}");
    // When it has ended, the news in the next results carry its line.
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
    assert!(!text.contains(secret), "the news: {text}");
    assert!(text.contains("TOKEN=[masked by Galamay]"), "{text}");
    assert!(
        text.contains("Galamay masked 1 value that looks like a secret.\n[/processes]"),
        "{text}"
    );
    // proc.read shows the output line, masked, with the line that says so
    // and without the sentence about files.
    let st = c
        .step(
            1,
            3,
            json!([{"id": "t", "tool": "proc.read", "args": {"id": "p1", "tail": 5}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    let r = result_of(text, "t");
    assert!(!r.contains(secret), "{r}");
    assert!(r.contains("TOKEN=[masked by Galamay]"), "{r}");
    // The command line and the output line: two values.
    assert!(
        r.contains("Galamay masked 2 values that look like secrets."),
        "{r}"
    );
    assert!(!r.contains("on disk"), "{r}");
    // The process's own record keeps the real line.
    let out = env.engine().process_output("p1", 1, 50).await.unwrap();
    assert!(out.lines.iter().any(|l| l.contains(secret)), "{out:?}");
    env.stop().await;
}

/// A background command that prints `started`, then waits a minute.
fn long_run(env: &Env, id: &str) -> serde_json::Value {
    run(
        env,
        id,
        json!({
            "program": "cmd",
            "args": ["/c", "echo started& ping -n 60 127.0.0.1 >nul"],
            "background": true,
            "wait_secs": 10,
            "until": "started"
        }),
    )
}

#[tokio::test]
async fn the_ai_restarts_a_background_process_as_the_same_process_with_its_log() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c.step(1, 1, json!([long_run(&env, "r")])).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "r"), "ok");
    let before = env.engine().processes().await.unwrap();
    assert_eq!(before.len(), 1);
    assert!(before[0].running && before[0].can_restart && before[0].restarts == 0);
    let first_pid = before[0].pid.unwrap();
    let log = before[0].log.clone().unwrap();

    let st = c
        .step(
            1,
            2,
            json!([{"id": "x", "tool": "proc.restart", "args": {"id": "p1"}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "x"), "ok", "{text}");
    assert!(result_of(text, "x").contains("process: p1"), "{text}");
    // The same process: the same id, one entry, a new pid, the same log.
    let after = env.engine().processes().await.unwrap();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].id, "p1");
    assert!(after[0].running, "{:?}", after[0]);
    assert_eq!(after[0].restarts, 1);
    assert_ne!(after[0].pid.unwrap(), first_pid);
    assert_eq!(after[0].log.as_deref(), Some(log.as_str()));
    // The output goes on: the first run's line, the line that says it
    // started again, and the second run's line.
    let st = c
        .step(
            1,
            3,
            json!([{"id": "t", "tool": "proc.read", "args": {"id": "p1", "tail": 10}}]),
        )
        .await;
    let body = result_of(st["text"].as_str().unwrap(), "t");
    let started = body.matches("| started").count();
    assert_eq!(started, 2, "{body}");
    let at = body.find("restarted at").expect("a restarted line");
    assert!(body[..at].contains("| started"), "{body}");
    assert!(body[at..].contains("| started"), "{body}");
    // The log file holds the same, with how the first run ended before it.
    let file = std::fs::read_to_string(&log).unwrap();
    let ended = file
        .find("# ended: stopped by the AI")
        .expect("the first end");
    let again = file.find("restarted at").expect("the restart line");
    assert!(ended < again, "{file}");
    assert!(file[again..].contains("| started"), "{file}");
    let st = c
        .step(
            1,
            4,
            json!([{"id": "s", "tool": "proc.stop", "args": {"id": "p1"}}]),
        )
        .await;
    assert!(result_of(st["text"].as_str().unwrap(), "s").contains("stopped by you"));
    env.stop().await;
}

#[tokio::test]
async fn a_restart_asks_as_a_command_does_and_says_what_it_restarts() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.step(1, 1, json!([long_run(&env, "r")])).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let before = env.engine().processes().await.unwrap()[0].pid.unwrap();
    c.calls(
        1,
        2,
        json!([{"id": "x", "tool": "proc.restart", "args": {"id": "p1"}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let call = &ap["calls"][0];
    assert_eq!(call["tool"], "proc.restart", "{ap}");
    assert_eq!(call["risk"], "run");
    assert!(
        call["summary"]
            .as_str()
            .unwrap()
            .starts_with("Restart p1: "),
        "{call}"
    );
    let waits = if cfg!(windows) { "ping" } else { "sleep" };
    assert!(call["command"]["line"].as_str().unwrap().contains(waits));
    // Nothing was stopped while it waits for an answer.
    let now = env.engine().processes().await.unwrap();
    assert!(now[0].running && now[0].pid.unwrap() == before);
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["x"], false, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "x"), "denied");
    c.deliver(&st).await;
    let now = env.engine().processes().await.unwrap();
    assert!(now[0].running && now[0].pid.unwrap() == before && now[0].restarts == 0);
    env.engine().stop_process("p1").await.unwrap();
    env.stop().await;
}

#[tokio::test]
async fn a_process_that_cannot_be_restarted_is_blocked_with_the_reason() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    // A command that ran in the foreground and ended.
    let st = c
        .step(
            1,
            1,
            json!([run(
                &env,
                "f",
                json!({"program": "cmd", "args": ["/c", "echo hi"]})
            )]),
        )
        .await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "f"), "ok");
    c.step(1, 2, json!([long_run(&env, "r")])).await;
    // A change that is blocked skips the changes after it, so one by one.
    let blocked = [
        ("a", json!({"id": "p1"}), "did not run in the background"),
        ("b", json!({"id": "p9"}), "No process p9"),
        ("c", json!({"id": "not-an-id"}), "not a process id"),
        ("d", json!({}), "id"),
    ];
    for (turn, (id, args, why)) in (3u64..).zip(blocked) {
        let st = c
            .step(
                1,
                turn,
                json!([{"id": id, "tool": "proc.restart", "args": args}]),
            )
            .await;
        let text = st["text"].as_str().unwrap();
        assert_eq!(status_of(text, id), "blocked", "{text}");
        assert!(result_of(text, id).contains(why), "{text}");
    }
    // Another chat cannot restart a process of this one.
    c.chat_ready(2).await;
    let st = c
        .step(
            2,
            1,
            json!([{"id": "x", "tool": "proc.restart", "args": {"id": "p2"}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "x"), "blocked", "{text}");
    assert!(
        result_of(text, "x").contains("not a process of this chat"),
        "{text}"
    );
    let list = env.engine().processes().await.unwrap();
    assert!(list.iter().find(|p| p.id == "p2").unwrap().running);
    env.engine().stop_process("p2").await.unwrap();
    env.stop().await;
}

#[tokio::test]
async fn the_user_restarts_a_process_from_the_app_and_a_process_that_ended_too() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.step(1, 1, json!([long_run(&env, "r")])).await;
    let first = env.engine().processes().await.unwrap()[0].pid.unwrap();
    env.engine().restart_process("p1").await.unwrap();
    let list = env.engine().processes().await.unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].running);
    assert_eq!(list[0].restarts, 1);
    assert_ne!(list[0].pid.unwrap(), first);
    // It was stopped by the user's click, and its journal row says so.
    env.engine().stop_process("p1").await.unwrap();
    for _ in 0..50 {
        if !env.engine().processes().await.unwrap()[0].running {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let list = env.engine().processes().await.unwrap();
    assert!(!list[0].running);
    // A process that ended can be started again too.
    env.engine().restart_process("p1").await.unwrap();
    let list = env.engine().processes().await.unwrap();
    assert!(list[0].running);
    assert_eq!(list[0].restarts, 2);
    // What is not known, or not a background process, is refused.
    let e = env.engine().restart_process("p77").await.unwrap_err();
    assert!(e.to_string().contains("No process p77"), "{e}");
    // Without commands on for its folder, nothing starts again.
    env.engine().stop_process("p1").await.unwrap();
    env.engine().set_commands(&env.dir(), false).await.unwrap();
    let e = env.engine().restart_process("p1").await.unwrap_err();
    assert!(!e.to_string().is_empty());
    let list = env.engine().processes().await.unwrap();
    assert_eq!(list[0].restarts, 2);
    env.stop().await;
}

/// A background command that listens on a free TCP port of this computer
/// and prints `port N`. The program is `powershell` itself (elsewhere
/// `python3`).
fn listener_args() -> Vec<String> {
    use base64::Engine as _;
    if !cfg!(windows) {
        let script = "import socket,time;l=socket.create_server(('127.0.0.1',0));print('port',l.getsockname()[1],flush=True);time.sleep(120)";
        return vec!["-c".into(), script.into()];
    }
    let script = "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();'port '+$l.LocalEndpoint.Port;Start-Sleep 120";
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    vec![
        "-NoProfile".into(),
        "-EncodedCommand".into(),
        base64::engine::general_purpose::STANDARD.encode(utf16),
    ]
}

fn listener(env: &Env, id: &str, through_cmd: bool) -> serde_json::Value {
    let (program, args) = if !cfg!(windows) && through_cmd {
        // Not its last command, so that the shell stays and has a child.
        let line = format!("python3 -c \"{}\"; true", listener_args()[1]);
        ("sh", vec!["-c".to_string(), line])
    } else if !cfg!(windows) {
        ("python3", listener_args())
    } else if through_cmd {
        let mut a = vec!["/c".to_string(), "powershell".to_string()];
        a.extend(listener_args());
        ("cmd", a)
    } else {
        ("powershell", listener_args())
    };
    run(
        env,
        id,
        json!({
            "program": program,
            "args": args,
            "background": true,
            "wait_secs": 30,
            "until": "port "
        }),
    )
}

/// The port a listener printed, read with `proc.read`.
fn printed_port(text: &str, id: &str) -> u16 {
    let body = result_of(text, id);
    let at = body.find("| port ").expect("a port line") + "| port ".len();
    body[at..]
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[tokio::test]
async fn the_ai_lists_the_ports_of_its_processes_and_stops_the_one_on_a_port() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    // One listener is the process itself, one is what a process started.
    c.step(1, 1, json!([listener(&env, "a", false)])).await;
    c.step(1, 2, json!([listener(&env, "b", true)])).await;
    let st = c
        .step(
            1,
            3,
            json!([
                {"id": "r1", "tool": "proc.read", "args": {"id": "p1", "tail": 5}},
                {"id": "r2", "tool": "proc.read", "args": {"id": "p2", "tail": 5}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    let (pa, pb) = (printed_port(text, "r1"), printed_port(text, "r2"));
    assert_ne!(pa, pb);

    // A program that is not Galamay's holds a port too.
    let foreign = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let pf = foreign.local_addr().unwrap().port();

    let st = c
        .step(1, 4, json!([{"id": "l", "tool": "proc.ports"}]))
        .await;
    let text = st["text"].as_str().unwrap();
    let body = result_of(text, "l");
    assert_eq!(status_of(text, "l"), "ok", "{text}");
    assert!(body.contains(&format!("port {pa} on 127.0.0.1")), "{body}");
    assert!(body.contains("which is p1"), "{body}");
    assert!(body.contains(&format!("port {pb} on 127.0.0.1")), "{body}");
    assert!(body.contains("started by p2"), "{body}");
    assert!(!body.contains(&format!("port {pf} ")), "{body}");

    // The desktop app's list has the ports of each process.
    let list = env.engine().processes().await.unwrap();
    let ports_of = |id: &str| -> Vec<u16> {
        list.iter()
            .find(|p| p.id == id)
            .unwrap()
            .ports
            .iter()
            .map(|p| p.port)
            .collect()
    };
    assert_eq!(ports_of("p1"), [pa]);
    assert_eq!(ports_of("p2"), [pb]);
    let child = &list.iter().find(|p| p.id == "p2").unwrap().ports[0];
    assert_ne!(
        Some(child.pid),
        list.iter().find(|p| p.id == "p2").unwrap().pid
    );

    // The port of another program is reported, with its process, and
    // nothing is stopped.
    let st = c
        .step(
            1,
            5,
            json!([{"id": "f", "tool": "proc.ports", "args": {"stop": pf}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    let body = result_of(text, "f");
    assert_eq!(status_of(text, "f"), "blocked", "{text}");
    assert!(body.contains("held by another program"), "{body}");
    assert!(
        body.contains(&format!("(pid {})", std::process::id())),
        "{body}"
    );
    assert!(std::net::TcpStream::connect(("127.0.0.1", pf)).is_ok());
    assert!(
        env.engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .all(|p| p.running)
    );

    // Another chat may not stop a process of this one by its port.
    c.chat_ready(2).await;
    let st = c
        .step(
            2,
            1,
            json!([{"id": "o", "tool": "proc.ports", "args": {"stop": pa}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "o"), "blocked", "{text}");
    assert!(result_of(text, "o").contains("another chat"), "{text}");
    let st = c
        .step(2, 2, json!([{"id": "n", "tool": "proc.ports"}]))
        .await;
    assert!(result_of(st["text"].as_str().unwrap(), "n").contains("None of your processes"));
    assert!(
        env.engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .all(|p| p.running)
    );

    // The process that started the listener is stopped, with the listener.
    let st = c
        .step(
            1,
            6,
            json!([{"id": "s", "tool": "proc.ports", "args": {"stop": pb}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    let body = result_of(text, "s");
    assert_eq!(status_of(text, "s"), "ok", "{text}");
    assert!(body.contains("started by p2"), "{body}");
    assert!(body.contains("stopped by you"), "{body}");
    let list = env.engine().processes().await.unwrap();
    assert!(!list.iter().find(|p| p.id == "p2").unwrap().running);
    assert!(list.iter().find(|p| p.id == "p1").unwrap().running);
    // The port is free now, and asking for a port nobody holds says so.
    let st = c
        .step(
            1,
            7,
            json!([{"id": "z", "tool": "proc.ports", "args": {"stop": pb}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "z"), "ok", "{text}");
    assert!(result_of(text, "z").contains("Nothing listens"), "{text}");
    // A bad port number is refused before anything is read.
    let st = c
        .step(
            1,
            8,
            json!([{"id": "bad", "tool": "proc.ports", "args": {"stop": 70000}}]),
        )
        .await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "bad"), "blocked");
    env.engine().stop_process("p1").await.unwrap();
    drop(foreign);
    env.stop().await;
}

/// The processes whose command line is `sleep <secs>`.
#[cfg(target_os = "linux")]
fn sleepers(secs: &str) -> usize {
    let wanted = format!("sleep\0{secs}\0");
    std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter(|d| {
            std::fs::read_to_string(d.path().join("cmdline")).is_ok_and(|c| c.ends_with(&wanted))
        })
        .count()
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_command_ends_what_left_its_process_group_too() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let call = |id: &str, line: &str, background: bool| {
        json!({"id": id, "tool": "proc.run", "args": {
            "program": "sh", "args": ["-c", line], "cwd": env.dir(), "background": background}})
    };
    // Stopped while it runs.
    let line = "setsid sleep 7654321 & echo ready; sleep 7654320";
    c.calls(1, 1, json!([call("r", line, true)])).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert_eq!(sleepers("7654321"), 1);
    env.engine().stop_process("p1").await.unwrap();
    for _ in 0..50 {
        if sleepers("7654321") + sleepers("7654320") == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(sleepers("7654321") + sleepers("7654320"), 0);
    // Left behind by a command that ended by itself.
    let line = "setsid sleep 7654322 >/dev/null 2>&1 & echo done";
    c.calls(1, 2, json!([call("q", line, false)])).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert_eq!(sleepers("7654322"), 0);
    env.stop().await;
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_that_leads_elsewhere_once_it_was_approved_is_not_run() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    let tools = tempfile::tempdir().unwrap();
    let link = tools.path().join("tool");
    std::os::unix::fs::symlink("/bin/echo", &link).unwrap();
    let mut c = env.ready(1).await;
    let call = json!({"id": "r", "tool": "proc.run", "args": {
        "program": link.to_str().unwrap(), "args": ["hello"], "cwd": env.dir()}});
    c.calls(1, 1, json!([call])).await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink("/bin/cat", &link).unwrap();
    c.decide(&task, &["r"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "r"), "blocked", "{text}");
    assert!(text.contains("no longer what the preview showed"), "{text}");
    c.deliver(&st).await;
    env.stop().await;
}

/// A command that answers every line it reads with `got <line>`, and says
/// `bye` when its input closes. It keeps its input open when `input`.
fn echoer(env: &Env, id: &str, input: bool) -> serde_json::Value {
    let (program, args) = if cfg!(windows) {
        (
            "powershell",
            json!([
                "-NoProfile",
                "-Command",
                "'ready'; while ($null -ne ($l = [Console]::In.ReadLine())) { 'got ' + $l }; 'bye'"
            ]),
        )
    } else {
        (
            "sh",
            json!([
                "-c",
                "echo ready; while read -r l; do echo \"got $l\"; done; echo bye; sleep 1"
            ]),
        )
    };
    json!({"id": id, "tool": "proc.run", "args": {
        "program": program, "args": args, "cwd": env.dir(),
        "background": true, "input": input, "wait_secs": 30, "until": "ready"
    }})
}

fn call(id: &str, tool: &str, args: serde_json::Value) -> serde_json::Value {
    json!({"id": id, "tool": tool, "args": args})
}

/// The result of one call sent alone, with its status.
async fn one(c: &mut Client, step: u64, call: serde_json::Value) -> (String, String) {
    let id = call["id"].as_str().unwrap().to_owned();
    let st = c.step(1, step, json!([call])).await;
    let text = st["text"].as_str().unwrap();
    (
        status_of(text, &id).to_string(),
        result_of(text, &id).to_string(),
    )
}

#[tokio::test]
async fn the_ai_types_into_a_process_that_was_started_with_its_input_open() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (s, body) = one(&mut c, 1, echoer(&env, "r", true)).await;
    assert_eq!(s, "ok", "{body}");
    assert!(env.engine().processes().await.unwrap()[0].takes_input);
    let (s, body) = one(
        &mut c,
        2,
        call(
            "w",
            "proc.write",
            json!({"id": "p1", "text": "one\ntwo", "until": "got two", "wait_secs": 20}),
        ),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    assert!(
        body.contains("got one") && body.contains("got two"),
        "{body}"
    );
    // Closing the input lets it end by itself.
    let (s, body) = one(
        &mut c,
        3,
        call(
            "e",
            "proc.write",
            json!({"id": "p1", "end": true, "until": "bye", "wait_secs": 20}),
        ),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    assert!(body.contains("bye"), "{body}");
    assert!(!env.engine().processes().await.unwrap()[0].takes_input);
    let (s, body) = one(
        &mut c,
        4,
        call("x", "proc.write", json!({"id": "p1", "text": "late"})),
    )
    .await;
    assert_eq!(s, "blocked", "{body}");
    // One started without it, and one that is not there.
    let (s, body) = one(&mut c, 5, echoer(&env, "q", false)).await;
    assert_eq!(s, "ok", "{body}");
    let (s, body) = one(
        &mut c,
        6,
        call("y", "proc.write", json!({"id": "p2", "text": "x"})),
    )
    .await;
    assert_eq!(s, "blocked", "{body}");
    let (s, body) = one(
        &mut c,
        7,
        call("z", "proc.write", json!({"id": "p9", "text": "x"})),
    )
    .await;
    assert_eq!(s, "blocked", "{body}");
    env.stop().await;
}

#[tokio::test]
async fn typed_text_asks_with_all_of_it_shown_and_stops_when_commands_go_off() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (s, body) = one(&mut c, 1, echoer(&env, "r", true)).await;
    assert_eq!(s, "ok", "{body}");
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    c.calls(
        1,
        2,
        json!([call(
            "w",
            "proc.write",
            json!({"id": "p1", "text": "first\nsecond"})
        )]),
    )
    .await;
    let ap = c.approval(1).await;
    let shown = &ap["calls"][0];
    assert_eq!(shown["tool"], "proc.write", "{ap}");
    assert_eq!(shown["risk"], "run");
    assert_eq!(shown["command"]["input"], "p1");
    assert_eq!(shown["command"]["line"], "first\nsecond");
    assert_ne!(shown["command"]["class"], "safe");
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], false, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "denied");
    c.deliver(&st).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.engine().set_commands(&env.dir(), false).await.unwrap();
    let (s, body) = one(
        &mut c,
        3,
        call("x", "proc.write", json!({"id": "p1", "text": "x"})),
    )
    .await;
    assert_eq!(s, "blocked", "{body}");
    env.stop().await;
}

#[tokio::test]
async fn text_typed_in_pieces_is_shown_and_judged_as_one_line() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (s, body) = one(
        &mut c,
        1,
        call(
            "r",
            "proc.run",
            json!({
                "program": line("powershell", "bash"),
                "args": line("-NoProfile -Command -", "-s").split(' ').collect::<Vec<_>>(),
                "cwd": env.dir(), "background": true, "input": true
            }),
        ),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    // Only what follows the last line end is still open.
    let (s, body) = one(
        &mut c,
        2,
        call(
            "w",
            "proc.write",
            json!({"id": "p1", "text": "# \nr", "enter": false, "wait_secs": 0}),
        ),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    c.calls(
        1,
        3,
        json!([call(
            "x",
            "proc.write",
            json!({"id": "p1", "text": "m -rf ./nothing-here"})
        )]),
    )
    .await;
    let ap = c.approval(1).await;
    let shown = &ap["calls"][0];
    assert_eq!(shown["command"]["line"], "rm -rf ./nothing-here", "{ap}");
    assert_eq!(shown["command"]["class"], "dangerous", "{ap}");
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["x"], false, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "x"), "denied");
    c.deliver(&st).await;
    env.stop().await;
}

/// The line for this system's usual shell.
fn line<'a>(windows: &'a str, unix: &'a str) -> &'a str {
    if cfg!(windows) { windows } else { unix }
}

#[tokio::test]
async fn a_terminal_keeps_its_folder_and_environment_between_lines() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    std::fs::create_dir(std::path::Path::new(&env.dir()).join("sub dir")).unwrap();
    let mut c = env.ready(1).await;
    let sh = |id: &str, args: serde_json::Value| call(id, "proc.shell", args);
    // A new terminal needs a folder.
    let (s, body) = one(&mut c, 1, sh("a", json!({"command": "echo hi"}))).await;
    assert_eq!(s, "blocked", "{body}");
    assert!(body.contains("needs cwd"), "{body}");
    let cmd = line(
        "cd 'sub dir'; $env:GREETING = 'kept \u{e9}'; 'line one'",
        "cd 'sub dir'; export GREETING='kept \u{e9}'; echo 'line one'",
    );
    let (s, body) = one(
        &mut c,
        2,
        sh(
            "b",
            json!({"command": cmd, "cwd": env.dir(), "wait_secs": 60}),
        ),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    assert!(body.contains("line one"), "{body}");
    assert!(body.contains("terminal: main ("), "{body}");
    assert!(body.contains("sub dir\n"), "{body}");
    let cmd = line(
        "\"<$env:GREETING>\"; (Get-Location).Path; \"[$env:GALAMAY_LINE$env:GALAMAY_STATE]\"",
        "echo \"<$GREETING>\"; pwd; echo \"[$GALAMAY_LINE$GALAMAY_STATE]\"",
    );
    let (s, body) = one(&mut c, 3, sh("c", json!({"command": cmd, "wait_secs": 60}))).await;
    assert_eq!(s, "ok", "{body}");
    assert!(body.contains("<kept \u{e9}>"), "{body}");
    assert!(body.contains("\n[]"), "{body}");
    assert!(body.matches("sub dir").count() >= 2, "{body}");
    // A failing line says so with its code, and the folder stays.
    let cmd = line("cmd /c exit 3", "(exit 3)");
    let (s, body) = one(&mut c, 4, sh("d", json!({"command": cmd, "wait_secs": 60}))).await;
    assert_eq!(s, "error", "{body}");
    assert!(body.contains('3') && body.contains("sub dir"), "{body}");
    // fresh drops the environment and keeps the folder.
    let cmd = line("\"<$env:GREETING>\"", "echo \"<$GREETING>\"");
    let (s, body) = one(
        &mut c,
        5,
        sh("e", json!({"command": cmd, "fresh": true, "wait_secs": 60})),
    )
    .await;
    assert_eq!(s, "ok", "{body}");
    assert!(body.contains("<>") && body.contains("sub dir"), "{body}");
    // Nothing of the environment is left on the disk.
    let left = walk(env.data.path())
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| x == "terminal"))
        .count();
    assert_eq!(left, 0);
    // A line of a terminal is not restarted as a process.
    let (s, body) = one(&mut c, 6, call("f", "proc.restart", json!({"id": "p1"}))).await;
    assert_eq!(s, "blocked", "{body}");
    env.stop().await;
}

#[tokio::test]
async fn one_reply_holds_one_line_for_a_terminal_and_each_is_shown_as_it_is() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    let mut c = env.ready(1).await;
    let a = json!({"command": "echo one", "cwd": env.dir(), "wait_secs": 60});
    let mut b = a.clone();
    b["command"] = json!("echo two");
    c.calls(
        1,
        1,
        json!([call("a", "proc.shell", a), call("b", "proc.shell", b)]),
    )
    .await;
    let ap = c.approval(1).await;
    assert_eq!(ap["calls"].as_array().unwrap().len(), 1, "{ap}");
    let shown = &ap["calls"][0];
    assert_eq!(shown["tool"], "proc.shell");
    assert_eq!(shown["command"]["terminal"], "main");
    assert!(
        shown["command"]["line"]
            .as_str()
            .unwrap()
            .contains("echo one"),
        "{ap}"
    );
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["a"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "a"), "ok", "{text}");
    assert_eq!(status_of(text, "b"), "blocked", "{text}");
    assert!(result_of(text, "b").contains("one line"), "{text}");
    c.deliver(&st).await;
    env.stop().await;
}

/// Every file below `dir`.
fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

#[tokio::test]
async fn a_command_of_the_users_asks_and_runs_as_the_command_it_stands_for() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let (program, args) = native("cmd", &["/c".to_owned(), "echo hello-{who}".to_owned()]);
    let saved = SavedCommand {
        name: "hello".into(),
        description: "Greets someone".into(),
        program,
        args,
        cwd: env.dir(),
    };
    env.engine()
        .set_my_commands(vec![saved.clone()])
        .await
        .unwrap();
    let mut bad = saved.clone();
    bad.name = "Not a name".into();
    env.engine().set_my_commands(vec![bad]).await.unwrap_err();
    assert_eq!(env.engine().my_commands(), [saved]);

    // With commands off the AI is not told of it, and a call is refused as any command.
    env.pair().await;
    let mut c = env.session().await;
    let told = c.chat_ready(1).await;
    assert!(!told["text"].as_str().unwrap().contains("my.hello"));
    let st = c
        .step(
            1,
            1,
            json!([{"id": "a", "tool": "my.hello", "args": {"who": "you"}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_ne!(status_of(text, "a"), "ok", "{text}");

    env.engine().set_commands(&env.dir(), true).await.unwrap();
    let told = c.new_chat(2, "second").await;
    assert!(
        told["text"]
            .as_str()
            .unwrap()
            .contains("my.hello(who): Greets someone"),
        "{told}"
    );
    // It waits for the user as `proc.run` does, and shows what will run.
    c.user(2, "Greet them").await;
    c.calls(
        2,
        1,
        json!([{"id": "b", "tool": "my.hello", "args": {"who": "you"}}]),
    )
    .await;
    let asked = c.approval(2).await;
    let shown = &asked["calls"][0];
    assert_eq!(shown["tool"], "proc.run", "{asked}");
    assert!(shown.to_string().contains("hello-you"), "{asked}");
    let task = asked["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["b"], true, "once").await;
    let st = c.send_text(2).await;
    let text = st["text"].as_str().unwrap().to_owned();
    assert_eq!(status_of(&text, "b"), "ok", "{text}");
    assert!(result_of(&text, "b").contains("hello-you"), "{text}");
    c.deliver(&st).await;

    // One that does not fit runs nothing and says why.
    c.calls(
        2,
        2,
        json!([{"id": "d", "tool": "my.hello", "args": {"who": "you", "program": "other"}}]),
    )
    .await;
    let st = c.send_text(2).await;
    let text = st["text"].as_str().unwrap();
    assert_ne!(status_of(text, "d"), "ok", "{text}");
    assert!(text.contains("takes no argument \"program\""), "{text}");
    c.deliver(&st).await;

    // A chat that is open hears of a command made later, and of one that went.
    let mut later = env.engine().my_commands().remove(0);
    later.name = "later".into();
    env.engine().set_my_commands(vec![later]).await.unwrap();
    let told = c
        .expect("instructions", |v| {
            v["type"] == "instructions" && v["tab"] == 2
        })
        .await;
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("my.later(who)"), "{text}");
    assert!(!text.contains("my.hello"), "{text}");
    env.stop().await;
}

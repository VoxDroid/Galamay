//! Working without asking from the start, and where it still asks (section 7,
//! "Approval modes"): the first mode of a new data folder, work nobody typed,
//! and the commands that ask in every mode. No command here is ever run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, ControlSettings, Engine, Limits, MODE_FILE, ManualClock, NodeOptions,
    ScheduleDraft, UNATTENDED_FILE, When,
};
use serde_json::{Value, json};

const CAPPED: &str = "Bypass does not count here: you did not type the message this answers.";
const ALWAYS: &str = "It asks in every approval mode, Bypass included.";

/// Starts an engine as the desktop app does: Bypass on a new data folder.
async fn open(data: &std::path::Path) -> Engine {
    let mut cfg = config(
        data,
        Arc::new(ManualClock::new()),
        NodeOptions::default(),
        Limits::default(),
    );
    cfg.first_mode = ApprovalMode::Bypass;
    Engine::start(cfg).await.unwrap()
}

#[tokio::test]
async fn only_a_data_folder_never_used_takes_the_first_mode() {
    let data = tempfile::tempdir().unwrap();
    let record = data.path().join(MODE_FILE);
    let engine = open(data.path()).await;
    assert_eq!(engine.mode().await.unwrap(), ApprovalMode::Bypass);
    assert!(engine.start_warnings().is_empty());
    engine.stop().await;
    // Written at once, so it holds.
    assert!(std::fs::read_to_string(&record).unwrap().contains("bypass"));

    // A used data folder without a record, or with a damaged one, asks.
    std::fs::remove_file(&record).unwrap();
    let engine = open(data.path()).await;
    assert_eq!(engine.mode().await.unwrap(), ApprovalMode::Manual);
    assert!(engine.start_warnings().is_empty());
    engine.stop().await;
    assert!(!record.exists());
    std::fs::write(&record, "{").unwrap();
    let engine = open(data.path()).await;
    assert_eq!(engine.mode().await.unwrap(), ApprovalMode::Manual);
    assert!(!engine.start_warnings().is_empty());
    engine.stop().await;
}

#[tokio::test]
async fn a_record_that_is_there_before_the_first_start_is_kept() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        data.path().join(MODE_FILE),
        r#"{"version":1,"mode":"auto"}"#,
    )
    .unwrap();
    let engine = open(data.path()).await;
    assert_eq!(engine.mode().await.unwrap(), ApprovalMode::Auto);
    engine.stop().await;
}

#[tokio::test]
async fn an_engine_of_the_library_writes_no_first_mode() {
    let env = Env::new().await;
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    assert!(!env.data.path().join(MODE_FILE).exists());
    env.stop().await;
}

/// Chat 1 in Bypass, with a granted folder that holds `keep.txt` and takes
/// commands.
async fn bypass() -> (Env, Client) {
    let mut env = Env::new().await;
    env.clock.set_wall_ms(1_800_000_000_000);
    let c = env.ready(1).await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.put("keep.txt", "kept");
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    (env, c)
}

fn delete(env: &Env, id: &str) -> Value {
    json!([{"id": id, "tool": "fs.delete", "args": {"path": env.at("keep.txt")}}])
}

/// The reason the only call of the next approval gives.
async fn asked(c: &mut Client) -> String {
    let a = c.approval(1).await;
    a["calls"][0]["reason"].as_str().unwrap().to_owned()
}

/// A schedule of chat 1 runs now, and its page types it.
async fn send_scheduled(env: &Env, c: &mut Client) {
    let id = env
        .engine()
        .save_schedule(ScheduleDraft {
            id: None,
            name: "morning".into(),
            text: Some("Tidy up.".into()),
            prompt: None,
            site: "chatgpt".into(),
            chat: "chat1".into(),
            when: When::Hours { hours: 24 },
        })
        .await
        .unwrap();
    let engine = env.engine();
    let call = engine.run_schedule_now(&id);
    tokio::pin!(call);
    loop {
        tokio::select! {
            r = &mut call => return r.unwrap(),
            say = c.expect_type("say") => {
                c.send(json!({"type": "delivery", "re": say["id"], "ok": true})).await;
            }
        }
    }
}

#[tokio::test]
async fn a_scheduled_message_is_sent_in_bypass_and_its_delete_asks() {
    let (env, mut c) = bypass().await;
    send_scheduled(&env, &mut c).await;
    c.calls(1, 1, delete(&env, "d1")).await;
    let reason = asked(&mut c).await;
    assert!(reason.ends_with(CAPPED), "{reason}");
    assert!(env.path("keep.txt").exists());
    // What the user types is theirs: Bypass holds again.
    c.user(1, "Go on.").await;
    c.card("d1", "denied").await;
    c.step(1, 2, delete(&env, "d2")).await;
    assert!(!env.path("keep.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn raising_to_bypass_does_not_run_what_waits_there_and_says_why() {
    let (env, mut c) = bypass().await;
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    send_scheduled(&env, &mut c).await;
    c.calls(1, 1, delete(&env, "d1")).await;
    let reason = asked(&mut c).await;
    assert!(!reason.contains(CAPPED), "{reason}");
    assert_eq!(
        env.engine()
            .would_run_without_asking(ApprovalMode::Bypass)
            .await
            .unwrap(),
        0
    );
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let reason = asked(&mut c).await;
    assert!(reason.ends_with(CAPPED), "{reason}");
    assert!(env.path("keep.txt").exists());
    // Below Bypass it is not true any more, and is not said.
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    let reason = asked(&mut c).await;
    assert!(!reason.contains(CAPPED), "{reason}");
    let task = env.engine().pending_approvals().await.unwrap()[0]
        .task
        .clone();
    // Up again: it says so, once.
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let approvals = env.engine().pending_approvals().await.unwrap();
    assert_eq!(approvals[0].calls[0].reason.matches(CAPPED).count(), 1);
    assert_eq!(approvals[0].task, task);
    env.stop().await;
}

/// An answer names the preview it was given to, so an answered call keeps
/// its words while the one that still waits loses them.
#[tokio::test]
async fn lowering_the_mode_takes_the_words_only_from_what_still_waits() {
    let (env, mut c) = bypass().await;
    env.put("other.txt", "other");
    send_scheduled(&env, &mut c).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "l1", "tool": "fs.list", "args": {"path": env.dir()}},
            {"id": "d1", "tool": "fs.delete", "args": {"path": env.at("keep.txt")}},
            {"id": "d2", "tool": "fs.delete", "args": {"path": env.at("other.txt")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    for call in a["calls"].as_array().unwrap() {
        assert!(call["reason"].as_str().unwrap().ends_with(CAPPED), "{a}");
    }
    let task = a["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["d1"], true, "once").await;
    // The answer is taken before the mode goes down.
    while env.engine().pending_approvals().await.unwrap()[0]
        .calls
        .len()
        > 1
    {
        tokio::task::yield_now().await;
    }
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    // What waits after the answer is offered with its words, and then, the
    // mode being lower, without them.
    let left = loop {
        let left = c.approval(1).await;
        let reason = left["calls"][0]["reason"].as_str().unwrap();
        if !reason.contains(CAPPED) {
            break left;
        }
    };
    assert_eq!(left["calls"].as_array().unwrap().len(), 1, "{left}");
    c.decide(&task, &["d2"], true, "once").await;
    c.card("d2", "done").await;
    assert!(!env.path("keep.txt").exists());
    assert!(!env.path("other.txt").exists());
    env.stop().await;
}

/// Sends `text` into chat 1 as a program with the control server's token
/// does, and gives back the server's answer.
async fn control_call(env: &Env, c: &mut Client, text: &str) -> String {
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    control_answered(env, c, text, false).await
}

/// The same with sending allowed already. With `refused`, the page shows the
/// words and then says they did not go in.
async fn control_answered(env: &Env, c: &mut Client, text: &str, refused: bool) -> String {
    let ep = env.engine().control_endpoint().unwrap();
    let host = ep
        .url
        .strip_prefix("http://")
        .and_then(|r| r.strip_suffix("/mcp"))
        .unwrap()
        .to_owned();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "galamay_chat_send", "arguments": {"tab": 1, "text": text}}})
    .to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        ep.token,
        body.len()
    );
    let port = host.rsplit(':').next().unwrap().parse().unwrap();
    let sent = raw_http(port, &request);
    tokio::pin!(sent);
    loop {
        tokio::select! {
            a = &mut sent => return a,
            say = c.expect_type("say") => {
                if refused {
                    c.user(1, text).await;
                }
                c.send(json!({"type": "delivery", "re": say["id"], "ok": !refused,
                    "error": refused.then_some("not_inserted")})).await;
            }
        }
    }
}

async fn control_send(env: &Env, c: &mut Client, text: &str) {
    let answer = control_call(env, c, text).await;
    assert!(answer.contains("sent"), "{answer}");
}

/// The next result is delivered to the page.
async fn result(c: &mut Client) {
    let sent = c.send_text(1).await;
    c.deliver(&sent).await;
}

/// Denies the call that waits and takes the result.
async fn deny(c: &mut Client, task: &str, call: &str) {
    c.decide(task, &[call], false, "once").await;
    result(c).await;
}

#[tokio::test]
async fn what_a_program_typed_runs_as_auto_until_the_user_writes() {
    let (env, mut c) = bypass().await;
    control_send(&env, &mut c, "Delete keep.txt.").await;
    // The page shows it as it was typed: not the user writing.
    c.user(1, "Delete keep.txt.").await;
    c.calls(1, 1, delete(&env, "d1")).await;
    let a = c.approval(1).await;
    assert!(
        a["calls"][0]["reason"].as_str().unwrap().ends_with(CAPPED),
        "{a}"
    );
    assert_eq!(
        env.engine().tasks().await.unwrap()[0].goal,
        "Message from another program"
    );
    deny(&mut c, a["task"].as_str().unwrap(), "d1").await;
    // The first thing the user writes is theirs.
    c.user(1, "Now do it.").await;
    c.step(1, 2, delete(&env, "d2")).await;
    assert!(!env.path("keep.txt").exists());
    env.stop().await;
}

/// A page without a chat id gets a new name when it is loaded again, and a
/// site may give a new chat its id late. It is the same conversation.
#[tokio::test]
async fn what_a_program_typed_holds_when_the_chat_goes_by_another_name() {
    let (env, mut c) = bypass().await;
    control_send(&env, &mut c, "Delete keep.txt.").await;
    c.send(
        json!({"type": "chat_ready", "tab": 1, "provider": "chatgpt",
        "chat": "later1", "state": "ready", "no_id": true}),
    )
    .await;
    c.chats.insert(1, "later1".into());
    c.calls(1, 1, delete(&env, "d1")).await;
    let a = c.approval(1).await;
    assert!(
        a["calls"][0]["reason"].as_str().unwrap().ends_with(CAPPED),
        "{a}"
    );
    assert!(env.path("keep.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_page_that_shows_a_programs_words_otherwise_does_not_hand_the_chat_back() {
    let (env, mut c) = bypass().await;
    control_send(&env, &mut c, "Delete keep.txt.").await;
    c.user(1, "Delete keep.txt. (edited by the page)").await;
    c.calls(1, 1, delete(&env, "d1")).await;
    let a = c.approval(1).await;
    assert!(env.path("keep.txt").exists(), "{a}");
    env.stop().await;
}

/// The page showed the words in the chat and then said they did not go in.
#[tokio::test]
async fn a_refusal_after_the_words_were_seen_leaves_the_chat_as_the_echo_did() {
    let (env, mut c) = bypass().await;
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let answer = control_answered(&env, &mut c, "Delete keep.txt.", true).await;
    assert!(answer.contains("not_inserted"), "{answer}");
    // What the user writes next is theirs.
    c.user(1, "Now do it.").await;
    c.step(1, 1, delete(&env, "d1")).await;
    assert!(!env.path("keep.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_programs_message_is_not_sent_when_its_mark_cannot_be_kept() {
    let (env, mut c) = bypass().await;
    // Where the record is written first, something is in the way.
    std::fs::create_dir(env.data.path().join(format!("{UNATTENDED_FILE}.tmp"))).unwrap();
    let answer = control_call(&env, &mut c, "Delete keep.txt.").await;
    assert!(answer.contains("could not save its record"), "{answer}");
    c.none_of("say").await;
    env.stop().await;
}

/// `proc.run` of a command that is on the list by its name and could not do
/// anything if it were started: no program of that name exists, and the
/// shell is told not to reach it.
fn listed(env: &Env, id: &str) -> Value {
    let (program, args) = if cfg!(windows) {
        ("cmd", ["/c", "if 1==0 mkfs.galamaytest q:"])
    } else {
        ("sh", ["-c", "false && mkfs.galamaytest /dev/galamaytest"])
    };
    json!([{"id": id, "tool": "proc.run", "args": {"program": program, "args": args, "cwd": env.dir()}}])
}

/// Of a batch that waits, a raise says it only of what Bypass would have run
/// and nobody has answered.
#[tokio::test]
async fn a_raise_says_it_only_of_what_still_waits_for_that_reason() {
    let (env, mut c) = bypass().await;
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    env.put("other.txt", "other");
    send_scheduled(&env, &mut c).await;
    let mut calls = listed(&env, "r1");
    let all = calls.as_array_mut().unwrap();
    all.splice(
        0..0,
        [
            json!({"id": "l1", "tool": "fs.list", "args": {"path": env.dir()}}),
            json!({"id": "d1", "tool": "fs.delete", "args": {"path": env.at("keep.txt")}}),
            json!({"id": "d2", "tool": "fs.delete", "args": {"path": env.at("other.txt")}}),
        ],
    );
    c.calls(1, 1, calls).await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["d1"], true, "once").await;
    while env.engine().pending_approvals().await.unwrap()[0]
        .calls
        .len()
        > 2
    {
        tokio::task::yield_now().await;
    }
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let waiting = env.engine().pending_approvals().await.unwrap();
    let said: Vec<bool> = waiting[0]
        .calls
        .iter()
        .map(|call| call.reason.ends_with(CAPPED))
        .collect();
    assert_eq!(said, [true, false], "{waiting:?}");
    env.stop().await;
}

#[tokio::test]
async fn a_call_that_always_asks_does_not_blame_the_message() {
    let (env, mut c) = bypass().await;
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    send_scheduled(&env, &mut c).await;
    c.calls(1, 1, listed(&env, "r1")).await;
    let reason = asked(&mut c).await;
    assert!(!reason.contains(CAPPED), "{reason}");
    // Raising to Bypass does not add it either.
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let approvals = env.engine().pending_approvals().await.unwrap();
    let reason = &approvals[0].calls[0].reason;
    assert!(reason.ends_with(ALWAYS), "{reason}");
    env.stop().await;
}

#[tokio::test]
async fn a_command_on_the_list_in_an_unattended_chat_says_only_why_it_always_asks() {
    let (env, mut c) = bypass().await;
    send_scheduled(&env, &mut c).await;
    c.calls(1, 1, listed(&env, "r1")).await;
    let reason = asked(&mut c).await;
    assert!(reason.ends_with(ALWAYS), "{reason}");
    env.stop().await;
}

#[tokio::test]
async fn a_command_on_the_list_asks_in_bypass() {
    let (env, mut c) = bypass().await;
    c.user(1, "Format it.").await;
    c.calls(1, 1, listed(&env, "r1")).await;
    let reason = asked(&mut c).await;
    assert!(reason.ends_with(ALWAYS), "{reason}");
    assert!(!reason.contains(CAPPED), "{reason}");
    env.stop().await;
}

/// A message before 0.5 could not be sent in Bypass, and three misses paused
/// its schedule.
#[tokio::test]
async fn schedules_paused_for_want_of_bypass_stay_paused_and_say_so() {
    const WHY: &str = "the approval mode is Bypass, and Galamay sends nothing by itself in it";
    let mut env = Env::new().await;
    env.clock.set_wall_ms(1_800_000_000_000);
    let c = env.ready(1).await;
    let mut ids = Vec::new();
    for name in [
        "paused by misses",
        "paused by the user",
        "the chat was closed",
    ] {
        let draft = ScheduleDraft {
            id: None,
            name: name.into(),
            text: Some("Tidy up.".into()),
            prompt: None,
            site: "chatgpt".into(),
            chat: "chat1".into(),
            when: When::Hours { hours: 24 },
        };
        ids.push(env.engine().save_schedule(draft).await.unwrap());
    }
    drop(c);
    env.engine.take().unwrap().stop().await;
    let file = env.data.path().join(UNATTENDED_FILE);
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for (s, (failures, why)) in kept["schedules"].as_array_mut().unwrap().iter_mut().zip([
        (3, WHY),
        (1, WHY),
        (3, "the chat is not open"),
    ]) {
        s["paused"] = json!(true);
        s["failures"] = json!(failures);
        s["last"] = json!({"at": 1_700_000_000_000_i64, "result": "missed", "why": why});
    }
    std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
    env.restart().await;
    let list = env.engine().unattended().await.unwrap().schedules;
    let by_id = |id: &str| list.iter().find(|s| s.id == id).unwrap();
    let other = by_id(&ids[2]).last.as_ref().unwrap();
    assert_eq!(other.why.as_deref(), Some("the chat is not open"));
    for id in &ids[..2] {
        let s = by_id(id);
        assert!(s.paused, "nobody asked for it now");
        let why = s.last.as_ref().unwrap().why.as_deref().unwrap();
        assert!(why.contains("press Resume to go on"), "{why}");
    }
    env.stop().await;
}

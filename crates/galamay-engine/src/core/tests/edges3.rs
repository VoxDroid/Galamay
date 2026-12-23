//! More guards of the core: what waits for a page that goes away, changes
//! behind a refused one, and the limits of what goes with a message.

use std::sync::Arc;
use std::time::Duration;

use galamay_protocol::access::AccessLevel;
use galamay_protocol::extras::ExtraTools;
use galamay_protocol::wire::{Bytes32, MAX_ATTACHMENTS};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::automatic::Request;
use super::super::*;
use super::edges::{
    answer, ask, askers, bypass, call, decided, refused, result_of, results, text, with_commands,
};
use super::rig::{Rig, fwd};
use crate::extras::{ExtraBackends, ExtraState, fakes};
use crate::schedule::When;

fn switch_mode(r: &mut Rig, tab: i64) -> oneshot::Receiver<Result<SiteMode, EngineError>> {
    let (reply, got) = oneshot::channel();
    r.core.on_api(Api::SetPageMode {
        tab,
        mode: SiteMode::Task,
        any_chat: true,
        reply,
    });
    got
}

/// Every mode switch that waits is answered at once when the extension
/// leaves: none is left to run into its time limit.
#[tokio::test]
async fn a_lost_extension_answers_every_waiting_mode_switch() {
    let mut r = Rig::ready();
    r.chat_ready(2, "chat2");
    let mut first = switch_mode(&mut r, 1);
    let mut second = switch_mode(&mut r, 2);
    assert!(first.try_recv().is_err() && second.try_recv().is_err());
    r.core.handle(CoreMsg::ConnClosed { conn: 1 });
    for got in [&mut first, &mut second] {
        let why = refused(got.try_recv().expect("answered"));
        assert!(why.contains("not known whether"), "{why}");
    }
    assert!(r.core.mode_asks.is_empty());
}

/// A title belongs to one conversation: one that names another chat than the
/// tab shows changes nothing.
#[tokio::test]
async fn a_title_for_another_chat_is_not_taken() {
    let mut r = Rig::ready();
    r.frame(json!({"type": "chat_title", "tab": 1, "chat": "chat1", "title": "Mine"}));
    assert_eq!(r.core.label_of(1).title.as_deref(), Some("Mine"));
    r.frame(json!({"type": "chat_title", "tab": 1, "chat": "other", "title": "Theirs"}));
    r.frame(json!({"type": "chat_title", "tab": 9, "chat": "chat1", "title": "Nobody"}));
    assert_eq!(r.core.label_of(1).title.as_deref(), Some("Mine"));
    assert!(!r.core.tabs.contains_key(&9));
}

/// The level of the chat is looked at again as an allowed batch runs. The
/// first change that may no longer run is blocked, and the change after it,
/// which was to move the same file, is skipped: the file stays as it was.
#[tokio::test]
async fn a_change_behind_a_refused_one_does_not_run() {
    let mut r = Rig::ready();
    r.grant();
    std::fs::write(r.root.path().join("a.txt"), "old\n").unwrap();
    let over = call(
        "w1",
        "fs.write",
        json!({"path": r.at("a.txt"), "content": "new\n", "overwrite": true}),
    );
    let mv = call(
        "w2",
        "fs.move",
        json!({"from": r.at("a.txt"), "to": r.at("b.txt")}),
    );
    r.calls(1, 1, json!([over, mv]));
    r.message("approval").await;
    let task = r.open_task(1);
    let calls = [decided(&r, &task, "w1"), decided(&r, &task, "w2")];
    // The run waits for the gate while the level is lowered.
    let gate = r.core.gate.clone();
    let held = gate.lock().unwrap();
    r.core
        .decide(&task, &calls, true, Remember::Once)
        .ok()
        .expect("allowed");
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::ReadOnly)
        .unwrap();
    drop(held);
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "w1").contains("status=blocked]"), "{sent}");
    assert!(result_of(&sent, "w2").contains("status=skipped]"), "{sent}");
    let kept = std::fs::read_to_string(r.root.path().join("a.txt")).unwrap();
    assert_eq!(kept, "old\n");
    assert!(!r.root.path().join("b.txt").exists());
}

/// Long results are attached as files only while the message has room: the
/// one after the last place is sent as text.
#[tokio::test]
async fn long_results_past_the_attachment_limit_stay_in_the_message() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    r.core.attach_settings.long_results_as_file = true;
    let long = "a line of the file\n".repeat(200);
    let calls: Vec<_> = (0..=MAX_ATTACHMENTS)
        .map(|i| {
            std::fs::write(r.root.path().join(format!("{i}.txt")), &long).unwrap();
            call(
                &format!("r{i}"),
                "fs.read",
                json!({"path": r.at(&format!("{i}.txt"))}),
            )
        })
        .collect();
    r.calls(1, 1, json!(calls));
    let sent = results(&mut r).await;
    assert_eq!(
        sent["attachments"].as_array().unwrap().len(),
        MAX_ATTACHMENTS,
        "{sent}"
    );
    let said = sent["text"].as_str().unwrap();
    assert!(result_of(said, "r0").contains("is attached"), "{said}");
    let last = result_of(said, &format!("r{MAX_ATTACHMENTS}"));
    assert!(!last.contains("is attached"), "{last}");
    assert!(last.contains("a line of the file"), "{last}");
}

/// The clipboard and screen tools switched on, over `backends`.
fn with_tools(backends: ExtraBackends, attachments: bool) -> Rig {
    let mut r = Rig::ready();
    r.grant();
    r.core.extras = ExtraState::new(backends);
    r.core
        .node
        .set_extra_tools(ExtraTools {
            clipboard: true,
            screen: true,
            ..ExtraTools::default()
        })
        .unwrap();
    r.core.attach_settings.ai_attachments = attachments;
    r
}

/// A call that was blocked was never offered: it cannot be allowed, made
/// into a rule or given a window, whatever the client says it saw.
#[tokio::test]
async fn a_blocked_call_cannot_be_answered_by_any_way() {
    let mut r = with_tools(fakes::backends().0, false);
    let w = r.write("w1", "a.txt");
    let shot = call("s1", "screen.capture", json!({"target": "window"}));
    r.calls(1, 1, json!([shot, w]));
    let approval = r.message("approval").await;
    assert_eq!(approval["calls"].as_array().unwrap().len(), 1, "{approval}");
    let task = r.open_task(1);
    let forged = DecidedCall {
        call_id: "s1".into(),
        preview: Bytes32::new([0; 32]),
    };
    let got = r
        .core
        .decide(&task, std::slice::from_ref(&forged), true, Remember::Once);
    assert_eq!(got.err().map(|u| u.code), Some(ErrorCode::NotWaiting));
    let why = refused(answer(&mut r, |reply| Api::AllowAlways {
        task: task.clone(),
        call: forged,
        any_args: true,
        reply,
    }));
    assert!(why.contains("so no rule was made"), "{why}");
    let why = refused(answer(&mut r, |reply| Api::ChooseWindow {
        task: task.clone(),
        call_id: "s1".into(),
        window: 7,
        reply,
    }));
    assert!(why.contains("not a waiting request"), "{why}");
    assert_eq!(r.core.tasks[&task].phase, Phase::Approving);
    assert!(!r.root.path().join("a.txt").exists());
}

/// A read that cannot be shown as it would run is not offered, and holds
/// back no change of the batch.
#[tokio::test]
async fn a_picture_that_cannot_be_shown_holds_back_no_change() {
    let mut r = with_tools(fakes::backends().0, true);
    let shot = call("s1", "screen.capture", json!({"target": "screen 1"}));
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([shot, w]));
    let mut job = r.next_job().await;
    let JobMsg::Planned {
        result: Ok(plans), ..
    } = &mut job
    else {
        panic!("not a plan");
    };
    plans[0].effects.clear();
    r.core.on_job(job);
    let approval = r.message("approval").await;
    assert_eq!(approval["calls"].as_array().unwrap().len(), 1, "{approval}");
    assert_eq!(approval["calls"][0]["call_id"], "w1");
    let task = r.open_task(1);
    let one = decided(&r, &task, "w1");
    r.core
        .decide(&task, &[one], true, Remember::Once)
        .ok()
        .expect("allowed");
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "s1").contains("status=blocked]"), "{sent}");
    assert!(result_of(&sent, "w1").contains("status=ok]"), "{sent}");
}

struct FullClipboard;

impl crate::extras::Clipboard for FullClipboard {
    fn read_text(&self) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn write_text(&self, _: &str) -> Result<(), String> {
        Err("another program holds it".into())
    }
}

/// A clipboard that takes nothing: the call is an error that says why, in
/// the results and in the journal.
#[tokio::test]
async fn a_clipboard_that_cannot_be_written_is_an_error() {
    let backends = ExtraBackends {
        clipboard: Arc::new(FullClipboard),
        ..fakes::backends().0
    };
    let mut r = with_tools(backends, true);
    r.calls(
        1,
        1,
        json!([call("c1", "clipboard.write", json!({"text": "words"}))]),
    );
    // It asks in every approval mode.
    let approval = r.message("approval").await;
    r.allow(&approval);
    let sent = text(&mut r).await;
    let got = result_of(&sent, "c1");
    assert!(got.contains("status=error]"), "{sent}");
    assert!(got.contains("another program holds it"), "{sent}");
    let task = r.open_task(1);
    let journal = r.core.node.journal(&task).unwrap();
    let kept = format!("{journal:?}");
    assert!(kept.contains("another program holds it"), "{kept}");
}

fn ping(r: &Rig, id: &str, background: bool, times: &str) -> Value {
    let count = if cfg!(windows) { "-n" } else { "-c" };
    call(
        id,
        "proc.run",
        json!({"program": "ping", "args": [count, times, "127.0.0.1"],
            "cwd": fwd(r.root.path()), "background": background, "wait_secs": 0}),
    )
}

async fn all_ended(r: &Rig) {
    for _ in 0..1200 {
        if r.core.procs.list().iter().all(|p| !p.running) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("a process did not end");
}

/// A process that was forgotten while its restart waited for the user is not
/// run again: the call is blocked and says that the process is not known.
#[tokio::test]
async fn a_restart_of_a_forgotten_process_does_not_run() {
    let mut r = with_commands();
    bypass(&mut r);
    let run = ping(&r, "c1", true, "1");
    r.calls(1, 1, json!([run]));
    text(&mut r).await;
    all_ended(&r).await;
    r.core
        .set_mode(ApprovalMode::Manual, ModeSource::App, None)
        .unwrap();
    r.calls(
        1,
        2,
        json!([call("x1", "proc.restart", json!({"id": "p1"}))]),
    );
    let waiting = r.message("approval").await;
    // Newer processes of another chat push the old one out of what is kept.
    r.chat_ready(2, "chat2");
    let kept = |r: &Rig| r.core.procs.list().iter().any(|p| p.id == "p1");
    let mut turn = 0u64;
    while kept(&r) {
        turn += 1;
        assert!(turn <= 12, "{:?}", r.core.procs.list());
        let calls: Vec<Value> = (0..8)
            .map(|i| ping(&r, &format!("n{turn}-{i}"), true, "1"))
            .collect();
        r.calls(2, turn, json!(calls));
        let approval = r
            .until("approval", |v| v["type"] == "approval" && v["tab"] == 2)
            .await;
        r.allow(&approval);
        let st = r
            .until("results", |v| v["type"] == "send_text" && v["tab"] == 2)
            .await;
        r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
        all_ended(&r).await;
    }
    r.allow(&waiting);
    let st = r
        .until("results", |v| v["type"] == "send_text" && v["tab"] == 1)
        .await;
    let said = st["text"].as_str().unwrap();
    let got = result_of(said, "x1");
    assert!(got.contains("status=blocked]"), "{said}");
    assert!(got.contains("No process p1"), "{said}");
}

/// A question that was allowed and is stopped before its turn comes is not
/// put to the other chat.
// The gate is held on purpose while the run comes to wait for it.
#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn a_question_stopped_before_its_turn_is_not_sent() {
    let mut r = askers();
    let gate = r.core.gate.clone();
    let held = gate.lock().unwrap();
    r.calls(1, 1, json!([ask()]));
    let job = r.next_job().await;
    r.core.on_job(job);
    // The run now waits for the gate.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let task = r.open_task(1);
    r.core.stop_task(&task).unwrap();
    drop(held);
    loop {
        let job = r.next_job().await;
        let done = matches!(job, JobMsg::BatchDone { .. });
        r.core.on_job(job);
        if done {
            break;
        }
    }
    assert!(r.sent_of("say").is_empty());
}

fn auto<T>(r: &mut Rig, make: impl FnOnce(oneshot::Sender<T>) -> Request) -> oneshot::Receiver<T> {
    let (reply, got) = oneshot::channel();
    r.core.on_auto(make(reply));
    got
}

fn updates(r: &mut Rig, chat: &str) {
    let chat = chat.to_owned();
    auto(r, |reply| Request::SetAway {
        chat,
        on: true,
        reply,
    })
    .try_recv()
    .unwrap()
    .unwrap();
}

/// Starts a command from `tab` that goes on for a moment in the background,
/// so that the AI has its result before the command ends.
async fn short_process(r: &mut Rig, tab: i64, turn: u64) {
    let run = ping(r, "p", true, "3");
    r.calls(tab, turn, json!([run]));
    let st = r
        .until("results", |v| v["type"] == "send_text" && v["tab"] == tab)
        .await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    all_ended(r).await;
}

/// The end of a process is told only to a chat that asked for updates, and
/// one that waits to be told is dropped when its chat leaves the list.
#[tokio::test]
async fn an_end_is_kept_only_for_a_chat_that_is_still_listed_for_updates() {
    let mut r = with_commands();
    bypass(&mut r);
    r.chat_ready(2, "chat2");
    r.chat_ready(3, "chat3");
    updates(&mut r, "chat1");
    updates(&mut r, "chat2");
    // The clocks of a switch and of a process end are read apart.
    std::thread::sleep(Duration::from_millis(20));
    // chat3 has no updates on.
    short_process(&mut r, 3, 1).await;
    short_process(&mut r, 1, 1).await;
    // In the mode that runs everything an end is given up at once.
    r.core
        .set_mode(ApprovalMode::Manual, ModeSource::App, None)
        .unwrap();
    // Noticed, and not told yet: the chat has only just been quiet.
    r.sent();
    for _ in 0..3 {
        r.core.automatic_tick();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(r.sent_of("say").is_empty(), "nothing is said now");
    // The tab goes on to another conversation: chat1 is nowhere any more.
    r.chat_ready(1, "other");
    r.sent();
    for _ in 0..2 {
        r.clock.advance(Duration::from_secs(120));
        r.core.automatic_tick();
    }
    assert!(r.sent_of("say").is_empty());
    let got = auto(&mut r, |reply| Request::Get { reply })
        .try_recv()
        .unwrap();
    assert_eq!(got.away.len(), 1, "{:?}", got.away);
    assert_eq!(got.away[0].chat, "chat2");
}

/// A page that says it could not type a message it had already shown, after
/// the user wrote: what the user did stands, and the chat stays theirs.
#[tokio::test]
async fn a_late_failure_does_not_take_the_chat_from_the_user_again() {
    let mut r = Rig::ready();
    let id = auto(&mut r, |reply| Request::Save {
        draft: crate::schedule::ScheduleDraft {
            id: None,
            name: "tests".into(),
            text: Some("Run the tests.".into()),
            prompt: None,
            site: "chatgpt".into(),
            chat: "chat1".into(),
            when: When::Hours { hours: 3 },
        },
        reply,
    })
    .try_recv()
    .unwrap()
    .unwrap();
    let mut ran = auto(&mut r, |reply| Request::RunNow { id, reply });
    let say = r.sent_of("say").pop().expect("typed");
    r.frame(json!({"type": "user_message", "tab": 1, "text": say["text"], "own": true}));
    assert!(r.core.alone(1).is_some(), "nobody is there");
    r.frame(json!({"type": "user_message", "tab": 1, "text": "I am here."}));
    assert!(r.core.alone(1).is_none());
    r.frame(
        json!({"type": "delivery", "re": say["id"], "ok": false, "error": "composer_not_found"}),
    );
    r.core.automatic_tick();
    assert!(r.core.alone(1).is_none(), "the chat is the user's");
    assert!(ran.try_recv().is_ok(), "the app is answered");
}

/// Switching off the taking of work, when that cannot be written, says so.
#[tokio::test]
async fn a_switch_of_the_help_between_chats_that_cannot_be_saved_says_so() {
    let mut r = askers();
    let file = crate::unattended::UNATTENDED_FILE;
    std::fs::create_dir_all(r.data.path().join(format!("{file}.tmp")).join("x")).unwrap();
    let got = r.core.set_chat_switch("chat2".into(), true, false);
    assert!(got.is_err(), "{got:?}");
}

/// Runs job reports and page answers until the results of `tab` are typed.
async fn results_of(r: &mut Rig, tab: i64) -> String {
    let st = r
        .until("results", |v| v["type"] == "send_text" && v["tab"] == tab)
        .await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    st["text"].as_str().unwrap().to_owned()
}

/// Ended questions are forgotten, the oldest first, past the number that is
/// kept; a question that is still open is not, however old.
#[tokio::test]
async fn old_ended_questions_are_forgotten_but_no_open_one() {
    let mut r = askers();
    r.chat_ready(3, "chat3");
    r.chat_ready(4, "chat4");
    r.core.set_chat_switch("chat3".into(), false, true).unwrap();
    r.core.set_chat_switch("chat4".into(), true, true).unwrap();
    r.sent();
    // q1 is typed into chat2 and stays open.
    r.calls(1, 1, json!([ask()]));
    let say = r.message("say").await;
    r.frame(json!({"type": "user_message", "tab": 2, "text": say["text"], "own": true}));
    r.frame(json!({"type": "delivery", "re": say["id"], "ok": true}));
    r.core.automatic_tick();
    results_of(&mut r, 1).await;
    let to = r.core.chat_short_name("chat4").unwrap();
    for turn in 1..=22u64 {
        let question = call("a", "chat.ask", json!({"to": to, "text": "And?"}));
        r.calls(3, turn, json!([question]));
        let say = r.message("say").await;
        assert_eq!(say["tab"], 4);
        r.frame(json!({"type": "delivery", "re": say["id"], "ok": false, "error": "composer_not_found"}));
        r.core.automatic_tick();
        let said = results_of(&mut r, 3).await;
        assert!(said.contains("Nothing was sent"), "{said}");
    }
    r.calls(3, 23, json!([call("l", "chat.list", json!({}))]));
    let list = results_of(&mut r, 3).await;
    assert!(list.contains(": busy"), "{list}");
    assert!(list.contains(": free"), "{list}");
    r.core.automatic_tick();
    let read = |id: &str| json!([call("g", "chat.answer", json!({"id": id, "wait_secs": 0}))]);
    r.calls(1, 2, read("q2"));
    let gone = results_of(&mut r, 1).await;
    assert!(gone.contains("There is no question q2"), "{gone}");
    r.calls(1, 3, read("q1"));
    let open = results_of(&mut r, 1).await;
    assert!(!open.contains("There is no question"), "{open}");
}

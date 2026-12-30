//! What the user is told when something they asked for cannot be done, and
//! what a step does when one of its calls can no longer run.

use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;

use galamay_node::{Checkpoint, ExternalTool};
use galamay_protocol::access::ToolGroup;
use galamay_protocol::extras::ExtraTools;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::*;
use super::handlers::break_node;
use super::rig::{Rig, fwd};

pub(super) fn answer<T>(r: &mut Rig, make: impl FnOnce(oneshot::Sender<T>) -> Api) -> T {
    let (reply, mut got) = oneshot::channel();
    r.core.on_api(make(reply));
    got.try_recv().expect("no answer")
}

pub(super) fn call(id: &str, tool: &str, args: Value) -> Value {
    json!({"id": id, "tool": tool, "args": args})
}

/// The granted folder with commands on, in Manual mode.
pub(super) fn with_commands() -> Rig {
    let mut r = Rig::ready();
    r.grant();
    let dir = fwd(r.root.path());
    r.core.node.set_commands(&dir, true).unwrap();
    r.sent();
    r
}

pub(super) fn bypass(r: &mut Rig) {
    r.core
        .set_mode(ApprovalMode::Bypass, ModeSource::App, None)
        .unwrap();
    r.sent();
}

/// A command line of this system.
fn line(text: &str) -> (&'static str, Vec<String>) {
    if cfg!(windows) {
        ("cmd", vec!["/c".into(), text.into()])
    } else {
        ("sh", vec!["-c".into(), text.into()])
    }
}

pub(super) fn run_line(r: &Rig, id: &str, text: &str) -> Value {
    let (program, args) = line(text);
    call(
        id,
        "proc.run",
        json!({"program": program, "args": args, "cwd": fwd(r.root.path())}),
    )
}

/// The results typed into the chat; the page takes them.
pub(super) async fn results(r: &mut Rig) -> Value {
    let st = r.message("send_text").await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    st
}

pub(super) async fn text(r: &mut Rig) -> String {
    results(r).await["text"].as_str().unwrap().to_owned()
}

/// The result of the call `id`, header and body.
pub(super) fn result_of(text: &str, id: &str) -> String {
    let start = text
        .find(&format!("[result id={id} "))
        .unwrap_or_else(|| panic!("no result for {id} in {text}"));
    let rest = &text[start..];
    rest[..rest.find("[/result]").unwrap()].to_owned()
}

pub(super) fn decided(r: &Rig, task: &str, call_id: &str) -> DecidedCall {
    let c = r.core.tasks[task]
        .batch
        .as_ref()
        .unwrap()
        .calls
        .iter()
        .find(|c| c.call.id.as_str() == call_id)
        .unwrap();
    DecidedCall {
        call_id: call_id.into(),
        preview: c.preview.as_ref().unwrap().preview,
    }
}

fn always(
    r: &mut Rig,
    task: &str,
    call: DecidedCall,
    any_args: bool,
) -> Result<galamay_node::allow::CommandRule, EngineError> {
    let task = task.to_owned();
    answer(r, |reply| Api::AllowAlways {
        task,
        call,
        any_args,
        reply,
    })
}

/// The same, with the user's allow-list kept in the data folder.
pub(super) fn with_rules() -> Rig {
    let mut r = with_commands();
    let rules = crate::rules::CommandRules::open(r.data.path()).0;
    r.core = r.core.with_rules(rules);
    r
}

fn end_processes(r: &mut Rig) {
    let tasks: Vec<String> = r.core.tasks.keys().cloned().collect();
    for t in tasks {
        r.core.procs.stop_task(&t);
    }
}

pub(super) fn refused(e: Result<impl std::fmt::Debug, EngineError>) -> String {
    e.unwrap_err().to_string()
}

#[tokio::test]
async fn a_rule_is_made_only_from_a_command_that_waits_for_an_answer() {
    let mut r = with_rules();
    let first = run_line(&r, "c1", "echo hi");
    let write = r.write("w1", "a.txt");
    r.calls(1, 1, json!([first, write]));
    r.message("approval").await;
    let task = r.open_task(1);
    let command = decided(&r, &task, "c1");
    let file = decided(&r, &task, "w1");

    let same = decided(&r, &task, "c1");
    let gone = always(&mut r, "t-none", same, false);
    assert!(matches!(gone, Err(EngineError::UnknownTask(_))), "{gone:?}");
    let why = refused(always(&mut r, &task, file, false));
    assert!(why.contains("That call is not a command."), "{why}");
    // A shell with any arguments would be any command at all.
    let same = decided(&r, &task, "c1");
    let why = refused(always(&mut r, &task, same, true));
    assert!(why.contains("arguments"), "{why}");
    assert!(r.core.rules.list().is_empty());

    // Decided already: it is not waiting any more.
    r.core
        .decide(&task, std::slice::from_ref(&command), false, Remember::Once)
        .ok();
    let why = refused(always(&mut r, &task, command, false));
    assert!(why.contains("not waiting for an answer"), "{why}");
    assert!(r.core.rules.list().is_empty());
}

/// Raising the mode lets a waiting command go ahead under a rule the user
/// made, and lowering it takes that back.
#[tokio::test]
async fn a_rule_lets_a_waiting_command_go_when_the_mode_is_raised() {
    let mut r = with_rules();
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let ping = |r: &Rig, id: &str, times: &str| {
        let args = json!([count, times, "127.0.0.1"]);
        call(
            id,
            "proc.run",
            json!({"program": "ping", "args": args, "cwd": fwd(r.root.path())}),
        )
    };
    // The rule names exact arguments: the second command is not covered, so
    // the step does not start yet.
    let calls = json!([ping(&r, "c1", "1"), ping(&r, "c2", "2")]);
    r.calls(1, 1, calls);
    r.message("approval").await;
    let task = r.open_task(1);
    let command = decided(&r, &task, "c1");
    let rule = always(&mut r, &task, command, false).unwrap();
    assert!(rule.program.to_lowercase().contains("ping"), "{rule:?}");
    r.sent();
    r.core
        .set_mode(ApprovalMode::Auto, ModeSource::App, None)
        .unwrap();
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert!(batch.calls[0].decision.is_some(), "the rule decides it");
    assert!(batch.calls[0].by_rule.is_some());
    assert_eq!(batch.calls[1].decision, None, "no rule covers it");
    // Back to Manual: it waits for the user again.
    r.sent();
    r.core
        .set_mode(ApprovalMode::Manual, ModeSource::App, None)
        .unwrap();
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert!(batch.calls[0].decision.is_none());
    assert!(batch.calls[0].by_rule.is_none());
    let again = r.sent_of("approval").pop().expect("asked again");
    assert_eq!(again["calls"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_mode_that_is_kept_but_cannot_be_written_is_warned_about() {
    let mut r = Rig::with(|data| {
        let record = data.join(crate::modestore::MODE_FILE);
        std::fs::create_dir_all(record.join("in-the-way")).unwrap();
    });
    r.connect();
    r.emitted();
    r.core
        .set_mode(ApprovalMode::Manual, ModeSource::App, None)
        .unwrap();
    let warned = r.warnings();
    assert!(warned[0].contains("could not be saved"), "{warned:?}");
}

/// The page says a delivery failed and not why: the same text is tried again,
/// and then the user is told there was no reason.
#[tokio::test]
async fn a_delivery_that_fails_without_a_reason_ends_in_a_pause_that_says_so() {
    for error in [
        None,
        Some(format!("The file was refused.{ATTACH_FAILED_END}")),
    ] {
        let mut r = Rig::ready();
        r.grant();
        let c = r.list("l1");
        r.calls(1, 1, json!([c]));
        let mut st = r.message("send_text").await;
        let task = r.open_task(1);
        for _ in 0..MAX_SEND_FAILURES {
            let mut m = json!({"type": "delivery", "re": st["id"], "ok": false});
            if let Some(e) = &error {
                m["error"] = json!(e);
            }
            r.sent();
            r.frame(m);
            r.clock.advance(Duration::from_secs(60));
            r.core.housekeeping();
            if let Some(next) = r.sent_of("send_text").pop() {
                assert_eq!(next["text"], st["text"]);
                st = next;
            }
        }
        let t = &r.core.tasks[&task];
        assert_eq!(t.state, TaskState::Paused, "{error:?}");
        let why = t.reason.as_deref().unwrap();
        let said = error.as_deref().unwrap_or("no reason given");
        assert!(why.contains(&quoted(said, 200)), "{why}");
        assert!(t.held.is_some(), "Continue types it again");
    }
}

#[tokio::test]
async fn an_ended_task_does_not_go_on() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.core.stop_task(&task).unwrap();
    assert!(matches!(
        r.core.resume_task(&task),
        Err(EngineError::Refused(_))
    ));
    assert_eq!(r.core.tasks[&task].state, TaskState::Stopped);
}

#[tokio::test]
async fn a_probe_of_a_tab_that_is_not_there_or_without_the_extension_is_refused() {
    let mut r = Rig::ready();
    for tab in [-3, 99] {
        let got = answer(&mut r, |reply| Api::ProbeChat {
            tab,
            trace: false,
            reply,
        });
        assert!(matches!(got, Err(EngineError::UnknownTab(t)) if t == tab));
    }
    r.core.handle(CoreMsg::ConnClosed { conn: 1 });
    let got = answer(&mut r, |reply| Api::ProbeChat {
        tab: 1,
        trace: false,
        reply,
    });
    let why = refused(got);
    assert!(why.contains("not connected"), "{why}");
}

fn say(r: &mut Rig, tab: i64) -> oneshot::Receiver<Result<SayOutcome, EngineError>> {
    let (reply, got) = oneshot::channel();
    r.core.on_api(Api::Say {
        tab,
        text: "Hello".into(),
        chat: None,
        by_user: true,
        reply,
    });
    got
}

fn page_mode(r: &mut Rig) -> oneshot::Receiver<Result<SiteMode, EngineError>> {
    let (reply, got) = oneshot::channel();
    r.core.on_api(Api::SetPageMode {
        tab: 1,
        mode: SiteMode::Task,
        any_chat: true,
        reply,
    });
    got
}

#[tokio::test]
async fn a_message_to_a_tab_that_is_gone_or_a_page_that_gives_no_reason() {
    let mut r = Rig::ready();
    let got = say(&mut r, 42).try_recv().unwrap();
    assert!(matches!(got, Err(EngineError::UnknownTab(42))), "{got:?}");

    let mut got = say(&mut r, 1);
    let said = r.sent_of("say").pop().unwrap();
    r.frame(json!({"type": "delivery", "re": said["id"], "ok": false}));
    let why = refused(got.try_recv().unwrap());
    assert!(why.contains("no reason given"), "{why}");
}

/// An extension that stopped reading gets nothing more; the caller is told
/// that nothing was sent.
#[tokio::test]
async fn what_cannot_be_queued_for_the_extension_is_reported_as_not_sent() {
    for kind in ["say", "mode", "control"] {
        let mut r = Rig::new();
        r.connect_with(1, 64);
        r.chat_ready(1, "chat1");
        // The queue is filled to the brim; nothing is read from it.
        while r.core.session.as_ref().is_some_and(|s| s.tx.capacity() > 0) {
            r.core.push(Outbound::Text("{}".into()));
        }
        let why = match kind {
            "say" => refused(say(&mut r, 1).try_recv().unwrap()),
            "mode" => refused(page_mode(&mut r).try_recv().unwrap()),
            // A control client's message leaves no mark on the chat either.
            _ => {
                let (reply, mut got) = oneshot::channel();
                let text = "Hello".into();
                let sent = r.core.start_say(1, text, None, BY_CONTROL, false, reply);
                assert_eq!(sent, None);
                refused(got.try_recv().unwrap())
            }
        };
        assert!(why.contains("could not queue"), "{why}");
        assert!(r.core.says.is_empty() && r.core.mode_asks.is_empty());
        assert_eq!(r.core.alone(1), None);
    }
}

/// The same mode reported again changes nothing the app shows.
#[tokio::test]
async fn a_mode_switch_that_changes_nothing_is_not_told_as_a_change() {
    let mut r = Rig::ready();
    let mut changes = Vec::new();
    for _ in 0..2 {
        let mut got = page_mode(&mut r);
        let ask = r.sent_of("set_page_mode").pop().unwrap();
        r.emitted();
        r.frame(json!({"type": "page_mode_result", "re": ask["id"], "mode": "task", "ok": true}));
        assert_eq!(got.try_recv().unwrap().unwrap(), SiteMode::Task);
        changes.push(
            r.emitted()
                .iter()
                .filter(|e| matches!(e, EngineEvent::ChatsChanged {}))
                .count(),
        );
    }
    assert_eq!(changes, [1, 0]);
    // A report of the page that says what is known already.
    r.frame(
        json!({"type": "chat_page", "tab": 1, "chat": "chat1", "hidden": false, "mode": "task"}),
    );
    assert!(r.emitted().is_empty());
}

fn model(r: &mut Rig, name: &str) {
    r.frame(
        json!({"type": "chat_page", "tab": 1, "chat": "chat1", "hidden": false, "model": name}),
    );
}

#[tokio::test]
async fn another_model_without_a_task_that_runs_pauses_nothing() {
    let mut r = Rig::ready();
    r.core.safety.pause_on_model_change = true;
    model(&mut r, "one");
    r.emitted();
    model(&mut r, "two");
    assert!(r.warnings().is_empty(), "no task, nothing to say");
    let (task, _) = r.waiting_write().await;
    r.core.pause(&task, "A pause.".into());
    r.emitted();
    model(&mut r, "three");
    assert!(r.warnings().is_empty());
    assert_eq!(r.core.tasks[&task].reason.as_deref(), Some("A pause."));
}

#[tokio::test]
async fn the_windows_cannot_be_listed_without_a_screen() {
    let mut r = Rig::ready();
    let got = answer(&mut r, |reply| Api::ListWindows { reply });
    let why = refused(got);
    assert!(why.contains("could not list the windows"), "{why}");
}

#[tokio::test]
async fn the_settings_go_out_only_when_something_changed_and_someone_listens() {
    let mut r = Rig::new();
    r.core.on_api(Api::PromptsChanged);
    r.core.on_api(Api::SetLanguage {
        language: Some("de".into()),
    });
    r.connect();
    r.core.on_api(Api::SetLanguage {
        language: Some("de".into()),
    });
    assert_eq!(r.sent_of("settings"), Vec::<Value>::new());
    r.core.on_api(Api::SetLanguage {
        language: Some("fr".into()),
    });
    assert_eq!(r.sent_of("settings")[0]["language"], "fr");
    r.core.on_api(Api::PromptsChanged);
    assert_eq!(r.sent_of("settings").len(), 1);
}

/// The app lists the approvals in the same order every time, and shows what
/// the user last asked only when it is not the task's goal already.
#[tokio::test]
async fn approvals_are_listed_by_task_with_the_latest_request() {
    let mut r = Rig::ready();
    r.grant();
    r.chat_ready(2, "chat2");
    for tab in [2, 1] {
        r.frame(json!({"type": "user_message", "tab": tab, "text": "Make a file."}));
        let w = r.write("w1", &format!("f{tab}.txt"));
        r.calls(tab, 1, json!([w]));
        r.until("approval", |v| v["type"] == "approval" && v["tab"] == tab)
            .await;
    }
    let listed = answer(&mut r, |reply| Api::Approvals { reply });
    let tasks: Vec<&str> = listed.iter().map(|a| a.task.as_str()).collect();
    let mut sorted = tasks.clone();
    sorted.sort_unstable();
    assert_eq!(tasks, sorted);
    assert_eq!(tasks.len(), 2);
    assert!(listed.iter().all(|a| a.asked.is_none()), "it is the goal");
    let first = r.open_task(1);
    r.core.tasks.get_mut(&first).unwrap().goal = "An older wish.".into();
    let listed = answer(&mut r, |reply| Api::Approvals { reply });
    let mine = listed.iter().find(|a| a.task == first).unwrap();
    assert_eq!(mine.asked.as_deref(), Some("Make a file."));
}

/// A plan that belongs to an earlier batch changes nothing.
#[tokio::test]
async fn a_plan_of_another_batch_is_not_taken_for_this_one() {
    let mut r = Rig::ready();
    r.grant();
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([w]));
    let planned = r.next_job().await;
    let task = r.open_task(1);
    r.sent();
    r.core.on_planned(&task, 99, Ok(Vec::new()), None);
    assert_eq!(r.sent(), Vec::<Value>::new());
    assert_eq!(r.core.tasks[&task].phase, Phase::Planning);
    r.core.on_job(planned);
    r.message("approval").await;
}

#[tokio::test]
async fn a_blocked_call_stays_blocked_when_the_task_is_stopped() {
    let mut r = Rig::ready();
    r.grant();
    let outside = tempfile::tempdir().unwrap();
    let read = call(
        "r1",
        "fs.read",
        json!({"path": fwd(&outside.path().join("x.txt"))}),
    );
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([read, w]));
    r.message("approval").await;
    let task = r.open_task(1);
    r.core.stop_task(&task).unwrap();
    let t = &r.core.tasks[&task];
    assert_eq!(t.cards[0].status, CardStatus::Blocked);
    assert_ne!(t.cards[1].status, CardStatus::Blocked);
    assert_ne!(t.cards[1].status, CardStatus::NeedsApproval);
}

/// Results too long to type go as files, at most as many as one message
/// takes; the others are typed. What the user wrote meanwhile is kept above
/// them, also when the site cannot take the files after all.
#[tokio::test]
async fn long_results_go_as_files_up_to_what_one_message_takes() {
    let mut r = Rig::ready();
    r.grant();
    r.core.attach_settings.long_results_as_file = true;
    let reads: Vec<Value> = (0..=galamay_protocol::wire::MAX_ATTACHMENTS)
        .map(|n| {
            let name = format!("long{n}.txt");
            std::fs::write(
                r.root.path().join(&name),
                format!("{n} words\n").repeat(600),
            )
            .unwrap();
            call(&format!("r{n}"), "fs.read", json!({"path": r.at(&name)}))
        })
        .collect();
    r.calls(1, 1, json!(reads));
    let planned = r.next_job().await;
    r.core.on_job(planned);
    // The user writes while the step runs.
    r.frame(json!({"type": "user_message", "tab": 1, "text": "And then?"}));
    let st = r.message("send_text").await;
    let sent = st["text"].as_str().unwrap().to_owned();
    assert!(sent.starts_with(BEFORE_USER_LINE), "{sent}");
    let files = st["attachments"].as_array().unwrap();
    assert_eq!(files.len(), galamay_protocol::wire::MAX_ATTACHMENTS);
    assert!(sent.contains("is long"), "{sent}");
    let last = result_of(
        &sent,
        &format!("r{}", galamay_protocol::wire::MAX_ATTACHMENTS),
    );
    assert!(last.matches("8 words").count() > 500, "typed whole");
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": false,
        "error": format!("The site refused the files.{ATTACH_FAILED_END}")}));
    let again = r.message("send_text").await;
    let typed = again["text"].as_str().unwrap();
    assert!(typed.starts_with(BEFORE_USER_LINE), "{typed}");
    let left = again.get("attachments").and_then(Value::as_array);
    assert!(left.is_none_or(Vec::is_empty), "{again}");
    assert!(result_of(typed, "r0").matches("0 words").count() > 500);
}

/// A call stopped before its turn takes the changes that depend on it with
/// it: the move of a file whose new text was not written does not happen.
#[tokio::test]
async fn a_change_that_depends_on_a_stopped_one_is_not_made() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    std::fs::write(r.root.path().join("a.txt"), "old\n").unwrap();
    let c = call("r0", "fs.read", json!({"path": r.at("a.txt")}));
    r.calls(1, 1, json!([c]));
    results(&mut r).await;
    let w = r.write("w1", "a.txt");
    let m = call(
        "m1",
        "fs.move",
        json!({"from": r.at("a.txt"), "to": r.at("b.txt")}),
    );
    r.calls(1, 2, json!([w, m]));
    let planned = r.next_job().await;
    let (release, released) = channel::<()>();
    let (held, is_held) = channel();
    let gate = r.core.gate.clone();
    let other = std::thread::spawn(move || {
        let _gate = gate.lock().unwrap();
        held.send(()).unwrap();
        released.recv().unwrap();
    });
    is_held.recv().unwrap();
    r.core.on_job(planned);
    let task = r.open_task(1);
    r.core.tasks[&task].batch.as_ref().unwrap().calls[0]
        .call_stop
        .store(true, Ordering::SeqCst);
    release.send(()).unwrap();
    other.join().unwrap();
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "w1").contains("status=blocked]"), "{sent}");
    assert!(result_of(&sent, "m1").contains("status=skipped]"), "{sent}");
    assert_eq!(
        std::fs::read_to_string(r.root.path().join("a.txt")).unwrap(),
        "old\n"
    );
    assert!(!r.root.path().join("b.txt").exists());
}

/// The user switches a group of tools off while an earlier call of the step
/// runs: the later read of that group does not happen.
#[tokio::test]
async fn a_group_switched_off_during_a_step_stops_its_later_reads() {
    let mut r = Rig::ready();
    r.grant();
    r.core
        .node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            ..ExtraTools::default()
        })
        .unwrap();
    bypass(&mut r);
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([w, call("s1", "sys.info", json!({}))]));
    let planned = r.next_job().await;
    let (release, released) = channel::<()>();
    let (held, is_held) = channel();
    let gate = r.core.gate.clone();
    let other = std::thread::spawn(move || {
        let _gate = gate.lock().unwrap();
        held.send(()).unwrap();
        released.recv().unwrap();
    });
    is_held.recv().unwrap();
    r.core.on_job(planned);
    let started = r.next_job().await;
    r.core.on_job(started);
    r.core
        .chats
        .set_group("chat1", None, ToolGroup::Computer, false)
        .unwrap();
    release.send(()).unwrap();
    other.join().unwrap();
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "w1").contains("status=ok]"), "{sent}");
    assert!(result_of(&sent, "s1").contains("status=blocked]"), "{sent}");
}

/// A shell line or typing that the AI wrote wrong is not run, and the AI is
/// told what is wrong with it.
#[tokio::test]
async fn a_line_or_typing_that_is_written_wrong_is_not_run() {
    let mut r = with_commands();
    bypass(&mut r);
    r.calls(
        1,
        1,
        json!([
            call("s1", "proc.shell", json!({"terminal": "t"})),
            call("w1", "proc.write", json!({"text": "x"})),
        ]),
    );
    let sent = text(&mut r).await;
    for id in ["s1", "w1"] {
        let got = result_of(&sent, id);
        assert!(!got.contains("status=ok]"), "{sent}");
    }
    assert!(result_of(&sent, "s1").contains("command"), "{sent}");
    assert!(result_of(&sent, "w1").contains("id"), "{sent}");
    assert!(r.core.procs.list().is_empty());
}

fn shell(r: &Rig, id: &str, command: &str, wait: Option<u64>) -> Value {
    let mut args = json!({"command": command, "cwd": fwd(r.root.path()), "terminal": "t"});
    if let Some(w) = wait {
        args["wait_secs"] = json!(w);
    }
    call(id, "proc.shell", args)
}

fn long_command() -> &'static str {
    if cfg!(windows) {
        "ping -n 60 127.0.0.1"
    } else {
        "sleep 60"
    }
}

/// Two tabs that show one conversation share its terminals: a line does not
/// start in a terminal whose last line still runs.
#[tokio::test]
async fn a_line_does_not_start_in_a_terminal_that_is_busy() {
    let mut r = with_commands();
    bypass(&mut r);
    r.chat_ready(2, "chat1");
    let first = shell(&r, "s1", long_command(), Some(1));
    let second = shell(&r, "s2", "echo second", None);
    r.calls(1, 1, json!([first]));
    let one = r.next_job().await;
    r.calls(2, 2, json!([second]));
    let two = r.next_job().await;
    r.core.on_job(one);
    let st = r.until("first results", |v| v["type"] == "send_text").await;
    let sent = st["text"].as_str().unwrap();
    assert!(result_of(sent, "s1").contains("status=running]"), "{sent}");
    r.core.on_job(two);
    let st = r
        .until("second results", |v| {
            v["type"] == "send_text" && v["tab"] == 2
        })
        .await;
    let sent = st["text"].as_str().unwrap();
    assert!(result_of(sent, "s2").contains("status=blocked]"), "{sent}");
    assert!(sent.contains("still runs"), "{sent}");
    end_processes(&mut r);
}

/// A restarted command that ends at once says how it ended.
#[tokio::test]
async fn a_restarted_command_that_ends_at_once_says_how_it_ended() {
    for (command, status) in [("echo again", "status=ok]"), ("exit 3", "status=error]")] {
        let mut r = with_commands();
        bypass(&mut r);
        let mut c = run_line(&r, "c1", command);
        c["args"]["background"] = json!(true);
        c["args"]["wait_secs"] = json!(30);
        r.calls(1, 1, json!([c]));
        text(&mut r).await;
        r.calls(
            1,
            2,
            json!([call("s1", "proc.restart", json!({"id": "p1"}))]),
        );
        let sent = text(&mut r).await;
        assert!(result_of(&sent, "s1").contains(status), "{command}: {sent}");
    }
}

/// A command that reads what is typed into it, started and ready.
async fn listener(r: &mut Rig) {
    let (program, args) = if cfg!(windows) {
        (
            "powershell",
            json!([
                "-NoProfile",
                "-Command",
                "'ready'; $l = [Console]::In.ReadLine(); 'got ' + $l"
            ]),
        )
    } else {
        (
            "sh",
            json!(["-c", "echo ready; read -r l; echo \"got $l\""]),
        )
    };
    let c = call(
        "c1",
        "proc.run",
        json!({"program": program, "args": args, "cwd": fwd(r.root.path()),
            "background": true, "input": true, "wait_secs": 30, "until": "ready"}),
    );
    r.calls(1, 1, json!([c]));
    let sent = text(r).await;
    assert!(sent.contains("ready"), "{sent}");
}

fn wait_ended(r: &Rig) {
    for _ in 0..600 {
        if r.core.procs.list().iter().all(|p| !p.running) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("still running");
}

/// The command ended while the typing waited to be run.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_typed_into_a_command_that_has_ended() {
    for as_it_starts in [false, true] {
        let mut r = with_commands();
        bypass(&mut r);
        listener(&mut r).await;
        r.calls(
            1,
            2,
            json!([call(
                "w1",
                "proc.write",
                json!({"id": "p1", "text": "secret"})
            )]),
        );
        let planned = r.next_job().await;
        let task = r.open_task(1);
        let procs = r.core.procs.clone();
        if as_it_starts {
            r.faults.at(Checkpoint::Pending, move || {
                procs.stop_task(&task);
                for _ in 0..600 {
                    if procs.list().iter().all(|p| !p.running) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        } else {
            end_processes(&mut r);
            wait_ended(&r);
        }
        r.core.on_job(planned);
        let sent = text(&mut r).await;
        let got = result_of(&sent, "w1");
        assert!(!got.contains("status=ok]"), "{as_it_starts}: {sent}");
        assert!(!sent.contains("got secret"), "{sent}");
    }
}

#[tokio::test]
async fn a_plan_outside_plan_mode_or_a_stop_of_nothing_is_an_error() {
    let mut r = with_commands();
    bypass(&mut r);
    r.calls(
        1,
        1,
        json!([
            call("p1", "plan.submit", json!({"text": "1. Read."})),
            call("s1", "proc.stop", json!({"id": "p9"})),
        ]),
    );
    let sent = text(&mut r).await;
    assert!(!result_of(&sent, "p1").contains("status=ok]"), "{sent}");
    assert!(!result_of(&sent, "s1").contains("status=ok]"), "{sent}");
    assert!(r.core.chats.pending_plans().is_empty());
}

/// Tab 1 may ask `chat2`, and Bypass runs what is planned.
pub(super) fn askers() -> Rig {
    let mut r = Rig::ready();
    r.chat_ready(2, "chat2");
    r.core.set_chat_switch("chat1".into(), false, true).unwrap();
    r.core.set_chat_switch("chat2".into(), true, true).unwrap();
    bypass(&mut r);
    r
}

pub(super) fn ask() -> Value {
    call(
        "q1",
        "chat.ask",
        json!({"to": "chat-2", "text": "What is there?"}),
    )
}

#[tokio::test]
async fn a_question_is_not_sent_when_it_may_not_run_any_more() {
    for stopped in [false, true] {
        let mut r = askers();
        r.calls(1, 1, json!([ask()]));
        let planned = r.next_job().await;
        if stopped {
            let task = r.open_task(1);
            let stop = r.core.tasks[&task].batch.as_ref().unwrap().calls[0]
                .call_stop
                .clone();
            r.faults.at(Checkpoint::Pending, move || {
                stop.store(true, Ordering::SeqCst);
            });
        } else {
            break_node(&r);
        }
        r.core.on_job(planned);
        let st = r.until("results", |v| v["type"] == "send_text").await;
        let sent = st["text"].as_str().unwrap();
        let got = result_of(sent, "q1");
        if stopped {
            assert!(got.contains("status=blocked]"), "{sent}");
        } else {
            assert!(got.contains("Nothing was sent: "), "{sent}");
        }
        assert_eq!(r.sent_of("say"), Vec::<Value>::new());
    }
}

/// Runs the batch of `calls` up to the report the chat tools send the engine,
/// which is returned unhandled.
async fn chat_report(r: &mut Rig, turn: u64, calls: Value) -> JobMsg {
    r.calls(1, turn, calls);
    loop {
        match r.next_job().await {
            report @ JobMsg::Chat(_) => return report,
            other => r.core.on_job(other),
        }
    }
}

/// Galamay closes while a chat tool waits for its answer: the call says that
/// none came, and claims nothing.
#[tokio::test]
async fn a_chat_tool_that_gets_no_answer_says_so() {
    for (tool, args, words) in [
        (
            "chat.ask",
            json!({"to": "chat-2", "text": "Hi"}),
            "not known whether",
        ),
        ("chat.list", json!({}), "did not get an answer"),
        ("chat.answer", json!({"id": "q1"}), "did not get an answer"),
    ] {
        let mut r = askers();
        let report = chat_report(&mut r, 1, json!([call("c1", tool, args)])).await;
        drop(report);
        let sent = text(&mut r).await;
        let got = result_of(&sent, "c1");
        assert!(got.contains("status=error]"), "{tool}: {sent}");
        assert!(got.contains(words), "{tool}: {sent}");
    }
}

/// Another AI's words are given only once it is written down that the task
/// has read them.
#[tokio::test]
async fn an_answer_is_not_given_when_reading_it_cannot_be_recorded() {
    let mut r = askers();
    r.calls(1, 1, json!([ask()]));
    let say = loop {
        r.sent();
        let job = r.next_job().await;
        r.core.on_job(job);
        if let Some(say) = r.sent_of("say").pop() {
            break say;
        }
    };
    r.frame(json!({"type": "delivery", "re": say["id"], "ok": true}));
    r.core.automatic_tick();
    text(&mut r).await;
    // The other chat answers.
    r.reply(2, 1, "A folder with one file.");
    let report = chat_report(
        &mut r,
        2,
        json!([call("a1", "chat.answer", json!({"id": "q1"}))]),
    )
    .await;
    break_node(&r);
    r.core.on_job(report);
    let sent = text(&mut r).await;
    let got = result_of(&sent, "a1");
    assert!(got.contains("status=error]"), "{sent}");
    assert!(!sent.contains("A folder with one file."), "{sent}");
}

/// An extra tool switched off between the plan and the run does nothing.
#[tokio::test]
async fn an_extra_tool_switched_off_before_it_runs_does_nothing() {
    let mut r = Rig::ready();
    r.core
        .node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            ..ExtraTools::default()
        })
        .unwrap();
    bypass(&mut r);
    r.calls(1, 1, json!([call("s1", "sys.info", json!({}))]));
    let planned = r.next_job().await;
    r.core.node.set_extra_tools(ExtraTools::default()).unwrap();
    r.core.on_job(planned);
    let sent = text(&mut r).await;
    assert!(!result_of(&sent, "s1").contains("status=ok]"), "{sent}");
}

/// Undoing a task again tells nothing new; a step it never had is refused,
/// in the app and in the extension.
#[tokio::test]
async fn an_undo_that_changes_nothing_is_said_and_a_wrong_step_is_refused() {
    let mut r = Rig::ready();
    let (task, approval) = r.waiting_write().await;
    r.allow(&approval);
    results(&mut r).await;
    let undo = |r: &mut Rig, step| {
        let (reply, got) = oneshot::channel();
        r.core.on_api(Api::Undo {
            task: task.clone(),
            step,
            reply,
        });
        got
    };
    let mut first = undo(&mut r, None);
    let job = r.next_job().await;
    r.sent();
    r.core.on_job(job);
    assert_eq!(first.try_recv().unwrap().unwrap().restored, 1);
    assert_eq!(r.sent_of("cards").len(), 1);
    let mut again = undo(&mut r, None);
    let job = r.next_job().await;
    r.core.on_job(job);
    assert!(again.try_recv().unwrap().is_ok());
    assert!(r.sent_of("cards").is_empty());

    let mut wrong = undo(&mut r, Some(99));
    let job = r.next_job().await;
    r.core.on_job(job);
    let got = wrong.try_recv().unwrap();
    assert!(matches!(got, Err(EngineError::Refused(_))), "{got:?}");
    let id = r.frame(json!({"type": "undo", "task": task, "step": 99}));
    let e = r.message("error").await;
    assert_eq!((&e["re"], &e["code"]), (&json!(id), &json!("bad_message")));
}

/// Stopping a call that is not running is refused with a reason.
#[tokio::test]
async fn stopping_a_call_that_is_not_there_is_refused() {
    let mut r = Rig::ready();
    let got = answer(&mut r, |reply| Api::StopCall {
        task: "t-none".into(),
        call_id: "c1".into(),
        reply,
    });
    assert!(matches!(got, Err(EngineError::UnknownTask(_))), "{got:?}");
}

/// A tool of a connected server answers when the engine has no web tools to
/// send it with: nothing is sent and the AI is told.
#[tokio::test]
async fn a_server_tool_without_its_server_says_that_nothing_was_done() {
    let mut r = Rig::ready();
    r.core
        .node
        .set_external_tools(vec![ExternalTool {
            name: "mcp.gone.t".into(),
            server: "gone".into(),
            tool: "t".into(),
            signature: "()".into(),
            description: "A tool.".into(),
            allow: true,
            server_allow: true,
            read_only: false,
            destructive: false,
        }])
        .unwrap();
    bypass(&mut r);
    r.calls(1, 1, json!([call("m1", "mcp.gone.t", json!({}))]));
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "m1").contains("status=error]"), "{sent}");
}

#[test]
fn a_dangerous_command_runs_unasked_only_in_bypass() {
    use galamay_node::{Kind, Verdict};
    use galamay_protocol::wire::{Bytes32, CommandPreview};
    let mut p = super::plan(&[("run", None, Some("x"))]);
    p.kind = Some(Kind::Run);
    p.verdict = Verdict::NeedsApproval;
    p.auto_allow = true;
    let dangerous: CommandPreview = serde_json::from_value(json!({
        "program": "x", "args": [], "line": "x", "background": false,
        "wait_secs": 1, "at_limit": "stop", "class": "dangerous"
    }))
    .unwrap();
    p.command = Some(dangerous);
    let pv = CallPreview {
        call_id: "c".into(),
        tool: "proc.run".into(),
        summary: String::new(),
        risk: Risk::Delete,
        reversible: false,
        reason: String::new(),
        effects: Vec::new(),
        preview: Bytes32::new([0; 32]),
        contents: None,
        content: None,
        command: None,
        external: None,
        extra: None,
    };
    for mode in [
        ApprovalMode::Manual,
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
    ] {
        assert!(!mode_allows(mode, &pv, &p), "{mode:?}");
    }
    assert!(mode_allows(ApprovalMode::Bypass, &pv, &p));
    // A command that always asks, or one the AI's reading of outside text
    // led to, is not let through by a rule.
    let rules = crate::rules::CommandRules::empty();
    p.always_asks = true;
    assert!(auto_rule(ApprovalMode::Auto, &p, &rules).is_none());
}

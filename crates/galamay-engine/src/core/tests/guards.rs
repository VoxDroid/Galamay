//! What the core does when the task, the tab or the batch a late message is
//! about has gone, or is no longer in the state the message expects: nothing
//! is sent, nothing changes and nothing runs.

use std::sync::atomic::Ordering;

use galamay_protocol::access::AccessLevel;
use serde_json::{Value, json};

use super::super::*;
use super::edges::{answer, bypass, text};
use super::handlers::outcome;
use super::rig::{Rig, block};

const GONE: &str = "t-gone";

/// Forgets what was sent and emitted so far.
fn settle(r: &mut Rig) {
    r.sent();
    r.emitted();
}

/// Nothing was sent to the extension and nothing told to the app since the
/// last look.
fn assert_quiet(r: &mut Rig) {
    assert_eq!(r.sent(), Vec::<Value>::new());
    let events = r.emitted();
    assert!(events.is_empty(), "{events:?}");
}

/// A call that lists the folder, as a reply holds it.
fn a_call(r: &Rig, id: &str) -> Call {
    let ParseOutcome::Calls(mut batch) = parse_reply(&block(json!([r.list(id)])), true) else {
        panic!("not a call");
    };
    batch.calls.remove(0)
}

/// A task of tab 1 with no step in progress.
fn idle_task(r: &mut Rig) -> String {
    let task = r.core.new_task(1).unwrap();
    settle(r);
    task
}

/// Puts a task of tab 1 into `phase` without any batch.
fn in_phase(r: &mut Rig, phase: Phase) -> String {
    let task = idle_task(r);
    r.core.tasks.get_mut(&task).unwrap().phase = phase;
    task
}

#[tokio::test]
async fn what_comes_late_for_a_task_that_is_gone_does_nothing() {
    let mut r = Rig::ready();
    settle(&mut r);
    let reason = Some("why".to_owned());
    r.core.set_state(GONE, TaskState::Paused, reason.clone());
    r.core.send_approval(GONE);
    r.core.send_delivered(GONE);
    r.core.send_failed(GONE, "no answer");
    r.core.drop_send(GONE);
    r.core.pause(GONE, "why".into());
    r.core.mark_not_run(GONE, CardStatus::Failed, "Not run.");
    r.core.end_task(GONE, TaskState::Stopped, reason);
    r.core.start_queued(GONE);
    r.core.count_format_error(GONE);
    r.core.queue_calls(GONE, 1, 1, Vec::new());
    r.core.start_step(GONE, Vec::new());
    r.core.fail_batch(GONE, "why");
    r.core.cancel_for_user(GONE);
    r.core.start_run(GONE);
    r.core.after_decisions(GONE, &["c".into()]);
    r.core.on_call_started(GONE, 1, 0);
    r.core.on_proc_ends(GONE, "c", Some(1));
    r.core.on_process_ended(GONE, "c");
    r.core
        .on_call_finished(GONE, 1, 0, outcome("c", "fs.list", Status::Ok, None));
    r.core.on_batch_done(GONE, 1);
    r.core.on_call_progress(GONE, 1, 0, Some(5), None);
    r.core.send_cards(GONE, &["c".into()]);
    assert_quiet(&mut r);
    assert!(r.core.tasks.is_empty());
    assert!(r.core.ended.is_empty());
}

#[tokio::test]
async fn a_delivery_answer_for_a_task_that_is_gone_is_dropped() {
    let mut r = Rig::ready();
    settle(&mut r);
    r.core.send_ids.insert("e900".into(), GONE.into());
    let id = MessageId::new("e900".to_owned()).unwrap();
    r.core.on_delivery(&id, true, None);
    r.core.on_delivery(&id, false, Some("no".into()));
    assert_quiet(&mut r);
    assert!(r.core.tasks.is_empty());
}

#[tokio::test]
async fn what_is_known_of_a_tab_that_is_gone_is_nothing() {
    let mut r = Rig::ready();
    settle(&mut r);
    assert_eq!(r.core.label_of(9), ChatLabel::default());
    assert_eq!(r.core.busy_task(9), None);
    r.core
        .set_chat_label(9, Some("s".into()), None, Some("t".into()));
    r.core.carry_label(9);
    r.core.send_processes("", false);
    r.core.send_instructions_to_chat("");
    r.core.release_chat("");
    assert_eq!(
        r.core.instructions_for_tab(9),
        r.core.instructions_for_tab(1)
    );
    assert_quiet(&mut r);
    assert!(!r.core.tabs.contains_key(&9));
}

#[tokio::test]
async fn a_tab_whose_task_is_gone_starts_a_new_one() {
    let mut r = Rig::ready();
    settle(&mut r);
    r.core.tabs.get_mut(&1).unwrap().open_task = Some(GONE.into());
    assert_eq!(r.core.busy_task(1), None);
    r.core.carry_label(1);
    let re = r.id();
    let own = MessageId::new("e1".to_owned()).unwrap();
    r.core.on_user_message(&re, 1, "go on".into(), false);
    assert_quiet(&mut r);
    let task = r.core.task_for_reply(1, 1, &own).unwrap();
    assert_ne!(task, GONE);
    assert_eq!(r.open_task(1), task);
    assert_eq!(r.core.tasks[&task].goal, "go on");
}

#[tokio::test]
async fn a_task_that_cannot_get_an_id_is_not_started() {
    let mut r = Rig::ready();
    settle(&mut r);
    let fails = galamay_node::fault::arm(
        "random.fill",
        &r.core.shared.home,
        0,
        std::io::ErrorKind::Other,
    );
    assert_eq!(r.core.new_task(1), None);
    assert_eq!(fails.fired(), 1);
    drop(fails);
    let told = r.warnings();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("A task could not be started: "));
    assert!(r.core.tasks.is_empty());
    assert_eq!(r.core.tabs[&1].open_task, None);
}

#[tokio::test]
async fn a_task_in_no_tab_that_is_known_has_no_goal() {
    let mut r = Rig::ready();
    settle(&mut r);
    let task = r.core.new_task(9).unwrap();
    assert_eq!(r.core.tasks[&task].goal, "");
    assert!(!r.core.tabs.contains_key(&9));
}

#[tokio::test]
async fn an_ended_or_paused_task_is_not_busy_and_runs_nothing_queued() {
    let mut r = Rig::ready();
    let task = in_phase(&mut r, Phase::Planning);
    assert_eq!(r.core.busy_task(1), Some(task.clone()));
    for state in [TaskState::Done, TaskState::Paused] {
        r.core.tasks.get_mut(&task).unwrap().state = state;
        assert_eq!(r.core.busy_task(1), None);
    }
    let queued = vec![a_call(&r, "q1")];
    r.core.tasks.get_mut(&task).unwrap().queued = Some(queued.clone());
    r.core.start_queued(&task);
    assert_eq!(r.core.tasks[&task].queued, Some(queued.clone()));
    let t = r.core.tasks.get_mut(&task).unwrap();
    t.state = TaskState::Running;
    r.core.start_queued(&task);
    assert_eq!(r.core.tasks[&task].queued, Some(queued));
    assert_eq!(r.core.tasks[&task].steps, 0);
    assert_quiet(&mut r);
}

#[tokio::test]
async fn a_step_of_a_task_that_waited_for_approval_is_running() {
    let mut r = Rig::ready();
    r.grant();
    let task = idle_task(&mut r);
    r.core.tasks.get_mut(&task).unwrap().state = TaskState::WaitingApproval;
    let list = a_call(&r, "l1");
    r.core.start_step(&task, vec![list]);
    assert_eq!(r.core.tasks[&task].state, TaskState::Running);
    let states = r.sent_of("task_state");
    assert_eq!(states.last().unwrap()["state"], "running");
}

#[tokio::test]
async fn a_task_without_a_batch_has_nothing_to_approve_run_or_finish() {
    let mut r = Rig::ready();
    let task = in_phase(&mut r, Phase::Approving);
    r.core.send_approval(&task);
    r.core.mark_not_run(&task, CardStatus::Failed, "Not run.");
    r.core.fail_batch(&task, "why");
    r.core.on_call_started(&task, 1, 0);
    r.core.on_call_progress(&task, 1, 0, Some(5), None);
    r.core
        .on_call_finished(&task, 1, 0, outcome("c", "fs.list", Status::Ok, None));
    r.core.on_batch_done(&task, 1);
    r.core.start_run(&task);
    assert_eq!(r.core.would_run(ApprovalMode::Bypass), 0);
    r.core.take_back_by_mode();
    r.core.allow_waiting_by_mode();
    r.core.enforce_access();
    assert_eq!(r.core.tasks[&task].phase, Phase::Approving);
    assert_eq!(r.core.tasks[&task].state, TaskState::Running);
    assert!(r.core.tasks[&task].batch.is_none());
    assert_quiet(&mut r);
}

#[tokio::test]
async fn a_task_with_nothing_to_send_is_not_told_that_sending_failed() {
    let mut r = Rig::ready();
    let task = idle_task(&mut r);
    r.core.send_failed(&task, "no answer");
    assert_eq!(r.core.tasks[&task].state, TaskState::Running);
    assert_quiet(&mut r);
}

#[tokio::test]
async fn a_late_reply_to_results_that_are_gone_does_not_type_them_again() {
    let mut r = Rig::ready();
    let task = in_phase(&mut r, Phase::Delivering);
    r.core.tasks.get_mut(&task).unwrap().spoke_since_send = true;
    r.reply(1, 2, "Hello.");
    assert!(r.sent_of("send_text").is_empty());
    assert_eq!(r.core.tasks[&task].phase, Phase::Delivering);
}

#[tokio::test]
async fn a_batch_that_lost_a_result_sends_nothing() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    let list = r.list("l1");
    r.calls(1, 1, json!([list]));
    let planned = r.next_job().await;
    r.core.on_job(planned);
    let task = r.open_task(1);
    let no = r.core.tasks[&task].batch.as_ref().unwrap().no;
    settle(&mut r);
    // The batch ends with no result for its call.
    r.core.on_batch_done(&task, no + 1);
    assert!(r.core.tasks[&task].batch.is_some());
    r.core.on_batch_done(&task, no);
    assert!(r.core.tasks[&task].batch.is_none());
    assert_eq!(r.core.tasks[&task].phase, Phase::Idle);
    assert!(r.sent_of("send_text").is_empty());
}

/// The cards of a task are bounded, so a long task may have dropped the card
/// a late report is about.
#[tokio::test]
async fn reports_about_a_card_that_was_dropped_send_no_card() {
    let mut r = Rig::ready();
    let (task, approval) = r.waiting_write().await;
    r.core.tasks.get_mut(&task).unwrap().cards.clear();
    settle(&mut r);
    let no = r.core.tasks[&task].batch.as_ref().unwrap().no;
    r.core.on_call_progress(&task, no, 0, Some(5), None);
    r.core.on_call_started(&task, no, 0);
    r.core.on_process_ended(&task, "c");
    assert!(r.sent_of("cards").is_empty());
    r.allow(&approval);
    let sent = text(&mut r).await;
    assert!(sent.contains("status=ok]"), "{sent}");
    assert!(r.root.path().join("a.txt").exists());
    assert!(r.core.tasks[&task].cards.is_empty());
}

/// The change of the mode or of the chat's level reaches a waiting call
/// whose card was dropped all the same.
#[tokio::test]
async fn a_waiting_call_without_a_card_is_still_decided_by_mode_and_level() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.core.tasks.get_mut(&task).unwrap().cards.clear();
    r.core.cancel_for_user(&task);
    assert!(r.core.tasks[&task].batch.is_none());

    let write = r.write("w2", "b.txt");
    r.calls(1, 2, json!([write]));
    r.message("approval").await;
    r.core.tasks.get_mut(&task).unwrap().cards.clear();
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::ReadOnly)
        .unwrap();
    r.core.on_api(Api::AccessChanged {
        chat: Some("chat1".into()),
    });
    let sent = text(&mut r).await;
    assert!(sent.contains("status=blocked]"), "{sent}");
    assert!(!r.root.path().join("b.txt").exists());
}

#[tokio::test]
async fn a_late_cancel_of_a_call_already_planned_keeps_the_card_as_blocked() {
    let mut r = Rig::ready();
    r.grant();
    let write = r.write("w1", "a.txt");
    r.calls(1, 1, json!([write]));
    let task = r.open_task(1);
    // The cards go before the plan arrives.
    r.core.tasks.get_mut(&task).unwrap().cards.clear();
    let approval = r.message("approval").await;
    assert_eq!(approval["calls"].as_array().unwrap().len(), 1);
    r.core.tasks.get_mut(&task).unwrap().cards.clear();
    r.core.fail_batch(&task, "the node is gone");
    let sent = text(&mut r).await;
    assert!(sent.contains("Nothing was run: the node is gone"), "{sent}");
    assert!(!r.root.path().join("a.txt").exists());
}

#[tokio::test]
async fn a_record_of_an_earlier_run_that_was_left_open_is_told_after_welcome() {
    let mut r = Rig::ready();
    r.core
        .shared
        .task_store()
        .record("t-old", 1, "goal", TaskState::Running, None, None);
    let approving = in_phase(&mut r, Phase::Approving);
    r.core.sync_session();
    let sent = r.sent();
    let old = sent
        .iter()
        .find(|m| m["type"] == "task_state" && m["task"] == "t-old")
        .unwrap();
    assert_eq!(old["state"], "running");
    // A task with nothing left to decide is asked no approval.
    assert!(sent.iter().all(|m| m["type"] != "approval"));
    assert!(r.core.tasks.contains_key(&approving));
}

#[tokio::test]
async fn tabs_that_are_closed_or_without_a_chat_are_not_listed_or_written_to() {
    let mut r = Rig::ready();
    r.chat_ready(2, "chat2");
    r.chat_ready(3, "chat3");
    r.core.tabs.get_mut(&2).unwrap().closed = true;
    r.core.tabs.get_mut(&3).unwrap().chat = String::new();
    settle(&mut r);
    r.core.send_instructions_to_chat("chat2");
    r.core.send_processes("chat2", false);
    assert_quiet(&mut r);
    let chats = answer(&mut r, |reply| Api::OpenChats { reply });
    assert_eq!(chats.len(), 1, "{chats:?}");
    assert_eq!(chats[0].chat, "chat1");
}

#[tokio::test]
async fn an_ended_task_that_was_never_described_gets_its_last_activity_once() {
    let mut r = Rig::ready();
    let task = idle_task(&mut r);
    r.core.end_task(&task, TaskState::Stopped, None);
    r.core.tasks.get_mut(&task).unwrap().activity = None;
    r.core.report_activities();
    let said = r.core.tasks[&task].activity.clone().unwrap();
    assert_eq!(said.kind, ActivityKind::Ended);
    assert_eq!(said.text, "The task ended.");
    settle(&mut r);
    r.core.report_activities();
    assert_quiet(&mut r);
}

#[tokio::test]
async fn a_paused_task_with_no_reason_is_said_to_be_paused() {
    let mut r = Rig::ready();
    let task = idle_task(&mut r);
    r.core.tasks.get_mut(&task).unwrap().state = TaskState::Paused;
    let said = r.core.activity_of(&r.core.tasks[&task]);
    assert_eq!(said.kind, ActivityKind::Paused);
    assert!(said.text.starts_with("Paused."), "{}", said.text);
}

#[tokio::test]
async fn a_model_change_of_an_ended_or_paused_task_is_not_told() {
    let mut r = Rig::ready();
    let task = idle_task(&mut r);
    for state in [TaskState::Done, TaskState::Paused] {
        r.core.tasks.get_mut(&task).unwrap().state = state;
        r.core.model_changed(1, "one", "two");
    }
    assert_quiet(&mut r);
}

#[tokio::test]
async fn answers_to_nothing_asked_are_dropped() {
    let mut r = Rig::ready();
    settle(&mut r);
    r.core.on_probe_result(
        "e900",
        1,
        "chatgpt".into(),
        (true, Vec::new(), false, 0),
        Vec::new(),
    );
    let neither = ExtensionMessage::AssistantDone {
        tab: 1,
        chat: "chat1".into(),
        turn: std::num::NonZeroU64::MIN,
        text: None,
        oversize: None,
        complete: true,
    };
    for message in [neither, ExtensionMessage::Ping {}] {
        let id = r.id();
        r.core.on_frame(Envelope::new(id, message));
    }
    assert_quiet(&mut r);
    assert!(r.core.tasks.is_empty());
}

#[tokio::test]
async fn a_probe_answered_for_another_tab_still_waits_for_its_own() {
    let mut r = Rig::ready();
    let (reply, mut got) = tokio::sync::oneshot::channel();
    r.core.on_api(Api::ProbeChat {
        tab: 1,
        trace: false,
        reply,
    });
    let asked = r.sent_of("probe")[0]["id"].as_str().unwrap().to_owned();
    let found = (true, Vec::new(), false, 0);
    r.core
        .on_probe_result(&asked, 2, "chatgpt".into(), found.clone(), Vec::new());
    assert!(got.try_recv().is_err());
    r.core
        .on_probe_result(&asked, 1, "chatgpt".into(), found, Vec::new());
    assert_eq!(got.try_recv().unwrap().unwrap().report.tab, 1);
}

#[tokio::test]
async fn a_call_the_user_refused_or_that_was_not_shown_is_not_decided_by_mode() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    let batch = r.core.tasks.get_mut(&task).unwrap().batch.as_mut().unwrap();
    let c = &mut batch.calls[0];
    let rules = r.core.rules.clone();
    assert!(mode_decides(ApprovalMode::Bypass, c, &rules).is_some());
    c.refused = Some("no".into());
    assert!(mode_decides(ApprovalMode::Bypass, c, &rules).is_none());
    c.refused = None;
    c.preview = None;
    assert!(mode_decides(ApprovalMode::Bypass, c, &rules).is_none());
    // What was decided by a mode and cannot be judged again is offered again.
    c.by_mode = Some(ApprovalMode::Bypass);
    c.decision = Some((true, Remember::Once));
    c.plan = None;
    r.core.take_back_by_mode();
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert!(batch.calls[0].decision.is_none());
    assert!(batch.calls[0].by_mode.is_none());
    assert!(!r.root.path().join("a.txt").exists());
}

#[tokio::test]
async fn a_step_left_out_by_the_stop_of_a_waiting_batch_marks_the_batch() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    let stop = r.core.tasks[&task].batch.as_ref().unwrap().stop.clone();
    r.core.end_task(&task, TaskState::Stopped, None);
    assert!(stop.load(Ordering::SeqCst));
    assert!(r.core.tasks[&task].batch.is_none());
    assert_eq!(r.core.tabs[&1].open_task, None);
}

#[tokio::test]
async fn the_allow_list_lets_only_a_command_that_may_go_by_it() {
    let mut r = super::edges::with_rules();
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let ping = super::edges::call(
        "c1",
        "proc.run",
        json!({"program": "ping", "args": [count, "1", "127.0.0.1"],
            "cwd": super::rig::fwd(r.root.path())}),
    );
    r.calls(1, 1, json!([ping]));
    let approval = r.message("approval").await;
    let task = approval["task"].as_str().unwrap().to_owned();
    let call = super::edges::decided(&r, &task, "c1");
    answer(&mut r, |reply| Api::AllowAlways {
        task: task.clone(),
        call,
        any_args: false,
        reply,
    })
    .unwrap();
    let rules = r.core.rules.clone();
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    let plan = batch.calls[0].plan.clone().unwrap();
    let decides = |p: &Planned| auto_rule(ApprovalMode::Auto, p, &rules).is_some();
    assert!(decides(&plan), "{plan:?}");
    assert!(auto_rule(ApprovalMode::Manual, &plan, &rules).is_none());
    // A plan that needs no approval has nothing for a rule to decide.
    let mut other = plan.clone();
    other.verdict = Verdict::Allowed;
    assert!(!decides(&other));
    // Tainted work does not go by itself where the plan says so.
    let mut other = plan.clone();
    other.tainted = true;
    other.auto_run = Some("why".into());
    assert!(!decides(&other));
}

/// A change the plan blocks holds back the changes after it, not the reads.
#[tokio::test]
async fn a_blocked_change_is_the_one_the_later_changes_are_skipped_after() {
    let mut r = Rig::ready();
    r.grant();
    let outside = tempfile::tempdir().unwrap();
    let path = format!("{}/x.txt", super::rig::fwd(outside.path()));
    let blocked = json!({"id": "w0", "tool": "fs.write",
        "args": {"path": path, "content": "x"}});
    let write = r.write("w1", "a.txt");
    let list = r.list("l1");
    r.calls(1, 1, json!([blocked, write, list]));
    let sent = text(&mut r).await;
    let got = super::edges::result_of(&sent, "w0");
    assert!(got.contains("status=blocked]"), "{sent}");
    let got = super::edges::result_of(&sent, "w1");
    assert!(got.contains("status=skipped]"), "{sent}");
    let got = super::edges::result_of(&sent, "l1");
    assert!(got.contains("status=ok]"), "{sent}");
    assert!(!outside.path().join("x.txt").exists());
    assert!(!r.root.path().join("a.txt").exists());
}

/// A batch decided partly by the mode keeps and takes back its decisions
/// whether or not the cards are still held.
#[tokio::test]
async fn decisions_by_mode_are_kept_and_taken_back_without_cards() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    let by_mode = |r: &mut Rig| {
        let t = r.core.tasks.get_mut(&task).unwrap();
        t.cards.clear();
        let c = &mut t.batch.as_mut().unwrap().calls[0];
        c.by_mode = Some(ApprovalMode::Bypass);
        c.decision = Some((true, Remember::Once));
    };
    // Bypass still allows it.
    by_mode(&mut r);
    r.core.mode = ApprovalMode::Bypass;
    r.core.take_back_by_mode();
    let call = &r.core.tasks[&task].batch.as_ref().unwrap().calls[0];
    assert_eq!(call.by_mode, Some(ApprovalMode::Bypass));
    assert!(call.decision.is_some());
    // Manual does not: it is offered again.
    by_mode(&mut r);
    r.core.mode = ApprovalMode::Manual;
    settle(&mut r);
    r.core.take_back_by_mode();
    let call = &r.core.tasks[&task].batch.as_ref().unwrap().calls[0];
    assert!(call.by_mode.is_none() && call.decision.is_none());
    assert_eq!(r.sent_of("approval").len(), 1);
    // Raised again, it runs, card or no card.
    bypass(&mut r);
    let sent = text(&mut r).await;
    assert!(sent.contains("status=ok]"), "{sent}");
}

#[test]
fn a_restart_that_was_refused_leaves_a_plan_that_is_not_blocked_as_it_is() {
    let plan = super::plan(&[]);
    let mut plans = [plan.clone(), plan.clone()];
    plans[1].verdict = Verdict::Blocked;
    let why = Restart::Refused("no such process".into());
    let again = Restart::Refused("no such process".into());
    apply_restarts(&mut plans, &[why, again]);
    assert_eq!(plans[0].reason, plan.reason);
    assert_eq!(plans[1].reason, "no such process");
}

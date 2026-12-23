//! What the core does with reports, frames and failures that arrive late,
//! twice, or for something that is gone.

use std::sync::atomic::Ordering;

use galamay_node::{Outcome, Status};
use serde_json::{Value, json};

use super::super::*;
use super::rig::{Rig, block};

/// Leaves the node unusable, as a crash inside one of its operations would:
/// every operation after this answers with an error.
pub(super) fn break_node(r: &Rig) {
    r.faults.poison.store(true, Ordering::SeqCst);
    let node = r.core.node.clone();
    let _ = std::thread::spawn(move || {
        node.plan(
            "t-break",
            &[Request::new("b", "fs.list", json!({"path": "~"}))],
        )
    })
    .join();
    r.faults.poison.store(false, Ordering::SeqCst);
}

pub(super) fn outcome(id: &str, tool: &str, status: Status, step: Option<u32>) -> Outcome {
    Outcome {
        call_id: id.into(),
        tool: tool.into(),
        status,
        body: "done".into(),
        step,
        skipped_after: None,
    }
}

fn status_of(cards: &[Value], call: &str) -> Vec<String> {
    cards
        .iter()
        .flat_map(|m| m["cards"].as_array().unwrap().clone())
        .filter(|c| c["call_id"] == call)
        .map(|c| c["status"].as_str().unwrap().to_owned())
        .collect()
}

/// A report about a task, a batch or a call that is not there changes
/// nothing: no frame goes to the extension and no task comes into being.
#[tokio::test]
async fn reports_about_what_is_gone_do_nothing() {
    let mut r = Rig::ready();
    let gone = "t0000000000000000";
    r.core.on_planned(gone, 1, Ok(Vec::new()), None);
    r.core
        .on_planned(gone, 1, Err("x".into()), Some(Default::default()));
    r.core.on_job(JobMsg::CallStarted {
        task: gone.into(),
        batch: 1,
        index: 0,
    });
    r.core
        .on_call_finished(gone, 1, 0, outcome("a", "fs.list", Status::Ok, None));
    r.core.on_job(JobMsg::BatchDone {
        task: gone.into(),
        batch: 1,
    });
    r.core.on_job(JobMsg::ProcessEnded {
        task: gone.into(),
        card_id: "c".into(),
    });
    r.core.on_job(JobMsg::ProcEnds {
        task: gone.into(),
        card_id: "c".into(),
        ends_at: Some(1),
    });
    r.core.on_job(JobMsg::CallProgress {
        task: gone.into(),
        batch: 1,
        index: 0,
        limit_secs: Some(1),
        progress: None,
    });
    r.core.set_state(gone, TaskState::Running, None);
    r.core.send_approval(gone);
    r.core.queue_send(gone, "text".into());
    r.core.flush_send(gone);
    r.core.send_delivered(gone);
    r.core.send_failed(gone, "why");
    r.core.mark_not_run(gone, CardStatus::Failed, "why");
    r.core.end_task(gone, TaskState::Stopped, None);
    r.core.pause(gone, "why".into());
    r.core.start_queued(gone);
    r.core.start_step(gone, Vec::new());
    r.core.start_run(gone);
    r.core.fail_batch(gone, "why");
    assert_eq!(r.sent(), Vec::<Value>::new());
    assert!(r.core.tasks.is_empty());
    assert!(r.core.ended.is_empty());
}

/// Reports of an older batch, or of a call beyond the batch, leave the cards
/// of the batch that runs as they are.
#[tokio::test]
async fn a_report_of_another_batch_leaves_the_cards_alone() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.sent();
    let card = r.core.tasks[&task].batch.as_ref().unwrap().calls[0]
        .card_id
        .clone();
    for (batch, index) in [(99, 0), (1, 7)] {
        r.core.on_call_started(&task, batch, index);
        r.core.on_call_finished(
            &task,
            batch,
            index,
            outcome("w1", "fs.write", Status::Ok, None),
        );
        r.core.on_call_progress(&task, batch, index, Some(5), None);
    }
    r.core.on_batch_done(&task, 99);
    // A time limit is for a running command only.
    r.core.on_proc_ends(&task, &card, Some(5));
    r.core.on_process_ended(&task, &card);
    r.core.on_planned(&task, 99, Ok(Vec::new()), None);
    assert_eq!(r.sent(), Vec::<Value>::new());
    let t = &r.core.tasks[&task];
    assert_eq!(t.state, TaskState::WaitingApproval);
    assert_eq!(t.cards[0].status, CardStatus::NeedsApproval);
    assert!(t.batch.is_some());
}

/// The same state with a new reason is told again, and the approval that is
/// open stays open.
#[tokio::test]
async fn a_new_reason_in_the_same_state_keeps_the_approval_open() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.sent();
    r.emitted();
    r.core
        .set_state(&task, TaskState::WaitingApproval, Some("still".into()));
    let states = r.sent_of("task_state");
    assert_eq!(states[0]["reason"], "still");
    assert!(
        !r.emitted()
            .iter()
            .any(|e| matches!(e, EngineEvent::ApprovalClosed { .. }))
    );
    // Told twice with the same words, nothing goes out.
    r.core
        .set_state(&task, TaskState::WaitingApproval, Some("still".into()));
    assert_eq!(r.sent(), Vec::<Value>::new());
}

/// A plan that does not match the calls runs nothing, and the AI is told.
#[tokio::test]
async fn a_plan_that_does_not_match_the_calls_runs_nothing() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.write("w1", "a.txt");
    r.calls(1, 1, json!([call]));
    let JobMsg::Planned { task, batch, .. } = r.next_job().await else {
        panic!("not a plan");
    };
    r.sent();
    r.core.on_planned(&task, batch, Ok(Vec::new()), None);
    let sent = r.sent();
    let text = sent.iter().find(|v| v["type"] == "send_text").unwrap()["text"].clone();
    assert!(
        text.as_str()
            .unwrap()
            .contains("Nothing was run: the plan did not match the calls"),
        "{text}"
    );
    assert_eq!(status_of(&sent_cards(&sent), "w1"), ["failed"]);
    assert!(!r.root.path().join("a.txt").exists());
    assert!(r.core.tasks[&task].batch.is_none());
}

fn sent_cards(sent: &[Value]) -> Vec<Value> {
    sent.iter()
        .filter(|v| v["type"] == "cards")
        .cloned()
        .collect()
}

/// A node that cannot plan runs nothing, and the AI is told why.
#[tokio::test]
async fn a_node_that_cannot_plan_runs_nothing() {
    let mut r = Rig::ready();
    r.grant();
    break_node(&r);
    let call = r.write("w1", "a.txt");
    r.calls(1, 1, json!([call]));
    let st = r.message("send_text").await;
    let text = st["text"].as_str().unwrap();
    assert!(text.contains("Nothing was run: "), "{text}");
    assert!(text.contains("stopped unexpectedly"), "{text}");
    assert!(!r.root.path().join("a.txt").exists());
    assert!(r.core.approving_tasks().is_empty());
}

/// A plan that comes after the user stopped the task asks nothing and runs
/// nothing.
#[tokio::test]
async fn a_plan_that_comes_after_stop_asks_nothing() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.write("w1", "a.txt");
    r.calls(1, 1, json!([call]));
    let planned = r.next_job().await;
    let task = r.open_task(1);
    r.core.stop_task(&task).unwrap();
    r.sent();
    r.core.on_job(planned);
    r.core
        .on_planned(&task, 1, Ok(Vec::new()), Some(Default::default()));
    assert_eq!(r.sent(), Vec::<Value>::new());
    assert_eq!(r.core.tasks[&task].state, TaskState::Stopped);
    // Stopping it again is fine and says nothing new.
    r.core.stop_task(&task).unwrap();
    assert_eq!(r.sent(), Vec::<Value>::new());
}

/// Without a place to write down what was handled, a reply is not acted on:
/// its calls could run a second time after a restart.
#[tokio::test]
async fn a_reply_that_cannot_be_recorded_is_not_acted_on() {
    let mut r = Rig::with(|dir| {
        std::fs::create_dir(dir.join(crate::callstore::CALLS_FILE)).unwrap();
    });
    r.connect();
    r.chat_ready(1, "chat1");
    r.grant();
    r.sent();
    r.emitted();
    let call = r.write("w1", "a.txt");
    let too_large = "x".repeat(usize::try_from(MAX_REPLY_CHARS).unwrap() + 1);
    let replies = [
        block(json!([call])),
        "All done.".to_owned(),
        "```galamay\nnot json\n```".to_owned(),
        too_large,
    ];
    for (n, text) in replies.iter().enumerate() {
        let id = r.reply(1, n as u64 + 1, text);
        let sent = r.sent();
        assert_eq!(sent.len(), 1, "reply {n}: {sent:#?}");
        assert_eq!(sent[0]["code"], "internal");
        assert_eq!(sent[0]["re"], id.as_str());
        let events = r.emitted();
        assert!(events.iter().any(|e| matches!(
            e,
            EngineEvent::ReplyIgnored { reason, .. } if reason.contains("could not record")
        )));
        assert!(
            events.iter().any(|e| matches!(
                e,
                EngineEvent::Warning { message } if message.contains("was not acted on")
            )),
            "{events:?}"
        );
    }
    assert!(r.core.tasks.is_empty());
}

/// A reply too large to read, while a step is in progress or the task is
/// paused, is left alone: it neither ends nor moves the task.
#[tokio::test]
async fn a_reply_too_large_at_a_bad_time_is_left_alone() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.sent();
    let big = "x".repeat(usize::try_from(MAX_REPLY_CHARS).unwrap() + 1);
    let id = r.reply(1, 2, &big);
    let sent = r.sent();
    assert_eq!(sent.len(), 1, "{sent:#?}");
    assert_eq!(sent[0]["code"], "busy");
    assert_eq!(sent[0]["re"], id.as_str());
    assert_eq!(r.core.tasks[&task].state, TaskState::WaitingApproval);
    assert_eq!(r.core.tasks[&task].format_errors, 0);

    r.core.pause(&task, "A pause.".into());
    r.sent();
    r.emitted();
    r.reply(1, 3, &(big + "y"));
    r.reply(1, 4, "```galamay\nnot json\n```");
    assert_eq!(r.sent_of("send_text"), Vec::<Value>::new());
    assert_eq!(r.core.tasks[&task].format_errors, 0);
    let ignored = r
        .emitted()
        .iter()
        .filter(|e| matches!(e, EngineEvent::ReplyIgnored { .. }))
        .count();
    assert_eq!(ignored, 2);
}

/// A block Galamay cannot read, written while calls still run, runs nothing
/// and does not count against the task; the AI is told with the results.
#[tokio::test]
async fn an_unreadable_block_during_a_step_is_told_with_the_results() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    let task = r.open_task(1);
    r.reply(1, 2, "```galamay\nnot json\n```");
    let st = r.message("send_text").await;
    let text = st["text"].as_str().unwrap();
    assert!(text.contains("Your reply of turn 2"), "{text}");
    assert!(text.contains("none of it ran"), "{text}");
    assert_eq!(r.core.tasks[&task].format_errors, 0);
}

/// Results typed while the AI had already answered them count as arrived;
/// after the user spoke, they are typed again once the chat is free.
#[tokio::test]
async fn a_reply_while_results_wait_settles_their_delivery() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    let first = r.message("send_text").await;
    let task = r.open_task(1);
    // No answer of the page yet, and the AI answers the results.
    let call = r.list("l2");
    r.calls(1, 2, json!([call]));
    assert_eq!(r.core.tasks[&task].steps, 2);
    let second = r.message("send_text").await;
    assert_ne!(first["id"], second["id"]);

    // The user writes while these results wait; the chat was busy.
    r.frame(json!({"type": "user_message", "tab": 1, "text": "Wait."}));
    r.frame(json!({"type": "delivery", "re": second["id"], "ok": false, "error": "chat_busy"}));
    r.sent();
    r.reply(1, 3, "Yes?");
    let again = r.sent_of("send_text");
    assert_eq!(again.len(), 1, "{again:#?}");
    assert_eq!(again[0]["text"], second["text"]);
}

/// Only the answer to the latest attempt counts as a failure, and an answer
/// nobody waits for is dropped.
#[tokio::test]
async fn an_old_or_unknown_delivery_answer_changes_nothing() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    let first = r.message("send_text").await;
    let task = r.open_task(1);
    r.sent();
    r.frame(json!({"type": "delivery", "re": "e999999", "ok": false, "error": "x"}));
    assert_eq!(r.sent(), Vec::<Value>::new());
    // No answer in time: the same results go out once more, at once.
    r.clock.advance(DELIVERY_TIMEOUT);
    r.core.housekeeping();
    let second = r.sent_of("send_text");
    assert_eq!(second.len(), 1, "{second:#?}");
    let attempts = r.core.tasks[&task].send.as_ref().unwrap().ids.len();
    r.frame(json!({"type": "delivery", "re": first["id"], "ok": false}));
    assert_eq!(r.sent(), Vec::<Value>::new());
    assert_eq!(
        r.core.tasks[&task].send.as_ref().unwrap().ids.len(),
        attempts
    );
    assert!(r.core.tasks[&task].send.as_ref().unwrap().sent_at.is_some());
    // The first attempt did arrive after all: the results are delivered.
    r.frame(json!({"type": "delivery", "re": first["id"], "ok": true}));
    assert!(r.core.tasks[&task].send.is_none());
}

/// A message too large for the link is not sent and not waited for; the user
/// is warned.
#[tokio::test]
async fn a_message_too_large_for_the_link_is_warned_about() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    let st = r.message("send_text").await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    let task = r.open_task(1);
    r.sent();
    r.emitted();
    r.core.queue_send(&task, "x".repeat(2 << 20));
    assert_eq!(r.sent_of("send_text"), Vec::<Value>::new());
    assert_eq!(r.warnings().len(), 1);
    assert!(r.core.tasks[&task].send.as_ref().unwrap().ids.is_empty());
}

/// An extension that does not read its messages is dropped, and nothing is
/// taken for sent.
#[tokio::test]
async fn a_session_that_does_not_read_is_dropped() {
    let mut r = Rig::new();
    r.connect_with(1, 1);
    r.chat_ready(1, "chat1");
    assert!(r.core.session.is_none());
    assert!(r.core.send(EngineMessage::Synced { tasks: 0 }).is_none());
    assert!(!r.core.push(Outbound::Text(String::new())));
    // Losing a session that is gone does nothing more.
    r.emitted();
    r.core.on_session_lost();
    assert!(r.emitted().is_empty());
}

/// Only the open session is heard, and a new one takes its place.
#[tokio::test]
async fn another_connection_is_not_heard() {
    let mut r = Rig::ready();
    let env = Envelope::new(
        r.id(),
        serde_json::from_value(json!({"type": "chat_closed", "tab": 1})).unwrap(),
    );
    r.core.handle(CoreMsg::Frame { conn: 9, env });
    r.core.handle(CoreMsg::ConnClosed { conn: 9 });
    assert!(!r.core.tabs[&1].closed);
    assert!(r.core.session.is_some());
    // The same connection says hello again: it is not turned out.
    r.connect_with(1, 64);
    assert!(r.core.session.is_some());
    r.connect_with(2, 64);
    assert_eq!(r.core.session.as_ref().unwrap().conn, 2);
    let (done, mut was_done) = oneshot::channel();
    r.core.handle(CoreMsg::Shutdown { done });
    assert!(was_done.try_recv().is_ok());
}

/// The core ends when nothing can reach it any more, and what was open is
/// recorded as stopped.
#[tokio::test]
async fn a_core_nobody_can_reach_ends_and_stops_the_open_tasks() {
    let mut r = Rig::ready();
    r.waiting_write().await;
    let shared = r.core.shared.clone();
    let core = r.core;
    drop(r.tx.take());
    tokio::time::timeout(Duration::from_secs(30), core.run())
        .await
        .unwrap();
    let all = shared.task_store().all();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].state, TaskState::Stopped);
}

/// A task that cannot be written down still runs, and the user is warned.
#[tokio::test]
async fn a_task_record_that_cannot_be_written_is_warned_about() {
    let mut r = Rig::ready();
    // The record is full, so the next line makes it be written anew, and
    // that cannot be done.
    for n in 0..crate::taskstore::MAX_KEPT_TASKS * 2 {
        let _ = r.core.shared.task_store().record(
            &format!("t-old{n}"),
            9,
            "g",
            TaskState::Done,
            None,
            None,
        );
    }
    let tmp = r.data.path().join(crate::taskstore::TASKS_FILE);
    std::fs::create_dir(tmp.with_extension("jsonl.tmp")).unwrap();
    r.emitted();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    assert!(!r.warnings().is_empty());
    assert!(
        r.message("send_text").await["text"]
            .as_str()
            .unwrap()
            .contains("[result id=l1")
    );
}

/// A paused task goes on only when it is paused, and the steps are counted
/// afresh.
#[tokio::test]
async fn only_a_paused_task_resumes() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    assert!(matches!(
        r.core.resume_task(&task),
        Err(EngineError::Refused(_))
    ));
    assert!(matches!(
        r.core.resume_task("t-none"),
        Err(EngineError::UnknownTask(_))
    ));
}

/// The forty-first step does not start: the task pauses instead.
#[tokio::test]
async fn a_step_over_the_limit_pauses_the_task() {
    let mut r = Rig::ready();
    r.grant();
    let task = r.core.new_task(1).unwrap();
    r.core.tasks.get_mut(&task).unwrap().steps = MAX_STEPS;
    r.sent();
    r.core.start_step(&task, Vec::new());
    let t = &r.core.tasks[&task];
    assert_eq!(t.state, TaskState::Paused);
    assert_eq!(t.reason.as_deref(), Some(STEP_LIMIT_REASON));
    assert!(t.batch.is_none());
    // A paused task takes no queued calls and no end of a pause by itself.
    r.core.tasks.get_mut(&task).unwrap().queued = Some(Vec::new());
    r.core.start_queued(&task);
    assert!(r.core.tasks[&task].queued.is_some());
    // What has ended is neither paused nor ended again.
    r.core.end_task(&task, TaskState::Stopped, None);
    r.sent();
    r.core.pause(&task, "again".into());
    r.core.end_task(&task, TaskState::Failed, None);
    r.core.start_queued(&task);
    r.core.send_delivered(&task);
    assert_eq!(r.sent(), Vec::<Value>::new());
    assert_eq!(r.core.tasks[&task].state, TaskState::Stopped);
}

/// A task keeps its newest cards; a batch over the limit drops the oldest.
#[tokio::test]
async fn a_task_keeps_its_newest_cards() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    let t = r.core.tasks.get_mut(&task).unwrap();
    let card = t.cards[0].clone();
    for n in 0..MAX_CARDS {
        let mut c = card.clone();
        c.id = format!("old-{n}");
        t.cards.push(c);
    }
    // The user's message cancels the waiting calls; the next step begins.
    r.frame(json!({"type": "user_message", "tab": 1, "text": "Again."}));
    let call = r.list("l1");
    r.calls(1, 2, json!([call]));
    let t = &r.core.tasks[&task];
    assert_eq!(t.cards.len(), MAX_CARDS);
    assert!(t.cards.last().unwrap().id.ends_with(":l1"));
    assert_eq!(t.cards[0].id, "old-1");
}

/// Undo can name the cards of the newest steps only; the oldest step is
/// forgotten when the list is full.
#[tokio::test]
async fn the_oldest_step_is_forgotten_when_the_list_is_full() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    let t = r.core.tasks.get_mut(&task).unwrap();
    for n in 1..=u32::try_from(MAX_CARDS).unwrap() {
        t.step_cards.insert(n, "c".into());
    }
    let last = u32::try_from(MAX_CARDS).unwrap() + 1;
    r.core.on_call_finished(
        &task,
        1,
        0,
        outcome("w1", "fs.write", Status::Ok, Some(last)),
    );
    let t = &r.core.tasks[&task];
    assert_eq!(t.step_cards.len(), MAX_CARDS);
    assert!(!t.step_cards.contains_key(&1));
    assert!(t.step_cards.contains_key(&last));
}

/// The results kept for the control server are the newest two hundred.
#[tokio::test]
async fn the_newest_typed_results_are_kept() {
    let mut r = Rig::ready();
    r.grant();
    let call = r.list("l1");
    r.calls(1, 1, json!([call]));
    let planned = r.next_job().await;
    let task = r.open_task(1);
    r.core.tasks.get_mut(&task).unwrap().typed = (0..MAX_TYPED_RESULTS)
        .map(|n| (format!("old-{n}"), String::new()))
        .collect();
    r.core.on_job(planned);
    r.message("send_text").await;
    let typed = &r.core.tasks[&task].typed;
    assert_eq!(typed.len(), MAX_TYPED_RESULTS);
    assert_eq!(typed[0].0, "old-1");
    assert!(typed.last().unwrap().0.ends_with(":l1"));
}

/// Only the last ended tasks stay in memory, and one whose calls still run
/// is not dropped from under them.
#[tokio::test]
async fn old_ended_tasks_are_dropped_but_not_one_that_still_runs() {
    let mut r = Rig::ready();
    let (running, approval) = r.waiting_write().await;
    r.allow(&approval);
    assert_eq!(r.core.tasks[&running].phase, Phase::Running);
    r.core.stop_task(&running).unwrap();
    let mut ids = Vec::new();
    for _ in 0..MAX_ENDED_TASKS + 2 {
        let id = r.core.new_task(1).unwrap();
        r.core.end_task(&id, TaskState::Done, None);
        ids.push(id);
    }
    // The running one is the oldest: it stays, and waits at the back.
    assert!(r.core.tasks.contains_key(&running));
    r.sent();
    // Every report of its batch still finds it.
    while r
        .core
        .tasks
        .get(&running)
        .is_some_and(|t| t.batch.is_some())
    {
        let job = r.next_job().await;
        r.core.on_job(job);
    }
    let id = r.core.new_task(1).unwrap();
    r.core.end_task(&id, TaskState::Done, None);
    assert_eq!(r.core.ended.len(), MAX_ENDED_TASKS);
    assert!(!r.core.tasks.contains_key(&ids[0]));
    assert!(r.core.tasks.contains_key(&id));

    // What a new session hears of the past is bounded, the newest first.
    r.connect_with(2, 64);
    let sent = r.sent();
    let ended = sent.iter().filter(|v| v["type"] == "task_state").count();
    assert_eq!(ended, MAX_SYNC_ENDED);
    assert_eq!(sent.last().unwrap()["tasks"], MAX_SYNC_ENDED);
    assert!(sent.iter().any(|v| v["task"] == id.as_str()));
}

/// Tasks recorded in the same moment are told in the same order every time.
#[tokio::test]
async fn tasks_of_the_same_moment_are_told_in_a_fixed_order() {
    let mut r = Rig::with(|dir| {
        let line = |task: &str| {
            json!({"task": task, "tab": 1, "goal": "g", "state": "done", "started_at": 1, "at": 5})
                .to_string()
        };
        std::fs::write(
            dir.join(crate::taskstore::TASKS_FILE),
            format!("{}\n{}\n", line("t-a"), line("t-b")),
        )
        .unwrap();
    });
    r.connect_with(1, 64);
    let told: Vec<String> = r
        .sent_of("task_state")
        .iter()
        .map(|v| v["task"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(told, ["t-b", "t-a"]);
}

/// With too many tabs remembered, the one unused longest that has nothing
/// open and is not there goes, and what its chat last saw with it.
#[tokio::test]
async fn the_longest_unused_tab_is_forgotten_first() {
    let mut r = Rig::ready();
    for tab in 2..=MAX_TABS as i64 {
        r.clock.advance(Duration::from_millis(1));
        r.chat_ready(tab, &format!("chat{tab}"));
    }
    // Tabs 1 and 2 are not on this session; 1 has a task open.
    r.core.new_task(1).unwrap();
    for t in r.core.tabs.values_mut() {
        t.present = false;
    }
    r.chat_ready(MAX_TABS as i64 + 1, "new");
    assert_eq!(r.core.tabs.len(), MAX_TABS);
    assert!(r.core.tabs.contains_key(&1));
    assert!(!r.core.tabs.contains_key(&2));
    assert!(r.core.tabs.contains_key(&3));
}

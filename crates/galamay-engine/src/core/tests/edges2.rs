//! Guards of the core that a normal run seldom reaches: plans that do not
//! fit their batch, answers that come for what has gone, limits that are
//! lowered half-way, and what the desktop app is told about all of it.

#[cfg(windows)]
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use galamay_node::Checkpoint;
use galamay_protocol::access::AccessLevel;
use galamay_protocol::extras::ExtraTools;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::super::*;
use super::edges::{
    answer, ask, askers, bypass, call, decided, refused, result_of, results, run_line, text,
    with_commands, with_rules,
};
use super::handlers::break_node;
use super::rig::{Rig, fwd};
use crate::extras::{ExtraState, fakes};

/// Takes the report of the node's plan, lets `change` alter the plans and
/// hands it to the core.
async fn plan_changed(r: &mut Rig, change: impl FnOnce(&mut Vec<Planned>)) {
    let mut job = r.next_job().await;
    let JobMsg::Planned {
        result: Ok(plans), ..
    } = &mut job
    else {
        panic!("not a plan");
    };
    change(plans);
    r.core.on_job(job);
}

/// The clipboard and screen tools switched on, over fakes.
fn with_screen(attachments: bool) -> Rig {
    let mut r = Rig::ready();
    r.grant();
    r.core.extras = ExtraState::new(fakes::backends().0);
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

fn capture(id: &str, target: &str) -> Value {
    call(id, "screen.capture", json!({"target": target}))
}

fn pick(r: &mut Rig, task: &str, call_id: &str, window: u32) -> Result<(), EngineError> {
    let (task, call_id) = (task.to_owned(), call_id.to_owned());
    answer(r, |reply| Api::ChooseWindow {
        task,
        call_id,
        window,
        reply,
    })
}

/// Plans and calls are matched by id: a plan that names other calls runs
/// nothing.
#[tokio::test]
async fn a_plan_that_does_not_fit_the_calls_runs_nothing() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([w]));
    plan_changed(&mut r, |plans| plans[0].call_id = "other".into()).await;
    let sent = text(&mut r).await;
    let got = result_of(&sent, "w1");
    assert!(got.contains("status=error]"), "{sent}");
    assert!(got.contains("did not match the calls"), "{sent}");
    assert!(!r.root.path().join("a.txt").exists());
}

/// A change that cannot be shown as it would run is not offered and not
/// run, and the changes after it are not offered either.
#[tokio::test]
async fn a_call_that_cannot_be_shown_is_not_offered() {
    let mut r = Rig::ready();
    r.grant();
    let first = r.write("w1", "a.txt");
    let second = r.write("w2", "b.txt");
    r.calls(1, 1, json!([first, second]));
    plan_changed(&mut r, |plans| plans[0].effects.clear()).await;
    let sent = text(&mut r).await;
    let got = result_of(&sent, "w1");
    assert!(got.contains("status=blocked]"), "{sent}");
    assert!(got.contains("could not show this call"), "{sent}");
    assert!(result_of(&sent, "w2").contains("status=skipped]"), "{sent}");
    assert!(!r.root.path().join("a.txt").exists());
    assert!(!r.root.path().join("b.txt").exists());
}

/// Section 9, "Batch order": a read that is blocked skips nothing, so the
/// change after it is still offered to the user.
#[tokio::test]
async fn a_read_that_cannot_be_offered_holds_back_no_change() {
    let mut r = with_screen(false);
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([capture("s1", "screen 1"), w]));
    // The plan, then the report of the picture that was not taken.
    for _ in 0..2 {
        let job = r.next_job().await;
        r.core.on_job(job);
    }
    let task = r.open_task(1);
    assert_eq!(r.core.tasks[&task].phase, Phase::Approving);
    let approval = r.message("approval").await;
    assert_eq!(approval["calls"][0]["call_id"], "w1");
    // Allowed, it runs: the blocked read skips nothing in the run either.
    let one = decided(&r, &task, "w1");
    r.core
        .decide(&task, &[one], true, Remember::Once)
        .ok()
        .expect("allowed");
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "s1").contains("status=blocked]"), "{sent}");
    assert!(result_of(&sent, "w1").contains("status=ok]"), "{sent}");
    let written = std::fs::read_to_string(r.root.path().join("a.txt")).unwrap();
    assert_eq!(written, "x\n");
}

/// Only a request for a window lets the user choose one: the other ways of
/// asking are refused, each with its reason.
#[tokio::test]
async fn a_window_is_chosen_only_for_a_call_that_asked_for_one() {
    let mut r = with_screen(true);
    let gone = pick(&mut r, "t-none", "s1", 7);
    assert!(matches!(gone, Err(EngineError::UnknownTask(_))), "{gone:?}");
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([w, capture("s1", "window")]));
    r.message("approval").await;
    let task = r.open_task(1);
    let why = refused(pick(&mut r, &task, "w1", 7));
    assert!(why.contains("not a waiting request"), "{why}");
    let why = refused(pick(&mut r, &task, "s1", 99));
    assert!(why.contains("That window is gone"), "{why}");
    pick(&mut r, &task, "s1", 7).unwrap();
    let again = r.sent_of("approval").pop().expect("offered again");
    assert_eq!(again["calls"].as_array().unwrap().len(), 2);
    let one = decided(&r, &task, "s1");
    r.core
        .decide(&task, &[one], true, Remember::Once)
        .ok()
        .expect("allowed");
    let why = refused(pick(&mut r, &task, "s1", 7));
    assert!(why.contains("not a waiting request"), "{why}");
    r.core.stop_task(&task).unwrap();
    let why = refused(pick(&mut r, &task, "s1", 7));
    assert!(why.contains("No approval is open"), "{why}");
}

#[tokio::test]
async fn a_window_does_not_take_the_place_of_a_screen() {
    let mut r = with_screen(true);
    r.calls(1, 1, json!([capture("s1", "screen 1")]));
    r.message("approval").await;
    let task = r.open_task(1);
    let why = refused(pick(&mut r, &task, "s1", 7));
    assert!(why.contains("asked for a screen"), "{why}");
}

/// Switching only the clipboard off keeps the picture that waits for the
/// user: the screen tool is still on.
#[tokio::test]
async fn a_waiting_picture_stays_while_the_screen_tool_is_on() {
    let mut r = with_screen(true);
    r.calls(1, 1, json!([capture("s1", "screen 1")]));
    let approval = r.message("approval").await;
    let task = approval["task"].as_str().unwrap().to_owned();
    r.core.on_api(Api::ExtraToolsChanged {
        settings: ExtraTools {
            screen: true,
            ..ExtraTools::default()
        },
    });
    let shown = decided(&r, &task, "s1");
    r.core
        .decide(&task, &[shown], true, Remember::Once)
        .ok()
        .expect("allowed");
    let sent = results(&mut r).await;
    let said = sent["text"].as_str().unwrap();
    assert!(result_of(said, "s1").contains("status=ok]"), "{said}");
    assert_eq!(sent["attachments"].as_array().unwrap().len(), 1, "{sent}");
}

/// A call that was answered cannot be answered again, and a decision with
/// old previews names the first of them.
#[tokio::test]
async fn a_decision_is_taken_once_and_only_for_what_was_shown() {
    let mut r = Rig::ready();
    r.grant();
    let first = r.write("w1", "a.txt");
    let second = r.write("w2", "b.txt");
    let third = r.write("w3", "c.txt");
    r.calls(1, 1, json!([first, second, third]));
    r.message("approval").await;
    let task = r.open_task(1);
    let one = decided(&r, &task, "w1");
    r.core
        .decide(&task, std::slice::from_ref(&one), true, Remember::Once)
        .ok()
        .expect("allowed");
    let again = r.core.decide(&task, &[one], false, Remember::Once);
    assert_eq!(again.err().map(|u| u.code), Some(ErrorCode::NotWaiting));
    let mut old = [decided(&r, &task, "w2"), decided(&r, &task, "w3")];
    for d in &mut old {
        d.preview = galamay_protocol::wire::Bytes32::new([1; 32]);
    }
    let got = r.core.decide(&task, &old, true, Remember::Once);
    let why = got.err().map(|u| u.error.to_string()).unwrap_or_default();
    assert!(why.contains("w2") && !why.contains("w3"), "{why}");
    assert_eq!(r.core.tasks[&task].phase, Phase::Approving);
}

/// The list in the app offers to remember only for the calls that wait; a
/// blocked one has nothing to remember. A blank message is not what was
/// asked, and the tasks come in the same order each time.
#[tokio::test]
async fn the_app_lists_only_what_waits() {
    let mut r = Rig::ready();
    r.grant();
    r.chat_ready(2, "chat2");
    let outside = tempfile::tempdir().unwrap();
    let read = call(
        "r1",
        "fs.read",
        json!({"path": fwd(&outside.path().join("x.txt"))}),
    );
    for tab in [2, 1] {
        r.frame(json!({"type": "user_message", "tab": tab, "text": "   "}));
        let w = r.write("w1", &format!("f{tab}.txt"));
        r.calls(tab, 1, json!([read.clone(), w]));
        r.until("approval", |v| v["type"] == "approval" && v["tab"] == tab)
            .await;
    }
    let listed = answer(&mut r, |reply| Api::Approvals { reply });
    for a in &listed {
        assert_eq!((a.calls.len(), a.offers.len()), (1, 1));
        assert!(a.asked.is_none(), "{:?}", a.asked);
    }
    let tasks = answer(&mut r, |reply| Api::LiveTasks { reply });
    let ids: Vec<&str> = tasks.iter().map(|t| t.task.as_str()).collect();
    assert_eq!(ids.len(), 2);
    assert!(ids.is_sorted(), "{ids:?}");
}

/// A rule that cannot be written is not made, and the user is told.
#[tokio::test]
async fn a_rule_that_cannot_be_saved_is_not_made() {
    let mut r = with_rules();
    let file = crate::rules::COMMAND_RULES_FILE;
    std::fs::create_dir(r.data.path().join(format!("{file}.tmp"))).unwrap();
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let first = call(
        "c1",
        "proc.run",
        json!({"program": "ping", "args": [count, "1", "127.0.0.1"], "cwd": fwd(r.root.path())}),
    );
    r.calls(1, 1, json!([first]));
    r.message("approval").await;
    let task = r.open_task(1);
    let command = decided(&r, &task, "c1");
    let got = answer(&mut r, |reply| Api::AllowAlways {
        task: task.clone(),
        call: command,
        any_args: false,
        reply,
    });
    let why = refused(got);
    assert!(why.contains("could not be saved"), "{why}");
    assert!(r.core.rules.list().is_empty());
}

/// A command let through by a rule stays let through while the rule is
/// there, and waits again once the user removes it.
#[tokio::test]
async fn a_removed_rule_takes_back_what_it_let_through() {
    let mut r = with_rules();
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let ping = |r: &Rig, id: &str, times: &str| {
        call(
            id,
            "proc.run",
            json!({"program": "ping", "args": [count, times, "127.0.0.1"], "cwd": fwd(r.root.path())}),
        )
    };
    let calls = json!([ping(&r, "c1", "1"), ping(&r, "c2", "2")]);
    r.calls(1, 1, calls);
    r.message("approval").await;
    let task = r.open_task(1);
    let command = decided(&r, &task, "c1");
    let rule = answer(&mut r, |reply| Api::AllowAlways {
        task: task.clone(),
        call: command,
        any_args: false,
        reply,
    })
    .unwrap();
    r.core
        .set_mode(ApprovalMode::Auto, ModeSource::App, None)
        .unwrap();
    r.sent();
    r.core.on_api(Api::RulesChanged);
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert!(batch.calls[0].by_rule.is_some(), "still under the rule");
    assert!(r.sent_of("approval").is_empty(), "nothing new to ask");
    assert!(r.core.rules.remove(&rule.id).unwrap());
    r.core.on_api(Api::RulesChanged);
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert!(batch.calls[0].decision.is_none());
    let again = r.sent_of("approval").pop().expect("asked again");
    assert_eq!(again["calls"].as_array().unwrap().len(), 2);
}

/// Lowering a chat's level refuses what still waits; what the user already
/// allowed is looked at again as it runs. Nothing is written.
#[tokio::test]
async fn a_lowered_level_also_stops_what_was_already_allowed() {
    let mut r = Rig::ready();
    r.grant();
    let first = r.write("w1", "a.txt");
    let second = r.write("w2", "b.txt");
    r.calls(1, 1, json!([first, second]));
    r.message("approval").await;
    let task = r.open_task(1);
    let one = decided(&r, &task, "w1");
    r.core
        .decide(&task, &[one], true, Remember::Once)
        .ok()
        .expect("allowed");
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::ReadOnly)
        .unwrap();
    r.core.on_api(Api::AccessChanged {
        chat: Some("chat1".into()),
    });
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "w1").contains("status=blocked]"), "{sent}");
    assert!(!r.root.path().join("a.txt").exists());
    assert!(!r.root.path().join("b.txt").exists());
}

/// The results wait for a tab that the new session has not told about yet.
#[tokio::test]
async fn results_wait_until_the_tab_is_reported_again() {
    let mut r = Rig::ready();
    let (task, _) = r.waiting_write().await;
    r.connect_with(2, 4096);
    r.sent();
    let one = decided(&r, &task, "w1");
    r.core
        .decide(&task, &[one], true, Remember::Once)
        .ok()
        .expect("allowed");
    while r.core.tasks[&task].phase != Phase::Delivering {
        let job = r.next_job().await;
        r.core.on_job(job);
    }
    assert!(r.sent_of("send_text").is_empty());
    r.chat_ready(1, "chat1");
    assert_eq!(r.sent_of("send_text").len(), 1);
}

/// A message Galamay typed itself does not stand for the user: the reply to
/// it does not count as an answer to results still on their way.
#[tokio::test]
async fn results_are_not_taken_as_read_by_a_reply_to_galamays_own_message() {
    let mut r = Rig::ready();
    r.grant();
    let c = r.list("l1");
    r.calls(1, 1, json!([c]));
    r.message("send_text").await;
    let task = r.open_task(1);
    r.frame(json!({"type": "user_message", "tab": 1, "text": "An update.", "own": true}));
    r.reply(1, 2, "Noted.");
    assert_eq!(r.core.tasks[&task].phase, Phase::Delivering);
    assert!(!r.core.tasks[&task].ended());
}

/// A chat that another chat asked makes calls in two replies: the second
/// step of its task is judged as led by outside text too.
#[tokio::test]
async fn every_step_of_a_task_that_answers_a_question_is_tainted() {
    let mut r = askers();
    std::fs::write(r.root.path().join("old.txt"), "x\n").unwrap();
    r.grant();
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
    let c = r.list("l1");
    r.calls(2, 2, json!([c]));
    let st = r
        .until("its results", |v| v["type"] == "send_text" && v["tab"] == 2)
        .await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    r.core
        .set_mode(ApprovalMode::Auto, ModeSource::App, None)
        .unwrap();
    let delete = call("d1", "fs.delete", json!({"path": r.at("old.txt")}));
    r.calls(2, 3, json!([delete]));
    let approval = r
        .until("approval", |v| v["type"] == "approval" && v["tab"] == 2)
        .await;
    assert_eq!(approval["calls"][0]["call_id"], "d1");
    assert!(r.root.path().join("old.txt").exists());
}

/// An extension that never answers a mode switch: the caller is told that
/// the outcome is not known.
#[tokio::test]
async fn a_mode_switch_without_an_answer_says_so() {
    let mut r = Rig::ready();
    let (reply, mut got) = oneshot::channel();
    r.core.on_api(Api::SetPageMode {
        tab: 1,
        mode: SiteMode::Task,
        any_chat: true,
        reply,
    });
    r.core.housekeeping();
    assert!(got.try_recv().is_err(), "still waiting");
    r.clock.advance(DELIVERY_TIMEOUT);
    r.core.housekeeping();
    let why = refused(got.try_recv().unwrap());
    assert!(why.contains("not known whether"), "{why}");
}

/// A page that reports only another mode is told to the app.
#[tokio::test]
async fn a_mode_the_user_switches_on_the_page_is_told() {
    let mut r = Rig::ready();
    for mode in ["task", "chat"] {
        r.emitted();
        r.frame(
            json!({"type": "chat_page", "tab": 1, "chat": "chat1", "hidden": false, "mode": mode}),
        );
        let told = r.emitted();
        assert!(
            told.iter()
                .any(|e| matches!(e, EngineEvent::ChatsChanged {})),
            "{mode}: {told:?}"
        );
    }
}

/// More tabs than are kept: the oldest idle ones go, not a connected
/// program's, and a mode switch of a tab that went is still answered.
#[tokio::test]
async fn old_tabs_are_forgotten_but_no_program_and_no_answer() {
    let mut r = Rig::ready();
    let (reply, _opened) = oneshot::channel();
    r.core
        .on_program(super::super::programs::ProgramRequest::Open {
            name: "helper".into(),
            generation: 0,
            reply,
        });
    let programs = r.core.tabs.keys().filter(|t| **t < 0).count();
    assert_eq!(programs, 1);
    // Two tabs of one conversation, closed first.
    r.chat_ready(2, "chat2");
    r.chat_ready(3, "chat2");
    let (reply, mut got) = oneshot::channel();
    r.core.on_api(Api::SetPageMode {
        tab: 2,
        mode: SiteMode::Task,
        any_chat: true,
        reply,
    });
    let asked = r.sent_of("set_page_mode").pop().unwrap();
    for tab in [2, 3] {
        r.frame(json!({"type": "chat_closed", "tab": tab}));
        r.clock.advance(Duration::from_secs(1));
    }
    for tab in 100..100 + MAX_TABS as i64 {
        r.chat_ready(tab, &format!("c{tab}"));
        r.sent();
    }
    assert!(!r.core.tabs.contains_key(&2));
    assert!(r.core.tabs.keys().any(|t| *t < 0), "the program stays");
    r.frame(json!({"type": "page_mode_result", "re": asked["id"], "mode": "task", "ok": true}));
    assert_eq!(got.try_recv().unwrap().unwrap(), SiteMode::Task);
}

/// A plan that arrives after its program left runs nothing and asks nothing.
#[tokio::test]
async fn a_plan_of_a_program_that_left_runs_nothing() {
    use super::super::programs::{Opened, ProgramRequest};
    for fails in [false, true] {
        let mut r = Rig::ready();
        r.grant();
        let (reply, mut got) = oneshot::channel();
        r.core.on_program(ProgramRequest::Open {
            name: "helper".into(),
            generation: 0,
            reply,
        });
        let Ok(Opened::Session(session)) = got.try_recv() else {
            panic!("not connected");
        };
        let (reply, _started) = oneshot::channel();
        r.core.on_program(ProgramRequest::Call {
            generation: 0,
            session: session.clone(),
            request: json!(1),
            tool: "fs.list".into(),
            args: json!({"path": fwd(r.root.path())})
                .as_object()
                .unwrap()
                .clone(),
            reply,
        });
        let mut job = r.next_job().await;
        if fails {
            // Its plan cannot be made: the program is told so.
            if let JobMsg::Planned { result, .. } = &mut job {
                *result = Err("the node is busy".into());
            }
        } else {
            let (reply, _closed) = oneshot::channel();
            r.core.on_program(ProgramRequest::Close {
                session: session.clone(),
                reply,
            });
        }
        r.sent();
        r.core.on_job(job);
        assert_eq!(r.sent(), Vec::<Value>::new());
        assert!(answer(&mut r, |reply| Api::Approvals { reply }).is_empty());
    }
}

/// A background command that ends after its task or its card was forgotten
/// changes nothing.
#[tokio::test]
async fn the_end_of_a_command_of_a_forgotten_card_is_dropped() {
    let mut r = with_commands();
    bypass(&mut r);
    let mut c = run_line(&r, "c1", "echo done");
    c["args"]["background"] = json!(true);
    c["args"]["wait_secs"] = json!(30);
    r.calls(1, 1, json!([c]));
    text(&mut r).await;
    let task = r.open_task(1);
    let card = r.core.tasks[&task].cards[0].id.clone();
    assert!(r.core.procs.card_text(&card).is_some());
    let kept = std::mem::take(&mut r.core.tasks.get_mut(&task).unwrap().cards);
    r.sent();
    for gone in [false, true] {
        if gone {
            r.core.tasks.remove(&task);
        }
        r.core.on_job(JobMsg::ProcessEnded {
            task: task.clone(),
            card_id: card.clone(),
        });
        assert!(r.sent_of("cards").is_empty());
    }
    drop(kept);
}

/// A read the grants block is typed, also while long results go as files.
#[tokio::test]
async fn a_blocked_result_is_never_sent_as_a_file() {
    let mut r = Rig::ready();
    r.grant();
    r.core.attach_settings.long_results_as_file = true;
    std::fs::write(r.root.path().join("long.txt"), "9 words\n".repeat(900)).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let blocked = call(
        "r1",
        "fs.read",
        json!({"path": fwd(&outside.path().join("x.txt"))}),
    );
    let long = call("r2", "fs.read", json!({"path": r.at("long.txt")}));
    r.calls(1, 1, json!([blocked, long]));
    let sent = results(&mut r).await;
    assert_eq!(sent["attachments"].as_array().unwrap().len(), 1, "{sent}");
    let said = sent["text"].as_str().unwrap();
    assert!(result_of(said, "r1").contains("status=blocked]"), "{said}");
    assert!(result_of(said, "r2").contains("is long"), "{said}");
}

/// Undo with a journal that cannot be read says that it failed, to the app
/// and to the extension.
#[tokio::test]
async fn an_undo_that_fails_is_said_as_failed() {
    let mut r = Rig::ready();
    let (task, approval) = r.waiting_write().await;
    r.allow(&approval);
    results(&mut r).await;
    break_node(&r);
    let (reply, mut got) = oneshot::channel();
    r.core.on_api(Api::Undo {
        task: task.clone(),
        step: None,
        reply,
    });
    let job = r.next_job().await;
    r.core.on_job(job);
    let said = got.try_recv().unwrap();
    assert!(matches!(said, Err(EngineError::Node(_))), "{said:?}");
    let id = r.frame(json!({"type": "undo", "task": task}));
    let e = r.message("error").await;
    assert_eq!((&e["re"], &e["code"]), (&json!(id), &json!("internal")));
}

/// Steps whose card was dropped to keep the list short are undone all the
/// same.
#[tokio::test]
async fn an_undo_reaches_steps_whose_card_is_gone() {
    for drop_cards in [false, true] {
        let mut r = Rig::ready();
        let (task, approval) = r.waiting_write().await;
        r.allow(&approval);
        results(&mut r).await;
        let t = r.core.tasks.get_mut(&task).unwrap();
        if drop_cards {
            t.cards.clear();
        } else {
            t.step_cards.clear();
        }
        let (reply, mut got) = oneshot::channel();
        r.core.on_api(Api::Undo {
            task: task.clone(),
            step: None,
            reply,
        });
        let job = r.next_job().await;
        r.core.on_job(job);
        assert_eq!(got.try_recv().unwrap().unwrap().restored, 1);
        assert!(!r.root.path().join("a.txt").exists());
    }
}

/// Once an hour the logs of commands older than the setting allows are
/// deleted.
#[tokio::test]
async fn old_logs_are_swept_once_an_hour() {
    let mut r = Rig::ready();
    let dir = r.data.path().join(crate::procs::PROCESS_LOG_FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("old.log");
    let file = std::fs::File::create(&old).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(8 * 24 * 3600))
        .unwrap();
    drop(file);
    // The clock of the sweep is the system's own; a computer that started
    // less than an hour ago cannot be asked this.
    let Some(an_hour_ago) = Instant::now().checked_sub(Duration::from_secs(3601)) else {
        return;
    };
    r.core.last_sweep = an_hour_ago;
    r.core.housekeeping();
    while r.core.jobs.join_next().await.is_some() {}
    assert!(!old.exists());
}

/// The user lowers a chat's level while their own hook looks at a call: the
/// call does not run.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_level_lowered_while_a_hook_looks_stops_the_call() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    let hooks = crate::hooks::Hooks::open(r.data.path()).0;
    let root = std::env::var("SystemRoot").unwrap();
    hooks
        .set(vec![crate::hooks::SavedHook {
            name: "slow".into(),
            when: crate::hooks::HookWhen::Before,
            tools: vec!["fs.write".into()],
            folder: None,
            program: format!("{root}\\System32\\cmd.exe"),
            args: vec!["/d".into(), "/c".into(), "ping -n 4 127.0.0.1 >nul".into()],
            timeout_secs: 30,
            enabled: true,
        }])
        .unwrap();
    r.core.hooks = Arc::new(crate::hooks::HookRunner::new(hooks));
    r.core.node.set_call_hooks(r.core.hooks.clone());
    let w = r.write("w1", "a.txt");
    r.calls(1, 1, json!([w]));
    let planned = r.next_job().await;
    r.core.on_job(planned);
    tokio::time::sleep(Duration::from_millis(800)).await;
    r.core
        .chats
        .set_level("chat1", None, AccessLevel::ReadOnly)
        .unwrap();
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "w1").contains("status=blocked]"), "{sent}");
    assert!(!r.root.path().join("a.txt").exists());
}

/// A command stopped before it starts, or as the node writes it down, does
/// not start.
#[tokio::test]
async fn a_command_stopped_on_its_way_does_not_start() {
    for at_the_journal in [false, true] {
        let mut r = with_commands();
        bypass(&mut r);
        let c = run_line(&r, "c1", "echo no> made.txt");
        r.calls(1, 1, json!([c]));
        let planned = r.next_job().await;
        let task = r.open_task(1);
        r.core.on_job(planned);
        let stop = r.core.tasks[&task].batch.as_ref().unwrap().calls[0]
            .call_stop
            .clone();
        if at_the_journal {
            r.faults.at(Checkpoint::Pending, move || {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
            });
        } else {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let sent = text(&mut r).await;
        let got = result_of(&sent, "c1");
        assert!(!got.contains("status=ok]"), "{at_the_journal}: {sent}");
    }
}

/// A command the user denies is not run, and the AI is told it was denied.
#[tokio::test]
async fn a_denied_command_is_said_as_denied() {
    let mut r = with_commands();
    let c = run_line(&r, "c1", "echo no> made.txt");
    r.calls(1, 1, json!([c]));
    r.message("approval").await;
    let task = r.open_task(1);
    let one = decided(&r, &task, "c1");
    r.core
        .decide(&task, &[one], false, Remember::Once)
        .ok()
        .expect("denied");
    let sent = text(&mut r).await;
    assert!(result_of(&sent, "c1").contains("status=denied]"), "{sent}");
    assert!(!r.root.path().join("made.txt").exists());
}

/// With as many chats set apart as are kept, plan mode cannot be turned on
/// for one more, and the AI is told why.
#[tokio::test]
async fn plan_mode_is_not_entered_when_no_more_chats_are_kept() {
    let mut r = Rig::ready();
    for n in 0..2000 {
        let chat = format!("other{n}");
        if r.core
            .chats
            .set_level(&chat, None, AccessLevel::ReadOnly)
            .is_err()
        {
            break;
        }
    }
    bypass(&mut r);
    r.calls(1, 1, json!([call("p1", "plan.enter", json!({}))]));
    let sent = text(&mut r).await;
    let got = result_of(&sent, "p1");
    assert!(got.contains("status=error]"), "{sent}");
    assert!(got.contains("already have their own level"), "{sent}");
}

/// A web tool with no web runner sends nothing and says so.
#[tokio::test]
async fn a_web_call_without_the_web_tools_says_that_nothing_was_sent() {
    let mut r = Rig::ready();
    r.core
        .node
        .set_web_policy(galamay_node::web::WebPolicy {
            enabled: true,
            ..Default::default()
        })
        .unwrap();
    bypass(&mut r);
    r.calls(
        1,
        1,
        json!([call("w1", "web.fetch", json!({"url": "https://docs.rs/"}))]),
    );
    let sent = text(&mut r).await;
    let got = result_of(&sent, "w1");
    assert!(got.contains("status=error]"), "{sent}");
    assert!(got.contains("web tools are not running"), "{sent}");
}

/// Updates switched on after a command ended do not tell of that end.
#[tokio::test]
async fn an_end_from_before_updates_were_switched_on_is_not_told() {
    let mut r = with_commands();
    bypass(&mut r);
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let run = call(
        "c1",
        "proc.run",
        json!({"program": "ping", "args": [count, "1", "127.0.0.1"],
            "cwd": fwd(r.root.path()), "background": true, "wait_secs": 0}),
    );
    r.calls(1, 1, json!([run]));
    text(&mut r).await;
    for _ in 0..400 {
        if r.core.procs.list().iter().all(|p| !p.running) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    let (reply, mut answered) = oneshot::channel();
    r.core.on_auto(super::super::automatic::Request::SetAway {
        chat: "chat1".into(),
        on: true,
        reply,
    });
    answered.try_recv().unwrap().unwrap();
    r.sent();
    r.clock.advance(std::time::Duration::from_secs(120));
    r.core.automatic_tick();
    assert!(r.sent_of("say").is_empty());
}

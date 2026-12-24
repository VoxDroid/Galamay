//! What the core does when a connected program, its task or its call is gone
//! by the time something about it arrives.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::ErrorKind::Other;
use std::sync::atomic::Ordering;

use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::*;
use crate::core::tests::rig::Rig;

fn open(r: &mut Rig) -> Opened {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Open {
        name: "helper".into(),
        generation: 0,
        reply,
    });
    got.try_recv().unwrap()
}

/// A program connected to a core with the folder granted and full access.
fn connected() -> (Rig, String) {
    let mut r = Rig::ready();
    r.grant();
    let Opened::Session(s) = open(&mut r) else {
        panic!("not connected");
    };
    let chat = r.core.programs[&s].chat.clone();
    r.core
        .chats
        .set_level(&chat, None, AccessLevel::Full)
        .unwrap();
    r.sent();
    r.emitted();
    (r, s)
}

fn call(r: &mut Rig, s: &str, request: u64, tool: &str, args: Value) -> Started {
    let (reply, mut got) = oneshot::channel();
    let args: Map<String, Value> = args.as_object().unwrap().clone();
    r.core.on_program(ProgramRequest::Call {
        generation: 0,
        session: s.into(),
        request: json!(request),
        tool: tool.into(),
        args,
        reply,
    });
    got.try_recv().unwrap()
}

/// A write, which waits for the user.
fn write(r: &mut Rig, s: &str, request: u64, rel: &str) -> String {
    let args = json!({"path": r.at(rel), "content": "x\n"});
    match call(r, s, request, "fs.write", args) {
        Started::Call { id, .. } => id,
        other => panic!("not taken: {other:?}"),
    }
}

/// The text a call was answered with, if it was.
fn answer_of(r: &Rig, s: &str, id: &str) -> Option<String> {
    let calls = &r.core.programs[s].calls;
    let found = calls.iter().find(|c| c.id == id).unwrap();
    found.answer.borrow().as_ref().map(|a| a.text.clone())
}

/// The task of the program, with its batch planned and waiting.
async fn waiting(r: &mut Rig, s: &str) -> String {
    let task = r.core.programs[s].task.clone().unwrap();
    while r.core.tasks[&task].phase != Phase::Approving {
        let job = r.next_job().await;
        r.core.on_job(job);
    }
    task
}

#[tokio::test]
async fn what_comes_for_a_connection_that_is_gone_does_nothing() {
    let (mut r, s) = connected();
    let gone = "no-such-connection";
    let mut changed = false;
    r.core.with_program(gone, |_| changed = true);
    assert!(!changed);
    r.core.answer_current(gone, refused("x"));
    r.core.program_cancel(gone, &json!(1));
    r.core.program_next(gone);
    r.core.program_close(gone, "why");
    r.core.program_task_ended(-99, false);
    r.core.program_batch_done("t-gone");
    r.core.program_results("t-gone", &[]);
    assert_eq!(r.core.programs.len(), 1);
    assert!(r.core.programs.contains_key(&s));
    assert!(r.core.tasks.is_empty());
    assert!(r.emitted().is_empty());
}

#[tokio::test]
async fn an_answer_is_given_once_and_to_a_call_that_was_made() {
    let (mut r, s) = connected();
    let id = write(&mut r, &s, 1, "a.txt");
    let p = r.core.programs.get_mut(&s).unwrap();
    p.finish("c99", refused("never"));
    p.finish(&id, refused("first"));
    p.finish(&id, refused("second"));
    assert_eq!(answer_of(&r, &s, &id), Some("first".to_owned()));
    assert_eq!(r.core.programs[&s].calls.len(), 1);
}

#[tokio::test]
async fn nothing_connects_without_randomness() {
    let mut r = Rig::ready();
    r.emitted();
    let fails = galamay_node::fault::arm("random.fill", &r.core.shared.home, 0, Other);
    assert!(matches!(open(&mut r), Opened::Full));
    assert_eq!(fails.fired(), 1);
    drop(fails);
    assert!(r.core.programs.is_empty());
    assert!(r.core.program_limits.opened.is_empty());
    assert!(r.emitted().is_empty());
}

#[tokio::test]
async fn a_call_is_answered_when_no_task_can_be_started_for_it() {
    let (mut r, s) = connected();
    let fails = galamay_node::fault::arm("random.fill", &r.core.shared.home, 0, Other);
    let id = write(&mut r, &s, 1, "a.txt");
    assert_eq!(fails.fired(), 1);
    drop(fails);
    assert_eq!(
        answer_of(&r, &s, &id),
        Some("Not run: Galamay could not start a task.".to_owned())
    );
    let p = &r.core.programs[&s];
    assert!(p.task.is_none() && p.current.is_none() && p.queue.is_empty());
    assert!(r.core.tasks.is_empty());
}

#[tokio::test]
async fn taking_back_a_call_that_is_neither_waiting_nor_running_does_nothing() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = waiting(&mut r, &s).await;
    // A step that is being delivered runs no call to take back.
    r.core.tasks.get_mut(&task).unwrap().phase = Phase::Delivering;
    r.core.program_cancel(&s, &json!(1));
    assert!(r.core.programs[&s].current.is_some());
    assert!(r.core.tasks[&task].batch.is_some());
    // The call runs, but the connection has lost track of its task.
    r.core.programs.get_mut(&s).unwrap().task = None;
    r.core.program_cancel(&s, &json!(1));
    assert!(r.core.tasks[&task].batch.is_some());
    // Neither in the queue nor running.
    r.core.programs.get_mut(&s).unwrap().current = None;
    r.core.program_cancel(&s, &json!(1));
    assert_eq!(answer_of(&r, &s, "c1"), None);
    assert!(!r.root.path().join("a.txt").exists());
}

#[tokio::test]
async fn taking_back_a_call_whose_batch_is_gone_only_notes_it() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = waiting(&mut r, &s).await;
    let t = r.core.tasks.get_mut(&task).unwrap();
    t.phase = Phase::Running;
    let batch = t.batch.take().unwrap();
    r.core.program_cancel(&s, &json!(1));
    assert!(r.core.programs[&s].taken_back);
    assert!(!batch.stop.load(Ordering::SeqCst));
    // A batch that is not there has no result to tell.
    r.core.program_batch_done(&task);
    assert!(r.core.programs[&s].current.is_some());
}

#[tokio::test]
async fn the_results_of_a_program_that_is_gone_are_told_to_no_one() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = waiting(&mut r, &s).await;
    let p = r.core.programs.remove(&s).unwrap();
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    let results = [(
        batch.calls[0].card_id.clone(),
        error_outcome(&request_of(&batch.calls[0].call), "x".into()),
    )];
    r.core.program_results(&task, &results);
    assert!(p.current.is_some());
    assert_eq!(r.core.tasks[&task].typed.len(), 1);
    r.core.program_batch_done(&task);
    assert!(r.core.tasks[&task].batch.is_none());
    assert!(!r.root.path().join("a.txt").exists());
}

#[tokio::test]
async fn a_call_taken_back_with_nothing_running_is_not_answered_twice() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = waiting(&mut r, &s).await;
    let p = r.core.programs.get_mut(&s).unwrap();
    p.taken_back = true;
    p.current = None;
    r.core.program_batch_done(&task);
    assert_eq!(answer_of(&r, &s, "c1"), None);
    assert!(!r.core.programs[&s].taken_back);
}

#[tokio::test]
async fn a_call_that_waits_behind_an_ended_task_is_answered_as_ended() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = waiting(&mut r, &s).await;
    r.core.tasks.get_mut(&task).unwrap().state = TaskState::Stopped;
    let p = r.core.programs.get_mut(&s).unwrap();
    p.current = None;
    p.queue.push_back(Call {
        id: CallId::for_position(1),
        tool: "fs.list".into(),
        args: Map::new(),
    });
    r.core.program_next(&s);
    assert_eq!(answer_of(&r, &s, "c1"), Some(ENDED.to_owned()));
    assert!(r.core.programs[&s].queue.is_empty());
}

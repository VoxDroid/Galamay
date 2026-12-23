//! A connected program's calls: what it is told when a call cannot run, is
//! taken back or has to wait, and what holds for all connections together.

use std::sync::mpsc::channel;

use galamay_protocol::access::AccessLevel;
use galamay_protocol::extras::ExtraTools;
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use super::super::programs::{Answer, Opened, ProgramRequest, Started};
use super::super::*;
use super::rig::{Rig, fwd};
use crate::toolserver::{ProgramInfo, TOOL_SERVER_CALLS};

fn open(r: &mut Rig, generation: u64) -> Opened {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Open {
        name: "helper".into(),
        generation,
        reply,
    });
    got.try_recv().unwrap()
}

/// A new connection whose chat the user let change files.
fn session(r: &mut Rig) -> String {
    match open(r, 0) {
        Opened::Session(s) => {
            for p in list(r) {
                r.core
                    .chats
                    .set_level(&p.id, None, AccessLevel::Full)
                    .unwrap();
            }
            s
        }
        other => panic!("not connected: {other:?}"),
    }
}

/// A program connected, and the folder granted.
fn connected() -> (Rig, String) {
    let mut r = Rig::ready();
    r.grant();
    let s = session(&mut r);
    (r, s)
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn call_of(
    r: &mut Rig,
    s: &str,
    request: u64,
    tool: &str,
    args: Value,
    generation: u64,
) -> Started {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Call {
        generation,
        session: s.into(),
        request: json!(request),
        tool: tool.into(),
        args: map(args),
        reply,
    });
    got.try_recv().unwrap()
}

/// A write, which waits for the user. Returns the call's id.
fn write(r: &mut Rig, s: &str, request: u64, rel: &str) -> String {
    let args = json!({"path": r.at(rel), "content": "x\n"});
    match call_of(r, s, request, "fs.write", args, 0) {
        Started::Call { id, .. } => id,
        other => panic!("not taken: {other:?}"),
    }
}

fn refusal(started: Started) -> String {
    match started {
        Started::Refused(why) => why,
        other => panic!("not refused: {other:?}"),
    }
}

fn wait(r: &mut Rig, s: &str, id: &str, generation: u64) -> Started {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Wait {
        generation,
        session: s.into(),
        id: id.into(),
        reply,
    });
    got.try_recv().unwrap()
}

/// What a call came to so far.
fn answer(r: &mut Rig, s: &str, id: &str) -> Option<Answer> {
    match wait(r, s, id, 0) {
        Started::Call { answer, .. } => answer.borrow().clone(),
        other => panic!("no such call: {other:?}"),
    }
}

fn pending(r: &mut Rig, s: &str, id: &str) -> String {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Pending {
        session: s.into(),
        id: id.into(),
        reply,
    });
    got.try_recv().unwrap()
}

fn cancel(r: &mut Rig, s: &str, request: u64) {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::Cancel {
        session: s.into(),
        request: json!(request),
        reply,
    });
    got.try_recv().unwrap();
}

fn list(r: &mut Rig) -> Vec<ProgramInfo> {
    let (reply, mut got) = oneshot::channel();
    r.core.on_program(ProgramRequest::List { reply });
    got.try_recv().unwrap()
}

fn task_of(r: &mut Rig) -> String {
    list(r)[0].task.clone().expect("no task")
}

/// Handles job reports until `done`.
async fn drive(r: &mut Rig, done: impl Fn(&Rig) -> bool) {
    while !done(r) {
        let job = tokio::time::timeout(std::time::Duration::from_secs(20), r.core.job_rx.recv())
            .await
            .unwrap_or_else(|_| {
                let t: Vec<_> = r
                    .core
                    .tasks
                    .values()
                    .map(|t| (t.phase, t.state, t.cards.clone()))
                    .collect();
                panic!("stuck: {t:?}")
            })
            .unwrap();
        r.core.on_job(job);
    }
}

async fn until_approving(r: &mut Rig, task: &str) {
    drive(r, |r| r.core.tasks[task].phase == Phase::Approving).await;
}

fn allow(r: &mut Rig, task: &str) {
    let calls: Vec<DecidedCall> = r.core.tasks[task]
        .batch
        .as_ref()
        .unwrap()
        .calls
        .iter()
        .filter(|c| c.offered && c.decision.is_none())
        .map(|c| DecidedCall {
            call_id: c.call.id.as_str().to_owned(),
            preview: c.preview.as_ref().unwrap().preview,
        })
        .collect();
    assert!(r.core.decide(task, &calls, true, Remember::Once).is_ok());
}

#[tokio::test]
async fn an_old_token_or_an_unknown_connection_gets_nothing() {
    let (mut r, s) = connected();
    let (reply, mut done) = oneshot::channel();
    r.core.on_program(ProgramRequest::CloseAll {
        why: "The token changed.",
        generation: 2,
        reply,
    });
    done.try_recv().unwrap();
    assert!(matches!(open(&mut r, 1), Opened::OldToken));
    let Opened::Session(new) = open(&mut r, 2) else {
        panic!("not connected")
    };
    // A request that passed with the old token, whoever it names.
    let started = call_of(&mut r, &new, 1, "fs.list", json!({}), 1);
    assert!(matches!(started, Started::NoSession));
    assert!(matches!(wait(&mut r, &new, "c1", 1), Started::NoSession));
    // The one that was closed.
    let started = call_of(&mut r, &s, 1, "fs.list", json!({}), 2);
    assert!(matches!(started, Started::NoSession));
    assert!(matches!(wait(&mut r, &s, "c1", 2), Started::NoSession));
    assert!(refusal(wait(&mut r, &new, "c9", 2)).contains("no call with that id"));
    assert_eq!(pending(&mut r, &s, "c1"), "This connection has ended.");
    cancel(&mut r, &s, 1);
    r.core.program_close(&s, "twice");
    assert_eq!(list(&mut r).len(), 1);
}

#[tokio::test]
async fn a_call_says_what_it_waits_for_and_no_more_than_four_are_taken() {
    let (mut r, s) = connected();
    let first = write(&mut r, &s, 1, "a.txt");
    let second = write(&mut r, &s, 2, "b.txt");
    let task = task_of(&mut r);
    assert!(pending(&mut r, &s, &first).contains("it is still running"));
    assert!(
        pending(&mut r, &s, &second).contains("an earlier call of this program is still running")
    );
    until_approving(&mut r, &task).await;
    assert!(pending(&mut r, &s, &first).starts_with("The user has not decided on this call"));
    assert!(pending(&mut r, &s, &second).contains("has not decided yet on an earlier call"));
    for n in 3..=TOOL_SERVER_CALLS as u64 {
        write(&mut r, &s, n, "c.txt");
    }
    let why = refusal(call_of(&mut r, &s, 9, "fs.list", json!({}), 0));
    assert!(why.contains("already wait or run"), "{why}");
}

#[tokio::test]
async fn a_call_taken_back_does_not_run_and_the_next_one_does() {
    let (mut r, s) = connected();
    let first = write(&mut r, &s, 1, "a.txt");
    let second = write(&mut r, &s, 2, "b.txt");
    let third = write(&mut r, &s, 3, "c.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    // One that waits its turn, then the one that waits for the user.
    cancel(&mut r, &s, 2);
    assert!(
        answer(&mut r, &s, &second)
            .unwrap()
            .text
            .contains("cancelled this call")
    );
    cancel(&mut r, &s, 1);
    assert!(answer(&mut r, &s, &first).unwrap().failed);
    // Taken back already, or never sent.
    cancel(&mut r, &s, 1);
    cancel(&mut r, &s, 7);
    until_approving(&mut r, &task).await;
    allow(&mut r, &task);
    drive(&mut r, |r| r.core.tasks[&task].batch.is_none()).await;
    assert!(!answer(&mut r, &s, &third).unwrap().failed);
    assert!(r.root.path().join("c.txt").exists());
    assert!(!r.root.path().join("a.txt").exists());
    assert!(!r.root.path().join("b.txt").exists());
}

/// A call allowed and then taken back before the node got to it does not act.
#[tokio::test]
async fn a_call_taken_back_while_it_is_started_does_not_act() {
    let (mut r, s) = connected();
    let id = write(&mut r, &s, 1, "a.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    // Another call holds the node, so this one has not started.
    let (release, released) = channel::<()>();
    let (held, is_held) = channel();
    let gate = r.core.gate.clone();
    let other = std::thread::spawn(move || {
        let _gate = gate.lock().unwrap();
        held.send(()).unwrap();
        released.recv().unwrap();
    });
    is_held.recv().unwrap();
    allow(&mut r, &task);
    cancel(&mut r, &s, 1);
    release.send(()).unwrap();
    other.join().unwrap();
    drive(&mut r, |r| r.core.tasks[&task].batch.is_none()).await;
    assert!(answer(&mut r, &s, &id).unwrap().failed);
    assert!(!r.root.path().join("a.txt").exists());
}

/// Runs `n` calls that need no approval, one after another.
async fn listings(r: &mut Rig, s: &str, n: u32) {
    let dir = fwd(r.root.path());
    for _ in 0..n {
        let started = call_of(r, s, 100, "fs.list", json!({"path": dir}), 0);
        let Started::Call { answer, .. } = started else {
            panic!("not taken: {started:?}")
        };
        while answer.borrow().is_none() {
            let job = r.next_job().await;
            r.core.on_job(job);
        }
    }
}

#[tokio::test]
async fn forty_calls_pause_the_work_and_connecting_again_does_not_help() {
    let (mut r, s) = connected();
    listings(&mut r, &s, MAX_STEPS).await;
    let task = task_of(&mut r);
    assert_eq!(r.core.tasks[&task].state, TaskState::Paused);
    let why = refusal(call_of(&mut r, &s, 1, "fs.list", json!({}), 0));
    assert!(why.contains("Continue"), "{why}");

    // Another connection carries the count of the paused one.
    let other = session(&mut r);
    let id = write(&mut r, &other, 1, "a.txt");
    assert!(
        answer(&mut r, &other, &id)
            .unwrap()
            .text
            .contains("limit of 40 calls")
    );

    // The user's Continue starts the count of all of them again.
    r.core.resume_task(&task).unwrap();
    let third = session(&mut r);
    let id = write(&mut r, &third, 1, "b.txt");
    assert!(answer(&mut r, &third, &id).is_none());
}

#[tokio::test]
async fn steps_of_a_connection_that_ended_count_for_the_next() {
    let (mut r, s) = connected();
    listings(&mut r, &s, MAX_STEPS - 1).await;
    r.core.program_close(&s, "gone");
    let next = session(&mut r);
    listings(&mut r, &next, 1).await;
    let task = list(&mut r)[0].task.clone().unwrap();
    assert_eq!(r.core.tasks[&task].state, TaskState::Paused);
    let reason = r.core.tasks[&task].reason.clone().unwrap();
    assert!(reason.contains("counting those of programs"), "{reason}");
}

/// A call taken back was counted all the same: the one after the fortieth
/// pauses the task and does not start.
#[tokio::test]
async fn a_step_over_the_limit_is_not_started() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    cancel(&mut r, &s, 1);
    r.core.tasks.get_mut(&task).unwrap().steps = MAX_STEPS;
    let id = write(&mut r, &s, 2, "b.txt");
    let got = answer(&mut r, &s, &id).unwrap();
    assert!(got.text.contains("limit of 40 calls"), "{}", got.text);
    assert_eq!(r.core.tasks[&task].state, TaskState::Paused);
}

/// After the user stopped the work, the connection gets no more calls run.
#[tokio::test]
async fn a_stopped_connection_says_so() {
    let (mut r, s) = connected();
    let first = write(&mut r, &s, 1, "a.txt");
    let second = write(&mut r, &s, 2, "b.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    r.core.stop_task(&task).unwrap();
    for id in [first, second] {
        assert!(
            answer(&mut r, &s, &id)
                .unwrap()
                .text
                .contains("the user stopped")
        );
    }
    let why = refusal(call_of(&mut r, &s, 3, "fs.list", json!({}), 0));
    assert!(why.contains("has to connect again"), "{why}");
}

/// Only the newest answers are kept for `galamay_wait`.
#[tokio::test]
async fn old_answers_are_forgotten() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    // Each further one waits and is taken back at once.
    for n in 2..40 {
        write(&mut r, &s, n, "b.txt");
        cancel(&mut r, &s, n);
    }
    assert!(refusal(wait(&mut r, &s, "c2", 0)).contains("no call with that id"));
    assert!(answer(&mut r, &s, "c39").unwrap().failed);
    assert!(answer(&mut r, &s, "c1").is_none(), "not answered, so kept");
}

/// The results carry what a chat would read before them, and only the newest
/// typed results are kept.
#[tokio::test]
async fn results_come_with_their_notes() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    let t = r.core.tasks.get_mut(&task).unwrap();
    t.notes.push("A note first.".into());
    t.typed = vec![("x".into(), "y".into()); MAX_TYPED_RESULTS];
    allow(&mut r, &task);
    drive(&mut r, |r| r.core.tasks[&task].batch.is_none()).await;
    assert!(
        answer(&mut r, &s, "c1")
            .unwrap()
            .text
            .starts_with("A note first.\n")
    );
    assert_eq!(r.core.tasks[&task].typed.len(), MAX_TYPED_RESULTS);
    // Results of a task that is gone reach nobody and change nothing.
    r.core.program_results("t-none", &[]);
}

/// A connection that ends while a command it started still runs ends as
/// stopped, not as done.
#[tokio::test]
async fn a_connection_with_a_running_command_ends_as_stopped() {
    let (mut r, s) = connected();
    let dir = fwd(r.root.path());
    r.core.node.set_commands(&dir, true).unwrap();
    r.core.commands_on = true;
    r.core.node.set_extra_tools(ExtraTools::default()).unwrap();
    let (program, given) = if cfg!(windows) {
        ("ping", json!(["-n", "30", "127.0.0.1"]))
    } else {
        ("sleep", json!(["30"]))
    };
    let args = json!({"program": program, "args": given, "cwd": dir, "background": true});
    let Started::Call { id, .. } = call_of(&mut r, &s, 1, "proc.run", args, 0) else {
        panic!("not taken")
    };
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    allow(&mut r, &task);
    drive(&mut r, |r| r.core.tasks[&task].batch.is_none()).await;
    assert!(!answer(&mut r, &s, &id).unwrap().failed);
    let (reply, mut was) = oneshot::channel();
    r.core
        .on_program(ProgramRequest::Close { session: s, reply });
    assert!(was.try_recv().unwrap());
    assert_eq!(r.core.tasks[&task].state, TaskState::Stopped);
    assert!(list(&mut r).is_empty());
}

/// The extension cannot speak for a program.
#[tokio::test]
async fn the_extension_names_no_tab_or_task_of_a_program() {
    let (r, _) = connected();
    let tab = r.core.tabs.keys().copied().find(|t| *t < 0).unwrap();
    let parse = |v: Value| serde_json::from_value::<ExtensionMessage>(v).unwrap();
    for v in [
        json!({"type": "chat_closed", "tab": tab}),
        json!({"type": "user_message", "tab": tab, "text": "x"}),
        json!({"type": "assistant_done", "tab": tab, "chat": "c", "turn": 1, "text": "x", "complete": true}),
    ] {
        assert_eq!(r.core.of_a_program(&parse(v)), Some(ErrorCode::UnknownTab));
    }
    assert_eq!(
        r.core
            .of_a_program(&parse(json!({"type": "stop", "task": "t-none"}))),
        None
    );
}

/// A connection that goes away while its call runs: the call is told so, and
/// the end of the step finds no one to tell.
#[tokio::test]
async fn a_connection_that_ends_while_its_call_runs_is_told_so() {
    let (mut r, s) = connected();
    let id = write(&mut r, &s, 1, "a.txt");
    let task = task_of(&mut r);
    until_approving(&mut r, &task).await;
    let (release, released) = channel::<()>();
    let (held, is_held) = channel();
    let gate = r.core.gate.clone();
    let other = std::thread::spawn(move || {
        let _gate = gate.lock().unwrap();
        held.send(()).unwrap();
        released.recv().unwrap();
    });
    is_held.recv().unwrap();
    allow(&mut r, &task);
    let Started::Call { answer: got, .. } = wait(&mut r, &s, &id, 0) else {
        panic!("the call is not known")
    };
    r.core.program_close(&s, "gone");
    let said = got.borrow().clone().expect("no answer");
    assert!(said.failed);
    assert!(
        said.text.contains("ended before the call did"),
        "{}",
        said.text
    );
    release.send(()).unwrap();
    other.join().unwrap();
    drive(&mut r, |r| r.core.tasks[&task].batch.is_none()).await;
    assert!(list(&mut r).is_empty());
    assert!(!r.root.path().join("a.txt").exists());
}

/// Taking back a request that was never made leaves the calls as they are.
#[tokio::test]
async fn taking_back_an_unknown_request_changes_nothing() {
    let (mut r, s) = connected();
    write(&mut r, &s, 1, "a.txt");
    cancel(&mut r, &s, 99);
    assert_eq!(list(&mut r).len(), 1);
}

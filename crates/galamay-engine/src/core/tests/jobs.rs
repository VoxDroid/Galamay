//! The work a batch does away from the engine's loop, called as that thread
//! calls it: what it answers when a call cannot be read, was stopped, or
//! the node did not give what was asked.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use galamay_node::WatchCall;
use galamay_protocol::wire::MAX_ATTACHMENT_BYTES;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::*;
use super::edges::{answer, bypass, call, decided, results, text, with_commands};
use super::rig::{Rig, fwd};

/// What a batch of tab 1 with the calls `c0`, `c1` is given.
fn context(r: &Rig) -> (ProcCtx, UnboundedReceiver<JobMsg>) {
    let core = &r.core;
    let (tx, rx) = mpsc::unbounded_channel();
    let ctx = ProcCtx {
        hooks: core.hooks.clone(),
        workstyle: core.shared.workstyle.clone(),
        mask_secrets: true,
        todos: core.todos.clone(),
        watches: core.watches.clone(),
        now: core.now(),
        procs: core.procs.clone(),
        mcp: core.mcp.clone(),
        web: None,
        attach: core.attach.clone(),
        extras: core.extras.clone(),
        ai_attachments: true,
        can_attach: true,
        site_name: "ChatGPT".into(),
        chat: "chat1".into(),
        label: core.label_of(1),
        tab: 1,
        cards: vec!["card0".into(), "card1".into()],
        call_stops: vec![
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        ],
        batch: 1,
        tx,
        chats: core.chats.view(),
    };
    (ctx, rx)
}

fn request(id: &str, tool: &str, args: Value) -> Request {
    Request::new(id, tool, args)
}

fn write(r: &Rig, id: &str, rel: &str) -> Request {
    request(id, "fs.write", json!({"path": r.at(rel), "content": "x\n"}))
}

/// The calls the thread reported as ended, with their outcomes.
fn finished(rx: &mut UnboundedReceiver<JobMsg>) -> Vec<(usize, Outcome)> {
    let mut out = Vec::new();
    while let Ok(job) = rx.try_recv() {
        if let JobMsg::CallFinished { index, outcome, .. } = job {
            out.push((index, outcome));
        }
    }
    out
}

#[tokio::test]
async fn a_node_that_answers_for_too_few_calls_or_fails_gives_each_one_an_error() {
    let requests = [
        request("a", "fs.list", json!({})),
        request("b", "fs.list", json!({})),
    ];
    let one = error_outcome(&requests[0], "x".into());
    for (told, why) in [
        (Ok(vec![one]), "the node gave no result for this call."),
        (Err(NodeError::Invalid("no".into())), "no"),
    ] {
        let got = node_outcomes(&requests, told);
        assert_eq!(got.len(), 2);
        for (outcome, req) in got.iter().zip(&requests) {
            assert_eq!(outcome.call_id, req.id);
            assert_eq!(outcome.status, Status::Error);
            assert!(outcome.body.starts_with("Nothing was run: "), "{outcome:?}");
            assert!(outcome.body.contains(why), "{outcome:?}");
        }
    }
}

#[tokio::test]
async fn a_stopped_change_holds_back_the_change_after_it_in_the_same_group() {
    let mut r = Rig::ready();
    r.grant();
    let (ctx, mut rx) = context(&r);
    ctx.call_stops[0].store(true, Ordering::SeqCst);
    let requests = [write(&r, "c0", "a.txt"), write(&r, "c1", "b.txt")];
    let stop = AtomicBool::new(false);
    let got = run_group(
        &r.core.node,
        &r.core.gate,
        &ctx,
        "t-1",
        &[0, 1],
        &requests,
        &[],
        &stop,
    );
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 0);
    assert_eq!(got[0].1.status, Status::Blocked);
    assert_eq!(got[0].1.body, crate::hooks::STOPPED);
    // In a batch, the one left out is said to be skipped because of it.
    let items: Vec<_> = requests.iter().map(|r| (r.clone(), None)).collect();
    run_batch(
        &r.core.node,
        &r.core.gate,
        &ctx,
        "t-1",
        1,
        &items,
        std::slice::from_ref(&(0..2)),
        &[],
        &stop,
        &ctx.tx.clone(),
    );
    let ended = finished(&mut rx);
    assert_eq!(ended.len(), 2, "{ended:?}");
    assert_eq!(ended[1].1.status, Status::Skipped);
    assert_eq!(ended[1].1.skipped_after.as_deref(), Some("c0"));
    assert!(!r.root.path().join("a.txt").exists());
    assert!(!r.root.path().join("b.txt").exists());
    r.sent();
}

#[tokio::test]
async fn groups_that_name_calls_a_batch_does_not_have_run_only_those_it_has() {
    let mut r = Rig::ready();
    r.grant();
    let (ctx, mut rx) = context(&r);
    let stop = AtomicBool::new(false);
    let items = vec![(
        request("c0", "fs.list", json!({"path": fwd(r.root.path())})),
        None,
    )];
    run_batch(
        &r.core.node,
        &r.core.gate,
        &ctx,
        "t-1",
        1,
        &items,
        &[0..3, 4..5, 0..1],
        &[],
        &stop,
        &ctx.tx.clone(),
    );
    // The group past the end stops the batch there.
    let ended = finished(&mut rx);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].0, 0);
    r.sent();
}

#[tokio::test]
async fn a_call_that_cannot_be_read_when_it_runs_does_nothing_and_says_so() {
    let mut r = Rig::ready();
    r.grant();
    let (ctx, _rx) = context(&r);
    let stop = AtomicBool::new(false);
    for (tool, words) in [
        ("proc.write", "Nothing was typed."),
        ("proc.shell", "command"),
        ("proc.restart", "id"),
        ("fs.watch", "path"),
    ] {
        let req = request("c0", tool, json!({}));
        let got = run_proc_call(&r.core.node, &r.core.gate, &ctx, "t-1", 0, &req, &[], &stop);
        assert_eq!(got.status, Status::Error, "{tool}: {got:?}");
        assert!(got.body.contains(words), "{tool}: {got:?}");
    }
    assert!(r.core.procs.list().is_empty());
    r.sent();
}

#[tokio::test]
async fn a_question_about_chats_of_a_stopped_task_is_not_asked() {
    let r = Rig::ready();
    let (ctx, mut rx) = context(&r);
    let stop = AtomicBool::new(true);
    for tool in ["chat.list", "chat.answer"] {
        let req = request("c0", tool, json!({"id": "q1"}));
        let got = run_chat_call(&r.core.node, &r.core.gate, &ctx, "t-1", 0, &req, &[], &stop);
        assert_eq!(got.status, Status::Blocked, "{tool}: {got:?}");
        assert_eq!(got.body, crate::hooks::STOPPED);
    }
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn a_picture_too_large_to_attach_is_said_to_be() {
    let r = Rig::ready();
    let file = |bytes: usize| crate::attach::NewFile {
        stem: "screenshot".into(),
        mime: "image/png".into(),
        ext: None,
        bytes: vec![0; bytes],
    };
    let mut body = String::from("Picture.");
    let large = file(MAX_ATTACHMENT_BYTES as usize + 1);
    assert!(!attach_picture(
        &r.core.attach,
        "t-1",
        "card0",
        large,
        &mut body
    ));
    assert!(
        body.starts_with("Picture. It could not be attached: "),
        "{body}"
    );
    let mut body = String::from("Picture.");
    assert!(attach_picture(
        &r.core.attach,
        "t-1",
        "card0",
        file(4),
        &mut body
    ));
    assert!(
        body.contains("It is attached to this message as screenshot-"),
        "{body}"
    );
}

#[tokio::test]
async fn a_result_too_large_for_a_file_stays_in_the_message() {
    let mut r = Rig::ready();
    r.core.attach_settings.long_results_as_file = true;
    let req = request("c0", "fs.list", json!({}));
    let large = error_outcome(&req, "x".repeat(MAX_ATTACHMENT_BYTES as usize + 1));
    let large = Outcome {
        status: Status::Ok,
        ..large
    };
    let (shown, names) =
        r.core
            .long_results_to_files("t-1", &["card0".into()], std::slice::from_ref(&large));
    assert!(names.is_empty(), "{names:?}");
    assert_eq!(shown, [large]);
}

/// A call that failed gives no file to the message, whatever it read.
#[tokio::test]
async fn the_files_of_a_call_that_failed_are_dropped() {
    let mut r = Rig::ready();
    r.grant();
    let (ctx, _rx) = context(&r);
    std::fs::write(r.root.path().join("a.txt"), "x").unwrap();
    let req = request("c0", "fs.attach", json!({"path": r.at("a.txt")}));
    let got = r
        .core
        .node
        .execute("t-1", std::slice::from_ref(&req), &[])
        .unwrap()
        .remove(0);
    assert_eq!(got.status, Status::Ok, "{got:?}");
    let failed = Outcome {
        status: Status::Error,
        ..got
    };
    let after = attach_node_files(&r.core.node, &ctx, "t-1", 0, failed.clone());
    assert_eq!(after, failed);
    assert_eq!(ctx.attach.count_for("t-1", &["card0"]), 0);
    r.sent();
}

#[tokio::test]
async fn a_site_with_no_name_is_called_the_chat_site() {
    let mut r = Rig::ready();
    r.grant();
    bypass(&mut r);
    std::fs::write(r.root.path().join("a.txt"), "x").unwrap();
    let tab = r.core.tabs.get_mut(&1).unwrap();
    tab.site = None;
    tab.site_name = None;
    tab.can_attach = false;
    r.calls(
        1,
        1,
        json!([call("f1", "fs.attach", json!({"path": r.at("a.txt")}))]),
    );
    let sent = text(&mut r).await;
    assert!(
        sent.contains("The chat site has no way for Galamay to attach files"),
        "{sent}"
    );
}

#[tokio::test]
async fn a_command_and_a_watch_that_start_as_their_task_is_stopped_are_ended() {
    let mut r = with_commands();
    bypass(&mut r);
    let (program, args) = if cfg!(windows) {
        ("ping", json!(["-n", "60", "127.0.0.1"]))
    } else {
        ("sleep", json!(["60"]))
    };
    let long = json!({"program": program, "args": args, "cwd": fwd(r.root.path()),
        "background": true});
    r.calls(1, 1, json!([call("c1", "proc.run", long)]));
    results(&mut r).await;
    let running = |r: &Rig| r.core.procs.list().iter().filter(|p| p.running).count();
    assert_eq!(running(&r), 1);
    let (ctx, _rx) = context(&r);
    stop_if_told(&ctx, &AtomicBool::new(false), 1);
    assert_eq!(running(&r), 1);
    stop_if_told(&ctx, &AtomicBool::new(true), 1);
    let until = Instant::now() + Duration::from_secs(30);
    while running(&r) > 0 {
        assert!(Instant::now() < until, "the command goes on");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let watch = json!({"path": fwd(r.root.path())});
    let Ok(WatchCall::Start { path, recursive }) =
        galamay_node::parse_watch_call("fs.watch", &watch)
    else {
        panic!("not a watch");
    };
    ctx.watches
        .start(ctx.now, &ctx.chat, &ctx.label, "t-1", &path, recursive)
        .unwrap();
    drop_watches_if_told(&ctx, &AtomicBool::new(false), "t-1");
    assert_eq!(ctx.watches.list(ctx.now).len(), 1);
    drop_watches_if_told(&ctx, &AtomicBool::new(true), "t-1");
    assert!(ctx.watches.list(ctx.now).is_empty());
}

/// A call that is offered for approval keeps its plan; a window cannot be
/// chosen for one whose preview cannot be made again.
#[tokio::test]
async fn a_window_whose_preview_cannot_be_made_is_refused() {
    let mut r = Rig::ready();
    r.grant();
    r.core.extras = crate::extras::ExtraState::new(crate::extras::fakes::backends().0);
    r.core
        .node
        .set_extra_tools(galamay_protocol::extras::ExtraTools {
            screen: true,
            ..Default::default()
        })
        .unwrap();
    r.core.attach_settings.ai_attachments = true;
    let shot = call("s1", "screen.capture", json!({"target": "window"}));
    r.calls(1, 1, json!([shot]));
    r.message("approval").await;
    let task = r.open_task(1);
    let batch = r.core.tasks.get_mut(&task).unwrap().batch.as_mut().unwrap();
    batch.calls[0].plan = None;
    let shown = batch.calls[0].preview.clone();
    let name = task.clone();
    let got = answer(&mut r, |reply| Api::ChooseWindow {
        task: name,
        call_id: "s1".into(),
        window: 7,
        reply,
    });
    assert!(
        matches!(&got, Err(EngineError::Refused(w)) if w == "The preview could not be made."),
        "{got:?}"
    );
    let batch = r.core.tasks[&task].batch.as_ref().unwrap();
    assert_eq!(batch.calls[0].preview, shown);
    let _ = decided(&r, &task, "s1");
}

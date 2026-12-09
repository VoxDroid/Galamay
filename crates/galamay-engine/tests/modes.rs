//! Approval modes (section 7, "Approval modes"): which calls that need
//! approval run without asking, who may change the mode, what survives a
//! restart, and how a change meets an approval that is waiting.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode, EngineError, EngineEvent, MODE_FILE, ModeSource};
use serde_json::{Value, json};

const MODES: [ApprovalMode; 4] = [
    ApprovalMode::Manual,
    ApprovalMode::AcceptEdits,
    ApprovalMode::Auto,
    ApprovalMode::Bypass,
];

fn name(mode: ApprovalMode) -> &'static str {
    mode.as_str()
}

/// What the spec's table says, written out again here rather than read
/// from the code under test.
fn spec_allows(mode: ApprovalMode, risk: &str, tainted: bool) -> bool {
    match (mode, risk) {
        (ApprovalMode::Manual, _) => false,
        (ApprovalMode::AcceptEdits, "write") => true,
        (ApprovalMode::AcceptEdits, "overwrite") => !tainted,
        (ApprovalMode::AcceptEdits, _) => false,
        (ApprovalMode::Auto, "write" | "overwrite") => true,
        (ApprovalMode::Auto, _) => !tainted,
        (ApprovalMode::Bypass, _) => true,
    }
}

/// The call of risk `risk` for tab `tab`, with the files it needs.
fn call_for(env: &Env, risk: &str, tab: i64) -> Value {
    match risk {
        "write" => {
            json!({"id": "c", "tool": "fs.mkdir", "args": {"path": env.at(&format!("m{tab}"))}})
        }
        "overwrite" => {
            env.put(&format!("o{tab}.txt"), "old");
            json!({"id": "c", "tool": "fs.write", "args": {"path": env.at(&format!("o{tab}.txt")), "content": "new", "overwrite": true}})
        }
        _ => {
            env.put(&format!("d{tab}.txt"), "gone soon");
            json!({"id": "c", "tool": "fs.delete", "args": {"path": env.at(&format!("d{tab}.txt"))}})
        }
    }
}

/// The first `approval` or `send_text` for `tab`.
async fn asked_or_ran(c: &mut Client, tab: i64) -> Value {
    c.expect("approval or results", |v| {
        (v["type"] == "approval" || v["type"] == "send_text") && v["tab"] == tab
    })
    .await
}

/// The newest card for `call` in `tab`'s task among what came so far.
async fn card_in(c: &mut Client, task: &str, call: &str, status: &str) -> Value {
    let found = c
        .expect(&format!("card {call} {status}"), |v| {
            v["type"] == "cards"
                && v["task"] == task
                && v["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|c| c["call_id"] == call && c["status"] == status)
        })
        .await;
    found["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["call_id"] == call && c["status"] == status)
        .unwrap()
        .clone()
}

/// The card of `call` once the mode decided it.
async fn mode_card(c: &mut Client, task: &str, call: &str) -> Value {
    let found = c
        .expect(&format!("card {call} allowed by the mode"), |v| {
            v["type"] == "cards"
                && v["task"] == task
                && v["cards"].as_array().unwrap().iter().any(|c| {
                    c["call_id"] == call
                        && c["status"] == "waiting"
                        && c.get("allowed_by_mode").is_some()
                })
        })
        .await;
    found["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["call_id"] == call)
        .unwrap()
        .clone()
}

/// Every cell of mode x risk x tainted, through the whole harness: a call
/// the mode allows runs without an approval and its card names the mode;
/// any other call is offered for approval as in manual.
#[tokio::test]
async fn every_cell_of_the_mode_table() {
    for mode in MODES {
        let mut env = Env::new().await;
        env.grant(Access::ReadWrite).await;
        env.put("note.txt", "some file content");
        assert_eq!(env.engine().set_mode(mode).await.unwrap(), mode);
        let mut c = env.session().await;
        let mut tab = 0;
        for risk in ["write", "overwrite", "delete"] {
            for tainted in [false, true] {
                tab += 1;
                c.chat_ready(tab).await;
                let mut calls = Vec::new();
                if tainted {
                    calls.push(
                        json!({"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}}),
                    );
                }
                calls.push(call_for(&env, risk, tab));
                c.calls(tab, 1, json!(calls)).await;
                let got = asked_or_ran(&mut c, tab).await;
                let cell = format!("{mode:?} {risk} tainted={tainted}");
                if spec_allows(mode, risk, tainted) {
                    assert_eq!(got["type"], "send_text", "{cell}: {got}");
                    let text = got["text"].as_str().unwrap();
                    assert_eq!(status_of(text, "c"), "ok", "{cell}: {text}");
                    let task = got["task"].as_str().unwrap().to_owned();
                    let card = card_in(&mut c, &task, "c", "done").await;
                    assert_eq!(card["allowed_by_mode"], name(mode), "{cell}: {card}");
                    c.deliver(&got).await;
                } else {
                    assert_eq!(got["type"], "approval", "{cell}: {got}");
                    let ids: Vec<&str> = got["calls"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| x["call_id"].as_str().unwrap())
                        .collect();
                    assert_eq!(ids, ["c"], "{cell}");
                    assert_eq!(got["calls"][0]["risk"], risk, "{cell}");
                    let task = got["task"].as_str().unwrap().to_owned();
                    let card = card_in(&mut c, &task, "c", "needs_approval").await;
                    assert!(card.get("allowed_by_mode").is_none(), "{cell}: {card}");
                    // Leave nothing waiting for the next cell's checks.
                    c.decide(&task, &["c"], false, "once").await;
                    let st = c.send_text(tab).await;
                    assert_eq!(status_of(st["text"].as_str().unwrap(), "c"), "denied");
                    c.deliver(&st).await;
                }
            }
        }
        env.stop().await;
    }
}

/// A call a remembered grant already allows runs as before and is not
/// marked as allowed by the mode.
#[tokio::test]
async fn a_call_allowed_without_the_mode_is_not_marked_with_it() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
        )
        .await;
    let task = st["task"].as_str().unwrap().to_owned();
    let card = card_in(&mut c, &task, "l", "done").await;
    assert!(card.get("allowed_by_mode").is_none(), "{card}");
    env.stop().await;
}

#[tokio::test]
async fn the_extension_can_only_lower_the_mode() {
    let mut env = Env::new().await;
    let mut c = env.session().await;
    c.after_welcome().await;

    // From manual nothing is lower.
    for higher in ["accept_edits", "auto", "bypass"] {
        let id = c.set_mode(higher).await;
        let e = c.error("mode_refused").await;
        assert_eq!(e["re"], id.as_str());
        assert!(
            e["message"].as_str().unwrap().contains("still Manual"),
            "{e}"
        );
    }
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    // Asking for the mode in force is answered with it, and changes nothing.
    let id = c.set_mode("manual").await;
    let m = c.expect_type("mode").await;
    assert_eq!(
        (m["re"].as_str(), m["mode"].as_str()),
        (Some(id.as_str()), Some("manual"))
    );

    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let m = c.expect_type("mode").await;
    assert_eq!(m["mode"], "bypass");
    assert!(m.get("re").is_none(), "{m}");
    env.event(|e| {
        matches!(
            e,
            EngineEvent::ModeChanged {
                by: ModeSource::App,
                ..
            }
        )
    })
    .await;

    // Each step down is allowed, and each step back up is refused.
    for (down, up) in [
        ("auto", "bypass"),
        ("accept_edits", "auto"),
        ("manual", "accept_edits"),
    ] {
        let id = c.set_mode(down).await;
        let m = c.expect_type("mode").await;
        assert_eq!(m["re"], id.as_str());
        assert_eq!(m["mode"], down);
        let ev = env
            .event(|e| matches!(e, EngineEvent::ModeChanged { .. }))
            .await;
        let EngineEvent::ModeChanged { mode, by, .. } = ev else {
            unreachable!()
        };
        assert_eq!((name(mode), by), (down, ModeSource::Extension));
        let id = c.set_mode(up).await;
        let e = c.error("mode_refused").await;
        assert_eq!(e["re"], id.as_str());
        assert_eq!(name(env.engine().mode().await.unwrap()), down);
    }
    // A mode that does not exist is a malformed message.
    let id = c.set_mode("everything").await;
    let e = c.error("bad_message").await;
    assert_eq!(e["re"], id.as_str());
    assert!(c.closed.is_none());
    env.stop().await;
}

#[tokio::test]
async fn the_mode_comes_first_after_welcome_and_on_every_change() {
    let mut env = Env::new().await;
    env.pair().await;
    let token = env.token.unwrap();
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c.hello(env.port(), &token).await.unwrap();
    let (mode, _, _) = c.after_welcome_with_mode().await;
    assert_eq!(mode["mode"], "manual");
    assert!(mode.get("re").is_none(), "{mode}");

    for m in ["auto", "accept_edits", "bypass"] {
        let set: ApprovalMode = serde_json::from_value(json!(m)).unwrap();
        env.engine().set_mode(set).await.unwrap();
        let got = c.expect_type("mode").await;
        assert_eq!(got["mode"], m);
        let EngineEvent::ModeChanged { mode, by, .. } = env
            .event(|e| matches!(e, EngineEvent::ModeChanged { .. }))
            .await
        else {
            unreachable!()
        };
        assert_eq!((mode, by), (set, ModeSource::App));
        assert_eq!(env.engine().status().await.unwrap().mode, set);
    }
    // Setting the mode in force sends nothing.
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    c.none_of("mode").await;

    c.close().await;
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    c.hello(env.port(), &token).await.unwrap();
    let (mode, _, _) = c.after_welcome_with_mode().await;
    assert_eq!(mode["mode"], "bypass");
    env.stop().await;
}

#[tokio::test]
async fn manual_accept_edits_and_auto_survive_a_restart_and_bypass_never_does() {
    let mut env = Env::new().await;
    for mode in [
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
        ApprovalMode::Manual,
    ] {
        env.engine().set_mode(mode).await.unwrap();
        env.restart().await;
        assert_eq!(env.engine().mode().await.unwrap(), mode);
        assert!(env.engine().start_warnings().is_empty());
    }
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.restart().await;
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    // Straight from manual too.
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.restart().await;
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    env.stop().await;
}

#[tokio::test]
async fn an_unusable_mode_record_starts_the_engine_in_manual_with_a_warning() {
    let mut env = Env::new().await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    for body in [
        "{not json",
        r#"{"version":1,"mode":"bypass"}"#,
        r#"{"version":1,"mode":"all"}"#,
    ] {
        if let Some(e) = env.engine.take() {
            e.stop().await;
        }
        std::fs::write(env.data.path().join(MODE_FILE), body).unwrap();
        env.restart().await;
        assert_eq!(
            env.engine().mode().await.unwrap(),
            ApprovalMode::Manual,
            "{body}"
        );
        let w = env.engine().start_warnings().join("\n");
        assert!(w.contains("starts in Manual"), "{body}: {w}");
    }
    env.stop().await;
}

/// Raising the mode decides, as allowed, each waiting call the new mode
/// allows; the rest keep waiting, on both surfaces.
#[tokio::test]
async fn raising_the_mode_runs_the_waiting_calls_it_allows() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("d.txt", "x");
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    assert_eq!(a["calls"].as_array().unwrap().len(), 2);
    env.event(|e| matches!(e, EngineEvent::ApprovalPending { .. }))
        .await;

    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    // The extension is told the new mode, the call it decided, and what
    // still waits.
    c.expect("mode accept_edits", |v| {
        v["type"] == "mode" && v["mode"] == "accept_edits"
    })
    .await;
    let card = mode_card(&mut c, &task, "c1").await;
    assert_eq!(card["allowed_by_mode"], "accept_edits");
    assert_eq!(
        card["detail"]["text"],
        "Allowed without asking: the approval mode is Accept edits."
    );
    let again = c.approval(1).await;
    let ids: Vec<&str> = again["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["c2"]);
    let EngineEvent::ApprovalPending { calls, .. } = env
        .event(|e| matches!(e, EngineEvent::ApprovalPending { .. }))
        .await
    else {
        unreachable!()
    };
    assert!(calls.len() == 1 && calls[0].call_id == "c2");
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending[0].calls.len(), 1);
    // The mode answered c1: the user can no longer.
    let id = c.decide(&task, &["c1"], false, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], id.as_str());
    assert!(!env.path("A").exists());

    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "c1"), "ok", "{text}");
    assert_eq!(status_of(text, "c2"), "ok", "{text}");
    assert!(env.path("A").is_dir());
    env.stop().await;
}

#[tokio::test]
async fn raising_the_mode_past_every_waiting_call_runs_the_batch() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("d.txt", "x");
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    c.approval(1).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    env.event(|e| matches!(e, EngineEvent::ApprovalClosed { .. }))
        .await;
    c.task_state("running").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "c1"), "ok", "{text}");
    assert_eq!(status_of(text, "c2"), "ok", "{text}");
    assert!(!env.path("d.txt").exists());
    env.stop().await;
}

/// L1: lowering takes back what the mode decided in a batch that has not
/// started running. Each such call is offered again: its card goes back to
/// `needs_approval` without `allowed_by_mode`, then the approval comes again
/// with it, right after the `mode` message. A user decision for it that came
/// before the lowering was `not_waiting`; one after it decides it.
#[tokio::test]
async fn lowering_the_mode_offers_again_what_the_mode_had_allowed() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("d.txt", "x");
    let mut c = env.ready(1).await;
    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    let ids = |a: &Value| -> Vec<String> {
        a["calls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["call_id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids(&a), ["c2"]);
    // Too early: the mode decided c1.
    let early = c.decide(&task, &["c1"], true, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], early.as_str());

    c.inbox.clear();
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    // mode, then the card, then the approval.
    let mode_at = c
        .position(|v| v["type"] == "mode" && v["mode"] == "manual")
        .await;
    let card_at = c
        .position(|v| {
            v["type"] == "cards"
                && v["cards"].as_array().unwrap().iter().any(|x| {
                    x["call_id"] == "c1"
                        && x["status"] == "needs_approval"
                        && x.get("allowed_by_mode").is_none()
                })
        })
        .await;
    let approval_at = c.position(|v| v["type"] == "approval").await;
    assert!(mode_at < card_at && card_at < approval_at, "{:?}", c.inbox);
    let again = c.inbox[approval_at].clone();
    assert_eq!(ids(&again), ["c1", "c2"], "{again}");
    assert!(!env.path("A").exists());

    c.decide(&task, &["c1"], false, "once").await;
    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "c1"), "denied", "{text}");
    assert!(!env.path("A").exists());
    env.stop().await;
}

/// A lowering keeps what the new mode still allows, marked with the new
/// mode; the user's own decisions are never taken back.
#[tokio::test]
async fn lowering_keeps_what_the_new_mode_allows_and_every_user_decision() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("o.txt", "old");
    env.put("note.txt", "content");
    env.put("d.txt", "x");
    let mut c = env.ready(1).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    // Tainted: in auto the mkdir and the overwrite run, the delete asks.
    c.calls(
        1,
        1,
        json!([
            {"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}},
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.write", "args": {"path": env.at("o.txt"), "content": "new", "overwrite": true}},
            {"id": "c3", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
            {"id": "c4", "tool": "fs.mkdir", "args": {"path": env.at("B")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    assert_eq!(a["calls"].as_array().unwrap().len(), 1, "{a}");
    c.inbox.clear();
    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    // c1 stays allowed, now by accept_edits; the tainted overwrite asks.
    let cards = c
        .expect("the cards of the lowering", |v| v["type"] == "cards")
        .await;
    let card = |id: &str| {
        cards["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["call_id"] == id)
            .cloned()
    };
    assert_eq!(card("c1").unwrap()["allowed_by_mode"], "accept_edits");
    assert_eq!(card("c2").unwrap()["status"], "needs_approval");
    let again = c.approval(1).await;
    assert_eq!(again["calls"].as_array().unwrap().len(), 2, "{again}");
    // The user allows c2; once that is handled, the approval left holds
    // only the delete. Then the mode goes to manual: c1 and c4 are offered
    // again, the user's c2 stays decided.
    c.decide(&task, &["c2"], true, "once").await;
    let left = c
        .expect("the approval left", |v| {
            v["type"] == "approval" && v["calls"].as_array().is_some_and(|a| a.len() == 1)
        })
        .await;
    assert_eq!(left["calls"][0]["call_id"], "c3");
    c.inbox.clear();
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    let last = c.approval(1).await;
    let ids: Vec<&str> = last["calls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["call_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["c1", "c3", "c4"], "{last}");
    c.decide(&task, &["c1", "c3", "c4"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    for id in ["c1", "c2", "c3", "c4"] {
        assert_eq!(status_of(text, id), "ok", "{id}: {text}");
    }
    env.stop().await;
}

/// A mixed batch in each of two tabs: one raise decides, across both, the
/// calls the new mode allows and only those.
#[tokio::test]
async fn a_raise_decides_across_two_tabs_only_what_it_allows() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("d1.txt", "x");
    env.put("d2.txt", "x");
    env.put("note.txt", "content");
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.chat_ready(2).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d1.txt")}},
        ]),
    )
    .await;
    let a1 = c.approval(1).await;
    c.calls(
        2,
        1,
        json!([
            {"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}},
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("B")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d2.txt")}},
        ]),
    )
    .await;
    let a2 = c.approval(2).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    // Tab 1 is untainted: auto allows its delete too, so it runs.
    let st1 = c.send_text(1).await;
    let t1 = st1["text"].as_str().unwrap();
    assert_eq!(status_of(t1, "c1"), "ok", "{t1}");
    assert_eq!(status_of(t1, "c2"), "ok", "{t1}");
    // Tab 2 is tainted: its delete still waits, alone.
    let left = env.engine().pending_approvals().await.unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].task, a2["task"].as_str().unwrap());
    let ids: Vec<&str> = left[0].calls.iter().map(|p| p.call_id.as_str()).collect();
    assert_eq!(ids, ["c2"]);
    // Its mkdir is decided by the mode but waits with its batch.
    mode_card(&mut c, a2["task"].as_str().unwrap(), "c1").await;
    assert!(!env.path("B").exists());
    assert!(env.path("d2.txt").exists());
    let _ = a1;
    env.stop().await;
}

/// A deny that came first is final: a raise later never lets that call run.
#[tokio::test]
async fn a_denial_made_before_a_raise_stays_final() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("o.txt", "old");
    env.put("d.txt", "keep");
    let before = snapshot(env.root.path());
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.write", "args": {"path": env.at("o.txt"), "content": "new", "overwrite": true}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c1"], false, "once").await;
    c.sync().await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "c1"), "denied", "{text}");
    assert_eq!(status_of(text, "c2"), "skipped", "{text}");
    assert_eq!(snapshot(env.root.path()), before);
    env.stop().await;
}

/// A decision and a raise sent at the same moment: whichever the engine
/// handles first decides the call, and the other decides nothing. The call
/// runs at most once, and only if the decision was not a deny that was
/// accepted.
#[tokio::test]
async fn a_decision_racing_a_raise_is_decided_exactly_once() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    let (mut denied_first, mut mode_first) = (0, 0);
    for turn in 1..=12u64 {
        env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
        let folder = format!("F{turn}");
        c.calls(
            1,
            turn,
            json!([{"id": "c", "tool": "fs.mkdir", "args": {"path": env.at(&folder)}}]),
        )
        .await;
        let a = c.approval(1).await;
        let task = a["task"].as_str().unwrap().to_owned();
        let preview = a["calls"][0]["preview"].as_str().unwrap().to_owned();
        let decision = json!({"type": "decision", "task": task,
            "calls": [{"call_id": "c", "preview": preview}], "allow": false, "remember": "once"});
        let engine = env.engine.as_ref().unwrap();
        // The app's call reaches the engine sooner than a frame does, so it
        // is held back by a few milliseconds on some turns to let either
        // side come first.
        let hold = std::time::Duration::from_millis(turn % 4 * 3);
        let raise = async {
            if !hold.is_zero() {
                tokio::time::sleep(hold).await;
            }
            engine.set_mode(ApprovalMode::Bypass).await
        };
        let (id, set) = tokio::join!(c.send(decision), raise);
        assert_eq!(set.unwrap(), ApprovalMode::Bypass);
        let st = c.send_text(1).await;
        let status = status_of(st["text"].as_str().unwrap(), "c");
        c.sync().await;
        let refused = c
            .quiet(QUIET)
            .await
            .into_iter()
            .any(|m| m["type"] == "error" && m["re"] == id.as_str());
        match status.as_str() {
            // The deny came first and was accepted; the raise found
            // nothing waiting.
            "denied" => {
                assert!(!refused);
                assert!(!env.path(&folder).exists());
                denied_first += 1;
            }
            // The raise came first; the deny was refused as not waiting.
            "ok" => {
                assert!(refused, "turn {turn}: the deny was not refused");
                assert!(env.path(&folder).is_dir());
                mode_first += 1;
            }
            other => panic!("turn {turn}: {other}"),
        }
        c.deliver(&st).await;
    }
    assert_eq!(denied_first + mode_first, 12);
    env.stop().await;
}

/// The decision made by a raise that came first: the user's later deny is
/// refused as `not_waiting`, and the call runs once.
#[tokio::test]
async fn a_deny_after_a_raise_decided_the_call_is_not_waiting() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let id = c.decide(&task, &["c"], false, "once").await;
    let e = c.error("not_waiting").await;
    assert_eq!(e["re"], id.as_str());
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "c"), "ok");
    // The desktop app is refused the same way.
    let call: galamay_engine::DecidedCall =
        serde_json::from_value(json!({"call_id": "c", "preview": a["calls"][0]["preview"]}))
            .unwrap();
    let r = env
        .engine()
        .decide(&task, vec![call], false, galamay_engine::Remember::Once)
        .await;
    assert!(matches!(r, Err(EngineError::Refused(_))), "{r:?}");
    assert!(env.path("A").is_dir());
    env.stop().await;
}

/// No mode lets a blocked call run: outside every granted folder, in a
/// read-only folder, or on a protected path.
#[tokio::test]
async fn bypass_never_runs_a_blocked_call() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let outside = tempfile::tempdir().unwrap();
    let ro = tempfile::tempdir().unwrap();
    env.engine()
        .add_scope(&fwd(ro.path()), Access::Read)
        .await
        .unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let cases = [
        json!({"id": "c", "tool": "fs.mkdir", "args": {"path": format!("{}/X", fwd(outside.path()))}}),
        json!({"id": "c", "tool": "fs.mkdir", "args": {"path": format!("{}/X", fwd(ro.path()))}}),
        json!({"id": "c", "tool": "fs.write", "args": {"path": env.at(".env"), "content": "SECRET=1"}}),
    ];
    for (turn, call) in cases.into_iter().enumerate() {
        let st = c.step(1, turn as u64 + 1, json!([call])).await;
        let text = st["text"].as_str().unwrap();
        assert_eq!(status_of(text, "c"), "blocked", "{text}");
    }
    assert!(!outside.path().join("X").exists());
    assert!(!ro.path().join("X").exists());
    assert!(!env.path(".env").exists());
    env.stop().await;
}

/// Calls run by the mode are journaled like any other and undo puts
/// everything back.
#[tokio::test]
async fn undo_reverses_calls_run_by_the_mode() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("o.txt", "old");
    env.put("d.txt", "keep me");
    let before = snapshot(env.root.path());
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
                {"id": "c2", "tool": "fs.write", "args": {"path": env.at("o.txt"), "content": "new", "overwrite": true}},
                {"id": "c3", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    for id in ["c1", "c2", "c3"] {
        assert_eq!(status_of(text, id), "ok", "{text}");
    }
    assert_ne!(snapshot(env.root.path()), before);
    let task = st["task"].as_str().unwrap().to_owned();
    let report = env.engine().undo(&task, None).await.unwrap();
    assert_eq!(report.restored, 3, "{report:?}");
    assert_eq!(snapshot(env.root.path()), before);
    env.stop().await;
}

/// Keeps the record from being replaced or removed while the guard lives:
/// on Windows a handle that does not share deletion, elsewhere a data
/// folder that cannot be written.
struct Pinned {
    #[cfg(windows)]
    _f: std::fs::File,
    #[cfg(not(windows))]
    dir: std::path::PathBuf,
}

fn pin(record: &std::path::Path) -> Pinned {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        Pinned {
            _f: std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(record)
                .unwrap(),
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = record.parent().unwrap().to_path_buf();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        Pinned { dir }
    }
}

#[cfg(not(windows))]
impl Drop for Pinned {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
    }
}

/// A higher mode that cannot be saved is not set; a lower one is set
/// anyway, and a restart never comes back higher than it.
#[tokio::test]
async fn a_mode_that_cannot_be_saved() {
    let mut env = Env::new().await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    // A folder in the record's place: nothing can be written there, and it
    // is no usable record, so a restart starts in Manual anyway.
    let record = env.data.path().join(MODE_FILE);
    std::fs::remove_file(&record).unwrap();
    std::fs::create_dir(&record).unwrap();
    std::fs::write(record.join("x"), "x").unwrap();
    let r = env.engine().set_mode(ApprovalMode::Bypass).await;
    // Bypass keeps `manual` on disk, which cannot be written: refused.
    assert!(matches!(r, Err(EngineError::Refused(_))), "{r:?}");
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Auto);

    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    let EngineEvent::Warning { message } = env
        .event(|e| matches!(e, EngineEvent::Warning { .. }))
        .await
    else {
        unreachable!()
    };
    assert!(message.contains("starts in Manual"), "{message}");
    assert_eq!(
        env.engine().mode().await.unwrap(),
        ApprovalMode::AcceptEdits
    );
    env.restart().await;
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    std::fs::remove_dir_all(&record).unwrap();

    // A record that can be neither written nor removed: the lower mode is
    // still set, and the warning says a restart may bring back the old one.
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let pinned = pin(&record);
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    let EngineEvent::Warning { message } = env
        .event(|e| matches!(e, EngineEvent::Warning { .. }))
        .await
    else {
        unreachable!()
    };
    assert!(message.contains("may start in Auto"), "{message}");
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    drop(pinned);
    let leftovers: Vec<_> = std::fs::read_dir(env.data.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    env.stop().await;
}

/// M1: the extension may lower the mode, but what a restart starts in is
/// never above what the app itself last kept.
#[tokio::test]
async fn a_lowering_by_the_extension_never_raises_the_mode_a_restart_starts_in() {
    use ApprovalMode::*;
    for (app, ext, after) in [
        (Bypass, Auto, Manual),
        (Bypass, AcceptEdits, Manual),
        (Bypass, Manual, Manual),
        (Auto, AcceptEdits, AcceptEdits),
    ] {
        let mut env = Env::new().await;
        env.engine().set_mode(app).await.unwrap();
        let mut c = env.session().await;
        c.set_mode(ext.as_str()).await;
        c.expect("the lowered mode", |v| {
            v["type"] == "mode" && v["mode"] == ext.as_str()
        })
        .await;
        assert_eq!(env.engine().mode().await.unwrap(), ext, "{app:?} {ext:?}");
        drop(c);
        env.restart().await;
        assert_eq!(
            env.engine().mode().await.unwrap(),
            after,
            "{app:?} then the extension {ext:?}"
        );
        assert!(env.engine().start_warnings().is_empty());
        env.stop().await;
    }
}

/// L4: after an unusable record, choosing the mode the engine is already
/// in writes the record, so the warning does not come back.
#[tokio::test]
async fn choosing_manual_after_an_unusable_record_rewrites_it() {
    let mut env = Env::new().await;
    if let Some(e) = env.engine.take() {
        e.stop().await;
    }
    std::fs::write(env.data.path().join(MODE_FILE), "{not json").unwrap();
    env.restart().await;
    assert!(!env.engine().start_warnings().is_empty());
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    assert_eq!(
        env.engine().set_mode(ApprovalMode::Manual).await.unwrap(),
        ApprovalMode::Manual
    );
    env.restart().await;
    assert!(
        env.engine().start_warnings().is_empty(),
        "{:?}",
        env.engine().start_warnings()
    );
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    env.stop().await;
}

/// The count the app shows before a raise is what the raise does, counted
/// over every task with an approval open; counting changes nothing.
#[tokio::test]
async fn the_count_before_a_raise_is_what_the_raise_decides() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("o.txt", "old");
    env.put("d.txt", "x");
    env.put("note.txt", "content");
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.chat_ready(2).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.write", "args": {"path": env.at("o.txt"), "content": "new", "overwrite": true}},
            {"id": "c3", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    c.approval(1).await;
    // A tainted task: its overwrite asks in accept_edits, its delete in auto.
    c.calls(
        2,
        1,
        json!([
            {"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}},
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("B")}},
            {"id": "c2", "tool": "fs.write", "args": {"path": env.at("o.txt"), "content": "newer", "overwrite": true}},
        ]),
    )
    .await;
    c.approval(2).await;
    let engine = env.engine();
    let waiting =
        |p: &[galamay_engine::PendingApproval]| -> usize { p.iter().map(|a| a.calls.len()).sum() };
    assert_eq!(waiting(&engine.pending_approvals().await.unwrap()), 5);
    let counts: Vec<usize> = {
        let mut v = Vec::new();
        for m in MODES {
            v.push(engine.would_run_without_asking(m).await.unwrap());
        }
        v
    };
    // manual 0; accept_edits: c1, c2 of task 1 and c1 of task 2; auto: all
    // but nothing tainted is deleted here, so all five; bypass five.
    assert_eq!(counts, [0, 3, 5, 5]);
    assert_eq!(waiting(&engine.pending_approvals().await.unwrap()), 5);
    assert_eq!(engine.mode().await.unwrap(), ApprovalMode::Manual);

    engine.set_mode(ApprovalMode::AcceptEdits).await.unwrap();
    assert_eq!(waiting(&engine.pending_approvals().await.unwrap()), 5 - 3);
    // At or below the mode in force: nothing more to run.
    assert_eq!(
        engine
            .would_run_without_asking(ApprovalMode::AcceptEdits)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        engine
            .would_run_without_asking(ApprovalMode::Manual)
            .await
            .unwrap(),
        0
    );
    let left = engine
        .would_run_without_asking(ApprovalMode::Auto)
        .await
        .unwrap();
    assert_eq!(left, 2);
    engine.set_mode(ApprovalMode::Auto).await.unwrap();
    assert_eq!(waiting(&engine.pending_approvals().await.unwrap()), 0);
    env.stop().await;
}

/// Moving a whole folder counts as a delete for the approval mode: it asks
/// in manual and accept_edits, runs in auto unless the task is tainted, and
/// runs in bypass. Moving a file counts as creating something.
#[tokio::test]
async fn moving_a_folder_counts_as_a_delete_for_the_mode() {
    for mode in MODES {
        let mut env = Env::new().await;
        env.grant(Access::ReadWrite).await;
        env.put("note.txt", "content");
        env.engine().set_mode(mode).await.unwrap();
        let mut c = env.session().await;
        let mut tab = 0;
        for (what, tainted) in [
            ("folder", false),
            ("folder", true),
            ("file", false),
            ("file", true),
        ] {
            tab += 1;
            c.chat_ready(tab).await;
            let from = format!("{what}{tab}");
            if what == "folder" {
                env.put(&format!("{from}/inside.txt"), "x");
            } else {
                env.put(&from, "x");
            }
            let mut calls = Vec::new();
            if tainted {
                calls.push(
                    json!({"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}}),
                );
            }
            calls.push(json!({"id": "c", "tool": "fs.move", "args": {"from": env.at(&from), "to": env.at(&format!("{from}-moved"))}}));
            c.calls(tab, 1, json!(calls)).await;
            let got = asked_or_ran(&mut c, tab).await;
            let risk = if what == "folder" { "delete" } else { "write" };
            let cell = format!("{mode:?} {what} tainted={tainted}");
            if spec_allows(mode, risk, tainted) {
                assert_eq!(got["type"], "send_text", "{cell}: {got}");
                assert_eq!(
                    status_of(got["text"].as_str().unwrap(), "c"),
                    "ok",
                    "{cell}"
                );
                c.deliver(&got).await;
            } else {
                assert_eq!(got["type"], "approval", "{cell}: {got}");
                // The preview itself still says `write`: the wire is unchanged.
                assert_eq!(got["calls"][0]["risk"], "write", "{cell}");
                let task = got["task"].as_str().unwrap().to_owned();
                c.decide(&task, &["c"], false, "once").await;
                let st = c.send_text(tab).await;
                c.deliver(&st).await;
            }
        }
        env.stop().await;
    }
}

/// A folder move cannot be allowed for the rest of the task: such a
/// decision decides nothing.
#[tokio::test]
async fn a_folder_move_cannot_be_allowed_for_the_rest_of_the_task() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("F/a.txt", "x");
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c", "tool": "fs.move", "args": {"from": env.at("F"), "to": env.at("G")}}]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    assert!(a["calls"][0]["contents"].is_object(), "{a}");
    let id = c.decide(&task, &["c"], true, "task").await;
    let e = c.error("bad_message").await;
    assert_eq!(e["re"], id.as_str());
    assert!(
        e["message"]
            .as_str()
            .unwrap()
            .contains("moves a whole folder"),
        "{e}"
    );
    assert!(env.path("F").is_dir());
    c.decide(&task, &["c"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "c"), "ok");
    env.stop().await;
}

/// L2: a user message that comes before a batch starts running cancels it,
/// whatever the mode decided: here every call was allowed by the mode, so
/// nothing was offered.
#[tokio::test]
async fn the_user_speaking_while_a_batch_is_planned_cancels_it_in_any_mode() {
    use galamay_engine::Limits;
    use galamay_node::{Checkpoint, NodeOptions};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    let (reached_tx, reached_rx) = mpsc::channel::<()>();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let reached = Mutex::new(reached_tx);
    let release = Mutex::new(release_rx);
    let once = AtomicBool::new(false);
    let opts = NodeOptions {
        checkpoint: Some(Arc::new(move |cp: Checkpoint| {
            if cp == Checkpoint::Planned && !once.swap(true, Ordering::SeqCst) {
                let _ = reached.lock().unwrap().send(());
                let _ = release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(30));
            }
        })),
        ..NodeOptions::default()
    };
    let mut env = Env::with(opts, Limits::default()).await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    tokio::task::spawn_blocking(move || reached_rx.recv_timeout(Duration::from_secs(30)))
        .await
        .unwrap()
        .unwrap();
    c.user(1, "wait, not that").await;
    // Answered only once everything sent before it was handled.
    let id = c.set_mode("auto").await;
    c.expect("the mode answer", |v| {
        v["type"] == "mode" && v["re"] == id.as_str()
    })
    .await;
    release_tx.send(()).unwrap();
    let card = c
        .expect("c1 cancelled", |v| {
            v["type"] == "cards"
                && v["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x["call_id"] == "c1" && x["status"] == "denied")
        })
        .await;
    assert!(
        card.to_string().contains("came before these calls ran"),
        "{card}"
    );
    let rest = c.quiet(std::time::Duration::from_millis(300)).await;
    assert!(
        !rest.iter().any(|v| v["type"] == "send_text"),
        "no results are sent: {rest:?}"
    );
    assert!(!env.path("A").exists());
    env.stop().await;
}

/// L3: History says who let each change run, the same after a restart: the
/// user, or the mode that allowed it.
#[tokio::test]
async fn the_journal_says_who_allowed_each_change_across_a_restart() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("d.txt", "x");
    let mut c = env.ready(1).await;
    env.engine()
        .set_mode(ApprovalMode::AcceptEdits)
        .await
        .unwrap();
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}},
            {"id": "c2", "tool": "fs.delete", "args": {"path": env.at("d.txt")}},
        ]),
    )
    .await;
    let a = c.approval(1).await;
    let task = a["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "c2"), "ok");
    let before = serde_json::to_value(env.engine().journal(&task).await.unwrap()).unwrap();
    assert_eq!(
        before[0]["allowed_by"],
        json!({"by": "mode", "mode": "accept_edits"}),
        "{before}"
    );
    assert_eq!(before[1]["allowed_by"], json!({"by": "user"}), "{before}");
    drop(c);
    env.restart().await;
    let after = serde_json::to_value(env.engine().journal(&task).await.unwrap()).unwrap();
    assert_eq!(after, before);
    env.stop().await;
}

/// M2: in a task that has read file content, Accept edits and Auto ask
/// before a change into an auto-run place (git hooks, editor tasks, test
/// and build configuration, scripts); Bypass does not. Before any read,
/// such a change follows the table like any other.
#[tokio::test]
async fn a_tainted_change_into_an_auto_run_place_asks_except_in_bypass() {
    let places = [
        ".git/hooks/pre-commit",
        "conftest.py",
        ".vscode/tasks.json",
        "Directory.Build.props",
        "tools/run.ps1",
    ];
    for mode in [
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
        ApprovalMode::Bypass,
    ] {
        for tainted in [false, true] {
            let mut env = Env::new().await;
            env.grant(Access::ReadWrite).await;
            env.put("note.txt", "content");
            env.put("package.json", "{}");
            env.put("tools/keep.txt", "x");
            env.put(".git/hooks/keep.txt", "x");
            env.put(".vscode/keep.txt", "x");
            env.engine().set_mode(mode).await.unwrap();
            let mut c = env.ready(1).await;
            let mut calls = Vec::new();
            if tainted {
                calls.push(
                    json!({"id": "r", "tool": "fs.read", "args": {"path": env.at("note.txt")}}),
                );
            }
            for (i, p) in places.iter().enumerate() {
                calls.push(json!({"id": format!("w{i}"), "tool": "fs.write", "args": {"path": env.at(p), "content": "x"}}));
            }
            // In Auto, a tainted overwrite of an auto-run file asks too.
            calls.push(json!({"id": "o", "tool": "fs.write", "args": {"path": env.at("package.json"), "content": "{\"scripts\":{}}", "overwrite": true}}));
            c.calls(1, 1, json!(calls)).await;
            let got = asked_or_ran(&mut c, 1).await;
            let cell = format!("{mode:?} tainted={tainted}");
            let asks_all = tainted && mode != ApprovalMode::Bypass;
            if asks_all {
                assert_eq!(got["type"], "approval", "{cell}: {got}");
                let n = got["calls"].as_array().unwrap().len();
                assert_eq!(n, places.len() + 1, "{cell}: {got}");
                let reason = got["calls"][1]["reason"].as_str().unwrap();
                assert!(reason.contains("conftest.py"), "{cell}: {reason}");
                assert!(reason.contains("except Bypass"), "{cell}: {reason}");
            } else {
                // Untainted, or Bypass: the table decides, and every cell of
                // it lets these run.
                assert_eq!(got["type"], "send_text", "{cell}: {got}");
                let text = got["text"].as_str().unwrap();
                for i in 0..places.len() {
                    assert_eq!(status_of(text, &format!("w{i}")), "ok", "{cell}: {text}");
                }
                assert_eq!(status_of(text, "o"), "ok", "{cell}: {text}");
            }
            env.stop().await;
        }
    }
}

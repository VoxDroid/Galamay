//! The site probe (section 3, `probe` and `probe_result`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{EngineError, EngineEvent};
use serde_json::{Value, json};

fn result(re: &str, tab: i64) -> Value {
    json!({"type": "probe_result", "re": re, "tab": tab, "provider": "chatgpt", "ok": true,
        "checks": [
            {"name": "composer", "found": 1},
            {"name": "send_button", "found": 1},
            {"name": "stop_button", "found": 0},
            {"name": "user_message", "found": 4},
            {"name": "assistant_message", "found": 4},
            {"name": "chat_id", "found": 1}
        ],
        "busy": false, "composer_chars": 17})
}

#[tokio::test]
async fn a_probe_is_answered_kept_and_announced() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    assert!(env.engine().last_probe(1).is_none());
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        let p = c.expect_type("probe").await;
        assert_eq!(p["tab"], 1);
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(result(&re, 1)).await;
    });
    let report = r.unwrap();
    assert_eq!(report.tab, 1);
    assert_eq!(report.provider, "chatgpt");
    assert!(report.ok && !report.busy);
    assert_eq!(report.composer_chars, 17);
    assert_eq!(report.checks.len(), 6);
    assert_eq!(report.checks[3].found, 4);
    assert!(report.at_ms > 0);
    assert_eq!(report.took_ms, 0, "the test clock did not move");
    assert_eq!(env.engine().last_probe(1), Some(report.clone()));
    assert!(env.engine().last_probe(2).is_none());
    let ev = env
        .event(|e| matches!(e, EngineEvent::ProbeReport { .. }))
        .await;
    let EngineEvent::ProbeReport { report: got } = ev else {
        panic!("{ev:?}");
    };
    assert_eq!(got, report);
    // The event is plain JSON, as galamayd prints it.
    let v = serde_json::to_value(EngineEvent::ProbeReport { report }).unwrap();
    assert_eq!(v["event"], "probe_report");
    assert_eq!(v["report"]["checks"][0]["name"], "composer");
    // A second probe replaces the first.
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        let p = c.expect_type("probe").await;
        let re = p["id"].as_str().unwrap().to_owned();
        let mut v = result(&re, 1);
        v["ok"] = json!(false);
        v["busy"] = json!(true);
        c.send(v).await;
    });
    assert!(!r.unwrap().ok);
    assert!(env.engine().last_probe(1).unwrap().busy);
    env.stop().await;
}

#[tokio::test]
async fn an_unknown_tab_is_an_error_and_nothing_is_sent() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let e = env.engine().probe_chat(99).await.unwrap_err();
    assert!(matches!(e, EngineError::UnknownTab(99)), "{e}");
    c.none_of("probe").await;
    // A tab the extension closed is unknown too.
    c.send(json!({"type": "chat_closed", "tab": 1})).await;
    c.sync().await;
    let e = env.engine().probe_chat(1).await.unwrap_err();
    assert!(matches!(e, EngineError::UnknownTab(1)), "{e}");
    env.stop().await;
}

#[tokio::test]
async fn no_answer_in_five_seconds_is_an_error_and_a_late_answer_is_ignored() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let mut late = String::new();
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        let p = c.expect_type("probe").await;
        late = p["id"].as_str().unwrap().to_owned();
        env.advance(Duration::from_secs(6)).await;
    });
    let e = r.unwrap_err();
    assert!(matches!(e, EngineError::NoAnswer(_)), "{e}");
    assert!(e.to_string().contains("5 seconds"), "{e}");
    // The answer comes after all: not kept, no event, no error.
    c.send(result(&late, 1)).await;
    c.sync().await;
    assert!(env.engine().last_probe(1).is_none());
    assert!(c.closed.is_none());
    env.stop().await;
}

#[tokio::test]
async fn answers_that_do_not_match_the_probe_are_ignored() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    c.chat_ready(2).await;
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        let p = c.expect_type("probe").await;
        let re = p["id"].as_str().unwrap().to_owned();
        // For something never asked, and for another tab.
        c.send(result("nothing-asked", 1)).await;
        c.send(result(&re, 2)).await;
        c.sync().await;
        assert!(env.engine().last_probe(1).is_none());
        assert!(env.engine().last_probe(2).is_none());
        c.send(result(&re, 1)).await;
    });
    assert!(r.unwrap().ok);
    // The engine refuses names it does not know, and too many checks.
    let mut bad = result("x", 1);
    bad["checks"][0]["name"] = json!("page_text");
    c.send(bad).await;
    c.error("bad_message").await;
    let mut bad = result("x", 1);
    bad["checks"] = json!(
        (0..13)
            .map(|_| json!({"name": "composer", "found": 1}))
            .collect::<Vec<_>>()
    );
    c.send(bad).await;
    c.error("bad_message").await;
    let mut bad = result("x", 1);
    bad["composer_chars"] = json!(100_001);
    c.send(bad).await;
    c.error("bad_message").await;
    // And a probe_result before the session is proven is refused like any
    // other message that does not belong to the exchanges.
    let mut early = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    let id = early.send(result("x", 1)).await;
    assert_eq!(early.answer_to(&id).await.unwrap()["code"], "bad_message");
    env.stop().await;
}

#[tokio::test]
async fn a_session_that_ends_first_gives_no_answer() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        c.expect_type("probe").await;
        c.close().await;
    });
    let e = r.unwrap_err();
    assert!(matches!(e, EngineError::NoAnswer(_)), "{e}");
    env.stop().await;
}

fn with_trace(mut v: Value) -> Value {
    v["trace"] = json!([
        {"at": 1_767_225_600_000u64, "text": "probe: composer=1 send=1"},
        {"at": 1_767_225_600_012u64, "text": "state=ready busy=0"}
    ]);
    v
}

#[tokio::test]
async fn a_probe_asks_for_a_trace_only_when_told_to_and_keeps_none() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    // The plain probe sends no `trace` and returns no entries, even when
    // the extension sends some.
    let (r, ()) = tokio::join!(env.engine().probe_chat(1), async {
        let p = c.expect_type("probe").await;
        assert!(p.get("trace").is_none(), "{p}");
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(with_trace(result(&re, 1))).await;
    });
    assert!(r.unwrap().ok);
    let (r, ()) = tokio::join!(env.engine().probe_chat_traced(1, false), async {
        let p = c.expect_type("probe").await;
        assert!(p.get("trace").is_none(), "{p}");
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(with_trace(result(&re, 1))).await;
    });
    assert!(r.unwrap().trace.is_empty());
    // A probe with a trace asks for it and returns the entries.
    let (r, ()) = tokio::join!(env.engine().probe_chat_traced(1, true), async {
        let p = c.expect_type("probe").await;
        assert_eq!(p["trace"], true);
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(with_trace(result(&re, 1))).await;
    });
    let answer = r.unwrap();
    assert!(answer.report.ok);
    assert_eq!(answer.trace.len(), 2);
    assert_eq!(answer.trace[0].at, 1_767_225_600_000);
    assert_eq!(answer.trace[0].text, "probe: composer=1 send=1");
    assert_eq!(answer.trace[1].text, "state=ready busy=0");
    // The kept report and the event hold none of it.
    assert_eq!(env.engine().last_probe(1), Some(answer.report.clone()));
    let kept = serde_json::to_string(&env.engine().last_probe(1).unwrap()).unwrap();
    assert!(
        !kept.contains("trace") && !kept.contains("composer=1"),
        "{kept}"
    );
    let ev = env
        .event(|e| matches!(e, EngineEvent::ProbeReport { .. }))
        .await;
    let EngineEvent::ProbeReport { report } = ev else {
        panic!("{ev:?}");
    };
    // Events come in the order of the probes; this is one of them.
    assert_eq!(report.tab, 1);
    let shown = serde_json::to_string(&EngineEvent::ProbeReport { report }).unwrap();
    assert!(
        !shown.contains("trace") && !shown.contains("composer=1"),
        "{shown}"
    );
    // A traced probe whose answer has no trace returns an empty list.
    let (r, ()) = tokio::join!(env.engine().probe_chat_traced(1, true), async {
        let p = c.expect_type("probe").await;
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(result(&re, 1)).await;
    });
    assert!(r.unwrap().trace.is_empty());
    // A trace that breaks a limit makes the whole answer invalid.
    let mut bad = result("x", 1);
    bad["trace"] = json!([{"at": 1, "text": "Composer"}]);
    c.send(bad).await;
    c.error("bad_message").await;
    env.stop().await;
}

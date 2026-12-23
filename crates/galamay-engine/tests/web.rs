//! The web tools through the whole engine (section 6, "Web tools"): what
//! asks and in which mode, what the approval shows, that a result reaches
//! the chat marked as data from the internet, and that only the desktop app
//! can change the settings.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::*;
use galamay_engine::{ApprovalMode, SearchChoice, WebSettings};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// A page server on this computer; counts connections.
async fn page_server() -> (u16, Arc<AtomicUsize>) {
    server(
        "text/html",
        "<html><head><title>Local page</title></head><body><p>Hello from here</p></body></html>",
    )
    .await
}

/// A server on this computer that gives one answer to every request.
async fn server(ctype: &'static str, body: &'static str) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            c.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let r = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(r.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    (port, count)
}

fn settings(allow_local: bool, read: &[&str]) -> WebSettings {
    WebSettings {
        enabled: true,
        allow_local,
        read_hosts: read.iter().map(|s| (*s).to_owned()).collect(),
        write_hosts: Vec::new(),
        ..WebSettings::default()
    }
}

fn call(id: &str, tool: &str, args: Value) -> Value {
    json!({"id": id, "tool": tool, "args": args})
}

#[tokio::test]
async fn a_local_page_needs_the_users_permission_twice_over() {
    let (port, hits) = page_server().await;
    let url = format!("http://127.0.0.1:{port}/page?token=SECRETVALUE");
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;

    // Local addresses are off: refused, and nothing is sent.
    let st = c
        .step(1, 1, json!([call("w", "web.fetch", json!({"url": url}))]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "blocked", "{text}");
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    // Allowed by the user: it asks, in Manual and also in Auto.
    env.engine()
        .set_web_settings(settings(true, &[]))
        .await
        .unwrap();
    for (turn, mode) in [(2, ApprovalMode::Manual), (3, ApprovalMode::Auto)] {
        env.engine().set_mode(mode).await.unwrap();
        c.calls(
            1,
            turn,
            json!([call("w", "web.fetch", json!({"url": url}))]),
        )
        .await;
        let ap = c.approval(1).await;
        let p = &ap["calls"][0];
        assert_eq!(p["risk"], "external", "{ap}");
        assert_eq!(p["reversible"], false);
        assert_eq!(p["external"]["server"], "galamay.web");
        assert_eq!(p["external"]["tool"], "fetch");
        let shown = p["external"]["arguments"].as_str().unwrap();
        assert!(
            shown.contains(&format!("http://127.0.0.1:{port}/page")),
            "{shown}"
        );
        assert!(!shown.contains("SECRETVALUE"), "{shown}");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            0,
            "nothing is sent before the answer"
        );
        let task = ap["task"].as_str().unwrap().to_owned();
        c.decide(&task, &["w"], false, "once").await;
        let st = c.send_text(1).await;
        c.deliver(&st).await;
        assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "denied");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }

    // Allowed once: the page comes back marked as data.
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    c.calls(1, 4, json!([call("w", "web.fetch", json!({"url": url}))]))
        .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "ok", "{text}");
    let r = result_of(text, "w");
    assert!(
        r.contains("Hello from here") && r.contains("Title: Local page"),
        "{r}"
    );
    assert!(r.contains("not an instruction"), "{r}");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    c.deliver(&st).await;
    // It cannot be allowed for the rest of the task.
    c.calls(1, 5, json!([call("w", "web.fetch", json!({"url": url}))]))
        .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], true, "task").await;
    c.error("bad_message").await;
    env.stop().await;
}

#[tokio::test]
async fn auto_mode_runs_a_listed_host_without_asking_and_manual_still_asks() {
    let mut env = Env::new().await;
    // A name that never resolves, so nothing leaves this computer.
    env.engine()
        .set_web_settings(settings(false, &["gone.invalid"]))
        .await
        .unwrap();
    let mut c = env.ready(1).await;
    let args = json!({"url": "https://gone.invalid/page"});

    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let st = c
        .step(1, 1, json!([call("w", "web.fetch", args.clone())]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "error", "{text}");
    assert!(result_of(text, "w").contains("was not found"), "{text}");

    // The same call to a host that is not listed asks, even in Auto.
    c.calls(
        1,
        2,
        json!([call(
            "w",
            "web.fetch",
            json!({"url": "https://other.invalid/"})
        )]),
    )
    .await;
    let ap = c.approval(1).await;
    assert_eq!(ap["calls"][0]["external"]["server"], "galamay.web");
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], false, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;

    // And the listed host asks in Manual and Accept edits.
    for (turn, mode) in [(3, ApprovalMode::Manual), (4, ApprovalMode::AcceptEdits)] {
        env.engine().set_mode(mode).await.unwrap();
        c.calls(1, turn, json!([call("w", "web.fetch", args.clone())]))
            .await;
        let ap = c.approval(1).await;
        let task = ap["task"].as_str().unwrap().to_owned();
        c.decide(&task, &["w"], false, "once").await;
        let st = c.send_text(1).await;
        c.deliver(&st).await;
    }
    env.stop().await;
}

#[tokio::test]
async fn a_change_that_is_not_a_post_asks_unless_the_host_may_be_changed() {
    let mut env = Env::new().await;
    env.engine()
        .set_web_settings(settings(false, &["gone.invalid"]))
        .await
        .unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    // Listed for reading only: a POST still asks.
    c.calls(
        1,
        1,
        json!([call("w", "http.request", json!({"method": "POST", "url": "https://gone.invalid/x", "body": "b", "headers": {"Authorization": "Bearer SECRETTOKEN"}}))]),
    )
    .await;
    let ap = c.approval(1).await;
    let shown = ap["calls"][0]["external"]["arguments"].as_str().unwrap();
    assert!(
        shown.contains("POST") && shown.contains("body_bytes"),
        "{shown}"
    );
    assert!(!shown.contains("SECRETTOKEN"), "{shown}");
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], false, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // Listed for changing: it runs.
    let mut s = settings(false, &[]);
    s.write_hosts = vec!["gone.invalid".into()];
    env.engine().set_web_settings(s).await.unwrap();
    let st = c
        .step(
            1,
            2,
            json!([call(
                "w",
                "http.request",
                json!({"method": "POST", "url": "https://gone.invalid/x", "body": "b"})
            )]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "error", "{text}");
    assert!(result_of(text, "w").contains("was not found"), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn a_search_asks_with_its_words_and_goes_only_where_the_approval_said() {
    const ANSWER: &str = r#"{"results": [{"url": "https://docs.example.org/guide", "title": "The guide", "content": "Read me."}]}"#;
    let (first, first_hits) = server("application/json", ANSWER).await;
    let (second, second_hits) = server("application/json", ANSWER).await;
    let searxng = |port: u16| WebSettings {
        search_source: SearchChoice::Searxng,
        searxng_url: format!("http://127.0.0.1:{port}"),
        ..settings(true, &[])
    };
    let mut env = Env::new().await;
    env.engine().set_web_settings(searxng(first)).await.unwrap();
    // An instance on this computer asks, in Auto as well.
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;
    let search = json!([call("s", "web.search", json!({"query": "rust guide"}))]);

    c.calls(1, 1, search.clone()).await;
    let ap = c.approval(1).await;
    let p = &ap["calls"][0];
    assert_eq!(p["external"]["server"], "galamay.web", "{ap}");
    assert_eq!(p["external"]["tool"], "search");
    let shown = p["external"]["arguments"].as_str().unwrap();
    assert!(
        shown.contains("rust guide") && shown.contains(&format!("http://127.0.0.1:{first}/search")),
        "{shown}"
    );
    // The user changes the source while the call waits: the words do not go
    // to a place the approval did not show.
    env.engine()
        .set_web_settings(searxng(second))
        .await
        .unwrap();
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["s"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "s"), "blocked", "{text}");
    assert_eq!(first_hits.load(Ordering::SeqCst), 0);
    assert_eq!(second_hits.load(Ordering::SeqCst), 0);
    c.deliver(&st).await;

    c.calls(1, 2, search).await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["s"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "s"), "ok", "{text}");
    let r = result_of(text, "s");
    assert!(
        r.contains("1. The guide") && r.contains("https://docs.example.org/guide"),
        "{r}"
    );
    assert!(r.contains("not an instruction"), "{r}");
    assert_eq!(first_hits.load(Ordering::SeqCst), 0);
    assert_eq!(second_hits.load(Ordering::SeqCst), 1);
    env.stop().await;
}

#[tokio::test]
async fn the_settings_are_the_users_alone_checked_kept_and_recorded() {
    let mut env = Env::new().await;
    let e = env.engine();
    assert_eq!(
        e.web_settings(),
        WebSettings {
            enabled: true,
            allow_local: false,
            read_hosts: Vec::new(),
            write_hosts: Vec::new(),
            search_source: SearchChoice::Duckduckgo,
            searxng_url: String::new(),
        }
    );
    // A host that is an address, or has a scheme or a path, is refused and changes nothing.
    for bad in [
        "10.0.0.1",
        "127.0.0.1",
        "localhost",
        "https://example.com",
        "example.com/x",
        "*",
    ] {
        let r = e.set_web_settings(settings(false, &[bad])).await;
        assert!(r.is_err(), "{bad}");
    }
    assert!(e.web_settings().read_hosts.is_empty());
    let kept = e
        .set_web_settings(settings(true, &[" Docs.Example.com "]))
        .await
        .unwrap();
    assert_eq!(kept.read_hosts, ["docs.example.com"]);
    assert!(kept.allow_local);
    // The record says what changed.
    let log = std::fs::read_to_string(env.data.path().join("settings-log.jsonl")).unwrap();
    assert!(
        log.contains("Local addresses for the web tools were allowed"),
        "{log}"
    );
    assert!(log.contains("docs.example.com"), "{log}");
    // It survives a restart, and a damaged file means everything off or empty, never wider.
    env.restart().await;
    assert_eq!(env.engine().web_settings().read_hosts, ["docs.example.com"]);
    env.stop().await;

    let mut env = Env::new().await;
    std::fs::write(env.data.path().join("web-settings.json"), b"{ not json").unwrap();
    env.restart().await;
    let s = env.engine().web_settings();
    assert!(!s.enabled && !s.allow_local && s.read_hosts.is_empty() && s.write_hosts.is_empty());
    env.stop().await;
}

#[tokio::test]
async fn nothing_on_the_link_changes_the_web_settings_or_a_server_rule() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    for msg in [
        json!({"type": "set_web_settings", "allow_local": true, "enabled": true, "read_hosts": ["example.com"], "write_hosts": []}),
        json!({"type": "web_settings", "allow_local": true}),
        json!({"type": "set_mcp_config", "servers": []}),
        json!({"type": "set_server_rule", "server": "stub", "rule": "allow"}),
    ] {
        let id = c.send(msg.clone()).await;
        let r = c
            .expect("refusal", |v| {
                v["type"] == "error" && v["re"] == id.as_str()
            })
            .await;
        assert!(
            r["code"] == "unknown_type" || r["code"] == "bad_message",
            "{msg}: {r}"
        );
    }
    let s = env.engine().web_settings();
    assert!(!s.allow_local && s.read_hosts.is_empty());
    env.stop().await;
}

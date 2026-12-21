//! A tool server reached over a WebSocket (section 6, "Connected servers"):
//! it connects, its tool is offered, a call asks or runs by the server's rule
//! as for any other server, and a blocked server is never connected to. The
//! server is a stand-in on this computer, run inside this test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::*;
use futures_util::{SinkExt as _, StreamExt as _};
use galamay_engine::{
    Access, ApprovalMode, McpConfig, ServerConfig, ServerRule, ToolSetting, Transport,
};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

/// A WebSocket MCP server with one tool, `echo`. The text `bye` makes it
/// close the connection instead of answering, and `hang` is never answered
/// (the cancel that follows is counted). Returns its port and how many
/// connections it accepted.
async fn stand_in() -> (u16, Arc<AtomicUsize>) {
    let (port, accepted, _) = stand_in_counting().await;
    (port, accepted)
}

/// [`stand_in`], with how many calls it was told are cancelled.
async fn stand_in_counting() -> (u16, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    let cancelled = Arc::new(AtomicUsize::new(0));
    let cancels = cancelled.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            count.fetch_add(1, Ordering::SeqCst);
            let cancels = cancels.clone();
            tokio::spawn(async move {
                let named = |_: &_, mut resp: tokio_tungstenite::tungstenite::handshake::server::Response| {
                    resp.headers_mut()
                        .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                    Ok(resp)
                };
                let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, named).await else {
                    return;
                };
                while let Some(Ok(Message::Text(text))) = ws.next().await {
                    let msg: Value = serde_json::from_str(text.as_str()).unwrap();
                    let Some(id) = msg.get("id").cloned() else {
                        if msg["method"] == "notifications/cancelled" {
                            cancels.fetch_add(1, Ordering::SeqCst);
                        }
                        continue;
                    };
                    let result = match msg["method"].as_str().unwrap_or("") {
                        "initialize" => json!({
                            "protocolVersion": "2025-06-18",
                            "capabilities": {"tools": {}},
                            "serverInfo": {"name": "stub", "version": "1.0"}
                        }),
                        "tools/list" => json!({"tools": [{
                            "name": "echo",
                            "description": "Echoes.",
                            "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
                        }]}),
                        "tools/call" => {
                            let text = msg["params"]["arguments"]["text"].as_str().unwrap_or("");
                            if text == "bye" {
                                let _ = ws.close(None).await;
                                return;
                            }
                            if text == "hang" {
                                continue;
                            }
                            json!({"content": [{"type": "text", "text": format!("echo: {text}")}]})
                        }
                        _ => json!({}),
                    };
                    let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
                    let _ = ws.send(Message::text(reply.to_string())).await;
                }
            });
        }
    });
    (port, accepted, cancelled)
}

fn config(port: u16, rule: ServerRule) -> McpConfig {
    McpConfig {
        servers: vec![ServerConfig {
            name: "stub".into(),
            enabled: true,
            transport: Transport::WebSocket {
                url: format!("ws://127.0.0.1:{port}/mcp"),
                headers: BTreeMap::new(),
            },
            tools: BTreeMap::from([(
                "echo".to_owned(),
                ToolSetting {
                    enabled: true,
                    allow: false,
                },
            )]),
            call_secs: 20,
            rule,
        }],
    }
}

async fn set(env: &Env, port: u16, rule: ServerRule, state: &str) {
    env.engine()
        .set_mcp_config(config(port, rule))
        .await
        .unwrap();
    wait_for(env, state).await;
}

async fn wait_for(env: &Env, state: &str) {
    for _ in 0..400 {
        let s = env.engine().mcp_servers();
        if s[0].state == state {
            tokio::time::sleep(Duration::from_millis(150)).await;
            return;
        }
        if state != "failed" {
            assert_ne!(s[0].state, "failed", "{s:?}");
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the server did not reach {state}");
}

fn call(id: &str) -> Value {
    say(id, "hi")
}

fn say(id: &str, text: &str) -> Value {
    json!({"id": id, "tool": "mcp.stub.echo", "args": {"text": text}})
}

#[tokio::test]
async fn a_websocket_server_is_connected_and_its_rule_decides_whether_a_call_asks() {
    let (port, _) = stand_in().await;
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    set(&env, port, ServerRule::Ask, "ready").await;
    let s = env.engine().mcp_servers();
    assert_eq!(s[0].server_name, "stub");
    assert_eq!(s[0].tools.len(), 1, "{s:?}");
    let mut c = env.ready(1).await;

    // Ask: the call waits for the user, who then allows it once.
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    c.calls(1, 1, json!([call("e")])).await;
    let seen = c.expect("approval", |v| v["type"] == "approval").await;
    let task = seen["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["e"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert!(result_of(st["text"].as_str().unwrap(), "e").contains("echo: hi"));

    // Allow: in Auto mode the same call runs without asking.
    set(&env, port, ServerRule::Allow, "ready").await;
    c.calls(1, 2, json!([call("e")])).await;
    let seen = c
        .expect("results", |v| {
            v["type"] == "approval" || v["type"] == "send_text"
        })
        .await;
    assert_eq!(seen["type"], "send_text", "{seen}");
    c.deliver(&seen).await;
    assert!(result_of(seen["text"].as_str().unwrap(), "e").contains("echo: hi"));
    env.stop().await;
}

#[tokio::test]
async fn a_websocket_call_keeps_its_time_limit_and_a_closed_socket_ends_it_at_once() {
    let (port, accepted, cancelled) = stand_in_counting().await;
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut cfg = config(port, ServerRule::Allow);
    cfg.servers[0].call_secs = 2;
    env.engine().set_mcp_config(cfg.clone()).await.unwrap();
    wait_for(&env, "ready").await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.ready(1).await;

    // No answer: the call ends at its time limit and the server is told.
    c.calls(1, 1, json!([say("e", "hang")])).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let out = result_of(st["text"].as_str().unwrap(), "e");
    assert!(out.contains("within 2 seconds"), "{out}");
    for _ in 0..200 {
        if cancelled.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(cancelled.load(Ordering::SeqCst), 1);

    // The server closes: the call ends with that reason, not at the limit.
    cfg.servers[0].call_secs = 600;
    env.engine().set_mcp_config(cfg).await.unwrap();
    c.calls(1, 2, json!([say("e", "bye")])).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let out = result_of(st["text"].as_str().unwrap(), "e");
    assert!(out.contains("closed the connection"), "{out}");
    wait_for(&env, "failed").await;

    // "Try again" connects once more.
    env.engine().reconnect_mcp_server("stub").unwrap();
    wait_for(&env, "ready").await;
    assert_eq!(accepted.load(Ordering::SeqCst), 2);
    c.calls(1, 3, json!([call("e")])).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert!(result_of(st["text"].as_str().unwrap(), "e").contains("echo: hi"));
    env.stop().await;
}

#[tokio::test]
async fn a_blocked_websocket_server_is_never_connected_to() {
    let (port, accepted) = stand_in().await;
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    set(&env, port, ServerRule::Block, "blocked").await;
    assert_eq!(accepted.load(Ordering::SeqCst), 0);
    let mut c = env.session().await;
    c.chat_ready(1).await;
    let st = c.step(1, 1, json!([call("e")])).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "e"), "blocked");
    assert_eq!(accepted.load(Ordering::SeqCst), 0);
    env.stop().await;
}

#[tokio::test]
async fn a_websocket_server_that_is_not_there_fails_with_a_reason() {
    // A port that nothing listens on.
    let port = {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    };
    let env = Env::new().await;
    env.engine()
        .set_mcp_config(config(port, ServerRule::Ask))
        .await
        .unwrap();
    for _ in 0..400 {
        let s = env.engine().mcp_servers();
        if s[0].state == "failed" {
            assert!(
                s[0].error
                    .as_deref()
                    .unwrap()
                    .contains("could not be reached"),
                "{s:?}"
            );
            env.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the server did not fail");
}

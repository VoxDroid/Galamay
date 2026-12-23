//! A tool server that answers 401 (section 6, "Connected servers"): the app
//! sees that a sign-in is needed, the AI's call says that only the user can
//! do it, and nothing about the call or the chat starts one. The sign-in
//! itself is tested in `src/mcp/oauth/tests.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use galamay_engine::{Access, McpConfig, ServerConfig, ServerRule, Transport};
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Answers every request with 401; gives the request lines it got.
async fn stand_in() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut chunk = [0u8; 4096];
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            let head = String::from_utf8_lossy(&chunk[..n]).into_owned();
            log.lock()
                .unwrap()
                .push(head.lines().next().unwrap_or("").to_owned());
            let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = sock.write_all(answer.as_bytes()).await;
        }
    });
    (port, seen)
}

#[tokio::test]
async fn a_call_to_a_server_that_needs_a_sign_in_says_so_and_starts_nothing() {
    let (port, seen) = stand_in().await;
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine()
        .set_mcp_config(McpConfig {
            servers: vec![ServerConfig {
                name: "far".into(),
                enabled: true,
                transport: Transport::Http {
                    url: format!("http://127.0.0.1:{port}/mcp"),
                    headers: Default::default(),
                },
                tools: Default::default(),
                call_secs: 20,
                rule: ServerRule::Ask,
            }],
        })
        .await
        .unwrap();
    for _ in 0..400 {
        if env.engine().mcp_servers()[0].state == "sign_in" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let status = env.engine().mcp_servers().remove(0);
    assert_eq!((status.state, status.sign_in.state), ("sign_in", "needed"));
    // Let the node learn of it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let asked = seen.lock().unwrap().len();

    let mut c = env.session().await;
    c.chat_ready(1).await;
    let call = json!({"id": "a", "tool": "mcp.far.anything", "args": {}});
    let st = c.step(1, 1, json!([call])).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "a"), "blocked", "{text}");
    assert!(text.contains("asks for a sign-in"), "{text}");
    assert!(text.contains("Only the user can do that"), "{text}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(seen.lock().unwrap().len(), asked);
    assert_eq!(env.engine().mcp_servers()[0].sign_in.state, "needed");
    env.stop().await;
}

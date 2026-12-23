//! The link with peers that break off, send odd request heads or stop
//! reading.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::Limits;
use galamay_node::NodeOptions;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

async fn open(port: u16) -> TcpStream {
    TcpStream::connect(("127.0.0.1", port)).await.unwrap()
}

/// Closes with a reset in place of an orderly end.
#[allow(deprecated)]
fn reset(s: TcpStream) {
    s.set_linger(Some(Duration::ZERO)).unwrap();
    drop(s);
}

#[tokio::test]
async fn a_head_with_an_early_blank_line_is_refused() {
    let mut env = Env::new().await;
    let mut s = open(env.port()).await;
    s.write_all(b"GET /link HTTP/1.1\n\n\r\n\r\n")
        .await
        .unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out).await;
    let text = String::from_utf8_lossy(&out);
    assert!(text.starts_with("HTTP/1.1 403"), "{text}");
    env.ready(1).await;
    env.stop().await;
}

#[tokio::test]
async fn peers_that_reset_the_connection_do_no_harm() {
    let mut env = Env::new().await;
    let port = env.port();
    let mut early = open(port).await;
    early.write_all(b"GET /li").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    reset(early);
    let request = format!(
        "GET /link HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ORIGIN}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    for _ in 0..40 {
        let mut s = open(port).await;
        s.write_all(request.as_bytes()).await.unwrap();
        reset(s);
    }
    env.ready(1).await;
    env.stop().await;
}

#[tokio::test]
async fn a_peer_that_stops_reading_is_dropped() {
    let limits = Limits {
        rate_burst: 1_000_000,
        rate_per_sec: 1_000_000,
        outbound_queue: 8,
        ..Limits::default()
    };
    let mut env = Env::with(NodeOptions::default(), limits).await;
    let mut c = env.ready(1).await;
    // Each of these is answered with an error nobody reads.
    let message = json!({"v": 3, "id": "p", "type": "pair", "nonce": b64(&nonce())}).to_string();
    let flood = async {
        for _ in 0..200_000 {
            c.raw(Message::text(message.clone())).await;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(20), flood).await;
    // Longer than the engine waits to hand over what is queued.
    tokio::time::sleep(Duration::from_secs(3)).await;
    c.closed_with().await;
    env.stop().await;
}

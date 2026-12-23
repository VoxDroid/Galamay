//! The link: an upgrade request with a header missing, repeated or unreadable,
//! more newcomers than a full engine answers, and a second greeting.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::Limits;
use galamay_node::NodeOptions;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

async fn first_answer(port: u16, request: &[u8]) -> String {
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    tcp.write_all(request).await.unwrap();
    let mut buf = [0u8; 256];
    let n = tokio::time::timeout(WAIT, tcp.read(&mut buf))
        .await
        .expect("no answer")
        .unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test]
async fn an_upgrade_with_a_header_missing_twice_or_unreadable_is_refused() {
    let env = Env::new().await;
    let port = env.port();
    let good: Vec<(&str, Vec<u8>)> = vec![
        ("Host", format!("127.0.0.1:{port}").into_bytes()),
        ("Origin", ORIGIN.as_bytes().to_vec()),
        ("Upgrade", b"websocket".to_vec()),
        ("Connection", b"Upgrade".to_vec()),
        ("Sec-WebSocket-Version", b"13".to_vec()),
        ("Sec-WebSocket-Key", b"dGhlIHNhbXBsZSBub25jZQ==".to_vec()),
    ];
    let request = |headers: &[(&str, Vec<u8>)]| {
        let mut r = b"GET /link HTTP/1.1\r\n".to_vec();
        for (k, v) in headers {
            r.extend_from_slice(format!("{k}: ").as_bytes());
            r.extend_from_slice(v);
            r.extend_from_slice(b"\r\n");
        }
        r.extend_from_slice(b"\r\n");
        r
    };
    assert!(
        first_answer(port, &request(&good))
            .await
            .starts_with("HTTP/1.1 101")
    );
    for i in 0..good.len() {
        let mut missing = good.clone();
        missing.remove(i);
        let mut twice = good.clone();
        twice.push(good[i].clone());
        let mut unreadable = good.clone();
        unreadable[i].1 = vec![0xff, 0xfe];
        for bad in [missing, twice, unreadable] {
            let got = first_answer(port, &request(&bad)).await;
            assert!(got.starts_with("HTTP/1.1 403"), "{}: {got:?}", good[i].0);
        }
    }
    env.stop().await;
}

#[tokio::test]
async fn a_full_engine_answers_only_so_many_newcomers_and_closes_the_rest() {
    let limits = Limits {
        max_connections: 1,
        ..Limits::default()
    };
    let mut env = Env::with(NodeOptions::default(), limits).await;
    env.pair().await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut c = env.ready(1).await;
    let port = env.port();
    // Newcomers that say nothing: each is waited for, up to a number.
    let mut waiting = Vec::new();
    for _ in 0..16 {
        waiting.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    let mut one_more = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut buf = [0u8; 16];
    let got = tokio::time::timeout(Duration::from_secs(3), one_more.read(&mut buf))
        .await
        .expect("the newcomer past the number was left open");
    assert!(matches!(got, Ok(0) | Err(_)), "{got:?}");
    drop(waiting);
    c.sync().await;
    env.stop().await;
}

#[tokio::test]
async fn a_second_greeting_before_the_proof_is_not_taken() {
    let mut env = Env::new().await;
    env.pair().await;
    let mut c = Client::connect(env.port(), Some(ORIGIN)).await.unwrap();
    let hello = json!({"type": "hello", "nonce": b64(&nonce()), "ext_version": "1.2.3"});
    let first = c.send(hello.clone()).await;
    assert_eq!(c.answer_to(&first).await.unwrap()["type"], "challenge");
    c.send(hello).await;
    assert!(c.closed_with().await.is_some());
    env.stop().await;
}

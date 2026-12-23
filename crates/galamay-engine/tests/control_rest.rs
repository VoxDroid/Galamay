//! A send through the control server with a mode that does not exist is
//! refused before anything is done.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::ControlSettings;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[tokio::test]
async fn a_message_with_a_mode_that_does_not_exist_is_not_sent() {
    let env = Env::new().await;
    let engine = env.engine();
    engine
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    let endpoint = engine.control_endpoint().unwrap();
    let host = endpoint
        .url
        .strip_prefix("http://")
        .and_then(|u| u.strip_suffix("/mcp"))
        .unwrap()
        .to_owned();
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "galamay_chat_send",
        "arguments": {"tab": 1, "text": "hello", "mode": "sideways"}}})
    .to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nConnection: close\r\n\
         Content-Length: {}\r\n\r\n{body}",
        endpoint.token,
        body.len()
    );
    let mut socket = TcpStream::connect(&host).await.unwrap();
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut got = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut got))
        .await
        .expect("an answer")
        .unwrap();
    let text = String::from_utf8(got).unwrap();
    let (_, answer) = text.split_once("\r\n\r\n").expect("a body");
    let answer: Value = serde_json::from_str(answer).unwrap();
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    let why = answer["result"]["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("mode"), "{why}");
    env.stop().await;
}

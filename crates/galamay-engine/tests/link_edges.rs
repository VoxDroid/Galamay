//! The link's own limits: what an upgrade request must hold, peers that go
//! away or stop reading, and a pairing that cannot be stored.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{Limits, PAIRING_FILE};
use galamay_node::NodeOptions;
use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

fn head(
    port: u16,
    line: &str,
    upgrade: &str,
    connection: &str,
    version: &str,
    key: &str,
) -> String {
    format!(
        "{line}\r\nHost: 127.0.0.1:{port}\r\nOrigin: {ORIGIN}\r\nUpgrade: {upgrade}\r\n\
         Connection: {connection}\r\nSec-WebSocket-Version: {version}\r\n\
         Sec-WebSocket-Key: {key}\r\n\r\n"
    )
}

/// Everything the engine answers until it closes, or until it has answered
/// that it switches protocols.
async fn answer(port: u16, request: &[u8], close_after: bool) -> String {
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let _ = tcp.write_all(request).await;
    if close_after {
        let _ = tcp.shutdown().await;
    }
    let mut got = Vec::new();
    let mut buf = [0u8; 1024];
    tokio::time::timeout(WAIT, async {
        while let Ok(n) = tcp.read(&mut buf).await {
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
            if got.starts_with(b"HTTP/1.1 101") {
                break;
            }
        }
    })
    .await
    .expect("the engine neither answered nor closed");
    String::from_utf8_lossy(&got).into_owned()
}

#[tokio::test]
async fn only_a_whole_websocket_upgrade_is_answered_with_a_switch() {
    let env = Env::new().await;
    let port = env.port();
    let get = "GET /link HTTP/1.1";
    let good = head(port, get, "websocket", "keep-alive, Upgrade", "13", KEY);
    assert!(
        answer(port, good.as_bytes(), false)
            .await
            .starts_with("HTTP/1.1 101")
    );
    for bad in [
        head(
            port,
            "POST /link HTTP/1.1",
            "websocket",
            "Upgrade",
            "13",
            KEY,
        ),
        head(
            port,
            "GET /link HTTP/1.0",
            "websocket",
            "Upgrade",
            "13",
            KEY,
        ),
        head(port, get, "h2c", "Upgrade", "13", KEY),
        head(port, get, "websocket", "keep-alive", "13", KEY),
        head(port, get, "websocket", "Upgrade", "8", KEY),
        head(port, get, "websocket", "Upgrade", "13", "c2hvcnQ="),
        head(
            port,
            get,
            "websocket",
            "Upgrade",
            "13",
            "dGhlIHNhbXBsZSBub25j*Q==",
        ),
        "not a request at all\r\n\r\n".to_owned(),
    ] {
        let got = answer(port, bad.as_bytes(), false).await;
        assert!(got.starts_with("HTTP/1.1 403"), "{bad:?}: {got:?}");
    }
    env.stop().await;
}

#[tokio::test]
async fn a_peer_that_gives_up_or_sends_no_end_of_headers_gets_nothing() {
    let mut env = Env::new().await;
    let port = env.port();
    let got = answer(port, b"GET /link HTTP/1.1\r\nHost: ", true).await;
    assert_eq!(got, "");
    let mut long = b"GET /link HTTP/1.1\r\n".to_vec();
    long.resize(64 * 1024, b'a');
    assert_eq!(answer(port, &long, false).await, "");
    // The engine goes on serving.
    env.ready(1).await;
    env.stop().await;
}

#[tokio::test]
async fn a_newcomer_to_a_full_table_that_sends_a_bad_request_is_refused() {
    let limits = Limits {
        max_connections: 1,
        ..Limits::default()
    };
    let mut env = Env::with(NodeOptions::default(), limits).await;
    env.pair().await;
    // The pairing connection gives its place back.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut c = env.ready(1).await;
    let port = env.port();
    let bad = head(
        port,
        "GET /other HTTP/1.1",
        "websocket",
        "Upgrade",
        "13",
        KEY,
    );
    assert!(
        answer(port, bad.as_bytes(), false)
            .await
            .starts_with("HTTP/1.1 403")
    );
    c.sync().await;
    env.stop().await;
}

/// A session whose engine may hold only a few frames for it, and takes as
/// many messages as it is sent.
async fn narrow() -> (Env, Client) {
    let limits = Limits {
        outbound_queue: 8,
        rate_burst: u32::MAX,
        rate_per_sec: u32::MAX,
        ..Limits::default()
    };
    let mut env = Env::with(NodeOptions::default(), limits).await;
    let c = env.ready(1).await;
    (env, c)
}

/// Sends `message` again and again without reading a single answer, until
/// the engine has given the session up.
async fn flood_until_dropped(env: &Env, c: &mut Client, message: &str) {
    let dropped = async {
        loop {
            for _ in 0..500 {
                let sent = tokio::time::timeout(
                    Duration::from_secs(5),
                    c.raw(Message::text(message.to_owned())),
                )
                .await;
                if sent.is_err() {
                    break;
                }
            }
            if !env.engine().status().await.unwrap().connected {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(120), dropped)
        .await
        .expect("a peer that never reads was kept");
}

#[tokio::test]
async fn a_session_that_stops_reading_its_pongs_is_dropped() {
    let (env, mut c) = narrow().await;
    let ping = json!({"v": 3, "id": "p", "type": "ping"}).to_string();
    flood_until_dropped(&env, &mut c, &ping).await;
    env.stop().await;
}

#[tokio::test]
async fn a_session_that_stops_reading_its_errors_is_dropped() {
    let (env, mut c) = narrow().await;
    let unknown = json!({"v": 3, "id": "p", "type": "no_such_message"}).to_string();
    flood_until_dropped(&env, &mut c, &unknown).await;
    env.stop().await;
}

#[tokio::test]
async fn pings_of_the_websocket_itself_change_nothing_and_a_cut_connection_ends_the_session() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    c.raw(Message::Ping(Vec::new().into())).await;
    c.raw(Message::Pong(Vec::new().into())).await;
    c.sync().await;
    // An answer is waiting unread when the peer goes away without a close.
    c.send(json!({"type": "ping"})).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(c);
    let gone = async {
        while env.engine().status().await.unwrap().connected {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(WAIT, gone).await.unwrap();
    env.stop().await;
}

/// The new key is stored only once the session on the same connection has
/// proven it; when it cannot be written, there is no pairing.
#[tokio::test]
async fn a_pairing_that_cannot_be_stored_is_not_made() {
    let env = Env::new().await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let key = c.pair_exchange(port, &code).await.unwrap();
    let record = env.data.path().join(PAIRING_FILE);
    let _ = std::fs::remove_file(&record);
    std::fs::create_dir_all(record.join("in-the-way")).unwrap();
    let why = c.hello(port, &key).await.unwrap_err();
    assert!(
        matches!(why, ExchangeEnd::Error(ref code) if code == "internal"),
        "{why:?}"
    );
    let status = env.engine().status().await.unwrap();
    assert!(!status.connected, "{status:?}");
    assert!(status.paired_origin.is_none(), "{status:?}");
    env.stop().await;
}

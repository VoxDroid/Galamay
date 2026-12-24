//! Bodies that are slow, far too large or followed by trailers, more
//! connections than are kept, and a stop with a connection open.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;

use super::*;

/// A server that answers with the length of the body it was sent.
async fn served() -> (u16, watch::Sender<bool>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (stop, stopped) = watch::channel(false);
    let handle = |req| async {
        match body(req).await {
            Ok(b) => reply(StatusCode::OK, &format!("took {}", b.len())),
            Err(r) => *r,
        }
    };
    let task = tokio::spawn(serve(listener, handle, stopped));
    (port, stop, task)
}

async fn connect(port: u16) -> TcpStream {
    TcpStream::connect(("127.0.0.1", port)).await.unwrap()
}

async fn answer(tcp: &mut TcpStream) -> String {
    let mut buf = vec![0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(20), tcp.read(&mut buf))
        .await
        .expect("no answer")
        .unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

const CHUNKED: &str = "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n";

#[tokio::test]
async fn a_body_with_trailers_is_taken_without_them() {
    let (port, _stop, _task) = served().await;
    let mut tcp = connect(port).await;
    let request = format!("{CHUNKED}3\r\nabc\r\n0\r\nX-After: 1\r\n\r\n");
    tcp.write_all(request.as_bytes()).await.unwrap();
    assert!(answer(&mut tcp).await.ends_with("took 3"));
}

#[tokio::test]
async fn a_body_that_never_arrives_is_given_up() {
    let (port, _stop, _task) = served().await;
    let mut tcp = connect(port).await;
    tcp.write_all(b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\n")
        .await
        .unwrap();
    assert!(answer(&mut tcp).await.starts_with("HTTP/1.1 408"));
}

#[tokio::test]
async fn a_body_far_too_large_is_not_read_to_its_end() {
    let (port, _stop, _task) = served().await;
    let mut tcp = connect(port).await;
    let mut chunk = format!("{:x}\r\n", 1 << 20).into_bytes();
    chunk.resize(chunk.len() + (1 << 20), b'a');
    chunk.extend_from_slice(b"\r\n");
    tcp.write_all(CHUNKED.as_bytes()).await.unwrap();
    for _ in 0..DISCARD_BYTES >> 20 {
        tcp.write_all(&chunk).await.unwrap();
    }
    // One byte past what is read away, and no end of the body: nothing is
    // left unread, so the answer is not lost to a reset.
    tcp.write_all(b"1\r\na\r\n").await.unwrap();
    assert!(answer(&mut tcp).await.starts_with("HTTP/1.1 413"));
}

#[tokio::test]
async fn connections_past_the_limit_are_closed_and_a_stop_closes_the_rest() {
    let (port, stop, task) = served().await;
    let mut held = Vec::new();
    for _ in 0..MAX_CONNECTIONS {
        held.push(connect(port).await);
    }
    let mut one_more = connect(port).await;
    assert_eq!(answer(&mut one_more).await, "");
    stop.send(true).unwrap();
    task.await.unwrap();
    assert_eq!(answer(&mut held[0]).await, "");
}

#[test]
fn an_error_sent_to_the_server_is_taken_and_not_answered() {
    let got = message(br#"{"jsonrpc":"2.0","id":1,"error":{"code":1,"message":"x"}}"#);
    assert!(matches!(got, Ok(Rpc::Notice { method, .. }) if method.is_empty()));
}

#[tokio::test]
async fn a_connection_that_cannot_be_taken_does_not_stop_the_server() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let under = format!("127.0.0.1:{port}");
    let armed = galamay_node::fault::arm(
        "gate.accept",
        std::path::Path::new(&under),
        0,
        std::io::ErrorKind::Other,
    );
    let (stop, stopped) = watch::channel(false);
    let handle = |_| async { reply(StatusCode::OK, "served") };
    let task = tokio::spawn(serve(listener, handle, stopped));
    let mut lost = connect(port).await;
    assert_eq!(answer(&mut lost).await, "");
    assert_eq!(armed.fired(), 1);
    drop(armed);
    let mut tcp = connect(port).await;
    tcp.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    assert!(answer(&mut tcp).await.ends_with("served"));
    stop.send(true).unwrap();
    task.await.unwrap();
}

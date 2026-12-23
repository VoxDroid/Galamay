//! Servers that answer badly: refused versions, ended connections, answers
//! that are too large or of the wrong kind, and addresses that are not taken.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::*;

/// One request as a test server saw it.
struct Request {
    body: Value,
}

async fn read_request(sock: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .map_or(0, |v| v.trim().parse().unwrap());
            while buf.len() < i + 4 + len {
                let n = sock.read(&mut chunk).await.ok()?;
                if n == 0 {
                    return None;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let body = serde_json::from_slice(&buf[i + 4..i + 4 + len]).unwrap_or(Value::Null);
            return Some(Request { body });
        }
        let n = sock.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// An HTTP server on this computer: `answer` gives the whole response for a
/// request, one request per connection.
async fn server(answer: impl Fn(&Request) -> Vec<u8> + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let answer = answer.clone();
            tokio::spawn(async move {
                if let Some(req) = read_request(&mut sock).await {
                    let _ = sock.write_all(&answer(&req)).await;
                    let _ = sock.shutdown().await;
                }
            });
        }
    });
    format!("http://127.0.0.1:{port}/mcp")
}

fn http(status: &str, headers: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn as_json(v: &Value) -> Vec<u8> {
    http(
        "200 OK",
        "Content-Type: application/json\r\n",
        &v.to_string(),
    )
}

fn accepted() -> Vec<u8> {
    http("202 Accepted", "", "")
}

fn hello(id: &Value, version: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": {
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "s"}
    }})
}

/// The usual two first messages; `None` for anything else.
fn greeted(req: &Request) -> Option<Vec<u8>> {
    match req.body["method"].as_str() {
        Some("initialize") => Some(as_json(&hello(&req.body["id"], PROTOCOL_VERSION))),
        Some(m) if m.starts_with("notifications/") => Some(accepted()),
        _ => None,
    }
}

fn web(url: String) -> Transport {
    Transport::Http {
        url,
        headers: BTreeMap::new(),
    }
}

type Connected = (
    Client,
    mpsc::UnboundedSender<Note>,
    mpsc::UnboundedReceiver<Note>,
);

async fn open(transport: &Transport) -> Result<Connected, String> {
    let (tx, rx) = mpsc::unbounded_channel();
    let (client, _) = Client::connect(transport, "1", tx.clone()).await?;
    Ok((client, tx, rx))
}

async fn refused(transport: &Transport) -> String {
    match open(transport).await {
        Ok(_) => panic!("connected"),
        Err(why) => why,
    }
}

/// What a `ping` gets from a server that answers it with `answer`.
async fn ping(answer: impl Fn(&Value) -> Vec<u8> + Send + Sync + 'static) -> Result<Value, String> {
    let url = server(move |req| greeted(req).unwrap_or_else(|| answer(&req.body["id"]))).await;
    let (client, tx, _rx) = open(&web(url)).await.unwrap();
    client.request("ping", json!({}), &tx).await
}

#[tokio::test]
async fn a_server_of_a_version_that_is_not_known_is_refused() {
    let url = server(|req| as_json(&hello(&req.body["id"], "1999-01-01"))).await;
    let why = refused(&web(url)).await;
    assert!(why.contains("MCP version 1999-01-01"), "{why}");
}

#[tokio::test]
async fn answers_that_are_not_what_was_asked_for_say_why() {
    let why = ping(|_| http("200 OK", "Content-Type: text/plain\r\n", "hi")).await;
    assert!(
        why.unwrap_err()
            .contains("neither JSON nor an event stream")
    );
    let why = ping(|_| http("200 OK", "Content-Type: application/json\r\n", "{")).await;
    assert!(why.unwrap_err().contains("not JSON"));
    let why = ping(|_| {
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 99\r\n\r\n{".to_vec()
    })
    .await;
    assert!(why.unwrap_err().contains("broke off"));
    let why = ping(|_| {
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 99\r\n\r\ndata"
            .to_vec()
    })
    .await;
    assert!(why.unwrap_err().contains("could not be read"));
    let why = ping(|_| {
        http(
            "200 OK",
            "Content-Type: text/event-stream\r\n",
            ": nothing\n\n",
        )
    })
    .await;
    assert!(why.unwrap_err().contains("without a result"));
    let why = ping(|_| http("403 Forbidden", "", "")).await.unwrap_err();
    assert!(
        why.contains("HTTP 403") && why.contains("check the headers"),
        "{why}"
    );
    let why = ping(|_| http("500 Broken", "", "")).await.unwrap_err();
    assert!(why.ends_with("the server answered HTTP 500"), "{why}");
}

#[tokio::test]
async fn an_answer_past_the_size_limit_is_dropped() {
    let why = ping(|_| {
        let big = "x".repeat(MAX_MESSAGE_BYTES + 10);
        http("200 OK", "Content-Type: application/json\r\n", &big)
    })
    .await;
    assert!(why.unwrap_err().contains("larger than 16 MB"));
    let why = ping(|_| {
        let line = format!(": {}\n", "x".repeat(MAX_MESSAGE_BYTES - 10));
        let body = line.repeat(5);
        http("200 OK", "Content-Type: text/event-stream\r\n", &body)
    })
    .await;
    assert!(why.unwrap_err().contains("larger than 64 MB"));
}

#[test]
fn one_event_past_the_size_limit_ends_the_reading() {
    let mut e = Events::default();
    let line = vec![b'x'; MAX_MESSAGE_BYTES + 1];
    assert!(e.push(&line).unwrap_err().contains("larger than 16 MB"));
    let mut e = Events::default();
    let mut half = b"data: ".to_vec();
    half.resize(MAX_MESSAGE_BYTES / 2 + 100, b'x');
    half.push(b'\n');
    assert!(e.push(&half).unwrap().is_empty());
    assert!(e.push(&half).unwrap_err().contains("larger than 16 MB"));
}

#[tokio::test]
async fn a_session_that_is_forgotten_and_not_replaced_is_said() {
    let started = Arc::new(AtomicU64::new(0));
    let count = started.clone();
    let url = server(move |req| match req.body["method"].as_str() {
        Some("initialize") if count.fetch_add(1, Ordering::Relaxed) == 0 => http(
            "200 OK",
            "Content-Type: application/json\r\nMcp-Session-Id: one\r\n",
            &hello(&req.body["id"], PROTOCOL_VERSION).to_string(),
        ),
        Some("initialize") => http("500 Broken", "", ""),
        Some(m) if m.starts_with("notifications/") => accepted(),
        _ => http("404 Not Found", "", ""),
    })
    .await;
    let (client, tx, _rx) = open(&web(url)).await.unwrap();
    for _ in 0..2 {
        let why = client.request("ping", json!({}), &tx).await.unwrap_err();
        assert!(why.contains("gave no other one"), "{why}");
        assert!(why.contains("500"), "{why}");
    }
    // Each request tried again for another session.
    assert_eq!(started.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn addresses_and_headers_that_are_not_taken_are_named() {
    for (url, why) in [
        ("not a url", "not a valid URL"),
        ("/only/a/path", "has no host"),
        ("ftp://127.0.0.1/x", "must start with https"),
        ("http://example.com/mcp", "must use https"),
    ] {
        let got = refused(&web(url.into())).await;
        assert!(got.contains(why), "{url}: {got}");
    }
    for url in ["not a url", "/only/a/path"] {
        assert!(check_ws_url(url).is_err(), "{url}");
    }
    for (name, value, why) in [
        ("bad name", "v", "header name bad name"),
        ("X-Key", "line\nbreak", "value of header X-Key"),
    ] {
        let headers = BTreeMap::from([(name.to_string(), value.to_string())]);
        assert!(check_ws_headers(&headers).unwrap_err().contains(why));
        let got = refused(&Transport::Http {
            url: "http://127.0.0.1:9/".into(),
            headers,
        })
        .await;
        assert!(got.contains(why), "{got}");
    }
}

#[tokio::test]
async fn an_address_nobody_listens_on_cannot_be_reached() {
    let port = {
        let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        l.local_addr().unwrap().port()
    };
    let why = refused(&web(format!("http://127.0.0.1:{port}/"))).await;
    assert!(why.contains("could not be reached"), "{why}");
    let why = refused(&Transport::WebSocket {
        url: format!("ws://127.0.0.1:{port}/"),
        headers: BTreeMap::new(),
    })
    .await;
    assert!(why.contains("could not be reached"), "{why}");
}

/// A WebSocket server that greets, then does `then` with the next request.
async fn socket(then: impl Fn() -> Option<Message> + Send + 'static) -> Transport {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let answer =
            |_: &tokio_tungstenite::tungstenite::handshake::server::Request,
             mut res: tokio_tungstenite::tungstenite::handshake::server::Response| {
                res.headers_mut()
                    .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                Ok(res)
            };
        let mut ws = tokio_tungstenite::accept_hdr_async(sock, answer)
            .await
            .unwrap();
        while let Some(Ok(m)) = ws.next().await {
            let Message::Text(t) = m else { continue };
            let v: Value = serde_json::from_str(&t).unwrap();
            match v["method"].as_str() {
                Some("initialize") => {
                    let h = hello(&v["id"], PROTOCOL_VERSION).to_string();
                    ws.send(Message::text(h)).await.unwrap();
                }
                Some("notifications/initialized") => {}
                _ => match then() {
                    Some(m) => {
                        let _ = ws.send(m).await;
                    }
                    None => return,
                },
            }
        }
    });
    Transport::WebSocket {
        url: format!("ws://127.0.0.1:{port}/"),
        headers: BTreeMap::new(),
    }
}

#[tokio::test]
async fn a_socket_that_ends_fails_the_wait_and_every_later_request() {
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;
    type Then = Box<dyn Fn() -> Option<Message> + Send>;
    let cases: [(Then, &str); 4] = [
        (Box::new(|| None), "the WebSocket connection failed"),
        (
            Box::new(|| Some(Message::Close(None))),
            "the server closed the connection",
        ),
        (
            Box::new(|| {
                Some(Message::Close(Some(CloseFrame {
                    code: 4000.into(),
                    reason: "secret words".into(),
                })))
            }),
            "(code 4000)",
        ),
        (
            Box::new(|| Some(Message::text("x".repeat(MAX_MESSAGE_BYTES + 1)))),
            "larger than 16 MB",
        ),
    ];
    for (then, expected) in cases {
        let (client, tx, mut rx) = open(&socket(then).await).await.unwrap();
        let why = client.request("ping", json!({}), &tx).await.unwrap_err();
        assert!(why.contains(expected), "{expected}: {why}");
        assert!(!why.contains("secret words"), "{why}");
        assert_eq!(rx.recv().await, Some(Note::Closed(why.clone())));
        assert_eq!(client.request("ping", json!({}), &tx).await, Err(why));
    }
}

#[tokio::test]
async fn a_server_that_does_not_name_the_sub_protocol_is_refused() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let _ws = tokio_tungstenite::accept_async(sock).await;
    });
    let why = refused(&Transport::WebSocket {
        url: format!("ws://127.0.0.1:{port}/"),
        headers: BTreeMap::new(),
    })
    .await;
    assert!(why.contains("sub-protocol mcp"), "{why}");
}

/// A program that writes `script` and ends without answering.
fn program(script: &str) -> Transport {
    let (program, flag) = if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap();
        (format!("{root}/System32/cmd.exe"), "/c")
    } else {
        ("/bin/sh".to_string(), "-c")
    };
    Transport::Stdio {
        program,
        args: vec![flag.into(), script.into()],
        cwd: std::env::temp_dir().to_str().map(str::to_owned),
        env: BTreeMap::new(),
    }
}

#[tokio::test]
async fn a_program_that_ends_without_answering_is_said_with_its_last_words() {
    let why = refused(&program("echo not json")).await;
    assert!(
        why.contains("the server program ended") || why.contains("closed"),
        "{why}"
    );
    let script = if cfg!(windows) {
        "echo first words 1>&2 & ping -n 2 127.0.0.1 >nul"
    } else {
        "echo first words >&2; sleep 1"
    };
    let why = refused(&program(script)).await;
    assert!(why.contains("last error output: first words"), "{why}");
    let why = refused(&Transport::Stdio {
        program: std::env::temp_dir()
            .join("galamay-no-such-server")
            .to_string_lossy()
            .into_owned(),
        args: Vec::new(),
        cwd: None,
        env: BTreeMap::new(),
    })
    .await;
    assert!(why.contains("could not start"), "{why}");
}

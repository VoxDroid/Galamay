//! Servers that answer badly: refused versions, ended connections, answers
//! that are too large or of the wrong kind, and addresses that are not taken.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::*;

/// One request as a test server saw it.
struct Request {
    path: String,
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
            let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
            return Some(Request { path, body });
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

#[tokio::test]
async fn only_the_last_lines_of_a_program_that_ends_are_said_without_blank_ones() {
    let script = if cfg!(windows) {
        "(for /L %i in (1,1,60) do @(echo. & echo words %i))1>&2 & ping -n 2 127.0.0.1 >nul"
    } else {
        "i=1; while [ $i -le 60 ]; do echo; echo words $i; i=$((i+1)); done >&2; sleep 1"
    };
    let why = refused(&program(script)).await;
    assert!(why.contains("words 60"), "{why}");
    assert!(!why.contains("words 30 "), "{why}");
    assert!(!why.contains("|  |"), "{why}");
}

#[tokio::test]
async fn a_program_whose_line_never_ends_is_stopped_at_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("big"),
        vec![b'x'; MAX_MESSAGE_BYTES + 100_000],
    )
    .unwrap();
    let script = if cfg!(windows) {
        "type big & ping -n 20 127.0.0.1 >nul"
    } else {
        "cat big; sleep 20"
    };
    let Transport::Stdio {
        program, args, env, ..
    } = program(script)
    else {
        panic!("a program");
    };
    let why = refused(&Transport::Stdio {
        program,
        args,
        env,
        cwd: dir.path().to_str().map(str::to_owned),
    })
    .await;
    assert!(why.contains("larger than 16 MB"), "{why}");
}

// ---- the older transport: an event stream and posts -----------------------------

/// What the event stream of a test server does after it is opened.
#[derive(Clone, Copy, PartialEq)]
enum Stream {
    /// Names the address, then answers what is posted.
    Answers,
    /// Answers as a page does, not as a stream.
    Page,
    /// Ends in the middle of a part.
    BreaksOff,
    /// Sends a line past the size limit.
    TooLarge,
    /// Names an address that is no address.
    BadAddress,
    /// Names the address and refuses `initialize`.
    Refuses,
}

fn part(data: &str) -> Vec<u8> {
    format!("{:x}\r\n{data}\r\n", data.len()).into_bytes()
}

fn event(name: &str, data: &str) -> Vec<u8> {
    part(&format!("event: {name}\ndata: {data}\n\n"))
}

async fn old_server(stream: Stream) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (send, answers) = mpsc::unbounded_channel::<Vec<u8>>();
    let answers = Arc::new(tokio::sync::Mutex::new(answers));
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let (send, answers) = (send.clone(), answers.clone());
            tokio::spawn(async move {
                let mut start = [0u8; 9];
                if sock.peek(&mut start).await.is_err() {
                    return;
                }
                if start.starts_with(b"GET ") {
                    let _ = read_request(&mut sock).await;
                    if stream == Stream::Page {
                        let page = http("200 OK", "Content-Type: text/plain\r\n", "hi");
                        let _ = sock.write_all(&page).await;
                        return;
                    }
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
                    let mut out = head.as_bytes().to_vec();
                    match stream {
                        Stream::BadAddress => out.extend(event("endpoint", "/a b")),
                        _ => out.extend(event("endpoint", "/messages")),
                    }
                    let _ = sock.write_all(&out).await;
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    match stream {
                        Stream::BreaksOff => {
                            let _ = sock.write_all(b"zz\r\n").await;
                        }
                        Stream::TooLarge => {
                            let line = "x".repeat(MAX_MESSAGE_BYTES + 10);
                            let _ = sock.write_all(&part(&line)).await;
                        }
                        _ => {}
                    }
                    let mut rest = answers.lock().await;
                    let Some(first) = rest.recv().await else {
                        return;
                    };
                    // A second address does not count, and words that are
                    // not JSON are skipped.
                    let mut out = event("endpoint", "/elsewhere");
                    out.extend(event("message", "not json"));
                    out.extend(first);
                    let _ = sock.write_all(&out).await;
                    while let Some(next) = rest.recv().await {
                        let _ = sock.write_all(&next).await;
                    }
                    // Trailers end the stream.
                    let _ = sock.write_all(b"0\r\nX-After: 1\r\n\r\n").await;
                    return;
                }
                let Some(req) = read_request(&mut sock).await else {
                    return;
                };
                if !req.path.starts_with("/messages") {
                    let _ = sock.write_all(&http("405 No", "", "")).await;
                    return;
                }
                let _ = sock.write_all(&accepted()).await;
                let id = &req.body["id"];
                match req.body["method"].as_str() {
                    Some("initialize") if stream == Stream::Refuses => {
                        let no = json!({"jsonrpc": "2.0", "id": id,
                            "error": {"code": -1, "message": "not today"}});
                        let _ = send.send(event("message", &no.to_string()));
                    }
                    Some("initialize") => {
                        let h = hello(id, PROTOCOL_VERSION).to_string();
                        let _ = send.send(event("message", &h));
                    }
                    Some("ping") => {
                        let ok = json!({"jsonrpc": "2.0", "id": id, "result": {}});
                        let _ = send.send(event("message", &ok.to_string()));
                    }
                    _ => {}
                }
            });
        }
    });
    format!("http://127.0.0.1:{port}/sse")
}

#[tokio::test]
async fn an_older_stream_takes_the_first_address_and_skips_what_is_no_message() {
    let (client, tx, _rx) = open(&web(old_server(Stream::Answers).await)).await.unwrap();
    assert_eq!(client.request("ping", json!({}), &tx).await, Ok(json!({})));
}

#[tokio::test]
async fn an_older_stream_that_cannot_be_used_is_refused_with_why() {
    for (stream, expected) in [
        (Stream::Page, "405"),
        // The answer to the post says more than the stream that followed it.
        (Stream::BadAddress, "405"),
        (Stream::Refuses, "not today"),
    ] {
        let why = refused(&web(old_server(stream).await)).await;
        assert!(why.contains(expected), "{expected}: {why}");
    }
}

#[tokio::test]
async fn an_older_stream_that_breaks_ends_the_connection_with_why() {
    for (stream, expected) in [
        (Stream::BreaksOff, "broke off"),
        (Stream::TooLarge, "larger than 16 MB"),
    ] {
        let url = old_server(stream).await;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let got = Client::connect(&web(url), "1", tx).await;
        let why = match got {
            Err(why) => why,
            // The session opened before the stream broke.
            Ok(_client) => loop {
                if let Some(Note::Closed(why)) = rx.recv().await {
                    break why;
                }
            },
        };
        assert!(why.contains(expected), "{expected}: {why}");
    }
}

// ---- another session in place of a forgotten one -------------------------------

/// What the server does with the second `initialize`.
#[derive(Clone, Copy)]
enum Again {
    Refuses,
    SaysNothing,
    TurnsTheNoticeAway,
    HangsUp,
    TakesItAndHangsUpOnTheRest,
}

#[tokio::test]
async fn another_session_that_cannot_be_opened_is_said_with_why() {
    for (again, expected) in [
        (Again::Refuses, "not again"),
        (Again::SaysNothing, "without a result"),
        (Again::TurnsTheNoticeAway, "500"),
        (Again::HangsUp, "could not be reached"),
        (Again::TakesItAndHangsUpOnTheRest, "could not be reached"),
    ] {
        let started = Arc::new(AtomicU64::new(0));
        let url = server(move |req| {
            let id = &req.body["id"];
            let new = |headers: &str| {
                let h = hello(id, PROTOCOL_VERSION).to_string();
                http(
                    "200 OK",
                    &format!("Content-Type: application/json\r\n{headers}"),
                    &h,
                )
            };
            match req.body["method"].as_str() {
                Some("initialize") if started.fetch_add(1, Ordering::Relaxed) == 0 => {
                    new("Mcp-Session-Id: one\r\n")
                }
                Some("initialize") => match again {
                    Again::Refuses => as_json(&json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -1, "message": "not again"}})),
                    Again::SaysNothing => {
                        as_json(&json!({"jsonrpc": "2.0", "id": 9999, "result": {}}))
                    }
                    Again::HangsUp => Vec::new(),
                    Again::TurnsTheNoticeAway | Again::TakesItAndHangsUpOnTheRest => {
                        new("Mcp-Session-Id: two\r\n")
                    }
                },
                Some(m) if m.starts_with("notifications/") => {
                    if matches!(again, Again::TurnsTheNoticeAway)
                        && started.load(Ordering::Relaxed) > 1
                    {
                        http("500 Broken", "", "")
                    } else {
                        accepted()
                    }
                }
                // The message posted again in the new session.
                _ if matches!(again, Again::TakesItAndHangsUpOnTheRest)
                    && started.load(Ordering::Relaxed) > 1 =>
                {
                    Vec::new()
                }
                _ => http("404 Not Found", "", ""),
            }
        })
        .await;
        let (client, tx, _rx) = open(&web(url)).await.unwrap();
        let why = client.request("ping", json!({}), &tx).await.unwrap_err();
        assert!(why.contains(expected), "{expected}: {why}");
    }
}

#[tokio::test]
async fn a_session_id_past_the_limit_is_not_kept_and_trailers_and_noise_are_skipped() {
    for session in ["s".repeat(257), "caf\u{e9}".to_owned()] {
        unkept_session(session).await;
    }
}

async fn unkept_session(session: String) {
    let url = server(move |req| {
        let id = &req.body["id"];
        match req.body["method"].as_str() {
            Some("initialize") => http(
                "200 OK",
                &format!(
                    "Content-Type: application/json\r\nMcp-Session-Id: {session}\r\n"
                ),
                &hello(id, PROTOCOL_VERSION).to_string(),
            ),
            Some(m) if m.starts_with("notifications/") => accepted(),
            _ => {
                let ok = json!({"jsonrpc": "2.0", "id": id, "result": {}});
                let mut out = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
                out.extend(event("message", "not json"));
                out.extend(event("message", &ok.to_string()));
                out.extend_from_slice(b"0\r\nX-After: 1\r\n\r\n");
                out
            }
        }
    })
    .await;
    let (client, tx, _rx) = open(&web(url)).await.unwrap();
    assert_eq!(client.request("ping", json!({}), &tx).await, Ok(json!({})));
    let Conn::Http(http) = &client.conn else {
        panic!("over HTTP");
    };
    assert_eq!(*lock(&http.session), None);
}

// ---- signing in again over a WebSocket ------------------------------------------

#[tokio::test]
async fn a_socket_that_turns_the_token_away_is_opened_again_with_a_new_one() {
    let tokens =
        server(|_| as_json(&json!({"access_token": "access-token-two", "token_type": "Bearer"})))
            .await;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        for round in 0..2 {
            let (sock, _) = listener.accept().await.unwrap();
            let log = log.clone();
            #[allow(clippy::result_large_err)]
            let answer = move |req: &tokio_tungstenite::tungstenite::handshake::server::Request,
                               mut res: tokio_tungstenite::tungstenite::handshake::server::Response| {
                let sent = req.headers().get("authorization");
                lock(&log).push(sent.and_then(|v| v.to_str().ok()).map(str::to_owned));
                if round == 0 {
                    let mut no = tokio_tungstenite::tungstenite::handshake::server::ErrorResponse::new(None);
                    *no.status_mut() = hyper::StatusCode::UNAUTHORIZED;
                    return Err(no);
                }
                res.headers_mut()
                    .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                Ok(res)
            };
            let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, answer).await else {
                continue;
            };
            while let Some(Ok(m)) = ws.next().await {
                let Message::Text(t) = m else { continue };
                let v: Value = serde_json::from_str(&t).unwrap();
                if v["method"] == "initialize" {
                    let h = hello(&v["id"], PROTOCOL_VERSION).to_string();
                    ws.send(Message::text(h)).await.unwrap();
                }
            }
        }
    });
    let url = format!("ws://127.0.0.1:{port}/");
    let dir = tempfile::tempdir().unwrap();
    let base = tokens.trim_end_matches("/mcp");
    let kept = json!({"servers": {"far": {"url": url, "grant": {
        "id": "g1", "issuer": base, "resource": url,
        "token_endpoint": tokens, "client": {"id": "client"},
        "access": "access-token-one", "refresh": "refresh-token-one",
    }}}});
    std::fs::write(
        dir.path().join(crate::mcp::oauth::MCP_SIGNIN_FILE),
        kept.to_string(),
    )
    .unwrap();
    let (changed, _changes) = mpsc::unbounded_channel();
    let (signins, warning) = crate::mcp::oauth::SignIns::open(
        dir.path(),
        Arc::new(crate::web::net::SystemResolver),
        changed,
    );
    assert_eq!(warning, None);
    let (notes, _rx) = mpsc::unbounded_channel();
    let transport = Transport::WebSocket {
        url: url.clone(),
        headers: BTreeMap::new(),
    };
    Client::connect_with(&transport, "1", notes, signins.auth("far", &url))
        .await
        .unwrap();
    assert_eq!(
        *lock(&seen),
        [
            Some("Bearer access-token-one".to_owned()),
            Some("Bearer access-token-two".to_owned())
        ]
    );
}

#[tokio::test]
async fn an_event_past_the_size_limit_in_an_answer_is_said() {
    let why = ping(|_| {
        let body = format!("data: {}\n\n", "x".repeat(MAX_MESSAGE_BYTES + 10));
        http("200 OK", "Content-Type: text/event-stream\r\n", &body)
    })
    .await;
    assert!(why.unwrap_err().contains("larger than 16 MB"));
}

#[tokio::test]
async fn words_without_a_line_end_are_no_answer() {
    let script = if cfg!(windows) {
        "<nul set /p=half"
    } else {
        "printf half"
    };
    let why = refused(&program(script)).await;
    assert!(why.contains("ended") || why.contains("closed"), "{why}");
}

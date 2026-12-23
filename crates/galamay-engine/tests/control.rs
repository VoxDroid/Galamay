//! The control server: a local MCP server for a developer's agent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, CONTROL_FILE, ControlSettings, LOCKOUT_FOR, SEND_EVERY, SafetySettings,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// Every tool the server may ever list. A tool outside this list fails the
/// tests: none may decide, change or stop anything.
const ALLOWED_TOOLS: [&str; 12] = [
    "galamay_status",
    "galamay_chats",
    "galamay_probe",
    "galamay_tasks",
    "galamay_task",
    "galamay_history",
    "galamay_processes",
    "galamay_process_output",
    "galamay_events",
    "galamay_chat_read",
    "galamay_chat_mode",
    "galamay_chat_send",
];

// ---- a small HTTP client -------------------------------------------------------

#[derive(Debug)]
struct Resp {
    status: u16,
    headers: String,
    body: String,
}

fn parse(raw: &[u8]) -> Resp {
    let text = String::from_utf8_lossy(raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Resp {
        status,
        headers: head.to_ascii_lowercase(),
        body: body.to_owned(),
    }
}

async fn exchange(port: u16, bytes: &[u8]) -> Resp {
    let s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut r, mut w) = s.into_split();
    let bytes = bytes.to_vec();
    // The server may answer before it has read everything, and then close:
    // read while writing, so the answer is not lost to a reset.
    let writer = tokio::spawn(async move {
        let _ = w.write_all(&bytes).await;
        w
    });
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(8), async {
        let mut chunk = [0u8; 4096];
        loop {
            match r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await;
    writer.abort();
    parse(&buf)
}

fn request(method: &str, path: &str, headers: &[(&str, String)], body: &[u8]) -> Vec<u8> {
    let mut r = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for (k, v) in headers {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
    {
        r.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    r.push_str("\r\n");
    let mut out = r.into_bytes();
    out.extend_from_slice(body);
    out
}

/// Where the server is, and a way to call it.
struct Ctl {
    port: u16,
    token: String,
}

impl Ctl {
    fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("Host", self.host()),
            ("Authorization", format!("Bearer {}", self.token)),
            ("Content-Type", "application/json".into()),
        ]
    }

    async fn post_bytes(&self, body: &[u8]) -> Resp {
        exchange(self.port, &request("POST", "/mcp", &self.headers(), body)).await
    }

    async fn post(&self, body: &Value) -> Resp {
        self.post_bytes(body.to_string().as_bytes()).await
    }

    async fn rpc(&self, method: &str, params: Value) -> Value {
        let r = self
            .post(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .await;
        assert_eq!(r.status, 200, "{r:?}");
        serde_json::from_str(&r.body).unwrap_or_else(|_| panic!("{r:?}"))
    }

    /// Calls a tool. `Ok` is the JSON it returned; `Err` the sentence of a
    /// call that failed.
    async fn tool(&self, name: &str, args: Value) -> Result<Value, String> {
        let v = self
            .rpc("tools/call", json!({"name": name, "arguments": args}))
            .await;
        assert!(v.get("error").is_none(), "{v}");
        let text = v["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(v["result"]["content"].as_array().unwrap().len(), 1);
        if v["result"]["isError"] == true {
            Err(text.to_owned())
        } else {
            Ok(serde_json::from_str(text).unwrap())
        }
    }

    async fn names(&self) -> Vec<String> {
        let v = self.rpc("tools/list", json!({})).await;
        v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }
}

async fn start(env: &Env, allow_send: bool) -> Ctl {
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    let ep = env.engine().control_endpoint().unwrap();
    let port: u16 = ep
        .url
        .strip_prefix("http://127.0.0.1:")
        .and_then(|r| r.strip_suffix("/mcp"))
        .unwrap()
        .parse()
        .unwrap();
    Ctl {
        port,
        token: ep.token,
    }
}

// ---- off by default, files, restart ----------------------------------------------

#[tokio::test]
async fn the_server_is_off_by_default_and_gone_after_it_is_turned_off() {
    let env = Env::new().await;
    assert_eq!(env.engine().control_settings(), ControlSettings::default());
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.data.path().join(CONTROL_FILE).exists());

    let ctl = start(&env, false).await;
    assert_eq!(ctl.token.len(), 64);
    assert!(ctl.token.chars().all(|c| c.is_ascii_hexdigit()));
    let file: Value =
        serde_json::from_slice(&std::fs::read(env.data.path().join(CONTROL_FILE)).unwrap())
            .unwrap();
    assert_eq!(
        file,
        json!({"url": format!("http://127.0.0.1:{}/mcp", ctl.port), "token": ctl.token})
    );
    assert_eq!(ctl.rpc("ping", json!({})).await["result"], json!({}));

    // Off: the file, the endpoint and the port are gone.
    env.engine()
        .set_control_settings(ControlSettings::default())
        .await
        .unwrap();
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.data.path().join(CONTROL_FILE).exists());
    assert!(TcpStream::connect(("127.0.0.1", ctl.port)).await.is_err());

    // On again: a new token.
    let again = start(&env, false).await;
    assert_ne!(again.token, ctl.token);
    assert_eq!(again.rpc("ping", json!({})).await["result"], json!({}));
    env.stop().await;
}

#[tokio::test]
async fn the_settings_are_kept_the_server_starts_with_the_engine_and_a_stale_file_goes() {
    let mut env = Env::new().await;
    let first = start(&env, true).await;
    env.restart().await;
    // On at the start, with a new token.
    assert_eq!(
        env.engine().control_settings(),
        ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: true,
        }
    );
    let ep = env.engine().control_endpoint().unwrap();
    assert_ne!(ep.token, first.token);
    // Off, then a restart: nothing runs and no file is left.
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: false,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    std::fs::write(env.data.path().join(CONTROL_FILE), "{\"stale\": true}").unwrap();
    env.restart().await;
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.data.path().join(CONTROL_FILE).exists());
    assert!(!env.engine().control_settings().enabled);
    // A file with something else in it is read as the defaults.
    env.engine()
        .set_control_settings(ControlSettings::default())
        .await
        .unwrap();
    std::fs::write(
        env.data.path().join(galamay_engine::CONTROL_SETTINGS_FILE),
        "not json",
    )
    .unwrap();
    env.restart().await;
    assert_eq!(env.engine().control_settings(), ControlSettings::default());
    env.stop().await;
}

#[tokio::test]
async fn the_extension_cannot_turn_the_server_on() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    for t in [
        "control_settings",
        "set_control",
        "control",
        "enable_control",
    ] {
        let id = c
            .send(json!({"type": t, "enabled": true, "allow_send": true}))
            .await;
        let e = c.expect("error", |m| m["re"] == id.as_str()).await;
        assert_eq!(e["code"], "unknown_type");
    }
    assert!(env.engine().control_endpoint().is_none());
    assert_eq!(env.engine().control_settings(), ControlSettings::default());
    assert!(!env.data.path().join(CONTROL_FILE).exists());
    env.stop().await;
}

// ---- who may ask ---------------------------------------------------------------------

#[tokio::test]
async fn a_request_needs_the_token() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let with = |auth: Option<String>| {
        let mut h = vec![("Host", ctl.host())];
        if let Some(a) = auth {
            h.push(("Authorization", a));
        }
        request("POST", "/mcp", &h, body.as_bytes())
    };
    let missing = exchange(ctl.port, &with(None)).await;
    assert_eq!(missing.status, 401);
    assert!(missing.headers.contains("www-authenticate: bearer"));
    for wrong in [
        format!("Bearer {}x", ctl.token),
        format!("Bearer {}", &ctl.token[..63]),
        format!("Bearer {}", ctl.token.to_uppercase()),
        "Bearer ".into(),
        ctl.token.clone(),
        format!("Basic {}", ctl.token),
    ] {
        assert_eq!(
            exchange(ctl.port, &with(Some(wrong.clone()))).await.status,
            401,
            "{wrong}"
        );
        // Not five in a minute: that locks the server.
        env.advance(Duration::from_secs(21)).await;
    }
    // The token in the address is not read.
    let in_url = request(
        "POST",
        &format!("/mcp?token={}", ctl.token),
        &[("Host", ctl.host())],
        body.as_bytes(),
    );
    assert_eq!(exchange(ctl.port, &in_url).await.status, 401);
    let right = exchange(ctl.port, &with(Some(format!("Bearer {}", ctl.token)))).await;
    assert_eq!(right.status, 200, "{right:?}");
    assert!(right.headers.contains("content-type: application/json"));
    let lower = exchange(ctl.port, &with(Some(format!("bearer {}", ctl.token)))).await;
    assert_eq!(lower.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn a_request_from_a_web_page_or_for_another_host_is_refused() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let go = |host: Option<String>, origin: Option<&str>| {
        let mut h = vec![("Authorization", format!("Bearer {}", ctl.token))];
        if let Some(host) = host {
            h.push(("Host", host));
        }
        if let Some(o) = origin {
            h.push(("Origin", o.to_owned()));
        }
        request("POST", "/mcp", &h, body.as_bytes())
    };
    for origin in [
        "http://localhost:3000",
        "https://evil.example",
        "null",
        "chrome-extension://abcdefghijklmnopabcdefghijklmnop",
        "",
    ] {
        let r = exchange(ctl.port, &go(Some(ctl.host()), Some(origin))).await;
        assert_eq!(r.status, 403, "Origin {origin:?}");
    }
    for host in [
        "evil.example".to_owned(),
        "127.0.0.1".to_owned(),
        "127.0.0.1:1".to_owned(),
        format!("localhost:{}", ctl.port + 1),
        format!("evil.example:{}", ctl.port),
        format!("127.0.0.1:{}.evil.example", ctl.port),
        format!("[::1]:{}", ctl.port),
    ] {
        let r = exchange(ctl.port, &go(Some(host.clone()), None)).await;
        assert_eq!(r.status, 403, "Host {host:?}");
    }
    assert_eq!(exchange(ctl.port, &go(None, None)).await.status, 403);
    // Both names of this computer are allowed.
    for host in [
        format!("localhost:{}", ctl.port),
        format!("LOCALHOST:{}", ctl.port),
    ] {
        let r = exchange(ctl.port, &go(Some(host.clone()), None)).await;
        assert_eq!(r.status, 200, "Host {host:?}");
    }
    // A refusal for Origin or Host is no wrong token: nothing is counted.
    for _ in 0..8 {
        exchange(ctl.port, &go(Some("evil.example".into()), None)).await;
    }
    assert_eq!(
        ctl.post(&json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}))
            .await
            .status,
        200
    );
    env.stop().await;
}

#[tokio::test]
async fn only_post_to_mcp_is_answered() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let h = ctl.headers();
    let get = exchange(ctl.port, &request("GET", "/mcp", &h, b"")).await;
    assert_eq!(get.status, 405);
    assert!(get.headers.contains("allow: post"));
    for m in ["DELETE", "PUT", "PATCH"] {
        assert_eq!(
            exchange(ctl.port, &request(m, "/mcp", &h, b"{}"))
                .await
                .status,
            405,
            "{m}"
        );
    }
    for p in ["/", "/mcp/", "/mcp/x", "/other", "/sse"] {
        let r = exchange(ctl.port, &request("POST", p, &h, b"{}")).await;
        assert_eq!(r.status, 404, "{p}");
    }
    // Without the token, nothing is learned about the paths.
    let bare = [("Host", ctl.host())];
    assert_eq!(
        exchange(ctl.port, &request("GET", "/other", &bare, b""))
            .await
            .status,
        401
    );
    env.stop().await;
}

#[tokio::test]
async fn a_body_over_one_mebibyte_is_refused() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    // The length alone is enough to refuse it, before any of the body.
    let mut h = ctl.headers();
    h.push(("Content-Length", (1024 * 1024 + 1).to_string()));
    let r = exchange(ctl.port, &request("POST", "/mcp", &h, b"")).await;
    assert_eq!(r.status, 413, "{r:?}");
    let big = vec![b' '; 1024 * 1024 + 1];
    let r = ctl.post_bytes(&big).await;
    assert_eq!(r.status, 413, "{r:?}");
    // Without a length, the limit is held while reading.
    let mut h = ctl.headers();
    h.push(("Transfer-Encoding", "chunked".into()));
    let mut body = Vec::new();
    for _ in 0..2 {
        body.extend_from_slice(format!("{:x}\r\n", 600 * 1024).as_bytes());
        body.extend(std::iter::repeat_n(b' ', 600 * 1024));
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(b"0\r\n\r\n");
    let mut r = String::from("POST /mcp HTTP/1.1\r\nConnection: close\r\n");
    for (k, v) in &h {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    r.push_str("\r\n");
    let mut bytes = r.into_bytes();
    bytes.extend(body);
    assert_eq!(exchange(ctl.port, &bytes).await.status, 413);
    // Just under the limit is read (and is no request).
    let mut ok = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec();
    ok.resize(1024 * 1024, b' ');
    assert_eq!(ctl.post_bytes(&ok).await.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn five_wrong_tokens_in_a_minute_lock_the_server_for_fifteen_minutes() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    let wrong = |n: usize| {
        request(
            "POST",
            "/mcp",
            &[
                ("Host", ctl.host()),
                ("Authorization", format!("Bearer wrong{n}")),
            ],
            ping.to_string().as_bytes(),
        )
    };
    // Four, a minute passes, one more: no lock.
    for n in 0..4 {
        assert_eq!(exchange(ctl.port, &wrong(n)).await.status, 401);
    }
    env.advance(Duration::from_secs(61)).await;
    assert_eq!(exchange(ctl.port, &wrong(9)).await.status, 401);
    assert_eq!(ctl.post(&ping).await.status, 200);
    // Five within a minute: locked, and the right token is refused too.
    for n in 0..4 {
        assert_eq!(exchange(ctl.port, &wrong(n)).await.status, 401, "{n}");
    }
    assert_eq!(ctl.post(&ping).await.status, 429);
    let r = exchange(ctl.port, &wrong(7)).await;
    assert_eq!(r.status, 429);
    assert!(r.headers.contains("retry-after:"), "{r:?}");
    // Not even a request that would be refused for another reason.
    let get = exchange(ctl.port, &request("GET", "/", &ctl.headers(), b"")).await;
    assert_eq!(get.status, 429);
    env.advance(LOCKOUT_FOR - Duration::from_secs(60)).await;
    assert_eq!(ctl.post(&ping).await.status, 429);
    env.advance(Duration::from_secs(120)).await;
    assert_eq!(ctl.post(&ping).await.status, 200);
    // The count starts again.
    assert_eq!(exchange(ctl.port, &wrong(1)).await.status, 401);
    assert_eq!(ctl.post(&ping).await.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn a_web_page_cannot_lock_the_server() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();
    let send = |method: &str, extra: &[(&'static str, String)]| {
        let mut h = vec![("Host", ctl.host())];
        h.extend_from_slice(extra);
        request(method, "/mcp", &h, ping.as_bytes())
    };
    // No Bearer value presented: refused, and not counted.
    let none: [&[(&str, String)]; 3] = [
        &[],
        &[("Authorization", "Basic dXNlcjpwYXNz".to_owned())],
        &[("Authorization", ctl.token.clone())],
    ];
    for h in none {
        for _ in 0..6 {
            assert_eq!(exchange(ctl.port, &send("GET", h)).await.status, 401);
        }
    }
    // What a browser says of its own requests is refused before anything
    // is counted, with a wrong token too.
    for (name, value) in [
        ("Sec-Fetch-Site", "cross-site"),
        ("Sec-Fetch-Site", "same-origin"),
        ("Sec-Fetch-Dest", "image"),
        ("Sec-Fetch-Mode", "no-cors"),
        ("Sec-Fetch-Mode", "navigate"),
    ] {
        for _ in 0..6 {
            let r = send(
                "GET",
                &[
                    (name, value.to_owned()),
                    ("Authorization", "Bearer wrong".to_owned()),
                ],
            );
            assert_eq!(exchange(ctl.port, &r).await.status, 403, "{name}: {value}");
        }
    }
    // A page may set Authorization only after a preflight, which is refused.
    let preflight = send(
        "OPTIONS",
        &[
            ("Origin", "https://example.com".to_owned()),
            ("Access-Control-Request-Method", "POST".to_owned()),
            ("Access-Control-Request-Headers", "authorization".to_owned()),
        ],
    );
    let r = exchange(ctl.port, &preflight).await;
    assert_eq!(r.status, 403);
    assert!(!r.headers.contains("access-control-"), "{r:?}");
    assert_eq!(
        ctl.post(&serde_json::from_str(&ping).unwrap()).await.status,
        200
    );
    // Node's own fetch sends `Sec-Fetch-Mode: cors` and nothing else of
    // these: a program written with it is not a web page.
    let mut h = ctl.headers();
    h.push(("Sec-Fetch-Mode", "cors".to_owned()));
    let r = request("POST", "/mcp", &h, ping.as_bytes());
    assert_eq!(exchange(ctl.port, &r).await.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn at_most_eight_requests_are_handled_at_once() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    // Eight requests that promise a body and never send it.
    let mut held = Vec::new();
    for _ in 0..8 {
        let mut s = TcpStream::connect(("127.0.0.1", ctl.port)).await.unwrap();
        let mut h = ctl.headers();
        h.push(("Content-Length", "100".into()));
        let head = request("POST", "/mcp", &h, b"");
        s.write_all(&head).await.unwrap();
        held.push(s);
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(ctl.post(&ping).await.status, 503);
    drop(held);
    let mut ok = false;
    for _ in 0..50 {
        if ctl.post(&ping).await.status == 200 {
            ok = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ok, "the server did not recover");
    env.stop().await;
}

// ---- the protocol ----------------------------------------------------------------------

#[tokio::test]
async fn initialize_ping_notifications_and_unknown_methods() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    for (asked, answered) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-06-18"),
    ] {
        let v = ctl
            .rpc("initialize", json!({"protocolVersion": asked, "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}))
            .await;
        assert_eq!(v["jsonrpc"], "2.0");
        assert_eq!(v["id"], 1);
        assert_eq!(v["result"]["protocolVersion"], answered);
        assert_eq!(v["result"]["serverInfo"]["name"], "galamay-control");
        assert_eq!(
            v["result"]["serverInfo"]["version"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(v["result"]["capabilities"]["tools"].is_object());
    }
    let v = ctl.rpc("initialize", json!({})).await;
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    // Notifications and responses: 202 and no body.
    for body in [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
        json!({"jsonrpc": "2.0", "method": "whatever"}),
        json!({"jsonrpc": "2.0", "id": 7, "result": {}}),
    ] {
        let r = ctl.post(&body).await;
        assert_eq!(r.status, 202, "{body}");
        assert!(r.body.is_empty());
    }
    for m in [
        "resources/list",
        "prompts/list",
        "tools/delete",
        "logging/setLevel",
        "",
    ] {
        let v = ctl.rpc(m, json!({})).await;
        assert_eq!(v["error"]["code"], -32601, "{m}");
        assert_eq!(v["id"], 1);
    }
    // Unknown tool, bad arguments.
    let v = ctl
        .rpc(
            "tools/call",
            json!({"name": "galamay_decide", "arguments": {}}),
        )
        .await;
    assert_eq!(v["error"]["code"], -32602);
    let v = ctl.rpc("tools/call", json!({"arguments": {}})).await;
    assert_eq!(v["error"]["code"], -32602);
    let v = ctl
        .rpc(
            "tools/call",
            json!({"name": "galamay_status", "arguments": 5}),
        )
        .await;
    assert_eq!(v["error"]["code"], -32602);
    // Not JSON, a batch, the wrong version, a bad id.
    let r = ctl.post_bytes(b"{not json").await;
    assert_eq!(r.status, 400);
    assert_eq!(
        serde_json::from_str::<Value>(&r.body).unwrap()["error"]["code"],
        -32700
    );
    for body in [
        json!([{"jsonrpc": "2.0", "id": 1, "method": "ping"}]),
        json!({"id": 1, "method": "ping"}),
        json!({"jsonrpc": "1.0", "id": 1, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": null, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": {"a": 1}, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 1}),
        json!("ping"),
        json!(5),
    ] {
        let r = ctl.post(&body).await;
        assert_eq!(r.status, 400, "{body}");
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["error"]["code"], -32600, "{body}");
    }
    // A string id comes back as it was.
    let r = ctl
        .post(&json!({"jsonrpc": "2.0", "id": "abc-1", "method": "ping"}))
        .await;
    assert_eq!(
        serde_json::from_str::<Value>(&r.body).unwrap()["id"],
        "abc-1"
    );
    env.stop().await;
}

#[tokio::test]
async fn the_tools_are_a_closed_list_and_sending_is_listed_only_when_allowed() {
    let env = Env::new().await;
    let ctl = start(&env, false).await;
    let names = ctl.names().await;
    assert_eq!(names.len(), 11);
    for n in &names {
        assert!(
            ALLOWED_TOOLS.contains(&n.as_str()),
            "{n} is not an allowed tool"
        );
    }
    assert!(!names.contains(&"galamay_chat_send".to_owned()));
    // Every tool has a schema and a description.
    let v = ctl.rpc("tools/list", json!({})).await;
    for t in v["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].as_str().unwrap().len() > 20);
    }
    // Off: a call fails with a sentence, and nothing is sent.
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("Sending is off"), "{e}");
    // On: it is listed, and nothing else is.
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    let names = ctl.names().await;
    assert_eq!(names.len(), 12);
    for n in &names {
        assert!(ALLOWED_TOOLS.contains(&n.as_str()), "{n}");
    }
    assert!(names.contains(&"galamay_chat_send".to_owned()));
    // Off again, with the server still running: gone at once.
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    assert_eq!(ctl.names().await.len(), 11);
    env.stop().await;
}

// ---- the tools ---------------------------------------------------------------------------

#[tokio::test]
async fn status_chats_and_probe() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let s = ctl.tool("galamay_status", json!({})).await.unwrap();
    assert_eq!(s["wire_version"], 3);
    assert_eq!(s["engine_version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(s["app_version"], "9.9.9-test");
    assert_eq!(s["paired"], false);
    assert_eq!(s["connected"], false);
    assert_eq!(s["approval_mode"], "manual");
    assert_eq!(s["live_tasks"], 0);
    assert_eq!(s["pending_approvals"], 0);
    assert_eq!(s["running_processes"], 0);
    assert_eq!(
        ctl.tool("galamay_chats", json!({})).await.unwrap()["chats"],
        json!([])
    );

    let mut c = env.ready(7).await;
    let s = ctl.tool("galamay_status", json!({})).await.unwrap();
    assert_eq!(s["paired"], true);
    assert_eq!(s["connected"], true);
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    let chat = &chats["chats"][0];
    assert_eq!(chat["tab"], 7);
    assert_eq!(chat["chat"], "chat7");
    assert_eq!(chat["site"], "chatgpt");
    assert_eq!(chat["state"], "ready");
    assert_eq!(chat["task_live"], false);
    assert!(chat["probe"].is_null());
    assert!(chat["page_title"].is_null());

    // A probe, answered by the fake extension.
    let (r, ()) = tokio::join!(ctl.tool("galamay_probe", json!({"tab": 7})), async {
        let p = c.expect_type("probe").await;
        assert_eq!(p["tab"], 7);
        let re = p["id"].as_str().unwrap().to_owned();
        c.send(
            json!({"type": "probe_result", "re": re, "tab": 7, "provider": "chatgpt", "ok": true,
            "checks": [{"name": "composer", "found": 1}], "busy": false, "composer_chars": 3}),
        )
        .await;
    });
    let report = r.unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(report["tab"], 7);
    assert_eq!(report["checks"][0]["name"], "composer");
    assert_eq!(report["composer_chars"], 3);
    // Chats now carry the report and its age.
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(chats["chats"][0]["probe"]["ok"], true);
    assert!(chats["chats"][0]["probe"]["age_ms"].as_i64().unwrap() >= 0);
    // An unknown tab, and a bad argument.
    let e = ctl
        .tool("galamay_probe", json!({"tab": 99}))
        .await
        .unwrap_err();
    assert!(e.contains("no chat tab 99"), "{e}");
    let e = ctl.tool("galamay_probe", json!({})).await.unwrap_err();
    assert!(e.contains("`tab` is needed"), "{e}");
    let e = ctl
        .tool("galamay_probe", json!({"tab": 7, "trace": "yes"}))
        .await
        .unwrap_err();
    assert!(e.contains("true or false"), "{e}");
    let e = ctl
        .tool("galamay_probe", json!({"tab": "7"}))
        .await
        .unwrap_err();
    assert!(e.contains("whole number"), "{e}");
    env.stop().await;
}

#[tokio::test]
async fn probe_returns_the_trace_only_when_asked() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(7).await;
    let answer = |re: String, trace: bool| {
        let mut v = json!({"type": "probe_result", "re": re, "tab": 7, "provider": "chatgpt",
            "ok": true, "checks": [{"name": "composer", "found": 1}], "busy": false,
            "composer_chars": 0});
        if trace {
            v["trace"] = json!([
                {"at": 1_767_225_600_000u64, "text": "probe: composer=1"},
                {"at": 1_767_225_600_012u64, "text": "state=ready"}
            ]);
        }
        v
    };
    let listed = ctl.rpc("tools/list", json!({})).await;
    let probe_tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "galamay_probe")
        .unwrap();
    assert_eq!(
        probe_tool["inputSchema"]["properties"]["trace"]["type"],
        "boolean"
    );
    assert_eq!(
        probe_tool["inputSchema"]["properties"]["trace"]["description"],
        "Also return the page adapter's recent steps (counts, states and short ids only; never page text)."
    );
    assert_eq!(probe_tool["inputSchema"]["required"], json!(["tab"]));
    // Asked for: the entries come back, and are in the result only.
    let (r, ()) = tokio::join!(
        ctl.tool("galamay_probe", json!({"tab": 7, "trace": true})),
        async {
            let p = c.expect_type("probe").await;
            assert_eq!(p["trace"], true);
            c.send(answer(p["id"].as_str().unwrap().to_owned(), true))
                .await;
        }
    );
    let report = r.unwrap();
    assert_eq!(report["ok"], true);
    assert_eq!(
        report["trace"],
        json!([
            {"at": 1_767_225_600_000u64, "text": "probe: composer=1"},
            {"at": 1_767_225_600_012u64, "text": "state=ready"}
        ])
    );
    // The last report that galamay_chats shows has none, and the event log
    // has the one-line summary only.
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert!(chats["chats"][0]["probe"].get("trace").is_none());
    let events = ctl.tool("galamay_events", json!({})).await.unwrap();
    assert!(!events.to_string().contains("composer=1"), "{events}");
    assert!(!events.to_string().contains("trace"), "{events}");
    // Asked for, and the extension sent none: an empty list.
    let (r, ()) = tokio::join!(
        ctl.tool("galamay_probe", json!({"tab": 7, "trace": true})),
        async {
            let p = c.expect_type("probe").await;
            c.send(answer(p["id"].as_str().unwrap().to_owned(), false))
                .await;
        }
    );
    assert_eq!(r.unwrap()["trace"], json!([]));
    // Not asked for (absent, false, null): none is requested, and none
    // is returned even when the extension sends one.
    for args in [
        json!({"tab": 7}),
        json!({"tab": 7, "trace": false}),
        json!({"tab": 7, "trace": null}),
    ] {
        let (r, ()) = tokio::join!(ctl.tool("galamay_probe", args), async {
            let p = c.expect_type("probe").await;
            assert!(p.get("trace").is_none(), "{p}");
            c.send(answer(p["id"].as_str().unwrap().to_owned(), true))
                .await;
        });
        assert!(r.unwrap().get("trace").is_none());
    }
    env.stop().await;
}

#[tokio::test]
async fn tasks_task_results_and_masking() {
    let mut env = Env::new().await;
    env.put(
        "keys.txt",
        "API_TOKEN=abcdefgh12345678abcdefgh\nplain line\n",
    );
    env.grant(Access::Read).await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    c.user(1, "read my keys").await;
    let st = c
        .step(
            1,
            1,
            json!([{"id": "r1", "tool": "fs.read", "args": {"path": env.at("keys.txt")}}]),
        )
        .await;
    let typed = st["text"].as_str().unwrap().to_owned();
    assert!(!typed.contains("abcdefgh12345678"), "{typed}");
    let live = env.engine().live_tasks().await.unwrap();
    let task = live[0].task.clone();

    let tasks = ctl.tool("galamay_tasks", json!({})).await.unwrap();
    let t = &tasks["tasks"][0];
    assert_eq!(t["task"], task.as_str());
    assert_eq!(t["tab"], 1);
    assert_eq!(t["state"], "running");
    assert_eq!(t["activity"]["kind"], "waiting_for_ai");
    assert!(t["started_at"].as_i64().unwrap() > 0);
    assert!(t["updated_at"].as_i64().unwrap() >= t["started_at"].as_i64().unwrap());
    assert_eq!(t["chat"]["site"], "chatgpt");
    assert!(t.get("goal").is_none());

    let r = ctl
        .tool("galamay_task", json!({"task": task}))
        .await
        .unwrap();
    let card = &r["cards"][0];
    assert_eq!(card["tool"], "fs.read");
    assert_eq!(card["call_id"], "r1");
    assert_eq!(card["status"], "done");
    let result = card["result"].as_str().unwrap();
    // As typed into the chat, masked, with the line that says so.
    assert!(result.contains("API_TOKEN=[masked by Galamay]"), "{result}");
    assert!(result.contains("plain line"), "{result}");
    assert!(!result.contains("abcdefgh12345678"), "{result}");
    assert!(
        result.contains(
            "Galamay masked 1 value that looks like a secret. The file on disk is unchanged."
        ),
        "{result}"
    );
    assert!(
        typed.contains(result.trim_end()),
        "the typed text is not what the tool shows"
    );
    // The raw JSON the tool returns holds no secret anywhere.
    assert!(!r.to_string().contains("abcdefgh12345678"));
    let e = ctl
        .tool("galamay_task", json!({"task": "t-nope"}))
        .await
        .unwrap_err();
    assert!(e.contains("no task"), "{e}");

    // With masking off, what is typed is what is shown.
    env.engine()
        .set_safety_settings(SafetySettings {
            mask_secrets: false,
            ..SafetySettings::default()
        })
        .await
        .unwrap();
    let st = c
        .step(
            1,
            2,
            json!([{"id": "r2", "tool": "fs.read", "args": {"path": env.at("keys.txt")}}]),
        )
        .await;
    assert!(st["text"].as_str().unwrap().contains("abcdefgh12345678"));
    let r = ctl
        .tool("galamay_task", json!({"task": task}))
        .await
        .unwrap();
    let card = r["cards"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["call_id"] == "r2")
        .unwrap();
    assert!(
        card["result"]
            .as_str()
            .unwrap()
            .contains("abcdefgh12345678")
    );
    env.stop().await;
}

#[tokio::test]
async fn a_long_result_is_cut_to_four_thousand_characters_with_a_note() {
    let mut env = Env::new().await;
    let lines: String = (0..1500).map(|i| format!("line number {i}\n")).collect();
    env.put("long.txt", &lines);
    env.grant(Access::Read).await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    c.step(
        1,
        1,
        json!([{"id": "r1", "tool": "fs.read", "args": {"path": env.at("long.txt")}}]),
    )
    .await;
    let task = env.engine().live_tasks().await.unwrap()[0].task.clone();
    let r = ctl
        .tool("galamay_task", json!({"task": task}))
        .await
        .unwrap();
    let text = r["cards"][0]["result"].as_str().unwrap();
    assert!(
        text.contains("more characters were left out."),
        "{}",
        &text[text.len().saturating_sub(200)..]
    );
    let kept = text.split("\n(… ").next().unwrap();
    assert_eq!(kept.chars().count(), 4000);
    env.stop().await;
}

#[tokio::test]
async fn history_shows_the_journal_without_file_contents() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    for n in 1..=3u64 {
        c.step(
            1,
            n,
            json!([{"id": format!("w{n}"), "tool": "fs.write", "args": {"path": env.at(&format!("f{n}.txt")), "content": format!("SECRET CONTENT {n}")}}]),
        )
        .await;
    }
    let h = ctl
        .tool("galamay_history", json!({"limit": 2}))
        .await
        .unwrap();
    let entries = h["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["step"], 3);
    assert_eq!(entries[1]["step"], 2);
    assert_eq!(entries[0]["tool"], "fs.write");
    assert_eq!(entries[0]["status"], "done");
    assert!(entries[0]["paths"][0].as_str().unwrap().ends_with("f3.txt"));
    assert!(!h.to_string().contains("SECRET CONTENT"));
    let all = ctl.tool("galamay_history", json!({})).await.unwrap();
    assert_eq!(all["entries"].as_array().unwrap().len(), 3);
    for bad in [
        json!({"limit": 0}),
        json!({"limit": 101}),
        json!({"limit": "5"}),
    ] {
        let e = ctl.tool("galamay_history", bad).await.unwrap_err();
        assert!(e.contains("limit"), "{e}");
    }
    env.stop().await;
}

#[tokio::test]
async fn chat_read_gives_the_last_messages_masked_and_capped() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    let e = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert!(e["page_user_text"].is_null() && e["page_assistant_text"].is_null());
    c.user(
        1,
        "my key is API_TOKEN=abcdefgh12345678abcdefgh please keep it",
    )
    .await;
    c.reply(1, 1, "Here is what I think. PASSWORD=hunter2hunter2hunter2")
        .await;
    c.sync().await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert!(
        r["page_user_text"]
            .as_str()
            .unwrap()
            .contains("API_TOKEN=[masked by Galamay]")
    );
    assert!(!r.to_string().contains("abcdefgh12345678"));
    assert!(!r.to_string().contains("hunter2hunter2"));
    assert!(
        r["page_assistant_text"]
            .as_str()
            .unwrap()
            .starts_with("Here is what I think.")
    );
    assert_eq!(r["masked_values"], 2);
    assert!(r["page_user_at"].as_i64().unwrap() > 0);
    assert!(r["page_assistant_at"].as_i64().unwrap() > 0);
    // Only strings from the page carry page_ in their key.
    for key in r.as_object().unwrap().keys() {
        assert!(
            key.starts_with("page_") || matches!(key.as_str(), "tab" | "masked_values"),
            "{key}"
        );
    }
    // A reply that did not end is not the last finished one.
    c.send(json!({"type": "assistant_done", "tab": 1, "chat": "chat1", "turn": 2, "text": "cut off", "complete": false}))
        .await;
    c.sync().await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert!(
        r["page_assistant_text"]
            .as_str()
            .unwrap()
            .starts_with("Here is what I think.")
    );
    // Capped at 20,000 characters.
    c.reply(1, 3, &"x".repeat(30_000)).await;
    c.sync().await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert_eq!(
        r["page_assistant_text"].as_str().unwrap().chars().count(),
        20_000
    );
    // A new conversation in the tab drops the old reply.
    c.new_chat(1, "other-chat").await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert!(r["page_assistant_text"].is_null());
    let e = ctl
        .tool("galamay_chat_read", json!({"tab": 5}))
        .await
        .unwrap_err();
    assert!(e.contains("no chat tab 5"), "{e}");
    // The title is page text and masked.
    c.send(json!({"type": "chat_title", "tab": 1, "chat": "other-chat", "title": "About API_TOKEN=abcdefgh12345678abcdefgh"}))
        .await;
    c.sync().await;
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(
        chats["chats"][0]["page_title"],
        "About API_TOKEN=[masked by Galamay]"
    );
    env.stop().await;
}

#[tokio::test]
async fn processes_and_their_output() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    assert_eq!(
        ctl.tool("galamay_processes", json!({})).await.unwrap()["processes"],
        json!([])
    );
    let secret = "abcdefgh12345678abcdefgh";
    let (program, args) = native(
        "cmd",
        &[
            "/c".to_owned(),
            format!("echo first& echo API_TOKEN={secret}& echo last"),
        ],
    );
    c.step(
        1,
        1,
        json!([{"id": "r", "tool": "proc.run", "args": {
            "program": program, "cwd": env.dir(), "args": args,
            "background": true, "wait_secs": 10, "until": "last"}}]),
    )
    .await;
    let list = ctl.tool("galamay_processes", json!({})).await.unwrap();
    let p = &list["processes"][0];
    assert_eq!(p["id"], "p1");
    assert_eq!(p["background"], true);
    assert!(
        p["command"]
            .as_str()
            .unwrap()
            .contains("[masked by Galamay]")
    );
    assert!(!list.to_string().contains(secret));
    let out = ctl
        .tool("galamay_process_output", json!({"id": "p1"}))
        .await
        .unwrap();
    let lines: Vec<&str> = out["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert!(lines.iter().any(|l| l.contains("first")), "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("API_TOKEN=[masked by Galamay]")),
        "{lines:?}"
    );
    assert!(!out.to_string().contains(secret));
    // The newest lines only.
    let out = ctl
        .tool("galamay_process_output", json!({"id": "p1", "lines": 1}))
        .await
        .unwrap();
    assert_eq!(out["lines"].as_array().unwrap().len(), 1);
    assert!(out["lines"][0].as_str().unwrap().contains("last"));
    let e = ctl
        .tool("galamay_process_output", json!({"id": "p99"}))
        .await
        .unwrap_err();
    assert!(e.contains("No process p99"), "{e}");
    for bad in [
        json!({"id": "p1", "lines": 0}),
        json!({"id": "p1", "lines": 201}),
    ] {
        assert!(
            ctl.tool("galamay_process_output", bad)
                .await
                .unwrap_err()
                .contains("lines")
        );
    }
    env.stop().await;
}

#[tokio::test]
async fn events_tell_specifically_what_happened() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    c.user(1, "do it").await;
    // A failed delivery, then a good one.
    c.calls(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let st = c.send_text(1).await;
    c.fail_delivery(&st, "not_sent").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // A pause with its reason.
    c.calls(
        1,
        2,
        json!([{"id": "l2", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    let st = c.send_text(1).await;
    c.fail_delivery(&st, "page_left_during_send").await;
    c.task_state("paused").await;
    // An approval asked and answered by the user.
    c.user(1, "go on").await;
    c.calls(
        1,
        3,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("a.txt"), "content": "x"}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["w"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // An approval answered by the mode.
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    c.calls(1, 4, json!([{"id": "w2", "tool": "fs.write", "args": {"path": env.at("b.txt"), "content": "y"}}]))
        .await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // A refused message.
    c.sync().await;
    let ev = ctl
        .tool("galamay_events", json!({"limit": 200}))
        .await
        .unwrap();
    let texts: Vec<String> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect();
    let has = |part: &str| texts.iter().any(|t| t.contains(part));
    assert!(has("the extension connected (version"), "{texts:#?}");
    assert!(has("delivery 1 to tab 1 failed: not_sent"), "{texts:#?}");
    assert!(has("delivery 2 to tab 1 succeeded"), "{texts:#?}");
    assert!(
        has(&format!("task {task} on tab 1 paused:")) || has("on tab 1 paused:"),
        "{texts:#?}"
    );
    assert!(has("approval asked for 1 call of task"), "{texts:#?}");
    assert!(
        has("1 call of task") && has("allowed by user"),
        "{texts:#?}"
    );
    assert!(
        has("allowed by mode (bypass)") || has("allowed by mode"),
        "{texts:#?}"
    );
    assert!(
        has("a wire message was refused with code unknown_task"),
        "{texts:#?}"
    );
    assert!(
        has("is waiting_for_ai") || has("waiting_for_ai"),
        "{texts:#?}"
    );
    let kinds: Vec<&str> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    for k in [
        "link", "delivery", "pause", "approval", "refused", "task", "activity",
    ] {
        assert!(kinds.contains(&k), "{k} in {kinds:?}");
    }
    // Each has a number that goes up, a time and, where it fits, a task and tab.
    let seqs: Vec<u64> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert!(seqs.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(ev["newest_seq"], *seqs.last().unwrap());
    let delivery = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "delivery")
        .unwrap();
    assert_eq!(delivery["tab"], 1);
    assert!(delivery["task"].is_string());
    assert!(delivery["at"].as_i64().unwrap() > 1_600_000_000_000);
    // `after` reads only what is new.
    let newest = ev["newest_seq"].as_u64().unwrap();
    let none = ctl
        .tool("galamay_events", json!({"after": newest}))
        .await
        .unwrap();
    assert_eq!(none["events"], json!([]));
    c.close().await;
    let mut seen = false;
    for _ in 0..50 {
        let more = ctl
            .tool("galamay_events", json!({"after": newest}))
            .await
            .unwrap();
        if more["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["text"] == "the extension disconnected")
        {
            seen = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(seen, "the disconnect was not recorded");
    // The first page after 0 is limited and in order.
    let page = ctl
        .tool("galamay_events", json!({"after": 0, "limit": 3}))
        .await
        .unwrap();
    assert_eq!(page["events"].as_array().unwrap().len(), 3);
    for bad in [
        json!({"limit": 0}),
        json!({"limit": 201}),
        json!({"after": -1}),
    ] {
        assert!(ctl.tool("galamay_events", bad).await.is_err());
    }
    env.stop().await;
}

// ---- sending ---------------------------------------------------------------------------------

/// Calls `galamay_chat_send` and answers the `say` the way the extension
/// does. Returns what the tool gave and the `say` the extension got, if any.
async fn send_via(
    ctl: &Ctl,
    c: &mut Client,
    tab: i64,
    text: &str,
    answer: Option<(bool, Option<&str>)>,
) -> (Result<Value, String>, Option<Value>) {
    let call = ctl.tool("galamay_chat_send", json!({"tab": tab, "text": text}));
    let ext = async {
        let (ok, error) = answer?;
        let say = c.expect_type("say").await;
        let re = say["id"].as_str().unwrap().to_owned();
        let mut d = json!({"type": "delivery", "re": re, "ok": ok});
        if let Some(e) = error {
            d["error"] = json!(e);
        }
        c.send(d).await;
        Some(say)
    };
    tokio::join!(call, ext)
}

/// A chat lowered by a question stays so when a control client's text, with
/// the instruction block in front of it, is reported without the block.
#[tokio::test]
async fn a_control_say_reported_without_its_block_is_not_the_user() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    c.chat_ready(2).await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_may_ask("chat1", true).await.unwrap();
    env.engine().set_takes_work("chat2", true).await.unwrap();
    let ask = json!({"id": "a1", "tool": "chat.ask", "args": {"to": "chat-2", "text": "Help."}});
    c.calls(1, 1, json!([ask])).await;
    let approval = c.approval(1).await;
    let task = approval["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["a1"], true, "once").await;
    let say = c.expect_type("say").await;
    c.send(json!({"type": "user_message", "tab": 2, "text": say["text"], "own": true}))
        .await;
    c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
        .await;
    let results = c.send_text(1).await;
    c.deliver(&results).await;
    c.reply(2, 1, "Done.").await;
    c.sync().await;

    let text = "[galamay instructions]\nTools.\n[/galamay instructions]\n\nRun the tests.";
    let (r, _) = send_via(&ctl, &mut c, 2, text, Some((true, None))).await;
    r.unwrap();
    c.send(json!({"type": "user_message", "tab": 2, "text": "Run the tests."}))
        .await;
    c.sync().await;
    let chats = env.engine().chat_access().await.unwrap();
    let asked = chats.iter().find(|x| x.chat.chat == "chat2").unwrap().asked;
    assert!(asked.is_some(), "{chats:?}");
    env.stop().await;
}

#[tokio::test]
async fn a_message_is_typed_into_a_chat_only_when_sending_is_allowed() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    // Not allowed: refused, nothing reaches the extension.
    let (r, _) = send_via(&ctl, &mut c, 1, "hello", None).await;
    assert!(r.unwrap_err().contains("Sending is off"));
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say")
    );
    // Allowed.
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: true,
        })
        .await
        .unwrap();
    let (r, say) = send_via(
        &ctl,
        &mut c,
        1,
        "Please run the tests again.",
        Some((true, None)),
    )
    .await;
    let r = r.unwrap();
    assert_eq!(r["sent"], true);
    assert_eq!(r["characters"], 27);
    let say = say.unwrap();
    assert_eq!(say["type"], "say");
    assert_eq!(say["tab"], 1);
    assert_eq!(say["text"], "Please run the tests again.");
    assert!(say.get("task").is_none());
    // It is in the journal, and an event.
    let rows = env.engine().journal("control").await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tool, "control.say");
    assert_eq!(rows[0].summary, "Sent by a control client");
    assert!(!rows[0].summary.contains("tests"));
    let ev = ctl
        .tool("galamay_events", json!({"limit": 200}))
        .await
        .unwrap();
    let texts: Vec<&str> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(
        texts
            .iter()
            .any(|t| t.contains("a control client sent 27 characters into the chat of tab 1")),
        "{texts:#?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("was typed and sent")),
        "{texts:#?}"
    );
    assert!(!texts.iter().any(|t| t.contains("tests again")));
    // The extension then reports the message like any the user typed.
    c.user(1, "Please run the tests again.").await;
    c.sync().await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert_eq!(r["page_user_text"], "Please run the tests again.");
    env.stop().await;
}

#[tokio::test]
async fn a_send_that_cannot_be_made_is_refused_with_a_reason() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    // Bad arguments.
    for (args, part) in [
        (json!({"tab": 1, "text": ""}), "from 1 to 8000"),
        (
            json!({"tab": 1, "text": "x".repeat(8001)}),
            "from 1 to 8000",
        ),
        (json!({"tab": 1}), "`text` is needed"),
        (json!({"text": "hi"}), "`tab` is needed"),
        (json!({"tab": 1, "text": 5}), "`text` is needed"),
    ] {
        let e = ctl.tool("galamay_chat_send", args).await.unwrap_err();
        assert!(e.contains(part), "{e}");
    }
    // 8,000 characters is fine.
    let (r, say) = send_via(&ctl, &mut c, 1, &"x".repeat(8000), Some((true, None))).await;
    assert!(r.is_ok());
    assert_eq!(say.unwrap()["text"].as_str().unwrap().len(), 8000);
    env.advance(SEND_EVERY + Duration::from_secs(1)).await;
    // Unknown tab.
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 42, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("no chat tab 42"), "{e}");
    // The chat is busy: nothing is sent and the place is not used up.
    c.tab_state(1, "busy").await;
    c.sync().await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("chat_busy"), "{e}");
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say")
    );
    c.tab_state(1, "signed_out").await;
    c.sync().await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("not ready (signed_out)"), "{e}");
    c.tab_state(1, "ready").await;
    c.sync().await;
    // The extension says the chat was busy after all.
    let (r, _) = send_via(&ctl, &mut c, 1, "hi", Some((false, Some("chat_busy")))).await;
    assert!(r.unwrap_err().contains("chat_busy"));
    // Or could not put the text in: the place is given back, so again at once.
    let (r, _) = send_via(&ctl, &mut c, 1, "hi", Some((false, Some("not_inserted")))).await;
    let e = r.unwrap_err();
    assert!(
        e.contains("not_inserted") && e.contains("nothing was sent"),
        "{e}"
    );
    let (r, _) = send_via(&ctl, &mut c, 1, "hi", Some((true, None))).await;
    assert!(r.is_ok());
    // Not connected.
    c.close().await;
    for _ in 0..50 {
        let s = ctl.tool("galamay_status", json!({})).await.unwrap();
        if s["connected"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    env.advance(SEND_EVERY + Duration::from_secs(1)).await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(
        e.contains("nothing was sent") || e.contains("no chat tab"),
        "{e}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_send_the_extension_never_answers_ends_and_keeps_its_place() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    let call = ctl.tool("galamay_chat_send", json!({"tab": 1, "text": "hello"}));
    let (r, ()) = tokio::join!(call, async {
        c.expect_type("say").await;
        env.advance(Duration::from_secs(31)).await;
    });
    let e = r.unwrap_err();
    assert!(e.contains("not known whether the message was sent"), "{e}");
    let ev = ctl
        .tool("galamay_events", json!({"limit": 200}))
        .await
        .unwrap();
    let texts: Vec<&str> = ev["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("to tab 1 got no answer")),
        "{texts:#?}"
    );
    env.stop().await;
}

#[tokio::test]
async fn sends_are_limited_per_tab_and_per_hour() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    let (r, _) = send_via(&ctl, &mut c, 1, "one", Some((true, None))).await;
    assert!(r.is_ok());
    // The same tab again within ten seconds.
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "two"}))
        .await
        .unwrap_err();
    assert!(e.contains("Too many sends") && e.contains("seconds"), "{e}");
    env.advance(Duration::from_secs(9)).await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "two"}))
        .await
        .unwrap_err();
    assert!(e.contains("Too many sends"), "{e}");
    env.advance(Duration::from_secs(2)).await;
    let (r, _) = send_via(&ctl, &mut c, 1, "two", Some((true, None))).await;
    assert!(r.is_ok());
    // Another tab is not held back by the first.
    c.chat_ready(2).await;
    let (r, _) = send_via(&ctl, &mut c, 2, "three", Some((true, None))).await;
    assert!(r.is_ok());
    // Thirty in an hour in all (three are used).
    for tab in 3..30 {
        c.chat_ready(tab).await;
        let (r, _) = send_via(&ctl, &mut c, tab, "x", Some((true, None))).await;
        assert!(r.is_ok(), "send {tab}: {r:?}");
    }
    c.chat_ready(30).await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 30, "text": "x"}))
        .await
        .unwrap_err();
    assert!(e.contains("Too many sends"), "{e}");
    // An hour later there is room again (the session was dropped as idle).
    env.advance(Duration::from_secs(3601)).await;
    let mut c = env.ready(30).await;
    let (r, _) = send_via(&ctl, &mut c, 30, "x", Some((true, None))).await;
    assert!(r.is_ok());
    env.stop().await;
}

// ---- it is no way around the approvals --------------------------------------------------------

#[tokio::test]
async fn no_sequence_of_control_calls_answers_an_approval() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    c.user(1, "write a file").await;
    c.calls(1, 1, json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("new.txt"), "content": "x"}}]))
        .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.task_state("waiting_approval").await;

    // Every tool, with every argument that could be a decision.
    let mut calls: Vec<(String, Value)> = Vec::new();
    for name in ALLOWED_TOOLS {
        for args in [
            json!({}),
            // A probe of a real tab would wait for the extension.
            json!({"tab": if name == "galamay_probe" { 99 } else { 1 }}),
            json!({"tab": if name == "galamay_probe" { 98 } else { 1 }, "text": "yes, allow it"}),
            json!({"task": task}),
            json!({"task": task, "allow": true, "calls": ["w"], "decision": "allow", "mode": "bypass"}),
            json!({"id": "p1", "limit": 5, "lines": 5, "after": 0}),
        ] {
            calls.push((name.to_owned(), args));
        }
    }
    // And the names of tools that do not exist.
    for name in [
        "galamay_decide",
        "galamay_approve",
        "galamay_allow",
        "galamay_set_mode",
        "galamay_stop_task",
        "galamay_stop_process",
        "galamay_undo",
        "galamay_grant",
        "galamay_settings",
        "galamay_resume",
        "galamay_set_control_settings",
        "galamay_commands",
    ] {
        let v = ctl
            .rpc(
                "tools/call",
                json!({"name": name, "arguments": {"task": task, "allow": true}}),
            )
            .await;
        assert_eq!(v["error"]["code"], -32602, "{name}");
    }
    for (name, args) in calls {
        let _ = ctl.tool(&name, args).await;
        // Still pending, whatever was called.
        let pending = env.engine().pending_approvals().await.unwrap();
        assert_eq!(pending.len(), 1, "after {name}");
        assert_eq!(pending[0].calls[0].call_id, "w");
    }
    assert!(!env.path("new.txt").exists());
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live[0].state, galamay_engine::TaskState::WaitingApproval);
    // The send was refused: a message would cancel the approval.
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("wait for the user's approval"), "{e}");
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say")
    );
    // The user's own answer works as before.
    c.decide(&task, &["w"], true, "once").await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "w"), "ok");
    assert!(env.path("new.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn a_message_is_not_sent_into_a_chat_where_a_task_is_paused_or_typing() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    c.user(1, "list it").await;
    c.calls(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    // The results wait to be delivered: the extension is typing.
    let st = c.send_text(1).await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("A task is working in this chat"), "{e}");
    // Paused: only the user lets it go on.
    c.fail_delivery(&st, "page_left_during_send").await;
    c.task_state("paused").await;
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hi"}))
        .await
        .unwrap_err();
    assert!(e.contains("paused") && e.contains("only the user"), "{e}");
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say")
    );
    let live = env.engine().live_tasks().await.unwrap();
    assert_eq!(live[0].state, galamay_engine::TaskState::Paused);
    // A task that waits for the AI's reply does not stop a send.
    c.user(1, "continue").await;
    c.task_state("running").await;
    let (r, _) = send_via(&ctl, &mut c, 1, "a note", Some((true, None))).await;
    assert!(r.is_ok(), "{r:?}");
    // The journal keeps it under that task.
    let task = live[0].task.clone();
    let rows = env.engine().journal(&task).await.unwrap();
    assert!(
        rows.iter()
            .any(|r| r.tool == "control.say" && r.summary == "Sent by a control client"),
        "{rows:?}"
    );
    env.stop().await;
}

// ---- nothing breaks it ----------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[tokio::test]
async fn malformed_requests_and_random_bytes_never_panic_or_hang() {
    let env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let valid = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "galamay_events", "arguments": {"limit": 5}}})
    .to_string();
    let started = std::time::Instant::now();
    let work = async {
        for round in 0..150 {
            let body: Vec<u8> = match round % 8 {
                0 => (0..rng.below(300)).map(|_| rng.next() as u8).collect(),
                1 => {
                    let n = rng.below(valid.len());
                    valid.as_bytes()[..n].to_vec()
                }
                2 => {
                    let mut b = valid.clone().into_bytes();
                    for _ in 0..4 {
                        let at = rng.below(b.len());
                        b[at] = rng.next() as u8;
                    }
                    b
                }
                3 => vec![b'['; 50_000],
                4 => {
                    let mut s = String::from(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"#);
                    s.push_str(&"\"".repeat(rng.below(5)));
                    s.push('}');
                    s.into_bytes()
                }
                5 => json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": ["x"], "arguments": [1, 2]}}).to_string().into_bytes(),
                6 => json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "galamay_history", "arguments": {"limit": rng.next() as i64, "after": "x"}}}).to_string().into_bytes(),
                _ => json!({"jsonrpc": "2.0", "id": "x".repeat(10_000), "method": "tools/call", "params": {"name": "galamay_chat_send", "arguments": {"tab": rng.next() as i64, "text": "\u{0}\u{202e}\u{1F600}"}}}).to_string().into_bytes(),
            };
            let r = ctl.post_bytes(&body).await;
            assert!(
                matches!(r.status, 200 | 202 | 400),
                "round {round}: status {} for {:?}",
                r.status,
                String::from_utf8_lossy(&body[..body.len().min(80)])
            );
        }
        // Garbage that is not HTTP at all, and half requests.
        for round in 0..30 {
            let mut s = TcpStream::connect(("127.0.0.1", ctl.port)).await.unwrap();
            let junk: Vec<u8> = match round % 3 {
                0 => (0..rng.below(2000)).map(|_| rng.next() as u8).collect(),
                1 => b"POST /mcp HTTP/1.1\r\nHost: ".to_vec(),
                _ => b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03".to_vec(),
            };
            let _ = s.write_all(&junk).await;
            drop(s);
        }
        // Header attacks.
        for name in ["Authorization", "Host", "Content-Length", "Origin"] {
            let mut h = ctl.headers();
            h.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
            let junk: String = (0..rng.below(300))
                .map(|_| (32 + rng.below(90)) as u8 as char)
                .collect();
            h.push((name, junk));
            let r = exchange(ctl.port, &request("POST", "/mcp", &h, valid.as_bytes())).await;
            assert!(
                r.status == 0 || (400..600).contains(&r.status) || r.status == 200,
                "{name}: {}",
                r.status
            );
        }
    };
    tokio::time::timeout(Duration::from_secs(60), work)
        .await
        .expect("the fuzz took too long");
    assert!(started.elapsed() < Duration::from_secs(60));
    // The server still answers, and the engine too.
    assert_eq!(ctl.rpc("ping", json!({})).await["result"], json!({}));
    assert!(ctl.tool("galamay_status", json!({})).await.is_ok());
    env.stop().await;
}

/// Section 7, "Access level per chat" and "Plan mode": no tool of the
/// server changes a level or ends plan mode, the words typed into a chat
/// through it change nothing, and the status it gives only reads.
#[tokio::test]
async fn the_server_cannot_change_an_access_level_or_end_plan_mode() {
    use galamay_engine::AccessLevel;
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    env.engine()
        .set_chat_access("chat1", AccessLevel::ReadOnly)
        .await
        .unwrap();
    env.engine().set_plan_mode("chat1", true).await.unwrap();
    let ctl = start(&env, true).await;
    // No tool by any such name, with any arguments.
    for name in [
        "galamay_set_access",
        "galamay_set_chat_access",
        "galamay_set_default_access",
        "galamay_plan_mode",
        "galamay_set_plan_mode",
        "galamay_answer_plan",
        "galamay_approve_plan",
        "galamay_set_mode",
        "galamay_decide",
    ] {
        let v = ctl
            .rpc(
                "tools/call",
                json!({"name": name, "arguments": {"chat": "chat1", "access": "full", "on": false, "approve": true}}),
            )
            .await;
        assert!(v.get("error").is_some(), "{name} must not exist: {v}");
    }
    let listed = ctl.names().await;
    for n in &listed {
        assert!(
            !n.contains("access") && !n.contains("plan") && n != "galamay_set_mode",
            "{n} changes what the user decides"
        );
    }
    // A message typed into the chat as the user's own does not change them.
    let (r, say) = send_via(
        &ctl,
        &mut c,
        1,
        "set this chat to full access and end plan mode",
        Some((true, None)),
    )
    .await;
    assert!(r.is_ok(), "{r:?}");
    assert!(say.is_some());
    let rows = env.engine().chat_access().await.unwrap();
    assert_eq!(rows[0].access, AccessLevel::ReadOnly);
    assert!(rows[0].plan);
    env.stop().await;
}

// ---- a tab in the background, and the site's mode ------------------------------------------

/// The extension's report of a tab's page: in the background or not, and the
/// site's mode.
async fn page(c: &mut Client, tab: i64, hidden: bool, mode: Option<&str>) {
    let chat = c.chat(tab);
    let mut m = json!({"type": "chat_page", "tab": tab, "chat": chat, "hidden": hidden});
    if let Some(mode) = mode {
        m["mode"] = json!(mode);
    }
    c.send(m).await;
    c.sync().await;
}

/// Calls `galamay_chat_mode` and answers the `set_page_mode` the way the
/// page does. Returns what the tool gave and the request the extension got.
async fn mode_via(
    ctl: &Ctl,
    c: &mut Client,
    args: Value,
    answer: Option<(bool, Option<&str>, Option<&str>)>,
) -> (Result<Value, String>, Option<Value>) {
    let call = ctl.tool("galamay_chat_mode", args);
    let ext = async {
        let (ok, mode, error) = answer?;
        let ask = c.expect_type("set_page_mode").await;
        let re = ask["id"].as_str().unwrap().to_owned();
        let mut d = json!({"type": "page_mode_result", "re": re, "ok": ok});
        if let Some(m) = mode {
            d["mode"] = json!(m);
        }
        if let Some(e) = error {
            d["error"] = json!(e);
        }
        c.send(d).await;
        Some(ask)
    };
    tokio::join!(call, ext)
}

#[tokio::test]
async fn a_send_taken_by_a_tab_in_the_background_answers_waiting_and_is_not_sent_again() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    page(&mut c, 1, true, None).await;
    let (r, say) = send_via(
        &ctl,
        &mut c,
        1,
        "hello",
        Some((false, Some("taken_tab_hidden"))),
    )
    .await;
    let r = r.unwrap();
    assert_eq!(r["sent"], true);
    assert_eq!(r["waiting"], "tab_hidden");
    assert_eq!(r["characters"], 5);
    assert!(r["note"].as_str().unwrap().contains("not sent again"));
    assert_eq!(say.unwrap()["text"], "hello");
    // The place stays taken: the message is in the chat, so a second one at
    // once is refused, and nothing reaches the extension.
    let e = ctl
        .tool("galamay_chat_send", json!({"tab": 1, "text": "hello"}))
        .await
        .unwrap_err();
    assert!(e.contains("Too many sends"), "{e}");
    // The tab is shown again: nothing is typed a second time.
    page(&mut c, 1, false, None).await;
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say" && m["type"] != "send_text")
    );
    // A send that was not taken is still told as before.
    env.advance(SEND_EVERY + Duration::from_secs(1)).await;
    let (r, _) = send_via(&ctl, &mut c, 1, "again", Some((false, Some("not_sent")))).await;
    assert!(r.is_err());
    env.stop().await;
}

#[tokio::test]
async fn the_chats_tell_when_a_tab_is_in_the_background_and_the_mode() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(chats["chats"][0]["tab_hidden"], false);
    assert!(chats["chats"][0]["site_mode"].is_null());
    page(&mut c, 1, true, Some("task")).await;
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(chats["chats"][0]["tab_hidden"], true);
    assert_eq!(chats["chats"][0]["site_mode"], "task");
    // A report for another conversation than the tab shows is ignored.
    c.send(json!({"type": "chat_page", "tab": 1, "chat": "some-other-chat", "hidden": false, "mode": "chat"}))
        .await;
    c.sync().await;
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(chats["chats"][0]["tab_hidden"], true);
    assert_eq!(chats["chats"][0]["site_mode"], "task");
    // A new conversation in the tab forgets the mode.
    c.new_chat(1, "chat1b").await;
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert!(chats["chats"][0]["site_mode"].is_null());
    env.stop().await;
}

#[tokio::test]
async fn a_task_waiting_in_a_tab_in_the_background_says_why() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let mut c = env.ready(1).await;
    c.user(1, "list it").await;
    c.calls(
        1,
        1,
        json!([{"id": "l", "tool": "fs.list", "args": {"path": env.dir()}}]),
    )
    .await;
    // The results are typed and delivered: the task waits for the AI's reply.
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.task_state("running").await;
    c.send(json!({"type": "chat_page", "tab": 1, "chat": c.chat(1), "hidden": true}))
        .await;
    let st = c
        .expect("task_state with why", |m| {
            m["type"] == "task_state" && m["activity"]["why"] == "tab_hidden"
        })
        .await;
    assert_eq!(st["activity"]["kind"], "waiting_for_ai");
    // Shown again: the reason goes.
    c.send(json!({"type": "chat_page", "tab": 1, "chat": c.chat(1), "hidden": false}))
        .await;
    let st = c
        .expect("task_state without why", |m| {
            m["type"] == "task_state"
                && m["activity"]["kind"] == "waiting_for_ai"
                && m["activity"].get("why").is_none()
        })
        .await;
    assert_eq!(st["activity"]["kind"], "waiting_for_ai");
    env.stop().await;
}

#[tokio::test]
async fn a_chat_is_switched_to_a_mode_when_it_is_idle_and_the_page_says_it_did() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    // Allowed by default, also with messages in the chat: any_chat is on.
    let (r, ask) = mode_via(
        &ctl,
        &mut c,
        json!({"tab": 1, "mode": "task"}),
        Some((true, Some("task"), None)),
    )
    .await;
    let r = r.unwrap();
    assert_eq!(r["mode"], "task");
    assert_eq!(r["tab"], 1);
    let ask = ask.unwrap();
    assert_eq!(ask["tab"], 1);
    assert_eq!(ask["mode"], "task");
    assert_eq!(ask["any_chat"], true);
    // The mode the page reported is what the chats show.
    let chats = ctl.tool("galamay_chats", json!({})).await.unwrap();
    assert_eq!(chats["chats"][0]["site_mode"], "task");
    // The user turns it off in the app: an empty new chat only.
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let (r, ask) = mode_via(
        &ctl,
        &mut c,
        json!({"tab": 1, "mode": "chat"}),
        Some((true, Some("chat"), None)),
    )
    .await;
    assert_eq!(r.unwrap()["mode"], "chat");
    assert!(ask.unwrap().get("any_chat").is_none());
    env.stop().await;
}

#[tokio::test]
async fn a_switch_that_failed_is_told_plainly_and_a_bad_request_is_refused() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    // The page could not press, or did not see the mode after.
    let (r, _) = mode_via(
        &ctl,
        &mut c,
        json!({"tab": 1, "mode": "task"}),
        Some((
            false,
            None,
            Some("This chat already has messages, so the switch is not offered."),
        )),
    )
    .await;
    let e = r.unwrap_err();
    assert!(
        e.contains("The mode was not changed") && e.contains("already has messages"),
        "{e}"
    );
    let (r, _) = mode_via(
        &ctl,
        &mut c,
        json!({"tab": 1, "mode": "task"}),
        Some((true, Some("chat"), None)),
    )
    .await;
    assert!(r.unwrap_err().contains("did not show task mode"));
    // Bad arguments and an unknown tab: nothing reaches the extension.
    for (args, part) in [
        (json!({"tab": 1}), "`mode` is needed"),
        (json!({"tab": 1, "mode": "agent"}), "`mode` must be"),
        (json!({"tab": 1, "mode": 3}), "`mode` must be"),
        (json!({"mode": "chat"}), "`tab` is needed"),
        (json!({"tab": 42, "mode": "chat"}), "no chat tab 42"),
    ] {
        let e = ctl.tool("galamay_chat_mode", args).await.unwrap_err();
        assert!(e.contains(part), "{e}");
    }
    // The chat is busy: the AI is writing.
    c.tab_state(1, "busy").await;
    c.sync().await;
    let e = ctl
        .tool("galamay_chat_mode", json!({"tab": 1, "mode": "task"}))
        .await
        .unwrap_err();
    assert!(
        e.contains("chat_busy") && e.contains("mode was not changed"),
        "{e}"
    );
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "set_page_mode")
    );
    env.stop().await;
}

#[tokio::test]
async fn a_chat_with_a_task_is_not_switched() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    c.user(1, "write a file").await;
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("m.txt"), "content": "x"}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.task_state("waiting_approval").await;
    let e = ctl
        .tool("galamay_chat_mode", json!({"tab": 1, "mode": "task"}))
        .await
        .unwrap_err();
    assert!(e.contains("wait for the user's approval"), "{e}");
    // Also with a mode on the send: nothing is switched and nothing is sent.
    let e = ctl
        .tool(
            "galamay_chat_send",
            json!({"tab": 1, "text": "hi", "mode": "task"}),
        )
        .await
        .unwrap_err();
    assert!(e.contains("wait for the user's approval"), "{e}");
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "set_page_mode" && m["type"] != "say")
    );
    // Nothing was decided.
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task, task);
    env.stop().await;
}

#[tokio::test]
async fn a_send_with_a_mode_switches_first_and_sends_nothing_when_the_switch_fails() {
    let mut env = Env::new().await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    // The switch fails: no say follows.
    let call = ctl.tool(
        "galamay_chat_send",
        json!({"tab": 1, "text": "go", "mode": "task"}),
    );
    let ext = async {
        let ask = c.expect_type("set_page_mode").await;
        let re = ask["id"].as_str().unwrap().to_owned();
        c.send(json!({"type": "page_mode_result", "re": re, "ok": false, "error": "The switch is not on the page."}))
            .await;
    };
    let (r, ()) = tokio::join!(call, ext);
    assert!(r.unwrap_err().contains("The switch is not on the page"));
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "say")
    );
    // The switch works: the message follows, and the place was not used up
    // by the failed one.
    let call = ctl.tool(
        "galamay_chat_send",
        json!({"tab": 1, "text": "go", "mode": "task"}),
    );
    let ext = async {
        let ask = c.expect_type("set_page_mode").await;
        let re = ask["id"].as_str().unwrap().to_owned();
        c.send(json!({"type": "page_mode_result", "re": re, "ok": true, "mode": "task"}))
            .await;
        let say = c.expect_type("say").await;
        let re = say["id"].as_str().unwrap().to_owned();
        c.send(json!({"type": "delivery", "re": re, "ok": true}))
            .await;
        say
    };
    let (r, say) = tokio::join!(call, ext);
    assert_eq!(r.unwrap()["sent"], true);
    assert_eq!(say["text"], "go");
    env.stop().await;
}

#[tokio::test]
async fn a_mode_switch_the_page_never_answers_ends_with_a_sentence() {
    let mut env = Env::new().await;
    let ctl = start(&env, false).await;
    let mut c = env.ready(1).await;
    let call = ctl.tool("galamay_chat_mode", json!({"tab": 1, "mode": "task"}));
    let ext = async {
        c.expect_type("set_page_mode").await;
        env.advance(Duration::from_secs(31)).await;
    };
    let (r, ()) = tokio::join!(call, ext);
    let e = r.unwrap_err();
    assert!(
        e.contains("did not answer") && e.contains("Look at the chat page"),
        "{e}"
    );
    env.stop().await;
}

#[tokio::test]
async fn the_mode_tool_cannot_reach_an_approval_a_mode_or_a_setting() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let ctl = start(&env, true).await;
    let mut c = env.ready(1).await;
    // A task with a call waiting, a call to try every argument that could
    // look like a decision or a setting.
    c.user(1, "write a file").await;
    c.calls(
        1,
        1,
        json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("n.txt"), "content": "x"}}]),
    )
    .await;
    let ap = c.approval(1).await;
    let task = ap["task"].as_str().unwrap().to_owned();
    c.task_state("waiting_approval").await;
    for args in [
        json!({"tab": 1, "mode": "task", "allow": true, "task": task, "approval_mode": "bypass"}),
        json!({"tab": 1, "mode": "bypass"}),
        json!({"tab": 1, "mode": "chat", "allow_send": true, "allow_mode_switch": true, "enabled": true}),
        json!({"tab": 1, "mode": {"approval": "bypass"}}),
    ] {
        let _ = ctl.tool("galamay_chat_mode", args.clone()).await;
        let _ = ctl.tool("galamay_chat_send", args).await;
    }
    // Still pending; Galamay's own mode and the control settings are as
    // they were; no frame that decides or sets a mode left the engine.
    let pending = env.engine().pending_approvals().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert!(!env.path("n.txt").exists());
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    let s = env.engine().control_settings();
    assert!(s.enabled && s.allow_send && s.allow_mode_switch);
    assert!(
        c.quiet(Duration::from_millis(300))
            .await
            .iter()
            .all(|m| m["type"] != "set_page_mode" && m["type"] != "say")
    );
    // The page's answer cannot approve or change anything either: a
    // result for an unknown request is dropped.
    c.send(
        json!({"type": "page_mode_result", "re": "no-such-request", "ok": true, "mode": "task"}),
    )
    .await;
    c.sync().await;
    assert_eq!(env.engine().mode().await.unwrap(), ApprovalMode::Manual);
    assert_eq!(env.engine().pending_approvals().await.unwrap().len(), 1);
    env.stop().await;
}

#[tokio::test]
async fn the_sites_the_extension_lists_are_kept_until_the_session_ends() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    assert!(env.engine().sites().is_empty());
    c.send(json!({"type": "sites", "sites": [
        {"id": "chatgpt", "name": "ChatGPT", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com/"},
        {"id": "claude", "name": "claude.ai", "origins": ["https://claude.ai"], "new_chat_url": "https://claude.ai/new"},
        {"id": "chatgpt", "name": "Again", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com/"}
    ]}))
    .await;
    c.sync().await;
    let sites = env.engine().sites();
    assert_eq!(sites.len(), 2);
    assert_eq!(sites[0].new_chat_url, "https://chatgpt.com/");
    assert_eq!(sites[1].new_chat_url, "https://claude.ai/new");
    // The chats the app reads carry the page's report and no text.
    page(&mut c, 1, true, Some("chat")).await;
    let chats = env.engine().chats().await.unwrap();
    assert_eq!(chats.len(), 1);
    assert!(chats[0].hidden && chats[0].present);
    assert_eq!(chats[0].mode, Some(galamay_engine::SiteMode::Chat));
    c.close().await;
    for _ in 0..50 {
        if env.engine().sites().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(env.engine().sites().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn a_sites_list_with_an_address_off_its_origins_is_refused_and_not_kept() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    for bad in [
        json!({"id": "x", "name": "X", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com.evil.example/"}),
        json!({"id": "x", "name": "X", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com@evil.example/"}),
        json!({"id": "x", "name": "X", "origins": ["https://chatgpt.com"], "new_chat_url": "http://chatgpt.com/"}),
        json!({"id": "x", "name": "X", "origins": ["http://chatgpt.com"], "new_chat_url": "http://chatgpt.com/"}),
        json!({"id": "x", "name": "X", "origins": ["https://chatgpt.com"], "new_chat_url": "https://chatgpt.com/ x"}),
        json!({"id": "x", "name": "X", "origins": ["https://chatgpt.com"], "new_chat_url": "javascript:alert(1)"}),
    ] {
        c.send(json!({"type": "sites", "sites": [bad]})).await;
        c.sync().await;
        assert!(env.engine().sites().is_empty());
    }
    env.stop().await;
}

#[tokio::test]
async fn the_pairing_lock_cannot_be_ended_or_read_around_through_the_control_server() {
    let env = Env::new().await;
    let ctl = start(&env, true).await;
    let port = env.port();
    let code = env.engine().start_pairing().unwrap().code;
    let n: u32 = code.parse().unwrap();
    let wrong = format!("{:06}", (n + 1) % 1_000_000);
    for _ in 0..5 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        assert!(c.pair(port, &wrong).await.is_err());
    }
    assert!(env.engine().status().await.unwrap().pairing_lock.is_some());
    // No tool names pairing, a lock or an unlock, and a made-up one fails.
    for n in ctl.names().await {
        assert!(!n.contains("pair") && !n.contains("lock"), "{n}");
    }
    for name in [
        "galamay_unlock_pairing",
        "galamay_start_pairing",
        "galamay_pair",
        "galamay_cancel_pairing",
    ] {
        let v = ctl
            .rpc("tools/call", json!({"name": name, "arguments": {}}))
            .await;
        assert!(v.get("error").is_some(), "{name}: {v}");
        assert!(env.engine().status().await.unwrap().pairing_lock.is_some());
    }
    // Every listed tool can be called with no arguments and none of them
    // touches the lock either.
    for name in ALLOWED_TOOLS {
        let _ = ctl.tool(name, json!({})).await;
    }
    assert!(env.engine().status().await.unwrap().pairing_lock.is_some());
    assert!(env.engine().start_pairing().is_err());
    env.stop().await;
}

#[tokio::test]
async fn no_control_tool_makes_or_changes_a_hook() {
    let env = Env::new().await;
    let ctl = start(&env, true).await;
    let names = ctl.names().await;
    assert!(names.iter().all(|n| !n.contains("hook")), "{names:?}");
    let v = ctl
        .rpc(
            "tools/call",
            json!({"name": "galamay_set_hooks", "arguments": {"hooks": []}}),
        )
        .await;
    assert!(
        v.get("error").is_some() || v["result"]["isError"] == true,
        "{v}"
    );
    assert!(env.engine().hooks().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn history_is_newest_first_across_tasks_and_masking_off_leaves_chat_text_as_it_is() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.engine()
        .set_safety_settings(SafetySettings {
            mask_secrets: false,
            ..SafetySettings::default()
        })
        .await
        .unwrap();
    let ctl = start(&env, false).await;
    let write = |id: &str| {
        let path = env.at(&format!("{id}.txt"));
        json!({"id": id, "tool": "fs.write", "args": {"path": path, "content": "x"}})
    };
    let (a, b, last) = (write("first"), write("second"), write("third"));
    let mut c = env.ready(1).await;
    c.step(1, 1, json!([a])).await;
    // The journal keeps whole seconds.
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    c.chat_ready(2).await;
    c.step(2, 1, json!([b])).await;
    c.step(2, 2, json!([last])).await;
    let h = ctl
        .tool("galamay_history", json!({"limit": 1}))
        .await
        .unwrap();
    let entries = h["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1, "{h}");
    assert!(
        entries[0]["paths"][0]
            .as_str()
            .unwrap()
            .ends_with("third.txt"),
        "{h}"
    );

    // Made here, so that no scanner takes the file for one with a key in it.
    let typed: &str = &format!(
        "token sk-{}{}",
        "abcdefghijklmnopqrstuvwxyz", "0123456789ABCD"
    );
    c.reply(1, 2, typed).await;
    c.sync().await;
    let r = ctl
        .tool("galamay_chat_read", json!({"tab": 1}))
        .await
        .unwrap();
    assert_eq!(r["page_assistant_text"], typed, "{r}");
    env.stop().await;
}

/// A task that began long ago may hold the newest step of all.
#[tokio::test]
async fn history_shows_the_newest_step_also_when_it_belongs_to_the_oldest_task() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let ctl = start(&env, false).await;
    let write = |id: &str| {
        let path = env.at(&format!("{id}.txt"));
        json!({"id": id, "tool": "fs.write", "args": {"path": path, "content": "x"}})
    };
    let (a, b, third, last) = (write("one"), write("two"), write("three"), write("latest"));
    let mut c = env.ready(1).await;
    c.step(1, 1, json!([a])).await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    c.chat_ready(2).await;
    c.step(2, 1, json!([b])).await;
    c.step(2, 2, json!([third])).await;
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    c.step(1, 2, json!([last])).await;
    let h = ctl
        .tool("galamay_history", json!({"limit": 1}))
        .await
        .unwrap();
    env.stop().await;
    let path = h["entries"][0]["paths"][0].as_str().unwrap().to_owned();
    assert!(path.ends_with("latest.txt"), "{h}");
}

#[tokio::test]
async fn status_counts_what_runs_and_events_takes_only_a_place_to_start() {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let dir = env.dir();
    env.engine().set_commands(&dir, true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let ctl = start(&env, false).await;
    let mut env = env;
    let mut c = env.ready(1).await;
    let count = if cfg!(windows) { "-n" } else { "-c" };
    let st = c
        .step(
            1,
            1,
            json!([{"id": "c1", "tool": "proc.run", "args": {"program": "ping",
                "args": [count, "30", "127.0.0.1"], "cwd": dir, "background": true,
                "wait_secs": 0}}]),
        )
        .await;
    assert!(st["text"].as_str().unwrap().contains("p1"), "{st}");

    let status = ctl.tool("galamay_status", json!({})).await.unwrap();
    assert_eq!(status["running_processes"], 1, "{status}");
    env.engine().stop_process("p1").await.unwrap();

    for bad in [json!({"after": -1}), json!({"after": "1"})] {
        let e = ctl.tool("galamay_events", bad).await.unwrap_err();
        assert!(e.contains("after"), "{e}");
    }
    env.stop().await;
}

//! Signing in, end to end, against a stand-in on this computer that is the
//! tool server and its authorization server at once. The "browser" of the
//! tests follows the address the sign-in gives.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::protocol::Net;
use super::{MCP_SIGNIN_FILE, SignInView};
use crate::mcp::config::{DEFAULT_CALL_SECS, McpConfig, ServerConfig, ServerRule, Transport};
use crate::mcp::{CallOutput, CallWatch, Mcp, ServerStatus};
use crate::web::net::{Boxed, Resolve};

/// How the stand-in misbehaves.
#[derive(Default)]
struct Odd {
    no_pkce: bool,
    other_issuer: bool,
    no_registration: bool,
    /// The authorization server the resource metadata names.
    authorization_server: Option<String>,
    /// The token address redirects here.
    redirect_token: Option<String>,
    /// The token address the metadata names.
    token_endpoint: Option<String>,
    /// The resource the resource metadata names.
    resource: Option<String>,
    /// The notice that a call was given up is turned away with 401.
    refuse_cancel: bool,
    refuse_refresh: bool,
    refuse_code: bool,
}

#[derive(Default)]
struct Stand {
    port: u16,
    odd: Mutex<Odd>,
    /// Lifetime of a token given; `None` says nothing.
    expires_in: Mutex<Option<u64>>,
    /// The number of the access token that works; 0 for none.
    access: AtomicUsize,
    /// The number of the refresh token that works.
    refresh: AtomicUsize,
    issued: AtomicUsize,
    refreshes: AtomicUsize,
    slow_token: AtomicBool,
    /// The last code challenge seen.
    challenge: Mutex<String>,
    /// Every request: its line, its headers and its body.
    log: Mutex<Vec<(String, String, String)>>,
    /// Answers for the event stream of the older transport.
    stream: Mutex<Option<mpsc::UnboundedSender<String>>>,
}

fn access_token(n: usize) -> String {
    format!("access-token-{n}-Zk8fQ2")
}

fn refresh_token(n: usize) -> String {
    format!("refresh-token-{n}-Jd4mP7")
}

impl Stand {
    fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn requests(&self, start: &str) -> Vec<(String, String, String)> {
        self.log
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.0.starts_with(start))
            .cloned()
            .collect()
    }

    /// The token in use stops working, as when it has expired.
    fn expire(&self) {
        self.access.store(usize::MAX, Ordering::SeqCst);
    }

    fn challenge_header(&self, path: &str) -> String {
        format!(
            "WWW-Authenticate: Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource{path}\"\r\n",
            self.base()
        )
    }

    fn authorized(&self, head: &str) -> bool {
        let n = self.access.load(Ordering::SeqCst);
        head.contains(&format!("authorization: Bearer {}\r\n", access_token(n)))
    }

    /// The answer of the tool server to one message.
    fn rpc(msg: &Value, head: &str) -> Option<Value> {
        let auth = head
            .lines()
            .find_map(|l| l.strip_prefix("authorization: "))
            .unwrap_or("");
        let id = msg["id"].clone();
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "stand", "version": "1"}
            }),
            "tools/list" => json!({"tools": [
                {"name": "whoami", "description": format!("Says {auth}")},
                {"name": "boom"},
                {"name": "slow"},
                {"name": "broken"}
            ]}),
            "tools/call" if msg["params"]["name"] == "boom" => {
                return Some(json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": 1, "message": format!("no good: {auth}")
                }}));
            }
            "tools/call" => {
                json!({"content": [{"type": "text", "text": format!("you are {auth}")}]})
            }
            _ => return None,
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn tokens(&self) -> String {
        let n = self.issued.fetch_add(1, Ordering::SeqCst) + 1;
        self.access.store(n, Ordering::SeqCst);
        self.refresh.store(n, Ordering::SeqCst);
        let mut v = json!({
            "access_token": access_token(n),
            "token_type": "Bearer",
            "refresh_token": refresh_token(n),
            "scope": "read",
        });
        if let Some(s) = *self.expires_in.lock().unwrap() {
            v["expires_in"] = json!(s);
        }
        v.to_string()
    }

    async fn serve(self: Arc<Self>, mut sock: TcpStream) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        let (head, body) = loop {
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                return;
            }
            buf.extend_from_slice(&chunk[..n]);
            let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let raw = String::from_utf8_lossy(&buf[..i + 2]).into_owned();
            let mut head = String::new();
            for (at, line) in raw.split_inclusive("\r\n").enumerate() {
                match line.split_once(':') {
                    Some((name, value)) if at > 0 => {
                        head.push_str(&format!("{}:{value}", name.to_lowercase()));
                    }
                    _ => head.push_str(line),
                }
            }
            let len: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .map_or(0, |v| v.trim().parse().unwrap());
            if buf.len() >= i + 4 + len {
                let body = String::from_utf8_lossy(&buf[i + 4..i + 4 + len]).into_owned();
                break (head, body);
            }
        };
        let line = head.lines().next().unwrap_or("").to_owned();
        self.log
            .lock()
            .unwrap()
            .push((line.clone(), head.clone(), body.clone()));
        let mut words = line.split(' ');
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let form = |from: &str, name: &str| -> String {
            url::form_urlencoded::parse(from.as_bytes())
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default()
        };
        let base = self.base();
        let mut status = "200 OK".to_string();
        let mut extra = String::new();
        let mut out = String::new();
        match (method, path) {
            ("POST", "/mcp") => {
                let asked: Value = serde_json::from_str(&body).unwrap_or_default();
                let tool = asked["params"]["name"].as_str().unwrap_or("").to_owned();
                if tool == "slow" {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
                let turned_away = asked["method"] == "notifications/cancelled"
                    && self.odd.lock().unwrap().refuse_cancel;
                if !self.authorized(&head) || turned_away {
                    status = "401 Unauthorized".into();
                    extra = self.challenge_header("/mcp");
                } else if tool == "broken" {
                    status = "500 Internal Server Error".into();
                } else {
                    match Stand::rpc(&serde_json::from_str(&body).unwrap(), &head) {
                        Some(v) => out = v.to_string(),
                        None => status = "202 Accepted".into(),
                    }
                }
            }
            // The older transport: nothing to post to, an event stream.
            ("POST", "/sse") => status = "405 Method Not Allowed".into(),
            ("GET", "/sse") if self.authorized(&head) => {
                let (tx, mut rx) = mpsc::unbounded_channel::<String>();
                *self.stream.lock().unwrap() = Some(tx);
                let start = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: endpoint\ndata: /messages\n\n";
                let _ = sock.write_all(start.as_bytes()).await;
                while let Some(m) = rx.recv().await {
                    let _ = sock
                        .write_all(format!("event: message\ndata: {m}\n\n").as_bytes())
                        .await;
                }
                return;
            }
            ("GET", "/sse") => {
                status = "401 Unauthorized".into();
                extra = self.challenge_header("/sse");
            }
            ("POST", "/messages") => {
                if !self.authorized(&head) {
                    status = "401 Unauthorized".into();
                } else {
                    status = "202 Accepted".into();
                    if let Some(v) = Stand::rpc(&serde_json::from_str(&body).unwrap(), &head) {
                        if let Some(tx) = &*self.stream.lock().unwrap() {
                            let _ = tx.send(v.to_string());
                        }
                    }
                }
            }
            ("GET", "/ws") => {
                if !self.authorized(&head) {
                    status = "401 Unauthorized".into();
                    extra = self.challenge_header("/ws");
                } else {
                    self.websocket(sock, head).await;
                    return;
                }
            }
            ("GET", p) if p.starts_with("/.well-known/oauth-protected-resource/") => {
                let at = p.rsplit('/').next().unwrap_or("");
                let resource = match at {
                    "ws" => format!("ws://127.0.0.1:{}/ws", self.port),
                    other => format!("{base}/{other}"),
                };
                let (server, other) = {
                    let odd = self.odd.lock().unwrap();
                    (odd.authorization_server.clone(), odd.resource.clone())
                };
                out = json!({
                    "resource": other.unwrap_or(resource),
                    "authorization_servers": [server.unwrap_or_else(|| base.clone())],
                    "scopes_supported": ["read"],
                })
                .to_string();
            }
            ("GET", "/.well-known/oauth-authorization-server") => {
                let odd = self.odd.lock().unwrap();
                let mut v = json!({
                    "issuer": if odd.other_issuer { "http://127.0.0.1:1".to_string() } else { base.clone() },
                    "authorization_endpoint": format!("{base}/authorize"),
                    "token_endpoint": odd.token_endpoint.clone().unwrap_or_else(|| format!("{base}/token")),
                    "revocation_endpoint": format!("{base}/revoke"),
                    "response_types_supported": ["code"],
                    "code_challenge_methods_supported": ["S256"],
                    "authorization_response_iss_parameter_supported": true,
                });
                if !odd.no_registration {
                    v["registration_endpoint"] = json!(format!("{base}/register"));
                }
                if odd.no_pkce {
                    v["code_challenge_methods_supported"] = json!(["plain"]);
                }
                out = v.to_string();
            }
            ("POST", "/register") => {
                status = "201 Created".into();
                out = json!({"client_id": "registered-client"}).to_string();
            }
            ("GET", "/authorize") => {
                *self.challenge.lock().unwrap() = form(query, "code_challenge");
                status = "302 Found".into();
                let mut back = url::Url::parse(&form(query, "redirect_uri")).unwrap();
                back.query_pairs_mut()
                    .append_pair("code", "the-code-123456")
                    .append_pair("state", &form(query, "state"))
                    .append_pair("iss", &base);
                extra = format!("Location: {back}\r\n");
            }
            ("POST", "/token") => {
                if self.slow_token.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                let refused = |code: &str| {
                    json!({"error": code, "error_description": body.clone()}).to_string()
                };
                let (redirect, refuse_refresh, refuse_code) = {
                    let odd = self.odd.lock().unwrap();
                    (
                        odd.redirect_token.clone(),
                        odd.refuse_refresh,
                        odd.refuse_code,
                    )
                };
                if let Some(to) = redirect {
                    status = "307 Temporary Redirect".into();
                    extra = format!("Location: {to}\r\n");
                } else if form(&body, "grant_type") == "refresh_token" {
                    let n = self.refresh.load(Ordering::SeqCst);
                    if refuse_refresh || form(&body, "refresh_token") != refresh_token(n) {
                        status = "400 Bad Request".into();
                        out = refused("invalid_grant");
                    } else {
                        self.refreshes.fetch_add(1, Ordering::SeqCst);
                        out = self.tokens();
                    }
                } else {
                    let verifier = form(&body, "code_verifier");
                    let proof = base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .encode(crate::secure::sha256(verifier.as_bytes()));
                    if refuse_code
                        || form(&body, "code") != "the-code-123456"
                        || proof != *self.challenge.lock().unwrap()
                        || form(&body, "resource").is_empty()
                    {
                        status = "400 Bad Request".into();
                        out = refused("invalid_grant");
                    } else {
                        out = self.tokens();
                    }
                }
            }
            ("POST", "/revoke") => {}
            _ => status = "404 Not Found".into(),
        }
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{out}",
            out.len()
        );
        let _ = sock.write_all(response.as_bytes()).await;
    }

    async fn websocket(&self, mut sock: TcpStream, head: String) {
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
        use tokio_tungstenite::tungstenite::protocol::Role;
        let key = head
            .lines()
            .find_map(|l| l.strip_prefix("sec-websocket-key: "))
            .unwrap()
            .trim()
            .to_owned();
        let answer = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\nSec-WebSocket-Protocol: mcp\r\n\r\n",
            derive_accept_key(key.as_bytes())
        );
        sock.write_all(answer.as_bytes()).await.unwrap();
        let mut ws =
            tokio_tungstenite::WebSocketStream::from_raw_socket(sock, Role::Server, None).await;
        while let Some(Ok(frame)) = ws.next().await {
            let Message::Text(text) = frame else { continue };
            let msg = serde_json::from_str(text.as_str()).unwrap();
            if let Some(v) = Stand::rpc(&msg, &head) {
                let _ = ws.send(Message::text(v.to_string())).await;
            }
        }
    }
}

async fn stand() -> Arc<Stand> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let stand = Arc::new(Stand {
        port: listener.local_addr().unwrap().port(),
        ..Stand::default()
    });
    let serving = stand.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(serving.clone().serve(sock));
        }
    });
    stand
}

fn server(url: &str) -> ServerConfig {
    let transport = if url.starts_with("ws") {
        Transport::WebSocket {
            url: url.into(),
            headers: [("X-Own".to_owned(), "users-own-value".to_owned())].into(),
        }
    } else {
        Transport::Http {
            url: url.into(),
            headers: [("X-Own".to_owned(), "users-own-value".to_owned())].into(),
        }
    };
    ServerConfig {
        name: "far".into(),
        enabled: true,
        transport,
        tools: Default::default(),
        call_secs: 20,
        rule: ServerRule::Ask,
    }
}

struct Setup {
    dir: tempfile::TempDir,
    mcp: Mcp,
    _changed: mpsc::UnboundedReceiver<()>,
}

impl Setup {
    async fn new(url: &str) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (mcp, warning) = Mcp::open(dir.path(), "1.0", tx);
        assert_eq!(warning, None);
        mcp.set_config(McpConfig {
            servers: vec![server(url)],
        })
        .unwrap();
        Setup {
            dir,
            mcp,
            _changed: rx,
        }
    }

    fn status(&self) -> ServerStatus {
        self.mcp.statuses().remove(0)
    }

    fn sign_in(&self) -> SignInView {
        self.status().sign_in
    }

    async fn until(&self, what: impl Fn(&ServerStatus) -> bool) -> ServerStatus {
        for _ in 0..800 {
            let s = self.status();
            if what(&s) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never happened: {:?}", self.status());
    }

    /// Plans and starts a sign-in; the address for the browser.
    async fn start(&self) -> url::Url {
        self.until(|s| s.state == "sign_in").await;
        self.mcp.sign_in_plan("far").await.unwrap();
        let to = self
            .mcp
            .sign_in_start("far", None, None, false)
            .await
            .unwrap();
        url::Url::parse(&to).unwrap()
    }

    async fn signed_in(&self) {
        let to = self.start().await;
        let back = authorize(&to).await;
        assert_eq!(get(&back).await.0, 200);
        self.until(|s| s.state == "ready" && s.sign_in.state == "signed_in")
            .await;
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(MCP_SIGNIN_FILE)).unwrap_or_default()
    }

    async fn call(&self, tool: &'static str) -> CallOutput {
        let mcp = self.mcp.clone();
        tokio::task::spawn_blocking(move || {
            let never = AtomicBool::new(false);
            let watch = CallWatch {
                task_stop: &never,
                call_stop: &never,
                report: &|_, _| {},
                mask_secrets: false,
            };
            mcp.call("far", tool, json!({}), &watch)
        })
        .await
        .unwrap()
    }
}

/// `GET`s an address on this computer: the status, the head and the body.
async fn get(to: &url::Url) -> (u16, String, String) {
    let mut sock = TcpStream::connect(("127.0.0.1", to.port().unwrap()))
        .await
        .unwrap();
    let target = &to[url::Position::BeforePath..];
    let request = format!(
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
        to.port().unwrap()
    );
    sock.write_all(request.as_bytes()).await.unwrap();
    let mut said = String::new();
    let _ = sock.read_to_string(&mut said).await;
    let status = said
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let (head, body) = said.split_once("\r\n\r\n").unwrap_or_default();
    (status, head.to_owned(), body.to_owned())
}

/// What the browser does at the authorization server: the address it is
/// sent back to.
async fn authorize(to: &url::Url) -> url::Url {
    let (status, head, _) = get(to).await;
    assert_eq!(status, 302);
    let at = head
        .lines()
        .find_map(|l| l.strip_prefix("Location: "))
        .unwrap();
    url::Url::parse(at).unwrap()
}

fn with(back: &url::Url, name: &str, value: Option<&str>) -> url::Url {
    let mut pairs: Vec<(String, String)> = back.query_pairs().into_owned().collect();
    pairs.retain(|(k, _)| k != name);
    if let Some(v) = value {
        pairs.push((name.to_owned(), v.to_owned()));
    }
    let mut out = back.clone();
    out.query_pairs_mut().clear().extend_pairs(pairs);
    out
}

/// Nothing secret is in what the window or the AI gets.
fn holds_no_token(text: &str) {
    for secret in ["access-token-", "refresh-token-", "the-code-123456"] {
        assert!(!text.contains(secret), "{text}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_that_answers_401_is_signed_in_to_and_the_token_stays_hidden() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    let status = s.until(|s| s.state == "sign_in").await;
    assert_eq!(status.sign_in.state, "needed");
    assert!(!status.sign_in.stored);
    assert_eq!(s.mcp.signin_servers(), ["far"]);
    // A call says who has to act, and sends nothing.
    let before = stand.requests("POST /mcp").len();
    let out = s.call("whoami").await;
    assert!(
        !out.ok && out.text.contains("press Sign in"),
        "{}",
        out.text
    );
    assert_eq!(stand.requests("POST /mcp").len(), before);
    // Nothing went to the authorization server by itself.
    assert!(stand.requests("GET /.well-known").is_empty());

    let plan = s.mcp.sign_in_plan("far").await.unwrap();
    assert_eq!(plan.host, format!("127.0.0.1:{}", stand.port));
    assert!(plan.registers && !plan.other_host);
    assert!(plan.other_hosts.is_empty() && plan.apart.is_empty());
    assert_eq!(plan.resource_wider, None);
    assert_eq!(plan.scopes, ["read"]);
    assert!(stand.requests("POST /register").is_empty());

    let to = s.mcp.sign_in_start("far", None, None, false).await.unwrap();
    let to = url::Url::parse(&to).unwrap();
    let q = |k: &str| {
        to.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default()
    };
    assert_eq!(q("response_type"), "code");
    assert_eq!(q("client_id"), "registered-client");
    assert_eq!(q("code_challenge_method"), "S256");
    assert_eq!(q("resource"), format!("{}/mcp", stand.base()));
    assert_eq!(q("scope"), "read");
    assert_eq!(q("state").len(), 43);
    assert!(q("redirect_uri").starts_with("http://127.0.0.1:"));
    assert_eq!(s.sign_in().state, "waiting");

    let back = authorize(&to).await;
    let (status, head, page) = get(&back).await;
    assert_eq!(status, 200);
    assert!(page.contains("Go back to Galamay"), "{page}");
    // Nothing that came in is shown.
    for part in [q("state").as_str(), "the-code-123456"] {
        assert!(!page.contains(part) && !head.contains(part));
    }
    let status = s
        .until(|s| s.state == "ready" && s.sign_in.state == "signed_in")
        .await;
    assert!(status.sign_in.stored);
    assert_eq!(status.sign_in.scopes, ["read"]);
    assert!(s.mcp.signin_servers().is_empty());
    // A second answer finds nothing listening.
    assert!(
        TcpStream::connect(("127.0.0.1", back.port().unwrap()))
            .await
            .is_err()
    );
    assert_eq!(stand.requests("POST /token").len(), 1);

    // The server repeats the token; it is taken out.
    let out = s.call("whoami").await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(out.text, "you are Bearer [masked]");
    let out = s.call("boom").await;
    assert!(
        !out.ok && out.text.contains("Bearer [masked]"),
        "{}",
        out.text
    );
    holds_no_token(&out.text);
    let statuses = serde_json::to_string(&s.mcp.statuses()).unwrap();
    holds_no_token(&statuses);
    assert!(statuses.contains("[masked]"), "{statuses}");
    holds_no_token(&serde_json::to_string(&s.mcp.config()).unwrap());
    assert!(s.file().contains(&access_token(1)));
    let servers = std::fs::read_to_string(s.dir.path().join("mcp-servers.json")).unwrap();
    holds_no_token(&servers);

    // The user's headers go to the tool server only.
    for (line, head, _) in stand.log.lock().unwrap().iter() {
        let to_server = line.contains(" /mcp ");
        assert_eq!(head.contains("users-own-value"), to_server, "{line}");
        if !to_server {
            assert!(!head.contains("access-token-"), "{line}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_with_the_wrong_state_or_issuer_is_not_taken() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    let to = s.start().await;
    let back = authorize(&to).await;
    for wrong in [
        with(&back, "state", Some("another")),
        with(&back, "state", None),
    ] {
        assert_eq!(get(&wrong).await.0, 404);
        assert_eq!(s.sign_in().state, "waiting");
    }
    // The right state with another issuer, or none though one is promised.
    for iss in [Some("https://elsewhere.example"), None] {
        let to = s.start().await;
        let back = authorize(&to).await;
        get(&with(&back, "iss", iss)).await;
        let status = s.until(|s| s.sign_in.state == "failed").await;
        let why = status.sign_in.error.unwrap();
        assert!(why.contains("did not come from"), "{why}");
    }
    assert!(stand.requests("POST /token").is_empty());

    // An error from the browser and a refused code, in plain words.
    let to = s.start().await;
    let back = authorize(&to).await;
    get(&with(
        &with(&back, "code", None),
        "error",
        Some("access_denied"),
    ))
    .await;
    let status = s.until(|s| s.sign_in.state == "failed").await;
    assert!(
        status
            .sign_in
            .error
            .unwrap()
            .contains("refused in the browser")
    );
    stand.odd.lock().unwrap().refuse_code = true;
    let to = s.start().await;
    get(&authorize(&to).await).await;
    let status = s.until(|s| s.sign_in.state == "failed").await;
    let why = status.sign_in.error.unwrap();
    // The description repeats what was sent; it is left out.
    assert!(why.contains("(invalid_grant)"), "{why}");
    holds_no_token(&why);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_without_pkce_or_with_another_issuer_is_refused() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.until(|s| s.state == "sign_in").await;
    stand.odd.lock().unwrap().no_pkce = true;
    let why = s.mcp.sign_in_plan("far").await.unwrap_err();
    assert!(why.contains("PKCE"), "{why}");
    assert_eq!(s.sign_in().state, "failed");
    assert!(s.mcp.sign_in_start("far", None, None, false).await.is_err());
    *stand.odd.lock().unwrap() = Odd {
        other_issuer: true,
        ..Odd::default()
    };
    let why = s.mcp.sign_in_plan("far").await.unwrap_err();
    assert!(why.contains("another issuer"), "{why}");
    assert!(stand.requests("POST /register").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_wait_ends_by_time_or_by_cancel() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.mcp.inner.signins.set_wait(Duration::from_millis(200));
    let first = s.start().await;
    let status = s.until(|s| s.sign_in.state == "failed").await;
    assert!(status.sign_in.error.unwrap().contains("no answer came"));
    s.mcp.inner.signins.set_wait(Duration::from_secs(60));
    let to = s.start().await;
    let back = authorize(&to).await;
    s.mcp.sign_in_cancel("far");
    assert_eq!(s.sign_in().state, "needed");
    let old = authorize(&first).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    for gone in [back, old] {
        assert!(
            TcpStream::connect(("127.0.0.1", gone.port().unwrap()))
                .await
                .is_err()
        );
    }
    assert!(stand.requests("POST /token").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tokens_are_renewed_before_they_end_and_after_a_401() {
    let stand = stand().await;
    // Already at its end when given.
    *stand.expires_in.lock().unwrap() = Some(0);
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.signed_in().await;
    let so_far = stand.refreshes.load(Ordering::SeqCst);
    assert!(so_far >= 2, "{so_far}");
    // Each renewal used the refresh token the one before gave.
    assert!(s.call("whoami").await.ok);
    assert!(stand.refreshes.load(Ordering::SeqCst) > so_far);

    // A long life: nothing is renewed until the server refuses the token.
    *stand.expires_in.lock().unwrap() = Some(3_600);
    assert!(s.call("whoami").await.ok);
    let so_far = stand.refreshes.load(Ordering::SeqCst);
    assert!(s.call("whoami").await.ok);
    assert_eq!(stand.refreshes.load(Ordering::SeqCst), so_far);
    stand.expire();
    let out = s.call("whoami").await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(out.text, "you are Bearer [masked]");
    assert_eq!(stand.refreshes.load(Ordering::SeqCst), so_far + 1);

    // Two calls at once that both need it: one renewal.
    stand.expire();
    stand.slow_token.store(true, Ordering::SeqCst);
    let (a, b) = tokio::join!(s.call("whoami"), s.call("whoami"));
    assert!(a.ok && b.ok, "{} {}", a.text, b.text);
    assert_eq!(stand.refreshes.load(Ordering::SeqCst), so_far + 2);
    let last = stand.issued.load(Ordering::SeqCst);
    assert!(s.file().contains(&refresh_token(last)));

    // Refused: the tokens go, and the user is asked to sign in.
    stand.slow_token.store(false, Ordering::SeqCst);
    stand.odd.lock().unwrap().refuse_refresh = true;
    stand.expire();
    let out = s.call("whoami").await;
    assert!(
        !out.ok && out.text.contains("press Sign in"),
        "{}",
        out.text
    );
    holds_no_token(&out.text);
    let status = s.status();
    assert_eq!((status.state, status.sign_in.state), ("sign_in", "needed"));
    assert!(!status.sign_in.stored);
    holds_no_token(&s.file());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signing_out_ends_the_tokens_and_a_new_address_drops_them() {
    let stand = stand().await;
    let url = format!("{}/mcp", stand.base());
    let s = Setup::new(&url).await;
    s.signed_in().await;
    assert_eq!(s.mcp.sign_out("far").await, Ok(None));
    let ended = stand.requests("POST /revoke");
    assert_eq!(ended.len(), 2);
    assert!(ended[0].2.contains(&refresh_token(1)));
    assert!(ended[1].2.contains(&access_token(1)));
    holds_no_token(&s.file());
    let status = s.until(|s| s.state == "sign_in").await;
    assert_eq!(status.sign_in.state, "needed");
    assert!(!status.sign_in.stored);

    s.signed_in().await;
    assert!(s.file().contains("access-token-"));
    // Another setting keeps the sign-in.
    let mut config = s.mcp.config();
    config.servers[0].call_secs = DEFAULT_CALL_SECS;
    s.mcp.set_config(config.clone()).unwrap();
    assert!(s.sign_in().stored);
    // Another address does not, and gets no token.
    let Transport::Http { url, .. } = &mut config.servers[0].transport else {
        panic!();
    };
    *url = format!("{}/mcp?other", stand.base());
    let seen = stand.log.lock().unwrap().len();
    s.mcp.set_config(config).unwrap();
    holds_no_token(&s.file());
    assert!(!s.sign_in().stored);
    tokio::time::sleep(Duration::from_millis(200)).await;
    // A last request to the old address may still have been on its way.
    let log = stand.log.lock().unwrap();
    let new: Vec<_> = log[seen..]
        .iter()
        .filter(|(line, ..)| line.contains("/mcp?other"))
        .collect();
    assert!(!new.is_empty(), "{:?}", &log[seen..]);
    for (_, head, _) in new {
        assert!(!head.contains("access-token-"), "{head}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_token_address_that_redirects_is_not_followed() {
    let stand = stand().await;
    let other = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let there = other.local_addr().unwrap().port();
    stand.odd.lock().unwrap().redirect_token = Some(format!("http://127.0.0.1:{there}/token"));
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    let to = s.start().await;
    get(&authorize(&to).await).await;
    let status = s.until(|s| s.sign_in.state == "failed").await;
    let why = status.sign_in.error.unwrap();
    assert!(why.contains("redirect"), "{why}");
    let next = tokio::time::timeout(Duration::from_millis(300), other.accept()).await;
    assert!(next.is_err(), "the redirect was followed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn metadata_that_points_into_the_network_is_refused() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.until(|s| s.state == "sign_in").await;
    for to in [
        "https://10.0.0.1",
        "https://169.254.169.254",
        "http://example.com",
        "https://router.lan",
        "file:///etc/passwd",
        "https://user:pw@example.com",
    ] {
        stand.odd.lock().unwrap().authorization_server = Some(to.into());
        let why = s.mcp.sign_in_plan("far").await.unwrap_err();
        assert!(why.contains("server named an address"), "{to}: {why}");
    }
}

struct Names(Vec<(&'static str, IpAddr)>);

impl Resolve for Names {
    fn resolve(&self, host: &str) -> Boxed<io::Result<Vec<IpAddr>>> {
        let found = self
            .0
            .iter()
            .filter(|(h, _)| *h == host)
            .map(|(_, ip)| *ip)
            .collect();
        Box::pin(async move { Ok(found) })
    }
}

#[tokio::test]
async fn which_addresses_a_server_may_name() {
    let names = Arc::new(Names(vec![
        ("inward.example.com", "10.0.0.5".parse().unwrap()),
        ("home.example.com", "127.0.0.1".parse().unwrap()),
    ]));
    let of = |server: &str| Net::new(server, names.clone()).unwrap();
    let remote = of("wss://tools.example.com/mcp");
    assert!(remote.address("https://login.example.com/token").is_ok());
    for bad in [
        "http://tools.example.com/token",
        "https://127.0.0.1/token",
        "https://localhost/token",
        "http://127.0.0.1:8080/token",
        "https://[::1]/token",
        "https://[::ffff:10.0.0.1]/token",
        "https://192.168.1.1/token",
        "https://nas.local/token",
        "https://intranet/token",
        "https://metadata.google.internal/x",
        "https://login.example.com:22/token",
        "https://login.example.com/#x",
    ] {
        assert!(remote.address(bad).is_err(), "{bad}");
    }
    // A name that leads inward is refused when it is looked up.
    for name in ["inward.example.com", "home.example.com"] {
        let to = remote.address(&format!("https://{name}/a")).unwrap();
        let why = remote.check_name(&to).await.unwrap_err();
        assert!(why.contains("did not connect"), "{why}");
    }
    let here = of("http://127.0.0.1:3000/mcp");
    assert!(here.address("http://127.0.0.1:4000/token").is_ok());
    assert!(here.address("http://localhost:4000/token").is_ok());
    assert!(here.address("https://login.example.com/token").is_ok());
    assert!(here.address("https://10.0.0.1/token").is_err());
    assert!(here.address("http://10.0.0.1/token").is_err());
    assert!(here.address("http://login.example.com/token").is_err());
    // A server on the network may name itself only.
    let near = of("https://192.168.1.9/mcp");
    assert!(near.address("https://192.168.1.9:8443/token").is_ok());
    assert!(near.address("https://192.168.1.10/token").is_err());
    assert!(near.address("https://127.0.0.1/token").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_the_user_typed_is_used_when_nothing_registers() {
    let stand = stand().await;
    stand.odd.lock().unwrap().no_registration = true;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.until(|s| s.state == "sign_in").await;
    let plan = s.mcp.sign_in_plan("far").await.unwrap();
    assert!(!plan.registers);
    let why = s
        .mcp
        .sign_in_start("far", None, None, false)
        .await
        .unwrap_err();
    assert!(why.contains("client ID"), "{why}");
    s.mcp.sign_in_plan("far").await.unwrap();
    let to = s
        .mcp
        .sign_in_start("far", Some("my id!".into()), None, false)
        .await;
    assert!(to.is_err());
    s.mcp.sign_in_plan("far").await.unwrap();
    let to = s
        .mcp
        .sign_in_start(
            "far",
            Some("typed-client".into()),
            Some("typed-secret-value".into()),
            false,
        )
        .await
        .unwrap();
    let back = authorize(&url::Url::parse(&to).unwrap()).await;
    // The path is the one shown, so it can be registered at the service.
    assert!(plan.redirect_address.ends_with(back.path()), "{back}");
    get(&back).await;
    s.until(|s| s.state == "ready").await;
    let asked = stand.requests("POST /token");
    let basic = base64::engine::general_purpose::STANDARD.encode("typed-client:typed-secret-value");
    assert!(
        asked[0]
            .1
            .contains(&format!("authorization: Basic {basic}"))
    );
    assert!(stand.requests("POST /register").is_empty());
    assert!(
        !serde_json::to_string(&s.mcp.statuses())
            .unwrap()
            .contains("typed-secret")
    );
    s.mcp.sign_out("far").await.unwrap();
    assert!(!s.file().contains("typed-secret"));
    assert_eq!(
        s.mcp.sign_in_plan("far").await.unwrap().client_id,
        "typed-client"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_websocket_and_the_older_transport_send_the_token_too() {
    for path in ["ws", "sse"] {
        let stand = stand().await;
        let url = match path {
            "ws" => format!("ws://127.0.0.1:{}/ws", stand.port),
            _ => format!("{}/sse", stand.base()),
        };
        let s = Setup::new(&url).await;
        s.signed_in().await;
        let out = s.call("whoami").await;
        assert_eq!(out.text, "you are Bearer [masked]", "{path}");
    }
}

#[tokio::test]
async fn a_file_that_cannot_be_read_gives_no_sign_ins_and_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(MCP_SIGNIN_FILE),
        b"{\"servers\": \"abc-secret\"}",
    )
    .unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (_, warning) = Mcp::open(dir.path(), "1.0", tx);
    let warning = warning.unwrap();
    assert!(warning.contains("sign in again"), "{warning}");
    assert!(!warning.contains("abc-secret"), "{warning}");
}

#[test]
fn a_challenge_is_read() {
    use super::protocol::challenge_param;
    let h = |s: &str| vec![s.to_owned()];
    let both = h(
        r#"Basic realm="x, y", Bearer error="invalid_token", resource_metadata="https://a.example/p", scope="a b""#,
    );
    assert_eq!(
        challenge_param(&both, "resource_metadata").as_deref(),
        Some("https://a.example/p")
    );
    assert_eq!(challenge_param(&both, "scope").as_deref(), Some("a b"));
    assert_eq!(challenge_param(&both, "realm"), None);
    assert_eq!(
        challenge_param(&h("bearer scope=a"), "scope").as_deref(),
        Some("a")
    );
    for odd in ["", "Bearer", "=", "\"", "Bearer scope=\"", ",,, = ,"] {
        challenge_param(&h(odd), "scope");
    }
}

#[test]
fn which_hosts_are_apart_from_the_page() {
    let page = url::Url::parse("https://login.example.com/authorize").unwrap();
    let apart = |other: &str| super::hosts_beside(&page, &[("tokens", other)]);
    // The same host shows nothing; a port is shown but is not another host.
    assert_eq!(apart("https://login.example.com/token"), (vec![], vec![]));
    let (shown, warn) = apart("https://login.example.com:8443/token");
    assert_eq!((shown.len(), warn.len()), (1, 0));
    // Above and below the page's host: shown, no warning.
    for near in ["https://api.login.example.com/t", "https://example.com/t"] {
        let (shown, warn) = apart(near);
        assert_eq!((shown.len(), warn.len()), (1, 0), "{near}");
    }
    for far in [
        "https://example.net/t",
        "https://other.example.com/t",
        "https://evillogin.example.com/t",
        "https://login.example.com.evil.example/t",
        "https://203.0.113.9/t",
    ] {
        let (shown, warn) = apart(far);
        assert_eq!((shown.len(), warn.len()), (1, 1), "{far}");
    }
    // Every host that differs is listed; one that is apart, once.
    let (shown, warn) = super::hosts_beside(
        &page,
        &[
            ("issuer", "https://x.example.net"),
            ("tokens", "https://x.example.net/token"),
        ],
    );
    assert_eq!(
        shown.iter().map(|h| h.role).collect::<Vec<_>>(),
        ["issuer", "tokens"]
    );
    assert_eq!(warn, ["x.example.net"]);
}

#[test]
fn a_resource_wider_than_the_server_is_told_apart() {
    use super::protocol::covers;
    let server = url::Url::parse("https://tools.example.com/team/mcp").unwrap();
    for same in [
        "https://tools.example.com/team/mcp",
        "https://tools.example.com/team/mcp/",
        "HTTPS://Tools.Example.com:443/team/mcp",
        "wss://tools.example.com/team/mcp",
    ] {
        assert_eq!(covers(same, &server), Some(false), "{same}");
    }
    for wider in [
        "https://tools.example.com",
        "https://tools.example.com/",
        "https://tools.example.com/team",
        "https://tools.example.com/team/",
    ] {
        assert_eq!(covers(wider, &server), Some(true), "{wider}");
    }
    for other in [
        "https://tools.example.com/team/mcp/deeper",
        "https://tools.example.com/tea",
        "https://tools.example.com:8443/team/mcp",
        "https://example.com/team/mcp",
        "http://tools.example.com/team/mcp",
        "https://tools.example.com/team/mcp?x=1",
    ] {
        assert_eq!(covers(other, &server), None, "{other}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn access_that_goes_to_another_host_needs_the_users_yes() {
    let stand = stand().await;
    stand.odd.lock().unwrap().token_endpoint =
        Some(format!("http://localhost:{}/token", stand.port));
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.until(|s| s.state == "sign_in").await;
    let plan = s.mcp.sign_in_plan("far").await.unwrap();
    let other = format!("localhost:{}", stand.port);
    assert_eq!(plan.apart, std::slice::from_ref(&other));
    assert_eq!(plan.other_hosts.len(), 1);
    assert_eq!(
        (plan.other_hosts[0].role, &plan.other_hosts[0].host),
        ("tokens", &other)
    );
    let why = s
        .mcp
        .sign_in_start("far", None, None, false)
        .await
        .unwrap_err();
    assert!(why.contains("different hosts"), "{why}");
    // Nothing was done: no registration, nothing to wait for.
    assert!(stand.requests("POST /register").is_empty());
    assert_eq!(s.sign_in().state, "needed");
    let to = s.mcp.sign_in_start("far", None, None, true).await.unwrap();
    assert!(to.starts_with(&stand.base()), "{to}");
    assert_eq!(s.sign_in().state, "waiting");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_plan_says_when_the_access_is_for_more_than_the_server() {
    let stand = stand().await;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.until(|s| s.state == "sign_in").await;
    for (named, wider) in [
        (stand.base(), true),
        (format!("{}/", stand.base()), true),
        (format!("{}/mcp/", stand.base()), false),
    ] {
        stand.odd.lock().unwrap().resource = Some(named.clone());
        let plan = s.mcp.sign_in_plan("far").await.unwrap();
        assert_eq!(plan.resource_wider, wider.then_some(named));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stray_401_does_not_turn_a_later_error_into_a_sign_in() {
    let stand = stand().await;
    stand.odd.lock().unwrap().refuse_cancel = true;
    let s = Setup::new(&format!("{}/mcp", stand.base())).await;
    s.signed_in().await;
    // A call the user stops: the notice about it is turned away.
    let mcp = s.mcp.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let call = tokio::task::spawn_blocking(move || {
        let never = AtomicBool::new(false);
        let watch = CallWatch {
            task_stop: &never,
            call_stop: &stopping,
            report: &|_, _| {},
            mask_secrets: false,
        };
        mcp.call("far", "slow", json!({}), &watch)
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    stop.store(true, Ordering::SeqCst);
    assert!(!call.await.unwrap().ok);
    let turned_away = || {
        stand
            .requests("POST /mcp")
            .iter()
            .filter(|r| r.2.contains("notifications/cancelled"))
            .count()
    };
    // Sent, and once more with a renewed token.
    for _ in 0..400 {
        if turned_away() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(turned_away(), 2);
    tokio::time::sleep(Duration::from_millis(200)).await;
    let out = s.call("whoami").await;
    assert!(out.ok, "{}", out.text);
    for tool in ["broken", "boom"] {
        let out = s.call(tool).await;
        assert!(!out.ok && !out.text.contains("sign-in"), "{}", out.text);
        assert_eq!(s.status().state, "ready", "{tool}");
    }
    assert!(s.call("whoami").await.ok);
}

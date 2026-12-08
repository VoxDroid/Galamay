//! Helpers shared by the integration tests: a real engine on a free port
//! over a temporary data folder, a real node, and a real WebSocket client
//! that plays the extension.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use galamay_engine::{Access, Engine, EngineConfig, EngineEvent, Limits, ManualClock, NodeOptions};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// The extension origin the tests pair with.
pub const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
/// Another extension's origin.
pub const OTHER_ORIGIN: &str = "chrome-extension://ponmlkjihgfedcbaponmlkjihgfedcba";
/// How long a test waits for something that should happen.
pub const WAIT: Duration = Duration::from_secs(20);
/// How long a test watches for something that must not happen.
pub const QUIET: Duration = Duration::from_millis(400);

/// Paths as the AI writes them: forward slashes.
pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Every entry under `root`: relative path to file bytes, or `None` for a
/// folder.
pub fn snapshot(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let rel = fwd(p.strip_prefix(base).unwrap());
            if e.file_type().unwrap().is_dir() {
                out.insert(rel, None);
                walk(base, &p, out);
            } else {
                out.insert(rel, Some(std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// A `galamay` block with the given calls.
pub fn block(calls: Value) -> String {
    format!(
        "Here is the next step.\n\n```galamay\n{}\n```",
        json!({ "calls": calls })
    )
}

/// One engine on a temporary data folder, with a manual clock and a
/// temporary folder to grant.
pub struct Env {
    pub data: TempDir,
    pub root: TempDir,
    pub clock: Arc<ManualClock>,
    pub engine: Option<Engine>,
    pub events: broadcast::Receiver<EngineEvent>,
    pub token: Option<String>,
    pub node_options: NodeOptions,
    pub limits: Limits,
}

pub fn config(
    data: &Path,
    clock: Arc<ManualClock>,
    opts: NodeOptions,
    limits: Limits,
) -> EngineConfig {
    let mut c = EngineConfig::new(data);
    c.port = Some(0);
    c.clock = clock;
    c.tick = Duration::from_millis(20);
    c.node_options = opts;
    c.limits = limits;
    c.app_version = "9.9.9-test".into();
    c
}

impl Env {
    pub async fn new() -> Env {
        Self::with(NodeOptions::default(), Limits::default()).await
    }

    pub async fn with(node_options: NodeOptions, limits: Limits) -> Env {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let engine = Engine::start(config(
            data.path(),
            clock.clone(),
            node_options.clone(),
            limits.clone(),
        ))
        .await
        .unwrap();
        let events = engine.subscribe();
        Env {
            data,
            root,
            clock,
            engine: Some(engine),
            events,
            token: None,
            node_options,
            limits,
        }
    }

    pub fn engine(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }

    pub fn port(&self) -> u16 {
        self.engine().port()
    }

    /// The granted folder, with forward slashes.
    pub fn dir(&self) -> String {
        fwd(self.root.path())
    }

    /// A path inside the granted folder, with forward slashes.
    pub fn at(&self, rel: &str) -> String {
        format!("{}/{rel}", self.dir())
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    pub fn put(&self, rel: &str, content: &str) {
        let p = self.path(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, content).unwrap();
    }

    pub async fn grant(&self, access: Access) {
        self.engine().add_scope(&self.dir(), access).await.unwrap();
    }

    /// Stops the engine and starts a new one on the same data folder.
    pub async fn restart(&mut self) {
        if let Some(e) = self.engine.take() {
            e.stop().await;
        }
        let engine = Engine::start(config(
            self.data.path(),
            self.clock.clone(),
            self.node_options.clone(),
            self.limits.clone(),
        ))
        .await
        .unwrap();
        self.events = engine.subscribe();
        self.engine = Some(engine);
    }

    /// Pairs a new client with a fresh code and returns the token.
    pub async fn pair(&mut self) -> String {
        let code = self.engine().start_pairing().unwrap().code;
        let mut c = Client::connect(self.port(), Some(ORIGIN)).await.unwrap();
        c.send(json!({"type": "pair", "code": code})).await;
        let paired = c.expect_type("paired").await;
        let token = paired["token"].as_str().unwrap().to_owned();
        self.token = Some(token.clone());
        token
    }

    /// An authenticated session, pairing first if needed.
    pub async fn session(&mut self) -> Client {
        let token = match &self.token {
            Some(t) => t.clone(),
            None => self.pair().await,
        };
        let mut c = Client::connect(self.port(), Some(ORIGIN)).await.unwrap();
        c.send(json!({"type": "hello", "token": token, "ext_version": "1.2.3"}))
            .await;
        c.expect_type("welcome").await;
        c
    }

    /// A session with tab `tab` reported ready and its instructions read.
    pub async fn ready(&mut self, tab: i64) -> Client {
        let mut c = self.session().await;
        c.chat_ready(tab).await;
        c
    }

    /// Waits for an engine event.
    pub async fn event(&mut self, pred: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
        let r = tokio::time::timeout(WAIT, async {
            loop {
                match self.events.recv().await {
                    Ok(e) if pred(&e) => return e,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => panic!("events closed"),
                }
            }
        })
        .await;
        r.expect("event did not come")
    }

    /// Moves the engine's clock and gives it a few ticks to notice.
    pub async fn advance(&self, by: Duration) {
        self.clock.advance(by);
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    pub async fn stop(mut self) {
        if let Some(e) = self.engine.take() {
            e.stop().await;
        }
    }
}

/// What reading the socket gave.
#[derive(Debug)]
pub enum Next {
    Msg(Value),
    Closed(Option<u16>),
}

/// The extension's side of the link.
pub struct Client {
    pub ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    n: u64,
    pub inbox: VecDeque<Value>,
    pub closed: Option<Option<u16>>,
    pub chats: HashMap<i64, String>,
}

impl Client {
    /// Opens `/link` with the given Origin header (none when `None`).
    pub async fn connect(port: u16, origin: Option<&str>) -> Result<Client, tungstenite::Error> {
        Self::connect_path(port, "/link", origin).await
    }

    pub async fn connect_path(
        port: u16,
        path: &str,
        origin: Option<&str>,
    ) -> Result<Client, tungstenite::Error> {
        let mut req = format!("ws://127.0.0.1:{port}{path}")
            .into_client_request()
            .unwrap();
        if let Some(o) = origin {
            req.headers_mut()
                .insert("Origin", HeaderValue::from_str(o).unwrap());
        }
        // The client must be able to send oversized frames for the tests.
        let cfg = WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let (ws, _) = tokio_tungstenite::connect_async_with_config(req, Some(cfg), false).await?;
        Ok(Client {
            ws,
            n: 0,
            inbox: VecDeque::new(),
            closed: None,
            chats: HashMap::new(),
        })
    }

    /// Sends a message, adding `v` and an `id` when missing. Returns the id.
    pub async fn send(&mut self, mut v: Value) -> String {
        self.n += 1;
        let obj = v.as_object_mut().unwrap();
        obj.entry("v").or_insert(json!(1));
        let id = obj
            .entry("id")
            .or_insert_with(|| json!(format!("x{}", self.n)))
            .as_str()
            .unwrap()
            .to_owned();
        self.raw(Message::text(v.to_string())).await;
        id
    }

    /// Sends a frame as is. Errors are ignored: the engine may already have
    /// closed the connection.
    pub async fn raw(&mut self, m: Message) {
        let _ = self.ws.send(m).await;
    }

    async fn read(&mut self, wait: Duration) -> Option<Next> {
        if let Some(c) = self.closed {
            return Some(Next::Closed(c));
        }
        let r = tokio::time::timeout(wait, async {
            loop {
                match self.ws.next().await {
                    None => return Next::Closed(None),
                    Some(Err(_)) => return Next::Closed(None),
                    Some(Ok(Message::Text(t))) => {
                        return Next::Msg(serde_json::from_str(t.as_str()).unwrap());
                    }
                    Some(Ok(Message::Close(f))) => {
                        return Next::Closed(f.map(|f| u16::from(f.code)));
                    }
                    Some(Ok(_)) => {}
                }
            }
        })
        .await
        .ok()?;
        if let Next::Closed(c) = &r {
            self.closed = Some(*c);
        }
        Some(r)
    }

    /// The first message, buffered or new, that matches `pred`. Others stay
    /// buffered in order.
    pub async fn expect(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.inbox.iter().position(&pred) {
            return self.inbox.remove(i).unwrap();
        }
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.read(left).await {
                Some(Next::Msg(v)) if pred(&v) => return v,
                Some(Next::Msg(v)) => self.inbox.push_back(v),
                Some(Next::Closed(c)) => {
                    panic!(
                        "closed ({c:?}) while waiting for {what}; got {:#?}",
                        self.inbox
                    )
                }
                None => panic!("no {what} came; got {:#?}", self.inbox),
            }
        }
    }

    pub async fn expect_type(&mut self, t: &str) -> Value {
        self.expect(t, |v| v["type"] == t).await
    }

    /// Reads for `d` and returns everything that came (buffered first).
    pub async fn quiet(&mut self, d: Duration) -> Vec<Value> {
        let deadline = tokio::time::Instant::now() + d;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                break;
            }
            match self.read(left).await {
                Some(Next::Msg(v)) => self.inbox.push_back(v),
                Some(Next::Closed(_)) | None => break,
            }
        }
        self.inbox.drain(..).collect()
    }

    /// Asserts that no message of type `t` arrives within [`QUIET`].
    pub async fn none_of(&mut self, t: &str) {
        let got = self.quiet(QUIET).await;
        let bad: Vec<&Value> = got.iter().filter(|v| v["type"] == t).collect();
        assert!(bad.is_empty(), "unexpected {t}: {bad:#?}");
        self.inbox.extend(got);
    }

    /// Waits for the engine to close the connection; returns the close code.
    pub async fn closed_with(&mut self) -> Option<u16> {
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.read(left).await {
                Some(Next::Msg(v)) => self.inbox.push_back(v),
                Some(Next::Closed(c)) => return c,
                None => panic!("the connection stayed open"),
            }
        }
    }

    /// The conversation the tests show in `tab`: `chat<tab>` unless
    /// changed with [`Client::new_chat`].
    pub fn chat(&self, tab: i64) -> String {
        self.chats
            .get(&tab)
            .cloned()
            .unwrap_or_else(|| format!("chat{tab}"))
    }

    /// Reports a tab as ready and reads its instructions.
    pub async fn chat_ready(&mut self, tab: i64) -> Value {
        let chat = self.chat(tab);
        self.send(json!({"type": "chat_ready", "tab": tab, "provider": "chatgpt", "chat": chat, "state": "ready"}))
            .await;
        self.expect("instructions", |v| {
            v["type"] == "instructions" && v["tab"] == tab
        })
        .await
    }

    /// Reports a tab with an adapter state, without waiting for anything.
    pub async fn tab_state(&mut self, tab: i64, state: &str) -> String {
        let chat = self.chat(tab);
        self.send(json!({"type": "chat_ready", "tab": tab, "provider": "chatgpt", "chat": chat, "state": state}))
            .await
    }

    /// A new conversation in `tab`.
    pub async fn new_chat(&mut self, tab: i64, chat: &str) -> Value {
        self.chats.insert(tab, chat.to_owned());
        self.chat_ready(tab).await
    }

    pub async fn user(&mut self, tab: i64, text: &str) -> String {
        self.send(json!({"type": "user_message", "tab": tab, "text": text}))
            .await
    }

    pub async fn reply(&mut self, tab: i64, turn: u64, text: &str) -> String {
        let chat = self.chat(tab);
        self.reply_in(tab, &chat, turn, text).await
    }

    /// A reply that names the conversation `chat`.
    pub async fn reply_in(&mut self, tab: i64, chat: &str, turn: u64, text: &str) -> String {
        self.send(json!({"type": "assistant_done", "tab": tab, "chat": chat, "turn": turn, "text": text, "complete": true}))
            .await
    }

    /// The AI's reply with a `galamay` block.
    pub async fn calls(&mut self, tab: i64, turn: u64, calls: Value) -> String {
        self.reply(tab, turn, &block(calls)).await
    }

    pub async fn send_text(&mut self, tab: i64) -> Value {
        self.expect("send_text", |v| v["type"] == "send_text" && v["tab"] == tab)
            .await
    }

    pub async fn approval(&mut self, tab: i64) -> Value {
        self.expect("approval", |v| v["type"] == "approval" && v["tab"] == tab)
            .await
    }

    pub async fn task_state(&mut self, state: &str) -> Value {
        self.expect(state, |v| v["type"] == "task_state" && v["state"] == state)
            .await
    }

    pub async fn error(&mut self, code: &str) -> Value {
        self.expect(code, |v| v["type"] == "error" && v["code"] == code)
            .await
    }

    /// The next `cards` update that carries a card for `call` with `status`.
    pub async fn card(&mut self, call: &str, status: &str) -> Value {
        let found = self
            .expect(&format!("card {call} {status}"), |v| {
                v["type"] == "cards"
                    && v["cards"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|c| c["call_id"] == call && c["status"] == status)
            })
            .await;
        found["cards"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["call_id"] == call && c["status"] == status)
            .unwrap()
            .clone()
    }

    pub async fn deliver(&mut self, send_text: &Value) {
        let re = send_text["id"].as_str().unwrap().to_owned();
        self.send(json!({"type": "delivery", "re": re, "ok": true}))
            .await;
    }

    pub async fn fail_delivery(&mut self, send_text: &Value, error: &str) {
        let re = send_text["id"].as_str().unwrap().to_owned();
        self.send(json!({"type": "delivery", "re": re, "ok": false, "error": error}))
            .await;
    }

    /// Runs one step that needs no approval: reply, results, delivery.
    /// Returns the results message.
    pub async fn step(&mut self, tab: i64, turn: u64, calls: Value) -> Value {
        self.calls(tab, turn, calls).await;
        let st = self.send_text(tab).await;
        self.deliver(&st).await;
        st
    }

    pub async fn decide(
        &mut self,
        task: &str,
        ids: &[&str],
        allow: bool,
        remember: &str,
    ) -> String {
        self.send(json!({"type": "decision", "task": task, "call_ids": ids, "allow": allow, "remember": remember}))
            .await
    }

    /// A round trip through the engine's harness, so every message sent
    /// before has been handled.
    pub async fn sync(&mut self) {
        let id = self
            .send(json!({"type": "stop", "task": "t-sync-probe"}))
            .await;
        self.expect("sync", |v| v["type"] == "error" && v["re"] == id.as_str())
            .await;
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
        // Let the engine see it.
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Sends raw bytes over TCP and returns everything the server answered
/// until it closed or went quiet.
pub async fn raw_http(port: u16, request: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    // The server may close before reading everything.
    let _ = s.write_all(request.as_bytes()).await;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), s.read_to_end(&mut buf)).await;
    String::from_utf8_lossy(&buf).into_owned()
}

/// A well-formed upgrade request with the given path, Host and Origin.
pub fn upgrade_request(path: &str, host: &str, origin: Option<&str>) -> String {
    let mut r = format!(
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n"
    );
    if let Some(o) = origin {
        r.push_str(&format!("Origin: {o}\r\n"));
    }
    r.push_str("\r\n");
    r
}

/// The text of a results message's result for `id`, with its header.
pub fn result_of(text: &str, id: &str) -> String {
    let start = text
        .find(&format!("[result id={id} "))
        .unwrap_or_else(|| panic!("no result for {id} in {text}"));
    let rest = &text[start..];
    let end = rest.find("[/result]").unwrap();
    rest[..end].to_owned()
}

/// The status in a result header.
pub fn status_of(text: &str, id: &str) -> String {
    let r = result_of(text, id);
    let s = r.find("status=").unwrap() + "status=".len();
    r[s..].split(']').next().unwrap().to_owned()
}

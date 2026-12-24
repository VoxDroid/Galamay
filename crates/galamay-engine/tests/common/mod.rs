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
use galamay_protocol::auth::{self, Label, Party, Role};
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
    /// The link key the test extension holds after pairing.
    pub token: Option<[u8; 32]>,
    pub node_options: NodeOptions,
    pub limits: Limits,
    /// [`EngineConfig::home_as_tilde`] for the next restart.
    pub home_as_tilde: bool,
    /// Where the extra tools reach the system; fakes in the tests that use
    /// them, nothing otherwise.
    pub extras: galamay_engine::ExtraBackends,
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
    // Not the real check: a test must not depend on who runs it (a CI
    // runner is an administrator). Tests of the refusal set `Some(true)`.
    c.elevated = Some(false);
    c
}

impl Env {
    pub async fn new() -> Env {
        Self::with(NodeOptions::default(), Limits::default()).await
    }

    pub async fn with(node_options: NodeOptions, limits: Limits) -> Env {
        Self::build(
            node_options,
            limits,
            galamay_engine::ExtraBackends::unavailable(),
        )
        .await
    }

    /// An engine whose extra tools reach `extras` (fakes).
    pub async fn with_extras(extras: galamay_engine::ExtraBackends) -> Env {
        Self::build(NodeOptions::default(), Limits::default(), extras).await
    }

    async fn build(
        node_options: NodeOptions,
        limits: Limits,
        extras: galamay_engine::ExtraBackends,
    ) -> Env {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let clock = Arc::new(ManualClock::new());
        let mut cfg = config(
            data.path(),
            clock.clone(),
            node_options.clone(),
            limits.clone(),
        );
        cfg.extras = extras.clone();
        let engine = Engine::start(cfg).await.unwrap();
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
            home_as_tilde: true,
            extras,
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
        let mut cfg = config(
            self.data.path(),
            self.clock.clone(),
            self.node_options.clone(),
            self.limits.clone(),
        );
        cfg.home_as_tilde = self.home_as_tilde;
        cfg.extras = self.extras.clone();
        let engine = Engine::start(cfg).await.unwrap();
        self.events = engine.subscribe();
        self.engine = Some(engine);
    }

    /// Pairs a new client with a fresh code and returns the link key.
    pub async fn pair(&mut self) -> [u8; 32] {
        let code = self.engine().start_pairing().unwrap().code;
        let mut c = Client::connect(self.port(), Some(ORIGIN)).await.unwrap();
        let token = c.pair(self.port(), &code).await.unwrap();
        self.token = Some(token);
        token
    }

    /// An authenticated session, pairing first if needed.
    pub async fn session(&mut self) -> Client {
        let token = match self.token {
            Some(t) => t,
            None => self.pair().await,
        };
        let mut c = Client::connect(self.port(), Some(ORIGIN)).await.unwrap();
        c.hello(self.port(), &token).await.unwrap();
        c
    }

    /// A session of an extension that does not know `now` on a `say`.
    pub async fn session_without_say_now(&mut self) -> Client {
        let token = match self.token {
            Some(t) => t,
            None => self.pair().await,
        };
        let mut c = Client::connect(self.port(), Some(ORIGIN)).await.unwrap();
        c.hello_as(self.port(), &token, false).await.unwrap();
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

/// A fresh random nonce, as the extension makes one.
pub fn nonce() -> [u8; 32] {
    let mut b = [0u8; 32];
    getrandom::fill(&mut b).unwrap();
    b
}

/// 64 random bytes for a CPace scalar, as the extension draws them.
pub fn seed() -> [u8; 64] {
    let mut b = [0u8; 64];
    getrandom::fill(&mut b).unwrap();
    b
}

/// base64url text of 32 bytes.
pub fn b64(b: &[u8; 32]) -> String {
    auth::encode_b64(b)
}

/// 32 bytes from base64url text; panics on anything else.
pub fn raw32(v: &Value) -> [u8; 32] {
    auth::decode_b64(v.as_str().unwrap()).unwrap()
}

/// 64 bytes from base64url text; panics on anything else.
pub fn raw64(v: &Value) -> [u8; 64] {
    auth::decode_b64_exact::<64>(v.as_str().unwrap()).unwrap()
}

/// How an exchange the test client ran ended, when not as hoped.
#[derive(Debug, Clone, PartialEq)]
pub enum ExchangeEnd {
    /// The engine answered `error` with this code.
    Error(String),
    /// The engine's proof or tag was wrong; the client sent nothing more.
    BadEngineProof,
    /// The engine's share had to be refused; the client sent nothing more.
    BadEngineShare,
    /// The connection closed.
    Closed(Option<u16>),
}

/// The extension's side of the link.
pub struct Client {
    pub ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    origin: Option<String>,
    n: u64,
    pub inbox: VecDeque<Value>,
    pub closed: Option<Option<u16>>,
    pub chats: HashMap<i64, String>,
    /// The `preview` of every call offered in an `approval`, by task and
    /// call id, as the side panel keeps them.
    pub previews: HashMap<(String, String), String>,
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
            origin: origin.map(str::to_owned),
            n: 0,
            inbox: VecDeque::new(),
            closed: None,
            chats: HashMap::new(),
            previews: HashMap::new(),
        })
    }

    /// The next message that answers `id`, or how the connection ended.
    pub async fn answer_to(&mut self, id: &str) -> Result<Value, ExchangeEnd> {
        if let Some(i) = self.inbox.iter().position(|v| v["re"] == id) {
            return Ok(self.inbox.remove(i).unwrap());
        }
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.read(left).await {
                Some(Next::Msg(v)) if v["re"] == id => return Ok(v),
                Some(Next::Msg(v)) => self.inbox.push_back(v),
                Some(Next::Closed(c)) => return Err(ExchangeEnd::Closed(c)),
                None => panic!("no answer to {id}; got {:#?}", self.inbox),
            }
        }
    }

    fn as_error(v: &Value) -> ExchangeEnd {
        ExchangeEnd::Error(v["code"].as_str().unwrap_or("?").to_owned())
    }

    /// The origin this client sent, as the extension knows its own id.
    pub fn origin(&self) -> &str {
        self.origin.as_deref().unwrap_or("")
    }

    /// `pair`, then `pair_share` with this client's CPace share. Returns the
    /// party and the engine's `pair_reply`, or how it ended.
    pub async fn pair_to_reply(
        &mut self,
        port: u16,
        code: &str,
    ) -> Result<(Party, Value), ExchangeEnd> {
        let ne = nonce();
        let id = self.send(json!({"type": "pair", "nonce": b64(&ne)})).await;
        let ch = self.answer_to(&id).await?;
        if ch["type"] != "pair_challenge" {
            return Err(Self::as_error(&ch));
        }
        let ng = raw32(&ch["nonce"]);
        let origin = self.origin().to_owned();
        let party = Party::new(Role::Extension, code, &origin, port, &ne, &ng, &seed()).unwrap();
        let id = self
            .send(json!({"type": "pair_share", "share": b64(&party.share())}))
            .await;
        let reply = self.answer_to(&id).await?;
        if reply["type"] != "pair_reply" {
            return Err(Self::as_error(&reply));
        }
        Ok((party, reply))
    }

    /// Pairing as the extension runs it (section 2): the pairing exchange,
    /// then the session exchange on the same connection, which confirms the
    /// new key to the engine. Returns the key once `welcome` came.
    pub async fn pair(&mut self, port: u16, code: &str) -> Result<[u8; 32], ExchangeEnd> {
        let k = self.pair_exchange(port, code).await?;
        self.hello(port, &k).await?;
        Ok(k)
    }

    /// The pairing exchange alone: `pair`, the share after a
    /// `pair_challenge`, the tag `Ta` after checking the engine's share, and
    /// the link key kept only if the engine's tag `Tb` is right. The engine
    /// holds the key as pending until a session exchange on this connection
    /// confirms it.
    pub async fn pair_exchange(&mut self, port: u16, code: &str) -> Result<[u8; 32], ExchangeEnd> {
        let (party, reply) = self.pair_to_reply(port, code).await?;
        let Some(keys) = party.finish(&raw32(&reply["share"])) else {
            return Err(ExchangeEnd::BadEngineShare);
        };
        let id = self
            .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
            .await;
        let paired = self.answer_to(&id).await?;
        if paired["type"] != "paired" {
            return Err(Self::as_error(&paired));
        }
        if !keys.check_peer_tag(&raw64(&paired["confirm"])) {
            return Err(ExchangeEnd::BadEngineProof);
        }
        Ok(keys.link_key)
    }

    /// The session exchange as the extension runs it (section 2): `hello`
    /// with a nonce, then `prove` only after the engine's proof checked out.
    pub async fn hello(&mut self, port: u16, k: &[u8; 32]) -> Result<Value, ExchangeEnd> {
        self.hello_as(port, k, true).await
    }

    /// `hello`, saying whether the extension knows `now` on a `say`.
    pub async fn hello_as(
        &mut self,
        port: u16,
        k: &[u8; 32],
        say_now: bool,
    ) -> Result<Value, ExchangeEnd> {
        let ne = nonce();
        let mut hello = json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1.2.3"});
        if say_now {
            hello["say_now"] = json!(true);
        }
        let id = self.send(hello).await;
        let ch = self.answer_to(&id).await?;
        if ch["type"] != "challenge" {
            return Err(Self::as_error(&ch));
        }
        let ng = raw32(&ch["nonce"]);
        if !auth::verify(k, Label::LinkEngine, port, &ne, &ng, &raw32(&ch["proof"])) {
            return Err(ExchangeEnd::BadEngineProof);
        }
        let proof = auth::proof(k, Label::LinkExtension, port, &ne, &ng);
        let id = self
            .send(json!({"type": "prove", "proof": b64(&proof)}))
            .await;
        let w = self.answer_to(&id).await?;
        if w["type"] != "welcome" {
            return Err(Self::as_error(&w));
        }
        Ok(w)
    }

    /// Sends a message, adding `v` and an `id` when missing. Returns the id.
    pub async fn send(&mut self, mut v: Value) -> String {
        self.n += 1;
        let obj = v.as_object_mut().unwrap();
        obj.entry("v").or_insert(json!(3));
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
                        let v: Value = serde_json::from_str(t.as_str()).unwrap();
                        if v["type"] == "approval" {
                            let task = v["task"].as_str().unwrap_or("").to_owned();
                            for c in v["calls"].as_array().into_iter().flatten() {
                                self.previews.insert(
                                    (task.clone(), c["call_id"].as_str().unwrap().to_owned()),
                                    c["preview"].as_str().unwrap().to_owned(),
                                );
                            }
                        }
                        return Next::Msg(v);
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
        self.expect_within(WAIT, what, pred).await
    }

    /// [`Self::expect`] for work that takes long on a busy computer.
    pub async fn expect_within(
        &mut self,
        wait: Duration,
        what: &str,
        pred: impl Fn(&Value) -> bool,
    ) -> Value {
        if let Some(i) = self.inbox.iter().position(&pred) {
            return self.inbox.remove(i).unwrap();
        }
        let deadline = tokio::time::Instant::now() + wait;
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

    /// Where in the buffer the first message matching `pred` is, reading
    /// until one comes; nothing is taken out, so the order of arrival can
    /// be compared.
    pub async fn position(&mut self, pred: impl Fn(&Value) -> bool) -> usize {
        if let Some(i) = self.inbox.iter().position(&pred) {
            return i;
        }
        let deadline = tokio::time::Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            match self.read(left).await {
                Some(Next::Msg(v)) => {
                    let hit = pred(&v);
                    self.inbox.push_back(v);
                    if hit {
                        return self.inbox.len() - 1;
                    }
                }
                Some(Next::Closed(c)) => panic!("closed ({c:?}); got {:#?}", self.inbox),
                None => panic!("nothing matching came; got {:#?}", self.inbox),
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
        // A `task_state` that only says what Galamay is doing now, while
        // the task runs, is no change of state.
        let activity_only = |v: &Value| {
            v["type"] == "task_state" && v["state"] == "running" && v["activity"].is_object()
        };
        let bad: Vec<&Value> = got
            .iter()
            .filter(|v| v["type"] == t && !activity_only(v))
            .collect();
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
        self.send_text_within(WAIT, tab).await
    }

    /// [`Self::send_text`] for work that takes long on a busy computer.
    pub async fn send_text_within(&mut self, wait: Duration, tab: i64) -> Value {
        self.expect_within(wait, "send_text", |v| {
            v["type"] == "send_text" && v["tab"] == tab
        })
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
        // A command may be in it: the first start of a shell takes long on a
        // computer that never ran it.
        let st = self.send_text_within(WAIT * 4, tab).await;
        self.deliver(&st).await;
        st
    }

    /// Decides calls with the previews the client was shown. A call never
    /// shown gets a preview of all zeros.
    pub async fn decide(
        &mut self,
        task: &str,
        ids: &[&str],
        allow: bool,
        remember: &str,
    ) -> String {
        let calls: Vec<Value> = ids
            .iter()
            .map(|id| {
                let preview = self
                    .previews
                    .get(&(task.to_owned(), (*id).to_owned()))
                    .cloned()
                    .unwrap_or_else(|| b64(&[0; 32]));
                json!({"call_id": id, "preview": preview})
            })
            .collect();
        self.decide_raw(task, json!(calls), allow, remember).await
    }

    /// Sends a `decision` with `calls` as given.
    pub async fn decide_raw(
        &mut self,
        task: &str,
        calls: Value,
        allow: bool,
        remember: &str,
    ) -> String {
        self.send(json!({"type": "decision", "task": task, "calls": calls, "allow": allow, "remember": remember}))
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

    /// What the engine sent right after `welcome`, in order, up to `synced`
    /// (section 3, "After welcome"); and the `synced` message. Call right
    /// after [`Client::hello`].
    /// The `mode` that comes first is checked and left out; see
    /// [`Client::after_welcome_with_mode`].
    pub async fn after_welcome(&mut self) -> (Vec<Value>, Value) {
        let (_, before, synced) = self.after_welcome_with_mode().await;
        (before, synced)
    }

    /// As [`Client::after_welcome`], with the `mode` message that comes
    /// first, before any task.
    pub async fn after_welcome_with_mode(&mut self) -> (Value, Vec<Value>, Value) {
        let synced = self.expect_type("synced").await;
        let mut before: Vec<Value> = self.inbox.drain(..).collect();
        assert!(
            !before.is_empty() && before[0]["type"] == "mode",
            "the mode does not come first: {before:#?}"
        );
        let mode = before.remove(0);
        assert!(before.iter().all(|m| m["type"] != "mode"), "{before:#?}");
        // The attachment settings follow the mode.
        assert!(
            !before.is_empty() && before[0]["type"] == "settings",
            "the settings do not follow the mode: {before:#?}"
        );
        before.remove(0);
        (mode, before, synced)
    }

    /// Asks for the approval mode `mode` with `set_mode`. Returns the id.
    pub async fn set_mode(&mut self, mode: &str) -> String {
        self.send(json!({"type": "set_mode", "mode": mode})).await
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

/// A small Windows command as the tests write it, in the words of this
/// system: `cmd /c` becomes `sh -c`, and `ping` (which waits) `sleep`.
pub fn native(program: &str, args: &[String]) -> (String, Vec<String>) {
    let sh = |line: String| ("sh".to_owned(), vec!["-c".to_owned(), line]);
    if cfg!(windows) {
        return (program.to_owned(), args.to_vec());
    }
    match (program, args) {
        ("cmd", [c, line]) if c == "/c" => {
            let parts: Vec<String> = line
                .split('&')
                .map(|p| {
                    let p = p.trim();
                    let mut w = p.split(' ');
                    match w.next() {
                        Some("ping") => format!("sleep {}", w.nth(1).unwrap_or("1")),
                        Some("rd") => format!("rm -rf {}", w.next_back().unwrap_or("x")),
                        Some("dir") => "ls".to_owned(),
                        _ => p.to_owned(),
                    }
                })
                .collect();
            sh(parts.join("; "))
        }
        ("ping", [_, n, ..]) => sh(format!("echo Pinging; sleep {n}")),
        _ => (program.to_owned(), args.to_vec()),
    }
}

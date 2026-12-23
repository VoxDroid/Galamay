//! Helpers for the command-layer tests: a real engine over a temporary data
//! folder, driven through [`AppCore`], and a real WebSocket client that plays
//! the browser extension, as the engine's own tests do.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use galamay_desktop::core::{AppCore, CoreOptions};
use galamay_desktop::model::UiEvent;
use galamay_engine::{Access, EngineEvent};
use galamay_protocol::auth::{self, Label, Party, Role};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

pub const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
pub const WAIT: Duration = Duration::from_secs(20);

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

fn raw32(v: &Value) -> [u8; 32] {
    auth::decode_b64(v.as_str().unwrap()).unwrap()
}

fn raw64(v: &Value) -> [u8; 64] {
    auth::decode_b64_exact::<64>(v.as_str().unwrap()).unwrap()
}

pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A `galamay` block with the given calls.
pub fn block(calls: Value) -> String {
    format!(
        "Here is the next step.\n\n```galamay\n{}\n```",
        json!({ "calls": calls })
    )
}

/// An app core on a temporary data folder, plus a temporary folder to grant.
pub struct Env {
    pub data: TempDir,
    pub root: TempDir,
    pub core: Arc<AppCore>,
    pub events: broadcast::Receiver<UiEvent>,
    /// The link key `K` from pairing.
    pub link_key: Option<[u8; 32]>,
}

impl Env {
    pub async fn new() -> Env {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let core = core_at(data.path());
        let events = core.subscribe();
        core.start().await.unwrap();
        Env {
            data,
            root,
            core,
            events,
            link_key: None,
        }
    }

    /// The granted folder, by the name the list of folders has it.
    pub fn dir(&self) -> String {
        // The temporary folder can have two names: a link's on macOS, a short
        // one on Windows.
        let real = std::fs::canonicalize(self.root.path()).unwrap();
        let real = fwd(&real);
        real.strip_prefix("//?/").unwrap_or(&real).to_owned()
    }

    pub fn at(&self, rel: &str) -> String {
        format!("{}/{rel}", self.dir())
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.root.path().join(rel)
    }

    pub async fn grant(&self, access: Access) {
        self.core.add_folder(&self.dir(), access).await.unwrap();
    }

    pub async fn port(&self) -> u16 {
        self.core.status().await.unwrap().port
    }

    /// Pairs a new client with a fresh code from the app (section 2);
    /// returns the link key.
    pub async fn pair(&mut self) -> [u8; 32] {
        let code = self.core.start_pairing().await.unwrap().code;
        let port = self.port().await;
        let mut c = Client::connect(port).await;
        let key = c.pair(port, &code).await;
        self.link_key = Some(key);
        key
    }

    /// An authenticated session, pairing first if needed.
    pub async fn session(&mut self) -> Client {
        let key = match self.link_key {
            Some(t) => t,
            None => self.pair().await,
        };
        let port = self.port().await;
        let mut c = Client::connect(port).await;
        c.hello(port, &key).await;
        c
    }

    /// Waits for an engine event forwarded by the core.
    pub async fn engine_event(&mut self, pred: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
        let r = tokio::time::timeout(WAIT, async {
            loop {
                match self.events.recv().await {
                    Ok(UiEvent::Engine { event }) if pred(&event) => return event,
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => panic!("events closed"),
                }
            }
        })
        .await;
        r.expect("event did not come")
    }

    /// Waits until a task has calls waiting; returns the task id.
    pub async fn pending_task(&mut self) -> String {
        match self
            .engine_event(|e| matches!(e, EngineEvent::ApprovalPending { .. }))
            .await
        {
            EngineEvent::ApprovalPending { task, .. } => task,
            _ => unreachable!(),
        }
    }

    pub async fn stop(self) {
        self.core.shutdown().await;
    }
}

pub fn core_at(dir: &Path) -> Arc<AppCore> {
    AppCore::new(
        dir,
        CoreOptions {
            port: Some(0),
            // Not the real check: a CI runner is an administrator.
            elevated: Some(false),
            ..CoreOptions::default()
        },
    )
}

/// The extension's side of the link.
pub struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    n: u64,
    inbox: VecDeque<Value>,
}

impl Client {
    pub async fn connect(port: u16) -> Client {
        let mut req = format!("ws://127.0.0.1:{port}/link")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("Origin", HeaderValue::from_static(ORIGIN));
        let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        Client {
            ws,
            n: 0,
            inbox: VecDeque::new(),
        }
    }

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
        let _ = self.ws.send(Message::text(v.to_string())).await;
        id
    }

    pub async fn expect(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.inbox.iter().position(&pred) {
            return self.inbox.remove(i).unwrap();
        }
        let r = tokio::time::timeout(WAIT, async {
            loop {
                match self.ws.next().await {
                    Some(Ok(Message::Text(t))) => {
                        let v: Value = serde_json::from_str(t.as_str()).unwrap();
                        if pred(&v) {
                            return v;
                        }
                        self.inbox.push_back(v);
                    }
                    Some(Ok(_)) => {}
                    other => panic!("connection ended while waiting for {what}: {other:?}"),
                }
            }
        })
        .await;
        r.unwrap_or_else(|_| panic!("no {what} came; got {:#?}", self.inbox))
    }

    pub async fn expect_type(&mut self, t: &str) -> Value {
        self.expect(t, |v| v["type"] == t).await
    }

    /// The answer to the message with this id.
    pub async fn answer_to(&mut self, id: &str) -> Value {
        self.expect(id, |v| v["re"] == id).await
    }

    /// The pairing exchange up to the engine's `pair_reply` (section 2):
    /// `pair`, then the extension's CPace share after a `pair_challenge`.
    pub async fn pair_to_reply(&mut self, port: u16, code: &str) -> (Party, Value) {
        let ne = nonce();
        let id = self.send(json!({"type": "pair", "nonce": b64(&ne)})).await;
        let ch = self.answer_to(&id).await;
        assert_eq!(ch["type"], "pair_challenge", "{ch}");
        let ng = raw32(&ch["nonce"]);
        let party = Party::new(Role::Extension, code, ORIGIN, port, &ne, &ng, &seed()).unwrap();
        let id = self
            .send(json!({"type": "pair_share", "share": b64(&party.share())}))
            .await;
        let reply = self.answer_to(&id).await;
        assert_eq!(reply["type"], "pair_reply", "{reply}");
        (party, reply)
    }

    /// Pairing as the extension runs it (section 2): the exchange, then the
    /// session exchange with the new key on the same connection, which is
    /// what makes the engine store the pairing.
    pub async fn pair(&mut self, port: u16, code: &str) -> [u8; 32] {
        let key = self.pair_exchange(port, code).await;
        self.hello(port, &key).await;
        key
    }

    /// The pairing exchange alone (section 2): the tag `Ta` after checking
    /// the engine's share, and the link key kept only if the engine's tag
    /// `Tb` is right. The engine holds the key as pending until a session
    /// exchange on this connection confirms it.
    pub async fn pair_exchange(&mut self, port: u16, code: &str) -> [u8; 32] {
        let (party, reply) = self.pair_to_reply(port, code).await;
        let keys = party
            .finish(&raw32(&reply["share"]))
            .expect("the engine's share is valid");
        let id = self
            .send(json!({"type": "pair_confirm", "confirm": auth::encode_b64(&keys.ta)}))
            .await;
        let paired = self.answer_to(&id).await;
        assert_eq!(paired["type"], "paired", "{paired}");
        assert!(keys.check_peer_tag(&raw64(&paired["confirm"])));
        keys.link_key
    }

    /// The session exchange (section 2) with the link key; returns the
    /// `welcome`.
    pub async fn hello(&mut self, port: u16, key: &[u8; 32]) -> Value {
        let ne = nonce();
        let id = self
            .send(json!({"type": "hello", "nonce": b64(&ne), "ext_version": "1.2.3"}))
            .await;
        let ch = self.answer_to(&id).await;
        assert_eq!(ch["type"], "challenge", "{ch}");
        let ng = raw32(&ch["nonce"]);
        assert!(auth::verify(
            key,
            Label::LinkEngine,
            port,
            &ne,
            &ng,
            &raw32(&ch["proof"])
        ));
        let proof = auth::proof(key, Label::LinkExtension, port, &ne, &ng);
        let id = self
            .send(json!({"type": "prove", "proof": b64(&proof)}))
            .await;
        let w = self.answer_to(&id).await;
        assert_eq!(w["type"], "welcome", "{w}");
        w
    }

    /// A reply too large to send (section 3, "Reply size").
    pub async fn oversize(&mut self, tab: i64, turn: u64, chars: u64) {
        self.send(json!({"type": "assistant_done", "tab": tab, "chat": format!("chat{tab}"), "turn": turn, "oversize": {"chars": chars, "limit": 170_000}, "complete": true}))
            .await;
    }

    pub async fn chat_ready(&mut self, tab: i64) {
        self.send(json!({"type": "chat_ready", "tab": tab, "provider": "chatgpt", "chat": format!("chat{tab}"), "state": "ready"}))
            .await;
        self.expect("instructions", |v| {
            v["type"] == "instructions" && v["tab"] == tab
        })
        .await;
    }

    /// A chat on a named site with a title, as the extension reports it.
    pub async fn chat_ready_on(&mut self, tab: i64, provider: &str, name: &str, title: &str) {
        self.send(json!({"type": "chat_ready", "tab": tab, "provider": provider, "chat": format!("chat{tab}"), "state": "ready", "provider_name": name, "title": title}))
            .await;
        self.expect("instructions", |v| {
            v["type"] == "instructions" && v["tab"] == tab
        })
        .await;
    }

    pub async fn user(&mut self, tab: i64, text: &str) {
        self.send(json!({"type": "user_message", "tab": tab, "text": text}))
            .await;
    }

    pub async fn calls(&mut self, tab: i64, turn: u64, calls: Value) {
        self.send(json!({"type": "assistant_done", "tab": tab, "chat": format!("chat{tab}"), "turn": turn, "text": block(calls), "complete": true}))
            .await;
    }

    /// Answers the next `send_text` for a tab as delivered; returns its text.
    pub async fn deliver_next(&mut self, tab: i64) -> String {
        let st = self
            .expect("send_text", |v| v["type"] == "send_text" && v["tab"] == tab)
            .await;
        let re = st["id"].as_str().unwrap().to_owned();
        self.send(json!({"type": "delivery", "re": re, "ok": true}))
            .await;
        st["text"].as_str().unwrap().to_owned()
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

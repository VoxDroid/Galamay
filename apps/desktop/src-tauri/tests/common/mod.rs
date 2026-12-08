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
    pub token: Option<String>,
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
            token: None,
        }
    }

    pub fn dir(&self) -> String {
        fwd(self.root.path())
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

    /// Pairs a new client with a fresh code from the app; returns the token.
    pub async fn pair(&mut self) -> String {
        let code = self.core.start_pairing().await.unwrap().code;
        let mut c = Client::connect(self.port().await).await;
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
        let mut c = Client::connect(self.port().await).await;
        c.send(json!({"type": "hello", "token": token, "ext_version": "1.2.3"}))
            .await;
        c.expect_type("welcome").await;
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
        obj.entry("v").or_insert(json!(1));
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

    pub async fn chat_ready(&mut self, tab: i64) {
        self.send(json!({"type": "chat_ready", "tab": tab, "provider": "chatgpt", "chat": format!("chat{tab}"), "state": "ready"}))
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

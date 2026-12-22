//! The control server: a small local MCP server (streamable HTTP, answers
//! as plain JSON) with which a developer's own agent can look at Galamay
//! and, when the user allows it, send a message into a chat.
//!
//! It never becomes a way around the user's approvals. It has no tool that
//! answers an approval, grants or removes a folder, changes the approval
//! mode or any setting, turns commands on, stops a task or process, or
//! undoes anything; and it is off until the user turns it on, in the app,
//! through [`crate::Engine::set_control_settings`]. Neither the extension's
//! messages nor a control tool can change that setting.
//!
//! The server listens on `127.0.0.1` only, on a port the system picks. Every
//! request needs the token that is made again at every start and written,
//! with the URL, to `control.json` in the data folder while the server runs.

mod log;
mod tools;

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use galamay_node::Node;
use hyper::body::Incoming;
use hyper::{Method, Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

pub(crate) use log::EventLog;
pub use log::{LOG_SIZE, LogEvent};

use crate::core::{Api, CoreMsg};
use crate::error::EngineError;
use crate::httpgate::{self, Gate, Reply, reply_json, write_atomic};
pub use crate::httpgate::{LOCKOUT_FAILURES, LOCKOUT_FOR, LOCKOUT_WINDOW, MAX_BODY_BYTES};
use crate::procs::Procs;
use crate::safety::SafetySettings;
use crate::shared::Shared;

/// The settings file in the data folder.
pub const CONTROL_SETTINGS_FILE: &str = "control-settings.json";
/// The file that tells a local program where the server is and its token,
/// present only while the server runs.
pub const CONTROL_FILE: &str = "control.json";
/// Most requests handled at the same time; the rest are answered 503.
pub const MAX_IN_FLIGHT: usize = 8;
/// Sends per tab: at most one in this time.
pub const SEND_EVERY: Duration = Duration::from_secs(10);
/// Sends in all: at most [`SENDS_PER_HOUR`] in this time.
pub const SEND_WINDOW: Duration = Duration::from_secs(3600);
/// Sends in all per [`SEND_WINDOW`].
pub const SENDS_PER_HOUR: usize = 30;
/// What the user chose for the control server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlSettings {
    /// Whether the server runs. Off by default.
    #[serde(default)]
    pub enabled: bool,
    /// Whether a control client may send a message into a chat. Off by
    /// default, and meaningful only while the server runs.
    #[serde(default)]
    pub allow_send: bool,
    /// "Let agents switch Gemini between Chat and Task." On by default. On,
    /// a control client may ask a chat that is idle to switch, also when it
    /// already holds messages (where the site's page has a switch to press);
    /// off, only an idle chat that is still empty. This is a change of the
    /// site's page, not of any permission of Galamay's, and Galamay presses
    /// the switch only when an agent asks. Meaningful only while the server
    /// runs.
    #[serde(default = "yes")]
    pub allow_mode_switch: bool,
}

fn yes() -> bool {
    true
}

impl Default for ControlSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            allow_send: false,
            allow_mode_switch: true,
        }
    }
}

impl ControlSettings {
    /// Reads the settings, or the defaults (everything off).
    pub(crate) fn load(dir: &Path) -> ControlSettings {
        std::fs::read(dir.join(CONTROL_SETTINGS_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    /// Writes the settings: a temporary file, then a rename.
    pub(crate) fn save(&self, dir: &Path) -> Result<(), String> {
        write_atomic(
            dir,
            CONTROL_SETTINGS_FILE,
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("the control settings could not be saved ({e})"))
    }
}

/// Where a running control server is and the token it asks for.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlEndpoint {
    /// `http://127.0.0.1:<port>/mcp`.
    pub url: String,
    /// The token to send as `Authorization: Bearer <token>`.
    pub token: String,
}

impl std::fmt::Debug for ControlEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlEndpoint")
            .field("url", &self.url)
            .field("token", &"<hidden>")
            .finish()
    }
}

/// An enum's name as it appears on the wire (`waiting_approval`).
pub(crate) fn snake<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// What the tools work on: the parts of the engine they may read, and
/// the one thing they may ask the core to do (type a message).
pub(crate) struct ControlCtx {
    pub(crate) shared: Arc<Shared>,
    pub(crate) node: Arc<Node>,
    pub(crate) core_tx: mpsc::Sender<CoreMsg>,
    pub(crate) procs: Procs,
    pub(crate) settings: Arc<Mutex<ControlSettings>>,
    pub(crate) safety: Arc<Mutex<SafetySettings>>,
    /// The sends so far, for the rate limits (engine clock).
    sends: Mutex<Vec<(u64, i64, Duration)>>,
    next_send: std::sync::atomic::AtomicU64,
}

impl ControlCtx {
    pub(crate) fn new(
        shared: Arc<Shared>,
        node: Arc<Node>,
        core_tx: mpsc::Sender<CoreMsg>,
        procs: Procs,
        settings: Arc<Mutex<ControlSettings>>,
        safety: Arc<Mutex<SafetySettings>>,
    ) -> Self {
        Self {
            shared,
            node,
            core_tx,
            procs,
            settings,
            safety,
            sends: Mutex::new(Vec::new()),
            next_send: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub(crate) fn allow_send(&self) -> bool {
        lock(&self.settings).allow_send
    }

    pub(crate) fn allow_mode_switch(&self) -> bool {
        lock(&self.settings).allow_mode_switch
    }

    pub(crate) fn masking(&self) -> bool {
        lock(&self.safety).mask_secrets
    }

    pub(crate) async fn ask<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<T>) -> Api,
    ) -> Result<T, EngineError> {
        let (tx, rx) = oneshot::channel();
        self.core_tx
            .send(CoreMsg::Api(make(tx)))
            .await
            .map_err(|_| EngineError::Stopped)?;
        rx.await.map_err(|_| EngineError::Stopped)
    }

    /// Takes a place among the sends for `tab`: refused with the seconds to
    /// wait when the tab sent less than [`SEND_EVERY`] ago or
    /// [`SENDS_PER_HOUR`] were sent in the last hour. The place is given
    /// back with [`ControlCtx::release_send`] when nothing was sent.
    pub(crate) fn reserve_send(&self, tab: i64) -> Result<u64, u64> {
        let now = self.shared.now();
        let mut sends = lock(&self.sends);
        sends.retain(|(_, _, at)| now.saturating_sub(*at) < SEND_WINDOW);
        if let Some(wait) = sends
            .iter()
            .filter(|(_, t, _)| *t == tab)
            .map(|(_, _, at)| (*at + SEND_EVERY).saturating_sub(now))
            .max()
            .filter(|w| !w.is_zero())
        {
            return Err(wait.as_secs() + 1);
        }
        if sends.len() >= SENDS_PER_HOUR {
            let oldest = sends.iter().map(|(_, _, at)| *at).min().unwrap_or(now);
            let wait = (oldest + SEND_WINDOW).saturating_sub(now);
            return Err(wait.as_secs() + 1);
        }
        let id = self.next_send.fetch_add(1, Ordering::Relaxed);
        sends.push((id, tab, now));
        Ok(id)
    }

    pub(crate) fn release_send(&self, id: u64) {
        lock(&self.sends).retain(|(i, _, _)| *i != id);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ---- the running server ------------------------------------------------------

struct Running {
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// The control server of an engine: starts it, stops it and says where it
/// is.
pub(crate) struct Control {
    ctx: Arc<ControlCtx>,
    dir: PathBuf,
    running: tokio::sync::Mutex<Option<Running>>,
    endpoint: Mutex<Option<ControlEndpoint>>,
}

impl Control {
    pub(crate) fn new(ctx: Arc<ControlCtx>, dir: PathBuf) -> Self {
        Self {
            ctx,
            dir,
            running: tokio::sync::Mutex::new(None),
            endpoint: Mutex::new(None),
        }
    }

    pub(crate) fn endpoint(&self) -> Option<ControlEndpoint> {
        lock(&self.endpoint).clone()
    }

    /// Removes a `control.json` left by an earlier run.
    pub(crate) fn remove_stale(&self) {
        let _ = std::fs::remove_file(self.dir.join(CONTROL_FILE));
    }

    /// Makes the server match `enabled`: starts it, with a new token and a
    /// new port, or stops it.
    pub(crate) async fn apply(&self, enabled: bool) -> Result<(), EngineError> {
        let mut running = self.running.lock().await;
        match (enabled, running.is_some()) {
            (true, false) => {
                *running = Some(self.start().await?);
                Ok(())
            }
            (false, true) => {
                self.stop_locked(&mut running).await;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub(crate) async fn stop(&self) {
        let mut running = self.running.lock().await;
        self.stop_locked(&mut running).await;
    }

    async fn stop_locked(&self, running: &mut Option<Running>) {
        if let Some(r) = running.take() {
            let _ = r.stop.send(true);
            let _ = tokio::time::timeout(Duration::from_secs(3), r.task).await;
        }
        *lock(&self.endpoint) = None;
        let _ = std::fs::remove_file(self.dir.join(CONTROL_FILE));
    }

    async fn start(&self) -> Result<Running, EngineError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| EngineError::Io(format!("the control server could not listen ({e})")))?;
        let port = listener
            .local_addr()
            .map_err(|e| EngineError::Io(e.to_string()))?
            .port();
        let mut raw = [0u8; 32];
        crate::secure::fill_random(&mut raw)?;
        let token = crate::secure::hex(&raw);
        let endpoint = ControlEndpoint {
            url: format!("http://127.0.0.1:{port}/mcp"),
            token: token.clone(),
        };
        let bytes =
            serde_json::to_vec_pretty(&endpoint).map_err(|e| EngineError::Io(e.to_string()))?;
        write_atomic(&self.dir, CONTROL_FILE, &bytes).map_err(|e| {
            EngineError::Io(format!(
                "the control server did not start: {CONTROL_FILE} could not be written ({e})"
            ))
        })?;
        let state = Arc::new(ServerState {
            gate: Gate::new(
                self.ctx.shared.clone(),
                port,
                token,
                ("control server", "control"),
                &[Method::POST],
                MAX_IN_FLIGHT,
            ),
            ctx: self.ctx.clone(),
        });
        let (stop, stop_rx) = watch::channel(false);
        let task = tokio::spawn(httpgate::serve(
            listener,
            move |req| handle(state.clone(), req),
            stop_rx,
        ));
        *lock(&self.endpoint) = Some(endpoint);
        self.ctx
            .shared
            .note("control", None, None, "the control server started");
        Ok(Running { stop, task })
    }
}

struct ServerState {
    ctx: Arc<ControlCtx>,
    gate: Gate,
}

/// One request: the checks of [`Gate::enter`], then the body, then JSON-RPC.
async fn handle(state: Arc<ServerState>, req: Request<Incoming>) -> Reply {
    let _in_flight = match state.gate.enter(&req) {
        Ok(f) => f,
        Err(refused) => return *refused,
    };
    let body = match httpgate::body(req).await {
        Ok(b) => b,
        Err(refused) => return *refused,
    };
    match rpc(&state.ctx, &body).await {
        Rpc::Accepted => httpgate::accepted(),
        Rpc::Reply(status, value) => reply_json(status, &value),
    }
}

// ---- JSON-RPC ----------------------------------------------------------------

enum Rpc {
    /// A notification or a response: nothing to answer.
    Accepted,
    Reply(StatusCode, Value),
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

async fn rpc(ctx: &ControlCtx, body: &[u8]) -> Rpc {
    let value: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return Rpc::Reply(
                StatusCode::BAD_REQUEST,
                rpc_error(Value::Null, -32700, "The body is not JSON."),
            );
        }
    };
    let Some(obj) = value.as_object() else {
        let what = if value.is_array() {
            "Batch requests are not supported."
        } else {
            "A request is a JSON object."
        };
        return Rpc::Reply(
            StatusCode::BAD_REQUEST,
            rpc_error(Value::Null, -32600, what),
        );
    };
    let id = obj.get("id").cloned();
    let method = obj.get("method").and_then(Value::as_str);
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Rpc::Reply(
            StatusCode::BAD_REQUEST,
            rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "`jsonrpc` must be \"2.0\".",
            ),
        );
    }
    let Some(method) = method else {
        // A response from the client to a request of ours: we send none.
        if obj.contains_key("result") || obj.contains_key("error") {
            return Rpc::Accepted;
        }
        return Rpc::Reply(
            StatusCode::BAD_REQUEST,
            rpc_error(
                id.unwrap_or(Value::Null),
                -32600,
                "A request needs a `method`.",
            ),
        );
    };
    let Some(id) = id else {
        // A notification.
        return Rpc::Accepted;
    };
    if !(id.is_string() || id.is_number()) {
        return Rpc::Reply(
            StatusCode::BAD_REQUEST,
            rpc_error(Value::Null, -32600, "`id` must be a string or a number."),
        );
    }
    let params = obj.get("params").cloned().unwrap_or(Value::Null);
    let answer = match method {
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = asked
                .filter(|v| crate::mcp::client::KNOWN_VERSIONS.contains(v))
                .unwrap_or(crate::mcp::client::PROTOCOL_VERSION);
            json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "galamay-control", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "Galamay's control server. It shows what Galamay does and, when the user allows it, sends a message into a chat. It cannot answer approvals or change any setting."
            }})
        }
        "ping" => json!({"jsonrpc": "2.0", "id": id, "result": {}}),
        "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": {
            "tools": tools::definitions(ctx.allow_send())
        }}),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Rpc::Reply(
                    StatusCode::OK,
                    rpc_error(id, -32602, "`name` is the tool to call."),
                );
            };
            let args = match params.get("arguments") {
                None | Some(Value::Null) => json!({}),
                Some(a) if a.is_object() => a.clone(),
                Some(_) => {
                    return Rpc::Reply(
                        StatusCode::OK,
                        rpc_error(id, -32602, "`arguments` is an object."),
                    );
                }
            };
            match tools::call(ctx, name, &args).await {
                tools::Outcome::Unknown => {
                    return Rpc::Reply(
                        StatusCode::OK,
                        rpc_error(id, -32602, "There is no such tool."),
                    );
                }
                tools::Outcome::Done(v) => json!({"jsonrpc": "2.0", "id": id, "result": {
                    "content": [{"type": "text", "text": v.to_string()}]
                }}),
                tools::Outcome::Failed(why) => json!({"jsonrpc": "2.0", "id": id, "result": {
                    "isError": true,
                    "content": [{"type": "text", "text": why}]
                }}),
            }
        }
        _ => rpc_error(id, -32601, "Method not found."),
    };
    Rpc::Reply(StatusCode::OK, answer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_off_by_default_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            ControlSettings::load(dir.path()),
            ControlSettings::default()
        );
        assert!(!ControlSettings::default().enabled);
        assert!(!ControlSettings::default().allow_send);
        assert!(ControlSettings::default().allow_mode_switch);
        ControlSettings {
            enabled: true,
            allow_send: true,
            allow_mode_switch: false,
        }
        .save(dir.path())
        .unwrap();
        assert!(ControlSettings::load(dir.path()).allow_send);
        assert!(!ControlSettings::load(dir.path()).allow_mode_switch);
        std::fs::write(dir.path().join(CONTROL_SETTINGS_FILE), "garbage").unwrap();
        assert_eq!(
            ControlSettings::load(dir.path()),
            ControlSettings::default()
        );
        std::fs::write(dir.path().join(CONTROL_SETTINGS_FILE), "{}").unwrap();
        assert_eq!(
            ControlSettings::load(dir.path()),
            ControlSettings::default()
        );
    }

    #[test]
    fn the_token_is_not_in_the_debug_text() {
        let e = ControlEndpoint {
            url: "http://127.0.0.1:1/mcp".into(),
            token: "secret-token".into(),
        };
        assert!(!format!("{e:?}").contains("secret-token"));
    }
}

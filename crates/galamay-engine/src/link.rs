//! The local link (section 2): the WebSocket server.
//!
//! The engine reads the HTTP upgrade request itself, with a size limit and
//! a time limit, checks every rule of section 2 on it, and answers `403`
//! unless all hold. Only then does it answer `101` and hand the socket to
//! `tungstenite` for WebSocket framing, with frames and messages limited to
//! 1 MiB.
//!
//! Each connection runs in its own task: a reader that decodes frames and a
//! writer fed by a bounded queue. `ping` and the messages of the pairing and
//! session exchanges (`pair`, `pair_proof`, `hello`, `prove`) are answered by
//! the connection itself, each only at its place; every other message goes
//! to the core in order, and only after `welcome`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use galamay_protocol::wire::{
    Bytes32, EngineMessage, Envelope, ErrorCode, ExtensionMessage, MAX_FRAME_BYTES, MessageId,
    PathStyle, WireMessage as _, decode,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::config::IDLE_TIMEOUT;
use crate::core::CoreMsg;
use crate::events::EngineEvent;
use crate::mapping::clip;
use crate::pairing::{ClosedWhy, Exchange, PairResult};
use crate::secure::new_nonce;
use crate::shared::{KILL_SHUTDOWN, KILL_SLOW, Kill, Outbound, Shared};

/// The only path the link serves (section 2).
pub const LINK_PATH: &str = "/link";

/// The `Origin` prefix of browser extensions (section 2).
pub const EXTENSION_ORIGIN_PREFIX: &str = "chrome-extension://";

/// Largest HTTP upgrade request head, in bytes.
const MAX_HEAD_BYTES: usize = 8 * 1024;
/// Most headers in the upgrade request.
const MAX_HEADERS: usize = 32;

const FORBIDDEN: &[u8] =
    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// Whether `origin` is a browser extension's origin: the
/// `chrome-extension://` prefix of section 2 followed by an extension id of
/// 1 to 64 ASCII letters and digits. Chrome and Edge ids are 32 letters;
/// anything with a path, a port or other characters is not an origin the
/// browser would send for an extension.
pub(crate) fn origin_is_extension(origin: &str) -> bool {
    origin
        .strip_prefix(EXTENSION_ORIGIN_PREFIX)
        .is_some_and(|id| {
            (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

/// Why an upgrade request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Malformed,
    Method,
    Path,
    Host,
    Origin,
    NotPairedOrigin,
    NotUpgrade,
}

/// An accepted upgrade request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Accepted {
    pub origin: String,
    pub accept_key: String,
}

fn single_header<'a>(req: &'a httparse::Request<'_, '_>, name: &str) -> Option<&'a str> {
    let mut found = None;
    for h in req.headers.iter() {
        if h.name.eq_ignore_ascii_case(name) {
            if found.is_some() {
                return None; // a repeated header is ambiguous: refuse
            }
            found = Some(std::str::from_utf8(h.value).ok()?.trim());
        }
    }
    found
}

fn has_token(value: &str, token: &str) -> bool {
    value
        .split(',')
        .any(|t| t.trim().eq_ignore_ascii_case(token))
}

/// Checks an HTTP upgrade request head against section 2.
pub(crate) fn check_upgrade(
    head: &[u8],
    port: u16,
    paired_origin: Option<&str>,
) -> Result<Accepted, Refusal> {
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut req = httparse::Request::new(&mut headers);
    match req.parse(head) {
        Ok(httparse::Status::Complete(n)) if n == head.len() => {}
        _ => return Err(Refusal::Malformed),
    }
    if req.method != Some("GET") || req.version != Some(1) {
        return Err(Refusal::Method);
    }
    if req.path != Some(LINK_PATH) {
        return Err(Refusal::Path);
    }
    let host = single_header(&req, "host").ok_or(Refusal::Host)?;
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return Err(Refusal::Host);
    }
    let origin = single_header(&req, "origin").ok_or(Refusal::Origin)?;
    if !origin_is_extension(origin) {
        return Err(Refusal::Origin);
    }
    if let Some(paired) = paired_origin {
        if origin != paired {
            return Err(Refusal::NotPairedOrigin);
        }
    }
    let upgrade = single_header(&req, "upgrade").ok_or(Refusal::NotUpgrade)?;
    let connection = single_header(&req, "connection").ok_or(Refusal::NotUpgrade)?;
    let version = single_header(&req, "sec-websocket-version").ok_or(Refusal::NotUpgrade)?;
    let key = single_header(&req, "sec-websocket-key").ok_or(Refusal::NotUpgrade)?;
    if !has_token(upgrade, "websocket")
        || !has_token(connection, "upgrade")
        || version != "13"
        || key.len() != 24
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return Err(Refusal::NotUpgrade);
    }
    Ok(Accepted {
        origin: origin.to_owned(),
        accept_key: derive_accept_key(key.as_bytes()),
    })
}

/// Reads the request head. Returns the head and any bytes after it, or
/// `None` if the peer closed, sent too much, or sent garbage.
async fn read_head(tcp: &mut TcpStream) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = tcp.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        let start = buf.len().saturating_sub(3);
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf[start..].windows(4).position(|w| w == b"\r\n\r\n") {
            let end = start + pos + 4;
            let rest = buf.split_off(end);
            return Some((buf, rest));
        }
        if buf.len() > MAX_HEAD_BYTES {
            return None;
        }
    }
}

/// Accepts connections until `shutdown` turns true.
pub(crate) async fn accept_loop(
    shared: Arc<Shared>,
    listener: TcpListener,
    core_tx: mpsc::Sender<CoreMsg>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        let accepted = tokio::select! {
            r = listener.accept() => r,
            _ = shutdown.changed() => break,
        };
        let Ok((tcp, peer)) = accepted else {
            // Accept errors (for example too many open files) are transient;
            // pause briefly so a persistent error does not spin.
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        if !peer.ip().is_loopback() {
            continue; // cannot happen on a 127.0.0.1 socket; refuse anyway
        }
        let admitted = shared
            .conns()
            .admit(shared.now(), shared.limits.max_connections);
        let Some((id, kill)) = admitted else {
            continue; // dropping the stream closes it
        };
        let _ = tcp.set_nodelay(true);
        tokio::spawn(serve(shared.clone(), core_tx.clone(), tcp, id, kill));
        if *shutdown.borrow() {
            break;
        }
    }
    shared.conns().kill_all(KILL_SHUTDOWN);
}

/// Enforces the time rules on all connections until `shutdown`.
pub(crate) async fn reaper(
    shared: Arc<Shared>,
    tick: Duration,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut interval = tokio::time::interval(tick);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            _ = shutdown.changed() => break,
        }
        let now = shared.now();
        shared
            .conns()
            .reap(now, IDLE_TIMEOUT, shared.limits.unauthenticated_lifetime);
    }
}

/// Removes the connection from the table when its task ends, however it
/// ends.
struct Registration {
    shared: Arc<Shared>,
    id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        self.shared.conns().remove(self.id);
    }
}

/// A token bucket in real time: the message rate limit is a defense, not a
/// protocol rule, so it does not use the injectable clock.
struct Bucket {
    tokens: f64,
    burst: f64,
    per_sec: f64,
    last: Instant,
}

impl Bucket {
    fn new(burst: u32, per_sec: u32) -> Self {
        Self {
            tokens: f64::from(burst),
            burst: f64::from(burst),
            per_sec: f64::from(per_sec),
            last: Instant::now(),
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.per_sec).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

const CLOSE_POLICY: u16 = 1008;

enum Flow {
    Continue,
    Close(Kill),
}

/// Where a connection is in the exchanges of section 2.
enum Stage {
    /// No exchange open: `pair`, `hello` and `ping` are accepted.
    Fresh,
    /// `pair_challenge` sent; only `pair_proof` (or `ping`) may follow.
    PairChallenged(Exchange),
    /// `challenge` sent; only `prove` (or `ping`) may follow.
    HelloChallenged { ex: Exchange, ext_version: String },
    /// `welcome` sent: the session is open.
    Authed,
}

const OUT_OF_PLACE: Kill = Kill {
    code: CLOSE_POLICY,
    reason: "message not allowed at this point of the exchange",
};

struct Conn {
    shared: Arc<Shared>,
    core_tx: mpsc::Sender<CoreMsg>,
    id: u64,
    origin: String,
    out: mpsc::Sender<Outbound>,
    stage: Stage,
}

impl Conn {
    /// Queues a frame. Returns false when the queue is full or closed: the
    /// peer is not reading, and the connection must end.
    fn push(&self, o: Outbound) -> bool {
        self.out.try_send(o).is_ok()
    }

    fn send(&self, message: EngineMessage) -> bool {
        let Some(id) = self.shared.msg_id() else {
            return true;
        };
        let kind = message.type_name();
        match crate::frames::encode_checked(Envelope::new(id, message)) {
            Ok(text) => self.push(Outbound::Text(text)),
            Err(len) => {
                // Ruled out by the limits of section 3, "Frame size".
                self.shared.emit(crate::events::EngineEvent::Warning {
                    message: crate::frames::too_large_warning(kind, len),
                });
                true
            }
        }
    }

    fn error(&self, re: Option<MessageId>, code: ErrorCode, message: impl Into<String>) -> bool {
        self.send(EngineMessage::Error {
            re,
            code,
            message: message.into(),
        })
    }

    async fn on_text(&mut self, text: &str) -> Flow {
        let env = match decode::<ExtensionMessage>(text) {
            Ok(env) => env,
            Err(e) => {
                let Some(code) = e.code() else {
                    return Flow::Close(Kill {
                        code: CLOSE_POLICY,
                        reason: "frame is not a JSON message of at most 1 MiB",
                    });
                };
                if !self.error(e.reply_to().cloned(), code, e.to_string()) {
                    return Flow::Close(KILL_SLOW);
                }
                if !self.authed() {
                    return Flow::Close(Kill {
                        code: CLOSE_POLICY,
                        reason: "message refused before welcome",
                    });
                }
                return Flow::Continue;
            }
        };
        let id = env.id;
        match env.message {
            ExtensionMessage::Ping {} => {
                if !self.send(EngineMessage::Pong { re: id }) {
                    return Flow::Close(KILL_SLOW);
                }
                Flow::Continue
            }
            m @ (ExtensionMessage::Pair { .. }
            | ExtensionMessage::PairProof { .. }
            | ExtensionMessage::Hello { .. }
            | ExtensionMessage::Prove { .. }) => self.on_exchange(id, m).await,
            other => {
                if !self.authed() {
                    return Flow::Close(Kill {
                        code: CLOSE_POLICY,
                        reason: "only the pairing and session exchanges and ping are accepted before welcome",
                    });
                }
                let msg = CoreMsg::Frame {
                    conn: self.id,
                    env: Envelope::new(id, other),
                };
                if self.core_tx.send(msg).await.is_err() {
                    return Flow::Close(KILL_SHUTDOWN);
                }
                Flow::Continue
            }
        }
    }

    fn authed(&self) -> bool {
        matches!(self.stage, Stage::Authed)
    }

    fn keep(ok: bool) -> Flow {
        if ok {
            Flow::Continue
        } else {
            Flow::Close(KILL_SLOW)
        }
    }

    /// A message of the pairing or session exchange (section 2). Each is
    /// accepted only at its place; out of place before `welcome` it is
    /// answered `bad_message` and the connection is closed, after `welcome`
    /// it is only answered.
    async fn on_exchange(&mut self, id: MessageId, m: ExtensionMessage) -> Flow {
        let stage = std::mem::replace(&mut self.stage, Stage::Fresh);
        match (stage, m) {
            (Stage::Fresh, ExtensionMessage::Pair { nonce }) => self.on_pair(id, *nonce.bytes()),
            (Stage::PairChallenged(ex), ExtensionMessage::PairProof { proof }) => {
                self.on_pair_proof(id, &ex, proof.bytes())
            }
            (Stage::Fresh, ExtensionMessage::Hello { nonce, ext_version }) => {
                self.on_hello(id, *nonce.bytes(), &ext_version)
            }
            (Stage::HelloChallenged { ex, ext_version }, ExtensionMessage::Prove { proof }) => {
                self.on_prove(id, &ex, proof.bytes(), &ext_version).await
            }
            (Stage::Authed, m) => {
                self.stage = Stage::Authed;
                Self::keep(self.error(
                    Some(id),
                    ErrorCode::BadMessage,
                    format!(
                        "`{}` is not accepted once the session is open.",
                        m.type_name()
                    ),
                ))
            }
            (_, m) => {
                let _ = self.error(
                    Some(id),
                    ErrorCode::BadMessage,
                    format!(
                        "`{}` is not allowed at this point of the exchange.",
                        m.type_name()
                    ),
                );
                Flow::Close(OUT_OF_PLACE)
            }
        }
    }

    /// `pair`: is pairing open here? Nothing about the code is involved, so
    /// this never counts as an attempt.
    fn on_pair(&mut self, id: MessageId, ne: [u8; 32]) -> Flow {
        let now = self.shared.now();
        let query = self.shared.pairing().query(now);
        if let Err(why) = query {
            if why != ClosedWhy::NoneActive {
                self.shared.emit(EngineEvent::PairingClosed {
                    reason: why.message().into(),
                });
            }
            return Self::keep(self.error(Some(id), ErrorCode::PairingClosed, why.message()));
        }
        let ng = match new_nonce() {
            Ok(n) => n,
            Err(e) => {
                return Self::keep(self.error(
                    Some(id),
                    ErrorCode::Internal,
                    format!("Pairing did not start: {e}"),
                ));
            }
        };
        self.stage = Stage::PairChallenged(Exchange {
            port: self.shared.port,
            ne,
            ng,
        });
        Self::keep(self.send(EngineMessage::PairChallenge {
            re: id,
            nonce: Bytes32::new(ng),
        }))
    }

    fn on_pair_proof(&mut self, id: MessageId, ex: &Exchange, proof: &[u8; 32]) -> Flow {
        let now = self.shared.now();
        let result = self.shared.pairing().attempt(proof, ex, &self.origin, now);
        let ok = match result {
            Ok(PairResult::Paired { token, proof }) => {
                self.shared.emit(EngineEvent::Paired {
                    origin: self.origin.clone(),
                });
                self.shared.emit(EngineEvent::PairingClosed {
                    reason: "An extension paired.".into(),
                });
                self.send(EngineMessage::Paired {
                    re: id,
                    proof: Bytes32::new(proof),
                    token,
                })
            }
            Ok(PairResult::BadCode) => self.error(
                Some(id),
                ErrorCode::BadCode,
                "The code is not right. Check the code in the Galamay app and try again.",
            ),
            Ok(PairResult::Closed(why)) => {
                if why != ClosedWhy::NoneActive {
                    self.shared.emit(EngineEvent::PairingClosed {
                        reason: why.message().into(),
                    });
                }
                self.error(Some(id), ErrorCode::PairingClosed, why.message())
            }
            Err(e) => self.error(
                Some(id),
                ErrorCode::Internal,
                format!("Pairing did not finish: {e}"),
            ),
        };
        Self::keep(ok)
    }

    /// `hello`: answer with the engine's nonce and its proof of `K`, or
    /// `not_paired`.
    fn on_hello(&mut self, id: MessageId, ne: [u8; 32], ext_version: &str) -> Flow {
        let ng = match new_nonce() {
            Ok(n) => n,
            Err(e) => {
                let _ = self.error(
                    Some(id),
                    ErrorCode::Internal,
                    format!("The session could not start: {e}"),
                );
                return Flow::Close(Kill {
                    code: 1011,
                    reason: "internal error",
                });
            }
        };
        let ex = Exchange {
            port: self.shared.port,
            ne,
            ng,
        };
        let proof = {
            let pairing = self.shared.pairing();
            if pairing.is_paired_with(&self.origin) {
                pairing.engine_proof(&ex)
            } else {
                None
            }
        };
        let Some(proof) = proof else {
            let _ = self.error(
                Some(id),
                ErrorCode::NotPaired,
                "This Galamay app is not paired with this extension. Pair it with a code from the app.",
            );
            return Flow::Close(Kill {
                code: CLOSE_POLICY,
                reason: "not paired",
            });
        };
        self.stage = Stage::HelloChallenged {
            ex,
            ext_version: clip(ext_version, 64),
        };
        Self::keep(self.send(EngineMessage::Challenge {
            re: id,
            nonce: Bytes32::new(ng),
            proof: Bytes32::new(proof),
        }))
    }

    /// `prove`: the extension's proof of `K`. Right opens the session.
    async fn on_prove(
        &mut self,
        id: MessageId,
        ex: &Exchange,
        proof: &[u8; 32],
        ext_version: &str,
    ) -> Flow {
        let ok = self
            .shared
            .pairing()
            .check_extension_proof(proof, ex, &self.origin);
        if !ok {
            let _ = self.error(
                Some(id),
                ErrorCode::Unauthorized,
                "The extension's proof is not right. Pair the extension again with a code from the Galamay app.",
            );
            return Flow::Close(Kill {
                code: CLOSE_POLICY,
                reason: "unauthorized",
            });
        }
        self.stage = Stage::Authed;
        self.shared.conns().set_authed(self.id);
        if !self.send(EngineMessage::Welcome {
            re: id,
            app_version: self.shared.app_version.clone(),
            path_style: PathStyle::native(),
        }) {
            return Flow::Close(KILL_SLOW);
        }
        let msg = CoreMsg::SessionOpened {
            conn: self.id,
            tx: self.out.clone(),
            ext_version: ext_version.to_owned(),
        };
        if self.core_tx.send(msg).await.is_err() {
            return Flow::Close(KILL_SHUTDOWN);
        }
        Flow::Continue
    }
}

fn ws_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME_BYTES))
        .max_frame_size(Some(MAX_FRAME_BYTES))
}

async fn serve(
    shared: Arc<Shared>,
    core_tx: mpsc::Sender<CoreMsg>,
    mut tcp: TcpStream,
    id: u64,
    mut kill: watch::Receiver<Option<Kill>>,
) {
    let _reg = Registration {
        shared: shared.clone(),
        id,
    };

    // HTTP upgrade, bounded in size and time.
    let head = tokio::select! {
        r = tokio::time::timeout(shared.limits.handshake_timeout, read_head(&mut tcp)) => r.ok().flatten(),
        _ = kill.changed() => None,
    };
    let Some((head, rest)) = head else {
        return;
    };
    let paired = shared.pairing().paired_origin().map(str::to_owned);
    let accepted = match check_upgrade(&head, shared.port, paired.as_deref()) {
        Ok(a) => a,
        Err(_) => {
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                let _ = tcp.write_all(FORBIDDEN).await;
                let _ = tcp.shutdown().await;
            })
            .await;
            return;
        }
    };
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accepted.accept_key
    );
    let wrote =
        tokio::time::timeout(Duration::from_secs(5), tcp.write_all(response.as_bytes())).await;
    if !matches!(wrote, Ok(Ok(()))) {
        return;
    }
    let ws = WebSocketStream::from_partially_read(tcp, rest, Role::Server, Some(ws_config())).await;
    let (mut sink, mut stream) = ws.split();

    let (out_tx, mut out_rx) = mpsc::channel::<Outbound>(shared.limits.outbound_queue.max(8));
    let writer = tokio::spawn(async move {
        while let Some(o) = out_rx.recv().await {
            match o {
                Outbound::Text(t) => {
                    if sink.send(Message::text(t)).await.is_err() {
                        break;
                    }
                }
                Outbound::Close(k) => {
                    let frame = CloseFrame {
                        code: k.code.into(),
                        reason: k.reason.into(),
                    };
                    let _ = sink.send(Message::Close(Some(frame))).await;
                    let _ = sink.close().await;
                    break;
                }
            }
        }
    });

    let mut conn = Conn {
        shared: shared.clone(),
        core_tx: core_tx.clone(),
        id,
        origin: accepted.origin,
        out: out_tx,
        stage: Stage::Fresh,
    };
    let mut bucket = Bucket::new(shared.limits.rate_burst, shared.limits.rate_per_sec);

    let close: Option<Kill> = loop {
        let next = tokio::select! {
            m = stream.next() => m,
            changed = kill.changed() => {
                let k = if changed.is_ok() { *kill.borrow() } else { None };
                break Some(k.unwrap_or(KILL_SHUTDOWN));
            }
        };
        match next {
            None => break None,
            Some(Err(e)) => {
                use tokio_tungstenite::tungstenite::Error as WsError;
                break match e {
                    WsError::Capacity(_) => Some(Kill {
                        code: CLOSE_POLICY,
                        reason: "frame larger than 1 MiB",
                    }),
                    WsError::Utf8(_) => Some(Kill {
                        code: CLOSE_POLICY,
                        reason: "text frame is not valid UTF-8",
                    }),
                    WsError::Protocol(_) => Some(Kill {
                        code: 1002,
                        reason: "WebSocket protocol error",
                    }),
                    _ => None,
                };
            }
            Some(Ok(Message::Text(t))) => {
                shared.conns().touch(id, shared.now());
                if !bucket.take() {
                    break Some(Kill {
                        code: CLOSE_POLICY,
                        reason: "too many messages",
                    });
                }
                match conn.on_text(t.as_str()).await {
                    Flow::Continue => {}
                    Flow::Close(k) => break Some(k),
                }
            }
            Some(Ok(Message::Binary(_))) => {
                break Some(Kill {
                    code: CLOSE_POLICY,
                    reason: "binary frames are not accepted",
                });
            }
            Some(Ok(Message::Close(_))) => break None,
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
        }
    };

    if let Some(k) = close {
        // The close frame goes after everything already queued (for example
        // the `error` that explains it). A full queue means the peer does
        // not read; then the socket is simply dropped.
        let _ = conn.out.try_send(Outbound::Close(k));
    }
    drop(conn.out);
    let _ = core_tx.send(CoreMsg::ConnClosed { conn: id }).await;
    let mut writer = writer;
    if tokio::time::timeout(Duration::from_secs(2), &mut writer)
        .await
        .is_err()
    {
        writer.abort();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";

    fn request(path: &str, host: &str, origin: Option<&str>, extra: &str) -> Vec<u8> {
        let mut s = format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n");
        if let Some(o) = origin {
            s.push_str(&format!("Origin: {o}\r\n"));
        }
        s.push_str("Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n");
        s.push_str(extra);
        s.push_str("\r\n");
        s.into_bytes()
    }

    #[test]
    fn a_proper_upgrade_is_accepted_with_the_rfc_accept_key() {
        let a = check_upgrade(
            &request("/link", "127.0.0.1:47615", Some(ORIGIN), ""),
            47615,
            None,
        )
        .unwrap();
        assert_eq!(a.origin, ORIGIN);
        assert_eq!(a.accept_key, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert!(
            check_upgrade(
                &request("/link", "localhost:47615", Some(ORIGIN), ""),
                47615,
                None
            )
            .is_ok()
        );
    }

    #[test]
    fn path_must_be_exactly_link() {
        for p in ["/", "/link/", "/Link", "/link?x=1", "//link", "/linkx"] {
            assert_eq!(
                check_upgrade(
                    &request(p, "127.0.0.1:47615", Some(ORIGIN), ""),
                    47615,
                    None
                ),
                Err(Refusal::Path),
                "{p}"
            );
        }
    }

    #[test]
    fn host_must_name_the_loopback_and_this_port() {
        for h in [
            "127.0.0.1:47616",
            "127.0.0.1",
            "evil.example:47615",
            "192.168.1.2:47615",
            "localhost.evil.example:47615",
            "[::1]:47615",
            "",
        ] {
            assert_eq!(
                check_upgrade(&request("/link", h, Some(ORIGIN), ""), 47615, None),
                Err(Refusal::Host),
                "{h}"
            );
        }
    }

    #[test]
    fn a_repeated_host_header_is_refused() {
        let r = request(
            "/link",
            "127.0.0.1:47615",
            Some(ORIGIN),
            "Host: evil.example\r\n",
        );
        assert_eq!(check_upgrade(&r, 47615, None), Err(Refusal::Host));
    }

    #[test]
    fn origin_must_be_a_browser_extension() {
        for o in [
            "https://evil.example",
            "http://127.0.0.1:47615",
            "null",
            "chrome-extension://",
            "chrome-extension://abc/def",
            "chrome-extension://abc:1",
            "moz-extension://abc",
            "CHROME-EXTENSION://abc",
        ] {
            assert_eq!(
                check_upgrade(
                    &request("/link", "127.0.0.1:47615", Some(o), ""),
                    47615,
                    None
                ),
                Err(Refusal::Origin),
                "{o}"
            );
        }
        assert_eq!(
            check_upgrade(&request("/link", "127.0.0.1:47615", None, ""), 47615, None),
            Err(Refusal::Origin)
        );
        let twice = request(
            "/link",
            "127.0.0.1:47615",
            Some(ORIGIN),
            "Origin: chrome-extension://other\r\n",
        );
        assert_eq!(check_upgrade(&twice, 47615, None), Err(Refusal::Origin));
    }

    #[test]
    fn once_paired_only_the_paired_origin_is_accepted() {
        let other = "chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz";
        assert_eq!(
            check_upgrade(
                &request("/link", "127.0.0.1:47615", Some(other), ""),
                47615,
                Some(ORIGIN)
            ),
            Err(Refusal::NotPairedOrigin)
        );
        assert!(
            check_upgrade(
                &request("/link", "127.0.0.1:47615", Some(ORIGIN), ""),
                47615,
                Some(ORIGIN)
            )
            .is_ok()
        );
    }

    #[test]
    fn a_plain_http_request_is_refused() {
        let r = format!("GET /link HTTP/1.1\r\nHost: 127.0.0.1:47615\r\nOrigin: {ORIGIN}\r\n\r\n");
        assert_eq!(
            check_upgrade(r.as_bytes(), 47615, None),
            Err(Refusal::NotUpgrade)
        );
        let post = request("/link", "127.0.0.1:47615", Some(ORIGIN), "").to_vec();
        let post = String::from_utf8(post).unwrap().replacen("GET", "POST", 1);
        assert_eq!(
            check_upgrade(post.as_bytes(), 47615, None),
            Err(Refusal::Method)
        );
        assert_eq!(
            check_upgrade(b"garbage\r\n\r\n", 47615, None),
            Err(Refusal::Malformed)
        );
    }
}

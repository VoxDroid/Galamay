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
//! session exchanges (`pair`, `pair_share`, `pair_confirm`, `hello`,
//! `prove`) are answered by the connection itself, each only at its place
//! and at most once per connection; every other message goes to the core in
//! order, and only after `welcome`.
//!
//! The connection table (`shared::ConnTable`) knows whether each connection
//! is idle, in an exchange or the session: only idle connections are closed
//! to make room, and an exchange has ten seconds.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use galamay_protocol::auth::{Keys, Party, Role as PairRole, is_code};
use galamay_protocol::text::shown;
use galamay_protocol::wire::{
    Bytes32, Bytes64, ClientInfo, EngineMessage, Envelope, ErrorCode, ExtensionMessage,
    MAX_FRAME_BYTES, MessageId, PathStyle, WireMessage as _, decode,
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::{Role, WebSocketConfig};

use crate::config::{EXCHANGE_TIMEOUT, IDLE_TIMEOUT, MAX_REFUSALS};
use crate::core::CoreMsg;
use crate::events::{BrowserFamily, EngineEvent};
use crate::mapping::clip;
use crate::pairing::{ClosedWhy, Exchange, Failed};
use crate::secure::{new_nonce, new_scalar_seed};
use crate::shared::{
    Admission, Bucket, KILL_EVICTED, KILL_PAIR_BUSY, KILL_SHUTDOWN, KILL_SLOW, Kill, Outbound,
    Phase, Shared,
};

/// The only path the link serves (section 2).
pub const LINK_PATH: &str = "/link";

/// The `Origin` prefix of Chrome and Edge extensions (section 2).
pub const EXTENSION_ORIGIN_PREFIX: &str = "chrome-extension://";

/// The `Origin` prefix of Firefox extensions (section 2).
pub const FIREFOX_ORIGIN_PREFIX: &str = "moz-extension://";

/// Largest HTTP upgrade request head, in bytes.
const MAX_HEAD_BYTES: usize = 8 * 1024;
/// Most headers in the upgrade request.
const MAX_HEADERS: usize = 32;

const FORBIDDEN: &[u8] =
    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

/// Whether `origin` is a browser extension's origin (section 2): either the
/// `chrome-extension://` prefix followed by an extension id of 1 to 64 ASCII
/// letters and digits (Chrome and Edge ids are 32 letters), or the
/// `moz-extension://` prefix followed by the internal id Firefox makes for
/// each install, a UUID of lower-case hexadecimal digits in groups of
/// 8-4-4-4-12. Anything with a path, a port or other characters is not an
/// origin the browser would send for an extension.
pub(crate) fn origin_is_extension(origin: &str) -> bool {
    if let Some(id) = origin.strip_prefix(EXTENSION_ORIGIN_PREFIX) {
        return (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    origin
        .strip_prefix(FIREFOX_ORIGIN_PREFIX)
        .is_some_and(is_firefox_uuid)
}

/// The kind of browser of an origin that [`origin_is_extension`] accepts.
fn family(origin: &str) -> BrowserFamily {
    if origin.starts_with(FIREFOX_ORIGIN_PREFIX) {
        BrowserFamily::Firefox
    } else {
        BrowserFamily::Chromium
    }
}

fn is_firefox_uuid(id: &str) -> bool {
    let groups: Vec<&str> = id.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(g, n)| g.len() == n && g.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// Why an upgrade request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Malformed,
    Method,
    Path,
    Host,
    Origin,
    /// An extension, but not the paired one.
    NotPairedOrigin(BrowserFamily),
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
            return Err(Refusal::NotPairedOrigin(family(origin)));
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

/// Only this computer is served: a peer that is not the loopback cannot
/// arrive on a 127.0.0.1 socket, and is refused all the same.
fn local_only(peer: std::net::SocketAddr) -> std::io::Result<()> {
    if peer.ip().is_loopback() {
        Ok(())
    } else {
        Err(std::io::ErrorKind::PermissionDenied.into())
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
        let taken = accepted.and_then(|(tcp, peer)| {
            local_only(peer)
                .and_then(|()| galamay_node::fault::at("link.accept", &shared.home))
                .map(|()| tcp)
        });
        let Ok(tcp) = taken else {
            // Accept errors (for example too many open files) are transient;
            // pause briefly so a persistent error does not spin.
            tokio::time::sleep(Duration::from_millis(20)).await;
            continue;
        };
        let admitted =
            shared
                .conns()
                .admit(shared.now(), shared.limits.max_connections, MAX_REFUSALS);
        let _ = tcp.set_nodelay(true);
        match admitted {
            Admission::Admitted(id, kill) => {
                tokio::spawn(serve(shared.clone(), core_tx.clone(), tcp, id, kill));
            }
            Admission::Refuse => {
                tokio::spawn(refuse(shared.clone(), tcp));
            }
            Admission::Drop => {} // dropping the stream closes it
        }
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
        shared.conns().reap(
            now,
            IDLE_TIMEOUT,
            shared.limits.unauthenticated_lifetime,
            EXCHANGE_TIMEOUT,
        );
    }
}

/// Counts a refusal as answered when its task ends, however it ends.
struct Refusing {
    shared: Arc<Shared>,
}

impl Drop for Refusing {
    fn drop(&mut self) {
        self.shared.conns().refused();
    }
}

/// Answers a newcomer that found no idle connection to replace: its upgrade
/// is checked and answered as usual, then it is closed at once with code
/// 1013, so the extension sees "too many connections" and moves on.
async fn refuse(shared: Arc<Shared>, mut tcp: TcpStream) {
    let _guard = Refusing {
        shared: shared.clone(),
    };
    let upgraded =
        tokio::time::timeout(shared.limits.handshake_timeout, upgrade(&shared, &mut tcp)).await;
    let Ok(Some((_, rest))) = upgraded else {
        return;
    };
    let ws = WebSocketStream::from_partially_read(tcp, rest, Role::Server, Some(ws_config())).await;
    let (mut sink, _stream) = ws.split();
    let frame = CloseFrame {
        code: KILL_EVICTED.code.into(),
        reason: KILL_EVICTED.reason.into(),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        let _ = sink.send(Message::Close(Some(frame))).await;
        let _ = sink.close().await;
    })
    .await;
}

/// Reads the upgrade request and answers it: `403` unless every rule of
/// section 2 holds, `101` otherwise. Returns the accepted origin and any
/// bytes read past the request.
async fn upgrade(shared: &Shared, tcp: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let (head, rest) = read_head(tcp).await?;
    let paired = shared.pairing().paired_origin().map(str::to_owned);
    let accepted = match check_upgrade(&head, shared.port, paired.as_deref()) {
        Ok(a) => a,
        Err(why) => {
            if let Refusal::NotPairedOrigin(browser) = why {
                shared.turned_away(browser);
            }
            let _ = tokio::time::timeout(Duration::from_secs(2), async {
                let _ = tcp.write_all(FORBIDDEN).await;
                let _ = tcp.shutdown().await;
            })
            .await;
            return None;
        }
    };
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accepted.accept_key
    );
    let wrote =
        tokio::time::timeout(Duration::from_secs(5), tcp.write_all(response.as_bytes())).await;
    wrote
        .map_err(std::io::Error::from)
        .and_then(std::convert::identity)
        .and_then(|()| galamay_node::fault::at("link.upgrade", &shared.home))
        .ok()
        .map(|()| (accepted.origin, rest))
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

const CLOSE_POLICY: u16 = 1008;

enum Flow {
    Continue,
    Close(Kill),
}

/// Where a connection is in the exchanges of section 2.
enum Stage {
    /// No exchange open: `pair` (once), `hello` (once) and `ping` are
    /// accepted.
    Fresh,
    /// `pair_challenge` sent; only `pair_share` (or `ping`) may follow.
    /// `serial`: the code that was open at `pair`, the only one its share
    /// may count against.
    PairOpen { ex: Exchange, serial: u64 },
    /// `pair_reply` sent; only `pair_confirm` (or `ping`) may follow.
    PairShared { serial: u64, keys: Box<Keys> },
    /// `challenge` sent; only `prove` (or `ping`) may follow. `pending`:
    /// the challenge was made under this connection's pending `K`.
    HelloChallenged {
        ex: Exchange,
        ext_version: String,
        /// The extension knows `now` on a `say`.
        say_now: bool,
        pending: bool,
    },
    /// `welcome` sent: the session is open.
    Authed,
}

const OUT_OF_PLACE: Kill = Kill {
    code: CLOSE_POLICY,
    reason: "message not allowed at this point of the exchange",
};

const PAIRING_FAILED: Kill = Kill {
    code: CLOSE_POLICY,
    reason: "pairing failed",
};

const INTERNAL: Kill = Kill {
    code: 1011,
    reason: "internal error",
};

struct Conn {
    shared: Arc<Shared>,
    core_tx: mpsc::Sender<CoreMsg>,
    id: u64,
    origin: String,
    out: mpsc::Sender<Outbound>,
    stage: Stage,
    /// This connection has begun its one pairing exchange.
    pair_used: bool,
    /// This connection has begun its one session exchange.
    hello_used: bool,
    /// `client_info` was taken on this connection; a second one is ignored.
    client_info_used: bool,
    /// The attempt its pairing exchange counted, while it is running.
    attempt: OpenAttempt,
}

/// What a connection's pairing exchange holds until it is over: the
/// attempt counted at `pair_share` (until a right or wrong tag), then the
/// pending pairing a right tag made (until the session exchange on the
/// same connection confirms it). If the connection ends first (closed by
/// either side, by the 10-second exchange deadline, or by the engine
/// stopping), the attempt fails and the pending pairing is dropped then
/// (section 2).
struct OpenAttempt {
    shared: Arc<Shared>,
    conn: u64,
    serial: Option<u64>,
    /// The serial of the attempt whose pairing is pending on this
    /// connection.
    pending: Option<u64>,
}

impl OpenAttempt {
    /// The exchange ended without a right tag: the attempt fails now.
    fn fail(&mut self) -> Option<Failed> {
        let serial = self.serial.take()?;
        let now = self.shared.now();
        let failed = self.shared.pairing().fail_attempt(serial, now);
        self.shared.report_pairing_ends();
        Some(failed)
    }

    /// The pending pairing was not confirmed: it is dropped now.
    fn drop_pending(&mut self) {
        if self.pending.take().is_some() {
            self.shared.pairing().drop_pending(self.conn);
            self.shared.report_pairing_ends();
        }
    }

    /// The connection is ending: whatever is still open ends with it.
    fn end(&mut self) {
        let _ = self.fail();
        self.drop_pending();
    }
}

impl Drop for OpenAttempt {
    fn drop(&mut self) {
        self.end();
    }
}

impl Conn {
    /// Queues a frame. Returns false when the queue is full or closed: the
    /// peer is not reading, and the connection must end.
    fn push(&self, o: Outbound) -> bool {
        self.out.try_send(o).is_ok()
    }

    fn send(&self, message: EngineMessage) -> bool {
        let kind = message.type_name();
        // An id is "e" and a number, which is always within the length rule.
        self.shared.msg_id().is_none_or(|id| {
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
        })
    }

    fn error(&self, re: Option<MessageId>, code: ErrorCode, message: impl Into<String>) -> bool {
        self.shared.note_refused(code);
        self.send(EngineMessage::Error {
            re,
            code,
            message: message.into(),
            cause: None,
        })
    }

    /// `pairing_closed`, with its message and cause.
    fn closed(&self, re: MessageId, why: ClosedWhy) -> bool {
        self.shared.note_refused(ErrorCode::PairingClosed);
        self.send(EngineMessage::Error {
            re: Some(re),
            code: ErrorCode::PairingClosed,
            message: why.message().into(),
            cause: Some(why.cause()),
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
                // The decoder's message can quote the peer's text.
                if !self.error(e.reply_to().cloned(), code, shown(&e.to_string())) {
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
            | ExtensionMessage::PairShare { .. }
            | ExtensionMessage::PairConfirm { .. }
            | ExtensionMessage::Hello { .. }
            | ExtensionMessage::Prove { .. }) => self.on_exchange(id, m).await,
            // The browser's details: taken once, and only from a proven
            // session. Before that it is refused like any other message
            // that is not part of the exchanges.
            ExtensionMessage::ClientInfo {
                browser,
                browser_version,
                platform,
            } if self.authed() => {
                if !self.client_info_used {
                    self.client_info_used = true;
                    // Shown with the pairing; a record that cannot be
                    // written keeps the pairing as it was.
                    let _ = self.shared.pairing().note_client(ClientInfo {
                        browser,
                        browser_version,
                        platform,
                    });
                }
                Flow::Continue
            }
            other => {
                if !self.authed() {
                    // Answered before the close, like an exchange message
                    // out of place: a client with a bug learns which
                    // message was refused and why.
                    let _ = self.error(
                        Some(id),
                        ErrorCode::BadMessage,
                        format!(
                            "`{}` is not accepted before `welcome`: only `ping` and the messages of the pairing and session exchanges are.",
                            other.type_name()
                        ),
                    );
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
            (Stage::Fresh, ExtensionMessage::Pair { nonce }) if !self.pair_used => {
                self.on_pair(id, *nonce.bytes())
            }
            (Stage::PairOpen { ex, serial }, ExtensionMessage::PairShare { share }) => {
                self.on_pair_share(id, &ex, serial, share.bytes())
            }
            (Stage::PairShared { serial, keys }, ExtensionMessage::PairConfirm { confirm }) => {
                self.on_pair_confirm(id, serial, &keys, confirm.bytes())
            }
            (
                Stage::Fresh,
                // A `client` in `hello` is read and ignored: the browser's
                // details are taken only from `client_info`, after the
                // session is proven.
                ExtensionMessage::Hello {
                    nonce,
                    ext_version,
                    say_now,
                    ..
                },
            ) if !self.hello_used => self.on_hello(id, *nonce.bytes(), &ext_version, say_now),
            (
                Stage::HelloChallenged {
                    ex,
                    ext_version,
                    say_now,
                    pending,
                },
                ExtensionMessage::Prove { proof },
            ) => {
                self.on_prove(id, &ex, proof.bytes(), (&ext_version, say_now), pending)
                    .await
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

    fn set_phase(&self, phase: Phase) {
        self.shared.conns().set_phase(self.id, phase);
    }

    /// `pair`: is pairing open here? Nothing about the code is involved, so
    /// this never counts as an attempt. Rate-limited for the whole engine.
    fn on_pair(&mut self, id: MessageId, ne: [u8; 32]) -> Flow {
        self.pair_used = true;
        if !self.shared.take_pair_token() {
            let _ = self.error(
                Some(id),
                ErrorCode::Busy,
                "Too many pairing requests. Try again in a moment.",
            );
            return Flow::Close(KILL_PAIR_BUSY);
        }
        let now = self.shared.now();
        let query = self.shared.pairing().query(now);
        self.shared.report_pairing_ends();
        let serial = match query {
            Ok(serial) => serial,
            Err(why) => return Self::keep(self.closed(id, why)),
        };
        let ng = match new_nonce(&self.shared.home) {
            Ok(n) => n,
            Err(e) => {
                let _ = self.error(
                    Some(id),
                    ErrorCode::Internal,
                    format!("Pairing did not start: {e}"),
                );
                return Flow::Close(INTERNAL);
            }
        };
        self.stage = Stage::PairOpen {
            ex: Exchange {
                port: self.shared.port,
                ne,
                ng,
            },
            serial,
        };
        self.set_phase(Phase::Exchange { since: now });
        Self::keep(self.send(EngineMessage::PairChallenge {
            re: id,
            nonce: Bytes32::new(ng),
        }))
    }

    /// `pair_share`: counts an attempt first, then runs the engine's side of
    /// CPace and answers with its share. Its tag waits until the
    /// extension's has been checked.
    fn on_pair_share(
        &mut self,
        id: MessageId,
        ex: &Exchange,
        serial: u64,
        share: &[u8; 32],
    ) -> Flow {
        let now = self.shared.now();
        let begun = self.shared.pairing().begin_attempt(serial, now);
        self.shared.report_pairing_ends();
        let attempt = match begun {
            Ok(a) => a,
            Err(why) => {
                let _ = self.closed(id, why);
                return Flow::Close(PAIRING_FAILED);
            }
        };
        // From here the attempt ends exactly once: failed below, by the tag,
        // or when the connection ends.
        self.attempt.serial = Some(attempt.serial);
        let drawn = engine_party(&attempt.code, &self.origin, ex, || {
            new_scalar_seed(&self.shared.home).map_err(|e| e.to_string())
        });
        let party = match drawn {
            Ok(party) => party,
            Err(why) => {
                let _ = self.attempt.fail();
                let _ = self.error(
                    Some(id),
                    ErrorCode::Internal,
                    format!("Pairing did not finish: {why}"),
                );
                return Flow::Close(INTERNAL);
            }
        };
        let Some(keys) = party.finish(share) else {
            // A share that must be refused: the attempt stays counted and
            // failed.
            let _ = self.attempt.fail();
            let _ = self.error(
                Some(id),
                ErrorCode::BadMessage,
                "The share is not a valid ristretto255 point, is the identity, or is the engine's own.",
            );
            return Flow::Close(PAIRING_FAILED);
        };
        self.stage = Stage::PairShared {
            serial: attempt.serial,
            keys: Box::new(keys),
        };
        Self::keep(self.send(EngineMessage::PairReply {
            re: id,
            share: Bytes32::new(party.share()),
        }))
    }

    /// `pair_confirm`: the extension's tag. Right makes the new `K` pending
    /// for this connection and answers with the engine's tag; the session
    /// exchange that follows on this connection confirms it. Wrong is a
    /// failed attempt.
    fn on_pair_confirm(
        &mut self,
        id: MessageId,
        serial: u64,
        keys: &Keys,
        confirm: &[u8; 64],
    ) -> Flow {
        let now = self.shared.now();
        if !keys.check_peer_tag(confirm) {
            match self.attempt.fail() {
                Some(Failed::BadCode) => {
                    let _ = self.error(
                        Some(id),
                        ErrorCode::BadCode,
                        "The code is not right. Check the code in the Galamay app and try again.",
                    );
                }
                Some(Failed::Closed(why)) => {
                    let _ = self.closed(id, why);
                }
                None => {
                    let _ = self.closed(id, ClosedWhy::NoneActive);
                }
            }
            return Flow::Close(PAIRING_FAILED);
        }
        // The attempt ends here, paired or not.
        self.attempt.serial = None;
        let done =
            self.shared
                .pairing()
                .complete(serial, self.id, &self.origin, keys.link_key, now);
        self.shared.report_pairing_ends();
        match done {
            Ok(()) => {
                // Pending until the session exchange on this connection
                // confirms it; still in an exchange, so never evicted.
                self.attempt.pending = Some(serial);
                self.set_phase(Phase::Exchange { since: now });
                Self::keep(self.send(EngineMessage::Paired {
                    re: id,
                    confirm: Bytes64::new(keys.own_tag()),
                }))
            }
            Err(why) => {
                let _ = self.closed(id, why);
                Flow::Close(PAIRING_FAILED)
            }
        }
    }

    /// When this connection had a pending pairing that is gone by now (its
    /// 10 seconds ran out, or the code was replaced or cancelled in the
    /// app): how its code ended, for a `pairing_closed` answer. `None` when
    /// it had none, or still has it.
    fn pending_gone(&mut self) -> Option<ClosedWhy> {
        let serial = self.attempt.pending?;
        let now = self.shared.now();
        let why = self.shared.pairing().pending_gone(serial, self.id, now);
        self.shared.report_pairing_ends();
        if why.is_some() {
            self.attempt.pending = None;
        }
        why
    }

    /// `hello`: answer with the engine's nonce and its proof of `K`, or
    /// `not_paired`. A connection whose pending pairing is gone by now is
    /// told how its code ended.
    fn on_hello(&mut self, id: MessageId, ne: [u8; 32], ext_version: &str, say_now: bool) -> Flow {
        self.hello_used = true;
        if let Some(why) = self.pending_gone() {
            let _ = self.closed(id, why);
            return Flow::Close(PAIRING_FAILED);
        }
        let ng = match new_nonce(&self.shared.home) {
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
        // A connection whose pairing is pending proves under the new `K`;
        // any other under the stored one.
        let now = self.shared.now();
        let (proof, pending) = {
            let pairing = self.shared.pairing();
            match pairing.pending_engine_proof(self.id, &ex, now) {
                Some(p) => (Some(p), true),
                None if pairing.is_paired_with(&self.origin) => (pairing.engine_proof(&ex), false),
                None => (None, false),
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
            say_now,
            pending,
        };
        self.set_phase(Phase::Exchange { since: now });
        Self::keep(self.send(EngineMessage::Challenge {
            re: id,
            nonce: Bytes32::new(ng),
            proof: Bytes32::new(proof),
        }))
    }

    /// `prove`: the extension's proof of `K`. Right opens the session. On a
    /// connection whose pairing is pending, a right proof under the new `K`
    /// first makes that pairing the stored one; a wrong one drops it.
    async fn on_prove(
        &mut self,
        id: MessageId,
        ex: &Exchange,
        proof: &[u8; 32],
        (ext_version, say_now): (&str, bool),
        pending: bool,
    ) -> Flow {
        // A pending pairing gone by now is told how its code ended.
        if pending {
            if let Some(why) = self.pending_gone() {
                let _ = self.closed(id, why);
                return Flow::Close(PAIRING_FAILED);
            }
        }
        let now = self.shared.now();
        let ok = if pending {
            // The proof is checked and the pairing stored under one lock, so
            // nothing can drop it in between.
            let confirmed = self
                .shared
                .pairing()
                .confirm(self.id, proof, ex, &self.origin, now);
            match confirmed {
                Some(Ok(p)) => {
                    self.attempt.pending = None;
                    self.shared.emit(EngineEvent::Paired { origin: p.origin });
                    self.shared.report_pairing_ends();
                    true
                }
                Some(Err(e)) => {
                    self.attempt.pending = None;
                    self.shared.report_pairing_ends();
                    let _ = self.error(
                        Some(id),
                        ErrorCode::Internal,
                        format!("Pairing did not finish: {e}"),
                    );
                    return Flow::Close(INTERNAL);
                }
                None => false,
            }
        } else {
            self.shared
                .pairing()
                .check_extension_proof(proof, ex, &self.origin)
        };
        if !ok {
            // A pending pairing whose session proof is wrong is dropped.
            self.attempt.drop_pending();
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
        self.set_phase(Phase::Authed);
        // Shown with the pairing; a record that cannot be written keeps the
        // pairing as it was.
        let _ = self
            .shared
            .pairing()
            .note_session(ext_version, crate::taskstore::now_ms());
        if !self.send(EngineMessage::Welcome {
            re: id,
            app_version: self.shared.app_version.clone(),
            path_style: PathStyle::native(),
            extension_version: self.shared.extension_version.clone(),
        }) {
            return Flow::Close(KILL_SLOW);
        }
        let msg = CoreMsg::SessionOpened {
            conn: self.id,
            tx: self.out.clone(),
            ext_version: ext_version.to_owned(),
            say_now,
        };
        if self.core_tx.send(msg).await.is_err() {
            return Flow::Close(KILL_SHUTDOWN);
        }
        Flow::Continue
    }
}

/// The engine's side of one pairing exchange. A scalar of zero is drawn
/// again (section 2): with 64 random bytes reduced modulo the group order
/// that happens once in about 2^252 draws.
fn engine_party(
    code: &str,
    origin: &str,
    ex: &Exchange,
    mut seed: impl FnMut() -> Result<[u8; 64], String>,
) -> Result<Party, String> {
    // The engine makes its own codes, always six digits; the check keeps
    // the draw below from looping on anything else.
    if !is_code(code) {
        return Err("the pairing code is not six digits.".into());
    }
    loop {
        let drawn = Party::new(
            PairRole::Engine,
            code,
            origin,
            ex.port,
            &ex.ne,
            &ex.ng,
            &seed()?,
        );
        if let Some(party) = drawn {
            return Ok(party);
        }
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
    let upgraded = tokio::select! {
        r = tokio::time::timeout(shared.limits.handshake_timeout, upgrade(&shared, &mut tcp)) => r.ok().flatten(),
        _ = kill.changed() => None,
    };
    let Some((origin, rest)) = upgraded else {
        return;
    };
    let ws = WebSocketStream::from_partially_read(tcp, rest, Role::Server, Some(ws_config())).await;
    let (sink, mut stream) = ws.split();

    let (out_tx, out_rx) = mpsc::channel::<Outbound>(shared.limits.outbound_queue.max(8));
    let writer = tokio::spawn(write_out(sink, out_rx));

    let mut conn = Conn {
        shared: shared.clone(),
        core_tx: core_tx.clone(),
        id,
        origin,
        out: out_tx,
        stage: Stage::Fresh,
        pair_used: false,
        hello_used: false,
        client_info_used: false,
        attempt: OpenAttempt {
            shared: shared.clone(),
            conn: id,
            serial: None,
            pending: None,
        },
    };
    let mut bucket = Bucket::new(shared.limits.rate_burst, shared.limits.rate_per_sec);

    let close: Option<Kill> = loop {
        let next = tokio::select! {
            m = stream.next() => m,
            _ = kill.changed() => {
                // Without a reason (the table is gone) it is the engine
                // that is stopping.
                let k = *kill.borrow();
                break Some(k.unwrap_or(KILL_SHUTDOWN));
            }
        };
        match next {
            None | Some(Ok(Message::Close(_))) => break None,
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
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => {}
        }
    };

    // A pairing exchange that counted an attempt and did not finish fails
    // it now, so the code is void at once if that was its fifth failure.
    conn.attempt.end();
    if let Some(k) = close {
        // The close frame goes after everything already queued (for example
        // the `error` that explains it). A full queue means the peer does
        // not read; then the socket is simply dropped.
        let _ = conn.out.try_send(Outbound::Close(k));
    }
    drop(conn.out);
    let _ = core_tx.send(CoreMsg::ConnClosed { conn: id }).await;
    finish(writer, Duration::from_secs(2)).await;
}

/// Writes the queued frames until a close frame, a failed write or the end
/// of the queue.
async fn write_out<S>(mut sink: S, mut queued: mpsc::Receiver<Outbound>)
where
    S: futures_util::Sink<Message> + Unpin,
{
    while let Some(o) = queued.recv().await {
        match o {
            Outbound::Text(t) => {
                if sink.send(Message::text(t)).await.is_err() {
                    return;
                }
            }
            Outbound::Batch(frames) => {
                for t in frames {
                    if sink.send(Message::text(t)).await.is_err() {
                        return;
                    }
                }
            }
            Outbound::Close(k) => {
                let frame = CloseFrame {
                    code: k.code.into(),
                    reason: k.reason.into(),
                };
                let _ = sink.send(Message::Close(Some(frame))).await;
                let _ = sink.close().await;
                return;
            }
        }
    }
}

/// Gives the writer `grace` to finish, then ends it: a peer that does not
/// read must not keep the connection's task.
async fn finish(mut writer: tokio::task::JoinHandle<()>, grace: Duration) {
    if tokio::time::timeout(grace, &mut writer).await.is_err() {
        writer.abort();
    }
}

#[cfg(test)]
mod rest_tests;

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
            "moz-extension://",
            "moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90/",
            "moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90:1",
            "moz-extension://6F1B6F2C-0D3A-4F6E-9A55-3C1D2E4B7A90",
            "moz-extension://{6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90}",
            "moz-extension://6f1b6f2c0d3a4f6e9a553c1d2e4b7a90",
            "moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a9g",
            "moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90-1",
            "MOZ-EXTENSION://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90",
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
    fn a_firefox_extension_origin_is_accepted_and_pairs_to_itself() {
        let firefox = "moz-extension://6f1b6f2c-0d3a-4f6e-9a55-3c1d2e4b7a90";
        let ok = check_upgrade(
            &request("/link", "127.0.0.1:47615", Some(firefox), ""),
            47615,
            None,
        )
        .unwrap();
        assert_eq!(ok.origin, firefox);
        // Once paired with it, the Chrome origin is refused, and the other way round.
        assert_eq!(
            check_upgrade(
                &request("/link", "127.0.0.1:47615", Some(ORIGIN), ""),
                47615,
                Some(firefox)
            ),
            Err(Refusal::NotPairedOrigin(BrowserFamily::Chromium))
        );
        assert_eq!(
            check_upgrade(
                &request("/link", "127.0.0.1:47615", Some(firefox), ""),
                47615,
                Some(ORIGIN)
            ),
            Err(Refusal::NotPairedOrigin(BrowserFamily::Firefox))
        );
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
            Err(Refusal::NotPairedOrigin(BrowserFamily::Chromium))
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

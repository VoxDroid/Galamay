//! The HTTP side of the engine's local servers (the control server and the
//! tool server): who may connect, the checks every request passes before
//! anything is read from its body, the lock after wrong tokens and the size
//! limits. A server built on it listens on `127.0.0.1` only.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::header::{ALLOW, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, HOST, ORIGIN};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::shared::Shared;

/// Largest request body, in bytes.
pub const MAX_BODY_BYTES: usize = 1024 * 1024;
/// Wrong tokens within [`LOCKOUT_WINDOW`] that lock a server.
pub const LOCKOUT_FAILURES: usize = 5;
/// The window in which [`LOCKOUT_FAILURES`] wrong tokens lock a server.
pub const LOCKOUT_WINDOW: Duration = Duration::from_secs(60);
/// How long a server refuses everything after a lock.
pub const LOCKOUT_FOR: Duration = Duration::from_secs(15 * 60);
/// Longest time one request may take to arrive.
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Most connections open at the same time.
const MAX_CONNECTIONS: usize = 64;
/// How much of a body that is too large is read and thrown away before the
/// answer is sent.
const DISCARD_BYTES: usize = 16 * 1024 * 1024;
/// How long a body refused by its length is read on, at most.
const DISCARD_WAIT: Duration = Duration::from_millis(500);

/// What a server answers with.
pub(crate) type Reply = Response<Full<Bytes>>;

/// What a server asks of every request.
pub(crate) struct Gate {
    shared: Arc<Shared>,
    port: u16,
    /// The token and its generation: a new token has a higher one.
    token: Mutex<(String, u64)>,
    /// The server's name in the event log, such as `control server`.
    name: &'static str,
    /// The kind of its lines there.
    log_kind: &'static str,
    /// The methods `/mcp` takes.
    methods: &'static [Method],
    max_in_flight: usize,
    in_flight: AtomicUsize,
    guard: Mutex<Guard>,
}

/// Wrong tokens seen, and the lock after too many.
#[derive(Default)]
struct Guard {
    failures: VecDeque<Duration>,
    locked_until: Option<Duration>,
}

/// Counts a request while it is handled.
pub(crate) struct InFlight<'a> {
    count: &'a AtomicUsize,
    /// The generation of the token the request passed with.
    pub(crate) generation: u64,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.count.fetch_sub(1, Ordering::SeqCst);
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Gate {
    pub(crate) fn new(
        shared: Arc<Shared>,
        port: u16,
        token: String,
        (name, log_kind): (&'static str, &'static str),
        methods: &'static [Method],
        max_in_flight: usize,
    ) -> Self {
        Self {
            shared,
            port,
            token: Mutex::new((token, 0)),
            name,
            log_kind,
            methods,
            max_in_flight,
            in_flight: AtomicUsize::new(0),
            guard: Mutex::new(Guard::default()),
        }
    }

    /// The checks every request passes before anything is read from its
    /// body, in this order: locked out (429), too many at once (503), what
    /// a browser says of its own requests (403), a `Host` that is not this
    /// server (403), the token (401), the path (404) and the method (405).
    /// Only a wrong `Bearer` value counts towards the lock. The value counts
    /// the request until it is dropped.
    pub(crate) fn enter(&self, req: &Request<Incoming>) -> Result<InFlight<'_>, Box<Reply>> {
        let now = self.shared.now();
        // Locked out: nothing is looked at, whatever the token.
        {
            let mut g = lock(&self.guard);
            if let Some(until) = g.locked_until {
                if now < until {
                    let secs = (until - now).as_secs() + 1;
                    let mut r = reply(
                        StatusCode::TOO_MANY_REQUESTS,
                        "Too many wrong tokens. Try again later.\n",
                    );
                    r.headers_mut()
                        .insert("retry-after", hyper::header::HeaderValue::from(secs));
                    return Err(Box::new(r));
                }
                g.locked_until = None;
                g.failures.clear();
            }
        }
        if self.in_flight.fetch_add(1, Ordering::SeqCst) >= self.max_in_flight {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return Err(Box::new(reply(
                StatusCode::SERVICE_UNAVAILABLE,
                "Too many requests at once.\n",
            )));
        }
        let mut in_flight = InFlight {
            count: &self.in_flight,
            generation: 0,
        };
        let headers = req.headers();
        // Node's `fetch`, which programs are written with, sends
        // `Sec-Fetch-Mode: cors` and none of the others, so that value
        // alone passes. A browser sends `Sec-Fetch-Site` with it.
        let from_a_browser = headers.contains_key(ORIGIN)
            || headers.contains_key("sec-fetch-site")
            || headers.contains_key("sec-fetch-dest")
            || headers.get("sec-fetch-mode").is_some_and(|m| m != "cors");
        if from_a_browser {
            return Err(Box::new(reply(
                StatusCode::FORBIDDEN,
                "Requests from a web page are refused.\n",
            )));
        }
        let host_ok = headers
            .get(HOST)
            .and_then(|h| h.to_str().ok())
            .is_some_and(|h| {
                let h = h.to_ascii_lowercase();
                h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port)
            });
        if !host_ok {
            return Err(Box::new(reply(
                StatusCode::FORBIDDEN,
                "The Host header is not this server.\n",
            )));
        }
        let given = headers
            .get(AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|h| {
                let (scheme, rest) = h.split_once(' ')?;
                scheme.eq_ignore_ascii_case("bearer").then(|| rest.trim())
            });
        // The token and its generation are read together.
        let passed = given.and_then(|g| {
            let token = lock(&self.token);
            crate::secure::ct_eq(g.as_bytes(), token.0.as_bytes()).then_some(token.1)
        });
        if let Some(generation) = passed {
            in_flight.generation = generation;
        } else {
            // A request without a token guesses nothing, and a web page can
            // make one without a header of its own: it is not counted.
            if given.is_some() {
                self.wrong_token(now);
            }
            let mut r = reply(StatusCode::UNAUTHORIZED, "A valid token is needed.\n");
            r.headers_mut().insert(
                "www-authenticate",
                hyper::header::HeaderValue::from_static("Bearer"),
            );
            return Err(Box::new(r));
        }
        if req.uri().path() != "/mcp" {
            return Err(Box::new(reply(
                StatusCode::NOT_FOUND,
                "There is only /mcp here.\n",
            )));
        }
        if !self.methods.contains(req.method()) {
            let names: Vec<&str> = self.methods.iter().map(Method::as_str).collect();
            let mut r = reply(
                StatusCode::METHOD_NOT_ALLOWED,
                &format!("Use {}.\n", names.join(" or ")),
            );
            names.join(", ").parse().ok().into_iter().for_each(|v| {
                r.headers_mut().insert(ALLOW, v);
            });
            return Err(Box::new(r));
        }
        Ok(in_flight)
    }

    /// The user's new token: the old one is refused from here on, and the
    /// count of wrong tokens starts again.
    pub(crate) fn set_token(&self, token: String, generation: u64) {
        *lock(&self.token) = (token, generation);
        *lock(&self.guard) = Guard::default();
    }

    fn wrong_token(&self, now: Duration) {
        let mut g = lock(&self.guard);
        g.failures.push_back(now);
        while g
            .failures
            .front()
            .is_some_and(|t| now.saturating_sub(*t) > LOCKOUT_WINDOW)
        {
            g.failures.pop_front();
        }
        if g.failures.len() >= LOCKOUT_FAILURES {
            g.locked_until = Some(now + LOCKOUT_FOR);
            self.shared.note(
                self.log_kind,
                None,
                None,
                &format!(
                    "the {} locked for 15 minutes after five wrong tokens",
                    self.name
                ),
            );
        }
    }
}

/// The body of a request, at most [`MAX_BODY_BYTES`] of it.
pub(crate) async fn body(req: Request<Incoming>) -> Result<Bytes, Box<Reply>> {
    let declared = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let too_large = || {
        Box::new(reply(
            StatusCode::PAYLOAD_TOO_LARGE,
            "The request is larger than 1 MiB.\n",
        ))
    };
    let mut body_in = req.into_body();
    if declared.is_some_and(|n| n > MAX_BODY_BYTES) {
        // Refused by its length alone; what follows is read and thrown
        // away (a little of it), so the sender can read the answer.
        let _ = read_body(&mut body_in, 0, DISCARD_WAIT).await;
        return Err(too_large());
    }
    match read_body(&mut body_in, MAX_BODY_BYTES, READ_TIMEOUT).await {
        Ok(b) => Ok(b),
        Err(ReadError::TooLarge) => Err(too_large()),
        Err(ReadError::Failed) => Err(Box::new(reply(
            StatusCode::BAD_REQUEST,
            "The request could not be read.\n",
        ))),
        Err(ReadError::Timeout) => Err(Box::new(reply(
            StatusCode::REQUEST_TIMEOUT,
            "The request took too long.\n",
        ))),
    }
}

enum ReadError {
    TooLarge,
    Failed,
    Timeout,
}

/// Reads a body of at most `max` bytes. A larger one is read on, up to
/// [`DISCARD_BYTES`] and without keeping it, and refused.
async fn read_body(body: &mut Incoming, max: usize, wait: Duration) -> Result<Bytes, ReadError> {
    let read = async {
        let mut kept = Vec::new();
        let mut seen = 0usize;
        while let Some(frame) = body.frame().await {
            let frame = frame.map_err(|_| ReadError::Failed)?;
            if let Some(data) = frame.data_ref() {
                seen = seen.saturating_add(data.len());
                if seen <= max {
                    kept.extend_from_slice(data);
                }
                if seen > DISCARD_BYTES {
                    break;
                }
            }
        }
        if seen > max {
            Err(ReadError::TooLarge)
        } else {
            Ok(Bytes::from(kept))
        }
    };
    tokio::time::timeout(wait, read)
        .await
        .map_err(|_| ReadError::Timeout)?
}

/// Serves connections until `stop` changes; then every connection is closed.
pub(crate) async fn serve<H, F>(listener: TcpListener, handle: H, mut stop: watch::Receiver<bool>)
where
    H: Fn(Request<Incoming>) -> F + Clone + Send + 'static,
    F: Future<Output = Reply> + Send + 'static,
{
    let mut conns: JoinSet<()> = JoinSet::new();
    // What tells this listener from others where a test makes a step fail.
    let here = listener
        .local_addr()
        .map(|a| std::path::PathBuf::from(a.to_string()))
        .unwrap_or_default();
    loop {
        while conns.try_join_next().is_some() {}
        tokio::select! {
            _ = stop.changed() => break,
            accepted = listener.accept() => {
                let accepted = accepted
                    .and_then(|got| galamay_node::fault::at("gate.accept", &here).map(|()| got));
                let Ok((stream, _)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                if conns.len() >= MAX_CONNECTIONS {
                    drop(stream);
                    continue;
                }
                let handle = handle.clone();
                let mut conn_stop = stop.clone();
                conns.spawn(async move {
                    let svc = service_fn(move |req| {
                        let answer = handle(req);
                        async move { Ok::<_, Infallible>(answer.await) }
                    });
                    let conn = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(READ_TIMEOUT)
                        .max_buf_size(64 * 1024)
                        .serve_connection(TokioIo::new(stream), svc);
                    tokio::pin!(conn);
                    tokio::select! {
                        _ = conn.as_mut() => {}
                        _ = conn_stop.changed() => conn.as_mut().graceful_shutdown(),
                    }
                });
            }
        }
    }
    drop(listener);
    conns.abort_all();
    while conns.join_next().await.is_some() {}
}

/// A plain-text answer.
pub(crate) fn reply(status: StatusCode, body: &str) -> Reply {
    with_type(status, body.to_owned(), "text/plain; charset=utf-8")
}

/// A JSON answer.
pub(crate) fn reply_json(status: StatusCode, value: &Value) -> Reply {
    with_type(status, value.to_string(), "application/json")
}

/// The answer to a notification: nothing but that it was taken.
pub(crate) fn accepted() -> Reply {
    let mut r = Response::new(Full::new(Bytes::new()));
    *r.status_mut() = StatusCode::ACCEPTED;
    r
}

fn with_type(status: StatusCode, body: String, kind: &'static str) -> Reply {
    let mut r = Response::new(Full::new(Bytes::from(body)));
    *r.status_mut() = status;
    r.headers_mut()
        .insert(CONTENT_TYPE, hyper::header::HeaderValue::from_static(kind));
    r.headers_mut().insert(
        "cache-control",
        hyper::header::HeaderValue::from_static("no-store"),
    );
    r
}

/// One JSON-RPC message, as `/mcp` takes it.
pub(crate) enum Rpc {
    /// A notification, or an answer to a request (a server here sends none):
    /// it is taken and nothing is said.
    Notice { method: String, params: Value },
    /// A request to answer.
    Call {
        id: Value,
        method: String,
        params: Value,
    },
}

/// A JSON-RPC error.
pub(crate) fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// A JSON-RPC result.
pub(crate) fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Reads the message of a request body; an `Err` is the answer to a body
/// that is not one.
pub(crate) fn message(body: &[u8]) -> Result<Rpc, Box<Reply>> {
    let bad = |id: Value, code: i64, what: &str| {
        Box::new(reply_json(
            StatusCode::BAD_REQUEST,
            &rpc_error(id, code, what),
        ))
    };
    let value: Value = serde_json::from_slice(body)
        .map_err(|_| bad(Value::Null, -32700, "The body is not JSON."))?;
    let Some(obj) = value.as_object() else {
        let what = if value.is_array() {
            "Batch requests are not supported."
        } else {
            "A request is a JSON object."
        };
        return Err(bad(Value::Null, -32600, what));
    };
    let id = obj.get("id").cloned();
    let method = obj.get("method").and_then(Value::as_str);
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(bad(
            id.unwrap_or(Value::Null),
            -32600,
            "`jsonrpc` must be \"2.0\".",
        ));
    }
    let Some(method) = method else {
        if obj.contains_key("result") || obj.contains_key("error") {
            return Ok(Rpc::Notice {
                method: String::new(),
                params: Value::Null,
            });
        }
        return Err(bad(
            id.unwrap_or(Value::Null),
            -32600,
            "A request needs a `method`.",
        ));
    };
    let Some(id) = id else {
        return Ok(Rpc::Notice {
            method: method.to_owned(),
            params: obj.get("params").cloned().unwrap_or(Value::Null),
        });
    };
    if !(id.is_string() || id.is_number()) {
        return Err(bad(
            Value::Null,
            -32600,
            "`id` must be a string or a number.",
        ));
    }
    Ok(Rpc::Call {
        id,
        method: method.to_owned(),
        params: obj.get("params").cloned().unwrap_or(Value::Null),
    })
}

/// The protocol version to answer `initialize` with.
pub(crate) fn protocol_version(params: &Value) -> &str {
    params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .filter(|v| crate::mcp::client::KNOWN_VERSIONS.contains(v))
        .unwrap_or(crate::mcp::client::PROTOCOL_VERSION)
}

/// Writes a file of the data folder: a temporary file, then a rename.
pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, dir.join(name)))
}

#[cfg(test)]
mod rest_tests;

//! A client for one MCP server (section 6, "Connected servers"): JSON-RPC
//! 2.0 over a program's standard input and output, or over streamable HTTP.
//!
//! Galamay only calls tools. A request from the server (sampling, roots,
//! elicitation and the rest) is answered with "method not found"; `ping` is
//! answered. Every message is bounded in size, and nothing the server sends
//! can make the engine panic.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use super::config::Transport;

/// The protocol version Galamay asks for.
pub(crate) const PROTOCOL_VERSION: &str = "2025-06-18";
/// The versions Galamay accepts in a server's answer.
pub(crate) const KNOWN_VERSIONS: &[&str] =
    &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
/// Largest message Galamay reads from a server.
pub(crate) const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;
/// Lines of a program's error output kept to explain a failure.
const STDERR_LINES: usize = 20;

/// What a server says outside an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Note {
    /// Its tool list changed.
    ListChanged,
    /// `notifications/progress` for a request that named `token`.
    Progress {
        token: String,
        progress: galamay_protocol::wire::CardProgress,
    },
    /// The connection ended, and why.
    Closed(String),
}

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the server said about itself in `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ServerHello {
    pub name: String,
    pub version: String,
    pub has_tools: bool,
}

/// One open connection.
pub(crate) struct Client {
    conn: Conn,
    waiting: Waiting,
    next: AtomicU64,
    /// Messages that need no answer: replies to the server and
    /// notifications.
    outbox: mpsc::UnboundedSender<Value>,
}

enum Conn {
    Stdio {
        /// Holds the program; dropping it ends the program and everything
        /// it started.
        _child: Mutex<Option<Box<dyn std::any::Any + Send>>>,
        stderr: Arc<Mutex<VecDeque<String>>>,
    },
    Http(Arc<Http>),
}

struct Http {
    client: hyper_util::client::legacy::Client<
        hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
        Full<Bytes>,
    >,
    url: hyper::Uri,
    headers: Vec<(hyper::header::HeaderName, hyper::header::HeaderValue)>,
    session: Mutex<Option<hyper::header::HeaderValue>>,
    version: Mutex<Option<hyper::header::HeaderValue>>,
}

/// Handles one message from the server: an answer goes to whoever waits for
/// it, a request is answered, a notification becomes a [`Note`].
fn take_in(
    msg: Value,
    waiting: &Waiting,
    outbox: &mpsc::UnboundedSender<Value>,
    notes: &mpsc::UnboundedSender<Note>,
) {
    let msg = match msg {
        Value::Array(list) => {
            for m in list.into_iter().take(1_000) {
                take_in_one(m, waiting, outbox, notes);
            }
            return;
        }
        other => other,
    };
    take_in_one(msg, waiting, outbox, notes);
}

/// Reads `notifications/progress`: a string or number token, a number
/// `progress`, and optional `total` and `message`. Anything else is ignored.
fn progress_note(params: Option<&Value>) -> Option<Note> {
    let p = params?;
    let token = match p.get("progressToken")? {
        Value::String(s) if s.len() <= 64 => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let whole = |v: &Value| {
        v.as_f64()
            .filter(|f| f.is_finite() && *f >= 0.0)
            .map(|f| f.min(1e15) as u64)
    };
    let done = whole(p.get("progress")?)?;
    let total = p.get("total").and_then(whole);
    let message = p
        .get("message")
        .and_then(Value::as_str)
        .map(|m| cut(m, galamay_protocol::wire::MAX_PROGRESS_MESSAGE_CHARS))
        .filter(|m| !m.trim().is_empty());
    Some(Note::Progress {
        token,
        progress: galamay_protocol::wire::CardProgress {
            done,
            total,
            message,
        },
    })
}

fn take_in_one(
    msg: Value,
    waiting: &Waiting,
    outbox: &mpsc::UnboundedSender<Value>,
    notes: &mpsc::UnboundedSender<Note>,
) {
    let Value::Object(mut m) = msg else {
        return;
    };
    let method = m.get("method").and_then(Value::as_str).map(str::to_owned);
    let id = m.remove("id");
    match (method, id) {
        (Some(method), Some(id)) => {
            let reply = if method == "ping" {
                json!({"jsonrpc": "2.0", "id": id, "result": {}})
            } else {
                json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": -32601,
                    "message": "Galamay does not support requests from servers."
                }})
            };
            let _ = outbox.send(reply);
        }
        (Some(method), None) => {
            if method == "notifications/tools/list_changed" {
                let _ = notes.send(Note::ListChanged);
            } else if method == "notifications/progress" {
                if let Some(n) = progress_note(m.get("params")) {
                    let _ = notes.send(n);
                }
            }
        }
        (None, Some(id)) => {
            let Some(id) = id.as_u64() else {
                return;
            };
            let Some(tx) = lock(waiting).remove(&id) else {
                return;
            };
            let answer = match (m.remove("result"), m.remove("error")) {
                (Some(r), _) => Ok(r),
                (None, Some(e)) => {
                    let text = e
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("no reason given");
                    Err(format!(
                        "the server answered with an error: {}",
                        cut(text, 500)
                    ))
                }
                (None, None) => Err("the server sent an answer without a result".into()),
            };
            let _ = tx.send(answer);
        }
        (None, None) => {}
    }
}

/// `text` cut to `max` characters, with `…` when cut, control characters
/// as spaces.
pub(crate) fn cut(text: &str, max: usize) -> String {
    let mut out: String = text
        .chars()
        .take(max)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().count() > max {
        out.pop();
        out.push('…');
    }
    out
}

impl Client {
    /// Starts or reaches the server and runs `initialize`.
    pub(crate) async fn connect(
        transport: &Transport,
        app_version: &str,
        notes: mpsc::UnboundedSender<Note>,
    ) -> Result<(Client, ServerHello), String> {
        let waiting: Waiting = Arc::new(Mutex::new(HashMap::new()));
        let (outbox, outbox_rx) = mpsc::unbounded_channel::<Value>();
        let conn = match transport {
            Transport::Stdio {
                program,
                args,
                cwd,
                env,
            } => {
                let (child, stdin, stdout, stderr) = spawn(program, args, cwd.as_deref(), env)?;
                let tail = Arc::new(Mutex::new(VecDeque::new()));
                tokio::spawn(write_lines(stdin, outbox_rx));
                tokio::spawn(read_lines(
                    stdout,
                    waiting.clone(),
                    outbox.clone(),
                    notes.clone(),
                    tail.clone(),
                ));
                tokio::spawn(read_stderr(stderr, tail.clone()));
                Conn::Stdio {
                    _child: Mutex::new(Some(child)),
                    stderr: tail,
                }
            }
            Transport::Http { url, headers } => {
                let http = Arc::new(Http::new(url, headers)?);
                tokio::spawn(post_outbox(http.clone(), outbox_rx));
                Conn::Http(http)
            }
        };
        let client = Client {
            conn,
            waiting,
            next: AtomicU64::new(1),
            outbox,
        };
        let hello = client
            .request(
                "initialize",
                json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "Galamay", "version": app_version}
                }),
                &notes,
            )
            .await?;
        let version = hello
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !KNOWN_VERSIONS.contains(&version) {
            return Err(format!(
                "the server speaks MCP version {}, which Galamay does not know",
                cut(version, 40)
            ));
        }
        if let Conn::Http(h) = &client.conn {
            *lock(&h.version) = hyper::header::HeaderValue::from_str(version).ok();
        }
        let info = hello.get("serverInfo");
        let field = |k: &str| {
            info.and_then(|i| i.get(k))
                .and_then(Value::as_str)
                .map(|s| cut(s, 100))
                .unwrap_or_default()
        };
        let server = ServerHello {
            name: field("name"),
            version: field("version"),
            has_tools: hello
                .get("capabilities")
                .and_then(|c| c.get("tools"))
                .is_some(),
        };
        client.notify("notifications/initialized", json!({}));
        Ok((client, server))
    }

    /// Sends a notification.
    pub(crate) fn notify(&self, method: &str, params: Value) {
        let _ = self
            .outbox
            .send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Sends a request and waits for its answer. Dropping the future stops
    /// the wait; the caller then sends `notifications/cancelled`.
    pub(crate) async fn request(
        &self,
        method: &str,
        params: Value,
        notes: &mpsc::UnboundedSender<Note>,
    ) -> Result<Value, String> {
        let (id, rx) = self.start(method, params, notes)?;
        let guard = Forget {
            waiting: &self.waiting,
            id,
        };
        let out = match rx.await {
            Ok(r) => r,
            Err(_) => Err(self.closed_reason()),
        };
        drop(guard);
        out
    }

    /// Sends a request and returns its id and where its answer arrives.
    pub(crate) fn start(
        &self,
        method: &str,
        params: Value,
        notes: &mpsc::UnboundedSender<Note>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.waiting).insert(id, tx);
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        match &self.conn {
            Conn::Stdio { .. } => {
                if self.outbox.send(msg).is_err() {
                    lock(&self.waiting).remove(&id);
                    return Err(self.closed_reason());
                }
            }
            Conn::Http(h) => {
                let h = h.clone();
                let waiting = self.waiting.clone();
                let outbox = self.outbox.clone();
                let notes = notes.clone();
                tokio::spawn(async move {
                    let res = h.post(&msg, &waiting, &outbox, &notes).await;
                    // An answer that never came fails the wait.
                    let why = match res {
                        Ok(()) => "the server ended its answer without a result".to_string(),
                        Err(e) => e,
                    };
                    if let Some(tx) = lock(&waiting).remove(&id) {
                        let _ = tx.send(Err(why));
                    }
                });
            }
        }
        Ok((id, rx))
    }

    /// Stops waiting for request `id` and tells the server.
    pub(crate) fn cancel(&self, id: u64, reason: &str) {
        lock(&self.waiting).remove(&id);
        self.notify(
            "notifications/cancelled",
            json!({"requestId": id, "reason": reason}),
        );
    }

    fn closed_reason(&self) -> String {
        match &self.conn {
            Conn::Stdio { stderr, .. } => {
                let tail: Vec<String> = lock(stderr).iter().cloned().collect();
                if tail.is_empty() {
                    "the server closed the connection".into()
                } else {
                    format!(
                        "the server closed the connection. Its last error output: {}",
                        cut(&tail.join(" | "), 800)
                    )
                }
            }
            Conn::Http(_) => "the connection to the server ended".into(),
        }
    }
}

/// Removes a request from the waiting table when its wait ends early.
struct Forget<'a> {
    waiting: &'a Waiting,
    id: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        lock(self.waiting).remove(&self.id);
    }
}

type Spawned = (
    Box<dyn std::any::Any + Send>,
    tokio::process::ChildStdin,
    tokio::process::ChildStdout,
    tokio::process::ChildStderr,
);

/// Starts a server program in its own job object, with no window; it ends
/// when the connection is dropped, with everything it started.
#[cfg(windows)]
fn spawn(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<Spawned, String> {
    use process_wrap::tokio::{CreationFlags, JobObject, KillOnDrop, TokioCommandWrap};
    use std::process::Stdio;
    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    // The path is also the first word of the command line, and `cmd.exe` takes
    // the `/c` of `System32/cmd.exe` there for its own switch.
    let program = program.replace('/', "\\");
    let mut cmd = TokioCommandWrap::with_new(&program, |c| {
        c.args(args);
        if let Some(d) = cwd {
            c.current_dir(d);
        }
        for (k, _) in std::env::vars_os() {
            let key = k.to_string_lossy().to_ascii_uppercase();
            if key.starts_with("GALAMAY_")
                || key.starts_with("TAURI_")
                || key.starts_with("WEBVIEW2_")
            {
                c.env_remove(&k);
            }
        }
        c.envs(env);
        c.stdin(Stdio::piped());
        c.stdout(Stdio::piped());
        c.stderr(Stdio::piped());
    });
    // process-wrap 8 takes its wrappers out while it spawns, so `JobObject`
    // cannot see `CreationFlags` and sets only CREATE_SUSPENDED, which
    // dropped CREATE_NO_WINDOW: from the desktop app (no console) a console
    // program then got a visible window. `CreationFlags` therefore comes
    // after `JobObject` and carries CREATE_SUSPENDED itself; the job object
    // still resumes the process once it is in the job.
    cmd.wrap(JobObject);
    cmd.wrap(CreationFlags(CREATE_NO_WINDOW | CREATE_SUSPENDED));
    cmd.wrap(KillOnDrop);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("the server program could not start ({e})"))?;
    let stdin = child.stdin().take();
    let stdout = child.stdout().take();
    let stderr = child.stderr().take();
    match (stdin, stdout, stderr) {
        (Some(i), Some(o), Some(e)) => Ok((Box::new(child), i, o, e)),
        _ => Err("the server program's input and output could not be opened".into()),
    }
}

#[cfg(not(windows))]
fn spawn(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<Spawned, String> {
    use std::process::Stdio;
    let mut c = tokio::process::Command::new(program);
    c.args(args);
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    c.envs(env);
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = c
        .spawn()
        .map_err(|e| format!("the server program could not start ({e})"))?;
    match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
        (Some(i), Some(o), Some(e)) => Ok((Box::new(child), i, o, e)),
        _ => Err("the server program's input and output could not be opened".into()),
    }
}

async fn write_lines(
    mut stdin: tokio::process::ChildStdin,
    mut rx: mpsc::UnboundedReceiver<Value>,
) {
    while let Some(msg) = rx.recv().await {
        let mut line = msg.to_string().into_bytes();
        line.push(b'\n');
        if stdin.write_all(&line).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

async fn read_lines(
    stdout: tokio::process::ChildStdout,
    waiting: Waiting,
    outbox: mpsc::UnboundedSender<Value>,
    notes: mpsc::UnboundedSender<Note>,
    stderr: Arc<Mutex<VecDeque<String>>>,
) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    let why = loop {
        buf.clear();
        let limit = (MAX_MESSAGE_BYTES + 1) as u64;
        match (&mut reader).take(limit).read_until(b'\n', &mut buf).await {
            Ok(0) => break "the server program ended".to_string(),
            Ok(_) => {}
            Err(e) => break format!("the server's output could not be read ({e})"),
        }
        if buf.last() != Some(&b'\n') && buf.len() > MAX_MESSAGE_BYTES {
            break "the server sent a message larger than 16 MB".to_string();
        }
        let line = buf.trim_ascii();
        if line.is_empty() {
            continue;
        }
        // A line that is not JSON (some servers print to standard output)
        // is skipped.
        if let Ok(v) = serde_json::from_slice::<Value>(line) {
            take_in(v, &waiting, &outbox, &notes);
        }
    };
    let tail: Vec<String> = lock(&stderr).iter().cloned().collect();
    let why = if tail.is_empty() {
        why
    } else {
        format!(
            "{why}. Its last error output: {}",
            cut(&tail.join(" | "), 800)
        )
    };
    for (_, tx) in lock(&waiting).drain() {
        let _ = tx.send(Err(why.clone()));
    }
    let _ = notes.send(Note::Closed(why));
}

async fn read_stderr(stderr: tokio::process::ChildStderr, tail: Arc<Mutex<VecDeque<String>>>) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut reader)
            .take(64 * 1024)
            .read_until(b'\n', &mut buf)
            .await
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim().to_string();
        if line.is_empty() {
            continue;
        }
        let mut t = lock(&tail);
        t.push_back(cut(&line, 300));
        while t.len() > STDERR_LINES {
            t.pop_front();
        }
    }
}

async fn post_outbox(http: Arc<Http>, mut rx: mpsc::UnboundedReceiver<Value>) {
    while let Some(msg) = rx.recv().await {
        let _ = http.send_only(&msg).await;
    }
}

/// Whether `host` is this computer.
fn is_loopback(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']');
    h.eq_ignore_ascii_case("localhost")
        || h.parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Checks a server address: `https`, or `http` to this computer only.
pub(crate) fn check_url(url: &str) -> Result<hyper::Uri, String> {
    let uri: hyper::Uri = url
        .parse()
        .map_err(|_| "the address is not a valid URL".to_string())?;
    let host = uri.host().unwrap_or("");
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    match uri.scheme_str() {
        Some("https") => Ok(uri),
        Some("http") if is_loopback(host) => Ok(uri),
        Some("http") => Err(
            "a server on another computer must use https, so what is sent to it cannot be read on the way"
                .into(),
        ),
        _ => Err("the address must start with https://".into()),
    }
}

impl Http {
    fn new(
        url: &str,
        headers: &std::collections::BTreeMap<String, String>,
    ) -> Result<Http, String> {
        let url = check_url(url)?;
        let mut list = Vec::new();
        for (k, v) in headers {
            let name = hyper::header::HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| format!("the header name {} is not valid", cut(k, 40)))?;
            let mut value = hyper::header::HeaderValue::from_str(v)
                .map_err(|_| format!("the value of header {} is not valid", cut(k, 40)))?;
            value.set_sensitive(true);
            list.push((name, value));
        }
        let tls = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::ring::default_provider())
            .map_err(|e| format!("secure connections could not be set up ({e})"))?
            .https_or_http()
            .enable_http1()
            .build();
        let client =
            hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
                .build(tls);
        Ok(Http {
            client,
            url,
            headers: list,
            session: Mutex::new(None),
            version: Mutex::new(None),
        })
    }

    fn build(&self, msg: &Value) -> Result<hyper::Request<Full<Bytes>>, String> {
        use hyper::header::{ACCEPT, CONTENT_TYPE};
        let mut b = hyper::Request::post(self.url.clone())
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream");
        for (k, v) in &self.headers {
            b = b.header(k, v);
        }
        if let Some(s) = lock(&self.session).clone() {
            b = b.header("mcp-session-id", s);
        }
        if let Some(v) = lock(&self.version).clone() {
            b = b.header("mcp-protocol-version", v);
        }
        b.body(Full::new(Bytes::from(msg.to_string())))
            .map_err(|e| format!("the request could not be built ({e})"))
    }

    async fn send(&self, msg: &Value) -> Result<hyper::Response<hyper::body::Incoming>, String> {
        let req = self.build(msg)?;
        let resp = self
            .client
            .request(req)
            .await
            .map_err(|e| format!("the server could not be reached ({e})"))?;
        if let Some(s) = resp.headers().get("mcp-session-id") {
            if s.len() <= 256 && s.to_str().is_ok() {
                *lock(&self.session) = Some(s.clone());
            }
        }
        let status = resp.status();
        if status == hyper::StatusCode::NOT_FOUND && lock(&self.session).is_some() {
            return Err("the server ended the session".into());
        }
        if !status.is_success() {
            let what = match status.as_u16() {
                401 | 403 => {
                    " (the server refused the credentials; check the headers in Galamay's settings)"
                }
                _ => "",
            };
            return Err(format!(
                "the server answered HTTP {}{what}",
                status.as_u16()
            ));
        }
        Ok(resp)
    }

    async fn send_only(&self, msg: &Value) -> Result<(), String> {
        let resp = self.send(msg).await?;
        // The body of an answer to a notification is not needed.
        drop(resp);
        Ok(())
    }

    /// Posts a request and reads every message of the answer, a JSON body or
    /// an event stream, until the stream ends.
    async fn post(
        &self,
        msg: &Value,
        waiting: &Waiting,
        outbox: &mpsc::UnboundedSender<Value>,
        notes: &mpsc::UnboundedSender<Note>,
    ) -> Result<(), String> {
        let resp = self.send(msg).await?;
        let kind = resp
            .headers()
            .get(hyper::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let mut body = resp.into_body();
        if kind.starts_with("text/event-stream") {
            let mut events = Events::default();
            let mut total = 0usize;
            while let Some(frame) = body.frame().await {
                let frame = frame.map_err(|e| format!("the answer could not be read ({e})"))?;
                let Ok(data) = frame.into_data() else {
                    continue;
                };
                total += data.len();
                if total > 4 * MAX_MESSAGE_BYTES {
                    return Err("the server's answer is larger than 64 MB".into());
                }
                for event in events.push(&data)? {
                    if let Ok(v) = serde_json::from_str::<Value>(&event) {
                        take_in(v, waiting, outbox, notes);
                    }
                }
                if !waiting_for(waiting, msg) {
                    return Ok(());
                }
            }
            Ok(())
        } else if kind.starts_with("application/json") {
            let bytes = http_body_util::Limited::new(body, MAX_MESSAGE_BYTES)
                .collect()
                .await
                .map_err(|_| "the server's answer is larger than 16 MB or broke off".to_string())?
                .to_bytes();
            let v: Value = serde_json::from_slice(&bytes)
                .map_err(|_| "the server's answer is not JSON".to_string())?;
            take_in(v, waiting, outbox, notes);
            Ok(())
        } else {
            Err("the server answered with neither JSON nor an event stream".into())
        }
    }
}

/// Whether the request in `msg` still waits for its answer.
fn waiting_for(waiting: &Waiting, msg: &Value) -> bool {
    msg.get("id")
        .and_then(Value::as_u64)
        .is_some_and(|id| lock(waiting).contains_key(&id))
}

/// Server-sent events, split from the bytes as they come.
#[derive(Default)]
struct Events {
    line: Vec<u8>,
    data: String,
}

impl Events {
    /// Takes in `bytes` and returns the data of every event they complete.
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for &b in bytes {
            if b != b'\n' {
                self.line.push(b);
                if self.line.len() > MAX_MESSAGE_BYTES {
                    return Err("the server sent an event larger than 16 MB".into());
                }
                continue;
            }
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            let line = String::from_utf8_lossy(&self.line).into_owned();
            self.line.clear();
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(std::mem::take(&mut self.data));
                }
            } else if let Some(rest) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                if self.data.len() > MAX_MESSAGE_BYTES {
                    return Err("the server sent an event larger than 16 MB".into());
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn cmd_started_with_forward_slashes_reads_its_own_arguments() {
        use tokio::io::AsyncReadExt;
        let root = std::env::var("SystemRoot").unwrap().replace('\\', "/");
        let (_child, _stdin, mut stdout, _stderr) = spawn(
            &format!("{root}/System32/cmd.exe"),
            &["/c".to_string(), "ver".to_string()],
            None,
            &std::collections::BTreeMap::new(),
        )
        .unwrap();
        let mut said = String::new();
        stdout.read_to_string(&mut said).await.unwrap();
        assert!(said.contains("Windows"), "{said:?}");
    }

    #[test]
    fn events_are_split_across_chunks() {
        let mut e = Events::default();
        assert!(
            e.push(b"event: message\r\ndata: {\"a\":")
                .unwrap()
                .is_empty()
        );
        let got = e
            .push(b"1}\r\n\r\n: comment\n\ndata: x\ndata: y\n\n")
            .unwrap();
        assert_eq!(got, vec!["{\"a\":1}".to_string(), "x\ny".to_string()]);
    }

    /// A streamable HTTP server for one test: JSON for `initialize` (with a
    /// session), an event stream for `tools/list`, 202 for notifications.
    /// Each connection carries one request.
    async fn http_server() -> (u16, Arc<Mutex<Vec<String>>>) {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head, body) = loop {
                        let n = sock.read(&mut chunk).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                            let len: usize = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length: "))
                                .map_or(0, |v| v.trim().parse().unwrap());
                            while buf.len() < i + 4 + len {
                                let n = sock.read(&mut chunk).await.unwrap();
                                buf.extend_from_slice(&chunk[..n]);
                            }
                            break (head, buf[i + 4..i + 4 + len].to_vec());
                        }
                    };
                    let msg: Value = serde_json::from_slice(&body).unwrap();
                    let method = msg["method"].as_str().unwrap_or("").to_owned();
                    log.lock().unwrap().push(format!(
                        "{method} session={} auth={}",
                        head.contains("mcp-session-id: s-1"),
                        head.contains("authorization: bearer t")
                    ));
                    let id = msg["id"].clone();
                    let (kind, extra, body) = match method.as_str() {
                        "initialize" => (
                            "application/json",
                            "Mcp-Session-Id: s-1\r\n",
                            json!({"jsonrpc": "2.0", "id": id, "result": {
                                "protocolVersion": "2025-03-26",
                                "capabilities": {"tools": {}},
                                "serverInfo": {"name": "web", "version": "2"}
                            }})
                            .to_string(),
                        ),
                        "tools/list" => (
                            "text/event-stream",
                            "",
                            format!(
                                "event: message\ndata: {}\n\ndata: {}\n\n",
                                json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}),
                                json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "t"}]}})
                            ),
                        ),
                        _ => ("", "", String::new()),
                    };
                    let resp = if kind.is_empty() {
                        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (port, seen)
    }

    #[tokio::test]
    async fn streamable_http_keeps_the_session_and_reads_event_streams() {
        let (port, seen) = http_server().await;
        let (notes_tx, mut notes_rx) = mpsc::unbounded_channel();
        let transport = Transport::Http {
            url: format!("http://127.0.0.1:{port}/mcp"),
            headers: [("Authorization".to_string(), "Bearer t".to_string())].into(),
        };
        let (client, hello) = Client::connect(&transport, "1.0", notes_tx.clone())
            .await
            .unwrap();
        assert_eq!(hello.name, "web");
        assert!(hello.has_tools);
        let page = client
            .request("tools/list", json!({}), &notes_tx)
            .await
            .unwrap();
        assert_eq!(page["tools"][0]["name"], "t");
        assert_eq!(notes_rx.recv().await, Some(Note::ListChanged));
        // The notification after initialize went out too.
        for _ in 0..100 {
            if seen.lock().unwrap().len() >= 3 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let seen = seen.lock().unwrap().clone();
        assert!(
            seen.contains(&"initialize session=false auth=true".to_string()),
            "{seen:?}"
        );
        assert!(
            seen.contains(&"tools/list session=true auth=true".to_string()),
            "{seen:?}"
        );
        assert!(
            seen.contains(&"notifications/initialized session=true auth=true".to_string()),
            "{seen:?}"
        );
    }

    #[test]
    fn only_https_or_this_computer() {
        assert!(check_url("https://example.com/mcp").is_ok());
        assert!(check_url("http://127.0.0.1:3000/mcp").is_ok());
        assert!(check_url("http://localhost/mcp").is_ok());
        assert!(check_url("http://[::1]:8080/").is_ok());
        assert!(check_url("http://example.com/mcp").is_err());
        assert!(check_url("ftp://example.com").is_err());
        assert!(check_url("not a url").is_err());
    }

    #[test]
    fn requests_from_the_server_are_refused_and_answers_delivered() {
        let waiting: Waiting = Arc::new(Mutex::new(HashMap::new()));
        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let (note_tx, mut note_rx) = mpsc::unbounded_channel();
        let (tx, mut rx) = oneshot::channel();
        lock(&waiting).insert(7, tx);
        take_in(
            json!([
                {"jsonrpc": "2.0", "id": "s1", "method": "sampling/createMessage", "params": {}},
                {"jsonrpc": "2.0", "method": "notifications/tools/list_changed"},
                {"jsonrpc": "2.0", "id": 7, "result": {"ok": true}},
                {"jsonrpc": "2.0", "id": 99, "result": {}},
                "junk"
            ]),
            &waiting,
            &out_tx,
            &note_tx,
        );
        let reply = out_rx.try_recv().unwrap();
        assert_eq!(reply["id"], "s1");
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(note_rx.try_recv().unwrap(), Note::ListChanged);
        assert_eq!(rx.try_recv().unwrap().unwrap(), json!({"ok": true}));
    }
}

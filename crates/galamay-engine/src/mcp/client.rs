//! A client for one MCP server (section 6, "Connected servers"): JSON-RPC
//! 2.0 over a program's standard input and output, over streamable HTTP, over
//! the older HTTP with server-sent events, or over a WebSocket.
//!
//! Galamay calls tools and reads resources and prompts. A request from the server (sampling, roots,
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
use super::oauth::Auth;
use futures_util::{SinkExt as _, StreamExt as _};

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
    /// Its list of tools, resources or prompts changed.
    ListChanged,
    /// `notifications/progress` for a request that named `token`.
    Progress {
        token: String,
        progress: galamay_protocol::wire::CardProgress,
    },
    /// The connection ended, and why.
    Closed(String),
}

type Waiting = Arc<Mutex<Waits>>;

/// The requests that wait for an answer.
#[derive(Default)]
struct Waits {
    open: HashMap<u64, oneshot::Sender<Result<Value, String>>>,
    /// Why no answer can come any more: every later request fails with it.
    ended: Option<String>,
}

/// Fails every request that waits, and those still to come.
fn end_waits(waiting: &Waiting, why: &str) {
    let mut w = lock(waiting);
    w.ended = Some(why.to_owned());
    for (_, tx) in w.open.drain() {
        let _ = tx.send(Err(why.to_owned()));
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What the server said about itself in `initialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ServerHello {
    pub name: String,
    pub version: String,
    pub has_tools: bool,
    pub has_resources: bool,
    pub has_prompts: bool,
}

/// One open connection.
pub(crate) struct Client {
    conn: Conn,
    waiting: Waiting,
    next: AtomicU64,
    /// Messages that need no answer: replies to the server and
    /// notifications.
    outbox: mpsc::UnboundedSender<Value>,
    /// The task that reads the event stream of the older HTTP transport, or
    /// that runs the WebSocket; it ends with the connection.
    stream: Option<Reader>,
}

/// The task that reads an event stream; it ends when this is dropped.
struct Reader(tokio::task::AbortHandle);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum Conn {
    Stdio {
        /// Holds the program; dropping it ends the program and everything
        /// it started.
        _child: Mutex<Option<Box<dyn std::any::Any + Send>>>,
        stderr: Arc<Mutex<VecDeque<String>>>,
    },
    Http(Arc<Http>),
    /// The socket is run by the task in [`Client::stream`].
    WebSocket,
}

struct Http {
    client: hyper_util::client::legacy::Client<
        hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
        Full<Bytes>,
    >,
    url: hyper::Uri,
    headers: Vec<(hyper::header::HeaderName, hyper::header::HeaderValue)>,
    /// The user's sign-in, when the server has one.
    auth: Arc<Auth>,
    session: Mutex<Option<hyper::header::HeaderValue>>,
    version: Mutex<Option<hyper::header::HeaderValue>>,
    /// The parameters of `initialize`, to start another session with.
    hello: Mutex<Option<Value>>,
    /// Held while a session the server forgot is started again.
    renewing: tokio::sync::Mutex<()>,
    /// The HTTP status of the last answer that was not a success.
    refused: std::sync::atomic::AtomicU16,
    /// Where messages go on the older HTTP transport, as the server's event
    /// stream named it; the answers come on that stream.
    endpoint: Mutex<Option<hyper::Uri>>,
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
    let whole = |v: &Value| v.as_f64().filter(|f| *f >= 0.0).map(|f| f.min(1e15) as u64);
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
            if matches!(
                method.as_str(),
                "notifications/tools/list_changed"
                    | "notifications/resources/list_changed"
                    | "notifications/prompts/list_changed"
            ) {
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
            let Some(tx) = lock(waiting).open.remove(&id) else {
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
    /// [`Client::connect_with`] without a sign-in.
    #[cfg(test)]
    pub(crate) async fn connect(
        transport: &Transport,
        app_version: &str,
        notes: mpsc::UnboundedSender<Note>,
    ) -> Result<(Client, ServerHello), String> {
        Client::connect_with(transport, app_version, notes, Auth::none()).await
    }

    /// Starts or reaches the server and runs `initialize`. `auth` is the
    /// user's sign-in to a server reached over the network.
    pub(crate) async fn connect_with(
        transport: &Transport,
        app_version: &str,
        notes: mpsc::UnboundedSender<Note>,
        auth: Arc<Auth>,
    ) -> Result<(Client, ServerHello), String> {
        let waiting: Waiting = Waiting::default();
        let (outbox, outbox_rx) = mpsc::unbounded_channel::<Value>();
        let mut socket_task = None;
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
                let provider = rustls::crypto::ring::default_provider();
                let http = Arc::new(Http::new(url, headers, auth.clone(), provider)?);
                tokio::spawn(post_outbox(http.clone(), outbox_rx));
                Conn::Http(http)
            }
            Transport::WebSocket { url, headers } => {
                let socket = open_socket(url, headers, &auth).await?;
                let task = tokio::spawn(run_socket(
                    socket,
                    auth.clone(),
                    outbox_rx,
                    waiting.clone(),
                    outbox.clone(),
                    notes.clone(),
                    SEND_WAIT,
                ));
                socket_task = Some(Reader(task.abort_handle()));
                Conn::WebSocket
            }
        };
        let mut client = Client {
            conn,
            waiting,
            next: AtomicU64::new(1),
            outbox,
            stream: socket_task,
        };
        let who = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "Galamay", "version": app_version}
        });
        if let Conn::Http(h) = &client.conn {
            *lock(&h.hello) = Some(who.clone());
        }
        let hello = match client.request("initialize", who.clone(), &notes).await {
            Ok(h) => h,
            Err(e) => {
                let Conn::Http(http) = &client.conn else {
                    return Err(e);
                };
                // What a server that knows only the older transport answers
                // to a message posted to its address.
                if !matches!(http.refused.load(Ordering::Relaxed), 400 | 404 | 405) {
                    return Err(e);
                }
                let reader =
                    open_stream(http, client.waiting.clone(), client.outbox.clone(), &notes)
                        .await
                        .map_err(|_| e)?;
                client.stream = Some(reader);
                client.request("initialize", who, &notes).await?
            }
        };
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
        let can = |what: &str| {
            hello
                .get("capabilities")
                .and_then(|c| c.get(what))
                .is_some()
        };
        let server = ServerHello {
            name: field("name"),
            version: field("version"),
            has_tools: can("tools"),
            has_resources: can("resources"),
            has_prompts: can("prompts"),
        };
        client.notify("notifications/initialized", json!({}));
        auth.accepted();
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
        {
            let mut w = lock(&self.waiting);
            if let Some(why) = &w.ended {
                return Err(why.clone());
            }
            w.open.insert(id, tx);
        }
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        match &self.conn {
            Conn::Stdio { .. } | Conn::WebSocket => {
                if self.outbox.send(msg).is_err() {
                    lock(&self.waiting).open.remove(&id);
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
                        // The answer comes on the event stream.
                        Ok(()) if lock(&h.endpoint).is_some() => return,
                        Ok(()) => "the server ended its answer without a result".to_string(),
                        Err(e) => {
                            if e.lost {
                                let _ = notes.send(Note::Closed(e.why.clone()));
                            }
                            e.why
                        }
                    };
                    if let Some(tx) = lock(&waiting).open.remove(&id) {
                        let _ = tx.send(Err(why));
                    }
                });
            }
        }
        Ok((id, rx))
    }

    /// Stops waiting for request `id` and tells the server.
    pub(crate) fn cancel(&self, id: u64, reason: &str) {
        lock(&self.waiting).open.remove(&id);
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
            Conn::Http(_) | Conn::WebSocket => "the connection to the server ended".into(),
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
        lock(self.waiting).open.remove(&self.id);
    }
}

type Spawned = (
    Box<dyn std::any::Any + Send>,
    tokio::process::ChildStdin,
    tokio::process::ChildStdout,
    tokio::process::ChildStderr,
);

/// Starts a server program with no window; it ends when the connection is
/// dropped, with everything it started.
fn spawn(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &std::collections::BTreeMap<String, String>,
) -> Result<Spawned, String> {
    use process_wrap::tokio::{CommandWrap, KillOnDrop};
    use std::process::Stdio;

    let program = program_path(program, cfg!(windows));
    let mut cmd = CommandWrap::with_new(&program, |c| {
        c.args(args);
        if let Some(d) = cwd {
            c.current_dir(d);
        }
        crate::clean_env(c.as_std_mut());
        let names = std::env::vars_os().map(|(k, _)| k);
        crate::procs::without_own_variables(c.as_std_mut(), names);
        c.envs(env);
        c.stdin(Stdio::piped());
        c.stdout(Stdio::piped());
        c.stderr(Stdio::piped());
    });
    let mark = crate::procs::together(&mut cmd);
    cmd.wrap(KillOnDrop);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("the server program could not start ({e})"))?;
    let stdin = child.stdin().take();
    let stdout = child.stdout().take();
    let stderr = child.stderr().take();
    // All three are pipes; a child without one is ended when dropped here.
    stdin
        .zip(stdout)
        .zip(stderr)
        .map(move |((i, o), e)| {
            let program: Box<dyn std::any::Any + Send> =
                Box::new(crate::procs::Together::new(child, true, mark));
            (program, i, o, e)
        })
        .ok_or("the server program's input and output could not be opened")
        .map_err(str::to_owned)
}

/// The path is also the first word of the command line, and `cmd.exe` takes
/// the `/c` of `System32/cmd.exe` there for its own switch: on Windows it is
/// written with backslashes.
fn program_path(program: &str, windows: bool) -> String {
    if windows {
        program.replace('/', "\\")
    } else {
        program.to_owned()
    }
}

async fn write_lines(
    mut stdin: impl tokio::io::AsyncWrite + Unpin,
    mut rx: mpsc::UnboundedReceiver<Value>,
) {
    while let Some(msg) = rx.recv().await {
        let mut line = msg.to_string().into_bytes();
        line.push(b'\n');
        let sent = async {
            stdin.write_all(&line).await?;
            stdin.flush().await
        };
        if sent.await.is_err() {
            return;
        }
    }
}

async fn read_lines(
    stdout: impl tokio::io::AsyncRead + Unpin,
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
    end_waits(&waiting, &why);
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

/// How long an event stream may take to name the address for messages.
const ENDPOINT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Opens the event stream of the older HTTP transport and waits for the
/// address it names for messages. The task returned reads the stream until
/// it ends, which ends the connection.
async fn open_stream(
    http: &Arc<Http>,
    waiting: Waiting,
    outbox: mpsc::UnboundedSender<Value>,
    notes: &mpsc::UnboundedSender<Note>,
) -> Result<Reader, String> {
    let resp = http
        .authorized(|token| {
            let mut b = hyper::Request::get(http.url.clone())
                .header(hyper::header::ACCEPT, "text/event-stream")
                .header(hyper::header::CACHE_CONTROL, "no-store");
            for (k, v) in &with_token(&http.headers, token) {
                b = b.header(k, v);
            }
            built(b, Bytes::new())
        })
        .await?;
    let is_stream = resp
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().starts_with("text/event-stream"));
    if !resp.status().is_success() || !is_stream {
        return Err("the server has no event stream at this address".into());
    }
    let mut body = resp.into_body();
    let (ready_tx, ready_rx) = oneshot::channel();
    let notes = notes.clone();
    let http = http.clone();
    let task = tokio::spawn(async move {
        let mut ready = Some(ready_tx);
        let mut events = Events::default();
        let why = 'read: loop {
            let data = match body.frame().await {
                None => break "the server ended its event stream".to_string(),
                Some(Err(e)) => break format!("the event stream broke off ({e})"),
                // Anything but data (trailers) adds nothing.
                Some(Ok(f)) => f.into_data().unwrap_or_default(),
            };
            let list = match events.push(&data) {
                Ok(l) => l,
                Err(e) => break e,
            };
            for (name, data) in list {
                if name == "endpoint" {
                    // Only the first one counts.
                    let Some(tx) = ready.take() else { continue };
                    match message_address(&http.url, data.trim()) {
                        Ok(uri) => {
                            *lock(&http.endpoint) = Some(uri);
                            let _ = tx.send(());
                        }
                        Err(e) => break 'read e,
                    }
                } else if let Ok(mut v) = serde_json::from_str::<Value>(&data) {
                    http.auth.scrub(&mut v);
                    take_in(v, &waiting, &outbox, &notes);
                }
            }
        };
        end_waits(&waiting, &why);
        let _ = notes.send(Note::Closed(why));
    });
    let reader = Reader(task.abort_handle());
    match tokio::time::timeout(ENDPOINT_WAIT, ready_rx).await {
        Ok(Ok(())) => Ok(reader),
        _ => Err("the event stream named no address for messages".into()),
    }
}

/// The address for messages an event stream at `base` named. It must be on
/// the same server: the user's headers, which may hold a key, go there.
fn message_address(base: &hyper::Uri, named: &str) -> Result<hyper::Uri, String> {
    let origin = format!(
        "{}://{}",
        base.scheme_str().unwrap_or("https"),
        base.authority().map_or("", |a| a.as_str())
    );
    let path_end = named.find(['/', '?', '#']).unwrap_or(named.len());
    // A scheme comes before any slash: `://` in a query is text.
    let absolute = named[..path_end].ends_with(':') && named[path_end..].starts_with("//");
    let full = if absolute {
        named.to_owned()
    } else if named.starts_with('/') {
        format!("{origin}{named}")
    } else if named.starts_with('?') {
        format!("{origin}{}{named}", base.path())
    } else {
        let dir = base.path().rsplit_once('/').map_or("", |(d, _)| d);
        format!("{origin}{dir}/{named}")
    };
    let uri: hyper::Uri = full
        .parse()
        .map_err(|_| "the event stream named an address that is not valid".to_string())?;
    if named.starts_with("//")
        || uri.scheme() != base.scheme()
        || uri.authority() != base.authority()
    {
        return Err("the event stream named an address on another server".into());
    }
    Ok(uri)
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

type HeaderList = Vec<(hyper::header::HeaderName, hyper::header::HeaderValue)>;

/// The user's headers as names and values; the values are marked sensitive so
/// they stay out of debug output.
fn parse_headers(
    headers: &std::collections::BTreeMap<String, String>,
) -> Result<HeaderList, String> {
    let mut list = Vec::new();
    for (k, v) in headers {
        let name = hyper::header::HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| format!("the header name {} is not valid", cut(k, 40)))?;
        let mut value = hyper::header::HeaderValue::from_str(v)
            .map_err(|_| format!("the value of header {} is not valid", cut(k, 40)))?;
        value.set_sensitive(true);
        list.push((name, value));
    }
    Ok(list)
}

/// The headers to send: the user's, with the token of a sign-in in the place
/// of any `Authorization` of theirs.
fn with_token(headers: &HeaderList, token: Option<&str>) -> HeaderList {
    let mut list = headers.clone();
    let value =
        token.and_then(|t| hyper::header::HeaderValue::from_str(&format!("Bearer {t}")).ok());
    if let Some(mut value) = value {
        value.set_sensitive(true);
        list.retain(|(name, _)| name != hyper::header::AUTHORIZATION);
        list.push((hyper::header::AUTHORIZATION, value));
    }
    list
}

/// What is added to the words of a refusal with `status`.
fn refusal(status: u16) -> &'static str {
    match status {
        401 => {
            " (the server asks you to sign in, or refused the token; see the Tools page in Galamay)"
        }
        403 => {
            " (the server refused the credentials; check its token on the Tools page in Galamay, or remove it and add it again)"
        }
        _ => "",
    }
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

/// Checks the address of a WebSocket server: `wss`, or `ws` to this computer
/// only. The same rule as [`check_url`], so what is sent cannot be read on the
/// way to another computer.
pub(crate) fn check_ws_url(url: &str) -> Result<hyper::Uri, String> {
    let uri: hyper::Uri = url
        .parse()
        .map_err(|_| "the address is not a valid URL".to_string())?;
    let host = uri.host().unwrap_or("");
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    match uri.scheme_str() {
        Some("wss") => Ok(uri),
        Some("ws") if is_loopback(host) => Ok(uri),
        Some("ws") => Err(
            "a server on another computer must use wss, so what is sent to it cannot be read on the way"
                .into(),
        ),
        _ => Err("the address must start with wss://".into()),
    }
}

/// Checks the headers of a WebSocket server: valid, and none that the opening
/// request sets itself.
pub(crate) fn check_ws_headers(
    headers: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    ws_headers(headers).map(drop)
}

/// The headers of the opening request, checked.
fn ws_headers(headers: &std::collections::BTreeMap<String, String>) -> Result<HeaderList, String> {
    let list = parse_headers(headers)?;
    for (name, _) in &list {
        let n = name.as_str();
        if n.starts_with("sec-websocket-")
            || matches!(
                n,
                "host" | "upgrade" | "connection" | "content-length" | "transfer-encoding"
            )
        {
            return Err(format!("the header {n} is set by Galamay"));
        }
    }
    Ok(list)
}

/// The longest wait for one message to be written to a WebSocket.
const SEND_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

type Socket = tokio_tungstenite::WebSocketStream<
    hyper_util::rt::TokioIo<
        hyper_rustls::MaybeHttpsStream<hyper_util::rt::TokioIo<tokio::net::TcpStream>>,
    >,
>;

fn ws_config() -> tokio_tungstenite::tungstenite::protocol::WebSocketConfig {
    tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES))
}

/// Opens a connection to a WebSocket server and asks for the sub-protocol
/// `mcp`. The connection is made, and secured for `wss`, as the HTTP
/// transports do it. A sign-in's token goes with the opening request.
async fn open_socket(
    url: &str,
    headers: &std::collections::BTreeMap<String, String>,
    auth: &Auth,
) -> Result<Socket, String> {
    use tokio_tungstenite::tungstenite::Error as E;

    let uri = check_ws_url(url)?;
    let list = ws_headers(headers)?;
    let token = auth.bearer().await;
    let provider = rustls::crypto::ring::default_provider;
    let mut got = socket_once(&uri, with_token(&list, token.as_deref()), provider()).await;
    if matches!(&got, Err(SocketFailure::Socket(E::Http(r))) if r.status().as_u16() == 401) {
        if let Some(new) = auth.rejected(token.as_deref()).await {
            got = socket_once(&uri, with_token(&list, Some(&new)), provider()).await;
        }
    }
    got.map_err(|e| match e {
        SocketFailure::Words(w) => w,
        SocketFailure::Socket(e) => {
            if let E::Http(r) = &e {
                if r.status().as_u16() == 401 {
                    auth.note_refused(r.headers());
                }
            }
            socket_error(&e)
        }
    })
}

/// Why a WebSocket was not opened.
enum SocketFailure {
    Words(String),
    Socket(tokio_tungstenite::tungstenite::Error),
}

/// The opening request of a WebSocket with the headers in `list`.
fn upgrade_request(
    uri: &hyper::Uri,
    list: HeaderList,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, String> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let mut req = uri
        .clone()
        .into_client_request()
        .map_err(|e| format!("the request could not be built ({e})"))?;
    req.headers_mut().insert(
        hyper::header::SEC_WEBSOCKET_PROTOCOL,
        hyper::header::HeaderValue::from_static("mcp"),
    );
    for (k, v) in list {
        req.headers_mut().insert(k, v);
    }
    Ok(req)
}

/// One attempt to open a WebSocket with the headers in `list`, with the
/// ciphers of `provider`.
async fn socket_once(
    uri: &hyper::Uri,
    list: HeaderList,
    provider: rustls::crypto::CryptoProvider,
) -> Result<Socket, SocketFailure> {
    use SocketFailure::Words;
    use futures_util::TryFutureExt;
    use tower_service::Service;

    let req = upgrade_request(uri, list).map_err(Words)?;
    let secure = uri.scheme_str() == Some("wss");
    let authority = uri.authority().map_or("", |a| a.as_str());
    let to = format!("{}://{authority}/", if secure { "https" } else { "http" });
    let mut tls = connector(provider).map_err(Words)?;
    let ready = std::future::poll_fn(|cx| tls.poll_ready(cx)).await;
    let to = ready.and_then(|()| to.parse::<hyper::Uri>().map_err(Into::into));
    let stream = futures_util::future::ready(to)
        .and_then(|to| tls.call(to))
        .await
        .map_err(|e| Words(format!("the server could not be reached ({e})")))?;
    let (socket, _) = tokio_tungstenite::client_async_with_config(
        req,
        hyper_util::rt::TokioIo::new(stream),
        Some(ws_config()),
    )
    .await
    .map_err(SocketFailure::Socket)?;
    Ok(socket)
}

/// What went wrong with a WebSocket, in words for the user. The headers of
/// the request, which may hold a key, are never named.
fn socket_error(e: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error as E;
    use tokio_tungstenite::tungstenite::error::{CapacityError, ProtocolError};
    match e {
        E::Http(resp) => format!(
            "the server answered HTTP {} to the WebSocket request{}",
            resp.status().as_u16(),
            refusal(resp.status().as_u16())
        ),
        E::Protocol(ProtocolError::SecWebSocketSubProtocolError(_)) => {
            "the server did not accept the sub-protocol mcp".into()
        }
        E::Capacity(CapacityError::MessageTooLong { .. }) => {
            "the server sent a message larger than 16 MB".into()
        }
        E::ConnectionClosed | E::AlreadyClosed => "the server closed the connection".into(),
        other => format!(
            "the WebSocket connection failed ({})",
            cut(&other.to_string(), 200)
        ),
    }
}

/// Runs a WebSocket until it ends: what is queued goes out as text frames,
/// what comes in is handled like a line from a program. The end of the
/// connection fails every wait and is noted.
async fn run_socket(
    mut socket: Socket,
    auth: Arc<Auth>,
    mut rx: mpsc::UnboundedReceiver<Value>,
    waiting: Waiting,
    outbox: mpsc::UnboundedSender<Value>,
    notes: mpsc::UnboundedSender<Note>,
    send_wait: std::time::Duration,
) {
    use tokio_tungstenite::tungstenite::Message;
    let why = loop {
        tokio::select! {
            // What waits to go out goes first, so a server that only sends
            // cannot make the queue of replies to it grow without end.
            biased;
            out = rx.recv() => match out {
                None => break "the connection was closed".to_string(),
                Some(msg) => {
                    let sent = tokio::time::timeout(
                        send_wait,
                        socket.send(Message::text(msg.to_string())),
                    )
                    .await;
                    match sent {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => break socket_error(&e),
                        Err(_) => break "the server did not take a message within 30 seconds".to_string(),
                    }
                }
            },
            incoming = socket.next() => match incoming {
                None => break "the server ended the connection".to_string(),
                Some(Err(e)) => break socket_error(&e),
                Some(Ok(Message::Text(text))) => {
                    // Anything that is not JSON is skipped.
                    if let Ok(mut v) = serde_json::from_str::<Value>(text.as_str()) {
                        auth.scrub(&mut v);
                        take_in(v, &waiting, &outbox, &notes);
                    }
                }
                Some(Ok(Message::Close(frame))) => {
                    // The reason is the server's own words and could repeat
                    // a token it was sent, so only the number is shown.
                    break match frame {
                        Some(f) => format!(
                            "the server closed the connection (code {})",
                            u16::from(f.code)
                        ),
                        None => "the server closed the connection".to_string(),
                    };
                }
                // Pings are answered by the library; binary frames are not
                // part of the protocol.
                Some(Ok(_)) => {}
            },
        }
    };
    // Nothing more is taken for sending before the waits are failed, so a
    // request made from now on fails by itself instead of waiting for an
    // answer that cannot come.
    rx.close();
    end_waits(&waiting, &why);
    let _ = notes.send(Note::Closed(why));
    // Answers a close request, when there is one; no wait for more.
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1), socket.close(None)).await;
}

/// The answer, when it is a success.
fn answered(
    resp: hyper::Response<hyper::body::Incoming>,
) -> Result<hyper::Response<hyper::body::Incoming>, String> {
    let status = resp.status();
    if status.is_success() {
        return Ok(resp);
    }
    Err(format!(
        "the server answered HTTP {}{}",
        status.as_u16(),
        refusal(status.as_u16())
    ))
}

/// What connects by HTTP, and by TLS with the ciphers of `provider`.
fn connector(
    provider: rustls::crypto::CryptoProvider,
) -> Result<hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>, String>
{
    hyper_rustls::HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(provider)
        .map(|b| b.https_or_http().enable_http1().build())
        .map_err(|e| format!("secure connections could not be set up ({e})"))
}

/// The request `b` makes with `body`.
fn built(
    b: hyper::http::request::Builder,
    body: Bytes,
) -> Result<hyper::Request<Full<Bytes>>, String> {
    b.body(Full::new(body))
        .map_err(|e| format!("the request could not be built ({e})"))
}

/// Why a request failed, in words, and whether the server was not reached at
/// all: then it is no longer connected.
#[derive(Debug)]
struct Failed {
    why: String,
    lost: bool,
}

impl From<String> for Failed {
    fn from(why: String) -> Self {
        Failed { why, lost: false }
    }
}

impl From<Failed> for String {
    fn from(f: Failed) -> Self {
        f.why
    }
}

impl Http {
    fn new(
        url: &str,
        headers: &std::collections::BTreeMap<String, String>,
        auth: Arc<Auth>,
        provider: rustls::crypto::CryptoProvider,
    ) -> Result<Http, String> {
        let url = check_url(url)?;
        let list = parse_headers(headers)?;
        let tls = connector(provider)?;
        let client =
            hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
                .build(tls);
        Ok(Http {
            client,
            url,
            headers: list,
            auth,
            session: Mutex::new(None),
            version: Mutex::new(None),
            hello: Mutex::new(None),
            renewing: tokio::sync::Mutex::new(()),
            refused: std::sync::atomic::AtomicU16::new(0),
            endpoint: Mutex::new(None),
        })
    }

    fn build(
        &self,
        msg: &Value,
        token: Option<&str>,
    ) -> Result<hyper::Request<Full<Bytes>>, String> {
        use hyper::header::{ACCEPT, CONTENT_TYPE};
        let to = lock(&self.endpoint)
            .clone()
            .unwrap_or_else(|| self.url.clone());
        let mut b = hyper::Request::post(to)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream");
        for (k, v) in &with_token(&self.headers, token) {
            b = b.header(k, v);
        }
        if let Some(s) = lock(&self.session).clone() {
            b = b.header("mcp-session-id", s);
        }
        if let Some(v) = lock(&self.version).clone() {
            b = b.header("mcp-protocol-version", v);
        }
        built(b, Bytes::from(msg.to_string()))
    }

    /// Sends what `request` builds with the sign-in's token. A 401 is
    /// tried once more with a renewed token; one that stays is recorded.
    async fn authorized(
        &self,
        request: impl Fn(Option<&str>) -> Result<hyper::Request<Full<Bytes>>, String>,
    ) -> Result<hyper::Response<hyper::body::Incoming>, Failed> {
        let send = |req: Result<hyper::Request<Full<Bytes>>, String>| async {
            self.client.request(req?).await.map_err(|e| Failed {
                why: format!("the server could not be reached ({e})"),
                lost: true,
            })
        };
        let token = self.auth.bearer().await;
        let mut resp = send(request(token.as_deref())).await;
        let unauthorized = resp
            .as_ref()
            .is_ok_and(|r| r.status() == hyper::StatusCode::UNAUTHORIZED);
        if unauthorized {
            if let Some(new) = self.auth.rejected(token.as_deref()).await {
                resp = send(request(Some(&new))).await;
            }
        }
        let resp = resp?;
        if resp.status() == hyper::StatusCode::UNAUTHORIZED {
            self.auth.note_refused(resp.headers());
        } else if resp.status().is_success() {
            self.auth.accepted();
        }
        Ok(resp)
    }

    /// Posts one message. A server that was restarted no longer knows the
    /// session (404): another one is started and the message posted again.
    async fn send(&self, msg: &Value) -> Result<hyper::Response<hyper::body::Incoming>, Failed> {
        let had = lock(&self.session).clone();
        let resp = self.send_once(msg).await?;
        let Some(had) = had.filter(|_| resp.status() == hyper::StatusCode::NOT_FOUND) else {
            return Ok(answered(resp)?);
        };
        self.renew(&had).await.map_err(|e| Failed {
            why: format!(
                "the server ended the session and gave no other one ({})",
                e.why
            ),
            lost: e.lost,
        })?;
        let again = self.send_once(msg).await;
        again.and_then(|resp| answered(resp).map_err(Failed::from))
    }

    /// Starts another session in place of `old`, unless that is done.
    async fn renew(&self, old: &hyper::header::HeaderValue) -> Result<(), Failed> {
        let _one = self.renewing.lock().await;
        {
            let mut session = lock(&self.session);
            if session.as_ref() != Some(old) {
                return Ok(());
            }
            *session = None;
        }
        let started = self.initialize_again().await;
        if started.is_err() {
            // The next request finds it unknown again, and tries again.
            *lock(&self.session) = Some(old.clone());
        }
        started
    }

    async fn initialize_again(&self) -> Result<(), Failed> {
        let who = lock(&self.hello).clone();
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": who});
        let resp = answered(self.send_once(&hello).await?)?;
        let (waiting, (tx, rx)) = (Waiting::default(), oneshot::channel());
        lock(&waiting).open.insert(0, tx);
        // Nothing else is expected before the session is open.
        let (outbox, _) = mpsc::unbounded_channel();
        let (notes, _) = mpsc::unbounded_channel();
        self.read_answer(resp, &hello, &waiting, &outbox, &notes)
            .await?;
        end_waits(&waiting, "the server ended its answer without a result");
        // The wait was answered or failed just above.
        rx.await.unwrap_or(Err("channel closed".to_string()))?;
        let ready = json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}});
        answered(self.send_once(&ready).await?)?;
        Ok(())
    }

    async fn send_once(
        &self,
        msg: &Value,
    ) -> Result<hyper::Response<hyper::body::Incoming>, Failed> {
        let resp = self.authorized(|token| self.build(msg, token)).await?;
        if let Some(s) = resp.headers().get("mcp-session-id") {
            if s.len() <= 256 && s.to_str().is_ok() {
                *lock(&self.session) = Some(s.clone());
            }
        }
        let status = resp.status();
        if !status.is_success() {
            self.refused.store(status.as_u16(), Ordering::Relaxed);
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
    ) -> Result<(), Failed> {
        let before = lock(&self.session).clone();
        let resp = self.send(msg).await?;
        if before.is_some() && *lock(&self.session) != before {
            // It was restarted, maybe as another version with other tools.
            let _ = notes.send(Note::ListChanged);
        }
        if lock(&self.endpoint).is_some() {
            return Ok(());
        }
        self.read_answer(resp, msg, waiting, outbox, notes).await?;
        Ok(())
    }

    /// Reads every message of the answer to `msg`.
    async fn read_answer(
        &self,
        resp: hyper::Response<hyper::body::Incoming>,
        msg: &Value,
        waiting: &Waiting,
        outbox: &mpsc::UnboundedSender<Value>,
        notes: &mpsc::UnboundedSender<Note>,
    ) -> Result<(), String> {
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
                // Anything but data (trailers) adds nothing.
                let data = frame.into_data().unwrap_or_default();
                total += data.len();
                if total > 4 * MAX_MESSAGE_BYTES {
                    return Err("the server's answer is larger than 64 MB".into());
                }
                for (_, event) in events.push(&data)? {
                    if let Ok(mut v) = serde_json::from_str::<Value>(&event) {
                        self.auth.scrub(&mut v);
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
            let mut v: Value = serde_json::from_slice(&bytes)
                .map_err(|_| "the server's answer is not JSON".to_string())?;
            self.auth.scrub(&mut v);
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
        .is_some_and(|id| lock(waiting).open.contains_key(&id))
}

/// Server-sent events, split from the bytes as they come.
#[derive(Default)]
struct Events {
    line: Vec<u8>,
    name: String,
    data: String,
}

impl Events {
    /// Takes in `bytes` and returns the name and the data of every event
    /// they complete.
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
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
                let name = std::mem::take(&mut self.name);
                if !self.data.is_empty() {
                    out.push((name, std::mem::take(&mut self.data)));
                }
            } else if let Some(rest) = line.strip_prefix("event:") {
                self.name = cut(rest.trim(), 60);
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
        assert_eq!(
            got,
            vec![
                ("message".to_string(), "{\"a\":1}".to_string()),
                (String::new(), "x\ny".to_string())
            ]
        );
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

    /// A server of the older transport: 405 for a message posted to its
    /// address, an event stream for GET that names `address`, and the
    /// answers to what is posted there on that stream.
    async fn sse_server(address: &'static str) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = mpsc::unbounded_channel::<String>();
        let rx = Arc::new(tokio::sync::Mutex::new(rx));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (tx, rx) = (tx.clone(), rx.clone());
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head, body) = loop {
                        let n = sock.read(&mut chunk).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                            continue;
                        };
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .map_or(0, |v| v.trim().parse().unwrap());
                        if buf.len() >= i + 4 + len {
                            break (head, buf[i + 4..].to_vec());
                        }
                    };
                    if head.starts_with("get /sse ") {
                        let start = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\nevent: endpoint\ndata: {address}\n\n"
                        );
                        sock.write_all(start.as_bytes()).await.unwrap();
                        let mut rx = rx.lock().await;
                        while let Some(m) = rx.recv().await {
                            if m == "end" {
                                return;
                            }
                            let m = format!("event: message\ndata: {m}\n\n");
                            sock.write_all(m.as_bytes()).await.unwrap();
                        }
                        return;
                    }
                    let status = if head.starts_with("post /messages?s=1 ")
                        && head.contains("authorization: bearer t")
                    {
                        let msg: Value = serde_json::from_slice(&body).unwrap();
                        let result = match msg["method"].as_str().unwrap_or("") {
                            "initialize" => Some(json!({
                                "protocolVersion": "2024-11-05",
                                "capabilities": {"tools": {}, "prompts": {}},
                                "serverInfo": {"name": "old", "version": "1"}
                            })),
                            "tools/list" => Some(json!({"tools": [{"name": "t"}]})),
                            "end" => {
                                tx.send("end".into()).unwrap();
                                None
                            }
                            _ => None,
                        };
                        if let Some(r) = result {
                            let m = json!({"jsonrpc": "2.0", "id": msg["id"], "result": r});
                            tx.send(m.to_string()).unwrap();
                        }
                        "202 Accepted"
                    } else {
                        "405 Method Not Allowed"
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    fn sse_transport(port: u16) -> Transport {
        Transport::Http {
            url: format!("http://127.0.0.1:{port}/sse"),
            headers: [("Authorization".to_string(), "Bearer t".to_string())].into(),
        }
    }

    #[tokio::test]
    async fn the_older_event_stream_transport_works_and_its_end_is_noticed() {
        let port = sse_server("/messages?s=1").await;
        let (notes, mut notes_rx) = mpsc::unbounded_channel();
        let (client, hello) = Client::connect(&sse_transport(port), "1.0", notes.clone())
            .await
            .unwrap();
        assert_eq!(hello.name, "old");
        assert!(hello.has_tools && hello.has_prompts && !hello.has_resources);
        let page = client
            .request("tools/list", json!({}), &notes)
            .await
            .unwrap();
        assert_eq!(page["tools"][0]["name"], "t");
        // The stream ends while a request waits: the wait ends too.
        let err = client.request("end", json!({}), &notes).await.unwrap_err();
        assert!(err.contains("event stream"), "{err}");
        assert!(matches!(notes_rx.recv().await, Some(Note::Closed(_))));
    }

    #[tokio::test]
    async fn an_event_stream_that_names_another_server_is_refused() {
        let port = sse_server("http://127.0.0.2:9/messages?s=1").await;
        let (notes, _rx) = mpsc::unbounded_channel();
        let got = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            Client::connect(&sse_transport(port), "1.0", notes),
        )
        .await
        .unwrap();
        assert!(got.is_err());
    }

    #[test]
    fn the_address_for_messages_stays_on_the_server() {
        let base: hyper::Uri = "https://example.com/a/sse".parse().unwrap();
        let ok = |n: &str| message_address(&base, n).map(|u| u.to_string());
        assert_eq!(ok("/m?x=1").unwrap(), "https://example.com/m?x=1");
        assert_eq!(ok("m").unwrap(), "https://example.com/a/m");
        assert_eq!(ok("?s=1").unwrap(), "https://example.com/a/sse?s=1");
        assert_eq!(
            ok("/m?to=https://evil.com/").unwrap(),
            "https://example.com/m?to=https://evil.com/"
        );
        assert_eq!(
            ok("https://example.com/m").unwrap(),
            "https://example.com/m"
        );
        for bad in [
            "https://evil.com/m",
            "http://example.com/m",
            "//evil.com/m",
            "https://example.com@evil.com/m",
            "https://example.com:444/m",
        ] {
            assert!(ok(bad).is_err(), "{bad}");
        }
    }

    /// What the WebSocket stand-in server does after the handshake.
    #[derive(Clone, Copy, PartialEq)]
    enum Socket {
        /// Answers like a server that works.
        Works,
        /// Does not name the sub-protocol in its answer.
        NoProtocol,
        /// Refuses the handshake with HTTP 403.
        Refuses,
    }

    /// A WebSocket server for one test, in the style of `sse_server`. It
    /// answers `initialize` and `tools/list` (after noise a client must get
    /// over), calls a tool with a progress notice first, and ends the
    /// connection on `end` (with a close frame), `echo` (with a reason that
    /// repeats the token) or `drop` (without a close frame). `big` and
    /// `parts` answer with more than a message may hold, `pings` answers only
    /// after its two pings are answered, and `hold` never answers. Every text
    /// frame it receives is logged.
    async fn ws_server(how: Socket) -> (u16, Arc<Mutex<Vec<String>>>) {
        use tokio_tungstenite::tungstenite::Message;
        use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
        use tokio_tungstenite::tungstenite::protocol::CloseFrame;
        use tokio_tungstenite::tungstenite::protocol::frame::Frame;
        use tokio_tungstenite::tungstenite::protocol::frame::coding::{CloseCode, Data, OpCode};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    return;
                };
                let log = log.clone();
                tokio::spawn(async move {
                    let mut sock = sock;
                    if how == Socket::NoProtocol {
                        // The handshake by hand: a valid answer, without the
                        // sub-protocol the client asked for.
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            let n = sock.read(&mut chunk).await.unwrap();
                            if n == 0 {
                                return;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                        }
                        let head = String::from_utf8_lossy(&buf).into_owned();
                        let key = head
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .starts_with("sec-websocket-key:")
                                    .then(|| l.split_once(':').unwrap().1.trim().to_owned())
                            })
                            .unwrap();
                        let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(
                            key.as_bytes(),
                        );
                        let resp = format!(
                            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.read(&mut chunk).await;
                        return;
                    }
                    let log2 = log.clone();
                    let check = move |req: &Request, mut resp: Response| {
                        let h = req.headers();
                        let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
                        log2.lock().unwrap().push(format!(
                            "open protocol={} auth={} path={}",
                            get("sec-websocket-protocol"),
                            get("authorization") == "Bearer t",
                            req.uri().path()
                        ));
                        if how == Socket::Refuses {
                            let mut no = ErrorResponse::new(Some("no".to_string()));
                            *no.status_mut() = hyper::StatusCode::FORBIDDEN;
                            return Err(no);
                        }
                        if how == Socket::Works {
                            resp.headers_mut()
                                .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                        }
                        Ok(resp)
                    };
                    let Ok(mut ws) = tokio_tungstenite::accept_hdr_async(sock, check).await else {
                        return;
                    };
                    // For `pings`: its id, and which answers have come.
                    let mut pinging: Option<(Value, bool, bool)> = None;
                    while let Some(Ok(frame)) = ws.next().await {
                        if let Message::Pong(data) = &frame {
                            if let Some(p) = &mut pinging {
                                p.1 |= data.as_ref() == b"are you there";
                            }
                        }
                        let answered = |p: &(Value, bool, bool)| p.1 && p.2;
                        if pinging.as_ref().is_some_and(answered) {
                            let (id, _, _) = pinging.take().unwrap();
                            let m = json!({"jsonrpc": "2.0", "id": id, "result": {}});
                            let _ = ws.send(Message::text(m.to_string())).await;
                        }
                        let Message::Text(text) = frame else { continue };
                        let msg: Value = serde_json::from_str(text.as_str()).unwrap();
                        if msg["id"] == "p1" && msg["result"].is_object() {
                            if let Some(p) = &mut pinging {
                                p.2 = true;
                            }
                            if pinging.as_ref().is_some_and(answered) {
                                let (id, _, _) = pinging.take().unwrap();
                                let m = json!({"jsonrpc": "2.0", "id": id, "result": {}});
                                let _ = ws.send(Message::text(m.to_string())).await;
                            }
                            continue;
                        }
                        let method = msg["method"].as_str().unwrap_or("").to_owned();
                        log.lock().unwrap().push(format!(
                            "{method} reply={}",
                            msg.get("result").is_some() || msg.get("error").is_some()
                        ));
                        if msg.get("error").is_some() {
                            log.lock()
                                .unwrap()
                                .push(format!("error {}", msg["error"]["code"]));
                        }
                        let id = msg["id"].clone();
                        let mut out = Vec::new();
                        match method.as_str() {
                            "initialize" => {
                                out.push(json!({"jsonrpc": "2.0", "id": id, "result": {
                                    "protocolVersion": "2025-06-18",
                                    "capabilities": {"tools": {}, "resources": {}},
                                    "serverInfo": {"name": "sock", "version": "3"}
                                }}))
                            }
                            "tools/list" => {
                                // A request of the server, a notice and some noise
                                // come first.
                                out.push(json!({"jsonrpc": "2.0", "id": "s1", "method": "sampling/createMessage", "params": {}}));
                                out.push(json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}));
                                out.push(json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": "t"}]}}));
                            }
                            "tools/call" => {
                                let token = msg["params"]["_meta"]["progressToken"].clone();
                                out.push(json!({"jsonrpc": "2.0", "method": "notifications/progress",
                                    "params": {"progressToken": token, "progress": 3, "total": 4, "message": "going"}}));
                                out.push(json!({"jsonrpc": "2.0", "id": id, "result": {
                                    "content": [{"type": "text", "text": "done"}]
                                }}));
                            }
                            "end" => {
                                let _ = ws.close(None).await;
                                return;
                            }
                            "echo" => {
                                let _ = ws
                                    .close(Some(CloseFrame {
                                        code: CloseCode::Policy,
                                        reason: "bad credentials: Bearer t".into(),
                                    }))
                                    .await;
                                return;
                            }
                            "big" => {
                                let text = "x".repeat(MAX_MESSAGE_BYTES + 1);
                                let _ = ws.send(Message::text(text)).await;
                                continue;
                            }
                            "parts" => {
                                // Two frames, each within the limit, that
                                // together are over it.
                                let half = vec![b'x'; MAX_MESSAGE_BYTES / 2 + 1];
                                let first =
                                    Frame::message(half.clone(), OpCode::Data(Data::Text), false);
                                let rest = Frame::message(half, OpCode::Data(Data::Continue), true);
                                let _ = ws.send(Message::Frame(first)).await;
                                let _ = ws.send(Message::Frame(rest)).await;
                                continue;
                            }
                            "pings" => {
                                pinging = Some((id.clone(), false, false));
                                let _ = ws
                                    .send(Message::Ping(b"are you there".as_slice().into()))
                                    .await;
                                out.push(json!({"jsonrpc": "2.0", "id": "p1", "method": "ping"}));
                            }
                            "drop" => return,
                            _ => {}
                        }
                        for m in out {
                            let _ = ws.send(Message::text(m.to_string())).await;
                            if m["method"] == "sampling/createMessage" {
                                let _ = ws.send(Message::binary(vec![1, 2, 3])).await;
                                for noise in [
                                    "not json".to_string(),
                                    String::new(),
                                    "[".repeat(100_000),
                                    "7".to_string(),
                                    "{}".to_string(),
                                    r#"[1,null,"x",[[]]]"#.to_string(),
                                    r#"{"jsonrpc":"2.0","id":999999,"result":{}}"#.to_string(),
                                    r#"{"jsonrpc":"2.0","id":"nobody","result":{}}"#.to_string(),
                                    r#"{"jsonrpc":"2.0","id":-1,"error":{}}"#.to_string(),
                                    r#"{"jsonrpc":"2.0","id":null,"result":{}}"#.to_string(),
                                ] {
                                    let _ = ws.send(Message::text(noise)).await;
                                }
                            }
                        }
                    }
                });
            }
        });
        (port, seen)
    }

    fn ws_transport(port: u16) -> Transport {
        Transport::WebSocket {
            url: format!("ws://127.0.0.1:{port}/mcp"),
            headers: [("Authorization".to_string(), "Bearer t".to_string())].into(),
        }
    }

    #[tokio::test]
    async fn websocket_connects_lists_tools_calls_one_and_reports_progress() {
        let (port, seen) = ws_server(Socket::Works).await;
        let (notes, mut notes_rx) = mpsc::unbounded_channel();
        let (client, hello) = Client::connect(&ws_transport(port), "1.0", notes.clone())
            .await
            .unwrap();
        assert_eq!(hello.name, "sock");
        assert!(hello.has_tools && hello.has_resources && !hello.has_prompts);
        let page = client
            .request("tools/list", json!({}), &notes)
            .await
            .unwrap();
        assert_eq!(page["tools"][0]["name"], "t");
        assert_eq!(notes_rx.recv().await, Some(Note::ListChanged));
        let out = client
            .request(
                "tools/call",
                json!({"name": "t", "arguments": {}, "_meta": {"progressToken": "p1"}}),
                &notes,
            )
            .await
            .unwrap();
        assert_eq!(out["content"][0]["text"], "done");
        match notes_rx.recv().await {
            Some(Note::Progress { token, progress }) => {
                assert_eq!(token, "p1");
                assert_eq!((progress.done, progress.total), (3, Some(4)));
                assert_eq!(progress.message.as_deref(), Some("going"));
            }
            other => panic!("{other:?}"),
        }
        let seen = seen.lock().unwrap().clone();
        // The sub-protocol, the header and the path went out; the server's own
        // request was refused, not answered.
        assert_eq!(seen[0], "open protocol=mcp auth=true path=/mcp", "{seen:?}");
        assert!(
            seen.contains(&"notifications/initialized reply=false".to_string()),
            "{seen:?}"
        );
        assert!(seen.contains(&"error -32601".to_string()), "{seen:?}");
    }

    #[tokio::test]
    async fn websocket_closed_by_the_server_ends_the_wait_and_is_noticed() {
        for method in ["end", "drop"] {
            let (port, _) = ws_server(Socket::Works).await;
            let (notes, mut notes_rx) = mpsc::unbounded_channel();
            let (client, _) = Client::connect(&ws_transport(port), "1.0", notes.clone())
                .await
                .unwrap();
            let err = client.request(method, json!({}), &notes).await.unwrap_err();
            assert!(!err.is_empty(), "{method}: {err}");
            if method == "end" {
                assert!(err.contains("closed the connection"), "{err}");
            }
            assert!(matches!(notes_rx.recv().await, Some(Note::Closed(_))));
            // A request after the end fails at once instead of waiting.
            let late = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                client.request("tools/list", json!({}), &notes),
            )
            .await
            .unwrap();
            assert!(late.is_err());
        }
    }

    /// A connection to a stand-in that works, and where its notes arrive.
    async fn ws_connected() -> (
        Arc<Client>,
        mpsc::UnboundedSender<Note>,
        mpsc::UnboundedReceiver<Note>,
    ) {
        let (port, _) = ws_server(Socket::Works).await;
        let (notes, notes_rx) = mpsc::unbounded_channel();
        let (client, _) = Client::connect(&ws_transport(port), "1.0", notes.clone())
            .await
            .unwrap();
        (Arc::new(client), notes, notes_rx)
    }

    /// The error of one request that must fail, and soon.
    async fn fails_soon(
        client: &Client,
        method: &str,
        notes: &mpsc::UnboundedSender<Note>,
    ) -> String {
        tokio::time::timeout(
            std::time::Duration::from_secs(20),
            client.request(method, json!({}), notes),
        )
        .await
        .unwrap()
        .unwrap_err()
    }

    #[tokio::test]
    async fn websocket_message_over_the_limit_ends_the_connection() {
        for method in ["big", "parts"] {
            let (client, notes, mut notes_rx) = ws_connected().await;
            let err = fails_soon(&client, method, &notes).await;
            assert!(err.contains("larger than 16 MB"), "{method}: {err}");
            assert_eq!(notes_rx.recv().await, Some(Note::Closed(err)));
        }
    }

    #[tokio::test]
    async fn websocket_pings_are_answered() {
        let (client, notes, _rx) = ws_connected().await;
        // The stand-in answers only after it has the pong and the reply.
        let got = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            client.request("pings", json!({}), &notes),
        )
        .await
        .unwrap();
        assert_eq!(got, Ok(json!({})));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn websocket_close_ends_every_waiting_call_at_once() {
        for how in ["end", "drop"] {
            let (client, notes, _rx) = ws_connected().await;
            let call = |method: &'static str| {
                let (client, notes) = (client.clone(), notes.clone());
                tokio::spawn(async move { client.request(method, json!({}), &notes).await })
            };
            let mut waiting: Vec<_> = (0..8).map(|_| call("hold")).collect();
            waiting.push(call(how));
            // More are made while the connection goes away.
            for _ in 0..200 {
                waiting.push(call("hold"));
                tokio::task::yield_now().await;
            }
            for w in waiting {
                let got = tokio::time::timeout(std::time::Duration::from_secs(20), w)
                    .await
                    .unwrap()
                    .unwrap();
                let err = got.unwrap_err();
                assert!(err.contains("connection"), "{how}: {err}");
            }
        }
    }

    #[tokio::test]
    async fn websocket_close_reason_does_not_bring_the_token_into_the_error() {
        let (client, notes, mut notes_rx) = ws_connected().await;
        let err = fails_soon(&client, "echo", &notes).await;
        assert_eq!(err, "the server closed the connection (code 1008)");
        assert_eq!(notes_rx.recv().await, Some(Note::Closed(err)));
    }

    #[tokio::test]
    async fn websocket_bad_header_is_named_without_its_value() {
        let (notes, _rx) = mpsc::unbounded_channel();
        let transport = Transport::WebSocket {
            url: "ws://127.0.0.1:9/mcp".into(),
            headers: [("Authorization".to_string(), "Bearer se\ncret".to_string())].into(),
        };
        let Err(err) = Client::connect(&transport, "1.0", notes).await else {
            panic!("connected");
        };
        assert!(err.contains("Authorization"), "{err}");
        assert!(!err.contains("cret") && !err.contains("Bearer"), "{err}");
    }

    #[tokio::test]
    async fn websocket_redirect_is_not_followed() {
        let other = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let there = other.local_addr().unwrap().port();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut chunk = [0u8; 4096];
            let _ = sock.read(&mut chunk).await;
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: ws://127.0.0.1:{there}/mcp\r\nContent-Length: 0\r\n\r\n"
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.read(&mut chunk).await;
        });
        let (notes, _rx) = mpsc::unbounded_channel();
        let Err(err) = Client::connect(&ws_transport(port), "1.0", notes).await else {
            panic!("connected");
        };
        assert!(err.contains("HTTP 302"), "{err}");
        assert!(!err.contains("Bearer"), "{err}");
        let next =
            tokio::time::timeout(std::time::Duration::from_millis(500), other.accept()).await;
        assert!(next.is_err(), "the redirect was followed");
    }

    #[tokio::test]
    async fn websocket_without_the_subprotocol_or_with_a_refusal_is_a_clear_failure() {
        let (port, _) = ws_server(Socket::NoProtocol).await;
        let (notes, _rx) = mpsc::unbounded_channel();
        let Err(err) = Client::connect(&ws_transport(port), "1.0", notes.clone()).await else {
            panic!("connected");
        };
        assert!(err.contains("sub-protocol mcp"), "{err}");
        let (port, _) = ws_server(Socket::Refuses).await;
        let Err(err) = Client::connect(&ws_transport(port), "1.0", notes).await else {
            panic!("connected");
        };
        assert!(
            err.contains("HTTP 403") && err.contains("credentials"),
            "{err}"
        );
        assert!(!err.contains("Bearer"), "{err}");
    }

    #[tokio::test]
    async fn websocket_to_another_computer_without_wss_is_refused_before_any_connection() {
        let (notes, _rx) = mpsc::unbounded_channel();
        for url in [
            "ws://example.com/mcp",
            "http://127.0.0.1:9/mcp",
            "https://example.com/mcp",
            "wss://",
        ] {
            let transport = Transport::WebSocket {
                url: url.into(),
                headers: Default::default(),
            };
            assert!(
                Client::connect(&transport, "1.0", notes.clone())
                    .await
                    .is_err(),
                "{url}"
            );
        }
        // A header the opening request sets itself is refused too.
        let transport = Transport::WebSocket {
            url: "ws://127.0.0.1:9/mcp".into(),
            headers: [("Sec-WebSocket-Protocol".to_string(), "x".to_string())].into(),
        };
        let Err(err) = Client::connect(&transport, "1.0", notes).await else {
            panic!("connected");
        };
        assert!(err.contains("set by Galamay"), "{err}");
    }

    #[tokio::test]
    async fn wss_to_a_server_without_tls_fails_instead_of_sending_in_the_clear() {
        let (port, seen) = ws_server(Socket::Works).await;
        let (notes, _rx) = mpsc::unbounded_channel();
        let transport = Transport::WebSocket {
            url: format!("wss://127.0.0.1:{port}/mcp"),
            headers: [("Authorization".to_string(), "Bearer t".to_string())].into(),
        };
        let got = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            Client::connect(&transport, "1.0", notes),
        )
        .await
        .unwrap();
        assert!(got.is_err());
        assert!(
            seen.lock().unwrap().is_empty(),
            "{:?}",
            seen.lock().unwrap()
        );
    }

    #[test]
    fn only_wss_or_this_computer() {
        assert!(check_ws_url("wss://example.com/mcp").is_ok());
        assert!(check_ws_url("ws://127.0.0.1:3000/mcp").is_ok());
        assert!(check_ws_url("ws://localhost/mcp").is_ok());
        assert!(check_ws_url("ws://[::1]:8080/").is_ok());
        assert!(check_ws_url("ws://example.com/mcp").is_err());
        assert!(check_ws_url("https://example.com/mcp").is_err());
        assert!(check_ws_url("ftp://example.com").is_err());
        assert!(check_ws_url("not a url").is_err());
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
        let waiting: Waiting = Waiting::default();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel();
        let (note_tx, mut note_rx) = mpsc::unbounded_channel();
        let (tx, mut rx) = oneshot::channel();
        lock(&waiting).open.insert(7, tx);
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

    /// Run as a server program by the test below: answers `initialize`,
    /// reads the note that follows, and ends.
    #[test]
    fn mcp_server_that_ends_after_initialize() {
        if std::env::var("GALAMAY_ENDING_STUB").as_deref() != Ok("1") {
            return;
        }
        use std::io::{BufRead as _, Write as _};
        let mut lines = std::io::stdin().lock().lines();
        let first: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        let answer = json!({"jsonrpc": "2.0", "id": first["id"], "result": {
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "ending", "version": "1"}
        }});
        let mut out = std::io::stdout().lock();
        // The first line ends what the test harness has printed so far.
        writeln!(out, "\n{answer}").unwrap();
        out.flush().unwrap();
        let _ = lines.next();
        std::process::exit(0);
    }

    #[tokio::test]
    async fn a_server_program_that_ended_fails_the_next_request_at_once() {
        let program = std::env::current_exe().unwrap();
        let transport = Transport::Stdio {
            program: program.to_string_lossy().into_owned(),
            args: [
                "mcp::client::tests::mcp_server_that_ends_after_initialize",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ]
            .map(str::to_owned)
            .to_vec(),
            cwd: None,
            env: std::collections::BTreeMap::from([(
                "GALAMAY_ENDING_STUB".to_owned(),
                "1".to_owned(),
            )]),
        };
        let (notes, mut notes_rx) = mpsc::unbounded_channel();
        let (client, _) = Client::connect(&transport, "1.0", notes.clone())
            .await
            .unwrap();
        // The end of the program is noticed before anything more is asked.
        while !matches!(notes_rx.recv().await.unwrap(), Note::Closed(_)) {}
        let why = fails_soon(&client, "tools/list", &notes).await;
        assert!(why.contains("closed") || why.contains("ended"), "{why}");
    }

    /// A streamable HTTP server that was restarted: the first session it
    /// gave is unknown to it now (404), a new `initialize` gets a new one.
    async fn restarted_server() -> u16 {
        use tokio::io::AsyncReadExt as _;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let sessions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let sessions = sessions.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let (head, msg) = loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                            continue;
                        };
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        if let Ok(msg) = serde_json::from_slice::<Value>(&buf[i + 4..]) {
                            break (head, msg);
                        }
                    };
                    let id = msg["id"].clone();
                    let mut extra = String::new();
                    let (status, result) = match msg["method"].as_str() {
                        Some("initialize") => {
                            let n = sessions.fetch_add(1, Ordering::SeqCst) + 1;
                            extra = format!("Mcp-Session-Id: s-{n}\r\n");
                            (
                                "200 OK",
                                Some(json!({
                                    "protocolVersion": "2025-03-26",
                                    "capabilities": {"tools": {}},
                                    "serverInfo": {"name": "web", "version": "2"}
                                })),
                            )
                        }
                        _ if head.contains("mcp-session-id: s-1") => ("404 Not Found", None),
                        Some("tools/list") => ("200 OK", Some(json!({"tools": []}))),
                        _ => ("202 Accepted", None),
                    };
                    let body = result.map_or_else(String::new, |r| {
                        json!({"jsonrpc": "2.0", "id": id, "result": r}).to_string()
                    });
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    #[tokio::test]
    async fn a_session_the_server_forgot_is_started_again() {
        let port = restarted_server().await;
        let (notes, mut notes_rx) = mpsc::unbounded_channel();
        let transport = Transport::Http {
            url: format!("http://127.0.0.1:{port}/mcp"),
            headers: Default::default(),
        };
        let (client, _) = Client::connect(&transport, "1.0", notes.clone())
            .await
            .unwrap();
        // The first call finds the session gone, and another one is started.
        let first = client.request("tools/list", json!({}), &notes).await;
        assert!(first.is_ok(), "{first:?}");
        let second = client.request("tools/list", json!({}), &notes).await;
        assert!(second.is_ok(), "{second:?}");
        // Once, the tools it has now are asked for; the end is not reported.
        assert_eq!(notes_rx.try_recv(), Ok(Note::ListChanged));
        assert!(notes_rx.try_recv().is_err());
    }

    #[test]
    fn a_damaged_message_of_a_server_answers_nobody_else() {
        let waiting: Waiting = Default::default();
        let (outbox, mut sent) = mpsc::unbounded_channel();
        let (notes, mut seen) = mpsc::unbounded_channel();
        let ask = |id: u64| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            lock(&waiting).open.insert(id, tx);
            rx
        };
        let (mut first, mut second) = (ask(1), ask(2));
        let take = |v: Value| take_in(v, &waiting, &outbox, &notes);
        // Not an object, an id of another kind, an id nobody waits for.
        for odd in [
            json!("text"),
            json!(7),
            json!([["nested"]]),
            json!({"jsonrpc": "2.0"}),
            json!({"id": "1", "result": {}}),
            json!({"id": -1, "result": {}}),
            json!({"id": 9, "result": {}}),
        ] {
            take(odd);
        }
        assert!(first.try_recv().is_err() && second.try_recv().is_err());
        take(json!([{"id": 1}, {"id": 2, "error": {"code": 3}}]));
        let e = first.try_recv().unwrap().unwrap_err();
        assert!(e.contains("without a result"), "{e}");
        let e = second.try_recv().unwrap().unwrap_err();
        assert!(e.ends_with("no reason given"), "{e}");
        let mut third = ask(3);
        take(json!({"id": 3, "error": {"message": format!("a\nb{}", "x".repeat(600))}}));
        let e = third.try_recv().unwrap().unwrap_err();
        assert!(
            e.contains("a b") && e.ends_with('\u{2026}') && e.chars().count() < 560,
            "{e}"
        );

        // A request of the server is refused, a ping answered.
        take(json!({"id": "p", "method": "ping"}));
        take(json!({"id": 5, "method": "sampling/createMessage"}));
        assert_eq!(sent.try_recv().unwrap()["result"], json!({}));
        assert_eq!(sent.try_recv().unwrap()["error"]["code"], -32601);

        // Progress is read only when it is well formed.
        for bad in [
            json!(null),
            json!({}),
            json!({"progressToken": "t"}),
            json!({"progressToken": true, "progress": 1}),
            json!({"progressToken": "t".repeat(65), "progress": 1}),
            json!({"progressToken": "t", "progress": -1}),
            json!({"progressToken": "t", "progress": "1"}),
        ] {
            take(json!({"method": "notifications/progress", "params": bad}));
        }
        take(json!({"method": "notifications/progress"}));
        take(json!({"method": "notifications/other"}));
        assert!(seen.try_recv().is_err());
        take(json!({"method": "notifications/progress",
                    "params": {"progressToken": 4, "progress": 2.5, "total": "no", "message": " "}}));
        match seen.try_recv().unwrap() {
            Note::Progress { token, progress } => {
                assert_eq!(token, "4");
                assert_eq!(
                    (progress.done, progress.total, progress.message),
                    (2, None, None)
                );
            }
            other => panic!("{other:?}"),
        }
        for list in ["resources", "prompts"] {
            take(json!({"method": format!("notifications/{list}/list_changed")}));
            assert!(matches!(seen.try_recv().unwrap(), Note::ListChanged));
        }
    }
}

#[cfg(test)]
mod rest_tests;

//! Connected servers (section 6, "Connected servers"): MCP servers whose
//! tools the AI may call as `mcp.<server>.<tool>`.
//!
//! The user adds servers in the desktop app only. Each enabled server is
//! started (a program, under a job object that ends it with Galamay) or
//! reached (streamable HTTP), its tools are listed, and the node plans every
//! call to them: one approval per call unless the user allowed that tool.

pub(crate) mod client;
pub mod config;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use galamay_node::ExternalTool;
use galamay_protocol::text::{ParamKind, ParamSpec, ServerCatalogue, ToolSpec};
use galamay_protocol::tools::SERVER_TOOL_PREFIX;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use crate::attach::NewFile;
use client::{Client, Note, ServerHello, cut};
use config::{McpConfig, ServerConfig, ServerRule};

/// How long connecting and listing the tools may take.
const CONNECT_SECS: u64 = 30;
/// The same for a program: launchers such as `uvx` and `npx` download the
/// server the first time they start it.
const START_SECS: u64 = 180;
/// Most tools taken from one server.
const MAX_TOOLS: usize = 500;
/// Most pages of `tools/list`.
const MAX_PAGES: usize = 20;
/// Longest text of one result, in characters.
pub(crate) const RESULT_CHARS: usize = 8_000;

/// One tool a server offers, as Galamay keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerTool {
    /// The tool's name, as the server gives it.
    pub name: String,
    /// The name the AI calls: `mcp.<server>.<tool>`.
    pub call_name: String,
    /// What the server says it does.
    pub description: String,
    /// Its compact signature.
    pub signature: String,
    /// Whether the user left it on.
    pub enabled: bool,
    /// Whether it runs without asking.
    pub allow: bool,
    /// The server says it only reads.
    pub read_only: bool,
    /// The server says it may destroy something.
    pub destructive: bool,
    #[serde(skip)]
    params: Vec<ParamSpec>,
}

/// How a server is doing, for the desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerStatus {
    /// Its name.
    pub name: String,
    /// Whether the user switched it on.
    pub enabled: bool,
    /// `off`, `connecting`, `ready`, `failed` or `blocked` (the user set the
    /// server to Block, so it is not started).
    pub state: &'static str,
    /// What the user set for the whole server.
    pub rule: ServerRule,
    /// Why it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The name it gives itself.
    pub server_name: String,
    /// The version it gives.
    pub server_version: String,
    /// Its tools.
    pub tools: Vec<ServerTool>,
    /// Tools left out, and why (a name Galamay cannot use, or too many).
    pub skipped: Vec<String>,
}

#[derive(Default)]
struct Live {
    state: &'static str,
    error: Option<String>,
    hello: ServerHello,
    client: Option<Arc<Client>>,
    notes: Option<mpsc::UnboundedSender<Note>>,
    tools: Vec<ServerTool>,
    skipped: Vec<String>,
    /// Goes up with every connection, so a late answer of an older one is
    /// dropped.
    generation: u64,
}

struct Inner {
    dir: std::path::PathBuf,
    app_version: String,
    handle: tokio::runtime::Handle,
    config: Mutex<McpConfig>,
    live: Mutex<HashMap<String, Live>>,
    changed: mpsc::UnboundedSender<()>,
    /// The latest progress each running call's server reported, by token.
    progress: Mutex<HashMap<String, galamay_protocol::wire::CardProgress>>,
}

/// What a running call reports back while it waits.
pub(crate) struct CallWatch<'a> {
    /// The task was stopped.
    pub task_stop: &'a AtomicBool,
    /// The user stopped this call only.
    pub call_stop: &'a AtomicBool,
    /// Called with the time limit in seconds when the call is sent, then
    /// with progress at most once a second.
    pub report: &'a dyn Fn(Option<u64>, Option<galamay_protocol::wire::CardProgress>),
}

/// Progress tokens of calls, unique for the engine's run.
static NEXT_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The connected servers.
#[derive(Clone)]
pub(crate) struct Mcp {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a call returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallOutput {
    /// Whether it succeeded.
    pub ok: bool,
    /// Its text.
    pub text: String,
    /// Images, audio and other files it returned.
    pub files: Vec<NewFile>,
}

impl CallOutput {
    fn failed(text: String) -> Self {
        Self {
            ok: false,
            text,
            files: Vec::new(),
        }
    }
}

/// The parameter type of a JSON schema property.
fn param_kind(schema: &Value) -> ParamKind {
    let t = match schema.get("type") {
        Some(Value::String(s)) => Some(s.as_str()),
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).find(|s| *s != "null"),
        _ => None,
    };
    match t {
        Some("string") => ParamKind::String,
        Some("number" | "integer") => ParamKind::Number,
        Some("boolean") => ParamKind::Boolean,
        Some("object") => ParamKind::Object,
        Some("array") => {
            if schema
                .get("items")
                .and_then(|i| i.get("type"))
                .and_then(Value::as_str)
                == Some("string")
            {
                ParamKind::Strings
            } else {
                ParamKind::Array
            }
        }
        _ => ParamKind::Any,
    }
}

/// Whether a server's tool name can be called: 1 to 128 of `A-Z a-z 0-9 _
/// - . /`.
fn usable_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/'))
}

/// The tools of one `tools/list` page, added to `tools`; names that cannot
/// be used go to `skipped`.
fn take_tools(
    server: &ServerConfig,
    page: &Value,
    tools: &mut Vec<ServerTool>,
    skipped: &mut Vec<String>,
) {
    let Some(list) = page.get("tools").and_then(Value::as_array) else {
        return;
    };
    for t in list {
        let Some(name) = t.get("name").and_then(Value::as_str) else {
            continue;
        };
        let call_name = format!("{SERVER_TOOL_PREFIX}{}.{name}", server.name);
        if !usable_name(name) {
            skipped.push(format!(
                "{}: the name has characters Galamay cannot use",
                cut(name, 60)
            ));
            continue;
        }
        if call_name.chars().count() > galamay_protocol::parse::MAX_TOOL_CHARS {
            skipped.push(format!(
                "{name}: {call_name} is longer than {} characters",
                galamay_protocol::parse::MAX_TOOL_CHARS
            ));
            continue;
        }
        if tools.iter().any(|x| x.name == name) {
            continue;
        }
        if tools.len() >= MAX_TOOLS {
            skipped.push(format!(
                "{name}: the server has more than {MAX_TOOLS} tools"
            ));
            continue;
        }
        let schema = t.get("inputSchema");
        let required: Vec<&str> = schema
            .and_then(|s| s.get("required"))
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut params = Vec::new();
        if let Some(props) = schema
            .and_then(|s| s.get("properties"))
            .and_then(Value::as_object)
        {
            for (p, ps) in props.iter().take(40) {
                let p = cut(p, 64);
                let kind = param_kind(ps);
                params.push(if required.contains(&p.as_str()) {
                    ParamSpec::required(&p, kind)
                } else {
                    ParamSpec::optional(&p, kind)
                });
            }
        }
        // Required parameters first, as the built-in tools list them.
        params.sort_by_key(|p| p.optional);
        let description = t
            .get("description")
            .and_then(Value::as_str)
            .map(|d| cut(d.trim(), 2_000))
            .unwrap_or_default();
        let hints = t.get("annotations");
        let hint = |k: &str| hints.and_then(|h| h.get(k)).and_then(Value::as_bool);
        let read_only = hint("readOnlyHint").unwrap_or(false);
        let destructive = !read_only && hint("destructiveHint").unwrap_or(true);
        let setting = server.tool(name);
        let spec = ToolSpec {
            name: call_name.clone(),
            params: params.clone(),
            description: String::new(),
        };
        tools.push(ServerTool {
            name: name.to_owned(),
            call_name,
            description,
            signature: spec.signature(),
            enabled: setting.enabled,
            allow: setting.allow,
            read_only,
            destructive,
            params,
        });
    }
}

/// A tool result as text and files (section 6, "Connected servers").
fn result_output(server: &str, tool: &str, r: &Value) -> CallOutput {
    let mut text = String::new();
    let mut files = Vec::new();
    let stem = format!("{server}-{tool}").replace(['/', '.'], "-");
    let b64 = base64::engine::general_purpose::STANDARD;
    let add_file = |files: &mut Vec<NewFile>, text: &mut String, data: &str, mime: &str| match b64
        .decode(data.trim())
    {
        Ok(bytes) => files.push(NewFile {
            stem: stem.clone(),
            mime: mime.to_owned(),
            ext: None,
            bytes,
        }),
        Err(_) => text.push_str("[The server returned a file Galamay could not decode.]\n"),
    };
    if let Some(list) = r.get("content").and_then(Value::as_array) {
        for c in list.iter().take(100) {
            let mime = c.get("mimeType").and_then(Value::as_str).unwrap_or("");
            match c.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = c.get("text").and_then(Value::as_str) {
                        text.push_str(t);
                        text.push('\n');
                    }
                }
                Some("image" | "audio") => {
                    if let Some(d) = c.get("data").and_then(Value::as_str) {
                        add_file(&mut files, &mut text, d, mime);
                    }
                }
                Some("resource_link") => {
                    let uri = c.get("uri").and_then(Value::as_str).unwrap_or("");
                    let name = c.get("name").and_then(Value::as_str).unwrap_or("");
                    text.push_str(&format!("Link: {} {}\n", cut(name, 200), cut(uri, 500)));
                }
                Some("resource") => {
                    let res = c.get("resource");
                    let uri = res
                        .and_then(|x| x.get("uri"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let mime = res
                        .and_then(|x| x.get("mimeType"))
                        .and_then(Value::as_str)
                        .unwrap_or("application/octet-stream");
                    if let Some(t) = res.and_then(|x| x.get("text")).and_then(Value::as_str) {
                        text.push_str(&format!("Resource {}:\n{t}\n", cut(uri, 500)));
                    } else if let Some(d) = res.and_then(|x| x.get("blob")).and_then(Value::as_str)
                    {
                        add_file(&mut files, &mut text, d, mime);
                    }
                }
                _ => {}
            }
        }
    }
    if text.trim().is_empty() && files.is_empty() {
        if let Some(s) = r.get("structuredContent") {
            text = serde_json::to_string_pretty(s).unwrap_or_default();
        }
    }
    let ok = r.get("isError").and_then(Value::as_bool) != Some(true);
    let mut text = text.trim_end().to_string();
    if text.chars().count() > RESULT_CHARS {
        let total = text.chars().count();
        text = text.chars().take(RESULT_CHARS).collect();
        text.push_str(&format!(
            "\n[Cut: the server returned {total} characters; only the first {RESULT_CHARS} are shown.]"
        ));
    }
    if text.is_empty() && files.is_empty() {
        text = if ok {
            "The server returned nothing.".into()
        } else {
            "The server said the call failed and gave no reason.".into()
        };
    }
    CallOutput { ok, text, files }
}

impl Mcp {
    /// Loads the configuration and connects every enabled server. A change
    /// in the tools the AI can call is signalled on `changed`.
    pub(crate) fn open(
        dir: &std::path::Path,
        app_version: &str,
        changed: mpsc::UnboundedSender<()>,
    ) -> (Mcp, Option<String>) {
        let (config, warning) = McpConfig::load(dir);
        let handle = tokio::runtime::Handle::current();
        let mcp = Mcp {
            inner: Arc::new(Inner {
                dir: dir.to_path_buf(),
                app_version: app_version.to_owned(),
                handle,
                config: Mutex::new(config.clone()),
                live: Mutex::new(HashMap::new()),
                changed,
                progress: Mutex::new(HashMap::new()),
            }),
        };
        for s in &config.servers {
            mcp.connect(s);
        }
        (mcp, warning)
    }

    /// The configuration.
    pub(crate) fn config(&self) -> McpConfig {
        lock(&self.inner.config).clone()
    }

    /// Replaces the configuration and saves it. Servers whose connection
    /// settings changed are connected again; removed ones are ended.
    pub(crate) fn set_config(&self, new: McpConfig) -> Result<(), String> {
        new.check()?;
        new.save(&self.inner.dir)?;
        let old = std::mem::replace(&mut *lock(&self.inner.config), new.clone());
        for s in &new.servers {
            let before = old.servers.iter().find(|o| o.name == s.name);
            let same = before.is_some_and(|o| {
                o.transport == s.transport
                    && o.enabled == s.enabled
                    && (o.rule == ServerRule::Block) == (s.rule == ServerRule::Block)
            });
            if same {
                // Only tool settings or the call time changed.
                let mut live = lock(&self.inner.live);
                if let Some(l) = live.get_mut(&s.name) {
                    for t in &mut l.tools {
                        let set = s.tool(&t.name);
                        t.enabled = set.enabled;
                        t.allow = set.allow;
                    }
                }
            } else {
                self.connect(s);
            }
        }
        {
            let mut live = lock(&self.inner.live);
            live.retain(|name, _| new.servers.iter().any(|s| &s.name == name));
        }
        self.signal();
        Ok(())
    }

    /// Connects `name` again, as "Try again" in the desktop app does.
    pub(crate) fn reconnect(&self, name: &str) -> Result<(), String> {
        let s = self
            .config()
            .servers
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("No server is named {name}."))?;
        self.connect(&s);
        Ok(())
    }

    fn signal(&self) {
        let _ = self.inner.changed.send(());
    }

    /// Ends any connection of `s` and, when it is enabled, starts a new one.
    fn connect(&self, s: &ServerConfig) {
        let generation = {
            let mut live = lock(&self.inner.live);
            let l = live.entry(s.name.clone()).or_default();
            l.generation += 1;
            l.client = None;
            l.notes = None;
            l.tools.clear();
            l.skipped.clear();
            l.error = None;
            l.hello = ServerHello::default();
            l.state = if s.rule == ServerRule::Block {
                "blocked"
            } else if s.enabled {
                "connecting"
            } else {
                "off"
            };
            l.generation
        };
        self.signal();
        if !s.enabled || s.rule == ServerRule::Block {
            return;
        }
        let me = self.clone();
        let s = s.clone();
        self.inner.handle.spawn(async move {
            let (notes_tx, notes_rx) = mpsc::unbounded_channel();
            let work = async {
                let (client, hello) =
                    Client::connect(&s.transport, &me.inner.app_version, notes_tx.clone()).await?;
                let client = Arc::new(client);
                let (tools, skipped) = list_tools(&client, &s, &notes_tx).await?;
                Ok::<_, String>((client, hello, tools, skipped))
            };
            let secs = match s.transport {
                config::Transport::Stdio { .. } => START_SECS,
                config::Transport::Http { .. } => CONNECT_SECS,
            };
            let got = match tokio::time::timeout(Duration::from_secs(secs), work).await {
                Ok(r) => r,
                Err(_) => Err(format!("the server did not answer within {secs} seconds")),
            };
            {
                let mut live = lock(&me.inner.live);
                let Some(l) = live.get_mut(&s.name).filter(|l| l.generation == generation) else {
                    return;
                };
                match got {
                    Ok((client, hello, tools, skipped)) => {
                        l.state = "ready";
                        l.client = Some(client);
                        l.notes = Some(notes_tx);
                        l.hello = hello;
                        l.tools = tools;
                        l.skipped = skipped;
                    }
                    Err(e) => {
                        l.state = "failed";
                        l.error = Some(e);
                        me.signal();
                        return;
                    }
                }
            }
            me.signal();
            me.watch(s.name.clone(), generation, notes_rx).await;
        });
    }

    /// Follows what a server says on its own: a changed tool list is read
    /// again; a closed connection marks the server failed.
    async fn watch(&self, name: String, generation: u64, mut rx: mpsc::UnboundedReceiver<Note>) {
        while let Some(note) = rx.recv().await {
            let current = |me: &Mcp| {
                lock(&me.inner.live)
                    .get(&name)
                    .filter(|l| l.generation == generation)
                    .and_then(|l| l.client.clone().zip(l.notes.clone()))
            };
            match note {
                Note::ListChanged => {
                    let Some((client, notes)) = current(self) else {
                        return;
                    };
                    let Some(s) = self.config().servers.into_iter().find(|s| s.name == name) else {
                        return;
                    };
                    let got = tokio::time::timeout(
                        Duration::from_secs(CONNECT_SECS),
                        list_tools(&client, &s, &notes),
                    )
                    .await;
                    if let Ok(Ok((tools, skipped))) = got {
                        let mut live = lock(&self.inner.live);
                        if let Some(l) = live.get_mut(&name).filter(|l| l.generation == generation)
                        {
                            l.tools = tools;
                            l.skipped = skipped;
                        }
                    }
                    self.signal();
                }
                Note::Progress { token, progress } => {
                    let mut map = lock(&self.inner.progress);
                    // Only calls waiting now have their token in the map.
                    if let Some(slot) = map.get_mut(&token) {
                        *slot = progress;
                    }
                }
                Note::Closed(why) => {
                    {
                        let mut live = lock(&self.inner.live);
                        let Some(l) = live.get_mut(&name).filter(|l| l.generation == generation)
                        else {
                            return;
                        };
                        l.state = "failed";
                        l.error = Some(why);
                        l.client = None;
                        l.notes = None;
                        l.tools.clear();
                    }
                    self.signal();
                    return;
                }
            }
        }
    }

    /// Every server and its state.
    pub(crate) fn statuses(&self) -> Vec<ServerStatus> {
        let config = self.config();
        let live = lock(&self.inner.live);
        config
            .servers
            .iter()
            .map(|s| {
                let l = live.get(&s.name);
                ServerStatus {
                    name: s.name.clone(),
                    enabled: s.enabled,
                    rule: s.rule,
                    state: l.map_or(
                        if s.rule == ServerRule::Block {
                            "blocked"
                        } else if s.enabled {
                            "connecting"
                        } else {
                            "off"
                        },
                        |l| l.state,
                    ),
                    error: l.and_then(|l| l.error.clone()),
                    server_name: l.map(|l| l.hello.name.clone()).unwrap_or_default(),
                    server_version: l.map(|l| l.hello.version.clone()).unwrap_or_default(),
                    tools: l.map(|l| l.tools.clone()).unwrap_or_default(),
                    skipped: l.map(|l| l.skipped.clone()).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// The enabled tools of every ready server, for the node.
    pub(crate) fn external_tools(&self) -> Vec<ExternalTool> {
        let config = self.config();
        let live = lock(&self.inner.live);
        let mut out = Vec::new();
        for s in config
            .servers
            .iter()
            .filter(|s| s.enabled && s.rule != ServerRule::Block)
        {
            let Some(l) = live.get(&s.name).filter(|l| l.state == "ready") else {
                continue;
            };
            for t in l.tools.iter().filter(|t| t.enabled) {
                out.push(ExternalTool {
                    name: t.call_name.clone(),
                    server: s.name.clone(),
                    tool: t.name.clone(),
                    signature: t.signature.clone(),
                    description: t.description.clone(),
                    allow: t.allow,
                    server_allow: s.rule == ServerRule::Allow,
                    read_only: t.read_only,
                    destructive: t.destructive,
                });
            }
        }
        out
    }

    /// The servers the user set to Block, for the node.
    pub(crate) fn blocked_servers(&self) -> Vec<String> {
        self.config()
            .servers
            .iter()
            .filter(|s| s.rule == ServerRule::Block)
            .map(|s| s.name.clone())
            .collect()
    }

    /// The tools for the instruction block, by server.
    pub(crate) fn catalogue(&self) -> Vec<ServerCatalogue> {
        let config = self.config();
        let live = lock(&self.inner.live);
        config
            .servers
            .iter()
            .filter(|s| s.enabled && s.rule != ServerRule::Block)
            .filter_map(|s| {
                let l = live.get(&s.name).filter(|l| l.state == "ready")?;
                let tools: Vec<ToolSpec> = l
                    .tools
                    .iter()
                    .filter(|t| t.enabled)
                    .map(|t| ToolSpec {
                        name: t.call_name.clone(),
                        params: t.params.clone(),
                        description: t.description.clone(),
                    })
                    .collect();
                (!tools.is_empty()).then(|| ServerCatalogue {
                    name: s.name.clone(),
                    tools,
                })
            })
            .collect()
    }

    /// Calls a tool and waits for its result, at most the server's call
    /// time, and no longer than `stop` stays false. Runs on a blocking
    /// thread.
    pub(crate) fn call(
        &self,
        server: &str,
        tool: &str,
        arguments: Value,
        watch: &CallWatch<'_>,
    ) -> CallOutput {
        let config = self.config();
        let known = config.servers.iter().find(|s| s.name == server);
        if known.is_some_and(|s| s.rule == ServerRule::Block) {
            return CallOutput::failed(format!(
                "Nothing was sent: the user blocked the server {server} in Galamay's settings."
            ));
        }
        let secs = known.map_or(config::DEFAULT_CALL_SECS, |s| s.call_secs);
        let found = lock(&self.inner.live)
            .get(server)
            .and_then(|l| l.client.clone().zip(l.notes.clone()));
        let Some((client, notes)) = found else {
            return CallOutput::failed(format!(
                "Nothing was sent: the server {server} is not connected now."
            ));
        };
        let token = format!(
            "galamay-{}",
            NEXT_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        lock(&self.inner.progress).insert(
            token.clone(),
            galamay_protocol::wire::CardProgress {
                done: 0,
                total: None,
                message: None,
            },
        );
        let _forget = ForgetToken {
            map: &self.inner.progress,
            token: token.clone(),
        };
        let started = {
            let _enter = self.inner.handle.enter();
            client.start(
                "tools/call",
                json!({"name": tool, "arguments": arguments, "_meta": {"progressToken": token}}),
                &notes,
            )
        };
        let (id, rx) = match started {
            Ok(v) => v,
            Err(e) => return CallOutput::failed(format!("Nothing was sent: {e}.")),
        };
        let (tx, done) = std::sync::mpsc::channel();
        self.inner.handle.spawn(async move {
            let r = rx.await;
            let _ = tx.send(r);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(secs);
        (watch.report)(Some(secs), None);
        let mut shown: Option<galamay_protocol::wire::CardProgress> = None;
        let mut last_shown = std::time::Instant::now();
        loop {
            if last_shown.elapsed() >= Duration::from_secs(1) {
                let now = lock(&self.inner.progress).get(&token).cloned();
                if now.is_some()
                    && now != shown
                    && now
                        .as_ref()
                        .is_some_and(|p| p.done > 0 || p.message.is_some())
                {
                    (watch.report)(None, now.clone());
                    shown = now;
                    last_shown = std::time::Instant::now();
                }
            }
            match done.recv_timeout(Duration::from_millis(100)) {
                Ok(Ok(Ok(result))) => return result_output(server, tool, &result),
                Ok(Ok(Err(e))) => {
                    return CallOutput::failed(format!("The call failed: {e}."));
                }
                Ok(Err(_)) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return CallOutput::failed(
                        "The call failed: the connection to the server ended.".into(),
                    );
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            }
            if watch.call_stop.load(Ordering::SeqCst) {
                let _enter = self.inner.handle.enter();
                client.cancel(id, "The user stopped this call.");
                return CallOutput::failed(
                    "Stopped by the user while the server worked; the task goes on. The server may have done part of the work."
                        .into(),
                );
            }
            if watch.task_stop.load(Ordering::SeqCst) {
                let _enter = self.inner.handle.enter();
                client.cancel(id, "The user stopped the task.");
                return CallOutput::failed(
                    "Stopped: the user stopped the task while the server worked. It may have done part of the work."
                        .into(),
                );
            }
            if std::time::Instant::now() >= deadline {
                let _enter = self.inner.handle.enter();
                client.cancel(id, "Galamay stopped waiting.");
                return CallOutput::failed(format!(
                    "The server did not answer within {secs} seconds, so Galamay stopped waiting. It may have done part of the work."
                ));
            }
        }
    }

    /// Ends every connection; server programs end with them.
    pub(crate) fn shutdown(&self) {
        let mut live = lock(&self.inner.live);
        for l in live.values_mut() {
            l.generation += 1;
            l.client = None;
            l.notes = None;
        }
    }
}

/// Takes a call's progress token out of the map when the call ends.
struct ForgetToken<'a> {
    map: &'a Mutex<HashMap<String, galamay_protocol::wire::CardProgress>>,
    token: String,
}

impl Drop for ForgetToken<'_> {
    fn drop(&mut self) {
        lock(self.map).remove(&self.token);
    }
}

/// Lists every tool of a server, page by page.
async fn list_tools(
    client: &Client,
    s: &ServerConfig,
    notes: &mpsc::UnboundedSender<Note>,
) -> Result<(Vec<ServerTool>, Vec<String>), String> {
    let mut tools = Vec::new();
    let mut skipped = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PAGES {
        let params = match &cursor {
            Some(c) => json!({"cursor": c}),
            None => json!({}),
        };
        let page = client.request("tools/list", params, notes).await?;
        take_tools(s, &page, &mut tools, &mut skipped);
        cursor = page
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty() && c.len() <= 4_096)
            .map(str::to_owned);
        if cursor.is_none() || tools.len() >= MAX_TOOLS {
            break;
        }
    }
    Ok((tools, skipped))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn server() -> ServerConfig {
        serde_json::from_value(json!({
            "name": "files",
            "transport": {"kind": "stdio", "program": "C:/s.exe"},
            "tools": {"wipe": {"enabled": false}}
        }))
        .unwrap()
    }

    #[test]
    fn tools_are_read_with_their_hints_and_settings() {
        let page = json!({"tools": [
            {"name": "read_note", "description": "Reads a note.",
             "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "full": {"type": ["boolean", "null"]},
                "tags": {"type": "array", "items": {"type": "string"}}},
                "required": ["id"]},
             "annotations": {"readOnlyHint": true}},
            {"name": "wipe", "inputSchema": {"type": "object"}},
            {"name": "bad name", "inputSchema": {}},
            {"name": "a".repeat(60), "inputSchema": {}}
        ]});
        let (mut tools, mut skipped) = (Vec::new(), Vec::new());
        take_tools(&server(), &page, &mut tools, &mut skipped);
        assert_eq!(tools.len(), 2);
        assert_eq!(skipped.len(), 2);
        let t = &tools[0];
        assert_eq!(t.call_name, "mcp.files.read_note");
        assert_eq!(
            t.signature,
            "mcp.files.read_note(id: string, full?: boolean, tags?: string[])"
        );
        assert!(t.read_only && !t.destructive && t.enabled && !t.allow);
        assert!(!tools[1].enabled);
        assert!(tools[1].destructive);
    }

    #[test]
    fn results_become_text_and_files() {
        let r = json!({"content": [
            {"type": "text", "text": "hello"},
            {"type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png"},
            {"type": "resource_link", "uri": "file:///x", "name": "x"},
            {"type": "image", "data": "!!!", "mimeType": "image/png"}
        ]});
        let out = result_output("files", "shot", &r);
        assert!(out.ok);
        assert!(out.text.starts_with("hello\nLink: x file:///x"));
        assert!(out.text.contains("could not decode"));
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.files[0].mime, "image/png");
        let err = result_output("files", "shot", &json!({"isError": true, "content": []}));
        assert!(!err.ok);
        let structured = result_output("f", "t", &json!({"structuredContent": {"n": 1}}));
        assert!(structured.text.contains("\"n\": 1"));
        let long = result_output(
            "f",
            "t",
            &json!({"content": [{"type": "text", "text": "x".repeat(RESULT_CHARS + 5)}]}),
        );
        assert!(long.text.contains("[Cut:"));
    }
}

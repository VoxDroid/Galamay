//! Connected servers (section 6, "Connected servers"): MCP servers whose
//! tools the AI may call as `mcp.<server>.<tool>`.
//!
//! The user adds servers in the desktop app only. Each enabled server is
//! started (a program, under a job object that ends it with Galamay) or
//! reached (streamable HTTP), its tools are listed, and the node plans every
//! call to them: one approval per call unless the user allowed that tool.
//!
//! A server that could not be reached, or whose connection ended, is tried
//! again by itself: after 5 seconds, after 30, and then every 5 minutes for
//! an address. A program is tried three times, and after that when one of
//! its tools is called or the user asks. A server that is off, blocked or
//! waiting for a sign-in is never tried by itself.

pub(crate) mod client;
pub mod config;
pub(crate) mod oauth;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
use oauth::{Auth, SignInPlan, SignInView, SignIns, address_of};

/// How long connecting and listing the tools may take.
const CONNECT_SECS: u64 = 30;
/// The same for a program: launchers such as `uvx` and `npx` download the
/// server the first time they start it.
const START_SECS: u64 = 180;
/// Most tools taken from one server.
const MAX_TOOLS: usize = 500;
/// Most pages of `tools/list`.
const MAX_PAGES: usize = 20;
/// How long a server may take to say which resources or prompts it has.
const EXTRAS_SECS: u64 = 5;
/// Longest text of one result, in characters.
pub(crate) const RESULT_CHARS: usize = 8_000;

/// How long after a failure a server is tried again, the first, the second
/// and every later time. A program is tried this often and no more.
const RETRY_SECS: [u64; 3] = [5, 30, 300];
/// A connection that held this long counts as good: the next failure is
/// tried again from the start.
const STEADY_SECS: u64 = 60;

/// The reason a server that answered 401 shows.
const NEEDS_SIGN_IN: &str = "the server asks you to sign in, or refused the token (HTTP 401)";

/// What the AI is told about a server that asks for a sign-in.
fn sign_in_sentence(server: &str) -> String {
    format!(
        "the server {server} asks for a sign-in. Only the user can do that: in Galamay, open Tools and press Sign in."
    )
}

/// What a call of a [`ServerTool`] sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Method {
    /// `tools/call` with the tool's name.
    Tool,
    ListResources,
    ReadResource,
    ListPrompts,
    GetPrompt,
}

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
    /// It may destroy something: it does not only read, and the server did
    /// not say that it destroys nothing.
    pub destructive: bool,
    /// The server itself says it may destroy something. Only this is told
    /// to people as the server's words.
    pub says_destructive: bool,
    #[serde(skip)]
    params: Vec<ParamSpec>,
    /// Other than [`Method::Tool`] for the tools Galamay adds for a
    /// server's resources and prompts.
    #[serde(skip)]
    method: Method,
}

/// How a server is doing, for the desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServerStatus {
    /// Its name.
    pub name: String,
    /// Whether the user switched it on.
    pub enabled: bool,
    /// `off`, `connecting`, `ready`, `failed`, `sign_in` (the server
    /// answered 401) or `blocked` (the user set the server to Block, so it
    /// is not started).
    pub state: &'static str,
    /// How a sign-in to it stands.
    pub sign_in: SignInView,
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
    /// The sign-in the connection uses.
    auth: Option<Arc<Auth>>,
    /// What the server answered with its 401.
    challenge: Vec<String>,
    tools: Vec<ServerTool>,
    skipped: Vec<String>,
    /// Goes up with every connection, so a late answer of an older one is
    /// dropped.
    generation: u64,
    /// The retries begun since a connection last held.
    retries: usize,
    /// Since when the connection holds.
    since: Option<Instant>,
    /// When it was last tried, and whether that attempt still runs.
    tried: Option<Instant>,
    trying: bool,
}

/// Why a server is connected.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The user asked, or the settings changed: the state says "connecting".
    Asked,
    /// By itself, after a failure: it stays "failed" until it works.
    Again,
}

/// Whether a server is connected at all: switched on and not blocked.
fn usable(s: &ServerConfig) -> bool {
    s.enabled && s.rule != ServerRule::Block
}

/// Marks a new attempt on a server's entry and ends what it held. Gives the
/// attempt's number.
fn begin(l: &mut Live, s: &ServerConfig, why: Why) -> u64 {
    l.generation += 1;
    l.client = None;
    l.notes = None;
    l.auth = None;
    l.since = None;
    l.tools.clear();
    l.skipped.clear();
    l.hello = ServerHello::default();
    l.tried = Some(Instant::now());
    l.trying = usable(s);
    if why == Why::Asked {
        l.retries = 0;
        l.error = None;
        l.state = if s.rule == ServerRule::Block {
            "blocked"
        } else if s.enabled {
            "connecting"
        } else {
            "off"
        };
    }
    l.generation
}

/// How long the manager waits for a server.
#[derive(Clone, Copy)]
struct Limits {
    /// To connect to an address and list its tools.
    connect: Duration,
    /// The same for a program.
    start: Duration,
    /// To say whether it has resources or prompts.
    extras: Duration,
    /// Before a failed server is tried again.
    retries: [Duration; 3],
    /// After which a connection that held counts as good.
    steady: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            connect: Duration::from_secs(CONNECT_SECS),
            start: Duration::from_secs(START_SECS),
            extras: Duration::from_secs(EXTRAS_SECS),
            retries: RETRY_SECS.map(Duration::from_secs),
            steady: Duration::from_secs(STEADY_SECS),
        }
    }
}

/// Gives the `PATH` a server program is started with.
pub(crate) type ServerPath = Arc<dyn Fn() -> Option<String> + Send + Sync>;

struct Inner {
    limits: Limits,
    dir: std::path::PathBuf,
    app_version: String,
    handle: tokio::runtime::Handle,
    config: Mutex<McpConfig>,
    live: Mutex<HashMap<String, Live>>,
    changed: mpsc::UnboundedSender<()>,
    signins: SignIns,
    /// The `PATH` a server program is started with, when the node can tell.
    path: ServerPath,
    /// The latest progress each running call's server reported, by token.
    progress: Mutex<HashMap<String, galamay_protocol::wire::CardProgress>>,
    /// The file of the servers could not be read at the start, so what it
    /// holds is not in `config`: it is put aside before one is saved.
    unread: AtomicBool,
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
    /// Whether values that look like secrets are masked.
    pub mask_secrets: bool,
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
        let says_destructive = !read_only && hint("destructiveHint") == Some(true);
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
            says_destructive,
            params,
            method: Method::Tool,
        });
    }
}

/// The tools Galamay adds for what a server offers besides tools: a list and
/// a read for its resources, a list and a get for its prompts. A tool of the
/// server with the same name stays and Galamay's is left out.
fn add_extras(server: &ServerConfig, resources: bool, prompts: bool, tools: &mut Vec<ServerTool>) {
    let text = |name: &str| ParamSpec::required(name, ParamKind::String);
    let more = || ParamSpec::optional("cursor", ParamKind::String);
    let mut all: Vec<(&str, Method, Vec<ParamSpec>, &str)> = Vec::new();
    if resources {
        all.push((
            "resources.list",
            Method::ListResources,
            vec![more()],
            "Lists the files and other data this server offers to read.",
        ));
        all.push((
            "resources.read",
            Method::ReadResource,
            vec![
                text("uri"),
                ParamSpec::optional("offset", ParamKind::Number),
            ],
            "Reads one of them by its uri.",
        ));
    }
    if prompts {
        all.push((
            "prompts.list",
            Method::ListPrompts,
            vec![more()],
            "Lists the ready-made prompts this server offers, with their arguments.",
        ));
        all.push((
            "prompts.get",
            Method::GetPrompt,
            vec![
                text("name"),
                ParamSpec::optional("arguments", ParamKind::Object),
            ],
            "Gets the text of one prompt.",
        ));
    }
    for (name, method, params, description) in all {
        if tools.iter().any(|t| t.name == name) {
            continue;
        }
        let call_name = format!("{SERVER_TOOL_PREFIX}{}.{name}", server.name);
        let setting = server.tool(name);
        tools.push(ServerTool {
            name: name.to_owned(),
            signature: ToolSpec {
                name: call_name.clone(),
                params: params.clone(),
                description: String::new(),
            }
            .signature(),
            call_name,
            description: description.to_owned(),
            enabled: setting.enabled,
            allow: setting.allow,
            read_only: true,
            destructive: false,
            says_destructive: false,
            params,
            method,
        });
    }
}

/// The request a call of `tool` with these arguments sends: its method, its
/// parameters, and for a resource where its text starts.
fn request_for(
    tool: &str,
    method: Method,
    arguments: &Value,
) -> Result<(&'static str, Value, usize), String> {
    let word = |k: &str| {
        arguments
            .get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("{k} must be a text"))
    };
    let page = || match arguments.get("cursor").and_then(Value::as_str) {
        Some(c) if !c.is_empty() => json!({"cursor": c}),
        _ => json!({}),
    };
    Ok(match method {
        Method::Tool => (
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
            0,
        ),
        Method::ListResources => ("resources/list", page(), 0),
        Method::ListPrompts => ("prompts/list", page(), 0),
        Method::ReadResource => {
            let offset = match arguments.get("offset") {
                None | Some(Value::Null) => 0,
                Some(v) => v
                    .as_u64()
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or("offset must be a whole number from 0")?,
            };
            ("resources/read", json!({"uri": word("uri")?}), offset)
        }
        Method::GetPrompt => {
            // A prompt's arguments are texts.
            let given: serde_json::Map<String, Value> = match arguments.get("arguments") {
                None | Some(Value::Null) => serde_json::Map::new(),
                Some(Value::Object(m)) => m
                    .iter()
                    .map(|(k, v)| {
                        let v = match v {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        (k.clone(), Value::String(v))
                    })
                    .collect(),
                Some(_) => return Err("arguments must be an object".into()),
            };
            (
                "prompts/get",
                json!({"name": word("name")?, "arguments": given}),
                0,
            )
        }
    })
}

/// The answer to a [`request_for`] in the shape of a tool result.
fn as_tool_result(method: Method, r: &Value) -> Value {
    let list = |k: &str| r.get(k).and_then(Value::as_array).into_iter().flatten();
    let said = |v: &Value, k: &str, max: usize| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|s| cut(s.trim(), max))
            .filter(|s| !s.is_empty())
    };
    let lines = |mut out: Vec<String>, nothing: &str| {
        if out.is_empty() {
            out.push(nothing.to_owned());
        }
        if let Some(c) = r
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty() && c.len() <= 4_096)
        {
            out.push(format!("There are more: ask again with cursor {c}"));
        }
        json!({"content": [{"type": "text", "text": out.join("\n")}]})
    };
    match method {
        Method::Tool => r.clone(),
        Method::ListResources => lines(
            list("resources")
                .filter_map(|x| {
                    let mut line = said(x, "uri", 500)?;
                    for (k, max) in [("name", 100), ("mimeType", 60), ("description", 200)] {
                        if let Some(s) = said(x, k, max) {
                            line.push_str(&format!(" | {s}"));
                        }
                    }
                    Some(line)
                })
                .collect(),
            "The server lists no resources.",
        ),
        Method::ListPrompts => lines(
            list("prompts")
                .filter_map(|x| {
                    let mut line = said(x, "name", 128)?;
                    let args: Vec<String> = x
                        .get("arguments")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|a| {
                            let needed = a.get("required").and_then(Value::as_bool) == Some(true);
                            Some(format!(
                                "{}{}",
                                said(a, "name", 64)?,
                                if needed { "" } else { "?" }
                            ))
                        })
                        .collect();
                    line.push_str(&format!("({})", args.join(", ")));
                    if let Some(s) = said(x, "description", 200) {
                        line.push_str(&format!(": {s}"));
                    }
                    Some(line)
                })
                .collect(),
            "The server lists no prompts.",
        ),
        Method::ReadResource => {
            let parts: Vec<Value> = list("contents")
                .map(|c| json!({"type": "resource", "resource": c}))
                .collect();
            json!({"content": parts})
        }
        Method::GetPrompt => {
            let mut parts = Vec::new();
            for m in list("messages") {
                // Every part a message may have, one or a list.
                let content = match m.get("content") {
                    Some(Value::Array(l)) => l.clone(),
                    Some(c) => vec![c.clone()],
                    None => continue,
                };
                if let Some(role) = said(m, "role", 20) {
                    parts.push(json!({"type": "text", "text": format!("[{role}]")}));
                }
                parts.extend(content);
            }
            json!({"content": parts})
        }
    }
}

/// A tool result as text and files (section 6, "Connected servers"). The
/// text starts at character `offset`. With `mask`, secrets are masked in the
/// whole text before a part of it is taken: a part may start behind the word
/// that shows its first value to be one.
fn result_output(server: &str, tool: &str, r: &Value, offset: usize, mask: bool) -> CallOutput {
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
    let mut masked = 0;
    if mask {
        (text, masked) = crate::mask::mask(&text);
    }
    let total = text.chars().count();
    if offset > 0 {
        if offset >= total {
            return CallOutput::failed(format!(
                "Nothing is at offset {offset}: the text has {total} characters."
            ));
        }
        text = text.chars().skip(offset).take(RESULT_CHARS).collect();
        let end = offset + text.chars().count();
        text.push_str(&if end < total {
            format!(
                "\n[Characters {offset} to {end} of {total}. Ask again with offset {end} for more.]"
            )
        } else {
            format!("\n[Characters {offset} to {end} of {total}: the end.]")
        });
    } else if total > RESULT_CHARS {
        text = text.chars().take(RESULT_CHARS).collect();
        text.push_str(&format!(
            "\n[Cut: the server returned {total} characters; only the first {RESULT_CHARS} are shown.]"
        ));
    }
    if masked > 0 {
        text.push_str(&format!("\n{}", crate::mask::notice(masked, false)));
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
    /// in the tools the AI can call is signalled on `changed`; a server
    /// program is started with the `PATH` that `path` gives.
    pub(crate) fn open_on(
        dir: &std::path::Path,
        app_version: &str,
        changed: mpsc::UnboundedSender<()>,
        path: ServerPath,
    ) -> (Mcp, Option<String>) {
        Mcp::open_with(dir, app_version, changed, Limits::default(), path)
    }

    /// [`Mcp::open_on`] with Galamay's own `PATH`.
    #[cfg(test)]
    pub(crate) fn open(
        dir: &std::path::Path,
        app_version: &str,
        changed: mpsc::UnboundedSender<()>,
    ) -> (Mcp, Option<String>) {
        Mcp::open_on(dir, app_version, changed, Arc::new(|| None))
    }

    fn open_with(
        dir: &std::path::Path,
        app_version: &str,
        changed: mpsc::UnboundedSender<()>,
        limits: Limits,
        path: ServerPath,
    ) -> (Mcp, Option<String>) {
        let (config, warning) = McpConfig::load(dir);
        let (signins, signin_warning) = SignIns::open(
            dir,
            Arc::new(crate::web::net::SystemResolver),
            changed.clone(),
        );
        // A file edited by hand may have changed an address. A file that
        // could not be read says nothing about the servers.
        let unread = warning.is_some();
        if !unread {
            let _ = signins.retain(&config);
        }
        let warning = match (warning, signin_warning) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        };
        let handle = tokio::runtime::Handle::current();
        let mcp = Mcp {
            inner: Arc::new(Inner {
                limits,
                dir: dir.to_path_buf(),
                app_version: app_version.to_owned(),
                handle,
                config: Mutex::new(config.clone()),
                live: Mutex::new(HashMap::new()),
                changed,
                signins,
                path,
                progress: Mutex::new(HashMap::new()),
                unread: AtomicBool::new(unread),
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
        if self.inner.unread.load(Ordering::Relaxed) {
            McpConfig::put_aside(&self.inner.dir)?;
            self.inner.unread.store(false, Ordering::Relaxed);
        }
        new.save(&self.inner.dir)?;
        let old = std::mem::replace(&mut *lock(&self.inner.config), new.clone());
        // A removed server, or one with a new address, loses its sign-in.
        let dropped = self.inner.signins.retain(&new);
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
                live.get_mut(&s.name)
                    .into_iter()
                    .flat_map(|l| &mut l.tools)
                    .for_each(|t| {
                        let set = s.tool(&t.name);
                        t.enabled = set.enabled;
                        t.allow = set.allow;
                    });
            } else {
                self.connect(s);
            }
        }
        {
            let mut live = lock(&self.inner.live);
            live.retain(|name, _| new.servers.iter().any(|s| &s.name == name));
        }
        self.signal();
        dropped
    }

    /// Connects `name` again, as "Try again" in the desktop app does.
    pub(crate) fn reconnect(&self, name: &str) -> Result<(), String> {
        let (s, generation) = {
            // Read under the lock of the connections, so a change to the
            // settings comes wholly before this or wholly after it.
            let mut live = lock(&self.inner.live);
            let s = self
                .config()
                .servers
                .into_iter()
                .find(|s| s.name == name)
                .ok_or_else(|| format!("No server is named {name}."))?;
            let generation = begin(live.entry(s.name.clone()).or_default(), &s, Why::Asked);
            (s, generation)
        };
        self.signal();
        self.run(&s, generation, Why::Asked);
        Ok(())
    }

    fn signal(&self) {
        let _ = self.inner.changed.send(());
    }

    /// Ends any connection of `s` and, when it is enabled, starts a new one.
    fn connect(&self, s: &ServerConfig) {
        let generation = begin(
            lock(&self.inner.live).entry(s.name.clone()).or_default(),
            s,
            Why::Asked,
        );
        self.signal();
        self.run(s, generation, Why::Asked);
    }

    /// The attempt that [`begin`] announced, when the server is one that is
    /// connected at all.
    fn run(&self, s: &ServerConfig, generation: u64, why: Why) {
        if !usable(s) {
            return;
        }
        let me = self.clone();
        let mut s = s.clone();
        self.inner.handle.spawn(async move {
            me.give_path(&mut s).await;
            let (notes_tx, notes_rx) = mpsc::unbounded_channel();
            let auth = match address_of(&s.transport) {
                Some(url) => me.inner.signins.auth(&s.name, url),
                None => Auth::none(),
            };
            let work = async {
                let (client, hello) = Client::connect_with(
                    &s.transport,
                    &me.inner.app_version,
                    notes_tx.clone(),
                    auth.clone(),
                )
                .await?;
                let client = Arc::new(client);
                let extras = me.inner.limits.extras;
                let (tools, skipped) = list_tools(&client, &s, &hello, &notes_tx, extras).await?;
                Ok::<_, String>((client, hello, tools, skipped))
            };
            let limit = match s.transport {
                config::Transport::Stdio { .. } => me.inner.limits.start,
                config::Transport::Http { .. } | config::Transport::WebSocket { .. } => {
                    me.inner.limits.connect
                }
            };
            let got = match tokio::time::timeout(limit, work).await {
                Ok(r) => r,
                Err(_) => Err(format!(
                    "the server did not answer within {} seconds",
                    limit.as_secs()
                )),
            };
            {
                let mut live = lock(&me.inner.live);
                let Some(l) = live.get_mut(&s.name).filter(|l| l.generation == generation) else {
                    return;
                };
                l.trying = false;
                match got {
                    Ok((client, hello, tools, skipped)) => {
                        l.state = "ready";
                        l.error = None;
                        l.since = Some(Instant::now());
                        l.challenge.clear();
                        l.auth = Some(auth);
                        l.client = Some(client);
                        l.notes = Some(notes_tx);
                        l.hello = hello;
                        l.tools = tools;
                        l.skipped = skipped;
                    }
                    Err(e) => {
                        match auth.refused() {
                            Some(challenge) => {
                                l.state = "sign_in";
                                l.challenge = challenge;
                                l.error = Some(NEEDS_SIGN_IN.to_owned());
                            }
                            None => {
                                l.state = "failed";
                                l.error = Some(e);
                            }
                        }
                        // A retry that failed again changes nothing to show.
                        let news = why == Why::Asked || l.state != "failed";
                        drop(live);
                        if news {
                            me.signal();
                        }
                        me.retry_later(&s.name, generation);
                        return;
                    }
                }
            }
            me.signal();
            me.watch(s.name.clone(), generation, notes_rx).await;
        });
    }

    /// Adds the `PATH` to the variables of a server program, unless the user
    /// set one for it.
    async fn give_path(&self, s: &mut ServerConfig) {
        let config::Transport::Stdio { env, .. } = &mut s.transport else {
            return;
        };
        if env.keys().any(|k| k.eq_ignore_ascii_case("PATH")) {
            return;
        }
        let path = self.inner.path.clone();
        if let Ok(Some(path)) = tokio::task::spawn_blocking(move || path()).await {
            env.insert("PATH".to_owned(), path);
        }
    }

    /// Sets the time for the next try of a server that failed. Nothing is
    /// set for one that is in another state, and nothing more for a program
    /// that had its tries.
    fn retry_later(&self, name: &str, generation: u64) {
        let program = self
            .config()
            .servers
            .iter()
            .any(|s| s.name == name && matches!(s.transport, config::Transport::Stdio { .. }));
        let wait = {
            let mut live = lock(&self.inner.live);
            let Some(l) = live
                .get_mut(name)
                .filter(|l| l.generation == generation && l.state == "failed")
            else {
                return;
            };
            let waits = &self.inner.limits.retries;
            if program && l.retries >= waits.len() {
                return;
            }
            let wait = waits[l.retries.min(waits.len() - 1)];
            l.retries += 1;
            wait
        };
        // Held weakly: a wait does not keep the servers alive.
        let inner = Arc::downgrade(&self.inner);
        let name = name.to_owned();
        self.inner.handle.spawn(async move {
            tokio::time::sleep(wait).await;
            if let Some(inner) = inner.upgrade() {
                Mcp { inner }.try_again(&name, Some(generation));
            }
        });
    }

    /// Tries a failed server again without a word to the user. With
    /// `generation`, only if nothing happened to it since.
    fn try_again(&self, name: &str, generation: Option<u64>) {
        let (s, next) = {
            // One lock from the look at the settings to the new attempt, so a
            // server switched off or removed meanwhile is not started, and no
            // entry is made for one that is gone.
            let mut live = lock(&self.inner.live);
            let Some(s) = self
                .config()
                .servers
                .into_iter()
                .find(|s| s.name == name && usable(s))
            else {
                return;
            };
            let Some(l) = live.get_mut(name).filter(|l| {
                l.state == "failed"
                    && match generation {
                        Some(g) => l.generation == g,
                        // Not while an attempt runs, and not call after call.
                        None => {
                            !l.trying
                                && l.tried
                                    .is_none_or(|t| t.elapsed() >= self.inner.limits.retries[0])
                        }
                    }
            }) else {
                return;
            };
            let next = begin(l, &s, Why::Again);
            (s, next)
        };
        // Trying again changes nothing to show until it works.
        self.run(&s, next, Why::Again);
    }

    /// The AI calls `tool`: when it belongs to a server that failed, that
    /// server is tried again now.
    pub(crate) fn wanted(&self, tool: &str) {
        let server = tool
            .strip_prefix(SERVER_TOOL_PREFIX)
            .and_then(|rest| rest.split_once('.'));
        if let Some((server, _)) = server {
            self.try_again(server, None);
        }
    }

    /// The servers that could not be reached, for the node.
    pub(crate) fn failed_servers(&self) -> Vec<String> {
        let live = lock(&self.inner.live);
        live.iter()
            .filter(|(_, l)| l.state == "failed")
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// Follows what a server says on its own: a changed tool list is read
    /// again; a closed connection marks the server failed.
    async fn watch(&self, name: String, generation: u64, mut rx: mpsc::UnboundedReceiver<Note>) {
        while let Some(note) = rx.recv().await {
            let current = |me: &Mcp| {
                lock(&me.inner.live)
                    .get(&name)
                    .filter(|l| l.generation == generation)
                    .and_then(|l| {
                        let open = l.client.clone().zip(l.notes.clone());
                        open.map(|(client, notes)| (client, notes, l.hello.clone()))
                    })
            };
            match note {
                Note::ListChanged => {
                    let Some((client, notes, hello)) = current(self) else {
                        return;
                    };
                    let Some(s) = self.config().servers.into_iter().find(|s| s.name == name) else {
                        return;
                    };
                    let limits = self.inner.limits;
                    let got = tokio::time::timeout(
                        limits.connect,
                        list_tools(&client, &s, &hello, &notes, limits.extras),
                    )
                    .await;
                    let auth = lock(&self.inner.live)
                        .get(&name)
                        .and_then(|l| l.auth.clone());
                    if let Some(challenge) = auth.and_then(|a| a.refused()) {
                        self.need_sign_in(&name, generation, challenge);
                        return;
                    }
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
                        // A program that ends as soon as it is up is not
                        // started over and over.
                        if l.since
                            .is_some_and(|t| t.elapsed() >= self.inner.limits.steady)
                        {
                            l.retries = 0;
                        }
                    }
                    self.signal();
                    self.retry_later(&name, generation);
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
                let needed = l.is_some_and(|l| l.state == "sign_in");
                ServerStatus {
                    sign_in: match address_of(&s.transport) {
                        Some(url) => self.inner.signins.view(&s.name, url, needed),
                        None => SignInView {
                            state: "not_needed",
                            ..SignInView::default()
                        },
                    },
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
                    destructive: t.says_destructive,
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
                "Nothing was sent: the user blocked the server {server} on the Tools page in Galamay."
            ));
        }
        let secs = known.map_or(config::DEFAULT_CALL_SECS, |s| s.call_secs);
        if lock(&self.inner.live)
            .get(server)
            .is_some_and(|l| l.state == "sign_in")
        {
            return CallOutput::failed(format!("Nothing was sent: {}", sign_in_sentence(server)));
        }
        let found = lock(&self.inner.live).get(server).and_then(|l| {
            let method = l
                .tools
                .iter()
                .find(|t| t.name == tool)
                .map_or(Method::Tool, |t| t.method);
            // Set together when the connection is made.
            let open = l.client.clone().zip(l.notes.clone()).zip(l.auth.clone());
            open.map(|((client, notes), auth)| (client, notes, auth, l.generation, method))
        });
        let Some((client, notes, auth, generation, method)) = found else {
            return CallOutput::failed(format!(
                "Nothing was sent: the server {server} is not connected now."
            ));
        };
        let (request, mut params, offset) = match request_for(tool, method, &arguments) {
            Ok(v) => v,
            Err(e) => return CallOutput::failed(format!("Nothing was sent: {e}.")),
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
            params["_meta"] = json!({"progressToken": token});
            client.start(request, params, &notes)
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
                if now != shown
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
                Ok(Ok(Ok(result))) => {
                    let result = as_tool_result(method, &result);
                    // A tool's result is masked with the rest of the message.
                    let mask = watch.mask_secrets && method != Method::Tool;
                    return result_output(server, tool, &result, offset, mask);
                }
                Ok(Ok(Err(e))) => {
                    if let Some(challenge) = auth.refused() {
                        self.need_sign_in(server, generation, challenge);
                        return CallOutput::failed(format!(
                            "The server refused the call: {}",
                            sign_in_sentence(server)
                        ));
                    }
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

    /// The server answered a request of this connection with 401.
    fn need_sign_in(&self, name: &str, generation: u64, challenge: Vec<String>) {
        {
            let mut live = lock(&self.inner.live);
            let Some(l) = live.get_mut(name).filter(|l| l.generation == generation) else {
                return;
            };
            l.state = "sign_in";
            l.error = Some(NEEDS_SIGN_IN.to_owned());
            l.challenge = challenge;
            l.client = None;
            l.notes = None;
            l.auth = None;
            l.tools.clear();
        }
        self.signal();
    }

    /// The servers that wait for the user to sign in, for the node.
    pub(crate) fn signin_servers(&self) -> Vec<String> {
        let live = lock(&self.inner.live);
        live.iter()
            .filter(|(_, l)| l.state == "sign_in")
            .map(|(name, _)| name.clone())
            .collect()
    }

    /// The server `name` with its address, when a sign-in to it may start.
    fn signable(&self, name: &str) -> Result<String, String> {
        let s = self
            .config()
            .servers
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("No server is named {name}."))?;
        if !s.enabled || s.rule == ServerRule::Block {
            return Err(format!("{name} is off or blocked."));
        }
        address_of(&s.transport)
            .map(str::to_owned)
            .ok_or_else(|| format!("{name} is a program on this computer and has no sign-in."))
    }

    /// Where a sign-in to `name` would go, for the user to read first.
    pub(crate) async fn sign_in_plan(&self, name: &str) -> Result<SignInPlan, String> {
        let url = self.signable(name)?;
        let challenge = lock(&self.inner.live)
            .get(name)
            .map(|l| l.challenge.clone())
            .unwrap_or_default();
        let (signins, name) = (self.inner.signins.clone(), name.to_owned());
        self.inner
            .handle
            .spawn(async move { signins.plan(&name, &url, &challenge).await })
            .await
            .map_err(|_| "the sign-in stopped".to_string())?
    }

    /// Begins the planned sign-in and gives the address for the browser.
    pub(crate) async fn sign_in_start(
        &self,
        name: &str,
        client_id: Option<String>,
        client_secret: Option<String>,
        accept_apart: bool,
    ) -> Result<String, String> {
        let url = self.signable(name)?;
        let (me, name) = (self.clone(), name.to_owned());
        self.inner
            .handle
            .spawn(async move {
                let (again, server) = (me.clone(), name.clone());
                let done = move || {
                    let _ = again.reconnect(&server);
                };
                me.inner
                    .signins
                    .start(
                        &name,
                        &url,
                        client_id.as_deref(),
                        client_secret.as_deref(),
                        accept_apart,
                        done,
                    )
                    .await
            })
            .await
            .map_err(|_| "the sign-in stopped".to_string())?
    }

    /// Stops waiting for the browser.
    pub(crate) fn sign_in_cancel(&self, name: &str) {
        self.inner.signins.cancel(name);
    }

    /// Deletes the sign-in of `name` and connects again without it. The
    /// sentence returned says what could not be done at the service.
    pub(crate) async fn sign_out(&self, name: &str) -> Result<Option<String>, String> {
        let url = self
            .config()
            .servers
            .iter()
            .find(|s| s.name == name)
            .and_then(|s| address_of(&s.transport).map(str::to_owned))
            .ok_or_else(|| format!("No server is named {name}."))?;
        let (signins, server) = (self.inner.signins.clone(), name.to_owned());
        let note = self
            .inner
            .handle
            .spawn(async move { signins.sign_out(&server, &url).await })
            .await
            .map_err(|_| "signing out stopped".to_string())??;
        self.reconnect(name)?;
        Ok(note)
    }

    /// Ends every connection; server programs end with them.
    pub(crate) fn shutdown(&self) {
        for s in self.config().servers {
            self.inner.signins.cancel(&s.name);
        }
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
    hello: &ServerHello,
    notes: &mpsc::UnboundedSender<Note>,
    extras: Duration,
) -> Result<(Vec<ServerTool>, Vec<String>), String> {
    let mut tools = Vec::new();
    let mut skipped = Vec::new();
    let mut cursor: Option<String> = None;
    // A server may offer only resources or prompts.
    let pages = if hello.has_tools || !(hello.has_resources || hello.has_prompts) {
        MAX_PAGES
    } else {
        0
    };
    for _ in 0..pages {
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
    // Many servers say they have resources or prompts and have none.
    let some = async |can: bool, method: &str, key: &str| {
        if !can {
            return false;
        }
        let ask = client.request(method, json!({}), notes);
        let got = tokio::time::timeout(extras, ask).await;
        matches!(got, Ok(Ok(r)) if r.get(key).and_then(Value::as_array).is_some_and(|l| !l.is_empty()))
    };
    let resources = some(hello.has_resources, "resources/list", "resources").await;
    let prompts = some(hello.has_prompts, "prompts/list", "prompts").await;
    add_extras(s, resources, prompts, &mut tools);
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
        let out = result_output("files", "shot", &r, 0, false);
        assert!(out.ok);
        assert!(out.text.starts_with("hello\nLink: x file:///x"));
        assert!(out.text.contains("could not decode"));
        assert_eq!(out.files.len(), 1);
        assert_eq!(out.files[0].mime, "image/png");
        let err = result_output(
            "files",
            "shot",
            &json!({"isError": true, "content": []}),
            0,
            false,
        );
        assert!(!err.ok);
        let structured = result_output("f", "t", &json!({"structuredContent": {"n": 1}}), 0, false);
        assert!(structured.text.contains("\"n\": 1"));
        let long = result_output(
            "f",
            "t",
            &json!({"content": [{"type": "text", "text": "x".repeat(RESULT_CHARS + 5)}]}),
            0,
            false,
        );
        assert!(long.text.contains("[Cut:"));
    }

    #[test]
    fn resources_and_prompts_become_tools() {
        let mut s = server();
        s.tools.insert(
            "prompts.get".into(),
            config::ToolSetting {
                enabled: false,
                allow: false,
            },
        );
        let mut tools = Vec::new();
        take_tools(
            &s,
            &json!({"tools": [{"name": "resources.list"}]}),
            &mut tools,
            &mut Vec::new(),
        );
        add_extras(&s, true, true, &mut tools);
        let names: Vec<&str> = tools.iter().map(|t| t.signature.as_str()).collect();
        assert_eq!(
            names,
            [
                "mcp.files.resources.list()",
                "mcp.files.resources.read(uri: string, offset?: number)",
                "mcp.files.prompts.list(cursor?: string)",
                "mcp.files.prompts.get(name: string, arguments?: object)",
            ]
        );
        // The server's own tool of that name stays its own.
        assert_eq!(tools[0].method, Method::Tool);
        assert!(!tools[3].enabled);

        let (m, p, _) = request_for(
            "prompts.get",
            Method::GetPrompt,
            &json!({"name": "fix", "arguments": {"line": 4}}),
        )
        .unwrap();
        assert_eq!(
            (m, p),
            (
                "prompts/get",
                json!({"name": "fix", "arguments": {"line": "4"}})
            )
        );
        assert!(request_for("resources.read", Method::ReadResource, &json!({})).is_err());

        let out = |method, r: Value| {
            result_output("files", "x", &as_tool_result(method, &r), 0, false).text
        };
        assert_eq!(
            out(
                Method::ListResources,
                json!({"resources": [{"uri": "note://1", "name": "One"}], "nextCursor": "n2"})
            ),
            "note://1 | One\nThere are more: ask again with cursor n2"
        );
        assert_eq!(
            out(
                Method::ListPrompts,
                json!({"prompts": [{"name": "fix", "description": "Fixes.",
                    "arguments": [{"name": "line", "required": true}, {"name": "how"}]}]})
            ),
            "fix(line, how?): Fixes."
        );
        assert_eq!(
            out(
                Method::ReadResource,
                json!({"contents": [{"uri": "note://1", "text": "hello"}]})
            ),
            "Resource note://1:\nhello"
        );
        assert_eq!(
            out(
                Method::GetPrompt,
                json!({"messages": [{"role": "user", "content": {"type": "text", "text": "Do it."}}]})
            ),
            "[user]\nDo it."
        );
        assert_eq!(
            out(Method::ListPrompts, json!({})),
            "The server lists no prompts."
        );

        // A long resource is read on from an offset.
        let long = json!({"content": [{"type": "text", "text": "é".repeat(RESULT_CHARS + 5)}]});
        let rest = result_output("f", "t", &long, RESULT_CHARS, false);
        assert!(
            rest.ok
                && rest
                    .text
                    .starts_with("ééééé\n[Characters 8000 to 8005 of 8005")
        );
        assert!(!result_output("f", "t", &long, 9_000, false).ok);

        // A part that starts behind the name of a secret does not show it.
        let secret = "API_KEY=abcdEFGH1234ijklMNOP5678\n";
        let env =
            json!({"content": [{"type": "text", "text": format!("{secret}{}", "x".repeat(50))}]});
        let part = result_output("f", "t", &env, 8, true);
        assert!(part.ok && !part.text.contains("EFGH1234"), "{}", part.text);
        assert!(
            part.text.contains("Galamay masked 1 value"),
            "{}",
            part.text
        );
    }
}

#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod retry_tests;

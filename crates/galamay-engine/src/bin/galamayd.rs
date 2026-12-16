//! `galamayd`: the Galamay engine without the desktop app.
//!
//! Runs the engine on a data folder and exposes its API as newline-delimited
//! JSON: one command per line on stdin, one reply or event per line on
//! stdout. See the crate's README for the command set.

use std::path::PathBuf;
use std::process::ExitCode;

use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, DecidedCall, Engine, EngineConfig, EngineError,
    EngineEvent, McpConfig, ProcessSettings, Remember,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::sync::{broadcast, mpsc};

/// Longest command line accepted on stdin, in bytes.
const MAX_LINE_BYTES: usize = 1024 * 1024;

const USAGE: &str = "usage: galamayd --data <folder> [--port <port>] [--full-home-paths]";

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Cmd {
    Status,
    Pair,
    CancelPairing,
    /// Ends a running pairing lock (after several wrong codes). Only this
    /// local side can: the link and the control server have no such message.
    UnlockPairing,
    Unpair,
    Scopes,
    AddScope {
        path: String,
        access: AccessArg,
    },
    RemoveScope {
        path: String,
    },
    /// What removing a grant would change; changes nothing.
    ScopeRemoval {
        path: String,
    },
    Tasks,
    LiveTasks,
    Journal {
        task: String,
    },
    Undo {
        task: String,
        #[serde(default)]
        step: Option<u32>,
    },
    Approvals,
    Decide {
        task: String,
        /// Each decided call with the `preview` token it was offered with.
        #[serde(default)]
        calls: Option<Vec<DecidedCall>>,
        /// The first version's form, refused with an explanation.
        #[serde(default)]
        call_ids: Option<Value>,
        allow: bool,
        #[serde(default)]
        remember: Option<Remember>,
    },
    StopTask {
        task: String,
    },
    /// The approval mode in force.
    Mode,
    /// Sets the approval mode: `manual`, `accept_edits`, `auto` or `bypass`.
    SetMode {
        mode: ApprovalMode,
    },
    /// How many waiting calls a raise to `mode` would let run; changes
    /// nothing.
    WouldRunWithoutAsking {
        mode: ApprovalMode,
    },
    /// Switches commands on or off for a granted read and write folder.
    SetCommands {
        path: String,
        on: bool,
    },
    /// The AI's processes.
    Processes,
    /// Lines of a process's output from line `from`.
    ProcessOutput {
        id: String,
        #[serde(default)]
        from: Option<u64>,
        #[serde(default)]
        max: Option<u64>,
    },
    StopProcess {
        id: String,
    },
    MoreTime {
        id: String,
        secs: u64,
    },
    ToBackground {
        id: String,
    },
    SetProcessLimit {
        id: String,
        #[serde(default)]
        secs: Option<u64>,
    },
    ProcessSettings,
    SetProcessSettings {
        settings: ProcessSettings,
    },
    ClearProcessLogs,
    McpConfig,
    SetMcpConfig {
        config: McpConfig,
    },
    McpServers,
    ReconnectMcpServer {
        name: String,
    },
    Roles,
    SetRoles {
        roles: Vec<galamay_engine::Role>,
    },
    SetChatRole {
        chat: String,
        #[serde(default)]
        role: Option<String>,
    },
    MyCommands,
    SetMyCommands {
        commands: Vec<galamay_engine::SavedCommand>,
    },
    Prompts,
    SetPrompts {
        prompts: Vec<galamay_engine::SavedPrompt>,
    },
    AttachmentSettings,
    SetAttachmentSettings {
        settings: AttachmentSettings,
    },
    Shutdown,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AccessArg {
    Read,
    ReadWrite,
}

struct Args {
    data: PathBuf,
    port: Option<u16>,
    /// Show the AI the home folder in full instead of as `~`.
    full_home_paths: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut data = None;
    let mut port = None;
    let mut full_home_paths = false;
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--data") => {
                data = Some(PathBuf::from(it.next().ok_or("--data needs a folder")?));
            }
            Some("--port") => {
                let v = it.next().ok_or("--port needs a number")?;
                let n: u16 = v
                    .to_str()
                    .and_then(|s| s.parse().ok())
                    .ok_or("--port needs a number from 0 to 65535")?;
                port = Some(n);
            }
            Some("--full-home-paths") => full_home_paths = true,
            Some("--help" | "-h") => return Err(USAGE.to_owned()),
            _ => return Err(format!("unknown argument {}\n{USAGE}", a.to_string_lossy())),
        }
    }
    Ok(Args {
        data: data.ok_or_else(|| format!("--data is required\n{USAGE}"))?,
        port,
        full_home_paths,
    })
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            println!("{}", json!({"event": "fatal", "message": e.to_string()}));
            return ExitCode::from(1);
        }
    };
    let code = rt.block_on(run(args));
    // Reading stdin occupies a blocking thread that cannot be interrupted;
    // do not wait for it.
    rt.shutdown_background();
    code
}

/// Prints lines on stdout from one place, so replies and events never mix.
fn printer() -> (mpsc::UnboundedSender<Value>, tokio::task::JoinHandle<()>) {
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let handle = tokio::spawn(async move {
        let mut out = tokio::io::stdout();
        while let Some(v) = rx.recv().await {
            let mut line = v.to_string();
            line.push('\n');
            if out.write_all(line.as_bytes()).await.is_err() || out.flush().await.is_err() {
                break;
            }
        }
    });
    (tx, handle)
}

async fn run(args: Args) -> ExitCode {
    let (print, printer_task) = printer();
    let mut cfg = EngineConfig::new(&args.data);
    cfg.port = args.port;
    cfg.home_as_tilde = !args.full_home_paths;
    let engine = match Engine::start(cfg).await {
        Ok(e) => e,
        Err(e) => {
            let _ = print.send(json!({"event": "fatal", "message": e.to_string()}));
            drop(print);
            let _ = printer_task.await;
            return ExitCode::from(1);
        }
    };
    let mut events = engine.subscribe();
    // These were emitted before anyone could subscribe.
    let _ = print.send(event_value(&EngineEvent::Listening {
        port: engine.port(),
    }));
    if !engine.recovery().is_empty() {
        let _ = print.send(event_value(&EngineEvent::Recovered {
            report: engine.recovery().clone(),
        }));
    }
    for message in engine.start_warnings() {
        let _ = print.send(event_value(&EngineEvent::Warning {
            message: message.clone(),
        }));
    }

    let ev_print = print.clone();
    let forward = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(ev) => {
                    if matches!(ev, EngineEvent::Listening { .. }) {
                        continue;
                    }
                    let _ = ev_print.send(event_value(&ev));
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    let _ = ev_print.send(json!({
                        "event": "warning",
                        "message": format!("{n} events were dropped because stdout was too slow"),
                    }));
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    let mut stdin = BufReader::new(tokio::io::stdin());
    loop {
        let line = match next_line(&mut stdin, MAX_LINE_BYTES).await {
            Ok(Some(l)) => l,
            Ok(None) | Err(_) => break, // end of input: shut down
        };
        let line = match line {
            Line::Text(t) => t,
            Line::TooLong => {
                let _ = print.send(failure(None, None, "the line is longer than 1 MiB"));
                continue;
            }
        };
        let text = match String::from_utf8(line) {
            Ok(t) => t,
            Err(_) => {
                let _ = print.send(failure(None, None, "the line is not valid UTF-8"));
                continue;
            }
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(text) {
            Ok(v) => v,
            Err(e) => {
                let _ = print.send(failure(None, None, &format!("the line is not JSON: {e}")));
                continue;
            }
        };
        let id = value.get("id").cloned();
        let name = value
            .get("cmd")
            .and_then(Value::as_str)
            .map(|s| s.chars().take(64).collect::<String>());
        let cmd: Cmd = match serde_json::from_value(value) {
            Ok(c) => c,
            Err(e) => {
                let _ = print.send(failure(
                    name.as_deref(),
                    id,
                    &format!("not a valid command: {e}"),
                ));
                continue;
            }
        };
        let shutdown = matches!(cmd, Cmd::Shutdown);
        let reply = execute(&engine, cmd, name.as_deref(), id).await;
        let _ = print.send(reply);
        if shutdown {
            break;
        }
    }

    engine.stop().await;
    forward.abort();
    let _ = print.send(json!({"event": "stopped"}));
    drop(print);
    let _ = printer_task.await;
    ExitCode::SUCCESS
}

fn event_value(ev: &EngineEvent) -> Value {
    serde_json::to_value(ev)
        .unwrap_or_else(|e| json!({"event": "warning", "message": e.to_string()}))
}

fn with_id(mut v: Map<String, Value>, id: Option<Value>) -> Value {
    if let Some(id) = id {
        v.insert("id".into(), id);
    }
    Value::Object(v)
}

fn success(cmd: Option<&str>, id: Option<Value>, result: Value) -> Value {
    let mut m = Map::new();
    m.insert("event".into(), "reply".into());
    m.insert("cmd".into(), cmd.map_or(Value::Null, Value::from));
    m.insert("ok".into(), true.into());
    m.insert("result".into(), result);
    with_id(m, id)
}

fn failure(cmd: Option<&str>, id: Option<Value>, error: &str) -> Value {
    let mut m = Map::new();
    m.insert("event".into(), "reply".into());
    m.insert("cmd".into(), cmd.map_or(Value::Null, Value::from));
    m.insert("ok".into(), false.into());
    m.insert("error".into(), error.into());
    with_id(m, id)
}

fn to_json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

async fn execute(engine: &Engine, cmd: Cmd, name: Option<&str>, id: Option<Value>) -> Value {
    let result: Result<Value, EngineError> = match cmd {
        Cmd::Pair => {
            return match engine.start_pairing() {
                Ok(code) => {
                    let mut m = Map::new();
                    m.insert("event".into(), "pairing_code".into());
                    m.insert("code".into(), code.code.into());
                    m.insert("expires_in_secs".into(), code.expires_in.as_secs().into());
                    with_id(m, id)
                }
                Err(e) => failure(name, id, &e.to_string()),
            };
        }
        Cmd::Status => engine.status().await.map(|s| to_json(&s)),
        Cmd::CancelPairing => Ok(Value::Bool(engine.cancel_pairing())),
        Cmd::UnlockPairing => Ok(Value::Bool(engine.unlock_pairing())),
        Cmd::Unpair => engine.unpair().await.map(Value::Bool),
        Cmd::Scopes => engine.scopes().await.map(|s| to_json(&s)),
        Cmd::AddScope { path, access } => {
            let access = match access {
                AccessArg::Read => Access::Read,
                AccessArg::ReadWrite => Access::ReadWrite,
            };
            engine.add_scope(&path, access).await.map(|s| to_json(&s))
        }
        Cmd::RemoveScope { path } => engine.remove_scope_report(&path).await.map(|r| to_json(&r)),
        Cmd::ScopeRemoval { path } => engine.scope_removal(&path).await.map(|r| to_json(&r)),
        Cmd::Tasks => engine.tasks().await.map(|t| to_json(&t)),
        Cmd::LiveTasks => engine.live_tasks().await.map(|t| to_json(&t)),
        Cmd::Journal { task } => engine.journal(&task).await.map(|j| to_json(&j)),
        Cmd::Undo { task, step } => engine.undo(&task, step).await.map(|r| to_json(&r)),
        Cmd::Approvals => engine.pending_approvals().await.map(|a| to_json(&a)),
        Cmd::Decide {
            task,
            calls,
            call_ids,
            allow,
            remember,
        } => match calls {
            Some(calls) if call_ids.is_none() => engine
                .decide(&task, calls, allow, remember.unwrap_or(Remember::Once))
                .await
                .map(|()| Value::Null),
            _ => Err(EngineError::Refused(
                "decide takes `calls`: a list of {\"call_id\", \"preview\"}, with the `preview` of each call as `approvals` or `approval_pending` showed it. `call_ids` is no longer accepted, because a decision must name the preview the user saw.".into(),
            )),
        },
        Cmd::StopTask { task } => engine.stop_task(&task).await.map(|()| Value::Null),
        Cmd::Mode => engine.mode().await.map(|m| to_json(&m)),
        Cmd::SetMode { mode } => engine.set_mode(mode).await.map(|m| to_json(&m)),
        Cmd::WouldRunWithoutAsking { mode } => {
            engine.would_run_without_asking(mode).await.map(|n| to_json(&n))
        }
        Cmd::SetCommands { path, on } => engine.set_commands(&path, on).await.map(|s| to_json(&s)),
        Cmd::Processes => engine.processes().await.map(|v| to_json(&v)),
        Cmd::ProcessOutput { id, from, max } => engine
            .process_output(&id, from.unwrap_or(1), max.unwrap_or(500))
            .await
            .map(|p| to_json(&p)),
        Cmd::StopProcess { id } => engine.stop_process(&id).await.map(|()| Value::Null),
        Cmd::MoreTime { id, secs } => engine.more_time(&id, secs).await.map(|()| Value::Null),
        Cmd::ToBackground { id } => engine.to_background(&id).await.map(|()| Value::Null),
        Cmd::SetProcessLimit { id, secs } => engine
            .set_process_limit(&id, secs)
            .await
            .map(|()| Value::Null),
        Cmd::ProcessSettings => Ok(to_json(&engine.process_settings())),
        Cmd::SetProcessSettings { settings } => engine
            .set_process_settings(settings)
            .await
            .map(|s| to_json(&s)),
        Cmd::ClearProcessLogs => engine.clear_process_logs().await.map(|n| to_json(&n)),
        Cmd::McpConfig => Ok(to_json(&engine.mcp_config())),
        Cmd::SetMcpConfig { config } => engine.set_mcp_config(config).await.map(|()| Value::Null),
        Cmd::McpServers => Ok(to_json(&engine.mcp_servers())),
        Cmd::ReconnectMcpServer { name } => {
            engine.reconnect_mcp_server(&name).map(|()| Value::Null)
        }
        Cmd::AttachmentSettings => Ok(to_json(&engine.attachment_settings())),
        Cmd::SetAttachmentSettings { settings } => engine
            .set_attachment_settings(settings)
            .await
            .map(|s| to_json(&s)),
        Cmd::Roles => Ok(to_json(&engine.roles())),
        Cmd::SetRoles { roles } => engine.set_roles(roles).await.map(|()| Value::Null),
        Cmd::SetChatRole { chat, role } => engine
            .set_chat_role(&chat, role.as_deref())
            .await
            .map(|n| to_json(&n)),
        Cmd::MyCommands => Ok(to_json(&engine.my_commands())),
        Cmd::SetMyCommands { commands } => engine
            .set_my_commands(commands)
            .await
            .map(|()| Value::Null),
        Cmd::Prompts => Ok(to_json(&engine.prompts())),
        Cmd::SetPrompts { prompts } => engine.set_prompts(prompts).await.map(|()| Value::Null),
        Cmd::Shutdown => Ok(Value::Null),
    };
    match result {
        Ok(v) => success(name, id, v),
        Err(e) => failure(name, id, &e.to_string()),
    }
}

enum Line {
    Text(Vec<u8>),
    TooLong,
}

/// Reads one line of at most `max` bytes. A longer line is read to its end
/// and reported as too long, so a huge line cannot exhaust memory.
async fn next_line<R: AsyncBufRead + Unpin>(
    r: &mut R,
    max: usize,
) -> std::io::Result<Option<Line>> {
    let mut line = Vec::new();
    let mut too_long = false;
    let mut any = false;
    loop {
        let buf = r.fill_buf().await?;
        if buf.is_empty() {
            if !any {
                return Ok(None);
            }
            break;
        }
        any = true;
        let (take, done) = match buf.iter().position(|b| *b == b'\n') {
            Some(i) => (i + 1, true),
            None => (buf.len(), false),
        };
        if !too_long {
            let part = if done { &buf[..take - 1] } else { &buf[..take] };
            if line.len() + part.len() > max {
                too_long = true;
                line = Vec::new();
            } else {
                line.extend_from_slice(part);
            }
        }
        r.consume(take);
        if done {
            break;
        }
    }
    if too_long {
        return Ok(Some(Line::TooLong));
    }
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    Ok(Some(Line::Text(line)))
}

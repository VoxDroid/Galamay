//! `galamayd`: the Galamay engine without the desktop app.
//!
//! Runs the engine on a data folder and exposes its API as newline-delimited
//! JSON: one command per line on stdin, one reply or event per line on
//! stdout. See the crate's README for the command set.

use std::path::PathBuf;
use std::process::ExitCode;

use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, DecidedCall, Engine, EngineConfig, EngineError,
    EngineEvent, McpConfig, ProcessSettings, RecoveryReport, Remember,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader};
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
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    run_on(runtime, args)
}

/// Runs the engine on `runtime`, or says why there is none.
fn run_on(runtime: std::io::Result<tokio::runtime::Runtime>, args: Args) -> ExitCode {
    let rt = match runtime {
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

/// Prints lines on `out` from one place, so replies and events never mix.
fn printer<W>(mut out: W) -> (mpsc::UnboundedSender<Value>, tokio::task::JoinHandle<()>)
where
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
    let handle = tokio::spawn(async move {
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
    let (print, printer_task) = printer(tokio::io::stdout());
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
    let events = engine.subscribe();
    for v in start_events(engine.port(), engine.recovery(), engine.start_warnings()) {
        let _ = print.send(v);
    }
    let forward = tokio::spawn(forward(events, print.clone()));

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

/// What was said before anyone could subscribe to the engine's events.
fn start_events(port: u16, recovery: &RecoveryReport, warnings: &[String]) -> Vec<Value> {
    let listening = EngineEvent::Listening { port };
    let recovered = (!recovery.is_empty()).then(|| EngineEvent::Recovered {
        report: recovery.clone(),
    });
    let warned = warnings.iter().map(|message| EngineEvent::Warning {
        message: message.clone(),
    });
    std::iter::once(listening)
        .chain(recovered)
        .chain(warned)
        .map(|ev| event_value(&ev))
        .collect()
}

/// Passes the engine's events on to the printer until there are no more.
async fn forward(
    mut events: broadcast::Receiver<EngineEvent>,
    print: mpsc::UnboundedSender<Value>,
) {
    loop {
        match events.recv().await {
            Ok(ev) => {
                // Said already, at the start.
                if matches!(ev, EngineEvent::Listening { .. }) {
                    continue;
                }
                let _ = print.send(event_value(&ev));
            }
            Err(broadcast::error::RecvError::Lagged(n)) => {
                let _ = print.send(json!({
                    "event": "warning",
                    "message": format!("{n} events were dropped because stdout was too slow"),
                }));
            }
            Err(broadcast::error::RecvError::Closed) => break,
        }
    }
}

fn event_value(ev: &impl serde::Serialize) -> Value {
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

/// [`to_json`] for a value that is not kept.
fn json_of<T: serde::Serialize>(v: T) -> Value {
    to_json(&v)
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
        Cmd::Status => engine.status().await.map(json_of),
        Cmd::CancelPairing => Ok(Value::Bool(engine.cancel_pairing())),
        Cmd::UnlockPairing => Ok(Value::Bool(engine.unlock_pairing())),
        Cmd::Unpair => engine.unpair().await.map(Value::Bool),
        Cmd::Scopes => engine.scopes().await.map(json_of),
        Cmd::AddScope { path, access } => {
            let access = match access {
                AccessArg::Read => Access::Read,
                AccessArg::ReadWrite => Access::ReadWrite,
            };
            engine.add_scope(&path, access).await.map(json_of)
        }
        Cmd::RemoveScope { path } => engine.remove_scope_report(&path).await.map(json_of),
        Cmd::ScopeRemoval { path } => engine.scope_removal(&path).await.map(json_of),
        Cmd::Tasks => engine.tasks().await.map(json_of),
        Cmd::LiveTasks => engine.live_tasks().await.map(json_of),
        Cmd::Journal { task } => engine.journal(&task).await.map(json_of),
        Cmd::Undo { task, step } => engine.undo(&task, step).await.map(json_of),
        Cmd::Approvals => engine.pending_approvals().await.map(json_of),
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
        Cmd::Mode => engine.mode().await.map(json_of),
        Cmd::SetMode { mode } => engine.set_mode(mode).await.map(json_of),
        Cmd::WouldRunWithoutAsking { mode } => {
            engine.would_run_without_asking(mode).await.map(json_of)
        }
        Cmd::SetCommands { path, on } => engine.set_commands(&path, on).await.map(json_of),
        Cmd::Processes => engine.processes().await.map(json_of),
        Cmd::ProcessOutput { id, from, max } => engine
            .process_output(&id, from.unwrap_or(1), max.unwrap_or(500))
            .await
            .map(json_of),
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
            .map(json_of),
        Cmd::ClearProcessLogs => engine.clear_process_logs().await.map(json_of),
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
            .map(json_of),
        Cmd::Roles => Ok(to_json(&engine.roles())),
        Cmd::SetRoles { roles } => engine.set_roles(roles).await.map(|()| Value::Null),
        Cmd::SetChatRole { chat, role } => engine
            .set_chat_role(&chat, role.as_deref())
            .await
            .map(json_of),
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::collections::HashMap;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use galamay_engine::RecoveredStep;

    use super::*;

    #[test]
    fn without_a_runtime_nothing_is_run_and_the_exit_code_says_so() {
        let args = Args {
            data: PathBuf::from("never-made"),
            port: None,
            full_home_paths: false,
        };
        let code = run_on(Err(std::io::ErrorKind::Other.into()), args);
        assert_eq!(format!("{code:?}"), format!("{:?}", ExitCode::from(1)));
        assert!(!std::path::Path::new("never-made").exists());
    }

    #[test]
    fn what_was_repaired_and_what_was_wrong_are_said_at_the_start() {
        let report = RecoveryReport {
            steps: vec![RecoveredStep {
                task: "t1".into(),
                step: 1,
                tool: "fs.write".into(),
                summary: "Write a.txt".into(),
                status: serde_json::from_value(json!("failed")).unwrap(),
                note: "It was not finished.".into(),
            }],
        };
        let said = start_events(7, &report, &["careful".into()]);
        let names: Vec<_> = said.iter().map(|v| v["event"].clone()).collect();
        assert_eq!(names, ["listening", "recovered", "warning"]);
        assert_eq!(said[1]["report"]["steps"][0]["task"], "t1");
        assert_eq!(said[2]["message"], "careful");
        assert_eq!(start_events(7, &RecoveryReport::default(), &[]).len(), 1);
    }

    #[tokio::test]
    async fn events_are_passed_on_and_lost_ones_are_counted() {
        let (events, rx) = broadcast::channel(2);
        let (print, mut printed) = mpsc::unbounded_channel();
        for message in ["lost", "also lost"] {
            let _ = events.send(EngineEvent::Warning {
                message: message.into(),
            });
        }
        let _ = events.send(EngineEvent::Listening { port: 1 });
        let _ = events.send(EngineEvent::Warning {
            message: "kept".into(),
        });
        drop(events);
        forward(rx, print).await;
        let lagged = printed.recv().await.unwrap();
        assert_eq!(
            lagged["message"],
            "2 events were dropped because stdout was too slow"
        );
        assert_eq!(printed.recv().await.unwrap()["message"], "kept");
        assert_eq!(printed.recv().await, None, "listening is not said twice");
    }

    #[test]
    fn an_event_that_cannot_be_written_as_json_is_said() {
        let odd = HashMap::from([((1, 2), 3)]);
        let v = event_value(&odd);
        assert_eq!(v["event"], "warning");
        assert!(!v["message"].as_str().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_printer_ends_when_nothing_reads_it() {
        let (out, reader) = tokio::io::duplex(8);
        drop(reader);
        let (print, task) = printer(out);
        print.send(json!({"event": "x"})).unwrap();
        // The sender is still open: only the failed write ends the task.
        task.await.unwrap();
        assert!(print.send(json!({})).is_err());
    }

    /// An input that cannot be read.
    struct Broken;

    impl tokio::io::AsyncRead for Broken {
        fn poll_read(
            self: Pin<&mut Self>,
            _: &mut Context<'_>,
            _: &mut tokio::io::ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            Poll::Ready(Err(std::io::ErrorKind::Other.into()))
        }
    }

    #[tokio::test]
    async fn input_that_cannot_be_read_gives_no_line() {
        let mut r = BufReader::new(Broken);
        assert!(next_line(&mut r, 8).await.is_err());
    }

    #[tokio::test]
    async fn a_long_line_read_in_pieces_is_too_long_and_the_next_one_is_read() {
        let input: &[u8] = b"abcdefghijklmnop\nok\r\n";
        let mut r = BufReader::with_capacity(4, input);
        assert!(matches!(
            next_line(&mut r, 5).await,
            Ok(Some(Line::TooLong))
        ));
        assert!(matches!(
            next_line(&mut r, 5).await,
            Ok(Some(Line::Text(t))) if t == b"ok"
        ));
        assert!(matches!(next_line(&mut r, 5).await, Ok(None)));
    }
}

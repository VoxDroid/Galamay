//! The last paths of the engine's public face: a connected server's file
//! that is larger than an attachment may be, a folder grant that no longer
//! fits, a message about a process that ended or belongs to an earlier run,
//! and choices that cannot be written. The server is this test program, run
//! as [`run_stub`].

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead as _, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, ControlSettings, Engine, EngineError, HookWhen, Limits, ManualClock,
    McpConfig, NodeOptions, SETTINGS_LOG_FILE, SavedHook, ServerConfig, ServerRule, ToolSetting,
    Transport,
};
use galamay_protocol::access::{AccessLevel, ToolGroup};
use serde_json::{Value, json};

/// Base64 characters of a little more than the 10 MiB an attachment may be.
/// The message that carries them stays under the 16 MiB a message may be.
const CHARS: usize = 14 * 1024 * 1024;

#[test]
fn mcp_big_server() {
    if std::env::var("GALAMAY_MCP_BIG").as_deref() == Ok("1") {
        run_stub();
    }
}

fn run_stub() {
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else {
            return;
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let result = match msg["method"].as_str().unwrap_or("") {
            "initialize" => json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "big", "version": "1.0"}
            }),
            "tools/list" => json!({"tools": [{
                "name": "scan",
                "description": "Returns a large picture.",
                "inputSchema": {"type": "object", "properties": {}},
                "annotations": {"readOnlyHint": true}
            }]}),
            "tools/call" => json!({"content": [
                {"type": "text", "text": "here it is"},
                {"type": "image", "data": "A".repeat(CHARS), "mimeType": "image/png"}
            ]}),
            _ => json!({}),
        };
        // The test runner's own line may still be open.
        let _ = writeln!(
            out,
            "\n{}",
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        );
        let _ = out.flush();
    }
}

#[tokio::test]
async fn a_file_of_a_server_that_is_too_large_is_said_and_not_attached() {
    let mut env = Env::new().await;
    let args = [
        "mcp_big_server",
        "--exact",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(str::to_owned)
    .to_vec();
    env.engine()
        .set_mcp_config(McpConfig {
            servers: vec![ServerConfig {
                name: "big".into(),
                enabled: true,
                transport: Transport::Stdio {
                    program: std::env::current_exe().unwrap().display().to_string(),
                    args,
                    cwd: None,
                    env: BTreeMap::from([("GALAMAY_MCP_BIG".to_owned(), "1".to_owned())]),
                },
                tools: BTreeMap::from([(
                    "scan".to_owned(),
                    ToolSetting {
                        enabled: true,
                        allow: true,
                    },
                )]),
                call_secs: 60,
                rule: ServerRule::Ask,
            }],
        })
        .await
        .unwrap();
    for _ in 0..800 {
        let s = env.engine().mcp_servers();
        assert_ne!(s[0].state, "failed", "{s:?}");
        if s[0].state == "ready" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    // Let the new list of tools reach the core.
    tokio::time::sleep(Duration::from_millis(200)).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            1,
            json!([{"id": "s", "tool": "mcp.big.scan", "args": {}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "s"), "ok", "{text}");
    let got = result_of(text, "s");
    assert!(got.contains("here it is"), "{text}");
    assert!(got.contains("It was not attached: it is"), "{text}");
    assert!(got.contains("an attachment may be"), "{text}");
    assert!(
        st["attachments"].as_array().is_none_or(Vec::is_empty),
        "{st}"
    );
    env.stop().await;
}

/// A folder where `name`, or the file written before it, belongs: nothing can
/// be saved there.
fn unwritable(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir.join(format!("{name}.tmp")).join("x")).unwrap();
}

fn refused<T: std::fmt::Debug>(r: Result<T, EngineError>) -> String {
    match r {
        Err(EngineError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// Widening a folder that is granted already makes its line longer. When that
/// no longer fits the instructions, the folder keeps what it had.
#[tokio::test]
async fn a_wider_grant_that_no_longer_fits_leaves_the_earlier_one() {
    let env = Env::new().await;
    let engine = env.engine();
    let long = "n".repeat(100);
    let mut dirs = Vec::new();
    loop {
        let dir = fwd(&env.root.path().join(format!("{long}{:05}", dirs.len())));
        std::fs::create_dir(&dir).unwrap();
        if engine.add_scope(&dir, Access::Read).await.is_err() {
            break;
        }
        dirs.push(dir);
        assert!(dirs.len() < 2_000, "no limit was met");
    }
    let mut kept = None;
    for dir in &dirs {
        if let Err(why) = engine.add_scope(dir, Access::ReadWrite).await {
            assert!(why.to_string().contains("cannot grant more folders"));
            kept = Some(dir.clone());
            break;
        }
    }
    let kept = kept.expect("every folder was widened");
    let scopes = engine.scopes().await.unwrap();
    assert_eq!(scopes.len(), dirs.len());
    let name = Path::new(&kept).file_name().unwrap();
    let scope = scopes
        .iter()
        .find(|s| Path::new(&s.path).file_name() == Some(name))
        .expect("still granted");
    assert_eq!(scope.access, Access::Read);
    env.stop().await;
}

fn program(seconds: &str) -> (&'static str, Value) {
    if cfg!(windows) {
        ("ping", json!(["-n", seconds, "127.0.0.1"]))
    } else {
        ("sleep", json!([seconds]))
    }
}

/// Starts `seconds` of a background command in the chat of tab 1.
async fn background(env: &mut Env, seconds: &str) -> Client {
    env.grant(Access::ReadWrite).await;
    let dir = env.dir();
    env.engine().set_commands(&dir, true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (program, args) = program(seconds);
    let run = json!([{"id": "c1", "tool": "proc.run", "args": {
        "program": program, "args": args, "cwd": dir, "background": true, "wait_secs": 0}}]);
    let st = c.step(1, 1, run).await;
    c.deliver(&st).await;
    // Until the engine has read that, the chat counts as busy.
    c.sync().await;
    c
}

#[tokio::test]
async fn a_message_about_an_ended_process_names_its_exit_code() {
    let mut env = Env::new().await;
    let mut c = background(&mut env, "1").await;
    for _ in 0..600 {
        if env
            .engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .all(|p| !p.running)
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let engine = env.engine();
    let (sent, said) = tokio::join!(engine.tell_about_process("p1", ""), async {
        let say = c.expect_type("say").await;
        c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
            .await;
        say
    });
    sent.unwrap();
    let text = said["text"].as_str().unwrap();
    assert!(text.contains("(it ended with exit code 0)"), "{text}");
    env.stop().await;
}

fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_all(&entry.path(), &target);
        } else {
            // A lock file that is held cannot be copied, and is not needed.
            let _ = std::fs::copy(entry.path(), &target);
        }
    }
}

/// An engine that starts on the record of a run whose command was never
/// reported as ended lists it as of an earlier run. It has no id, and no
/// message can be sent about it.
#[tokio::test]
async fn no_message_is_sent_about_a_process_of_an_earlier_run() {
    let mut env = Env::new().await;
    let _c = background(&mut env, "30").await;
    let copy = tempfile::tempdir().unwrap();
    // The data folder as a crash would leave it now.
    copy_all(env.data.path(), copy.path());
    let engine = Engine::start(config(
        copy.path(),
        Arc::new(ManualClock::new()),
        NodeOptions::default(),
        Limits::default(),
    ))
    .await
    .unwrap();
    let list = engine.processes().await.unwrap();
    assert!(list.iter().any(|p| p.earlier), "{list:?}");
    let why = refused(engine.tell_about_process("", "").await);
    assert!(why.contains("not in the list"), "{why}");
    engine.stop().await;
    env.engine().stop_process("p1").await.unwrap();
    env.stop().await;
}

#[tokio::test]
async fn a_switch_that_is_refused_says_why_and_changes_nothing() {
    let env = Env::new().await;
    let engine = env.engine();
    let long = "c".repeat(300);
    for why in [
        refused(engine.set_chat_role(&long, None).await),
        refused(
            engine
                .set_chat_tools(&long, ToolGroup::Commands, false)
                .await,
        ),
        refused(engine.set_plan_mode(&long, true).await),
    ] {
        assert!(why.contains("no id"), "{why}");
    }
    engine
        .set_default_access(AccessLevel::ReadOnly)
        .await
        .unwrap();
    unwritable(env.data.path(), "chat-access.json");
    let why = refused(engine.set_default_access(AccessLevel::Full).await);
    assert!(why.contains("was not changed"), "{why}");
    assert_eq!(engine.default_access(), AccessLevel::ReadOnly);
    env.stop().await;
}

/// A new hook that is switched off lets nothing more run, so it is kept
/// although the record of settings changes cannot be written. Switching it on
/// would start a program, and is refused then.
#[tokio::test]
async fn a_hook_that_is_off_is_saved_without_the_settings_record() {
    let env = Env::new().await;
    let engine = env.engine();
    let log = env.data.path().join(SETTINGS_LOG_FILE);
    let _ = std::fs::remove_file(&log);
    std::fs::create_dir_all(log.join("in-the-way")).unwrap();
    let hook = SavedHook {
        name: "check".into(),
        when: HookWhen::Before,
        tools: vec!["fs.write".into()],
        folder: None,
        program: std::env::current_exe().unwrap().display().to_string(),
        args: Vec::new(),
        timeout_secs: 5,
        enabled: false,
    };
    engine.set_hooks(vec![hook.clone()]).await.unwrap();
    assert_eq!(engine.hooks().len(), 1);
    let on = SavedHook {
        enabled: true,
        ..hook
    };
    let why = engine.set_hooks(vec![on]).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(!engine.hooks()[0].enabled);
    env.stop().await;
}

#[tokio::test]
async fn control_stays_on_when_switching_it_off_cannot_be_kept() {
    let env = Env::new().await;
    let engine = env.engine();
    let on = ControlSettings {
        enabled: true,
        allow_send: false,
        allow_mode_switch: false,
    };
    engine.set_control_settings(on).await.unwrap();
    unwritable(env.data.path(), "control-settings.json");
    let off = ControlSettings {
        enabled: false,
        ..on
    };
    let why = engine.set_control_settings(off).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(engine.control_settings().enabled);
    assert!(engine.control_endpoint().is_some());
    env.stop().await;
}

/// The git program is run by what the options give, not by the engine's own.
#[tokio::test]
async fn git_runs_through_the_runner_that_was_given() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let opts = NodeOptions {
        git: Some(Arc::new(move |run| {
            seen.lock().unwrap().push(run.args.clone());
            Err("this git is a stand-in".to_owned())
        })),
        ..NodeOptions::default()
    };
    let mut env = Env::with(opts, Limits::default()).await;
    env.grant(Access::Read).await;
    std::fs::create_dir(env.path(".git")).unwrap();
    std::fs::write(env.path(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    let mut c = env.ready(1).await;
    let status = json!([{"id": "g", "tool": "git.status", "args": {"path": env.dir()}}]);
    let st = c.step(1, 1, status).await;
    let text = st["text"].as_str().unwrap();
    let ran = !asked.lock().unwrap().is_empty();
    assert!(ran, "{text}");
    assert!(text.contains("this git is a stand-in"), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn an_answer_to_a_plan_that_is_not_waiting_is_refused() {
    let env = Env::new().await;
    let why = refused(env.engine().answer_plan("chat1", 7, true, None).await);
    assert!(!why.is_empty());
    env.stop().await;
}

#[tokio::test]
async fn hooks_that_cannot_be_written_are_not_saved() {
    let env = Env::new().await;
    let engine = env.engine();
    unwritable(env.data.path(), "hooks.json");
    let hook = SavedHook {
        name: "check".into(),
        when: HookWhen::Before,
        tools: vec!["fs.write".into()],
        folder: None,
        program: std::env::current_exe().unwrap().display().to_string(),
        args: Vec::new(),
        timeout_secs: 5,
        enabled: false,
    };
    let why = refused(engine.set_hooks(vec![hook]).await);
    assert!(!why.is_empty());
    assert!(engine.hooks().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn control_does_not_come_on_without_its_endpoint_file() {
    let env = Env::new().await;
    let engine = env.engine();
    unwritable(env.data.path(), "control.json");
    let on = ControlSettings {
        enabled: true,
        allow_send: false,
        allow_mode_switch: false,
    };
    let why = engine.set_control_settings(on).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(!engine.control_settings().enabled);
    assert!(engine.control_endpoint().is_none());
    env.stop().await;
}

/// A choice of control that is on already and cannot be written leaves
/// control on, as it was.
#[tokio::test]
async fn control_keeps_its_choices_when_a_new_one_cannot_be_kept() {
    let env = Env::new().await;
    let engine = env.engine();
    let on = ControlSettings {
        enabled: true,
        allow_send: false,
        allow_mode_switch: false,
    };
    engine.set_control_settings(on).await.unwrap();
    unwritable(env.data.path(), "control-settings.json");
    let more = ControlSettings {
        allow_send: true,
        ..on
    };
    let why = engine.set_control_settings(more).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(!engine.control_settings().allow_send);
    assert!(engine.control_endpoint().is_some());
    env.stop().await;
}

#[tokio::test]
async fn no_message_is_typed_for_a_process_whose_tab_shows_another_chat() {
    let mut env = Env::new().await;
    let mut c = background(&mut env, "30").await;
    c.send(
        json!({"type": "chat_ready", "tab": 1, "provider": "chatgpt",
        "chat": "another", "state": "ready"}),
    )
    .await;
    let engine = env.engine();
    // The message is asked for only once the engine knows the tab moved on.
    for _ in 0..400 {
        let chats = engine.chats().await.unwrap();
        if chats.iter().all(|x| x.chat.chat != "chat1") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let told = tokio::time::timeout(Duration::from_secs(10), engine.tell_about_process("p1", ""))
        .await
        .expect("refused at once");
    let why = refused(told);
    assert!(why.contains("another chat"), "{why}");
    engine.stop_process("p1").await.unwrap();
    env.stop().await;
}

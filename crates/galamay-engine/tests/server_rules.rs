//! The rule the user sets for a whole tool server (section 6, "Server
//! rules"): Allow runs its tools in Auto mode only, Ask asks for every call,
//! Block starts nothing, offers nothing and refuses every call. The server
//! is this test program, run as [`run_stub`].

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead as _, Write as _};
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, McpConfig, ServerConfig, ServerRule, ToolSetting, Transport,
};
use serde_json::{Value, json};

#[test]
fn rules_stub_server() {
    if std::env::var("GALAMAY_RULES_STUB").as_deref() == Ok("1") {
        run_stub();
    }
}

fn run_stub() {
    let mut out = std::io::stdout();
    // The test harness has written "test name ... " without a line end;
    // this line gives it one, so the first answer stands on its own line.
    let _ = writeln!(out, "stub server starting");
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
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
                "serverInfo": {"name": "stub", "version": "1.0"}
            }),
            "tools/list" => json!({"tools": [{
                "name": "echo",
                "description": "Echoes.",
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}, "required": ["text"]}
            }]}),
            "tools/call" => {
                let text = msg["params"]["arguments"]["text"].as_str().unwrap_or("");
                json!({"content": [{"type": "text", "text": format!("echo: {text}")}]})
            }
            _ => json!({}),
        };
        let _ = writeln!(
            out,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "result": result})
        );
        let _ = out.flush();
    }
}

fn config(rule: ServerRule, allow_tool: bool) -> McpConfig {
    let exe = std::env::current_exe().unwrap();
    McpConfig {
        servers: vec![ServerConfig {
            name: "stub".into(),
            enabled: true,
            transport: Transport::Stdio {
                program: exe.to_string_lossy().into_owned(),
                args: [
                    "rules_stub_server",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ]
                .map(str::to_owned)
                .to_vec(),
                cwd: None,
                env: BTreeMap::from([("GALAMAY_RULES_STUB".to_owned(), "1".to_owned())]),
            },
            tools: BTreeMap::from([(
                "echo".to_owned(),
                ToolSetting {
                    enabled: true,
                    allow: allow_tool,
                },
            )]),
            call_secs: 20,
            rule,
        }],
    }
}

async fn set(env: &Env, rule: ServerRule, allow_tool: bool, state: &str) {
    env.engine()
        .set_mcp_config(config(rule, allow_tool))
        .await
        .unwrap();
    for _ in 0..1200 {
        let s = env.engine().mcp_servers();
        if s[0].state == state {
            assert_eq!(s[0].rule, rule);
            tokio::time::sleep(Duration::from_millis(150)).await;
            return;
        }
        assert_ne!(s[0].state, "failed", "{s:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!(
        "the server did not reach {state}: {:?}",
        env.engine().mcp_servers()
    );
}

fn call(id: &str) -> Value {
    json!({"id": id, "tool": "mcp.stub.echo", "args": {"text": "hi"}})
}

/// Whether a call asks in the given mode: true when an approval came, false
/// when it ran (and then its result is returned).
async fn asks(c: &mut Client, env: &Env, mode: ApprovalMode, turn: u64) -> bool {
    env.engine().set_mode(mode).await.unwrap();
    c.calls(1, turn, json!([call("e")])).await;
    let seen = c
        .expect("approval or results", |v| {
            v["type"] == "approval" || v["type"] == "send_text"
        })
        .await;
    if seen["type"] == "approval" {
        let task = seen["task"].as_str().unwrap().to_owned();
        c.decide(&task, &["e"], false, "once").await;
        let st = c.send_text(1).await;
        c.deliver(&st).await;
        true
    } else {
        c.deliver(&seen).await;
        assert!(result_of(seen["text"].as_str().unwrap(), "e").contains("echo: hi"));
        false
    }
}

#[tokio::test]
async fn ask_asks_in_every_mode_but_bypass_and_is_the_default() {
    assert_eq!(ServerRule::default(), ServerRule::Ask);
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    set(&env, ServerRule::Ask, false, "ready").await;
    let mut c = env.ready(1).await;
    assert!(asks(&mut c, &env, ApprovalMode::Manual, 1).await);
    assert!(asks(&mut c, &env, ApprovalMode::AcceptEdits, 2).await);
    assert!(asks(&mut c, &env, ApprovalMode::Auto, 3).await);
    env.stop().await;
}

#[tokio::test]
async fn allow_runs_in_auto_mode_only() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    set(&env, ServerRule::Allow, false, "ready").await;
    let mut c = env.ready(1).await;
    assert!(asks(&mut c, &env, ApprovalMode::Manual, 1).await);
    assert!(asks(&mut c, &env, ApprovalMode::AcceptEdits, 2).await);
    assert!(!asks(&mut c, &env, ApprovalMode::Auto, 3).await);
    // A tool the user switched off inside an allowed server stays off.
    let mut cfg = config(ServerRule::Allow, false);
    cfg.servers[0].tools.get_mut("echo").unwrap().enabled = false;
    env.engine().set_mcp_config(cfg).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let st = c.step(1, 4, json!([call("e")])).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "e"), "blocked");
    env.stop().await;
}

#[tokio::test]
async fn block_starts_nothing_offers_nothing_and_refuses_every_call() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    // Even a tool the user allowed one by one cannot run in a blocked server.
    set(&env, ServerRule::Block, true, "blocked").await;
    let s = env.engine().mcp_servers();
    assert!(s[0].tools.is_empty(), "{s:?}");
    let mut c = env.session().await;
    let ins = c.chat_ready(1).await;
    assert!(!ins["text"].as_str().unwrap().contains("mcp.stub"), "{ins}");
    for (turn, mode) in [
        (1, ApprovalMode::Manual),
        (2, ApprovalMode::Auto),
        (3, ApprovalMode::Bypass),
    ] {
        env.engine().set_mode(mode).await.unwrap();
        let st = c.step(1, turn, json!([call("e")])).await;
        assert_eq!(
            status_of(st["text"].as_str().unwrap(), "e"),
            "blocked",
            "{mode:?}"
        );
    }
    // Lifting the block starts the server again and offers its tools.
    set(&env, ServerRule::Ask, false, "ready").await;
    assert_eq!(env.engine().mcp_servers()[0].tools.len(), 1);
    // And blocking it again takes them away.
    set(&env, ServerRule::Block, false, "blocked").await;
    assert!(env.engine().mcp_servers()[0].tools.is_empty());
    env.stop().await;
}

#[tokio::test]
async fn every_change_of_a_rule_is_recorded_and_a_new_server_is_not_a_change() {
    let env = Env::new().await;
    set(&env, ServerRule::Ask, false, "ready").await;
    let log = |env: &Env| {
        std::fs::read_to_string(env.data.path().join("settings-log.jsonl")).unwrap_or_default()
    };
    assert!(log(&env).is_empty());
    set(&env, ServerRule::Allow, false, "ready").await;
    set(&env, ServerRule::Block, false, "blocked").await;
    let text = log(&env);
    assert!(
        text.contains("tool server stub was set to allow (it was ask)"),
        "{text}"
    );
    assert!(
        text.contains("tool server stub was set to block (it was allow)"),
        "{text}"
    );
    env.stop().await;
}

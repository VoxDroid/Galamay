//! Connected servers (section 6, "Connected servers"): an MCP server over
//! standard input and output, its tools in the instruction block, a call
//! that asks every time unless the user allowed the tool, files attached,
//! server requests refused, a changed tool list sent again, and a stop.
//! The server is this test program, run as [`run_stub`].

#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, McpConfig, ServerConfig, ToolSetting, Transport,
};
use serde_json::{Value, json};

/// The stub server is this test program itself, started with
/// `GALAMAY_MCP_STUB=1` to run only [`mcp_stub_server`].
fn stub() -> (String, Vec<String>, BTreeMap<String, String>) {
    let exe = std::env::current_exe().unwrap();
    let args = [
        "mcp_stub_server",
        "--exact",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(str::to_owned)
    .to_vec();
    let env = BTreeMap::from([("GALAMAY_MCP_STUB".to_owned(), "1".to_owned())]);
    (exe.to_string_lossy().into_owned(), args, env)
}

/// Runs the stub server when started as one; otherwise does nothing.
#[test]
fn mcp_stub_server() {
    if std::env::var("GALAMAY_MCP_STUB").as_deref() == Ok("1") {
        run_stub();
    }
}

async fn connect(env: &Env, allow_echo: bool) {
    let mut tools = BTreeMap::new();
    tools.insert(
        "echo".to_owned(),
        ToolSetting {
            enabled: true,
            allow: allow_echo,
        },
    );
    tools.insert(
        "fail".to_owned(),
        ToolSetting {
            enabled: false,
            allow: false,
        },
    );
    env.engine()
        .set_mcp_config(McpConfig {
            servers: vec![ServerConfig {
                name: "stub".into(),
                enabled: true,
                transport: Transport::Stdio {
                    program: stub().0,
                    args: stub().1,
                    cwd: None,
                    env: stub().2,
                },
                tools,
                call_secs: 20,
            }],
        })
        .await
        .unwrap();
    for _ in 0..400 {
        let s = env.engine().mcp_servers();
        if s[0].state == "ready" {
            assert_eq!(s[0].server_name, "stub");
            // Both pages were read.
            assert!(s[0].tools.iter().any(|t| t.name == "slow"), "{s:?}");
            // Let the new instruction block reach the core.
            tokio::time::sleep(Duration::from_millis(100)).await;
            return;
        }
        assert_ne!(s[0].state, "failed", "{s:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the stub server did not become ready");
}

fn call(id: &str, tool: &str, args: serde_json::Value) -> serde_json::Value {
    json!({"id": id, "tool": tool, "args": args})
}

#[tokio::test]
async fn a_server_tool_asks_every_time_and_its_answer_comes_back() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, false).await;
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let mut c = env.session().await;
    let ins = c.chat_ready(1).await;
    let text = ins["text"].as_str().unwrap();
    assert!(
        text.contains("- mcp.stub.echo(text: string): The stub's echo tool."),
        "{text}"
    );
    assert!(text.contains("tools.list(server: string"), "{text}");
    assert!(text.contains("not from Galamay"), "{text}");
    // A tool the user switched off is not listed.
    assert!(!text.contains("mcp.stub.fail"), "{text}");

    c.calls(
        1,
        1,
        json!([call("e", "mcp.stub.echo", json!({"text": "hi"}))]),
    )
    .await;
    let ap = c.approval(1).await;
    let p = &ap["calls"][0];
    assert_eq!(p["risk"], "external", "{ap}");
    assert_eq!(p["reversible"], false);
    assert_eq!(p["effects"], json!([{"op": "call", "path": "stub/echo"}]));
    assert_eq!(p["external"]["server"], "stub");
    assert_eq!(p["external"]["tool"], "echo");
    assert_eq!(p["external"]["read_only"], true);
    assert!(
        p["external"]["arguments"]
            .as_str()
            .unwrap()
            .contains("\"hi\"")
    );
    let task = ap["task"].as_str().unwrap().to_owned();
    // Never for the rest of the task.
    c.decide(&task, &["e"], true, "task").await;
    c.error("bad_message").await;
    c.decide(&task, &["e"], true, "once").await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "e"), "ok", "{text}");
    assert!(result_of(text, "e").contains("echo: hi"), "{text}");
    c.deliver(&st).await;

    // Undo cannot take a server call back.
    let id = c.send(json!({"type": "undo", "task": task})).await;
    let report = c
        .expect("undo_report", |v| {
            v["type"] == "undo_report" && v["re"] == id.as_str()
        })
        .await;
    assert!(
        report["failed"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("cannot be undone"),
        "{report}"
    );
    env.stop().await;
}

#[tokio::test]
async fn allowed_tools_run_and_files_requests_and_names_are_handled() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, true).await;
    let mut c = env.ready(1).await;
    // Allowed in the settings: no approval, even in Manual.
    let st = c
        .step(
            1,
            1,
            json!([call("e", "mcp.stub.echo", json!({"text": "x"}))]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "e"), "ok", "{text}");

    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let st = c
        .step(
            1,
            2,
            json!([
                call("s", "mcp.stub.shot", json!({})),
                call("a", "mcp.stub.ask", json!({})),
                call("r", "mcp.stub.refused", json!({})),
                call("l", "tools.list", json!({"server": "stub"})),
                call("t", "mcp.stub.echp", json!({})),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "s"), "ok", "{text}");
    assert!(
        result_of(text, "s").contains("attached to this message as stub-shot-"),
        "{text}"
    );
    assert!(
        result_of(text, "t").contains("Did you mean mcp.stub.echo"),
        "{text}"
    );
    assert!(result_of(text, "l").contains("mcp.stub.slow"), "{text}");
    assert!(result_of(text, "r").contains("refused: true"), "{text}");
    let files = st["attachments"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{st}");
    assert_eq!(files[0]["mime"], "image/png");
    let task = st["task"].as_str().unwrap().to_owned();
    let id = c
        .send(json!({"type": "get_attachment", "task": task, "attachment": files[0]["id"], "offset": 0}))
        .await;
    let part = c
        .expect("attachment_part", |v| {
            v["type"] == "attachment_part" && v["re"] == id.as_str()
        })
        .await;
    assert_eq!(part["data"], "iVBORw0KGgoAAAANSUhEUg==");
    assert_eq!(part["last"], true);
    let id = c
        .send(json!({"type": "get_attachment", "task": task, "attachment": "a99", "offset": 0}))
        .await;
    c.expect("unknown", |v| {
        v["type"] == "error" && v["re"] == id.as_str() && v["code"] == "unknown_attachment"
    })
    .await;

    // A tool the user switched off cannot be called.
    let st = c
        .step(1, 3, json!([call("f", "mcp.stub.fail", json!({}))]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "f"), "blocked", "{text}");

    // With attachments off, the file is named but not sent.
    env.engine()
        .set_attachment_settings(AttachmentSettings {
            long_results_as_file: false,
            ai_attachments: false,
        })
        .await
        .unwrap();
    c.expect("settings off", |v| {
        v["type"] == "settings" && v["ai_attachments"] == false
    })
    .await;
    let st = c
        .step(1, 4, json!([call("s", "mcp.stub.shot", json!({}))]))
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(
        result_of(text, "s").contains("It was not attached"),
        "{text}"
    );
    assert!(st.get("attachments").is_none(), "{st}");
    env.stop().await;
}

#[tokio::test]
async fn a_changed_tool_list_is_read_again_and_a_stop_ends_a_slow_call() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, false).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.step(1, 1, json!([call("g", "mcp.stub.grow", json!({}))]))
        .await;
    c.expect("new instructions", |v| {
        v["type"] == "instructions" && v["text"].as_str().unwrap().contains("mcp.stub.extra")
    })
    .await;

    c.calls(1, 2, json!([call("w", "mcp.stub.slow", json!({}))]))
        .await;
    let running = c.card("w", "running").await;
    let task = running["id"]
        .as_str()
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    let started = std::time::Instant::now();
    c.send(json!({"type": "stop", "task": task})).await;
    c.task_state("stopped").await;
    assert!(started.elapsed() < Duration::from_secs(10));
    env.stop().await;
}

// The stub server: a small MCP server over standard input and output with
// tools that show how Galamay handles answers, files, server requests,
// paging and a changing tool list.

use std::io::{BufRead, Write};

fn send(out: &mut impl Write, v: &Value) {
    let _ = writeln!(out, "{v}");
    let _ = out.flush();
}

fn tool(name: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name,
        "description": format!("The stub's {name} tool."),
        "inputSchema": {"type": "object", "properties": props, "required": required},
        "annotations": {"readOnlyHint": read_only}
    })
}

fn run_stub() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let mut grown = false;
    let mut refused = false;
    // Some servers print a line that is not JSON first.
    let _ = writeln!(out, "stub server starting");
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            return;
        };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // The answer to the stub's own request.
        if msg.get("method").is_none() {
            if msg["id"] == "s1" && msg["error"]["code"] == -32601 {
                refused = true;
            }
            continue;
        }
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let method = msg["method"].as_str().unwrap_or("");
        let result = match method {
            "initialize" => json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {"listChanged": true}},
                "serverInfo": {"name": "stub", "version": "1.0"}
            }),
            "tools/list" => {
                if msg["params"]["cursor"] == "p2" {
                    let mut tools = vec![tool("slow", json!({}), &[], true)];
                    if grown {
                        tools.push(tool("extra", json!({}), &[], true));
                    }
                    json!({"tools": tools})
                } else {
                    json!({
                        "tools": [
                            tool("echo", json!({"text": {"type": "string"}}), &["text"], true),
                            tool("shot", json!({}), &[], true),
                            tool("ask", json!({}), &[], false),
                            tool("grow", json!({}), &[], false),
                            tool("fail", json!({}), &[], false),
                            tool("refused", json!({}), &[], true),
                        ],
                        "nextCursor": "p2"
                    })
                }
            }
            "tools/call" => {
                let args = &msg["params"]["arguments"];
                match msg["params"]["name"].as_str().unwrap_or("") {
                    "echo" => {
                        json!({"content": [{"type": "text", "text": format!("echo: {}", args["text"].as_str().unwrap_or(""))}]})
                    }
                    "shot" => json!({"content": [
                        {"type": "text", "text": "a picture"},
                        {"type": "image", "data": "iVBORw0KGgoAAAANSUhEUg==", "mimeType": "image/png"}
                    ]}),
                    "ask" => {
                        send(
                            &mut out,
                            &json!({"jsonrpc": "2.0", "id": "s1", "method": "sampling/createMessage", "params": {}}),
                        );
                        json!({"content": [{"type": "text", "text": "asked"}]})
                    }
                    "refused" => {
                        json!({"content": [{"type": "text", "text": format!("refused: {refused}")}]})
                    }
                    "grow" => {
                        grown = true;
                        send(
                            &mut out,
                            &json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"}),
                        );
                        json!({"content": [{"type": "text", "text": "grown"}]})
                    }
                    "fail" => {
                        json!({"isError": true, "content": [{"type": "text", "text": "it broke"}]})
                    }
                    "slow" => {
                        std::thread::sleep(std::time::Duration::from_secs(30));
                        json!({"content": [{"type": "text", "text": "late"}]})
                    }
                    _ => {
                        send(
                            &mut out,
                            &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32602, "message": "no such tool"}}),
                        );
                        continue;
                    }
                }
            }
            "ping" => json!({}),
            _ => {
                send(
                    &mut out,
                    &json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "not found"}}),
                );
                continue;
            }
        };
        send(
            &mut out,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}),
        );
    }
}

//! Connected servers (section 6, "Connected servers"): an MCP server over
//! standard input and output, its tools in the instruction block, a call
//! that asks every time unless the user allowed the tool, files attached,
//! server requests refused, a changed tool list sent again, and a stop.
//! The server is this test program, run as [`run_stub`].

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, McpConfig, ServerConfig, ServerRule, ToolSetting,
    Transport,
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
                rule: ServerRule::Ask,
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
    assert!(text.contains("tools.list(server, offset?)"), "{text}");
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

    // The server's resources are tools too; it has no prompts, so no tools
    // for them.
    let st = c
        .step(
            1,
            3,
            json!([
                call("i", "mcp.stub.resources.list", json!({})),
                call("n", "mcp.stub.resources.read", json!({"uri": "note://1"})),
                call("p", "mcp.stub.prompts.list", json!({})),
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert!(result_of(text, "i").contains("note://1 | One"), "{text}");
    assert!(result_of(text, "n").contains("the first note"), "{text}");
    assert_eq!(status_of(text, "p"), "blocked", "{text}");

    // A tool the user switched off cannot be called.
    let st = c
        .step(1, 4, json!([call("f", "mcp.stub.fail", json!({}))]))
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
        .step(1, 5, json!([call("s", "mcp.stub.shot", json!({}))]))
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

#[tokio::test]
async fn a_message_during_a_long_call_pauses_nothing_and_the_results_follow() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, true).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(1, 1, json!([call("r", "mcp.stub.render", json!({}))]))
        .await;
    let running = c.card("r", "running").await;
    assert!(running["started_at"].as_i64().unwrap() > 0, "{running}");
    c.expect("activity", |v| {
        v["type"] == "task_state"
            && v["activity"]["kind"] == "running"
            && v["activity"]["text"]
                .as_str()
                .unwrap()
                .starts_with("Running call 1 of 1: ")
    })
    .await;
    // The time limit, then the server's progress, on the card.
    let limit = c
        .expect("limit", |v| {
            v["type"] == "cards" && v["cards"][0]["ends_at"].is_i64()
        })
        .await;
    assert!(
        limit["cards"][0]["ends_at"].as_i64().unwrap() > running["started_at"].as_i64().unwrap()
    );
    let p = c
        .expect("progress", |v| {
            v["type"] == "cards" && v["cards"][0]["progress"]["done"].is_u64()
        })
        .await;
    assert_eq!(p["cards"][0]["progress"]["total"], 4, "{p}");
    assert!(
        p["cards"][0]["progress"]["message"]
            .as_str()
            .unwrap()
            .starts_with("frame")
    );

    // The user speaks while it renders; the AI answers the user without a
    // call, then with a call: nothing ends or pauses, the render is not
    // interrupted, and the later call runs next.
    c.user(1, "Is it done yet?").await;
    c.reply(1, 2, "Still rendering, one moment.").await;
    c.calls(
        1,
        3,
        json!([call("e", "mcp.stub.echo", json!({"text": "after"}))]),
    )
    .await;
    c.calls(
        1,
        4,
        json!([call("e2", "mcp.stub.echo", json!({"text": "dropped"}))]),
    )
    .await;
    let st = c.send_text(1).await;
    let text = st["text"].as_str().unwrap();
    assert!(
        text.contains("Results of the calls you made before the user's last message:"),
        "{text}"
    );
    assert_eq!(status_of(text, "r"), "ok", "{text}");
    assert!(result_of(text, "r").contains("rendered"), "{text}");
    assert!(result_of(text, "e").contains("echo: after"), "{text}");
    assert!(text.contains("(e2) did not run"), "{text}");
    c.deliver(&st).await;
    env.stop().await;
}

#[tokio::test]
async fn the_user_can_stop_one_server_call_and_the_task_goes_on() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, true).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    c.calls(1, 1, json!([call("w", "mcp.stub.slow", json!({}))]))
        .await;
    let running = c.card("w", "running").await;
    let task = running["id"]
        .as_str()
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .to_owned();
    // A window that opens now reads the running card with its start time.
    let cards = env.engine().task_cards(&task).await.unwrap();
    let card = cards.iter().find(|c| c.call_id == "w").unwrap();
    assert_eq!(card.status, galamay_engine::CardStatus::Running);
    assert!(card.started_at.is_some());
    assert_eq!(card.started_at, running["started_at"].as_i64());
    assert!(env.engine().task_cards("t-none").await.is_err());
    let started = std::time::Instant::now();
    c.send(json!({"type": "stop_call", "task": task, "call_id": "nope"}))
        .await;
    c.error("not_waiting").await;
    c.send(json!({"type": "stop_call", "task": "t-none", "call_id": "w"}))
        .await;
    c.error("unknown_task").await;
    c.send(json!({"type": "stop_call", "task": task, "call_id": "w"}))
        .await;
    let st = c.send_text(1).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    let text = st["text"].as_str().unwrap();
    assert!(
        result_of(text, "w").contains("Stopped by the user"),
        "{text}"
    );
    c.deliver(&st).await;
    // (The stub still sleeps through the stopped call, so the next step
    // uses a built-in tool.)
    let st = c
        .step(
            1,
            2,
            json!([call("l", "fs.list", json!({"path": env.dir()}))]),
        )
        .await;
    assert_eq!(st["task"], task.as_str());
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
                "capabilities": {"tools": {"listChanged": true}, "resources": {}, "prompts": {}},
                "serverInfo": {"name": "stub", "version": "1.0"}
            }),
            "tools/list" => {
                if msg["params"]["cursor"] == "p2" {
                    let mut tools = vec![
                        tool("slow", json!({}), &[], true),
                        tool("render", json!({}), &[], true),
                    ];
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
                    "render" => {
                        let token = msg["params"]["_meta"]["progressToken"].clone();
                        for (done, word) in [(1, "frame 1"), (3, "frame 3")] {
                            send(
                                &mut out,
                                &json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": token, "progress": done, "total": 4, "message": word}}),
                            );
                            std::thread::sleep(std::time::Duration::from_millis(1500));
                        }
                        json!({"content": [{"type": "text", "text": "rendered"}]})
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
            "resources/list" => json!({"resources": [{"uri": "note://1", "name": "One"}]}),
            "resources/read" => {
                assert_eq!(msg["params"]["uri"], "note://1");
                json!({"contents": [{"uri": "note://1", "mimeType": "text/plain", "text": "the first note"}]})
            }
            "prompts/list" => json!({"prompts": []}),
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

#[cfg(windows)]
/// The visible top-level windows of the whole machine, one line each.
fn visible_windows() -> std::collections::BTreeSet<String> {
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-Process | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { \"$($_.Id) $($_.ProcessName) [$($_.MainWindowTitle)]\" }",
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Starts the user's own `uvx mcp-for-blender` through the engine's real
/// server start, from a copy of this test program that has no console (as
/// the desktop app has none), and compares the machine's visible windows
/// before and while it runs. Run by hand:
/// `cargo test -p galamay-engine --test servers -- --ignored --nocapture uvx`.
#[cfg(windows)]
#[test]
#[ignore = "starts uvx mcp-for-blender from this machine; run by hand"]
fn a_uvx_server_opens_no_visible_window() {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let Ok(out) = std::process::Command::new("where").arg("uvx").output() else {
        return;
    };
    let found = String::from_utf8_lossy(&out.stdout).to_string();
    let Some(uvx) = found
        .lines()
        .next()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    else {
        eprintln!("uvx is not installed; nothing to check");
        return;
    };
    let before = visible_windows();
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("tree.txt");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["uvx_inner", "--exact", "--nocapture", "--test-threads=1"])
        .env("GALAMAY_UVX_INNER", uvx)
        .env("GALAMAY_UVX_REPORT", &report)
        .creation_flags(DETACHED_PROCESS)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_secs(9));
    let during = visible_windows();
    let status = child.wait().unwrap();
    let tree = std::fs::read_to_string(&report).unwrap_or_default();
    eprintln!("process tree:\n{tree}");
    let new: Vec<&String> = during.difference(&before).collect();
    eprintln!("windows that appeared: {new:#?}");
    assert!(status.success(), "{tree}");
    assert!(tree.contains("uvx"), "the server did not start: {tree}");
    assert!(new.is_empty(), "{new:#?}");
}

/// The console-less half of [`a_uvx_server_opens_no_visible_window`].
#[cfg(windows)]
#[tokio::test]
async fn uvx_inner() {
    use std::os::windows::process::CommandExt;
    let Ok(uvx) = std::env::var("GALAMAY_UVX_INNER") else {
        return;
    };
    let report = std::env::var("GALAMAY_UVX_REPORT").unwrap();
    let env = Env::new().await;
    env.engine()
        .set_mcp_config(McpConfig {
            servers: vec![ServerConfig {
                name: "blender".into(),
                enabled: true,
                transport: Transport::Stdio {
                    program: uvx,
                    args: vec!["mcp-for-blender".into()],
                    cwd: None,
                    env: BTreeMap::new(),
                },
                tools: BTreeMap::new(),
                call_secs: 20,
                rule: ServerRule::Ask,
            }],
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(12)).await;
    let me = std::process::id();
    let script = format!(
        r#"$all = Get-CimInstance Win32_Process
$tree = @({me}); $added = $true
while ($added) {{ $added = $false; foreach ($p in $all) {{ if (($tree -contains $p.ParentProcessId) -and -not ($tree -contains $p.ProcessId) -and $p.ProcessId -ne $PID) {{ $tree += $p.ProcessId; $added = $true }} }} }}
foreach ($p in $all) {{ if (($tree -contains $p.ProcessId) -and $p.ProcessId -ne {me}) {{ $g = Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue; "pid=$($p.ProcessId) parent=$($p.ParentProcessId) $($p.Name) window=$($g.MainWindowHandle)" }} }}"#
    );
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW: this probe shows nothing
        .output()
        .unwrap();
    let state = env.engine().mcp_servers()[0].state;
    let text = format!("{}state={state}\n", String::from_utf8_lossy(&out.stdout));
    std::fs::write(report, text).unwrap();
    env.stop().await;
}

/// What `galamay_task` says about a server call that reports its progress.
#[tokio::test]
async fn a_control_client_sees_how_far_a_server_call_is() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    connect(&env, true).await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    env.engine()
        .set_control_settings(galamay_engine::ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: false,
        })
        .await
        .unwrap();
    let at = env.engine().control_endpoint().unwrap();
    let host = at
        .url
        .strip_prefix("http://")
        .and_then(|r| r.strip_suffix("/mcp"))
        .unwrap()
        .to_owned();
    let mut c = env.ready(1).await;
    c.calls(1, 1, json!([call("r", "mcp.stub.render", json!({}))]))
        .await;
    c.expect("progress", |v| {
        v["type"] == "cards" && v["cards"][0]["progress"]["done"].is_u64()
    })
    .await;
    let task = env.engine().live_tasks().await.unwrap()[0].task.clone();

    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "galamay_task", "arguments": {"task": task}}})
    .to_string();
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
        at.token,
        body.len()
    );
    let mut s = tokio::net::TcpStream::connect(host.as_str()).await.unwrap();
    s.write_all(request.as_bytes()).await.unwrap();
    let mut reply = String::new();
    tokio::time::timeout(Duration::from_secs(8), s.read_to_string(&mut reply))
        .await
        .unwrap()
        .unwrap();
    let answer: Value = serde_json::from_str(reply.split_once("\r\n\r\n").unwrap().1).unwrap();
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    let cards: Value = serde_json::from_str(text).unwrap();
    let progress = &cards["cards"][0]["progress"];
    assert_eq!(progress["total"], 4, "{cards}");
    assert!(
        progress["message"].as_str().unwrap().contains("frame"),
        "{cards}"
    );
    env.stop().await;
}

//! What a connected server offers and says, at its edges: odd tool lists and
//! answers, and calls that end without a result.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::AtomicUsize;

use galamay_protocol::wire::CardProgress;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

fn server(name: &str, transport: Value, extra: Value) -> ServerConfig {
    let mut v = json!({"name": name, "transport": transport});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value(v).unwrap()
}

fn local(name: &str) -> ServerConfig {
    let program = if cfg!(windows) { "C:/s.exe" } else { "/s" };
    server(
        name,
        json!({"kind": "stdio", "program": program}),
        json!({}),
    )
}

#[test]
fn a_parameter_takes_the_kind_its_schema_names() {
    for (schema, kind) in [
        (json!({"type": "string"}), ParamKind::String),
        (json!({"type": "integer"}), ParamKind::Number),
        (json!({"type": "number"}), ParamKind::Number),
        (json!({"type": "boolean"}), ParamKind::Boolean),
        (json!({"type": "object"}), ParamKind::Object),
        (json!({"type": "array"}), ParamKind::Array),
        (
            json!({"type": "array", "items": {"type": "number"}}),
            ParamKind::Array,
        ),
        (json!({"type": ["null", "integer"]}), ParamKind::Number),
        (json!({"type": ["null"]}), ParamKind::Any),
        (json!({"type": 4}), ParamKind::Any),
        (json!({}), ParamKind::Any),
    ] {
        assert_eq!(param_kind(&schema), kind, "{schema}");
    }
}

#[test]
fn a_tool_list_is_taken_as_far_as_it_can_be_used() {
    let (mut tools, mut skipped) = (Vec::new(), Vec::new());
    for page in [json!({}), json!({"tools": 3}), json!({"tools": [{}, 1]})] {
        take_tools(&local("s"), &page, &mut tools, &mut skipped);
    }
    assert!(tools.is_empty() && skipped.is_empty());
    let page = json!({"tools": [
        {"name": ""},
        {"name": "n".repeat(129)},
        {"name": "a/b.c-d_e"},
        {"name": "a/b.c-d_e", "description": "again"},
        {"name": "order", "inputSchema": {
            "properties": {"a": {}, "z": {}}, "required": ["z"]}},
        {"name": "careful", "annotations": {"destructiveHint": false}},
    ]});
    take_tools(&local("s"), &page, &mut tools, &mut skipped);
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["a/b.c-d_e", "order", "careful"]);
    assert_eq!(tools[0].description, "");
    assert_eq!(tools[1].signature, "mcp.s.order(z: any, a?: any)");
    assert!(!tools[2].destructive && !tools[2].read_only);
    let long = local(&"s".repeat(30));
    let name = "n".repeat(128);
    let mut skipped = Vec::new();
    take_tools(
        &long,
        &json!({"tools": [{"name": name}]}),
        &mut tools,
        &mut skipped,
    );
    assert!(skipped[0].contains("is longer than"), "{skipped:?}");
    let many: Vec<Value> = (0..=MAX_TOOLS)
        .map(|i| json!({"name": format!("t{i}")}))
        .collect();
    let (mut tools, mut skipped) = (Vec::new(), Vec::new());
    take_tools(
        &local("s"),
        &json!({"tools": many}),
        &mut tools,
        &mut skipped,
    );
    assert_eq!(tools.len(), MAX_TOOLS);
    assert_eq!(
        skipped,
        [format!(
            "t{MAX_TOOLS}: the server has more than {MAX_TOOLS} tools"
        )]
    );
}

#[test]
fn a_tool_of_the_server_keeps_its_name_over_galamays() {
    let mut tools = Vec::new();
    take_tools(
        &local("s"),
        &json!({"tools": [{"name": "resources.list"}]}),
        &mut tools,
        &mut Vec::new(),
    );
    add_extras(&local("s"), true, true, &mut tools);
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "resources.list",
            "resources.read",
            "prompts.list",
            "prompts.get"
        ]
    );
    assert_eq!(tools[0].method, Method::Tool);
}

#[test]
fn a_call_of_galamays_own_tools_is_checked_before_it_is_sent() {
    let sent = |m, a: Value| request_for("t", m, &a);
    assert_eq!(
        sent(Method::ListResources, json!({"cursor": "c2"})).unwrap(),
        ("resources/list", json!({"cursor": "c2"}), 0)
    );
    assert_eq!(
        sent(Method::ListPrompts, json!({"cursor": ""})).unwrap(),
        ("prompts/list", json!({}), 0)
    );
    let read = |a| sent(Method::ReadResource, a);
    assert_eq!(read(json!({"uri": "u", "offset": null})).unwrap().2, 0);
    assert_eq!(read(json!({"uri": "u", "offset": 7})).unwrap().2, 7);
    for bad in [json!("3"), json!(-1), json!(1.5)] {
        let e = read(json!({"uri": "u", "offset": bad})).unwrap_err();
        assert_eq!(e, "offset must be a whole number from 0");
    }
    for bad in [json!({}), json!({"uri": "  "}), json!({"uri": 3})] {
        assert_eq!(read(bad).unwrap_err(), "uri must be a text");
    }
    let get = |a| sent(Method::GetPrompt, a);
    assert_eq!(
        get(json!({"name": "p", "arguments": {"a": "x", "n": 3}}))
            .unwrap()
            .1,
        json!({"name": "p", "arguments": {"a": "x", "n": "3"}})
    );
    assert_eq!(
        get(json!({"name": "p", "arguments": null})).unwrap().1["arguments"],
        json!({})
    );
    assert_eq!(
        get(json!({"name": "p", "arguments": [1]})).unwrap_err(),
        "arguments must be an object"
    );
    assert_eq!(get(json!({})).unwrap_err(), "name must be a text");
}

fn said(r: &Value) -> &str {
    r["content"][0]["text"].as_str().unwrap()
}

#[test]
fn lists_and_prompts_are_read_into_lines() {
    let r = as_tool_result(
        Method::ListResources,
        &json!({"resources": [
            {"uri": "note://1", "name": "One", "mimeType": "text/plain", "description": " "},
            {"name": "no uri"}
        ], "nextCursor": "more"}),
    );
    assert_eq!(
        said(&r),
        "note://1 | One | text/plain\nThere are more: ask again with cursor more"
    );
    let r = as_tool_result(Method::ListResources, &json!({"nextCursor": ""}));
    assert_eq!(said(&r), "The server lists no resources.");
    let r = as_tool_result(
        Method::ListPrompts,
        &json!({"prompts": [
            {"name": "greet", "description": "Says hello.",
             "arguments": [{"name": "who", "required": true}, {"name": "tone"}, {}]},
            {"name": "bare"},
            {}
        ]}),
    );
    assert_eq!(said(&r), "greet(who, tone?): Says hello.\nbare()");
    let r = as_tool_result(Method::ListPrompts, &json!({}));
    assert_eq!(said(&r), "The server lists no prompts.");
    let text = |t: &str| json!({"type": "text", "text": t});
    let r = as_tool_result(
        Method::GetPrompt,
        &json!({"messages": [
            {"role": "user", "content": [text("a"), text("b")]},
            {"role": "user"},
            {"content": text("c")}
        ]}),
    );
    assert_eq!(
        r["content"],
        json!([text("[user]"), text("a"), text("b"), text("c")])
    );
}

#[test]
fn odd_parts_of_a_result_are_left_out_or_said() {
    let out = |r: &Value, offset| result_output("s", "a/b.c", r, offset, false);
    let r = json!({"content": [
        {"type": "text"},
        {"type": "audio"},
        {"type": "other"},
        {},
        {"type": "resource_link"},
        {"type": "resource"},
        {"type": "resource", "resource": {"uri": "u"}},
        {"type": "resource", "resource": {"blob": "AAAA"}}
    ]});
    let got = out(&r, 0);
    assert_eq!(got.text, "Link:");
    assert_eq!(got.files.len(), 1);
    assert_eq!(got.files[0].stem, "s-a-b-c");
    assert_eq!(got.files[0].mime, "application/octet-stream");
    assert_eq!(out(&json!({}), 0).text, "The server returned nothing.");
    let failed = out(&json!({"isError": true}), 0);
    assert_eq!(
        failed.text,
        "The server said the call failed and gave no reason."
    );
}

#[test]
fn a_long_text_is_read_in_parts_from_an_offset() {
    let text = "x".repeat(RESULT_CHARS + 10);
    let r = json!({"content": [{"type": "text", "text": text}]});
    let out = |offset| result_output("s", "t", &r, offset, false);
    let first = out(5);
    let end = RESULT_CHARS + 5;
    assert!(
        first.text.ends_with(&format!(
            "[Characters 5 to {end} of {}. Ask again with offset {end} for more.]",
            RESULT_CHARS + 10
        )),
        "{}",
        &first.text[RESULT_CHARS..]
    );
    let last = out(end);
    assert_eq!(
        last.text,
        format!(
            "xxxxx\n[Characters {end} to {} of {}: the end.]",
            end + 5,
            end + 5
        )
    );
    let past = out(end + 5);
    assert!(!past.ok);
    assert_eq!(
        past.text,
        format!(
            "Nothing is at offset {}: the text has {} characters.",
            end + 5,
            end + 5
        )
    );
}

#[test]
fn a_secret_in_a_resource_is_masked_when_asked() {
    let key = format!("sk-{}", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6");
    let r = json!({"content": [{"type": "text", "text": format!("api_key = {key}")}]});
    let got = result_output("s", "t", &r, 0, true);
    assert!(!got.text.contains(&key), "{}", got.text);
    assert!(result_output("s", "t", &r, 0, false).text.contains(&key));
}

// ---- a server on this computer ----

/// The parts of one response, each sent after its wait.
type Parts = Vec<(Duration, Vec<u8>)>;

async fn web(answer: impl Fn(&Value) -> Parts + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let body = loop {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let len: usize = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .map_or(0, |v| v.trim().parse().unwrap());
                        if buf.len() >= i + 4 + len {
                            break serde_json::from_slice(&buf[i + 4..]).unwrap_or(Value::Null);
                        }
                    }
                    match sock.read(&mut chunk).await {
                        Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                        _ => return,
                    }
                };
                for (wait, bytes) in answer(&body) {
                    tokio::time::sleep(wait).await;
                    let _ = sock.write_all(&bytes).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://127.0.0.1:{port}/mcp")
}

fn whole(status: &str, kind: &str, body: &str) -> Parts {
    let r = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    vec![(Duration::ZERO, r.into_bytes())]
}

fn result(body: &Value, r: Value) -> Parts {
    let v = json!({"jsonrpc": "2.0", "id": body["id"], "result": r});
    whole("200 OK", "application/json", &v.to_string())
}

fn greeting(body: &Value, can: Value) -> Option<Parts> {
    match body["method"].as_str() {
        Some("initialize") => Some(result(
            body,
            json!({"protocolVersion": "2025-06-18", "capabilities": can,
                   "serverInfo": {"name": "web"}}),
        )),
        Some(m) if m.starts_with("notifications/") => Some(whole("202 Accepted", "text/plain", "")),
        _ => None,
    }
}

struct Rig {
    mcp: Mcp,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> (Rig, mpsc::UnboundedReceiver<()>) {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let (mcp, warning) = Mcp::open(dir.path(), "1", tx);
        assert_eq!(warning, None);
        (Rig { mcp, _dir: dir }, rx)
    }

    fn set(&self, servers: Vec<ServerConfig>) {
        self.mcp.set_config(McpConfig { servers }).unwrap();
    }

    fn status(&self) -> ServerStatus {
        self.mcp.statuses().remove(0)
    }

    async fn until(&self, what: &str, done: impl Fn(&ServerStatus) -> bool) -> ServerStatus {
        for _ in 0..600 {
            let s = self.status();
            if done(&s) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{what}: {:?}", self.status());
    }

    async fn ready(&self, url: &str, extra: Value) {
        self.set(vec![server(
            "web",
            json!({"kind": "http", "url": url}),
            extra,
        )]);
        let s = self.until("ready", |s| s.state != "connecting").await;
        assert_eq!(s.state, "ready", "{:?}", s.error);
    }

    /// A call, with what it reported while it ran.
    async fn call(
        &self,
        tool: &str,
        args: Value,
        stop: Option<bool>,
    ) -> (CallOutput, Vec<CardProgress>) {
        let mcp = self.mcp.clone();
        let tool = tool.to_owned();
        let call_stop = Arc::new(AtomicBool::new(false));
        let task_stop = Arc::new(AtomicBool::new(false));
        if let Some(whole_task) = stop {
            let flag = if whole_task { &task_stop } else { &call_stop }.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(400)).await;
                flag.store(true, Ordering::SeqCst);
            });
        }
        tokio::task::spawn_blocking(move || {
            let seen = Mutex::new(Vec::new());
            let report = |_: Option<u64>, p: Option<CardProgress>| {
                if let Some(p) = p {
                    lock(&seen).push(p);
                }
            };
            let out = mcp.call(
                "web",
                &tool,
                args,
                &CallWatch {
                    task_stop: &task_stop,
                    call_stop: &call_stop,
                    report: &report,
                    mask_secrets: false,
                },
            );
            (out, seen.into_inner().unwrap())
        })
        .await
        .unwrap()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_only_resources_is_asked_for_no_tools() {
    let url = web(|body| {
        greeting(body, json!({"resources": {}, "prompts": {}})).unwrap_or_else(|| {
            match body["method"].as_str().unwrap() {
                "resources/list" => result(body, json!({"resources": [{"uri": "n://1"}]})),
                // Says it has prompts and has none.
                "prompts/list" => result(body, json!({"prompts": []})),
                "resources/read" => result(
                    body,
                    json!({"contents": [{"uri": "n://1", "text": "the note"}]}),
                ),
                other => panic!("{other} was asked"),
            }
        })
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({})).await;
    let names: Vec<String> = rig.status().tools.into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["resources.list", "resources.read"]);
    let (out, _) = rig
        .call("resources.read", json!({"uri": "n://1"}), None)
        .await;
    assert!(out.ok && out.text.contains("the note"), "{}", out.text);
    let (out, _) = rig.call("resources.list", json!({}), None).await;
    assert_eq!(out.text, "n://1");
    let (out, _) = rig.call("resources.read", json!({}), None).await;
    assert_eq!(out.text, "Nothing was sent: uri must be a text.");
    // A server whose only offer is turned off adds nothing to the block.
    assert_eq!(rig.mcp.catalogue()[0].tools.len(), 2);
    let off = json!({"enabled": false});
    rig.ready(
        &url,
        json!({"tools": {"resources.list": off, "resources.read": off}}),
    )
    .await;
    assert!(rig.mcp.catalogue().is_empty());
    assert!(rig.mcp.external_tools().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_ends_with_the_reason_when_no_result_comes() {
    let url = web(|body| {
        greeting(body, json!({"tools": {}})).unwrap_or_else(|| {
            let ok = |text: &str| json!({"content": [{"type": "text", "text": text}]});
            match body["method"].as_str().unwrap() {
                "tools/list" => result(
                    body,
                    json!({"tools": [{"name": "slow"}, {"name": "bad"}, {"name": "work"}]}),
                ),
                "tools/call" => match body["params"]["name"].as_str().unwrap() {
                    "slow" => vec![(Duration::from_secs(20), Vec::new())],
                    "bad" => {
                        let v = json!({"jsonrpc": "2.0", "id": body["id"], "error": {}});
                        whole("200 OK", "application/json", &v.to_string())
                    }
                    _ => {
                        let token = body["params"]["_meta"]["progressToken"].clone();
                        let note = |p: Value| {
                            let v = json!({"jsonrpc": "2.0",
                                "method": "notifications/progress", "params": p});
                            format!("data: {v}\n\n").into_bytes()
                        };
                        let mut head = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n".to_vec();
                        head.extend(note(json!({"progressToken": "someone else", "progress": 9})));
                        head.extend(note(
                            json!({"progressToken": token, "progress": 1, "total": 4}),
                        ));
                        let v = json!({"jsonrpc": "2.0", "id": body["id"], "result": ok("done")});
                        vec![
                            (Duration::ZERO, head),
                            (
                                Duration::from_millis(1800),
                                format!("data: {v}\n\n").into_bytes(),
                            ),
                        ]
                    }
                },
                other => panic!("{other} was asked"),
            }
        })
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({"call_secs": 1})).await;
    let (out, _) = rig.call("slow", json!({}), None).await;
    assert!(out.text.contains("within 1 seconds"), "{}", out.text);
    let (out, _) = rig.call("bad", json!({}), None).await;
    assert_eq!(
        out.text,
        "The call failed: the server answered with an error: no reason given."
    );
    rig.ready(&url, json!({"call_secs": 20})).await;
    let (out, _) = rig.call("slow", json!({}), Some(false)).await;
    assert!(out.text.starts_with("Stopped by the user"), "{}", out.text);
    let (out, _) = rig.call("slow", json!({}), Some(true)).await;
    assert!(
        out.text.starts_with("Stopped: the user stopped the task"),
        "{}",
        out.text
    );
    let (out, seen) = rig.call("work", json!({}), None).await;
    assert_eq!(out.text, "done");
    assert_eq!(
        seen,
        [CardProgress {
            done: 1,
            total: Some(4),
            message: None
        }]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_off_blocked_or_gone_is_not_called() {
    let (rig, _rx) = Rig::new();
    let (out, _) = rig.call("t", json!({}), None).await;
    assert_eq!(
        out.text,
        "Nothing was sent: the server web is not connected now."
    );
    let t = json!({"kind": "http", "url": "http://127.0.0.1:9/"});
    rig.set(vec![server("web", t.clone(), json!({"rule": "block"}))]);
    assert_eq!(rig.status().state, "blocked");
    assert_eq!(rig.mcp.blocked_servers(), ["web"]);
    let (out, _) = rig.call("t", json!({}), None).await;
    assert!(out.text.contains("the user blocked the server web"));
    assert_eq!(
        rig.mcp.sign_in_plan("web").await.unwrap_err(),
        "web is off or blocked."
    );
    rig.set(vec![server("web", t, json!({"enabled": false}))]);
    assert_eq!(rig.status().state, "off");
    assert!(rig.mcp.sign_in_plan("web").await.is_err());
    assert_eq!(
        rig.mcp.sign_in_plan("no").await.unwrap_err(),
        "No server is named no."
    );
    assert_eq!(
        rig.mcp.sign_out("no").await.unwrap_err(),
        "No server is named no."
    );
    assert_eq!(
        rig.mcp.reconnect("no").unwrap_err(),
        "No server is named no."
    );
    rig.set(vec![local("web")]);
    assert_eq!(
        rig.mcp.sign_in_plan("web").await.unwrap_err(),
        "web is a program on this computer and has no sign-in."
    );
    assert_eq!(rig.status().sign_in.state, "not_needed");
    assert!(rig.mcp.sign_out("web").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_tool_list_and_an_ended_connection_are_followed() {
    use tokio_tungstenite::tungstenite::Message;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let lists = Arc::new(AtomicUsize::new(0));
    let count = lists.clone();
    tokio::spawn(async move {
        use futures_util::{SinkExt as _, StreamExt as _};
        let (sock, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let answer =
            |_: &tokio_tungstenite::tungstenite::handshake::server::Request,
             mut res: tokio_tungstenite::tungstenite::handshake::server::Response| {
                res.headers_mut()
                    .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                Ok(res)
            };
        let mut ws = tokio_tungstenite::accept_hdr_async(sock, answer)
            .await
            .unwrap();
        while let Some(Ok(m)) = ws.next().await {
            let Message::Text(t) = m else { continue };
            let v: Value = serde_json::from_str(&t).unwrap();
            let r = match v["method"].as_str() {
                Some("initialize") => json!({"protocolVersion": "2025-06-18",
                    "capabilities": {"tools": {}}}),
                Some("tools/list") => {
                    let n = count.fetch_add(1, Ordering::SeqCst);
                    json!({"tools": [{"name": format!("v{n}")}]})
                }
                Some("tools/call") => {
                    if v["params"]["name"] == "v1" {
                        return;
                    }
                    let note = json!({"jsonrpc": "2.0",
                        "method": "notifications/tools/list_changed"});
                    ws.send(Message::text(note.to_string())).await.unwrap();
                    json!({})
                }
                _ => continue,
            };
            let a = json!({"jsonrpc": "2.0", "id": v["id"], "result": r});
            ws.send(Message::text(a.to_string())).await.unwrap();
        }
    });
    let (rig, _rx) = Rig::new();
    let t = json!({"kind": "websocket", "url": format!("ws://127.0.0.1:{port}/")});
    rig.set(vec![server("web", t, json!({}))]);
    rig.until("ready", |s| s.state == "ready").await;
    let (out, _) = rig.call("v0", json!({}), None).await;
    assert_eq!(out.text, "The server returned nothing.");
    let s = rig
        .until("the new list", |s| {
            s.tools.first().is_some_and(|t| t.name == "v1")
        })
        .await;
    assert_eq!(s.tools.len(), 1);
    // Only the settings of a tool change: the connection stays.
    let mut config = rig.mcp.config();
    config.servers[0] = server(
        "web",
        serde_json::to_value(&config.servers[0].transport).unwrap(),
        json!({"tools": {"v1": {"allow": true}}}),
    );
    rig.mcp.set_config(config).unwrap();
    assert!(rig.mcp.external_tools()[0].allow);
    let (out, _) = rig.call("v1", json!({}), None).await;
    assert!(out.text.starts_with("The call failed:"), "{}", out.text);
    let s = rig.until("failed", |s| s.state == "failed").await;
    assert!(s.error.is_some() && s.tools.is_empty(), "{s:?}");
    let (out, _) = rig.call("v1", json!({}), None).await;
    assert!(out.text.contains("is not connected now"));
    rig.mcp.shutdown();
}

#[tokio::test]
async fn a_server_list_that_cannot_be_read_is_put_aside_before_one_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(config::MCP_SERVERS_FILE);
    std::fs::write(&file, "not json").unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (mcp, warning) = Mcp::open(dir.path(), "1", tx);
    assert!(warning.is_some());
    assert!(mcp.config().servers.is_empty());
    mcp.set_config(McpConfig::default()).unwrap();
    assert_ne!(std::fs::read_to_string(&file).unwrap(), "not json");
    let kept = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t == "not json"));
    assert!(kept, "the unreadable list was not kept");
}

#[test]
fn a_result_of_files_only_has_no_sentence_added() {
    let r = json!({"content": [{"type": "image", "data": "aGk=", "mimeType": "image/png"}]});
    let out = result_output("s", "t", &r, 0, false);
    assert!(out.ok);
    assert_eq!(out.text, "");
    assert_eq!(out.files.len(), 1);
}

/// An http server entry.
fn at(url: &str) -> ServerConfig {
    server("web", json!({"kind": "http", "url": url}), json!({}))
}

/// A server that answers the greeting with `can` and the rest with `then`.
async fn serving(can: Value, then: impl Fn(&Value) -> Parts + Send + Sync + 'static) -> String {
    web(move |body| greeting(body, can.clone()).unwrap_or_else(|| then(body))).await
}

fn refusal(body: &Value, message: &str) -> Parts {
    let v = json!({"jsonrpc": "2.0", "id": body["id"],
        "error": {"code": 1, "message": message}});
    whole("200 OK", "application/json", &v.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_wrong_at_the_start_is_said_and_saved_servers_are_connected() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(config::MCP_SERVERS_FILE), "no").unwrap();
    std::fs::write(dir.path().join(oauth::MCP_SIGNIN_FILE), "no").unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (_mcp, warning) = Mcp::open(dir.path(), "1", tx);
    let warning = warning.unwrap();
    assert!(warning.contains("connected servers"), "{warning}");
    assert!(warning.contains("sign-ins to tool servers"), "{warning}");

    let url = serving(json!({}), |body| {
        result(body, json!({"tools": [{"name": "t"}]}))
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    McpConfig {
        servers: vec![at(&url)],
    }
    .save(dir.path())
    .unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (mcp, warning) = Mcp::open(dir.path(), "1", tx);
    assert_eq!(warning, None);
    let rig = Rig { mcp, _dir: dir };
    let s = rig.until("ready", |s| s.state == "ready").await;
    // A server that names no capability at all is still asked for tools.
    assert_eq!(s.tools.len(), 1);
}

#[tokio::test]
async fn a_server_list_that_cannot_be_saved_is_refused_and_says_why() {
    let (rig, _rx) = Rig::new();
    let mut wrong = local("web");
    wrong.name = "Not A Name".into();
    let why = rig
        .mcp
        .set_config(McpConfig {
            servers: vec![wrong],
        })
        .unwrap_err();
    assert!(why.contains("Not A Name"), "{why}");
    assert!(rig.mcp.config().servers.is_empty());

    let tmp = rig._dir.path().join("mcp-servers.json.tmp");
    std::fs::create_dir(tmp).unwrap();
    let why = rig.mcp.set_config(McpConfig::default()).unwrap_err();
    assert!(
        why.starts_with("the connected servers could not be saved ("),
        "{why}"
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(config::MCP_SERVERS_FILE);
    std::fs::write(&file, "not json").unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (mcp, _) = Mcp::open(dir.path(), "1", tx);
    let armed = galamay_node::fault::arm(
        "mcp.put_aside",
        dir.path(),
        0,
        std::io::ErrorKind::PermissionDenied,
    );
    let why = mcp.set_config(McpConfig::default()).unwrap_err();
    assert!(why.contains("could not be put aside"), "{why}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    drop(armed);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_does_not_list_its_tools_or_answer_in_time_has_failed() {
    let url = serving(json!({"tools": {}}), |body| refusal(body, "not today")).await;
    let (rig, _rx) = Rig::new();
    rig.set(vec![at(&url)]);
    let s = rig.until("failed", |s| s.state == "failed").await;
    assert!(s.error.as_ref().unwrap().contains("not today"), "{s:?}");

    let slow = web(|_| vec![(Duration::from_secs(30), Vec::new())]).await;
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let limits = Limits {
        connect: Duration::from_millis(100),
        ..Limits::default()
    };
    let (mcp, _) = Mcp::open_with(dir.path(), "1", tx, limits, Arc::new(|| None));
    let rig = Rig { mcp, _dir: dir };
    rig.set(vec![at(&slow)]);
    let s = rig.until("failed", |s| s.state == "failed").await;
    assert_eq!(
        s.error.as_deref(),
        Some("the server did not answer within 0 seconds")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_is_replaced_while_it_is_made_changes_nothing() {
    let (asked, mut was_asked) = mpsc::unbounded_channel();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    // The list is the last thing a connection asks for: it is held back until
    // the connection has been replaced.
    let url = serving(json!({"tools": {}}), move |body| {
        let _ = asked.send(());
        tokio::task::block_in_place(|| hold(&held));
        result(body, json!({"tools": [{"name": "t"}]}))
    })
    .await;
    let (rig, _rx) = Rig::new();
    let at_rest = Arc::strong_count(&rig.mcp.inner);
    rig.set(vec![at(&url)]);
    within(was_asked.recv()).await.unwrap();
    assert_eq!(rig.status().state, "connecting");
    let mut off = at(&url);
    off.enabled = false;
    rig.set(vec![off]);
    release.send(()).unwrap();
    // Until the task that was making the old connection has ended.
    within(async {
        while Arc::strong_count(&rig.mcp.inner) != at_rest {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    let s = rig.status();
    assert_eq!(s.state, "off");
    assert!(s.tools.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_is_asked_for_what_it_says_it_has() {
    // Prompts only: no tools are asked for.
    let url = serving(json!({"prompts": {}}), |body| {
        match body["method"].as_str().unwrap() {
            "prompts/list" => result(body, json!({"prompts": [{"name": "p"}]})),
            other => panic!("{other} was asked"),
        }
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({})).await;
    let names: Vec<String> = rig.status().tools.into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["prompts.list", "prompts.get"]);

    // An empty cursor ends the list; so does a full one.
    for (count, cursor) in [(1, ""), (MAX_TOOLS, "more")] {
        let url = serving(json!({"tools": {}}), move |body| {
            assert!(body["params"].get("cursor").is_none(), "asked for more");
            let tools: Vec<Value> = (0..count)
                .map(|i| json!({"name": format!("t{i}")}))
                .collect();
            result(body, json!({"tools": tools, "nextCursor": cursor}))
        })
        .await;
        let (rig, _rx) = Rig::new();
        rig.ready(&url, json!({})).await;
        assert_eq!(rig.status().tools.len(), count);
    }
}

/// Keeps an answer of the stand-in server back until it is released.
fn hold(held: &Mutex<std::sync::mpsc::Receiver<()>>) {
    let _ = lock(held).recv_timeout(Duration::from_secs(30));
}

/// What `what` gives, which must not take for ever.
async fn within<T>(what: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(30), what)
        .await
        .expect("in time")
}

/// Hands `note` to the watcher of `name` as its connection would.
async fn noted(mcp: &Mcp, name: &str, note: Note) {
    let generation = lock(&mcp.inner.live).get(name).map_or(0, |l| l.generation);
    let (tx, rx) = mpsc::unbounded_channel();
    tx.send(note).unwrap();
    drop(tx);
    mcp.watch(name.to_owned(), generation, rx).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_list_that_cannot_be_taken_leaves_the_tools_as_they_are() {
    let lists = Arc::new(AtomicUsize::new(0));
    let count = lists.clone();
    // The second list is refused, the third is held back, the fourth asks for
    // a sign-in.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Mutex::new(held);
    let url = serving(json!({"tools": {}}), move |body| {
        match count.fetch_add(1, Ordering::SeqCst) {
            0 => result(body, json!({"tools": [{"name": "first"}]})),
            1 => refusal(body, "busy"),
            2 => {
                tokio::task::block_in_place(|| hold(&held));
                result(body, json!({"tools": [{"name": "late"}]}))
            }
            _ => whole("401 Unauthorized", "text/plain", ""),
        }
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({})).await;
    let names = || -> Vec<String> { rig.status().tools.into_iter().map(|t| t.name).collect() };
    let connected = lock(&rig.mcp.inner.live)["web"].client.clone();

    noted(&rig.mcp, "web", Note::ListChanged).await;
    assert_eq!(names(), ["first"]);

    // The connection is another one by the time the list is there.
    let late = noted(&rig.mcp, "web", Note::ListChanged);
    let replaced = async {
        // Once the third list was asked for, and before it is answered.
        within(async {
            while lists.load(Ordering::SeqCst) < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        lock(&rig.mcp.inner.live).get_mut("web").unwrap().generation += 1;
        release.send(()).unwrap();
    };
    tokio::join!(late, replaced);
    assert_eq!(names(), ["first"]);

    noted(&rig.mcp, "web", Note::ListChanged).await;
    assert_eq!(rig.status().state, "sign_in");
    // Its connection is gone now: a further note is not followed.
    noted(&rig.mcp, "web", Note::ListChanged).await;
    assert_eq!(lists.load(Ordering::SeqCst), 4);

    // Nor is one of a server that is not in the list any more.
    let kept = lock(&rig.mcp.inner.config).servers.pop().unwrap();
    {
        let mut live = lock(&rig.mcp.inner.live);
        let l = live.get_mut("web").unwrap();
        let (notes, _) = mpsc::unbounded_channel();
        l.client = connected;
        l.notes = Some(notes);
    }
    noted(&rig.mcp, "web", Note::ListChanged).await;
    assert_eq!(kept.name, "web");
    // A refusal for a connection that is not there changes nothing.
    rig.mcp.need_sign_in("nobody", 1, Vec::new());
    assert_eq!(lock(&rig.mcp.inner.live).len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_on_a_connection_that_ended_under_it_says_so() {
    let (asked, mut called) = mpsc::unbounded_channel();
    let url = serving(json!({"tools": {}}), move |body| {
        match body["method"].as_str().unwrap() {
            "tools/list" => result(body, json!({"tools": [{"name": "slow"}]})),
            _ => {
                let _ = asked.send(body["id"].as_u64().unwrap());
                vec![(Duration::from_secs(20), Vec::new())]
            }
        }
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({})).await;
    let client = lock(&rig.mcp.inner.live)["web"].client.clone().unwrap();
    // Given up once the server has the call.
    let cancel = async {
        let id = within(called.recv()).await.unwrap();
        client.cancel(id, "dropped");
    };
    let ((out, _), ()) = tokio::join!(rig.call("slow", json!({}), None), cancel);
    assert_eq!(
        out.text,
        "The call failed: the connection to the server ended."
    );

    // A connection that is known to be closed is sent nothing.
    let ws = closing_websocket().await;
    let (notes, mut told) = mpsc::unbounded_channel();
    let transport = serde_json::from_value(json!({"kind": "websocket", "url": ws})).unwrap();
    let (ended, _) = Client::connect_with(&transport, "1", notes, Auth::none())
        .await
        .unwrap();
    assert!(matches!(told.recv().await, Some(Note::Closed(_))));
    lock(&rig.mcp.inner.live).get_mut("web").unwrap().client = Some(Arc::new(ended));
    let (out, _) = rig.call("slow", json!({}), None).await;
    assert!(
        out.text.starts_with("Nothing was sent: the server"),
        "{}",
        out.text
    );
}

/// A WebSocket server that greets one connection and closes it.
async fn closing_websocket() -> String {
    use futures_util::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        #[allow(clippy::result_large_err)]
        let answer =
            |_: &tokio_tungstenite::tungstenite::handshake::server::Request,
             mut res: tokio_tungstenite::tungstenite::handshake::server::Response| {
                res.headers_mut()
                    .insert("sec-websocket-protocol", "mcp".parse().unwrap());
                Ok(res)
            };
        let mut ws = tokio_tungstenite::accept_hdr_async(sock, answer)
            .await
            .unwrap();
        while let Some(Ok(m)) = ws.next().await {
            let Message::Text(t) = m else { continue };
            let v: Value = serde_json::from_str(&t).unwrap();
            if v["method"] == "initialize" {
                let r = json!({"jsonrpc": "2.0", "id": v["id"],
                    "result": {"protocolVersion": "2025-06-18", "capabilities": {}}});
                ws.send(Message::text(r.to_string())).await.unwrap();
            } else {
                break;
            }
        }
        let _ = ws.close(None).await;
    });
    format!("ws://127.0.0.1:{port}/")
}

#[test]
fn a_sign_in_that_cannot_run_any_more_is_said_to_have_stopped() {
    let first = tokio::runtime::Runtime::new().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mcp = {
        let _in = first.enter();
        let (tx, _rx) = mpsc::unbounded_channel();
        let (mcp, _) = Mcp::open(dir.path(), "1", tx);
        mcp.set_config(McpConfig {
            servers: vec![at("http://127.0.0.1:9/mcp")],
        })
        .unwrap();
        mcp
    };
    // The engine's runtime is gone: what it was to run is not run.
    drop(first);
    let other = tokio::runtime::Runtime::new().unwrap();
    other.block_on(async {
        assert_eq!(
            mcp.sign_in_plan("web").await.unwrap_err(),
            "the sign-in stopped"
        );
        assert_eq!(
            mcp.sign_in_start("web", None, None, false)
                .await
                .unwrap_err(),
            "the sign-in stopped"
        );
        assert_eq!(
            mcp.sign_out("web").await.unwrap_err(),
            "signing out stopped"
        );
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_says_what_could_not_be_done() {
    // The sign-ins cannot be written.
    let (rig, _rx) = Rig::new();
    rig.set(vec![at("http://127.0.0.1:9/mcp")]);
    let tmp = rig._dir.path().join("mcp-signin.json.tmp");
    std::fs::create_dir(tmp).unwrap();
    let why = rig.mcp.sign_out("web").await.unwrap_err();
    assert!(why.starts_with("the sign-in could not be saved ("), "{why}");

    // The server is removed while its sign-in is ended at the service.
    let url = web(|_| {
        let mut ok = whole("200 OK", "text/plain", "");
        ok[0].0 = Duration::from_millis(600);
        ok
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let saved = json!({"servers": {"web": {"url": url, "grant": {
        "id": "1", "issuer": url, "resource": url, "token_endpoint": url,
        "revocation_endpoint": url, "client": {"id": "c"}, "access": "a"}}}});
    std::fs::write(dir.path().join(oauth::MCP_SIGNIN_FILE), saved.to_string()).unwrap();
    let mut off = at(&url);
    off.enabled = false;
    McpConfig { servers: vec![off] }.save(dir.path()).unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let (mcp, warning) = Mcp::open(dir.path(), "1", tx);
    assert_eq!(warning, None);
    let remove = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        mcp.set_config(McpConfig::default()).unwrap();
    };
    let (out, ()) = tokio::join!(mcp.sign_out("web"), remove);
    assert_eq!(out.unwrap_err(), "No server is named web.");
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_that_does_not_change_is_reported_once() {
    let url = serving(json!({"tools": {}}), |body| {
        match body["method"].as_str().unwrap() {
            "tools/list" => result(body, json!({"tools": [{"name": "work"}]})),
            _ => {
                let token = body["params"]["_meta"]["progressToken"].clone();
                let note = json!({"jsonrpc": "2.0", "method": "notifications/progress",
                    "params": {"progressToken": token, "progress": 1, "total": 2}});
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {note}\n\n"
                );
                let done = json!({"jsonrpc": "2.0", "id": body["id"], "result": {}});
                vec![
                    (Duration::ZERO, head.into_bytes()),
                    (
                        Duration::from_millis(2500),
                        format!("data: {done}\n\n").into_bytes(),
                    ),
                ]
            }
        }
    })
    .await;
    let (rig, _rx) = Rig::new();
    rig.ready(&url, json!({"call_secs": 20})).await;
    let (out, seen) = rig.call("work", json!({}), None).await;
    assert!(out.ok, "{}", out.text);
    assert_eq!(seen.len(), 1, "{seen:?}");
}

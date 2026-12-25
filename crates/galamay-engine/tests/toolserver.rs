//! The tool server: another program on this computer using Galamay's tools.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, AccessLevel, ApprovalMode, ControlSettings, DecidedCall, LOCKOUT_FOR, PendingApproval,
    Remember, SavedCommand, TOOL_SERVER_IDLE, TOOL_SERVER_SETTINGS_FILE, TOOL_SERVER_TOKEN_FILE,
    TOOL_SERVER_WAIT, TaskState, TaskSummary,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;

// ---- a small HTTP client -------------------------------------------------------

#[derive(Debug, Clone)]
struct Resp {
    status: u16,
    head: String,
    body: String,
}

impl Resp {
    fn header(&self, name: &str) -> Option<String> {
        self.head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("{self:?}"))
    }
}

async fn exchange(port: u16, bytes: Vec<u8>) -> Resp {
    let s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (mut r, mut w) = s.into_split();
    let writer = tokio::spawn(async move {
        let _ = w.write_all(&bytes).await;
        w
    });
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), async {
        let mut chunk = [0u8; 4096];
        loop {
            match r.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
    })
    .await;
    writer.abort();
    let text = String::from_utf8_lossy(&buf).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    Resp {
        status: head
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        head: head.to_owned(),
        body: body.to_owned(),
    }
}

fn request(method: &str, path: &str, headers: &[(&str, String)], body: &[u8]) -> Vec<u8> {
    let mut r = format!("{method} {path} HTTP/1.1\r\nConnection: close\r\n");
    for (k, v) in headers {
        r.push_str(&format!("{k}: {v}\r\n"));
    }
    if !headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("content-length"))
    {
        r.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    r.push_str("\r\n");
    let mut out = r.into_bytes();
    out.extend_from_slice(body);
    out
}

fn port_of(url: &str) -> u16 {
    url.strip_prefix("http://127.0.0.1:")
        .and_then(|r| r.strip_suffix("/mcp"))
        .unwrap_or_else(|| panic!("{url}"))
        .parse()
        .unwrap()
}

type Headers = Vec<(&'static str, String)>;

#[derive(Clone)]
struct Server {
    port: u16,
    token: String,
}

impl Server {
    fn headers(&self) -> Headers {
        vec![
            ("Host", format!("127.0.0.1:{}", self.port)),
            ("Authorization", format!("Bearer {}", self.token)),
            ("Content-Type", "application/json".into()),
        ]
    }

    async fn post(&self, body: &Value) -> Resp {
        self.send("POST", None, body.to_string().as_bytes()).await
    }

    async fn send(&self, method: &str, session: Option<&str>, body: &[u8]) -> Resp {
        let mut h = self.headers();
        if let Some(s) = session {
            h.push(("Mcp-Session-Id", s.to_owned()));
        }
        exchange(self.port, request(method, "/mcp", &h, body)).await
    }

    async fn initialize(&self, name: &str) -> Resp {
        self.post(
            &json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": name, "version": "1"}
            }}),
        )
        .await
    }

    async fn connect(&self, name: &str) -> Program {
        let r = self.initialize(name).await;
        assert_eq!(r.status, 200, "{r:?}");
        let session = r
            .header("mcp-session-id")
            .unwrap_or_else(|| panic!("{r:?}"));
        Program {
            server: self.clone(),
            session,
        }
    }
}

#[derive(Clone)]
struct Program {
    server: Server,
    session: String,
}

impl Program {
    async fn raw(&self, method: &str, params: Value) -> Resp {
        let body = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        self.server
            .send("POST", Some(&self.session), body.to_string().as_bytes())
            .await
    }

    /// The text and `isError` of a tool call.
    async fn call(&self, name: &str, args: Value) -> (String, bool) {
        let r = self
            .raw("tools/call", json!({"name": name, "arguments": args}))
            .await;
        assert_eq!(r.status, 200, "{r:?}");
        let v = r.json();
        let content = v["result"]["content"]
            .as_array()
            .unwrap_or_else(|| panic!("{v}"));
        assert_eq!(content.len(), 1, "{v}");
        assert_eq!(content[0]["type"], "text");
        (
            content[0]["text"].as_str().unwrap().to_owned(),
            v["result"]["isError"] == true,
        )
    }

    /// The same call, waited for elsewhere.
    fn later(&self, name: &'static str, args: Value) -> JoinHandle<(String, bool)> {
        let p = self.clone();
        tokio::spawn(async move { p.call(name, args).await })
    }

    async fn names(&self) -> Vec<String> {
        let v = self.raw("tools/list", json!({})).await.json();
        v["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn delete(&self) -> Resp {
        self.server.send("DELETE", Some(&self.session), b"").await
    }
}

async fn start(env: &Env) -> Server {
    let status = env.engine().set_tool_server(true).await.unwrap();
    assert_eq!(status.problem, None);
    Server {
        port: port_of(&status.url.unwrap()),
        token: env.engine().tool_server_token().await.unwrap(),
    }
}

/// The approval that waits, once there is one with `calls` calls.
async fn waiting(env: &Env, count: usize) -> Vec<PendingApproval> {
    for _ in 0..400 {
        let a = env.engine().pending_approvals().await.unwrap();
        if a.len() == count {
            return a;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no {count} approvals");
}

async fn answer(env: &Env, p: &PendingApproval, allow: bool) {
    let calls = p
        .calls
        .iter()
        .map(|c| DecidedCall {
            call_id: c.call_id.clone(),
            preview: c.preview,
        })
        .collect();
    env.engine()
        .decide(&p.task, calls, allow, Remember::Once)
        .await
        .unwrap();
}

/// Lets the only connected program read and write.
async fn raise(env: &Env, level: AccessLevel) -> String {
    let programs = env.engine().connected_programs().await.unwrap();
    assert_eq!(programs.len(), 1, "{programs:?}");
    env.engine()
        .set_chat_access(&programs[0].id, level)
        .await
        .unwrap();
    programs[0].id.clone()
}

async fn history(env: &Env, task: &str) -> TaskSummary {
    env.engine()
        .tasks()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.id == task)
        .unwrap_or_else(|| panic!("no task {task}"))
}

async fn env_with_files() -> Env {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("a.txt", "one\n");
    env
}

// ---- off by default, the address and the token ---------------------------------

#[tokio::test]
async fn it_is_off_by_default_and_apart_from_the_control_server() {
    let env = Env::new().await;
    let status = env.engine().tool_server();
    assert!(!status.enabled && status.url.is_none() && status.problem.is_none());
    assert!(!env.data.path().join(TOOL_SERVER_TOKEN_FILE).exists());
    env.engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            ..ControlSettings::default()
        })
        .await
        .unwrap();
    assert!(!env.engine().tool_server().enabled);
    let control = env.engine().control_endpoint().unwrap();
    env.engine()
        .set_control_settings(ControlSettings::default())
        .await
        .unwrap();
    let server = start(&env).await;
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.engine().control_settings().enabled);
    assert_ne!(server.token, control.token);
    assert_eq!(server.token.len(), 64);
    let off = env.engine().set_tool_server(false).await.unwrap();
    assert!(!off.enabled && off.url.is_none());
    assert!(
        TcpStream::connect(("127.0.0.1", server.port))
            .await
            .is_err()
    );
    env.stop().await;
}

#[tokio::test]
async fn the_address_and_the_token_stay_over_restarts_and_a_new_token_cuts_off() {
    let mut env = Env::new().await;
    let first = start(&env).await;
    env.restart().await;
    let status = env.engine().tool_server();
    assert!(status.enabled);
    assert_eq!(port_of(&status.url.unwrap()), first.port);
    assert_eq!(env.engine().tool_server_token().await.unwrap(), first.token);
    let p = first.connect("editor").await;

    env.engine().new_tool_server_token().await.unwrap();
    let new = Server {
        port: first.port,
        token: env.engine().tool_server_token().await.unwrap(),
    };
    assert_ne!(new.token, first.token);
    assert_eq!(p.raw("ping", json!({})).await.status, 401);
    assert!(env.engine().connected_programs().await.unwrap().is_empty());
    // The old connection is gone with the new token too.
    let again = Program {
        server: new.clone(),
        session: p.session,
    };
    assert_eq!(again.raw("ping", json!({})).await.status, 404);
    let q = new.connect("editor").await;
    assert_eq!(q.raw("ping", json!({})).await.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn a_taken_port_is_said_and_only_the_user_picks_another() {
    let mut env = Env::new().await;
    let first = start(&env).await;
    env.engine.take().unwrap().stop().await;
    let squatter = std::net::TcpListener::bind(("127.0.0.1", first.port)).unwrap();
    env.restart().await;
    let status = env.engine().tool_server();
    assert!(status.enabled && status.port_taken && status.url.is_none());
    assert!(status.problem.unwrap().contains(&first.port.to_string()));
    let kept = std::fs::read_to_string(env.data.path().join(TOOL_SERVER_SETTINGS_FILE)).unwrap();
    assert!(kept.contains(&first.port.to_string()), "{kept}");

    let moved = env.engine().new_tool_server_port().await.unwrap();
    assert_eq!(moved.problem, None);
    assert_ne!(port_of(&moved.url.unwrap()), first.port);
    drop(squatter);
    env.stop().await;
}

// ---- the HTTP checks -----------------------------------------------------------

#[tokio::test]
async fn requests_are_checked_as_the_control_servers_are() {
    let env = Env::new().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}).to_string();

    let with = |change: &dyn Fn(&mut Headers)| {
        let mut h = server.headers();
        h.push(("Mcp-Session-Id", p.session.clone()));
        change(&mut h);
        h
    };
    let origin = with(&|h| h.push(("Origin", "https://example.com".into())));
    let host = with(&|h| h[0].1 = format!("evil.example:{}", server.port));
    for (headers, status) in [(origin, 403), (host, 403)] {
        let r = exchange(
            server.port,
            request("POST", "/mcp", &headers, ping.as_bytes()),
        )
        .await;
        assert_eq!(r.status, status, "{r:?}");
    }
    let r = exchange(server.port, request("GET", "/mcp", &with(&|_| {}), b"")).await;
    assert_eq!(r.status, 405, "{r:?}");
    assert!(r.header("allow").unwrap().contains("DELETE"));
    let r = exchange(
        server.port,
        request("POST", "/other", &with(&|_| {}), ping.as_bytes()),
    )
    .await;
    assert_eq!(r.status, 404);
    let big = vec![b' '; 1024 * 1024 + 1];
    let r = p.server.send("POST", Some(&p.session), &big).await;
    assert_eq!(r.status, 413);

    // A session id is needed, and it must be a live one.
    let r = server.send("POST", None, ping.as_bytes()).await;
    assert_eq!(r.status, 400, "{r:?}");
    let r = server.send("POST", Some("nope"), ping.as_bytes()).await;
    assert_eq!(r.status, 404, "{r:?}");

    // Five wrong tokens lock it for 15 minutes, right token or not.
    let wrong = Server {
        port: server.port,
        token: "0".repeat(64),
    };
    for _ in 0..5 {
        assert_eq!(wrong.initialize("x").await.status, 401);
    }
    let r = server.initialize("x").await;
    assert_eq!(r.status, 429);
    assert!(r.header("retry-after").is_some());
    env.advance(LOCKOUT_FOR + Duration::from_secs(1)).await;
    assert_eq!(server.initialize("x").await.status, 200);
    env.stop().await;
}

// ---- what a program may do -----------------------------------------------------

#[tokio::test]
async fn a_web_page_cannot_lock_the_tool_server() {
    let env = Env::new().await;
    let server = start(&env).await;
    let host = format!("127.0.0.1:{}", server.port);
    let get = |extra: &[(&'static str, String)]| {
        let mut h = vec![("Host", host.clone())];
        h.extend_from_slice(extra);
        request("GET", "/mcp", &h, b"")
    };
    for _ in 0..6 {
        assert_eq!(exchange(server.port, get(&[])).await.status, 401);
    }
    for name in ["Sec-Fetch-Site", "Sec-Fetch-Dest"] {
        for _ in 0..6 {
            let r = get(&[
                (name, "cross-site".to_owned()),
                ("Authorization", "Bearer wrong".to_owned()),
            ]);
            assert_eq!(exchange(server.port, r).await.status, 403, "{name}");
        }
    }
    let ping = json!({"jsonrpc": "2.0", "id": 1, "method": "ping"});
    assert_eq!(
        server
            .connect("p")
            .await
            .raw("ping", json!({}))
            .await
            .status,
        200
    );
    // A program with the token is still counted when the token is wrong.
    let mut wrong = server.clone();
    wrong.token = "0".repeat(64);
    for _ in 0..5 {
        assert_eq!(wrong.post(&ping).await.status, 401);
    }
    assert_eq!(server.post(&ping).await.status, 429);
    env.stop().await;
}

#[tokio::test]
async fn a_new_program_only_reads_until_the_user_raises_it() {
    let env = env_with_files().await;
    assert_eq!(env.engine().default_access(), AccessLevel::Full);
    let server = start(&env).await;
    let p = server.connect("editor").await;

    let (text, failed) = p.call("fs_read", json!({"path": env.at("a.txt")})).await;
    assert!(!failed && text.contains("one"), "{text}");
    let write = json!({"path": env.at("b.txt"), "content": "two\n"});
    let (text, failed) = p.call("fs_write", write.clone()).await;
    assert!(failed && text.contains("read"), "{text}");
    assert!(!env.path("b.txt").exists());

    let access = env.engine().chat_access().await.unwrap();
    let row = access
        .iter()
        .find(|r| r.chat.site.as_deref() == Some("program"))
        .unwrap();
    assert_eq!(row.access, AccessLevel::ReadOnly);
    assert_eq!(row.chat.site_name.as_deref(), Some("Another program"));
    assert_eq!(row.chat.title.as_deref(), Some("calls itself \"editor\""));

    let id = raise(&env, AccessLevel::ReadWrite).await;
    let call = p.later("fs_write", write);
    let a = waiting(&env, 1).await;
    assert!(a[0].tab < 0);
    assert_eq!(a[0].chat.chat, id);
    answer(&env, &a[0], true).await;
    let (text, failed) = call.await.unwrap();
    assert!(!failed, "{text}");
    assert_eq!(std::fs::read_to_string(env.path("b.txt")).unwrap(), "two\n");
    // What is set for a program is not kept.
    let kept =
        std::fs::read_to_string(env.data.path().join("chat-access.json")).unwrap_or_default();
    assert!(!kept.contains("program:"), "{kept}");

    // A denied call says so and changes nothing.
    let call = p.later("fs_write", json!({"path": env.at("c.txt"), "content": "x"}));
    let a = waiting(&env, 1).await;
    answer(&env, &a[0], false).await;
    let (text, failed) = call.await.unwrap();
    assert!(failed && !env.path("c.txt").exists(), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn results_are_masked_as_a_chats_are() {
    let env = env_with_files().await;
    let key = format!("sk-proj-{}", "Ab3dEf6hIj".repeat(5));
    env.put("secrets.env", &format!("OPENAI_API_KEY={key}\n"));
    let server = start(&env).await;
    let p = server.connect("x").await;
    let (text, failed) = p
        .call("fs_read", json!({"path": env.at("secrets.env")}))
        .await;
    assert!(!failed, "{text}");
    assert!(!text.contains(&key), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn an_image_is_not_sent_to_a_program() {
    let env = env_with_files().await;
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&40u32.to_be_bytes());
    png.extend_from_slice(&30u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    png.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
    png.extend_from_slice(b"IEND");
    png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
    std::fs::write(env.path("p.png"), png).unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    let (text, _) = p.call("fs_read", json!({"path": env.at("p.png")})).await;
    assert!(
        text.contains("a connected program gets text only"),
        "{text}"
    );
    assert!(!text.contains("attached to this message"), "{text}");
    env.stop().await;
}

#[tokio::test]
async fn a_slow_answer_names_an_id_to_wait_with_and_nothing_runs_twice() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;

    let call = p.later(
        "fs_write",
        json!({"path": env.at("a.txt"), "content": "two\n", "append": true}),
    );
    let a = waiting(&env, 1).await;
    // Some time passes, and it still waits.
    env.advance(TOOL_SERVER_WAIT - Duration::from_secs(1)).await;
    assert!(!call.is_finished());
    env.advance(Duration::from_secs(2)).await;
    let (text, failed) = call.await.unwrap();
    assert!(!failed && text.contains("not decided"), "{text}");
    assert!(
        text.contains("galamay_wait") && text.contains("\"c2\""),
        "{text}"
    );

    let wait = p.later("galamay_wait", json!({"id": "c2"}));
    tokio::time::sleep(Duration::from_millis(100)).await;
    answer(&env, &a[0], true).await;
    let (done, failed) = wait.await.unwrap();
    assert!(!failed, "{done}");
    // Asking again gives the same answer and runs nothing.
    let (again, _) = p.call("galamay_wait", json!({"id": "c2"})).await;
    assert_eq!(again, done);
    assert_eq!(
        std::fs::read_to_string(env.path("a.txt")).unwrap(),
        "one\ntwo\n"
    );
    let (text, failed) = p.call("galamay_wait", json!({"id": "c99"})).await;
    assert!(failed, "{text}");
    env.stop().await;
}

#[tokio::test]
async fn the_user_stops_a_programs_work_and_nothing_more_runs_on_it() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;
    let call = p.later("fs_write", json!({"path": env.at("b.txt"), "content": "x"}));
    let a = waiting(&env, 1).await;
    env.engine().stop_task(&a[0].task).await.unwrap();
    let (text, failed) = call.await.unwrap();
    assert!(failed && text.contains("stopped"), "{text}");
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    let (text, failed) = p.call("fs_read", json!({"path": env.at("a.txt")})).await;
    assert!(failed && text.contains("connect again"), "{text}");
    // Pressed again, there is nothing left to stop.
    env.engine().stop_task(&a[0].task).await.unwrap();
    assert!(!env.path("b.txt").exists());
    env.stop().await;
}

#[tokio::test]
async fn the_user_undoes_what_a_program_changed() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;
    let call = p.later(
        "fs_write",
        json!({"path": env.at("a.txt"), "content": "changed\n", "overwrite": true}),
    );
    let a = waiting(&env, 1).await;
    answer(&env, &a[0], true).await;
    assert!(!call.await.unwrap().1);
    let task = a[0].task.clone();
    let row = history(&env, &task).await;
    assert!(row.goal.contains("another program"), "{}", row.goal);
    let report = env.engine().undo(&task, None).await.unwrap();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(std::fs::read_to_string(env.path("a.txt")).unwrap(), "one\n");
    let (text, failed) = p.call("fs_read", json!({"path": env.at("a.txt")})).await;
    assert!(failed, "{text}");
    env.stop().await;
}

#[tokio::test]
async fn bypass_counts_as_auto_for_a_program() {
    let env = env_with_files().await;
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    // Reading taints the task: Auto then asks before a delete.
    p.call("fs_read", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::Full).await;
    // Auto asks before a delete here; Bypass would not.
    let call = p.later("fs_delete", json!({"path": env.at("a.txt")}));
    let a = waiting(&env, 1).await;
    assert!(env.path("a.txt").exists());
    assert_eq!(
        env.engine()
            .would_run_without_asking(ApprovalMode::Bypass)
            .await
            .unwrap(),
        0
    );
    // Lowering and raising the mode does not decide it either.
    env.engine().set_mode(ApprovalMode::Manual).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(waiting(&env, 1).await[0].task, a[0].task);
    assert!(env.path("a.txt").exists());
    answer(&env, &a[0], false).await;
    assert!(call.await.unwrap().1);

    // What Auto runs without asking, it runs here.
    let (text, failed) = p
        .call(
            "fs_write",
            json!({"path": env.at("new.txt"), "content": "x"}),
        )
        .await;
    assert!(!failed, "{text}");
    env.stop().await;
}

// ---- the end of a connection ---------------------------------------------------

#[tokio::test]
async fn ending_a_connection_withdraws_what_waits() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;
    let call = p.later("fs_write", json!({"path": env.at("b.txt"), "content": "x"}));
    let a = waiting(&env, 1).await;
    assert_eq!(p.delete().await.status, 200);
    let (text, failed) = call.await.unwrap();
    assert!(failed, "{text}");
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    assert!(env.engine().connected_programs().await.unwrap().is_empty());
    assert!(
        env.engine()
            .chat_access()
            .await
            .unwrap()
            .iter()
            .all(|r| r.chat.site.as_deref() != Some("program"))
    );
    assert_eq!(p.raw("ping", json!({})).await.status, 404);
    assert_eq!(p.delete().await.status, 404);
    let row = history(&env, &a[0].task).await;
    assert_eq!(row.state, Some(TaskState::Stopped));
    assert!(!env.path("b.txt").exists());

    // With nothing left over the task is done, not stopped.
    let q = server.connect("y").await;
    q.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    let task = env.engine().connected_programs().await.unwrap()[0]
        .task
        .clone()
        .unwrap();
    q.delete().await;
    assert_eq!(history(&env, &task).await.state, Some(TaskState::Done));
    env.stop().await;
}

#[tokio::test]
async fn a_quiet_program_is_disconnected_after_half_an_hour() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    let q = server.connect("y").await;
    env.advance(TOOL_SERVER_IDLE - Duration::from_secs(60))
        .await;
    assert_eq!(q.raw("ping", json!({})).await.status, 200);
    env.advance(Duration::from_secs(120)).await;
    assert_eq!(p.raw("ping", json!({})).await.status, 404);
    assert_eq!(q.raw("ping", json!({})).await.status, 200);
    env.stop().await;
}

#[tokio::test]
async fn the_user_disconnects_a_program_in_the_app() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    let id = env.engine().connected_programs().await.unwrap()[0]
        .id
        .clone();
    assert!(env.engine().disconnect_program(&id).await.unwrap());
    assert!(!env.engine().disconnect_program(&id).await.unwrap());
    assert_eq!(p.raw("ping", json!({})).await.status, 404);
    env.stop().await;
}

#[tokio::test]
async fn a_command_left_running_is_stopped_when_the_connection_ends() {
    let env = env_with_files().await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Auto).await.unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::Full).await;
    let given: Vec<String> = if cfg!(windows) {
        vec!["-n".into(), "60".into(), "127.0.0.1".into()]
    } else {
        vec!["-c".into(), "60".into(), "127.0.0.1".into()]
    };
    let (program, args) = native("ping", &given);
    let p2 = p.clone();
    let cwd = env.dir();
    let call = tokio::spawn(async move {
        p2.call(
            "proc_run",
            json!({"program": program, "args": args, "cwd": cwd, "background": true}),
        )
        .await
    });
    let a = waiting(&env, 1).await;
    answer(&env, &a[0], true).await;
    let (text, failed) = call.await.unwrap();
    assert!(!failed, "{text}");
    assert!(
        env.engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .any(|p| p.running)
    );
    p.delete().await;
    for _ in 0..200 {
        if !env
            .engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .any(|p| p.running)
        {
            env.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the command still runs");
}

#[tokio::test]
async fn stopping_a_running_command_answers_the_program() {
    let env = env_with_files().await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::Full).await;
    let given: Vec<String> = if cfg!(windows) {
        vec!["-n".into(), "60".into(), "127.0.0.1".into()]
    } else {
        vec!["-c".into(), "60".into(), "127.0.0.1".into()]
    };
    let (program, args) = native("ping", &given);
    let p2 = p.clone();
    let cwd = env.dir();
    let call = tokio::spawn(async move {
        p2.call(
            "proc_run",
            json!({"program": program, "args": args, "cwd": cwd, "wait_secs": 40}),
        )
        .await
    });
    let a = waiting(&env, 1).await;
    answer(&env, &a[0], true).await;
    for _ in 0..200 {
        let running = env.engine().processes().await.unwrap();
        if running.iter().any(|p| p.running) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    env.engine().stop_task(&a[0].task).await.unwrap();
    let (text, _) = tokio::time::timeout(Duration::from_secs(20), call)
        .await
        .expect("the call was answered")
        .unwrap();
    assert!(!text.is_empty());
    assert!(
        env.engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .all(|p| !p.running)
    );
    let (text, failed) = p.call("fs_read", json!({"path": env.at("a.txt")})).await;
    assert!(failed && text.contains("connect again"), "{text}");
    env.stop().await;
}

// ---- what is not offered, names and limits ---------------------------------------

#[tokio::test]
async fn left_out_tools_do_not_exist_for_a_program() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    let names = p.names().await;
    assert!(names.contains(&"fs_read".to_owned()) && names.contains(&"galamay_wait".to_owned()));
    assert!(names.iter().all(|n| !n.contains('.')), "{names:?}");
    assert!(names.iter().all(|n| !n.starts_with("proc_")), "{names:?}");
    for gone in [
        "fs.read",
        "fs_attach",
        "todo_write",
        "todo_read",
        "plan_enter",
        "plan_submit",
        "tools_list",
        "clipboard_read",
        "screen_capture",
        "sys_info",
        "galamay_help",
        "mcp_server_tool",
        "mcp.server.tool",
        "galamay_status",
        "galamay_chat_send",
        "galamay_decide",
    ] {
        assert!(!names.contains(&gone.to_owned()), "{gone}");
        let v = p
            .raw("tools/call", json!({"name": gone, "arguments": {}}))
            .await
            .json();
        assert_eq!(v["error"]["code"], -32602, "{gone}: {v}");
    }
    let v = p.raw("approval/answer", json!({})).await.json();
    assert_eq!(v["error"]["code"], -32601);
    env.stop().await;
}

#[tokio::test]
async fn a_programs_name_is_cleaned_and_cannot_pose_as_a_chat() {
    let env = Env::new().await;
    let server = start(&env).await;
    let hostile = format!("Galamay\u{202e}\n\"; DROP <b> {}", "z".repeat(500));
    server.connect(&hostile).await;
    let programs = env.engine().connected_programs().await.unwrap();
    let chat = &programs[0].chat;
    assert_eq!(chat.site.as_deref(), Some("program"));
    assert_eq!(chat.site_name.as_deref(), Some("Another program"));
    let title = chat.title.as_deref().unwrap();
    assert!(title.starts_with("calls itself \""), "{title}");
    assert!(title.chars().count() <= 56, "{title}");
    assert!(
        !title.contains(['\u{202e}', '\n', '<', ';']) && title.matches('"').count() == 2,
        "{title}"
    );
    assert!(programs[0].id.starts_with("program:"));
    // It is not among the chats a message can be typed into.
    assert!(env.engine().chats().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn five_programs_at_once_and_four_calls_each() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let mut all = Vec::new();
    for i in 0..5 {
        all.push(server.connect(&format!("p{i}")).await);
    }
    let r = server.initialize("one more").await;
    assert!(
        r.json()["error"]["message"].as_str().unwrap().contains("5"),
        "{r:?}"
    );

    // Two of them at once, each with its own task and level.
    let (a, b) = (&all[0], &all[1]);
    let read = json!({"path": env.at("a.txt")});
    a.call("fs_stat", read.clone()).await;
    b.call("fs_stat", read.clone()).await;
    let programs = env.engine().connected_programs().await.unwrap();
    let tasks: Vec<String> = programs.iter().filter_map(|p| p.task.clone()).collect();
    assert_eq!(tasks.len(), 2);
    assert_ne!(tasks[0], tasks[1]);
    let first = programs
        .iter()
        .find(|p| p.chat.title.as_deref() == Some("calls itself \"p0\""))
        .unwrap();
    env.engine()
        .set_chat_access(&first.id, AccessLevel::ReadWrite)
        .await
        .unwrap();

    let held = a.later("fs_write", json!({"path": env.at("w.txt"), "content": "x"}));
    let ask = waiting(&env, 1).await;
    let mut queued = Vec::new();
    for _ in 0..3 {
        queued.push(a.later("fs_read", read.clone()));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (text, failed) = a.call("fs_read", read.clone()).await;
    assert!(failed && text.contains("4 calls"), "{text}");
    // The other program is not held up.
    assert!(!b.call("fs_read", read.clone()).await.1);
    assert!(
        b.call("fs_write", json!({"path": env.at("n.txt"), "content": "x"}))
            .await
            .1
    );
    answer(&env, &ask[0], true).await;
    assert!(!held.await.unwrap().1);
    for q in queued {
        let (text, failed) = q.await.unwrap();
        assert!(!failed && text.contains("one"), "{text}");
    }
    env.stop().await;
}

#[tokio::test]
async fn the_step_limit_pauses_a_programs_task_until_the_user_continues() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    let read = json!({"path": env.at("a.txt")});
    for i in 0..40 {
        let (text, failed) = p.call("fs_stat", read.clone()).await;
        assert!(!failed, "{i}: {text}");
    }
    let (text, failed) = p.call("fs_stat", read.clone()).await;
    assert!(failed && text.contains("Continue"), "{text}");
    let task = env.engine().connected_programs().await.unwrap()[0]
        .task
        .clone()
        .unwrap();
    env.engine().resume_task(&task).await.unwrap();
    assert!(!p.call("fs_stat", read).await.1);
    env.stop().await;
}

// ---- limits for all connections together -----------------------------------------

#[tokio::test]
async fn connecting_again_does_not_start_the_step_count_again() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let read = json!({"path": env.at("a.txt")});
    let p = server.connect("x").await;
    for i in 0..30 {
        let (text, failed) = p.call("fs_stat", read.clone()).await;
        assert!(!failed, "{i}: {text}");
    }
    p.delete().await;
    let q = server.connect("x").await;
    for i in 0..10 {
        let (text, failed) = q.call("fs_stat", read.clone()).await;
        assert!(!failed, "{i}: {text}");
    }
    let (text, failed) = q.call("fs_stat", read.clone()).await;
    assert!(failed && text.contains("Continue"), "{text}");

    // Leaving the paused one open and connecting again does not help either.
    let r = server.connect("x").await;
    let (text, failed) = r.call("fs_stat", read.clone()).await;
    assert!(failed && text.contains("Continue"), "{text}");
    let programs = env.engine().connected_programs().await.unwrap();
    let task = programs
        .iter()
        .filter_map(|p| p.task.clone())
        .next_back()
        .unwrap();
    q.delete().await;
    r.delete().await;
    let s = server.connect("x").await;
    let (text, failed) = s.call("fs_stat", read.clone()).await;
    assert!(failed && text.contains("Continue"), "{text}");
    let task_of_s = env.engine().connected_programs().await.unwrap()[0]
        .task
        .clone()
        .unwrap();
    assert_ne!(task, task_of_s);
    let row = history(&env, &task_of_s).await;
    assert_eq!(row.state, Some(TaskState::Paused));
    let why = row.reason.unwrap();
    assert!(why.contains("connecting again"), "{why}");

    // The user's Continue starts the count again, for later ones too.
    env.engine().resume_task(&task_of_s).await.unwrap();
    assert!(!s.call("fs_stat", read.clone()).await.1);
    s.delete().await;
    let t = server.connect("x").await;
    for i in 0..39 {
        let (text, failed) = t.call("fs_stat", read.clone()).await;
        assert!(!failed, "{i}: {text}");
    }
    t.delete().await;

    // After half an hour the calls of ended connections are forgotten.
    env.advance(TOOL_SERVER_IDLE + Duration::from_secs(60))
        .await;
    let u = server.connect("x").await;
    for i in 0..2 {
        let (text, failed) = u.call("fs_stat", read.clone()).await;
        assert!(!failed, "{i}: {text}");
    }
    env.stop().await;
}

#[tokio::test]
async fn at_most_ten_new_connections_in_ten_minutes() {
    let env = env_with_files().await;
    let server = start(&env).await;
    for _ in 0..10 {
        server.connect("x").await.delete().await;
    }
    let r = server.initialize("x").await;
    assert_eq!(r.status, 429, "{r:?}");
    assert!(r.body.contains("10 minutes"), "{r:?}");
    assert!(r.header("retry-after").is_some(), "{r:?}");
    env.advance(Duration::from_secs(601)).await;
    server.connect("x").await;
    env.stop().await;
}

/// A program that used up what all connections share does not keep others
/// out once the user has made a new token.
#[tokio::test]
async fn a_new_token_clears_what_the_old_connections_used_up() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("greedy").await;
    for _ in 0..40 {
        p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    }
    p.delete().await;
    for _ in 0..9 {
        server.connect("greedy").await.delete().await;
    }
    assert_eq!(server.initialize("x").await.status, 429);
    env.engine().new_tool_server_token().await.unwrap();
    let server = Server {
        port: server.port,
        token: env.engine().tool_server_token().await.unwrap(),
    };
    let p = server.connect("x").await;
    let (text, failed) = p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    assert!(!failed, "{text}");
    env.stop().await;
}

#[tokio::test]
async fn a_new_token_also_refuses_a_request_already_let_in() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let body = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
        "clientInfo": {"name": "late"}
    }})
    .to_string();
    let mut h = server.headers();
    h.push(("Content-Length", body.len().to_string()));
    // The head passes the token check; the body arrives after the new token.
    let head = request("POST", "/mcp", &h, b"");
    let mut s = TcpStream::connect(("127.0.0.1", server.port))
        .await
        .unwrap();
    s.write_all(&head).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    env.engine().new_tool_server_token().await.unwrap();
    s.write_all(body.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(20), s.read_to_end(&mut answer)).await;
    let answer = String::from_utf8_lossy(&answer).to_ascii_lowercase();
    assert!(answer.starts_with("http/1.1 401"), "{answer}");
    assert!(!answer.contains("mcp-session-id"), "{answer}");
    assert!(env.engine().connected_programs().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn one_connection_holds_at_most_eight_requests() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let mut all = Vec::new();
    for i in 0..5 {
        all.push(server.connect(&format!("p{i}")).await);
    }
    // Four of them hold eight requests each: a write and seven waits for it.
    let mut held = Vec::new();
    for (i, p) in all.iter().take(4).enumerate() {
        p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
        let programs = env.engine().connected_programs().await.unwrap();
        let mine = programs
            .iter()
            .find(|x| x.chat.title.as_deref() == Some(&format!("calls itself \"p{i}\"")))
            .unwrap();
        env.engine()
            .set_chat_access(&mine.id, AccessLevel::ReadWrite)
            .await
            .unwrap();
        held.push(p.later(
            "fs_write",
            json!({"path": env.at(&format!("{i}.txt")), "content": "x"}),
        ));
        waiting(&env, i + 1).await;
        for _ in 0..7 {
            held.push(p.later("galamay_wait", json!({"id": "c2"})));
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let r = all[0]
        .raw(
            "tools/call",
            json!({"name": "galamay_wait", "arguments": {"id": "c2"}}),
        )
        .await;
    assert_eq!(r.status, 200, "{r:?}");
    let why = r.json()["error"]["message"].as_str().unwrap().to_owned();
    assert!(why.contains("8 requests"), "{why}");
    // The others are not turned away.
    assert_eq!(all[4].raw("ping", json!({})).await.status, 200);
    for a in waiting(&env, 4).await {
        answer(&env, &a, false).await;
    }
    for h in held {
        h.await.unwrap();
    }
    assert!(
        !all[0]
            .call("fs_stat", json!({"path": env.at("a.txt")}))
            .await
            .1
    );
    env.stop().await;
}

// ---- a program takes a call back -------------------------------------------------

/// A call with a request id of its own, waited for elsewhere.
fn numbered(p: &Program, id: u64, name: &str, args: Value) -> JoinHandle<(String, bool)> {
    let p = p.clone();
    let body = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": name, "arguments": args}})
    .to_string();
    tokio::spawn(async move {
        let v = p
            .server
            .send("POST", Some(&p.session), body.as_bytes())
            .await
            .json();
        (
            v["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("{v}"))
                .to_owned(),
            v["result"]["isError"] == true,
        )
    })
}

async fn cancel(p: &Program, id: u64) {
    let body = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": id}})
    .to_string();
    let r = p
        .server
        .send("POST", Some(&p.session), body.as_bytes())
        .await;
    assert_eq!(r.status, 202, "{r:?}");
}

#[tokio::test]
async fn a_program_takes_back_a_call_that_has_not_run() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;
    let other = server.connect("y").await;
    let write = numbered(
        &p,
        11,
        "fs_write",
        json!({"path": env.at("b.txt"), "content": "x"}),
    );
    let a = waiting(&env, 1).await;
    let queued = numbered(&p, 12, "fs_read", json!({"path": env.at("a.txt")}));
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Another connection cannot name it.
    cancel(&other, 11).await;
    assert_eq!(waiting(&env, 1).await[0].task, a[0].task);

    cancel(&p, 12).await;
    let (text, failed) = queued.await.unwrap();
    assert!(failed && text.contains("cancelled"), "{text}");
    assert_eq!(waiting(&env, 1).await[0].task, a[0].task);

    cancel(&p, 11).await;
    let (text, failed) = write.await.unwrap();
    assert!(failed && text.contains("cancelled"), "{text}");
    assert!(env.engine().pending_approvals().await.unwrap().is_empty());
    let cards = env.engine().task_cards(&a[0].task).await.unwrap();
    let card = format!("{:?}", cards.last().unwrap());
    assert!(card.contains("Cancelled by the program"), "{card}");
    assert!(!env.path("b.txt").exists());
    // The connection goes on, and a finished request names nothing.
    cancel(&p, 11).await;
    assert!(!p.call("fs_read", json!({"path": env.at("a.txt")})).await.1);
    env.stop().await;
}

#[tokio::test]
async fn a_program_stops_its_running_command() {
    let env = env_with_files().await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::Full).await;
    let given: Vec<String> = if cfg!(windows) {
        vec!["-n".into(), "60".into(), "127.0.0.1".into()]
    } else {
        vec!["-c".into(), "60".into(), "127.0.0.1".into()]
    };
    let (program, args) = native("ping", &given);
    let call = numbered(
        &p,
        21,
        "proc_run",
        json!({"program": program, "args": args, "cwd": env.dir(), "wait_secs": 40}),
    );
    let a = waiting(&env, 1).await;
    answer(&env, &a[0], true).await;
    let running = || async {
        env.engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .any(|p| p.running)
    };
    for _ in 0..200 {
        if running().await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(running().await);
    cancel(&p, 21).await;
    tokio::time::timeout(Duration::from_secs(20), call)
        .await
        .expect("the call was not stopped")
        .unwrap();
    assert!(!running().await);
    // Its task goes on.
    assert!(!p.call("fs_stat", json!({"path": env.at("a.txt")})).await.1);
    env.stop().await;
}

#[tokio::test]
async fn off_that_cannot_be_saved_stops_the_server_and_says_so() {
    let env = Env::new().await;
    let server = start(&env).await;
    let settings = env.data.path().join(TOOL_SERVER_SETTINGS_FILE);
    std::fs::remove_file(&settings).unwrap();
    std::fs::create_dir_all(settings.join("in the way")).unwrap();
    let status = env.engine().set_tool_server(false).await.unwrap();
    assert!(!status.enabled && status.url.is_none(), "{status:?}");
    let why = status.problem.unwrap();
    assert!(why.contains("on again"), "{why}");
    assert!(env.engine().tool_server().problem.is_some());
    assert!(
        TcpStream::connect(("127.0.0.1", server.port))
            .await
            .is_err()
    );
    env.stop().await;
}

// ---- the extension, the user's commands -----------------------------------------

#[tokio::test]
async fn the_extension_sees_nothing_of_a_program_and_cannot_answer_for_it() {
    let mut env = env_with_files().await;
    let server = start(&env).await;
    let mut c = env.ready(1).await;
    let p = server.connect("x").await;
    p.call("fs_stat", json!({"path": env.at("a.txt")})).await;
    raise(&env, AccessLevel::ReadWrite).await;
    let call = p.later("fs_write", json!({"path": env.at("b.txt"), "content": "x"}));
    let a = waiting(&env, 1).await;
    let got = c.quiet(Duration::from_millis(300)).await;
    let text = Value::Array(got).to_string();
    assert!(!text.contains(&a[0].task), "{text}");

    let calls = json!([{
        "call_id": a[0].calls[0].call_id,
        "preview": a[0].calls[0].preview,
    }]);
    c.decide_raw(&a[0].task, calls, true, "once").await;
    c.error("unknown_task").await;
    c.send(json!({"type": "stop", "task": a[0].task})).await;
    c.error("unknown_task").await;
    c.send(json!({"type": "undo", "task": a[0].task})).await;
    c.error("unknown_task").await;
    // Nor can it report a tab below zero.
    c.send(json!({"type": "user_message", "tab": a[0].tab, "text": "go"}))
        .await;
    c.error("unknown_tab").await;
    assert_eq!(waiting(&env, 1).await[0].task, a[0].task);
    assert!(!env.path("b.txt").exists());

    // A page that opens again is told nothing of it either.
    drop(c);
    let mut c = env.session().await;
    let (before, _) = c.after_welcome().await;
    let text = Value::Array(before).to_string();
    assert!(!text.contains(&a[0].task), "{text}");
    answer(&env, &a[0], true).await;
    assert!(!call.await.unwrap().1);
    env.stop().await;
}

#[tokio::test]
async fn the_users_commands_are_offered_and_run_as_proc_run_does() {
    let env = env_with_files().await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    let echo: Vec<String> = vec!["hello".into(), "{word}".into()];
    let (program, args) = native("echo", &echo);
    env.engine()
        .set_my_commands(vec![SavedCommand {
            name: "say-it".into(),
            description: "Says a word".into(),
            program,
            args,
            cwd: env.dir(),
        }])
        .await
        .unwrap();
    let server = start(&env).await;
    let p = server.connect("x").await;
    let names = p.names().await;
    assert!(names.contains(&"my_say-it".to_owned()), "{names:?}");
    assert!(names.contains(&"proc_run".to_owned()), "{names:?}");
    // Read only: the command is refused as proc.run is.
    let (text, failed) = p.call("my_say-it", json!({"word": "there"})).await;
    assert!(failed, "{text}");
    raise(&env, AccessLevel::Full).await;
    let call = p.later("my_say-it", json!({"word": "there"}));
    let a = waiting(&env, 1).await;
    assert_eq!(a[0].calls[0].tool, "proc.run");
    answer(&env, &a[0], true).await;
    let (text, failed) = call.await.unwrap();
    assert!(!failed && text.contains("hello there"), "{text}");
    env.stop().await;
}

// ---- what goes wrong -------------------------------------------------------------

#[tokio::test]
async fn a_token_that_cannot_be_kept_keeps_the_server_from_starting() {
    let env = Env::new().await;
    let token = env.data.path().join(TOOL_SERVER_TOKEN_FILE);
    std::fs::create_dir_all(token.join("in the way")).unwrap();
    let status = env.engine().set_tool_server(true).await.unwrap();
    assert!(status.enabled && status.url.is_none(), "{status:?}");
    let why = status.problem.unwrap();
    assert!(why.starts_with("The tool server did not start"), "{why}");
    assert!(env.engine().tool_server_token().await.is_err());
    assert!(env.engine().new_tool_server_token().await.is_err());
    // What stands where the token belongs is removed: switching it on works.
    std::fs::remove_dir_all(&token).unwrap();
    let status = env.engine().set_tool_server(true).await.unwrap();
    assert!(
        status.url.is_some() && status.problem.is_none(),
        "{status:?}"
    );
    env.stop().await;
}

#[tokio::test]
async fn switching_it_as_it_is_and_asking_another_port_needlessly_change_nothing() {
    let env = Env::new().await;
    let off = env.engine().set_tool_server(false).await.unwrap();
    assert!(!off.enabled && off.url.is_none() && off.problem.is_none());
    assert_eq!(env.engine().new_tool_server_port().await.unwrap().url, None);
    let first = start(&env).await;
    let again = env.engine().set_tool_server(true).await.unwrap();
    assert_eq!(port_of(&again.url.unwrap()), first.port);
    let same = env.engine().new_tool_server_port().await.unwrap();
    assert_eq!(port_of(&same.url.unwrap()), first.port);
    env.stop().await;
}

/// The switch and the port are kept first: what cannot be kept is not done.
#[tokio::test]
async fn a_switch_or_a_port_that_cannot_be_saved_is_refused() {
    let mut env = Env::new().await;
    let settings = env.data.path().join(TOOL_SERVER_SETTINGS_FILE);
    std::fs::create_dir_all(settings.join("in the way")).unwrap();
    assert!(env.engine().set_tool_server(true).await.is_err());
    assert!(env.engine().tool_server().url.is_none());
    std::fs::remove_dir_all(&settings).unwrap();

    let first = start(&env).await;
    env.engine.take().unwrap().stop().await;
    let squatter = std::net::TcpListener::bind(("127.0.0.1", first.port)).unwrap();
    env.restart().await;
    std::fs::remove_file(&settings).unwrap();
    std::fs::create_dir_all(settings.join("in the way")).unwrap();
    assert!(env.engine().new_tool_server_port().await.is_err());
    let status = env.engine().tool_server();
    assert!(status.port_taken && status.url.is_none(), "{status:?}");
    drop(squatter);
    env.stop().await;
}

#[tokio::test]
async fn requests_that_name_no_connection_or_miss_a_part_are_answered_so() {
    let env = env_with_files().await;
    let server = start(&env).await;
    let p = server.connect("editor").await;
    let note = |method: &str, params: Value| {
        json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
    };
    let ready = note("notifications/initialized", json!({}));
    // A notification is taken with or without a connection, but not for one
    // that does not exist.
    assert_eq!(
        server.send("POST", None, ready.as_bytes()).await.status,
        202
    );
    let session = Some(p.session.as_str());
    assert_eq!(
        server.send("POST", session, ready.as_bytes()).await.status,
        202
    );
    assert_eq!(
        server
            .send("POST", Some("nobody"), ready.as_bytes())
            .await
            .status,
        404
    );
    for params in [json!({}), json!({"requestId": {"a": 1}})] {
        let cancel = note("notifications/cancelled", params);
        assert_eq!(
            server.send("POST", session, cancel.as_bytes()).await.status,
            202
        );
    }
    assert_eq!(server.send("DELETE", None, b"").await.status, 400);
    assert_eq!(server.send("DELETE", Some("nobody"), b"").await.status, 404);
    let unread = server.send("POST", session, b"{ not json").await;
    assert_eq!(unread.status, 400);
    assert_eq!(unread.json()["error"]["code"], -32700);

    let error = |r: Resp| r.json()["error"]["code"].clone();
    assert_eq!(error(p.raw("tools/call", json!({})).await), -32602);
    assert_eq!(
        error(
            p.raw("tools/call", json!({"name": "fs_read", "arguments": [1]}))
                .await
        ),
        -32602
    );
    assert_eq!(
        error(p.raw("tools/call", json!({"name": "no_such_tool"})).await),
        -32602
    );
    assert_eq!(error(p.raw("resources/list", json!({})).await), -32601);
    let (why, failed) = p.call("galamay_wait", json!({})).await;
    assert!(failed && why.contains("`id`"), "{why}");
    // The connection is as it was.
    assert_eq!(p.raw("ping", json!({})).await.status, 200);
    env.stop().await;
}

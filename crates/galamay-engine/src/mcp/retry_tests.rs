//! A server that failed is tried again by itself, never one that is off or
//! blocked; and what a server program is started with.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::AtomicUsize;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

/// Short waits, so a test sees every try.
fn quick() -> Limits {
    Limits {
        connect: Duration::from_secs(5),
        start: Duration::from_secs(5),
        extras: Duration::from_millis(200),
        retries: [Duration::from_millis(20); 3],
        steady: Duration::from_secs(3_600),
    }
}

struct Rig {
    mcp: Mcp,
    changed: mpsc::UnboundedReceiver<()>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(limits: Limits) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let (tx, changed) = mpsc::unbounded_channel();
        let (mcp, _) = Mcp::open_with(dir.path(), "1", tx, limits, Arc::new(|| None));
        Rig {
            mcp,
            changed,
            _dir: dir,
        }
    }

    fn set(&self, server: ServerConfig) {
        self.mcp
            .set_config(McpConfig {
                servers: vec![server],
            })
            .unwrap();
    }

    fn state(&self) -> &'static str {
        self.mcp.statuses()[0].state
    }

    fn retries(&self) -> usize {
        lock(&self.mcp.inner.live)["web"].retries
    }

    fn tried(&self) -> Instant {
        lock(&self.mcp.inner.live)["web"].tried.unwrap()
    }

    async fn until(&self, what: &str, done: impl Fn(&Rig) -> bool) {
        for _ in 0..500 {
            if done(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{what}: {:?}", self.mcp.statuses());
    }

    /// How many changes were signalled since the last look.
    fn signals(&mut self) -> usize {
        std::iter::from_fn(|| self.changed.try_recv().ok()).count()
    }
}

fn entry(transport: Value) -> ServerConfig {
    serde_json::from_value(json!({"name": "web", "transport": transport})).unwrap()
}

/// A program that is not there.
fn missing() -> ServerConfig {
    let program = if cfg!(windows) {
        "C:/galamay-no-such/s.exe"
    } else {
        "/galamay-no-such/s"
    };
    entry(json!({"kind": "stdio", "program": program}))
}

/// An MCP server on this computer. Its first `broken` greetings are answered
/// with an error; `asked` counts them all. Stopping the task stops it.
async fn server(broken: usize) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let count = count.clone();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let body: Value = loop {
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
                    _ => break Value::Null,
                }
            };
            let answer = |r: Value| json!({"jsonrpc": "2.0", "id": body["id"], "result": r});
            let (status, text) = match body["method"].as_str() {
                Some("initialize") if count.fetch_add(1, Ordering::SeqCst) < broken => (
                    "200 OK",
                    json!({"jsonrpc": "2.0", "id": body["id"], "error": {"message": "not yet"}}),
                ),
                Some("initialize") => (
                    "200 OK",
                    answer(json!({"protocolVersion": "2025-06-18",
                        "capabilities": {"tools": {}}})),
                ),
                Some("tools/list") => ("200 OK", answer(json!({"tools": [{"name": "t"}]}))),
                _ => ("202 Accepted", Value::Null),
            };
            let text = text.to_string();
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = sock.write_all(reply.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    (url, asked, task)
}

fn at(url: &str) -> ServerConfig {
    entry(json!({"kind": "http", "url": url}))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_is_tried_again_until_it_answers() {
    let (url, asked, _task) = server(5).await;
    let mut rig = Rig::new(quick());
    rig.set(at(&url));
    rig.until("ready", |r| r.state() == "ready").await;
    // More tries than a program gets.
    assert_eq!(asked.load(Ordering::SeqCst), 6);
    assert_eq!(rig.mcp.statuses()[0].error, None);
    assert!(rig.mcp.failed_servers().is_empty());
    // Said when the settings changed, when the first try failed and when it
    // worked: a try that failed again says nothing.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.signals(), 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_gets_three_tries_and_then_one_when_it_is_wanted() {
    let rig = Rig::new(quick());
    rig.set(missing());
    rig.until("tried out", |r| r.retries() == 3 && r.state() == "failed")
        .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let last = rig.tried();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.tried(), last);
    assert_eq!(rig.mcp.failed_servers(), ["web"]);
    // A call of one of its tools tries it once more, and no other word does.
    for other in ["fs.read", "mcp.other.t", "mcp.web"] {
        rig.mcp.wanted(other);
    }
    assert_eq!(rig.tried(), last);
    rig.mcp.wanted("mcp.web.t");
    assert!(rig.tried() > last);
    assert_eq!(rig.state(), "failed");
    rig.until("over", |r| !lock(&r.mcp.inner.live)["web"].trying)
        .await;
    assert_eq!(rig.retries(), 3);
    // Asked for by the user, it starts from the beginning.
    rig.mcp.reconnect("web").unwrap();
    assert_eq!(rig.state(), "connecting");
    rig.until("tried out again", |r| r.retries() == 3).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_right_after_a_try_or_during_one_starts_no_other() {
    let mut limits = quick();
    limits.retries = [Duration::from_secs(3_600); 3];
    let rig = Rig::new(limits);
    rig.set(missing());
    rig.until("failed", |r| r.state() == "failed").await;
    let last = rig.tried();
    rig.mcp.wanted("mcp.web.t");
    assert_eq!(rig.tried(), last);
    // While an attempt runs, none is added, however long ago it began.
    {
        let mut live = lock(&rig.mcp.inner.live);
        let l = live.get_mut("web").unwrap();
        l.tried = None;
        l.trying = true;
    }
    rig.mcp.wanted("mcp.web.t");
    assert!(lock(&rig.mcp.inner.live)["web"].tried.is_none());
    lock(&rig.mcp.inner.live).get_mut("web").unwrap().trying = false;
    rig.mcp.wanted("mcp.web.t");
    assert!(lock(&rig.mcp.inner.live)["web"].tried.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_switched_off_blocked_or_removed_is_not_tried_again() {
    let mut limits = quick();
    limits.retries = [Duration::from_millis(150); 3];
    let rig = Rig::new(limits);
    for (key, value, state) in [
        ("enabled", json!(false), "off"),
        ("rule", json!("block"), "blocked"),
    ] {
        rig.set(missing());
        rig.until("failed", |r| r.state() == "failed").await;
        let mut v = serde_json::to_value(missing()).unwrap();
        v[key] = value;
        rig.set(serde_json::from_value(v).unwrap());
        let last = rig.tried();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!((rig.state(), rig.tried()), (state, last));
        rig.mcp.wanted("mcp.web.t");
        assert_eq!(rig.tried(), last);
    }
    rig.set(missing());
    rig.until("failed", |r| r.state() == "failed").await;
    rig.mcp.set_config(McpConfig::default()).unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(rig.mcp.statuses().is_empty());
    // A wait that outlives the servers ends with them.
    rig.set(missing());
    rig.until("failed", |r| r.state() == "failed").await;
    let inner = Arc::downgrade(&rig.mcp.inner);
    drop(rig);
    for _ in 0..100 {
        if inner.upgrade().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(inner.upgrade().is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_a_call_cannot_reach_has_failed_and_is_tried_again() {
    let (url, _asked, task) = server(0).await;
    let mut limits = quick();
    limits.retries = [Duration::from_secs(3_600); 3];
    let rig = Rig::new(limits);
    rig.set(at(&url));
    rig.until("ready", |r| r.state() == "ready").await;
    task.abort();
    let _ = task.await;
    let mcp = rig.mcp.clone();
    let out = tokio::task::spawn_blocking(move || {
        let stop = AtomicBool::new(false);
        mcp.call(
            "web",
            "t",
            json!({}),
            &CallWatch {
                task_stop: &stop,
                call_stop: &stop,
                report: &|_, _| {},
                mask_secrets: false,
            },
        )
    })
    .await
    .unwrap();
    assert!(out.text.contains("could not be reached"), "{}", out.text);
    rig.until("failed", |r| r.state() == "failed" && r.retries() == 1)
        .await;
    assert_eq!(rig.mcp.failed_servers(), ["web"]);
    assert!(rig.mcp.external_tools().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_held_starts_its_tries_anew() {
    let (url, _asked, _task) = server(0).await;
    for (steady, retries) in [(Duration::ZERO, 1), (Duration::from_secs(3_600), 3)] {
        let mut limits = quick();
        limits.retries = [Duration::from_secs(3_600); 3];
        limits.steady = steady;
        let rig = Rig::new(limits);
        rig.set(at(&url));
        rig.until("ready", |r| r.state() == "ready").await;
        let (notes, generation) = {
            let mut live = lock(&rig.mcp.inner.live);
            let l = live.get_mut("web").unwrap();
            l.retries = 2;
            (l.notes.clone().unwrap(), l.generation)
        };
        notes.send(Note::Closed("gone".into())).unwrap();
        rig.until("failed", |r| {
            r.state() == "failed" && r.retries() == retries
        })
        .await;
        assert_eq!(rig.mcp.statuses()[0].error.as_deref(), Some("gone"));
        // A wait for a connection that is replaced by then does nothing.
        rig.mcp.retry_later("web", generation + 1);
        assert_eq!(rig.retries(), retries);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_program_is_started_with_the_path_unless_it_has_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    let path: ServerPath = Arc::new(|| Some("here".to_owned()));
    let (mcp, _) = Mcp::open_on(dir.path(), "1", tx, path);
    let given = async |transport: Value| {
        let mut s = entry(transport);
        mcp.give_path(&mut s).await;
        serde_json::to_value(s.transport).unwrap()
    };
    let program = json!({"kind": "stdio", "program": "/s"});
    assert_eq!(given(program.clone()).await["env"], json!({"PATH": "here"}));
    let own = json!({"kind": "stdio", "program": "/s", "env": {"Path": "mine"}});
    assert_eq!(given(own).await["env"], json!({"Path": "mine"}));
    let address = json!({"kind": "http", "url": "https://example.com/mcp"});
    assert!(given(address).await.get("env").is_none());
    // Without one from the node, the program gets Galamay's own.
    let (tx, _rx) = mpsc::unbounded_channel();
    let (plain, _) = Mcp::open(dir.path(), "1", tx);
    let mut s = entry(program);
    plain.give_path(&mut s).await;
    assert_eq!(serde_json::to_value(s.transport).unwrap()["env"], json!({}));
}

#[test]
fn only_what_the_server_says_is_told_as_its_words() {
    let server = entry(json!({"kind": "http", "url": "https://example.com/mcp"}));
    let page = json!({"tools": [
        {"name": "silent"},
        {"name": "says", "annotations": {"destructiveHint": true}},
        {"name": "reads", "annotations": {"readOnlyHint": true, "destructiveHint": true}},
        {"name": "harmless", "annotations": {"destructiveHint": false}},
    ]});
    let (mut tools, mut skipped) = (Vec::new(), Vec::new());
    take_tools(&server, &page, &mut tools, &mut skipped);
    let got: Vec<(bool, bool)> = tools
        .iter()
        .map(|t| (t.destructive, t.says_destructive))
        .collect();
    assert_eq!(
        got,
        [(true, false), (true, true), (false, false), (false, false)]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_retry_reads_the_settings_as_they_are_when_it_begins() {
    let mut limits = quick();
    limits.retries = [Duration::from_secs(3_600); 3];
    let mut rig = Rig::new(limits);
    rig.set(missing());
    rig.until("failed", |r| r.state() == "failed").await;
    let last = rig.tried();
    rig.signals();
    // The settings are replaced before the connections follow them: a retry
    // that runs in between starts nothing that was switched off or removed.
    let mut off = missing();
    off.enabled = false;
    let mut blocked = missing();
    blocked.rule = ServerRule::Block;
    for servers in [vec![off], vec![blocked], Vec::new()] {
        *lock(&rig.mcp.inner.config) = McpConfig { servers };
        // Taken on its own: the lock must be free again for the call.
        let generation = lock(&rig.mcp.inner.live)["web"].generation;
        rig.mcp.try_again("web", Some(generation));
        assert_eq!((rig.tried(), rig.signals()), (last, 0));
    }
    // Nor does it make an entry for a server the connections no longer hold.
    *lock(&rig.mcp.inner.config) = McpConfig {
        servers: vec![missing()],
    };
    lock(&rig.mcp.inner.live).remove("web");
    rig.mcp.try_again("web", None);
    assert!(lock(&rig.mcp.inner.live).is_empty());
    assert!(rig.mcp.reconnect("gone").is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_listed_after_another_server_still_gets_only_three_tries() {
    let rig = Rig::new(quick());
    let mut first = missing();
    first.name = "aaa".into();
    first.enabled = false;
    rig.mcp
        .set_config(McpConfig {
            servers: vec![first, missing()],
        })
        .unwrap();
    rig.until("three tries", |r| {
        r.retries() == 3 && !lock(&r.mcp.inner.live)["web"].trying
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(rig.retries(), 3);
}

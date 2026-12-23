//! `galamayd` as a child process: commands on stdin, events on stdout, and
//! the extension's side over a real WebSocket.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};
use tokio::sync::mpsc;

struct Daemon {
    child: Child,
    stdin: Option<ChildStdin>,
    out: mpsc::UnboundedReceiver<Value>,
    seen: Vec<Value>,
}

impl Daemon {
    fn start(data: &std::path::Path) -> Daemon {
        let mut child = Command::new(env!("CARGO_BIN_EXE_galamayd"))
            .arg("--data")
            .arg(data)
            .arg("--port")
            .arg("0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let stdin = child.stdin.take();
        let (tx, out) = mpsc::unbounded_channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let v: Value = serde_json::from_str(&line)
                    .unwrap_or_else(|e| panic!("stdout line is not JSON ({e}): {line}"));
                if tx.send(v).is_err() {
                    break;
                }
            }
        });
        Daemon {
            child,
            stdin,
            out,
            seen: Vec::new(),
        }
    }

    fn cmd(&mut self, v: Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }

    fn line(&mut self, s: &str) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{s}").unwrap();
        stdin.flush().unwrap();
    }

    async fn expect(&mut self, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.seen.iter().position(&pred) {
            return self.seen.remove(i);
        }
        let r = tokio::time::timeout(WAIT, async {
            loop {
                match self.out.recv().await {
                    Some(v) if pred(&v) => return Some(v),
                    Some(v) => self.seen.push(v),
                    None => return None,
                }
            }
        })
        .await;
        match r {
            Ok(Some(v)) => v,
            _ => panic!("no {what} on stdout; got {:#?}", self.seen),
        }
    }

    async fn event(&mut self, name: &str) -> Value {
        self.expect(name, |v| v["event"] == name).await
    }

    async fn reply(&mut self, cmd: &str) -> Value {
        self.expect(cmd, |v| v["event"] == "reply" && v["cmd"] == cmd)
            .await
    }

    /// Sends a command and returns its successful result.
    async fn ok(&mut self, v: Value) -> Value {
        let name = v["cmd"].as_str().unwrap().to_owned();
        self.cmd(v);
        let r = self.reply(&name).await;
        assert_eq!(r["ok"], true, "{r}");
        r["result"].clone()
    }

    async fn exit_code(mut self) -> Option<i32> {
        drop(self.stdin.take());
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code();
            }
            if std::time::Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("galamayd did not exit");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

#[tokio::test]
async fn galamayd_drives_a_whole_task_over_stdin_and_stdout() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    std::fs::write(root.path().join("a.txt"), "alpha").unwrap();
    let before = snapshot(root.path());

    let mut d = Daemon::start(data.path());
    let port = d.event("listening").await["port"].as_u64().unwrap();
    let port = u16::try_from(port).unwrap();

    // Commands that change nothing.
    let status = d.ok(json!({"cmd": "status", "id": 7})).await;
    assert_eq!(status["port"], port);
    assert_eq!(status["connected"], false);
    let scope = d
        .ok(json!({"cmd": "add_scope", "path": dir, "access": "read_write"}))
        .await;
    assert_eq!(scope["access"], "read_write");
    assert_eq!(
        d.ok(json!({"cmd": "scopes"}))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Pairing: the code comes on stdout.
    d.cmd(json!({"cmd": "pair"}));
    let code = d.event("pairing_code").await;
    assert_eq!(code["expires_in_secs"], 120);
    let code = code["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let token = c.pair_exchange(port, &code).await.unwrap();
    // The pairing is stored, and reported, once the session exchange on the
    // same connection confirms the new key.
    let welcome = c.hello(port, &token).await.unwrap();
    assert_eq!(d.event("paired").await["origin"], ORIGIN);
    let closed = d.event("pairing_closed").await;
    assert_eq!(closed["cause"], "paired");
    assert_eq!(closed["reason"], "An extension paired.");
    assert_eq!(welcome["app_version"], env!("CARGO_PKG_VERSION"));
    // Both apps read the path style from the same source.
    let style = if cfg!(windows) { "windows" } else { "posix" };
    assert_eq!(welcome["path_style"], style);
    assert_eq!(d.ok(json!({"cmd": "status"})).await["path_style"], style);
    assert_eq!(d.event("connection").await["connected"], true);

    // A step that needs approval, approved from stdin.
    c.chat_ready(1).await;
    c.user(1, "Make a folder").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": format!("{dir}/New")}}]),
    )
    .await;
    let pending = d.event("approval_pending").await;
    let task = pending["task"].as_str().unwrap().to_owned();
    assert_eq!(pending["calls"][0]["call_id"], "c1");
    let preview = pending["calls"][0]["preview"].as_str().unwrap().to_owned();
    assert_eq!(preview.len(), 43);
    let approvals = d.ok(json!({"cmd": "approvals"})).await;
    assert_eq!(approvals[0]["task"], task.as_str());
    assert_eq!(approvals[0]["calls"][0]["preview"], preview.as_str());
    let live = d.ok(json!({"cmd": "live_tasks"})).await;
    assert_eq!(live[0]["goal"], "Make a folder");
    // The old form, with bare call ids, is refused and decides nothing.
    d.cmd(json!({"cmd": "decide", "task": task, "call_ids": ["c1"], "allow": true}));
    let r = d.reply("decide").await;
    assert_eq!(r["ok"], false);
    assert!(r["error"].as_str().unwrap().contains("call_ids"), "{r}");
    // A preview that is not the one shown decides nothing either.
    let wrong = "A".repeat(43);
    d.cmd(json!({"cmd": "decide", "task": task,
        "calls": [{"call_id": "c1", "preview": wrong}], "allow": true}));
    let r = d.reply("decide").await;
    assert_eq!(r["ok"], false, "{r}");
    assert_eq!(
        d.ok(json!({"cmd": "approvals"})).await[0]["task"],
        task.as_str()
    );
    d.ok(json!({"cmd": "decide", "task": task,
        "calls": [{"call_id": "c1", "preview": preview}], "allow": true}))
        .await;
    let st = c.send_text(1).await;
    assert_eq!(status_of(st["text"].as_str().unwrap(), "c1"), "ok");
    c.deliver(&st).await;
    assert!(root.path().join("New").is_dir());
    c.reply(1, 2, "Done.").await;
    c.task_state("done").await;

    // Journal, tasks and undo.
    let tasks = d.ok(json!({"cmd": "tasks"})).await;
    let t = tasks
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == task.as_str())
        .unwrap()
        .clone();
    assert_eq!(t["goal"], "Make a folder");
    assert_eq!(t["state"], "done");
    assert_eq!(t["journal"]["steps"], 1, "{t}");
    let journal = d.ok(json!({"cmd": "journal", "task": task})).await;
    assert_eq!(journal.as_array().unwrap().len(), 1);
    let undo = d.ok(json!({"cmd": "undo", "task": task})).await;
    assert_eq!(undo["restored"], 1);
    assert_eq!(snapshot(root.path()), before);

    // Errors are replies, not crashes.
    d.line("this is not json");
    let r = d
        .expect("parse error", |v| v["event"] == "reply" && v["ok"] == false)
        .await;
    assert!(r["error"].as_str().unwrap().contains("not JSON"));
    d.cmd(json!({"cmd": "fly"}));
    let r = d.reply("fly").await;
    assert_eq!(r["ok"], false);
    d.cmd(json!({"cmd": "undo", "task": "t-none", "id": "u1"}));
    let r = d.reply("undo").await;
    assert_eq!(r["ok"], false);
    assert_eq!(r["id"], "u1");
    d.cmd(json!({"cmd": "decide", "task": task,
        "calls": [{"call_id": "c1", "preview": preview}], "allow": true}));
    assert_eq!(d.reply("decide").await["ok"], false);

    // Unpair closes the session.
    assert_eq!(d.ok(json!({"cmd": "unpair"})).await, true);
    assert_eq!(c.closed_with().await, Some(1008));
    let preview = d.ok(json!({"cmd": "scope_removal", "path": dir})).await;
    assert_eq!(preview["changes"][0]["kind"], "removed", "{preview}");
    assert_eq!(
        preview["changes"][0]["after"]["access"], "none",
        "{preview}"
    );
    assert_eq!(
        d.ok(json!({"cmd": "scopes"}))
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let removed = d.ok(json!({"cmd": "remove_scope", "path": dir})).await;
    assert_eq!(removed["changes"][0]["kind"], "removed", "{removed}");
    assert!(
        removed["message"]
            .as_str()
            .unwrap()
            .starts_with("Galamay can no longer"),
        "{removed}"
    );
    assert_eq!(
        d.ok(json!({"cmd": "scopes"}))
            .await
            .as_array()
            .unwrap()
            .len(),
        0
    );

    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    d.event("stopped").await;
    assert_eq!(d.exit_code().await, Some(0));
}

/// The approval mode over stdin and stdout: read it, set it, see the
/// change as an event, and what a restart keeps.
#[tokio::test]
async fn galamayd_reads_and_sets_the_approval_mode() {
    let data = tempfile::tempdir().unwrap();
    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    assert_eq!(d.ok(json!({"cmd": "mode"})).await, "manual");
    assert_eq!(d.ok(json!({"cmd": "status"})).await["mode"], "manual");
    assert_eq!(
        d.ok(json!({"cmd": "would_run_without_asking", "mode": "bypass"}))
            .await,
        0
    );
    assert_eq!(
        d.ok(json!({"cmd": "set_mode", "mode": "auto"})).await,
        "auto"
    );
    let ev = d.event("mode_changed").await;
    assert_eq!(
        (&ev["mode"], &ev["previous"], &ev["by"]),
        (&json!("auto"), &json!("manual"), &json!("app"))
    );
    assert_eq!(d.ok(json!({"cmd": "status"})).await["mode"], "auto");
    d.cmd(json!({"cmd": "set_mode", "mode": "everything"}));
    assert_eq!(d.reply("set_mode").await["ok"], false);
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    assert_eq!(d.exit_code().await, Some(0));

    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    assert_eq!(d.ok(json!({"cmd": "mode"})).await, "auto");
    d.ok(json!({"cmd": "set_mode", "mode": "bypass"})).await;
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    assert_eq!(d.exit_code().await, Some(0));

    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    assert_eq!(d.ok(json!({"cmd": "mode"})).await, "manual");
    drop(d);
}

#[tokio::test]
async fn galamayd_stops_cleanly_at_end_of_input() {
    let data = tempfile::tempdir().unwrap();
    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    d.cmd(json!({"cmd": "cancel_pairing"}));
    assert_eq!(d.reply("cancel_pairing").await["result"], false);
    drop(d.stdin.take());
    d.event("stopped").await;
    assert_eq!(d.exit_code().await, Some(0));
    // The data folder is free again: a new engine can open it.
    let d2 = Daemon::start(data.path());
    let mut d2 = d2;
    d2.event("listening").await;
    assert_eq!(d2.exit_code().await, Some(0));
}

#[tokio::test]
async fn a_task_cut_off_by_a_crash_is_failed_after_the_restart() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    let mut d = Daemon::start(data.path());
    let port = u16::try_from(d.event("listening").await["port"].as_u64().unwrap()).unwrap();
    d.ok(json!({"cmd": "add_scope", "path": dir, "access": "read_write"}))
        .await;
    d.cmd(json!({"cmd": "pair"}));
    let code = d.event("pairing_code").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    c.pair(port, &code).await.unwrap();
    c.chat_ready(1).await;
    c.user(1, "Make a folder C").await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": format!("{dir}/C")}}]),
    )
    .await;
    let task = d.event("approval_pending").await["task"]
        .as_str()
        .unwrap()
        .to_owned();
    // No orderly stop: the process is killed with the task open.
    drop(c);
    drop(d);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    let tasks = d.ok(json!({"cmd": "tasks"})).await;
    let t = &tasks[0];
    assert_eq!(t["id"], task.as_str(), "{tasks}");
    assert_eq!(t["goal"], "Make a folder C");
    assert_eq!(t["state"], "failed");
    assert!(t["reason"].as_str().unwrap().contains("stopped"), "{t}");
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    assert_eq!(d.exit_code().await, Some(0));
}

/// galamayd on `data` with `dir` granted, paired, and a session with tab 1
/// ready. Returns the daemon, its port, the link key and the session.
async fn paired_daemon(data: &std::path::Path, dir: &str) -> (Daemon, u16, [u8; 32], Client) {
    let mut d = Daemon::start(data);
    let port = u16::try_from(d.event("listening").await["port"].as_u64().unwrap()).unwrap();
    d.ok(json!({"cmd": "add_scope", "path": dir, "access": "read_write"}))
        .await;
    d.cmd(json!({"cmd": "pair"}));
    let code = d.event("pairing_code").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let key = c.pair(port, &code).await.unwrap();
    c.chat_ready(1).await;
    (d, port, key, c)
}

/// Kills `d` (no orderly stop), starts galamayd again on `data`, and opens
/// a session with `key`. Returns the new daemon, the session and what came
/// after its `welcome`.
async fn killed_and_back(
    d: Daemon,
    c: Client,
    data: &std::path::Path,
    key: &[u8; 32],
) -> (Daemon, Client, Vec<Value>, Value) {
    drop(c);
    drop(d);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut d = Daemon::start(data);
    let port = u16::try_from(d.event("listening").await["port"].as_u64().unwrap()).unwrap();
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    c.hello(port, key).await.unwrap();
    let (before, synced) = c.after_welcome().await;
    (d, c, before, synced)
}

/// The one `task_state` after a restart says the crash failed the task, and
/// nothing else of it came: no cards, no approval.
fn failed_by_the_crash(before: &[Value], synced: &Value, task: &str) {
    assert_eq!(synced["tasks"], 1, "{before:?}");
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(before[0]["type"], "task_state");
    assert_eq!(before[0]["task"], task);
    assert_eq!(before[0]["state"], "failed");
    assert_eq!(
        before[0]["reason"],
        "Galamay stopped before this task ended."
    );
}

#[tokio::test]
async fn after_a_kill_with_an_approval_waiting_the_extension_learns_the_task_failed() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    let (d, _, key, mut c) = paired_daemon(data.path(), &dir).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": format!("{dir}/A")}}]),
    )
    .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    let (mut d, mut c, before, synced) = killed_and_back(d, c, data.path(), &key).await;
    failed_by_the_crash(&before, &synced, &task);
    // The old approval decides nothing, and nothing runs.
    c.decide(&task, &["c1"], true, "once").await;
    c.error("unknown_task").await;
    c.chat_ready(1).await;
    c.none_of("approval").await;
    assert!(!root.path().join("A").exists());
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
}

#[tokio::test]
async fn after_a_kill_with_a_batch_half_decided_nothing_of_it_runs() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    let (d, _, key, mut c) = paired_daemon(data.path(), &dir).await;
    c.calls(
        1,
        1,
        json!([
            {"id": "c1", "tool": "fs.mkdir", "args": {"path": format!("{dir}/A")}},
            {"id": "c2", "tool": "fs.mkdir", "args": {"path": format!("{dir}/B")}},
        ]),
    )
    .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c1"], true, "once").await;
    c.sync().await;
    let (mut d, mut c, before, synced) = killed_and_back(d, c, data.path(), &key).await;
    failed_by_the_crash(&before, &synced, &task);
    c.decide(&task, &["c2"], true, "once").await;
    c.error("unknown_task").await;
    c.chat_ready(1).await;
    c.none_of("send_text").await;
    assert!(!root.path().join("A").exists() && !root.path().join("B").exists());
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
}

#[tokio::test]
async fn a_reply_sent_again_after_a_kill_does_nothing() {
    // The extension may send an `assistant_done` again after it reconnects
    // to a restarted engine, from its outbox. The task it belonged to is
    // failed by the restart, so the reply would start a new task; the
    // handled replies and accepted calls are kept on disk, so it starts
    // nothing, whether it held calls or a tool call that could not be read.
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    let (d, _, key, mut c) = paired_daemon(data.path(), &dir).await;
    let write = json!([{"id": "c1", "tool": "fs.write", "args": {"path": format!("{dir}/x.txt"), "content": "once"}}]);
    let list = json!([{"id": "c1", "tool": "fs.list", "args": {"path": dir}}]);
    c.calls(1, 1, write.clone()).await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    c.calls(1, 2, list.clone()).await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // A reply whose tool call cannot be read: its note goes into the chat.
    let bad = "```galamay\n{\"calls\": [ {\"id\": \"c1\", \"tool\": \n```";
    c.reply(1, 3, bad).await;
    let st = c.send_text(1).await;
    assert!(
        st["text"].as_str().unwrap().contains("could not be read"),
        "{st}"
    );
    c.deliver(&st).await;
    std::fs::write(root.path().join("x.txt"), "changed by the user").unwrap();

    let (mut d, mut c, before, synced) = killed_and_back(d, c, data.path(), &key).await;
    failed_by_the_crash(&before, &synced, &task);
    c.chat_ready(1).await;
    // The replies again, exactly as before: no task, no approval, no text,
    // and no format-error note typed a second time.
    c.calls(1, 1, write).await;
    c.calls(1, 2, list.clone()).await;
    c.reply(1, 3, bad).await;
    let got = c.quiet(QUIET).await;
    assert!(
        !got.iter().any(|v| matches!(
            v["type"].as_str(),
            Some("task_state" | "approval" | "send_text" | "cards")
        )),
        "{got:#?}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("x.txt")).unwrap(),
        "changed by the user"
    );
    // A new turn still runs.
    c.calls(1, 4, list).await;
    let st = c.send_text(1).await;
    assert_ne!(st["task"], task.as_str());
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
}

#[tokio::test]
async fn after_a_kill_with_a_task_running_its_text_is_not_typed_again() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    std::fs::write(root.path().join("a.txt"), "alpha").unwrap();
    let (d, _, key, mut c) = paired_daemon(data.path(), &dir).await;
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.list", "args": {"path": dir}}]),
    )
    .await;
    // The results wait for their delivery when the engine is killed.
    let st = c.send_text(1).await;
    let task = st["task"].as_str().unwrap().to_owned();
    let (mut d, mut c, before, synced) = killed_and_back(d, c, data.path(), &key).await;
    failed_by_the_crash(&before, &synced, &task);
    c.chat_ready(1).await;
    c.none_of("send_text").await;
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
}

#[tokio::test]
async fn galamayd_refuses_bad_arguments() {
    let out = Command::new(env!("CARGO_BIN_EXE_galamayd"))
        .arg("--port")
        .arg("nope")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = Command::new(env!("CARGO_BIN_EXE_galamayd"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// The app owner's side ends a pairing lock over stdin, and nothing on the
/// link does.
#[tokio::test]
async fn galamayd_ends_the_pairing_lock_over_stdin_and_the_link_cannot() {
    let data = tempfile::tempdir().unwrap();
    let mut d = Daemon::start(data.path());
    let port = u16::try_from(d.event("listening").await["port"].as_u64().unwrap()).unwrap();
    assert_eq!(
        d.ok(json!({"cmd": "unlock_pairing"})).await,
        false,
        "nothing to end yet"
    );
    d.cmd(json!({"cmd": "pair"}));
    let code = d.event("pairing_code").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let wrong = format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000);
    for _ in 0..5 {
        let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
        assert!(c.pair(port, &wrong).await.is_err());
    }
    let ev = d.event("pairing_locked").await;
    assert_eq!(ev["remaining_secs"], 60, "{ev}");
    assert!(d.ok(json!({"cmd": "status"})).await["pairing_lock"].is_object());
    // A new code is refused while the lock runs.
    d.cmd(json!({"cmd": "pair"}));
    let r = d.reply("pair").await;
    assert_eq!(r["ok"], false, "{r}");
    assert!(r["error"].as_str().unwrap().contains("locked"), "{r}");

    // The link has no message for it: a made-up one is refused, and the lock
    // stays.
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    let id = c.send(json!({"type": "unlock_pairing"})).await;
    assert_eq!(c.answer_to(&id).await.unwrap()["type"], "error");
    c.close().await;
    assert!(d.ok(json!({"cmd": "status"})).await["pairing_lock"].is_object());

    // The owner's side ends it, once, and a new code pairs.
    assert_eq!(d.ok(json!({"cmd": "unlock_pairing"})).await, true);
    d.event("pairing_unlocked").await;
    assert_eq!(d.ok(json!({"cmd": "unlock_pairing"})).await, false);
    assert!(d.ok(json!({"cmd": "status"})).await["pairing_lock"].is_null());
    d.cmd(json!({"cmd": "pair"}));
    let code = d.event("pairing_code").await["code"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut c = Client::connect(port, Some(ORIGIN)).await.unwrap();
    c.pair(port, &code).await.unwrap();
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    assert_eq!(d.exit_code().await, Some(0));
}

/// Every setting and every process command of the desktop app can be given on
/// stdin, and what cannot be done is answered with the reason.
#[tokio::test]
async fn galamayd_takes_the_settings_and_process_commands() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let dir = fwd(root.path());
    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    d.ok(json!({"cmd": "add_scope", "path": dir, "access": "read_write"}))
        .await;
    let scope = d
        .ok(json!({"cmd": "set_commands", "path": dir, "on": true}))
        .await;
    assert_eq!(scope["commands"], true, "{scope}");
    assert_eq!(d.ok(json!({"cmd": "processes"})).await, json!([]));
    assert_eq!(d.ok(json!({"cmd": "clear_process_logs"})).await, 0);
    for cmd in [
        json!({"cmd": "process_output", "id": "p9"}),
        json!({"cmd": "stop_process", "id": "p9"}),
        json!({"cmd": "more_time", "id": "p9", "secs": 5}),
        json!({"cmd": "to_background", "id": "p9"}),
        json!({"cmd": "set_process_limit", "id": "p9"}),
        json!({"cmd": "reconnect_mcp_server", "name": "p9"}),
        json!({"cmd": "set_chat_role", "chat": "chat1", "role": "Nobody"}),
        json!({"cmd": "stop_task", "task": "p9"}),
    ] {
        let name = cmd["cmd"].as_str().unwrap().to_owned();
        d.cmd(cmd);
        let r = d.reply(&name).await;
        assert_eq!(r["ok"], false, "{r}");
        let why = r["error"].as_str().unwrap();
        assert!(why.contains("p9") || why.contains("Nobody"), "{r}");
    }
    let mut process = d.ok(json!({"cmd": "process_settings"})).await;
    process["max_wait_secs"] = json!(120);
    let set = d
        .ok(json!({"cmd": "set_process_settings", "settings": process}))
        .await;
    assert_eq!(set["max_wait_secs"], 120);
    let files = json!({"long_results_as_file": true, "ai_attachments": false});
    d.ok(json!({"cmd": "set_attachment_settings", "settings": files}))
        .await;
    assert_eq!(d.ok(json!({"cmd": "attachment_settings"})).await, files);
    let config = d.ok(json!({"cmd": "mcp_config"})).await;
    d.ok(json!({"cmd": "set_mcp_config", "config": config}))
        .await;
    assert_eq!(d.ok(json!({"cmd": "mcp_servers"})).await, json!([]));
    d.ok(json!({"cmd": "set_roles", "roles": [
        {"name": "Reader", "words": "Only read.", "access": "read_only", "off": []}]}))
        .await;
    assert_eq!(d.ok(json!({"cmd": "roles"})).await[0]["name"], "Reader");
    d.ok(json!({"cmd": "set_chat_role", "chat": "chat1", "role": "Reader"}))
        .await;
    d.ok(json!({"cmd": "set_my_commands", "commands": []}))
        .await;
    assert_eq!(d.ok(json!({"cmd": "my_commands"})).await, json!([]));
    d.ok(json!({"cmd": "set_prompts", "prompts": []})).await;
    assert_eq!(d.ok(json!({"cmd": "prompts"})).await, json!([]));
    // The old form of a decision is refused whatever comes with it.
    d.cmd(json!({"cmd": "decide", "task": "t", "calls": [], "call_ids": [], "allow": true}));
    let r = d.reply("decide").await;
    assert!(
        r["error"].as_str().unwrap().contains("no longer accepted"),
        "{r}"
    );
    d.cmd(json!({"cmd": "shutdown"}));
    d.reply("shutdown").await;
    assert_eq!(d.exit_code().await, Some(0));
}

/// A line that cannot be read is answered and the next one is taken.
#[tokio::test]
async fn galamayd_answers_lines_it_cannot_read_and_goes_on() {
    let data = tempfile::tempdir().unwrap();
    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    let stdin = d.stdin.as_mut().unwrap();
    stdin.write_all(&vec![b'x'; 1024 * 1024 + 1]).unwrap();
    stdin.write_all(b"\n\n   \n\xff\xfe\n").unwrap();
    stdin.write_all(b"{\"cmd\":\"mode\"}\r\n").unwrap();
    stdin.flush().unwrap();
    for words in ["longer than 1 MiB", "not valid UTF-8"] {
        let r = d
            .expect(words, |v| v["ok"] == false && v["cmd"].is_null())
            .await;
        assert!(r["error"].as_str().unwrap().contains(words), "{r}");
    }
    assert_eq!(d.reply("mode").await["result"], "manual");
    // The last line needs no line end.
    let stdin = d.stdin.as_mut().unwrap();
    stdin.write_all(b"{\"cmd\":\"status\"}").unwrap();
    drop(d.stdin.take());
    assert_eq!(d.reply("status").await["ok"], true);
    assert_eq!(d.exit_code().await, Some(0));
}

#[tokio::test]
async fn galamayd_says_what_is_wrong_with_its_arguments() {
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_galamayd"))
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stderr), text(&out.stdout))
    };
    let (code, err, _) = run(&["--help"]);
    assert_eq!(code, Some(2));
    assert!(err.starts_with("usage: galamayd"), "{err}");
    let (code, err, _) = run(&["--colour"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("unknown argument --colour"), "{err}");
    // A data folder that cannot be made: the reason comes on stdout.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a-file");
    std::fs::write(&file, "x").unwrap();
    let (code, _, out) = run(&["--data", &file.to_string_lossy(), "--port", "0"]);
    assert_eq!(code, Some(1));
    let line: Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    assert_eq!(line["event"], "fatal", "{out}");
}

/// What the engine found wrong at its start is said on stdout too, and the
/// home folder is shown in full when that was asked for.
#[tokio::test]
async fn galamayd_reports_what_was_wrong_at_the_start() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(galamay_engine::MODE_FILE), "damaged").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_galamayd"))
        .arg("--data")
        .arg(data.path())
        .args(["--port", "0", "--full-home-paths"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains("approval mode record"), "{out}");
}

/// When nothing reads its output any more, the daemon still does what it is
/// told and ends when its input does.
#[tokio::test]
async fn galamayd_ends_when_nobody_reads_its_output() {
    let data = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_galamayd"))
        .arg("--data")
        .arg(data.path())
        .args(["--port", "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let mut stdin = child.stdin.take().unwrap();
    for _ in 0..3 {
        writeln!(stdin, "{}", json!({"cmd": "set_mode", "mode": "auto"})).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(stdin);
    let deadline = std::time::Instant::now() + WAIT;
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() > deadline {
            let _ = child.kill();
            panic!("galamayd did not exit");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(child.wait().unwrap().code(), Some(0));
    // The command was carried out all the same.
    let mut d = Daemon::start(data.path());
    d.event("listening").await;
    assert_eq!(d.ok(json!({"cmd": "mode"})).await, "auto");
}

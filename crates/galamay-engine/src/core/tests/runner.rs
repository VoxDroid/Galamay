//! A batch that runs when something changes under it: the node stops working,
//! the user lowers what the chat may do, or what a command needs is gone.
//! Each kind of call must say so and must not act.

use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;

use galamay_node::{Checkpoint, ExternalTool};
use galamay_protocol::access::{AccessLevel, ToolGroup};
use galamay_protocol::extras::ExtraTools;
use serde_json::{Value, json};

use super::super::*;
use super::handlers::break_node;
use super::rig::{Rig, fwd};

/// A session with commands, the machine facts and one server tool on, in
/// Bypass: calls run as soon as they are planned.
fn open() -> Rig {
    let mut r = Rig::ready();
    r.grant();
    let dir = fwd(r.root.path());
    r.core.node.set_commands(&dir, true).unwrap();
    r.core
        .node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            ..ExtraTools::default()
        })
        .unwrap();
    r.core
        .node
        .set_external_tools(vec![ExternalTool {
            name: "mcp.s.t".into(),
            server: "s".into(),
            tool: "t".into(),
            signature: "()".into(),
            description: "A tool.".into(),
            allow: true,
            server_allow: true,
            read_only: false,
            destructive: false,
        }])
        .unwrap();
    r.core
        .set_mode(ApprovalMode::Bypass, ModeSource::App, None)
        .unwrap();
    r.sent();
    r
}

fn call(tool: &str, args: Value) -> Value {
    json!({"id": "c1", "tool": tool, "args": args})
}

fn shell_line(r: &Rig) -> Value {
    call(
        "proc.shell",
        json!({"command": "echo hi", "cwd": fwd(r.root.path()), "terminal": "t"}),
    )
}

fn command(r: &Rig, dir: &str) -> Value {
    let (program, args) = if cfg!(windows) {
        ("cmd", json!(["/c", "echo hi"]))
    } else {
        ("sh", json!(["-c", "echo hi"]))
    };
    let cwd = if dir.is_empty() {
        fwd(r.root.path())
    } else {
        r.at(dir)
    };
    call(
        "proc.run",
        json!({"program": program, "args": args, "cwd": cwd}),
    )
}

/// A command in the background that answers each line it reads.
fn echoer(r: &Rig) -> Value {
    let (program, args) = if cfg!(windows) {
        (
            "powershell",
            json!([
                "-NoProfile",
                "-Command",
                "'ready'; while ($null -ne ($l = [Console]::In.ReadLine())) { 'got ' + $l }"
            ]),
        )
    } else {
        (
            "sh",
            json!([
                "-c",
                "echo ready; while read -r l; do echo \"got $l\"; done"
            ]),
        )
    };
    call(
        "proc.run",
        json!({"program": program, "args": args, "cwd": fwd(r.root.path()),
            "background": true, "input": true, "wait_secs": 30, "until": "ready"}),
    )
}

fn typing() -> Value {
    call(
        "proc.write",
        json!({"id": "p1", "text": "secret", "wait_secs": 0}),
    )
}

fn restart() -> Value {
    call("proc.restart", json!({"id": "p1"}))
}

fn sys_info() -> Value {
    call("sys.info", json!({}))
}

fn server() -> Value {
    call("mcp.s.t", json!({}))
}

/// The AI's call of `turn`, planned and not yet run.
async fn planned(r: &mut Rig, turn: u64, c: Value) -> JobMsg {
    r.calls(1, turn, json!([c]));
    r.next_job().await
}

/// The results typed into the chat; the page takes them.
async fn results(r: &mut Rig) -> String {
    let st = r.message("send_text").await;
    r.frame(json!({"type": "delivery", "re": st["id"], "ok": true}));
    st["text"].as_str().unwrap().to_owned()
}

async fn run(r: &mut Rig, turn: u64, c: Value) -> String {
    let p = planned(r, turn, c).await;
    r.core.on_job(p);
    results(r).await
}

fn running(r: &Rig) -> usize {
    r.core.procs.list().iter().filter(|p| p.running).count()
}

/// Every running command of the test is ended.
fn end_processes(r: &mut Rig) {
    let tasks: Vec<String> = r.core.tasks.keys().cloned().collect();
    for t in tasks {
        r.core.procs.stop_task(&t);
    }
}

#[tokio::test]
async fn a_node_that_stops_working_runs_nothing() {
    for (tool, words) in [
        ("fs.write", "Nothing was run: "),
        ("proc.run", "Nothing was run: "),
        ("proc.shell", "Nothing was run: "),
        ("sys.info", "Nothing was run: "),
        ("mcp.s.t", "Nothing was sent: "),
    ] {
        let mut r = open();
        let c = match tool {
            "fs.write" => r.write("c1", "a.txt"),
            "proc.run" => command(&r, ""),
            "proc.shell" => shell_line(&r),
            "sys.info" => sys_info(),
            _ => server(),
        };
        let p = planned(&mut r, 1, c).await;
        break_node(&r);
        r.core.on_job(p);
        let text = results(&mut r).await;
        assert!(text.contains("status=error]"), "{tool}: {text}");
        assert!(text.contains(words), "{tool}: {text}");
        assert!(text.contains("stopped unexpectedly"), "{tool}: {text}");
        assert!(!r.root.path().join("a.txt").exists(), "{tool}");
    }
}

#[tokio::test]
async fn a_node_that_stops_working_types_and_restarts_nothing() {
    for (next, words) in [
        (typing(), "Nothing was typed: "),
        (restart(), "Nothing was run: "),
    ] {
        let mut r = open();
        let start = echoer(&r);
        let text = run(&mut r, 1, start).await;
        assert!(text.contains("ready"), "{text}");
        let p = planned(&mut r, 2, next).await;
        break_node(&r);
        r.core.on_job(p);
        let text = results(&mut r).await;
        assert!(text.contains(words), "{text}");
        assert!(!text.contains("got secret"), "{text}");
        assert_eq!(running(&r), 1);
        end_processes(&mut r);
    }
}

/// The user takes away what the call needs: the chat goes down to reading,
/// or, for what only reads the computer, that group of tools is switched off.
fn lower(chats: &crate::chatctl::ChatControls, tool: &str) {
    if tool == "sys.info" {
        chats
            .set_group("chat1", None, ToolGroup::Computer, false)
            .unwrap();
    } else {
        chats
            .set_level("chat1", None, AccessLevel::ReadOnly)
            .unwrap();
    }
}

/// While a call waits for another chat's call to finish, the user lowers
/// what this chat may do: the call does not run.
#[tokio::test]
async fn a_level_lowered_while_a_call_waits_its_turn_stops_it() {
    for tool in [
        "fs.write",
        "proc.run",
        "proc.shell",
        "sys.info",
        "mcp.s.t",
        "proc.write",
        "proc.restart",
    ] {
        let mut r = open();
        let mut turn = 1;
        if matches!(tool, "proc.write" | "proc.restart") {
            let start = echoer(&r);
            run(&mut r, turn, start).await;
            turn += 1;
        }
        let c = match tool {
            "fs.write" => r.write("c1", "a.txt"),
            "proc.run" => command(&r, ""),
            "proc.shell" => shell_line(&r),
            "sys.info" => sys_info(),
            "mcp.s.t" => server(),
            "proc.write" => typing(),
            _ => restart(),
        };
        let p = planned(&mut r, turn, c).await;
        // Another call holds the node.
        let (release, released) = channel::<()>();
        let (held, is_held) = channel();
        let gate = r.core.gate.clone();
        let other = std::thread::spawn(move || {
            let _gate = gate.lock().unwrap();
            held.send(()).unwrap();
            released.recv().unwrap();
        });
        is_held.recv().unwrap();
        r.core.on_job(p);
        let started = r.next_job().await;
        assert!(matches!(started, JobMsg::CallStarted { .. }), "{tool}");
        r.core.on_job(started);
        lower(&r.core.chats, tool);
        release.send(()).unwrap();
        other.join().unwrap();
        let text = results(&mut r).await;
        assert!(text.contains("status=blocked]"), "{tool}: {text}");
        assert!(!r.root.path().join("a.txt").exists(), "{tool}");
        assert!(!text.contains("got secret"), "{tool}: {text}");
        end_processes(&mut r);
    }
}

/// The level is lowered after the node wrote the call down and before the
/// engine acted: it still does not act.
#[tokio::test]
async fn a_level_lowered_as_a_call_starts_stops_it() {
    for tool in [
        "proc.run",
        "proc.shell",
        "sys.info",
        "mcp.s.t",
        "proc.write",
        "proc.restart",
    ] {
        let mut r = open();
        let mut turn = 1;
        if matches!(tool, "proc.write" | "proc.restart") {
            let start = echoer(&r);
            run(&mut r, turn, start).await;
            turn += 1;
        }
        let c = match tool {
            "proc.run" => command(&r, ""),
            "proc.shell" => shell_line(&r),
            "sys.info" => sys_info(),
            "mcp.s.t" => server(),
            "proc.write" => typing(),
            _ => restart(),
        };
        let p = planned(&mut r, turn, c).await;
        let chats = r.core.chats.clone();
        r.faults
            .at(Checkpoint::Pending, move || lower(&chats, tool));
        r.core.on_job(p);
        let text = results(&mut r).await;
        assert!(text.contains("status=blocked]"), "{tool}: {text}");
        assert!(!text.contains("got secret"), "{tool}: {text}");
        // Only the one that ran before is there; nothing new was started.
        assert!(running(&r) <= 1, "{tool}");
        end_processes(&mut r);
    }
}

/// What a command needs is gone when it is about to start: the AI is told
/// that it did not start.
#[tokio::test]
async fn a_command_whose_folder_is_gone_says_that_it_did_not_start() {
    for (tool, words) in [
        ("proc.run", "The command could not start: "),
        ("proc.shell", "The line could not start: "),
        ("proc.restart", "The process could not be restarted: "),
    ] {
        let mut r = open();
        let sub = r.root.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let mut turn = 1;
        let c = match tool {
            "proc.run" => command(&r, "sub"),
            "proc.shell" => call(
                "proc.shell",
                json!({"command": "echo hi", "cwd": r.at("sub"), "terminal": "t"}),
            ),
            _ => {
                let mut first = command(&r, "sub");
                first["args"]["background"] = json!(true);
                run(&mut r, turn, first).await;
                turn += 1;
                restart()
            }
        };
        let p = planned(&mut r, turn, c).await;
        let gone = sub.clone();
        r.faults.at(Checkpoint::Pending, move || {
            std::fs::remove_dir(gone).unwrap();
        });
        r.core.on_job(p);
        let text = results(&mut r).await;
        assert!(text.contains("status=error]"), "{tool}: {text}");
        assert!(text.contains(words), "{tool}: {text}");
        assert_eq!(running(&r), 0, "{tool}");
    }
}

/// A call the user stopped before its turn came does not run.
#[tokio::test]
async fn a_watch_stopped_before_its_turn_is_not_kept() {
    let mut r = open();
    std::fs::create_dir(r.root.path().join("w")).unwrap();
    let c = call("fs.watch", json!({"path": r.at("w")}));
    let p = planned(&mut r, 1, c).await;
    r.core.on_job(p);
    let batch = r.core.tasks[&r.open_task(1)].batch.as_ref().unwrap();
    batch.calls[0].call_stop.store(true, Ordering::SeqCst);
    let text = results(&mut r).await;
    let kept = r.core.watches.list(r.core.now());
    // The stop either came first, and nothing watches, or after the start.
    assert_eq!(text.contains("status=blocked]"), kept.is_empty(), "{text}");
}

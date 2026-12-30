//! The window's commands for the work in hand: stop everything, a task's
//! list and the page a program of the AI serves.

use super::*;

use crate::common::Client;
use galamay_engine::{Access, ApprovalMode};

#[test]
fn the_window_stops_everything_reads_a_tasks_list_and_opens_a_programs_page() {
    let w = Window::open();
    let mut env = Env {
        data: tempfile::tempdir().unwrap(),
        root: tempfile::tempdir().unwrap(),
        core: w.core.clone(),
        events: w.core.subscribe(),
        link_key: None,
    };
    let port = tauri::async_runtime::block_on(start_a_server(&mut env));
    w.fakes.take();
    w.get("open_port", json!({"port": port}));
    let started = w.fakes.take();
    assert!(
        matches!(&started[..], [Asked::Start(_, name)] if name == "the page"),
        "{started:?}"
    );
    let history = w.get("history", json!({}));
    let task = history[0]["task"].as_str().unwrap().to_owned();
    assert_eq!(history[0]["todo"], json!({"done": 0, "total": 1}));
    assert_eq!(history[0]["undoable"], 0);
    let list = w.get("task_todo", json!({"task": task}));
    assert_eq!(list["items"][0]["text"], "Serve it");
    assert_eq!(w.get("stop_all", json!({})), Value::Null);
    assert!(until(|| tauri::async_runtime::block_on(
        w.core.running_processes()
    ) == 0));
    assert_eq!(w.code("open_port", json!({"port": port})), "changed");
}

/// A chat whose AI listed its work and started a program that listens; its
/// port.
async fn start_a_server(env: &mut Env) -> u16 {
    env.core
        .add_folder(&env.dir(), Access::ReadWrite)
        .await
        .unwrap();
    env.core.set_commands(&env.dir(), true).await.unwrap();
    env.core.set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c: Client = env.session().await;
    c.chat_ready(1).await;
    c.user(1, "Serve").await;
    let (program, args) = if cfg!(windows) {
        let script = "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0);$l.Start();'port '+$l.LocalEndpoint.Port;Start-Sleep 120";
        ("powershell", ["-NoProfile", "-Command", script])
    } else {
        let script = "import socket,time;l=socket.create_server(('127.0.0.1',0));print('port',l.getsockname()[1],flush=True);time.sleep(120)";
        ("python3", ["-u", "-c", script])
    };
    c.calls(
        1,
        1,
        json!([
            {"id": "t", "tool": "todo.write", "args": {"items": [{"text": "Serve it", "status": "doing"}]}},
            {"id": "r", "tool": "proc.run", "args": {
                "program": program, "args": args, "cwd": env.dir(),
                "background": true, "wait_secs": 60, "until": "port "
            }}
        ]),
    )
    .await;
    c.deliver_next(1).await;
    let deadline = tokio::time::Instant::now() + crate::common::WAIT;
    loop {
        let all = env.core.processes().await.unwrap();
        if let Some(listening) = all[0].ports.first() {
            return listening.port;
        }
        assert!(tokio::time::Instant::now() < deadline, "nothing listens");
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

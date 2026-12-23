//! Commands at their limits: long output, time limits, the number that may
//! run at once, logs that are cleared or old, processes left running, and
//! commands that cannot start.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, SystemTime};

use common::*;
use galamay_engine::{
    Access, ApprovalMode, LogRetention, OnQuit, PROCESS_LOG_FOLDER, PROCESS_SETTINGS_FILE,
    ProcessInfo, ProcessSettings,
};
use serde_json::{Value, json};

/// An engine with commands on for the folder, nothing asked, and one chat.
async fn ready() -> (Env, Client) {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let c = env.ready(1).await;
    (env, c)
}

/// `proc.run` of a line of this system's shell, in the granted folder.
fn shell(env: &Env, id: &str, windows: &str, unix: &str, more: Value) -> Value {
    let (program, args) = if cfg!(windows) {
        ("cmd", ["/c", windows])
    } else {
        ("sh", ["-c", unix])
    };
    let mut a = more;
    a["program"] = json!(program);
    a["args"] = json!(args);
    a["cwd"] = json!(env.dir());
    json!({"id": id, "tool": "proc.run", "args": a})
}

/// A harmless command that only waits, for about `secs` seconds.
fn waiter(env: &Env, id: &str, secs: u32, more: Value) -> Value {
    let pings = secs + 1;
    shell(
        env,
        id,
        &format!("echo started& ping -n {pings} 127.0.0.1 >nul"),
        &format!("echo started; sleep {secs}"),
        more,
    )
}

fn background() -> Value {
    json!({"background": true, "wait_secs": 20, "until": "started"})
}

/// One call, and the results text.
async fn step(c: &mut Client, tab: i64, turn: u64, call: Value) -> String {
    let st = c.step(tab, turn, json!([call])).await;
    let text = st["text"].as_str().unwrap().to_owned();
    c.deliver(&st).await;
    text
}

async fn listed(env: &Env) -> Vec<ProcessInfo> {
    env.engine().processes().await.unwrap()
}

/// Waits until process `id` is no longer running.
async fn ended(env: &Env, id: &str) -> ProcessInfo {
    for _ in 0..600 {
        let found = listed(env).await.into_iter().find(|p| p.id == id);
        match found {
            Some(p) if !p.running => return p,
            _ => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    panic!("{id} did not end");
}

/// Whether the system still has a process with this number.
fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        let out = std::process::Command::new("tasklist")
            .args(["/fi", &format!("PID eq {pid}"), "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else if cfg!(target_os = "linux") {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    } else {
        let out = std::process::Command::new("ps")
            .args(["-p", &pid.to_string()])
            .output()
            .unwrap();
        out.status.success()
    }
}

#[tokio::test]
async fn long_output_is_cut_in_the_result_and_every_line_can_still_be_read() {
    let (env, mut c) = ready().await;
    let call = shell(
        &env,
        "r",
        "for /L %i in (1,1,3000) do @echo line-%i-end",
        "i=1; while [ $i -le 3000 ]; do echo line-$i-end; i=$((i+1)); done",
        json!({"wait_secs": 60}),
    );
    let text = step(&mut c, 1, 1, call).await;
    let body = result_of(&text, "r");
    // The start and the end are shown, and what lies between is said to be
    // there.
    assert!(body.contains("line-1-end"), "{body}");
    assert!(body.contains("line-3000-end"), "{body}");
    assert!(
        body.contains("lines left out; proc.read p1 reads them"),
        "{body}"
    );
    assert!(!body.contains("line-1500-end"), "{body}");
    assert!(body.contains("in 3,000 lines"), "{body}");

    let text = step(
        &mut c,
        1,
        2,
        json!({"id": "g", "tool": "proc.read", "args": {"id": "p1", "line": 1499, "lines": 3}}),
    )
    .await;
    let body = result_of(&text, "g");
    for n in [1499, 1500, 1501] {
        assert!(body.contains(&format!("| line-{n}-end")), "{body}");
    }
    assert!(!body.contains("line-1502-end"), "{body}");

    let text = step(
        &mut c,
        1,
        3,
        json!({"id": "s", "tool": "proc.read",
               "args": {"id": "p1", "search": "LINE-299", "ignore_case": true}}),
    )
    .await;
    let body = result_of(&text, "s");
    // line-299 and line-2990 to line-2999.
    assert!(
        body.contains("search: 11 matching lines, up to line 3000"),
        "{body}"
    );
    assert!(body.contains("| line-2999-end"), "{body}");

    // More matches than one result holds: where to go on is said.
    let text = step(
        &mut c,
        1,
        4,
        json!({"id": "m", "tool": "proc.read", "args": {"id": "p1", "search": "line-"}}),
    )
    .await;
    let body = result_of(&text, "m");
    assert!(
        body.contains("search: 200 matching lines, more may follow"),
        "{body}"
    );
    assert!(body.contains("\"line\": 201"), "{body}");

    let text = step(
        &mut c,
        1,
        5,
        json!({"id": "t", "tool": "proc.read", "args": {"id": "p1", "tail": 2}}),
    )
    .await;
    let body = result_of(&text, "t");
    assert!(
        body.contains("| line-2999-end") && body.contains("| line-3000-end"),
        "{body}"
    );
    assert!(!body.contains("line-2998-end"), "{body}");

    // Past the end there is nothing, and that is no error.
    let text = step(
        &mut c,
        1,
        6,
        json!({"id": "p", "tool": "proc.read", "args": {"id": "p1", "line": 9000, "lines": 5}}),
    )
    .await;
    assert_eq!(status_of(&text, "p"), "ok", "{text}");
    assert!(!result_of(&text, "p").contains("| line-"), "{text}");

    // The app reads the middle and past the end the same way.
    let page = env.engine().process_output("p1", 1500, 2).await.unwrap();
    assert_eq!(
        (page.from, page.to, page.lines.len()),
        (1500, 1501, 2),
        "{page:?}"
    );
    assert!(page.lines[0].contains("line-1500-end"), "{page:?}");
    let page = env.engine().process_output("p1", 9000, 5).await.unwrap();
    assert!(page.lines.is_empty(), "{page:?}");
    assert!(env.engine().process_output("p9", 1, 5).await.is_err());
    env.stop().await;
}

#[tokio::test]
async fn a_time_limit_set_in_the_app_ends_a_background_command_and_the_ai_is_told() {
    let (env, mut c) = ready().await;
    let text = step(&mut c, 1, 1, waiter(&env, "r", 60, background())).await;
    assert_eq!(status_of(&text, "r"), "ok", "{text}");
    let pid = listed(&env).await[0].pid.unwrap();
    env.engine().set_process_limit("p1", Some(1)).await.unwrap();
    let p = ended(&env, "p1").await;
    assert_eq!(p.stopped_by.as_deref(), Some("limit"), "{p:?}");
    assert_eq!(p.state, "stopped at its time limit");
    assert_eq!(p.exit_code, None);
    assert!(!alive(pid), "the command still runs");
    let text = step(&mut c, 1, 2, json!({"id": "l", "tool": "proc.list"})).await;
    assert!(text.contains("stopped at its time limit, "), "{text}");
    // Nothing is set on a process that ended, or on none.
    for id in ["p1", "p9"] {
        let e = env
            .engine()
            .set_process_limit(id, Some(5))
            .await
            .unwrap_err();
        assert!(e.to_string().contains("No running process"), "{e}");
    }
    env.stop().await;
}

#[tokio::test]
async fn a_command_told_to_stop_at_the_end_of_its_wait_is_ended() {
    let (env, mut c) = ready().await;
    let call = waiter(&env, "r", 60, json!({"wait_secs": 1, "at_limit": "stop"}));
    let text = step(&mut c, 1, 1, call).await;
    let body = result_of(&text, "r");
    assert!(
        body.contains("state: stopped at the end of its wait"),
        "{body}"
    );
    let p = ended(&env, "p1").await;
    assert!(!p.background, "{p:?}");
    assert_eq!(p.stopped_by.as_deref(), Some("limit"), "{p:?}");
    assert!(!alive(p.pid.unwrap()), "the command still runs");
    env.stop().await;
}

#[tokio::test]
async fn four_background_commands_a_chat_and_eight_in_all_and_stopping_the_engine_ends_them() {
    let (env, mut c) = ready().await;
    c.chat_ready(2).await;
    c.chat_ready(3).await;
    for n in 0..4 {
        let text = step(&mut c, 1, n + 1, waiter(&env, "r", 60, background())).await;
        assert_eq!(status_of(&text, "r"), "ok", "{text}");
    }
    let text = step(&mut c, 1, 5, waiter(&env, "r", 60, background())).await;
    assert_ne!(status_of(&text, "r"), "ok", "{text}");
    assert!(
        result_of(&text, "r").contains("4 background processes of this chat"),
        "{text}"
    );
    for n in 0..4 {
        let text = step(&mut c, 2, n + 1, waiter(&env, "r", 60, background())).await;
        assert_eq!(status_of(&text, "r"), "ok", "{text}");
    }
    let text = step(&mut c, 3, 1, waiter(&env, "r", 60, background())).await;
    assert!(
        result_of(&text, "r").contains("8 processes are already running"),
        "{text}"
    );
    let running: Vec<u32> = listed(&env)
        .await
        .iter()
        .filter(|p| p.running)
        .filter_map(|p| p.pid)
        .collect();
    assert_eq!(running.len(), 8);
    env.stop().await;
    for pid in running {
        assert!(!alive(pid), "{pid} still runs after Galamay stopped");
    }
}

#[tokio::test]
async fn clearing_the_logs_keeps_the_log_of_what_still_runs() {
    let (env, mut c) = ready().await;
    let done = shell(&env, "a", "echo finished", "echo finished", json!({}));
    step(&mut c, 1, 1, done).await;
    step(&mut c, 1, 2, waiter(&env, "b", 60, background())).await;
    let before = listed(&env).await;
    let log = |id: &str| {
        before
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .log
            .clone()
            .unwrap()
    };
    let (old, live) = (log("p1"), log("p2"));
    assert!(env.engine().clear_process_logs().await.unwrap() >= 1);
    assert!(!std::path::Path::new(&old).exists(), "{old}");
    assert!(std::path::Path::new(&live).exists(), "{live}");
    let text = step(
        &mut c,
        1,
        3,
        json!({"id": "t", "tool": "proc.read", "args": {"id": "p1", "line": 1}}),
    )
    .await;
    let body = result_of(&text, "t");
    assert!(body.contains("log: Log cleared."), "{body}");
    // What is still in memory is still read.
    assert!(body.contains("| finished"), "{body}");
    env.engine().stop_process("p2").await.unwrap();
    ended(&env, "p2").await;
    env.stop().await;
}

#[tokio::test]
async fn old_logs_and_left_over_terminal_states_are_removed_at_start() {
    let mut env = Env::new().await;
    let dir = env.data.path().join(PROCESS_LOG_FOLDER);
    std::fs::create_dir_all(&dir).unwrap();
    let put = |name: &str, days: u64| {
        let p = dir.join(name);
        std::fs::write(&p, "x").unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(days * 24 * 3600))
            .unwrap();
        p
    };
    let old = put("20200101-000000-p1.log", 8);
    let recent = put("20200101-000000-p2.log", 1);
    // A state file of a line whose end Galamay never saw: it can hold keys.
    let state = put("20200101-000000-p3.terminal", 0);
    env.restart().await;
    assert!(!old.exists());
    assert!(recent.exists());
    assert!(!state.exists());

    // Kept for good when the user says so.
    let forever = ProcessSettings {
        log_retention: LogRetention::Forever,
        ..env.engine().process_settings()
    };
    env.engine().set_process_settings(forever).await.unwrap();
    let old = put("20200101-000000-p4.log", 30);
    env.restart().await;
    assert!(old.exists());
    env.stop().await;
}

#[tokio::test]
async fn process_settings_that_are_not_valid_are_refused_and_a_damaged_file_gives_the_defaults() {
    let mut env = Env::new().await;
    for secs in [0, 59, 100_000] {
        let e = env
            .engine()
            .set_process_settings(ProcessSettings {
                max_wait_secs: secs,
                ..ProcessSettings::default()
            })
            .await
            .unwrap_err();
        assert!(e.to_string().contains("longest wait"), "{e}");
    }
    assert_eq!(env.engine().process_settings(), ProcessSettings::default());
    let file = env.data.path().join(PROCESS_SETTINGS_FILE);
    for bad in ["not json", "{\"max_wait_secs\": 5}"] {
        std::fs::write(&file, bad).unwrap();
        env.restart().await;
        assert_eq!(env.engine().process_settings(), ProcessSettings::default());
    }
    env.stop().await;
}

#[tokio::test]
async fn a_process_left_running_writes_on_after_galamay_quit() {
    let (env, mut c) = ready().await;
    env.engine()
        .set_process_settings(ProcessSettings {
            on_quit: OnQuit::LeaveRunning,
            ..env.engine().process_settings()
        })
        .await
        .unwrap();
    // Its output goes to a file that Galamay follows, to its end.
    let call = shell(
        &env,
        "a",
        "echo started& ping -n 3 127.0.0.1 >nul& echo over",
        "echo started; sleep 2; echo over",
        background(),
    );
    let text = step(&mut c, 1, 1, call).await;
    assert!(result_of(&text, "a").contains("started"), "{text}");
    let p = ended(&env, "p1").await;
    assert!(p.detached, "{p:?}");
    assert_eq!(p.exit_code, Some(0), "{p:?}");
    let out = env.engine().process_output("p1", 1, 10).await.unwrap();
    assert!(out.lines.iter().any(|l| l.ends_with("over")), "{out:?}");

    // One that is still running when Galamay quits goes on.
    step(&mut c, 1, 2, waiter(&env, "b", 45, background())).await;
    let p = listed(&env)
        .await
        .into_iter()
        .find(|p| p.id == "p2")
        .unwrap();
    let pid = p.pid.unwrap();
    assert!(p.detached && alive(pid), "{p:?}");
    env.stop().await;
    let still = alive(pid);
    // It ends by itself soon; nothing is left behind by this test.
    for _ in 0..900 {
        if !alive(pid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(still, "it was ended although it was to be left running");
    assert!(!alive(pid));
}

#[tokio::test]
async fn quitting_does_not_wait_for_a_process_that_is_left_running() {
    let (mut env, mut c) = ready().await;
    env.engine()
        .set_process_settings(ProcessSettings {
            on_quit: OnQuit::LeaveRunning,
            ..env.engine().process_settings()
        })
        .await
        .unwrap();
    step(&mut c, 1, 1, waiter(&env, "r", 25, background())).await;
    let asked = std::time::Instant::now();
    // Stops the engine and starts one on the same data folder, which the
    // first has to have let go.
    env.restart().await;
    let took = asked.elapsed();
    assert!(took < Duration::from_secs(6), "it took {took:?}");
    env.stop().await;
}

#[tokio::test]
async fn only_the_last_thirty_two_ended_commands_are_kept() {
    let (env, mut c) = ready().await;
    for n in 1..=34u64 {
        let call = shell(&env, "r", "echo ok", "echo ok", json!({}));
        step(&mut c, 1, n, call).await;
    }
    let text = step(
        &mut c,
        1,
        35,
        json!({"id": "t", "tool": "proc.read", "args": {"id": "p1"}}),
    )
    .await;
    assert!(result_of(&text, "t").contains("No process p1"), "{text}");
    let list = listed(&env).await;
    assert!(list.iter().any(|p| p.id == "p34"), "{list:?}");
    assert!(
        list.iter().filter(|p| !p.earlier).count() <= 33,
        "{}",
        list.len()
    );
    env.stop().await;
}

#[tokio::test]
async fn a_program_that_cannot_be_started_is_an_error_and_nothing_counts_as_running() {
    let (env, mut c) = ready().await;
    let name = if cfg!(windows) {
        "broken.exe"
    } else {
        "broken"
    };
    env.put(name, "this is not a program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(env.path(name), std::fs::Permissions::from_mode(0o755)).unwrap();
        env.put(name, "#!/no/such/interpreter\n");
    }
    let text = step(
        &mut c,
        1,
        1,
        json!({"id": "r", "tool": "proc.run",
               "args": {"program": env.at(name), "args": [], "cwd": env.dir()}}),
    )
    .await;
    assert_ne!(status_of(&text, "r"), "ok", "{text}");
    let list = listed(&env).await;
    assert!(list.iter().all(|p| !p.running), "{list:?}");
    env.stop().await;
}

#[tokio::test]
async fn a_port_of_another_program_is_reported_and_nothing_is_stopped_for_it() {
    let (env, mut c) = ready().await;
    // A port this test itself listens on: no process of Galamay's.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    step(&mut c, 1, 1, waiter(&env, "b", 60, background())).await;
    let text = step(
        &mut c,
        1,
        2,
        json!({"id": "s", "tool": "proc.ports", "args": {"stop": port}}),
    )
    .await;
    assert_ne!(status_of(&text, "s"), "ok", "{text}");
    let said = result_of(&text, "s");
    assert!(said.contains(&port.to_string()), "{said}");
    assert!(listed(&env).await[0].running);
    // Still listening.
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    env.engine().stop_process("p1").await.unwrap();
    ended(&env, "p1").await;
    env.stop().await;
}

#[tokio::test]
async fn a_process_restarted_after_the_logs_were_cleared_is_logged_again() {
    let (env, mut c) = ready().await;
    step(&mut c, 1, 1, waiter(&env, "r", 60, background())).await;
    env.engine().stop_process("p1").await.unwrap();
    ended(&env, "p1").await;
    env.engine().clear_process_logs().await.unwrap();
    env.engine().restart_process("p1").await.unwrap();
    let p = listed(&env).await.remove(0);
    env.engine().stop_process("p1").await.unwrap();
    ended(&env, "p1").await;
    let log = std::fs::read_to_string(p.log.as_deref().unwrap());
    env.stop().await;
    assert!(
        log.is_ok() && p.log_problem.is_none(),
        "{log:?} {:?}",
        p.log_problem
    );
}

/// What the test below starts as a second Galamay: it starts a command and
/// then ends at once, as a crash or an end task does.
#[cfg(windows)]
#[test]
fn a_galamay_that_ends_at_once() {
    if std::env::var_os("GALAMAY_TEST_CRASH").is_none() {
        return;
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let (env, mut c) = ready().await;
        step(&mut c, 1, 1, waiter(&env, "r", 20, background())).await;
        let p = listed(&env).await.remove(0);
        println!("\nstarted-pid {}", p.pid.unwrap());
        // No destructor runs from here on.
        std::process::exit(0);
    });
}

/// Only on Windows, where the system ends them (docs/protocol.md, section 6).
#[cfg(windows)]
#[test]
fn a_crash_of_galamay_ends_its_commands() {
    use std::io::BufRead as _;
    let mut helper = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["a_galamay_that_ends_at_once", "--exact", "--nocapture"])
        .env("GALAMAY_TEST_CRASH", "1")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(helper.stdout.take().unwrap()).lines();
    let pid: u32 = lines
        .find_map(|l| l.unwrap().strip_prefix("started-pid ").map(str::to_owned))
        .expect("the command did not start")
        .parse()
        .unwrap();
    helper.wait().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    let survived = alive(pid);
    // It only waits and ends by itself.
    for _ in 0..300 {
        if !alive(pid) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!survived, "process {pid} still ran after Galamay was gone");
}

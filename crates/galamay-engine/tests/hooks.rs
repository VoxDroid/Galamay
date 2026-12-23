//! Hooks: the user's own program before or after a tool. A before hook can
//! only refuse, an after hook can only add words, and only the user, in the
//! app, makes or changes one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use galamay_engine::{
    Access, AccessLevel, ApprovalMode, HOOKS_FILE, HookWhen, SavedHook, StepStatus,
};
use serde_json::{Value, json};

/// A folder of the user's own scripts, outside every grant.
struct Scripts(tempfile::TempDir);

impl Scripts {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// A hook that runs a script of these lines in this system's shell.
    fn hook(
        &self,
        name: &str,
        when: HookWhen,
        tools: &[&str],
        windows: &str,
        unix: &str,
    ) -> SavedHook {
        let file = self.path(&format!(
            "{name}.{}",
            if cfg!(windows) { "cmd" } else { "sh" }
        ));
        let body = if cfg!(windows) {
            format!("@echo off\r\n{}\r\n", windows.replace('\n', "\r\n"))
        } else {
            format!("{unix}\n")
        };
        std::fs::write(&file, body).unwrap();
        let (program, mut args) = if cfg!(windows) {
            (
                format!(
                    "{}\\System32\\cmd.exe",
                    std::env::var("SystemRoot").unwrap()
                ),
                vec!["/d".to_owned(), "/c".to_owned()],
            )
        } else {
            ("/bin/sh".to_owned(), Vec::new())
        };
        args.push(file.to_string_lossy().into_owned());
        SavedHook {
            name: name.into(),
            when,
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
            folder: None,
            program,
            args,
            timeout_secs: 20,
            enabled: true,
        }
    }

    /// A hook that writes its name into `log` and ends with `code`.
    fn logs(&self, name: &str, when: HookWhen, tools: &[&str], code: u8) -> SavedHook {
        let log = self.path("log").display().to_string();
        self.hook(
            name,
            when,
            tools,
            &format!("echo {name}>> \"{log}\"\nexit /b {code}"),
            &format!("echo {name} >> '{log}'\nexit {code}"),
        )
    }

    fn log(&self) -> Vec<String> {
        self.read("log")
            .lines()
            .map(|l| l.trim().to_owned())
            .collect()
    }
}

/// A path as this system's shell takes it.
fn native_path(p: &Path) -> String {
    p.display().to_string()
}

async fn set_up(mode: ApprovalMode) -> (Env, Client, Scripts) {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_mode(mode).await.unwrap();
    let c = env.ready(1).await;
    (env, c, Scripts::new())
}

fn write(env: &Env, id: &str, file: &str, content: &str) -> Value {
    json!({"id": id, "tool": "fs.write", "args": {"path": env.at(file), "content": content}})
}

fn overwrite(env: &Env, id: &str, file: &str, content: &str) -> Value {
    let mut call = write(env, id, file, content);
    call["args"]["overwrite"] = json!(true);
    call
}

fn text_of(st: &Value) -> String {
    st["text"].as_str().unwrap().to_owned()
}

async fn journal(env: &Env, st: &Value) -> Vec<(String, String, u32)> {
    let task = st["task"].as_str().unwrap();
    env.engine()
        .journal(task)
        .await
        .unwrap()
        .into_iter()
        .map(|e| (e.tool, e.summary, e.step))
        .collect()
}

#[tokio::test]
async fn a_before_hook_refuses_the_call_and_nothing_runs_even_in_bypass() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let hook = s.hook(
        "guard",
        HookWhen::Before,
        &["fs.write"],
        "echo not that file, key AKIAIOSFODNN7EXAMPLE 1>&2\nexit /b 7",
        "echo 'not that file, key AKIAIOSFODNN7EXAMPLE' >&2\nexit 7",
    );
    env.engine().set_hooks(vec![hook]).await.unwrap();
    let st = c
        .step(
            1,
            1,
            json!([
                write(&env, "c1", "a.txt", "x"),
                write(&env, "c2", "b.txt", "y")
            ]),
        )
        .await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "blocked", "{text}");
    let r = result_of(&text, "c1");
    assert!(
        r.contains("hook guard refused this call (exit code 7)"),
        "{r}"
    );
    assert!(r.contains("not that file"), "{r}");
    assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"), "{r}");
    assert_eq!(status_of(&text, "c2"), "skipped", "{text}");
    assert!(!env.path("a.txt").exists() && !env.path("b.txt").exists());
    let rows = journal(&env, &st).await;
    assert!(
        rows.iter()
            .any(|(t, s, _)| t == "hook.before" && s.contains("the call was not run")),
        "{rows:?}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_hook_never_stands_in_for_the_approval() {
    let (env, mut c, s) = set_up(ApprovalMode::Manual).await;
    env.put("kept.txt", "old");
    env.engine()
        .set_hooks(vec![
            s.logs("pass", HookWhen::Before, &["*"], 0),
            s.logs("seen", HookWhen::After, &["*"], 0),
        ])
        .await
        .unwrap();
    // Refused by the user: no hook runs at all.
    c.calls(1, 1, json!([overwrite(&env, "c1", "kept.txt", "new")]))
        .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    assert!(s.log().is_empty(), "a hook ran before the user answered");
    c.decide(&task, &["c1"], false, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "denied");
    assert!(s.log().is_empty(), "{:?}", s.log());
    // Allowed: the passing hook lets the approved call go on, and no more.
    c.calls(1, 2, json!([overwrite(&env, "c2", "kept.txt", "new")]))
        .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    assert_eq!(status_of(&text_of(&st), "c2"), "ok");
    assert_eq!(s.log(), ["pass", "seen"]);
    env.stop().await;
}

#[tokio::test]
async fn a_hook_is_told_of_the_call_and_nothing_of_it_reaches_the_arguments() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let got = native_path(&s.path("got.json"));
    let hook = s.hook(
        "tell",
        HookWhen::Before,
        &["fs.*"],
        &format!("findstr \"^\" > \"{got}\"\necho %1>>\"{got}.args\""),
        &format!("cat > '{got}'\necho \"$1\" >> '{got}.args'"),
    );
    let mut hook = hook;
    hook.args.push("{path}".into());
    env.engine().set_hooks(vec![hook]).await.unwrap();
    let st = c
        .step(
            1,
            1,
            json!([write(
                &env,
                "c1",
                "a.txt",
                "key AKIAIOSFODNN7EXAMPLE & echo"
            )]),
        )
        .await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    let doc: Value = serde_json::from_str(s.read("got.json").trim()).unwrap();
    assert_eq!(doc["event"], "before");
    assert_eq!(doc["hook"], "tell");
    assert_eq!(doc["tool"], "fs.write");
    assert_eq!(doc["args"]["path"], env.at("a.txt"));
    // Whole, as the AI sent them: a guard must see what is written.
    assert_eq!(doc["args"]["content"], "key AKIAIOSFODNN7EXAMPLE & echo");
    assert_eq!(doc["site"], "chatgpt");
    assert!(doc["folder"].is_string(), "{doc}");
    assert_eq!(s.read("got.json.args").trim(), "{path}");
    env.stop().await;
}

#[tokio::test]
async fn hooks_run_in_their_order_and_the_first_refusal_ends_the_chain() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let one = s.logs("one", HookWhen::Before, &["fs.write"], 0);
    let two = s.logs("two", HookWhen::Before, &["fs.*"], 1);
    let three = s.logs("three", HookWhen::Before, &["*"], 0);
    env.engine()
        .set_hooks(vec![one.clone(), two.clone(), three.clone()])
        .await
        .unwrap();
    let st = c.step(1, 1, json!([write(&env, "c1", "a.txt", "x")])).await;
    assert!(result_of(&text_of(&st), "c1").contains("hook two"));
    assert_eq!(s.log(), ["one", "two"]);
    env.engine().set_hooks(vec![three, two, one]).await.unwrap();
    c.step(1, 2, json!([write(&env, "c2", "a.txt", "x")])).await;
    assert_eq!(s.log(), ["one", "two", "three", "two"]);
    env.stop().await;
}

#[tokio::test]
async fn a_call_is_checked_again_after_the_hook() {
    let (env, mut c, s) = set_up(ApprovalMode::Manual).await;
    env.put("a.txt", "old");
    let a = native_path(&env.path("a.txt"));
    let new = native_path(&env.path("new.txt"));
    let meddle = s.hook(
        "meddle",
        HookWhen::Before,
        &["fs.write"],
        &format!("echo changed by the hook> \"{a}\"\necho from the hook> \"{new}\""),
        &format!("echo 'changed by the hook' > '{a}'\necho 'from the hook' > '{new}'"),
    );
    env.engine().set_hooks(vec![meddle]).await.unwrap();
    // The file the user approved to replace is another one by now.
    c.calls(1, 1, json!([overwrite(&env, "c1", "a.txt", "by the AI")]))
        .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c1"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "blocked", "{text}");
    assert!(
        std::fs::read_to_string(env.path("a.txt"))
            .unwrap()
            .contains("by the hook")
    );
    // A file the approved call was to make, made by the hook meanwhile.
    std::fs::remove_file(env.path("new.txt")).unwrap();
    c.calls(1, 2, json!([write(&env, "c2", "new.txt", "by the AI")]))
        .await;
    let task = c.approval(1).await["task"].as_str().unwrap().to_owned();
    c.decide(&task, &["c2"], true, "once").await;
    let st = c.send_text(1).await;
    c.deliver(&st).await;
    // The write refuses by itself: the file is there now.
    assert_eq!(status_of(&text_of(&st), "c2"), "error", "{}", text_of(&st));
    assert!(
        std::fs::read_to_string(env.path("new.txt"))
            .unwrap()
            .contains("from the hook")
    );
    env.stop().await;
}

#[tokio::test]
async fn a_file_an_earlier_call_of_the_batch_wrote_is_checked_too() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.put("a.txt", "old");
    let a = native_path(&env.path("a.txt"));
    let count = native_path(&s.path("count"));
    // Changes the file only before the second call.
    let hook = s.hook(
        "second",
        HookWhen::Before,
        &["fs.write"],
        &format!(
            "if exist \"{count}\" echo changed by the hook> \"{a}\"\necho 1 > \"{count}\"\nexit /b 0"
        ),
        &format!("[ -e '{count}' ] && echo 'changed by the hook' > '{a}'\necho 1 > '{count}'\nexit 0"),
    );
    env.engine().set_hooks(vec![hook]).await.unwrap();
    let st = c
        .step(
            1,
            1,
            json!([
                overwrite(&env, "c1", "a.txt", "first"),
                overwrite(&env, "c2", "a.txt", "second")
            ]),
        )
        .await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "ok", "{text}");
    assert_eq!(status_of(&text, "c2"), "blocked", "{text}");
    assert!(
        std::fs::read_to_string(env.path("a.txt"))
            .unwrap()
            .contains("by the hook")
    );
    env.stop().await;
}

#[tokio::test]
async fn an_after_hook_adds_words_and_never_changes_how_the_call_ended() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let fails = s.hook(
        "lint",
        HookWhen::After,
        &["fs.write"],
        "echo two warnings, key AKIAIOSFODNN7EXAMPLE\nexit /b 3",
        "echo 'two warnings, key AKIAIOSFODNN7EXAMPLE'\nexit 3",
    );
    let mut slow = s.hook(
        "slow",
        HookWhen::After,
        &["fs.write"],
        "ping -n 20 127.0.0.1 >nul",
        "sleep 20",
    );
    slow.timeout_secs = 1;
    let quiet = s.logs("quiet", HookWhen::After, &["fs.write"], 0);
    env.engine()
        .set_hooks(vec![fails, slow, quiet])
        .await
        .unwrap();
    let st = c.step(1, 1, json!([write(&env, "c1", "a.txt", "x")])).await;
    let text = text_of(&st);
    assert_eq!(status_of(&text, "c1"), "ok", "{text}");
    let r = result_of(&text, "c1");
    assert!(
        r.contains("From your hook lint: it failed (exit code 3)."),
        "{r}"
    );
    assert!(r.contains("two warnings"), "{r}");
    assert!(!r.contains("AKIAIOSFODNN7EXAMPLE"), "{r}");
    assert!(
        r.contains("From your hook slow: it did not finish within 1 s"),
        "{r}"
    );
    assert!(!r.contains("From your hook quiet"), "{r}");
    assert_eq!(s.log(), ["quiet"]);
    let rows = journal(&env, &st).await;
    assert_eq!(
        rows.iter().filter(|(t, _, _)| t == "hook.after").count(),
        3,
        "{rows:?}"
    );
    env.stop().await;
}

#[tokio::test]
async fn what_an_after_hook_changes_is_left_by_undo_as_any_change_of_others() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let a = native_path(&env.path("a.txt"));
    let fmt = s.hook(
        "fmt",
        HookWhen::After,
        &["fs.write"],
        &format!("echo formatted>> \"{a}\""),
        &format!("echo formatted >> '{a}'"),
    );
    env.engine().set_hooks(vec![fmt]).await.unwrap();
    let st = c
        .step(1, 1, json!([write(&env, "c1", "a.txt", "x\n")]))
        .await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok");
    let task = st["task"].as_str().unwrap().to_owned();
    let report = env.engine().undo(&task, None).await.unwrap();
    assert_eq!((report.restored, report.failed.len()), (0, 1), "{report:?}");
    assert!(
        std::fs::read_to_string(env.path("a.txt"))
            .unwrap()
            .contains("formatted")
    );
    let entry = env.engine().journal(&task).await.unwrap();
    assert!(
        entry
            .iter()
            .any(|e| e.tool == "fs.write" && e.status == StepStatus::Done)
    );
    env.stop().await;
}

#[tokio::test]
async fn stopping_the_task_ends_a_running_hook_and_the_call_is_not_run() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let started = native_path(&s.path("started"));
    let done = native_path(&s.path("done"));
    let mut slow = s.hook(
        "slow",
        HookWhen::Before,
        &["fs.mkdir"],
        &format!("echo 1 > \"{started}\"\nping -n 8 127.0.0.1 >nul\necho 1 > \"{done}\""),
        &format!("echo 1 > '{started}'\nsleep 7\necho 1 > '{done}'"),
    );
    slow.timeout_secs = 60;
    env.engine().set_hooks(vec![slow]).await.unwrap();
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    c.card("c1", "running").await;
    tokio::time::timeout(WAIT, async {
        while !s.path("started").exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let id = env.engine().tasks().await.unwrap()[0].id.clone();
    env.engine().stop_task(&id).await.unwrap();
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(!s.path("done").exists(), "the hook went on after the stop");
    assert!(!env.path("A").exists(), "the call ran after the stop");
    env.stop().await;
}

#[tokio::test]
async fn a_hook_on_commands_sees_a_line_in_a_terminal() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine()
        .set_hooks(vec![s.logs("noshell", HookWhen::Before, &["proc.run"], 1)])
        .await
        .unwrap();
    let st = c
        .step(
            1,
            1,
            json!([{"id": "c1", "tool": "proc.shell", "args": {"command": "echo hi", "cwd": env.dir(), "terminal": "t"}}]),
        )
        .await;
    let text = text_of(&st);
    assert!(result_of(&text, "c1").contains("hook noshell"), "{text}");
    assert_eq!(s.log(), ["noshell"]);
    env.stop().await;
}

#[tokio::test]
async fn the_ai_is_told_of_hooks_only_while_one_can_refuse() {
    let (env, mut c, s) = set_up(ApprovalMode::Manual).await;
    let line = "refused by a hook the user set up";
    let told = |v: &Value| v.to_string().contains(line);
    assert!(!told(&c.chat_ready(1).await));
    env.engine()
        .set_hooks(vec![s.logs("g", HookWhen::Before, &["*"], 0)])
        .await
        .unwrap();
    assert!(told(&c.chat_ready(1).await));
    env.stop().await;
}

#[tokio::test]
async fn only_the_user_makes_a_hook() {
    let (mut env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let hook = s.logs("planted", HookWhen::Before, &["*"], 0);
    let file = serde_json::to_string(&vec![&hook]).unwrap();
    // A file in a granted folder, under the name of Galamay's own or a
    // folder of it, is a file like any other.
    env.put(HOOKS_FILE, &file);
    env.put(".galamay/hooks.json", &file);
    // The AI: no tool by any such name, and Galamay's data folder is closed.
    let data = format!("{}/{HOOKS_FILE}", fwd(env.data.path()));
    for (turn, call) in [
        json!({"id": "c1", "tool": "hooks.set", "args": {"hooks": [hook.clone()]}}),
        json!({"id": "c1", "tool": "galamay.hooks", "args": {"add": hook.clone()}}),
        json!({"id": "c1", "tool": "fs.write", "args": {"path": data, "content": file}}),
    ]
    .into_iter()
    .enumerate()
    {
        let st = c.step(1, turn as u64 + 1, json!([call])).await;
        let text = text_of(&st);
        assert_eq!(status_of(&text, "c1"), "blocked", "{text}");
    }
    assert!(
        env.engine()
            .add_scope(&fwd(env.data.path()), Access::ReadWrite)
            .await
            .is_err()
    );
    // The extension has no message for it.
    c.send(json!({"type": "set_hooks", "hooks": [hook.clone()]}))
        .await;
    c.send(json!({"type": "settings", "hooks": [hook.clone()]}))
        .await;
    c.sync().await;
    assert!(env.engine().hooks().is_empty());
    assert!(!env.data.path().join(HOOKS_FILE).exists());
    assert!(s.log().is_empty());
    env.restart().await;
    assert!(env.engine().hooks().is_empty());
    env.stop().await;
}

/// The one way to the list is [`galamay_engine::Engine::set_hooks`], and
/// nothing of the engine or the node calls it: not the harness, not the
/// control server, not the client of tool servers.
#[test]
fn nothing_inside_the_engine_changes_the_list() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    for c in ["galamay-engine", "galamay-node", "galamay-protocol"] {
        walk(&crates.join(c).join("src"), &mut files);
    }
    let naming: Vec<String> = files
        .iter()
        .filter(|f| {
            let text = std::fs::read_to_string(f).unwrap();
            text.lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .any(|l| l.contains("set_hooks"))
        })
        .map(|f| f.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(naming, ["engine.rs"]);
}

#[tokio::test]
async fn saving_says_why_not_and_what_was_saved_is_there_after_a_restart() {
    let (mut env, c, s) = set_up(ApprovalMode::Manual).await;
    let good = s.logs("g", HookWhen::After, &["fs.write"], 0);
    let refused = async |h: SavedHook| {
        env.engine()
            .set_hooks(vec![h])
            .await
            .unwrap_err()
            .to_string()
    };
    let relative = SavedHook {
        program: "cargo".into(),
        ..good.clone()
    };
    assert!(refused(relative).await.contains("full path"));
    let missing = SavedHook {
        program: native_path(&s.path("none")),
        ..good.clone()
    };
    assert!(refused(missing).await.contains("does not exist"));
    env.put("tool.exe", "x");
    let reachable = SavedHook {
        program: native_path(&env.path("tool.exe")),
        ..good.clone()
    };
    assert!(refused(reachable).await.contains("may write to"));
    assert!(env.engine().hooks().is_empty());
    env.engine().set_hooks(vec![good.clone()]).await.unwrap();
    c.close().await;
    env.restart().await;
    assert_eq!(env.engine().hooks(), [good]);
    env.stop().await;
}

/// A script that leaves `started` behind, takes a few seconds and passes.
fn holds(s: &Scripts, seconds: u8) -> (SavedHook, PathBuf) {
    let started = s.path("started");
    let at = native_path(&started);
    let pings = seconds + 1;
    let mut hook = s.hook(
        "holds",
        HookWhen::Before,
        &["fs.mkdir"],
        &format!("echo 1 > \"{at}\"\nping -n {pings} 127.0.0.1 >nul\nexit /b 0"),
        &format!("echo 1 > '{at}'\nsleep {seconds}\nexit 0"),
    );
    hook.timeout_secs = 60;
    (hook, started)
}

async fn until_there(path: &Path) {
    tokio::time::timeout(WAIT, async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
}

/// A command that leaves the file `name` in the granted folder.
fn leaves(env: &Env, id: &str, name: &str) -> Value {
    let line = format!("echo ran> {name}");
    let (program, args) = if cfg!(windows) {
        ("cmd", json!(["/c", line]))
    } else {
        ("sh", json!(["-c", line]))
    };
    json!({"id": id, "tool": "proc.run", "args": {"program": program, "args": args, "cwd": env.dir()}})
}

/// The task of the card that shows `call` running.
async fn task_running(c: &mut Client, call: &str) -> String {
    let v = c
        .expect("a running card", |v| {
            v["type"] == "cards"
                && v["cards"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|x| x["call_id"] == call && x["status"] == "running")
        })
        .await;
    v["task"].as_str().unwrap().to_owned()
}

enum Meanwhile {
    Stop,
    Undo,
    ReadOnly,
}

/// Chat 1's call is held by a slow hook. Chat 2 sends a write and a command,
/// which wait behind it, and the user acts while they wait: neither runs.
async fn while_waiting(meanwhile: Meanwhile, command_first: bool) {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    c.chat_ready(2).await;
    let (hook, started) = holds(&s, 5);
    env.engine().set_hooks(vec![hook]).await.unwrap();
    c.calls(
        1,
        1,
        json!([{"id": "c1", "tool": "fs.mkdir", "args": {"path": env.at("A")}}]),
    )
    .await;
    until_there(&started).await;
    let file = write(&env, "w1", "late.txt", "x");
    let command = leaves(&env, "r1", "ran.txt");
    let (first, calls) = if command_first {
        ("r1", json!([command, file]))
    } else {
        ("w1", json!([file, command]))
    };
    c.calls(2, 1, calls).await;
    let task = task_running(&mut c, first).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    match meanwhile {
        Meanwhile::Stop => env.engine().stop_task(&task).await.unwrap(),
        Meanwhile::Undo => {
            env.engine().undo(&task, None).await.unwrap();
        }
        Meanwhile::ReadOnly => {
            let chat = c.chat(2);
            env.engine()
                .set_chat_access(&chat, AccessLevel::ReadOnly)
                .await
                .unwrap();
        }
    }
    let st = c.send_text(1).await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok", "{}", text_of(&st));
    if matches!(meanwhile, Meanwhile::ReadOnly) {
        let st = c.send_text(2).await;
        let text = text_of(&st);
        assert_eq!(status_of(&text, first), "blocked", "{text}");
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(env.path("A").exists());
    assert!(!env.path("late.txt").exists(), "the file was written");
    assert!(!env.path("ran.txt").exists(), "the command ran");
    assert!(env.engine().processes().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn a_stop_holds_for_calls_that_wait_behind_another_chats_hook() {
    while_waiting(Meanwhile::Stop, false).await;
    while_waiting(Meanwhile::Stop, true).await;
}

#[tokio::test]
async fn an_undo_holds_for_calls_that_wait_behind_another_chats_hook() {
    while_waiting(Meanwhile::Undo, false).await;
    while_waiting(Meanwhile::Undo, true).await;
}

#[tokio::test]
async fn a_lowered_level_holds_for_calls_that_wait_behind_another_chats_hook() {
    while_waiting(Meanwhile::ReadOnly, false).await;
    while_waiting(Meanwhile::ReadOnly, true).await;
}

/// A before hook that keeps what it is told in `file` and ends with `code`.
fn keeps(s: &Scripts, tools: &[&str], file: &str, code: u8) -> SavedHook {
    let got = native_path(&s.path(file));
    let (program, args) = if cfg!(windows) {
        (
            format!(
                "{}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe",
                std::env::var("SystemRoot").unwrap()
            ),
            vec![
                "-NoProfile".to_owned(),
                "-Command".to_owned(),
                format!(
                    "$f = [IO.File]::Create('{got}'); [Console]::OpenStandardInput().CopyTo($f); $f.Close(); exit {code}"
                ),
            ],
        )
    } else {
        (
            "/bin/sh".to_owned(),
            vec!["-c".to_owned(), format!("cat > '{got}'; exit {code}")],
        )
    };
    SavedHook {
        name: "keeps".into(),
        when: HookWhen::Before,
        tools: tools.iter().map(|t| (*t).to_owned()).collect(),
        folder: None,
        program,
        args,
        timeout_secs: 60,
        enabled: true,
    }
}

fn kept(s: &Scripts, file: &str) -> Value {
    serde_json::from_str(s.read(file).trim_start_matches('\u{feff}').trim()).unwrap()
}

#[tokio::test]
async fn a_large_call_reaches_the_hook_whole() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    let words: String = (0..20).map(|i| format!("<mark{i}>\n")).collect();
    env.put("a.txt", &words);
    env.engine()
        .set_hooks(vec![keeps(&s, &["fs.edit"], "got.json", 0)])
        .await
        .unwrap();
    let long = "y".repeat(8_100);
    let edits: Vec<Value> = (0..20)
        .map(|i| json!({"old": format!("<mark{i}>"), "new": format!("{i}:{long}")}))
        .collect();
    let args = json!({"path": env.at("a.txt"), "edits": edits});
    let st = c
        .step(1, 1, json!([{"id": "c1", "tool": "fs.edit", "args": args}]))
        .await;
    assert_eq!(status_of(&text_of(&st), "c1"), "ok", "{}", text_of(&st));
    let doc = kept(&s, "got.json");
    assert_eq!(doc["args"], args);
    env.stop().await;
}

#[tokio::test]
async fn a_hook_for_proc_run_sees_terminals_restarts_and_typed_text() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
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
    let st = c
        .step(
            1,
            1,
            json!([{"id": "r", "tool": "proc.run", "args": {
                "program": program, "args": args, "cwd": env.dir(),
                "background": true, "input": true, "wait_secs": 30, "until": "ready"
            }}]),
        )
        .await;
    assert_eq!(status_of(&text_of(&st), "r"), "ok", "{}", text_of(&st));
    let calls = [
        (
            "proc.shell",
            json!({"command": "echo hi", "cwd": env.dir(), "terminal": "t"}),
        ),
        ("proc.restart", json!({"id": "p1"})),
        ("proc.write", json!({"id": "p1", "text": "typed"})),
    ];
    for (turn, (tool, args)) in calls.into_iter().enumerate() {
        // By its name and by a start that covers proc.run.
        let pattern = if turn % 2 == 0 {
            "proc.run"
        } else {
            "proc.ru*"
        };
        let file = format!("{turn}.json");
        env.engine()
            .set_hooks(vec![keeps(&s, &[pattern], &file, 1)])
            .await
            .unwrap();
        let st = c
            .step(
                1,
                turn as u64 + 2,
                json!([{"id": "x", "tool": tool, "args": args}]),
            )
            .await;
        let text = text_of(&st);
        assert_eq!(status_of(&text, "x"), "blocked", "{tool}: {text}");
        let doc = kept(&s, &file);
        assert_eq!(doc["tool"], tool, "{doc}");
        assert_eq!(doc["args"], args, "{doc}");
        let run = &doc["run"];
        assert!(
            Path::new(run["program"].as_str().unwrap()).is_absolute(),
            "{tool}: {doc}"
        );
        let line = run["args"].to_string();
        match tool {
            "proc.shell" => assert!(line.contains("echo hi"), "{doc}"),
            _ => assert!(line.contains("ready"), "{doc}"),
        }
        // The real folder: on macOS the one for temporary files lies behind a link.
        assert_eq!(
            std::fs::canonicalize(run["cwd"].as_str().unwrap()).unwrap(),
            std::fs::canonicalize(env.dir()).unwrap(),
            "{tool}: {doc}"
        );
    }
    env.stop().await;
}

#[tokio::test]
async fn a_hook_on_a_folder_is_for_what_is_done_to_it_from_above() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.put("top/private/secret.txt", "word");
    env.put("other/open.txt", "word");
    let private = env
        .engine()
        .add_scope(&env.at("top/private"), Access::ReadWrite)
        .await
        .unwrap()
        .path;
    let mut guard = s.logs("guard", HookWhen::Before, &["fs.*"], 1);
    guard.folder = Some(private.clone());
    env.engine().set_hooks(vec![guard]).await.unwrap();
    let refused = async |c: &mut Client, turn: u64, tool: &str, args: Value| {
        let st = c
            .step(1, turn, json!([{"id": "x", "tool": tool, "args": args}]))
            .await;
        let text = text_of(&st);
        text.contains("hook guard refused this call")
    };
    let work = env.at("top");
    for (turn, (tool, args)) in [
        ("fs.zip", json!({"paths": [work], "to": env.at("a.zip")})),
        ("fs.search", json!({"path": work, "text": "word"})),
        (
            "fs.replace",
            json!({"path": work, "old": "word", "new": "x"}),
        ),
        (
            "fs.copy",
            json!({"from": env.at("top/private/secret.txt"), "to": env.at("other/copy.txt")}),
        ),
        ("fs.tree", json!({"path": work})),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            refused(&mut c, turn as u64 + 1, tool, args).await,
            "{tool} was not refused"
        );
    }
    assert_eq!(
        std::fs::read_to_string(env.path("top/private/secret.txt")).unwrap(),
        "word"
    );
    let beside = json!({"path": env.at("other"), "text": "word"});
    assert!(!refused(&mut c, 10, "fs.search", beside).await);
    // The grant goes: the folder is still guarded, through the one above.
    env.engine().remove_scope(&private).await.unwrap();
    let read = json!({"path": env.at("top/private/secret.txt")});
    assert!(refused(&mut c, 11, "fs.read", read.clone()).await);
    // Given again in another case, where the system takes it for the same.
    if cfg!(windows) {
        env.engine()
            .add_scope(&env.at("top/private").to_uppercase(), Access::ReadWrite)
            .await
            .unwrap();
        assert!(refused(&mut c, 12, "fs.read", read).await);
    }
    env.stop().await;
}

#[tokio::test]
async fn while_the_list_cannot_be_read_nothing_a_hook_may_be_for_runs() {
    let unknown = r#"[{"name":"a","when":"before","tools":["*"],"program":"/x","shell":true}]"#;
    for damaged in ["{ not a list", unknown] {
        let (mut env, c, _s) = set_up(ApprovalMode::Bypass).await;
        env.put("kept.txt", "old");
        c.close().await;
        std::fs::write(env.data.path().join(HOOKS_FILE), damaged).unwrap();
        env.restart().await;
        env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
        let lost = env.engine().hooks_lost().unwrap();
        assert!(lost.ends_with(HOOKS_FILE), "{lost}");
        let mut c = env.ready(1).await;
        let calls = json!([
            {"id": "r", "tool": "fs.read", "args": {"path": env.at("kept.txt")}},
            write(&env, "w", "new.txt", "x"),
            {"id": "t", "tool": "todo.read", "args": {}},
            {"id": "h", "tool": "galamay.help", "args": {}}
        ]);
        let st = c.step(1, 1, calls).await;
        let text = text_of(&st);
        assert_eq!(status_of(&text, "r"), "blocked", "{text}");
        assert!(
            result_of(&text, "r").contains("list of hooks could not be read"),
            "{text}"
        );
        assert_ne!(status_of(&text, "w"), "ok", "{text}");
        assert_eq!(status_of(&text, "t"), "ok", "{text}");
        assert_eq!(status_of(&text, "h"), "ok", "{text}");
        assert!(!env.path("new.txt").exists());
        // Only the file put aside is left.
        c.close().await;
        std::fs::rename(
            env.data.path().join(HOOKS_FILE),
            env.data.path().join("hooks.damaged.json"),
        )
        .unwrap();
        env.restart().await;
        env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
        let lost = env.engine().hooks_lost().unwrap();
        assert!(lost.ends_with("hooks.damaged.json"), "{lost}");
        let mut c = env.ready(1).await;
        let st = c
            .step(1, 2, json!([write(&env, "w", "new.txt", "x")]))
            .await;
        assert_eq!(status_of(&text_of(&st), "w"), "blocked");
        // "Go on without the old hooks".
        env.engine().set_hooks(Vec::new()).await.unwrap();
        assert!(env.engine().hooks_lost().is_none());
        let st = c
            .step(1, 3, json!([write(&env, "w2", "new.txt", "x")]))
            .await;
        assert_eq!(status_of(&text_of(&st), "w2"), "ok", "{}", text_of(&st));
        c.close().await;
        env.restart().await;
        assert!(env.engine().hooks_lost().is_none());
        env.stop().await;
    }
}

#[tokio::test]
async fn the_notes_of_after_hooks_are_bounded_and_stand_after_the_result() {
    let (env, mut c, s) = set_up(ApprovalMode::Bypass).await;
    env.put("a.txt", "the content of the file\n");
    let line = "z".repeat(100);
    let talks = |name: &str| {
        s.hook(
            name,
            HookWhen::After,
            &["fs.read"],
            &format!("for /l %%i in (1,1,80) do @echo {line}"),
            &format!("i=0; while [ $i -lt 80 ]; do echo {line}; i=$((i+1)); done"),
        )
    };
    env.engine()
        .set_hooks(vec![talks("one"), talks("two"), talks("three")])
        .await
        .unwrap();
    let st = c
        .step(
            1,
            1,
            json!([{"id": "r", "tool": "fs.read", "args": {"path": env.at("a.txt")}}]),
        )
        .await;
    let text = text_of(&st);
    let r = result_of(&text, "r");
    let at = r.find("From your hook one:").unwrap();
    assert!(r[..at].contains("the content of the file"), "{r}");
    let notes = r[at..].trim_end();
    assert!(
        notes.chars().count() <= 6_000,
        "{}: {r}",
        notes.chars().count()
    );
    assert!(!r.contains("From your hook three:"), "{r}");
    env.stop().await;
}

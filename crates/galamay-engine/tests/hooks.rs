//! Hooks: the user's own program before or after a tool. A before hook can
//! only refuse, an after hook can only add words, and only the user, in the
//! app, makes or changes one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use galamay_engine::{Access, ApprovalMode, HOOKS_FILE, HookWhen, SavedHook, StepStatus};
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
    assert!(!doc["args"]["content"].as_str().unwrap().contains("AKIA"));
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

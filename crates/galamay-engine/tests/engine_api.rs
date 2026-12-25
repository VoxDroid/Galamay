//! What the desktop app sets and asks through the engine: each choice takes
//! hold at once, is kept, and is refused with a reason when it cannot be.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use common::*;
use galamay_engine::{
    Access, ApprovalMode, AttachmentSettings, CONTROL_FILE, CONTROL_SETTINGS_FILE, ControlSettings,
    EngineError, ExtraTools, HOOKS_FILE, SETTINGS_LOG_FILE, SafetySettings, SearchChoice,
    WebSettings,
};
use galamay_node::{Approval, Checkpoint, Node, NodeOptions, Request};
use serde_json::{Value, json};

fn refused<T: std::fmt::Debug>(r: Result<T, EngineError>) -> String {
    r.unwrap_err().to_string()
}

/// A folder where a file belongs: nothing can be written there.
fn in_the_way(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    std::fs::create_dir_all(path.join("in-the-way")).unwrap();
}

#[tokio::test]
async fn settings_made_in_the_app_reach_the_extension_and_are_kept() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let files = AttachmentSettings {
        long_results_as_file: true,
        ai_attachments: false,
    };
    env.engine().set_attachment_settings(files).await.unwrap();
    c.expect_type("settings").await;
    let safety = SafetySettings {
        mask_secrets: false,
        ..env.engine().safety_settings()
    };
    env.engine().set_safety_settings(safety).await.unwrap();
    let sizes = env
        .engine()
        .set_site_result_chars("chatgpt", Some(5_000))
        .await
        .unwrap();
    assert!(
        sizes
            .iter()
            .any(|s| s.site == "chatgpt" && s.result_chars == 5_000)
    );
    let too_small = env.engine().set_site_result_chars("chatgpt", Some(1)).await;
    assert!(matches!(too_small, Err(EngineError::Refused(_))));
    env.engine().set_roles(Vec::new()).await.unwrap();
    let why = refused(env.engine().set_chat_role("chat1", Some("Nobody")).await);
    assert!(why.contains("No role is named Nobody"), "{why}");
    env.engine().set_chat_role("chat1", None).await.unwrap();

    env.restart().await;
    assert_eq!(env.engine().attachment_settings(), files);
    assert_eq!(env.engine().safety_settings(), safety);
    assert!(
        env.engine()
            .site_sizes()
            .iter()
            .any(|s| s.site == "chatgpt" && s.result_chars == 5_000)
    );
    env.stop().await;
}

#[tokio::test]
async fn the_web_settings_are_recorded_and_a_change_that_cannot_be_is_refused_when_it_allows_more()
{
    let env = Env::new().await;
    let base = env.engine().web_settings();
    let local = WebSettings {
        allow_local: true,
        search_source: SearchChoice::Searxng,
        searxng_url: "http://127.0.0.1:9".into(),
        ..base.clone()
    };
    env.engine().set_web_settings(local.clone()).await.unwrap();
    let back = WebSettings {
        allow_local: false,
        search_source: SearchChoice::Duckduckgo,
        searxng_url: String::new(),
        ..local.clone()
    };
    env.engine().set_web_settings(back.clone()).await.unwrap();
    let log = std::fs::read_to_string(env.data.path().join(SETTINGS_LOG_FILE)).unwrap();
    for line in [
        "Local addresses for the web tools were allowed.",
        "Local addresses for the web tools were no longer allowed.",
        "set to a SearXNG instance",
        "set to the public results page",
        "The SearXNG address for web searches was set to http://127.0.0.1:9/.",
        "The SearXNG address for web searches was cleared.",
    ] {
        assert!(log.contains(line), "{line}: {log}");
    }
    in_the_way(&env.data.path().join(SETTINGS_LOG_FILE));
    let why = env.engine().set_web_settings(local).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(!env.engine().web_settings().allow_local);
    // Allowing less is done all the same.
    let off = WebSettings {
        enabled: false,
        ..back
    };
    env.engine().set_web_settings(off).await.unwrap();
    assert!(!env.engine().web_settings().enabled);
    env.stop().await;
}

/// A list of hooks that cannot be read stops the calls it may be for; saving
/// a new one lifts that, so it must be on record first.
#[tokio::test]
async fn hooks_that_were_lost_are_saved_anew_only_when_that_is_recorded() {
    let mut env = Env::new().await;
    std::fs::write(env.data.path().join(HOOKS_FILE), "{ damaged").unwrap();
    env.restart().await;
    assert!(env.engine().hooks_lost().is_some());
    let log = env.data.path().join(SETTINGS_LOG_FILE);
    in_the_way(&log);
    let why = env.engine().set_hooks(Vec::new()).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(env.engine().hooks_lost().is_some());
    std::fs::remove_dir_all(&log).unwrap();
    env.engine().set_hooks(Vec::new()).await.unwrap();
    assert!(env.engine().hooks_lost().is_none());
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("saved anew")
    );
    env.stop().await;
}

#[tokio::test]
async fn an_extra_tool_is_told_to_the_chats_only_when_its_switch_changes() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    let on = ExtraTools {
        sys_info: true,
        ..ExtraTools::default()
    };
    env.engine().set_extra_tools(on).await.unwrap();
    let told = c.expect_type("instructions").await;
    assert!(told["text"].as_str().unwrap().contains("sys.info"));
    env.engine().set_extra_tools(on).await.unwrap();
    c.none_of("instructions").await;
    assert_eq!(env.engine().extra_tools(), on);
    env.stop().await;
}

#[tokio::test]
async fn a_rule_of_the_allow_list_is_removed_once() {
    let env = Env::new().await;
    let program = if cfg!(windows) {
        "C:/Windows/System32/PING.EXE"
    } else {
        "/bin/true"
    };
    let rule = env
        .engine()
        .add_command_rule(galamay_node::allow::RuleDraft {
            program: program.into(),
            scope: galamay_node::allow::RuleScope::Any,
            args: Vec::new(),
        })
        .unwrap();
    assert!(env.engine().remove_command_rule(&rule.id).await.unwrap());
    assert!(!env.engine().remove_command_rule(&rule.id).await.unwrap());
    assert!(env.engine().command_rules().is_empty());
    env.stop().await;
}

#[tokio::test]
async fn folders_and_calls_that_are_not_there_are_said_to_be_so() {
    let env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let other = tempfile::tempdir().unwrap();
    let report = env
        .engine()
        .remove_scope_report(&fwd(other.path()))
        .await
        .unwrap();
    assert!(report.changes.is_empty(), "{report:?}");
    assert!(!env.engine().remove_scope(&fwd(other.path())).await.unwrap());
    let why = env.engine().stop_call("t-none", "c1").await;
    assert!(matches!(why, Err(EngineError::UnknownTask(_))), "{why:?}");
    for why in [
        refused(env.engine().stop_process("p9").await),
        refused(env.engine().restart_process("p9").await),
        refused(env.engine().more_time("p9", 60).await),
        refused(env.engine().to_background("p9").await),
        refused(env.engine().set_process_limit("p9", None).await),
        refused(env.engine().process_output("p9", 1, 10).await),
    ] {
        assert!(why.contains("p9"), "{why}");
    }
    env.stop().await;
}

fn sleeper() -> (&'static str, Value) {
    if cfg!(windows) {
        ("ping", json!(["-n", "60", "127.0.0.1"]))
    } else {
        ("sleep", json!(["60"]))
    }
}

/// The user's message about a process goes into the chat that started it,
/// says how the process stands, and only when it can be typed there.
#[tokio::test]
async fn a_message_about_a_process_says_how_it_stands() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let dir = env.dir();
    env.engine().set_commands(&dir, true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (program, args) = sleeper();
    let run = json!([{"id": "c1", "tool": "proc.run", "args": {
        "program": program, "args": args, "cwd": dir, "background": true, "wait_secs": 0}}]);
    let st = c.step(1, 1, run).await;
    c.deliver(&st).await;
    // Until the engine has read that, the chat counts as busy.
    c.sync().await;

    let long = "x".repeat(2_001);
    let why = refused(env.engine().tell_about_process("p1", &long).await);
    assert!(why.contains("longer than"), "{why}");
    let why = refused(env.engine().tell_about_process("p1", "a\u{7}b").await);
    assert!(why.contains("cannot be typed"), "{why}");
    let why = refused(env.engine().tell_about_process("p9", "").await);
    assert!(why.contains("not in the list"), "{why}");

    for (note, words) in [
        ("", "(it is still running): read its output"),
        (
            "One\ttwo\nthree",
            "About process p1 (it is still running): One\ttwo\nthree",
        ),
    ] {
        let engine = env.engine();
        let (sent, said) = tokio::join!(engine.tell_about_process("p1", note), async {
            let say = c.expect_type("say").await;
            c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
                .await;
            say
        });
        sent.unwrap();
        assert!(said["text"].as_str().unwrap().contains(words), "{said}");
    }

    env.engine().stop_process("p1").await.unwrap();
    for _ in 0..200 {
        if env
            .engine()
            .processes()
            .await
            .unwrap()
            .iter()
            .all(|p| !p.running)
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let engine = env.engine();
    let (sent, said) = tokio::join!(engine.tell_about_process("p1", ""), async {
        let say = c.expect_type("say").await;
        c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
            .await;
        say
    });
    sent.unwrap();
    let text = said["text"].as_str().unwrap();
    assert!(
        text.contains("it ended with exit code") || text.contains("it has ended"),
        "{text}"
    );

    c.send(json!({"type": "chat_closed", "tab": 1})).await;
    c.sync().await;
    // Nothing is sent into a chat that is gone.
    let why = refused(env.engine().tell_about_process("p1", "").await);
    assert!(why.contains("is not open"), "{why}");
    env.stop().await;
}

#[tokio::test]
async fn a_process_whose_chat_was_closed_is_said_to_have_no_open_chat() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let dir = env.dir();
    env.engine().set_commands(&dir, true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (program, args) = sleeper();
    let run = json!([{"id": "c1", "tool": "proc.run", "args": {
        "program": program, "args": args, "cwd": dir, "background": true, "wait_secs": 0}}]);
    let st = c.step(1, 1, run).await;
    c.deliver(&st).await;
    c.send(json!({"type": "chat_closed", "tab": 1})).await;
    c.sync().await;
    let why = refused(env.engine().tell_about_process("p1", "").await);
    env.engine().stop_process("p1").await.unwrap();
    env.stop().await;
    assert!(why.contains("is not open"), "{why}");
}

/// A control server that cannot be kept on is switched off again.
#[tokio::test]
async fn the_control_server_stays_off_when_its_switch_cannot_be_saved() {
    let mut env = Env::new().await;
    let settings = env.data.path().join(CONTROL_SETTINGS_FILE);
    in_the_way(&settings);
    let on = ControlSettings {
        enabled: true,
        ..env.engine().control_settings()
    };
    let why = env.engine().set_control_settings(on).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.engine().control_settings().enabled);
    std::fs::remove_dir_all(&settings).unwrap();

    env.engine().set_control_settings(on).await.unwrap();
    env.restart().await;
    assert!(
        env.engine().control_endpoint().is_some(),
        "on as it was left"
    );
    // Its file cannot be written at the next start: it is not served.
    env.engine.take().unwrap().stop().await;
    in_the_way(&env.data.path().join(CONTROL_FILE));
    env.restart().await;
    assert!(env.engine().control_endpoint().is_none());
    assert!(!env.engine().start_warnings().is_empty());
    env.stop().await;
}

/// Galamay stopped in the middle of a write: the next start says what it
/// found and did about it.
#[tokio::test]
async fn a_start_after_a_crash_reports_what_was_recovered() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine.take().unwrap().stop().await;
    let node = Node::open_with(
        env.data.path(),
        NodeOptions {
            checkpoint: Some(Arc::new(|c| {
                assert!(c != Checkpoint::Applied, "stopped on purpose");
            })),
            ..NodeOptions::default()
        },
    )
    .unwrap()
    .0;
    let calls = [Request::new(
        "c1",
        "fs.write",
        json!({"path": env.at("a.txt"), "content": "new\n"}),
    )];
    let plans = node.plan("t-crash", &calls).unwrap();
    let approvals = [Approval::allow_once(plans[0].call_id.clone())];
    let crashed = catch_unwind(AssertUnwindSafe(|| {
        node.execute("t-crash", &calls, &approvals)
    }));
    assert!(crashed.is_err());
    drop(node);
    env.restart().await;
    assert!(!env.engine().recovery().is_empty());
    let tasks = env.engine().tasks().await.unwrap();
    assert!(tasks.iter().any(|t| t.id == "t-crash"), "{tasks:?}");
    env.stop().await;
}

//! What the engine's methods answer when a step does not come back or the
//! engine's own loop is gone.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::ErrorKind::Other;
use std::path::Path;

use galamay_node::allow::RuleScope;
use galamay_protocol::wire::Bytes32;
use serde_json::json;

use super::*;

/// Runs `call` with its first step made to fail, then its second, and so on
/// until it gets through all of them: each time it must say that the engine
/// stopped.
macro_rules! cut_short {
    ($dir:expr, $call:expr) => {{
        let mut steps = 0;
        loop {
            let fails = galamay_node::fault::arm("engine.step", $dir, steps, Other);
            let got = $call.await;
            if fails.fired() == 0 {
                break;
            }
            assert!(
                matches!(got, Err(EngineError::Stopped)),
                "{} at step {steps}",
                stringify!($call)
            );
            steps += 1;
        }
        assert!(steps > 0, "{} takes no step", stringify!($call));
    }};
}

macro_rules! stopped {
    ($($call:expr),+ $(,)?) => {
        $(assert!(
            matches!($call.await, Err(EngineError::Stopped)),
            "{}",
            stringify!($call)
        );)+
    };
}

fn config(data: &Path) -> EngineConfig {
    let mut cfg = EngineConfig::new(data);
    cfg.port = Some(0);
    cfg
}

async fn engine() -> (tempfile::TempDir, Engine) {
    let data = tempfile::tempdir().unwrap();
    let engine = Engine::start(config(data.path())).await.unwrap();
    (data, engine)
}

/// A folder of its own under `root`, as the engine writes paths.
fn folder(root: &Path, name: &str) -> String {
    let dir = root.join(name);
    std::fs::create_dir(&dir).unwrap();
    dir.to_string_lossy().replace('\\', "/")
}

#[tokio::test]
async fn the_first_free_port_of_the_range_is_taken_or_it_is_said_there_is_none() {
    // A port the system picked, so that no other program's is touched.
    let (taken, port) = bind(Some(0), 0..=0).await.unwrap();
    assert_ne!(port, 0);
    let why = bind(None, port..=port).await.unwrap_err();
    assert!(matches!(why, EngineError::NoPort), "{why}");
    let why = bind(Some(port), 0..=0).await.unwrap_err();
    assert!(matches!(why, EngineError::Bind { port: p, .. } if p == port));
    drop(taken);
    let (_listener, got) = bind(None, port..=port).await.unwrap();
    assert_eq!(got, port);
}

#[tokio::test]
async fn a_start_cut_short_at_any_step_says_so_and_frees_the_folder() {
    let data = tempfile::tempdir().unwrap();
    let mut steps = 0;
    let engine = loop {
        let fails = galamay_node::fault::arm("engine.step", data.path(), steps, Other);
        match Engine::start(config(data.path())).await {
            Ok(engine) => {
                assert_eq!(fails.fired(), 0);
                break engine;
            }
            Err(why) => assert!(matches!(why, EngineError::Stopped), "{why}"),
        }
        steps += 1;
    };
    assert!(steps >= 5, "{steps}");
    engine.stop().await;
}

#[tokio::test]
async fn a_step_that_does_not_come_back_ends_the_call() {
    let (data, engine) = engine().await;
    let root = tempfile::tempdir().unwrap();
    let dir = folder(root.path(), "a");
    let at = data.path();
    cut_short!(at, engine.add_scope(&dir, Access::ReadWrite));
    cut_short!(at, engine.set_commands(&dir, true));
    cut_short!(at, engine.scopes());
    cut_short!(at, engine.find_program("no-such-program"));
    cut_short!(at, engine.scope_removal(&dir));
    cut_short!(at, engine.processes());
    cut_short!(at, engine.process_output("p9", 1, 10));
    cut_short!(at, engine.stop_process("p9"));
    cut_short!(at, engine.restart_process("p9"));
    cut_short!(at, engine.tell_about_process("p9", ""));
    cut_short!(at, engine.more_time("p9", 5));
    cut_short!(at, engine.to_background("p9"));
    cut_short!(at, engine.set_process_limit("p9", None));
    cut_short!(at, engine.set_process_settings(engine.process_settings()));
    cut_short!(at, engine.clear_process_logs());
    cut_short!(at, engine.set_web_settings(engine.web_settings()));
    cut_short!(at, engine.set_roles(Vec::new()));
    cut_short!(at, engine.set_my_commands(Vec::new()));
    cut_short!(at, engine.set_prompts(Vec::new()));
    cut_short!(at, engine.set_hooks(Vec::new()));
    cut_short!(
        at,
        engine.set_workstyle_settings(engine.workstyle_settings())
    );
    cut_short!(at, engine.skills());
    cut_short!(at, engine.skills_folder());
    cut_short!(at, engine.skill_folder("none"));
    cut_short!(at, engine.user_instructions());
    cut_short!(at, engine.set_user_instructions("Be brief."));
    cut_short!(at, engine.user_instructions_file());
    cut_short!(at, engine.set_extra_tools(engine.extra_tools()));
    cut_short!(at, engine.tasks());
    cut_short!(at, engine.journal("t-none"));
    cut_short!(at, engine.remove_scope(&dir));
    assert!(engine.scopes().await.unwrap().is_empty());

    // Its one step is the change itself: nothing is changed when it fails.
    let fails = galamay_node::fault::arm("engine.step", at, 0, Other);
    stopped!(engine.set_mcp_config(McpConfig::default()));
    drop(fails);
    engine.stop().await;
}

#[tokio::test]
async fn a_grant_that_does_not_fit_is_not_said_to_be_taken_back_when_it_could_not() {
    let (data, engine) = engine().await;
    let root = tempfile::tempdir().unwrap();
    let long = "n".repeat(180);
    let mut granted = 0;
    let too_much = loop {
        let dir = folder(root.path(), &format!("{long}{granted:05}"));
        match engine.add_scope(&dir, Access::Read).await {
            Ok(_) => granted += 1,
            Err(_) => break dir,
        }
        assert!(granted < 2_000, "no limit was met");
    };
    assert_eq!(engine.scopes().await.unwrap().len(), granted);
    // The fourth step takes the grant back.
    let fails = galamay_node::fault::arm("engine.step", data.path(), 3, Other);
    stopped!(engine.add_scope(&too_much, Access::Read));
    assert_eq!(fails.fired(), 1);
    drop(fails);
    assert_eq!(engine.scopes().await.unwrap().len(), granted + 1);
    engine.stop().await;
}

#[tokio::test]
async fn with_the_engines_loop_gone_every_call_says_it_has_stopped() {
    let (_data, engine) = engine().await;
    let root = tempfile::tempdir().unwrap();
    let dir = folder(root.path(), "a");
    let other = folder(root.path(), "b");
    let rule = engine
        .add_command_rule(RuleDraft {
            program: "mytool".into(),
            scope: RuleScope::Exact,
            args: vec!["build".into()],
        })
        .unwrap();
    engine.add_scope(&dir, Access::ReadWrite).await.unwrap();

    let (done, wait) = oneshot::channel();
    engine
        .core_tx
        .send(CoreMsg::Shutdown { done })
        .await
        .unwrap();
    wait.await.unwrap();
    engine.core_tx.closed().await;

    let draft: ScheduleDraft = serde_json::from_value(json!({
        "name": "n", "text": "t", "site": "s", "chat": "c",
        "when": {"kind": "hours", "hours": 1},
    }))
    .unwrap();
    let call = DecidedCall {
        call_id: "c1".into(),
        preview: Bytes32::new([0; 32]),
    };
    let mut web = engine.web_settings();
    web.enabled = !web.enabled;
    let mut extras = engine.extra_tools();
    extras.sys_info = !extras.sys_info;
    stopped!(
        engine.status(),
        engine.unattended(),
        engine.automatic_ticks(),
        engine.save_schedule(draft),
        engine.remove_schedule("s1"),
        engine.pause_schedule("s1", true),
        engine.run_schedule_now("s1"),
        engine.set_away_updates("c", true),
        engine.set_may_ask("c", true),
        engine.set_takes_work("c", true),
        engine.todo_lists(),
        engine.watches(),
        engine.stop_watch("w1"),
        engine.unpair(),
        engine.add_scope(&other, Access::Read),
        engine.set_commands(&dir, true),
        engine.set_attachment_settings(engine.attachment_settings()),
        engine.set_language(None),
        engine.set_chat_role("c", None),
        engine.set_my_commands(Vec::new()),
        engine.set_prompts(Vec::new()),
        engine.probe_chat(1),
        engine.set_safety_settings(engine.safety_settings()),
        engine.set_site_result_chars("chatgpt", None),
        engine.set_default_access(engine.default_access()),
        engine.chat_access(),
        engine.set_chat_access("c", AccessLevel::ReadOnly),
        engine.set_chat_tools("c", galamay_protocol::access::ToolGroup::Web, false),
        engine.set_plan_mode("c", true),
        engine.set_extra_tools(extras),
        engine.capture_windows(),
        engine.choose_window("t", "c1", 1),
        engine.connected_programs(),
        engine.disconnect_program("p"),
        engine.set_web_settings(web),
        engine.remove_scope(&dir),
        engine.chats(),
        engine.live_tasks(),
        engine.task_cards("t"),
        engine.undo("t", None),
        engine.pending_approvals(),
        engine.decide("t", Vec::new(), true, Remember::Once),
        engine.remove_command_rule(&rule.id),
        engine.allow_command_always("t", call, false),
        engine.mode(),
        engine.set_mode(ApprovalMode::Manual),
        engine.would_run_without_asking(ApprovalMode::Bypass),
        engine.stop_task("t"),
        engine.resume_task("t"),
        engine.stop_call("t", "c1"),
    );
    // Stopping such an engine still ends and frees the data folder.
    engine.stop().await;
}

#[tokio::test]
async fn what_cannot_be_written_is_said() {
    let (data, engine) = engine().await;
    // A folder where the new list is written first.
    let tmp = format!("{}.tmp", crate::hooks::HOOKS_FILE);
    std::fs::create_dir(data.path().join(tmp)).unwrap();
    let why = engine.set_hooks(Vec::new()).await.unwrap_err();
    assert!(matches!(why, EngineError::Refused(_)), "{why}");

    std::fs::create_dir_all(
        data.path()
            .join(crate::pairing::PAIRING_FILE)
            .join("in-the-way"),
    )
    .unwrap();
    let why = engine.unpair().await.unwrap_err();
    assert!(why.to_string().contains("could not be removed"), "{why}");
    engine.stop().await;
}

#[tokio::test]
async fn servers_that_change_are_not_announced_when_the_node_cannot_be_told() {
    let (data, engine) = engine().await;
    let mut events = engine.subscribe();
    let (changed, rx) = mpsc::unbounded_channel();
    changed.send(()).unwrap();
    drop(changed);
    let fails = galamay_node::fault::arm("engine.step", data.path(), 0, Other);
    // Returns when the channel is closed.
    watch_servers(
        rx,
        data.path().to_path_buf(),
        engine.node.clone(),
        engine.mcp.clone(),
        engine.shared.clone(),
        engine.core_tx.clone(),
    )
    .await;
    assert_eq!(fails.fired(), 1);
    while let Ok(event) = events.try_recv() {
        assert!(
            !matches!(event, EngineEvent::ServersChanged {}),
            "{event:?}"
        );
    }
    engine.stop().await;
}

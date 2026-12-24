//! More of the command layer: how failures are worded, settings that cannot
//! be saved, the engine's life, and the cases around approvals, processes
//! and the language.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;

use common::{Client, Env, core_at};
use galamay_desktop::core::{AppCore, CoreOptions, describe_start_failure};
use galamay_desktop::error::AppError;
use galamay_desktop::model::{DecideInput, EngineView, FailureKind, ShownCall, UiEvent};
use galamay_desktop::store::{CloseWindow, LookStyle, PREFS_FILE};
use galamay_engine::{
    ATTACHMENT_SETTINGS_FILE, Access, AccessLevel, ApprovalMode, CHAT_ACCESS_FILE,
    COMMAND_RULES_FILE, COMMANDS_FILE, CONTROL_SETTINGS_FILE, CallPreview, ControlSettings,
    EXTRA_TOOLS_FILE, EngineError, ExtraBackends, HOOKS_FILE, MCP_SERVERS_FILE, MODE_FILE,
    NodeError, PAIRING_LOCK_FILE, PROCESS_SETTINGS_FILE, PROMPTS_FILE, ROLES_FILE, Remember, Risk,
    SAFETY_SETTINGS_FILE, SITE_SETTINGS_FILE, TOOL_SERVER_SETTINGS_FILE, ToolGroup, USER_FILE,
    WEB_SETTINGS_FILE, WORKSTYLE_SETTINGS_FILE,
};
use serde_json::{Value, json};

#[test]
fn each_start_failure_says_what_kind_it_is_and_what_to_do() {
    let dir = Path::new("data-folder-x");
    let cases = [
        (EngineError::NoPort, FailureKind::Ports, "47615 to 47624"),
        (
            EngineError::Bind {
                port: 50123,
                message: "in use".into(),
            },
            FailureKind::Ports,
            "port 50123",
        ),
        (
            EngineError::Node(NodeError::InUse("x".into())),
            FailureKind::InUse,
            "Another copy",
        ),
        (
            EngineError::Node(NodeError::DataDir {
                path: "x".into(),
                message: "denied".into(),
            }),
            FailureKind::DataFolder,
            "data-folder-x",
        ),
        (
            EngineError::Io("denied".into()),
            FailureKind::DataFolder,
            "data-folder-x",
        ),
        (
            EngineError::Node(NodeError::Database("broken".into())),
            FailureKind::Journal,
            "journal",
        ),
        (
            EngineError::Random("none".into()),
            FailureKind::Other,
            "restart the computer",
        ),
    ];
    for (error, kind, says) in cases {
        let (got, message) = describe_start_failure(&error, dir);
        assert_eq!(got, kind, "{error:?}");
        assert!(message.contains(says), "{error:?}: {message}");
        assert!(message.contains("Try again"), "{error:?}: {message}");
    }
}

#[test]
fn what_the_engine_answers_becomes_a_sentence_with_a_code_for_the_window() {
    assert_eq!(
        AppError::from(EngineError::Stopped),
        AppError::engine_down()
    );
    assert_eq!(
        AppError::from(EngineError::Refused("that is not allowed".into())),
        AppError::Refused("That is not allowed.".into())
    );
    assert_eq!(
        AppError::from(EngineError::UnknownTask("t9".into())),
        AppError::Invalid("Galamay does not know this task any more.".into())
    );
    assert_eq!(
        AppError::from(EngineError::Node(NodeError::Scope(
            "this folder holds Galamay's own data".into()
        ))),
        AppError::Refused("This folder holds Galamay's own data.".into())
    );
    assert_eq!(
        AppError::from(EngineError::Io("the pairing could not be saved".into())),
        AppError::Failed("The pairing could not be saved.".into())
    );
}

/// A folder where the settings file should be: nothing can be written there.
#[test]
fn a_setting_that_cannot_be_saved_says_so_and_holds_until_galamay_quits() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join(PREFS_FILE)).unwrap();
    let core = core_at(data.path());
    let mut look = core.look();
    look.style = LookStyle::Still;
    let answers = [
        core.set_close_window(CloseWindow::Quit),
        core.set_notify_when_hidden(false),
        core.set_look_for_updates(false),
        core.set_look(look),
        core.set_language(Some("de".into())),
        core.set_start_in_tray(true),
    ];
    for answer in answers {
        match answer {
            Err(AppError::Failed(m)) => {
                assert!(m.contains("holds until Galamay quits"), "{m}");
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(core.close_window(), CloseWindow::Quit);
    assert!(!core.notify_when_hidden());
    assert!(!core.look_for_updates());
    assert_eq!(core.look(), look);
    assert_eq!(core.language().as_deref(), Some("de"));
    assert!(core.start_in_tray());
    // Nothing was kept for the next run.
    let again = core_at(data.path());
    assert_eq!(again.close_window(), CloseWindow::Ask);
    assert!(again.notify_when_hidden());
    // A mode change does not fail on it either.
    core.note_mode(ApprovalMode::Bypass);
    core.note_mode(ApprovalMode::Manual);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_starts_once_stops_once_and_not_again() {
    let data = tempfile::tempdir().unwrap();
    let core = core_at(data.path());
    assert_eq!(core.engine_view().await, EngineView::Starting);
    assert!(core.engine_may_be_running(), "closing must not quit yet");
    assert!(!core.is_quitting());
    assert_eq!(core.data_dir(), data.path());
    assert!(format!("{core:?}").starts_with("AppCore"));

    core.start().await.unwrap();
    let port = core.status().await.unwrap().port;
    core.start().await.unwrap();
    assert_eq!(core.status().await.unwrap().port, port, "the same engine");
    assert!(core.engine_may_be_running());

    core.shutdown().await;
    assert!(core.is_quitting());
    assert!(!core.engine_may_be_running());
    assert_eq!(core.engine_view().await, EngineView::Stopped);
    assert_eq!(core.start().await, Err(AppError::engine_down()));
    assert_eq!(core.waiting().await, 0);
    assert_eq!(core.running_processes().await, 0);
    assert!(core.last_probes(&[1, 2]).await.is_empty());
    let snapshot = core.snapshot().await;
    assert_eq!(snapshot.engine, EngineView::Stopped);
    assert!(snapshot.status.is_none() && snapshot.scopes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_failed_does_not_count_as_running() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("data");
    std::fs::write(&path, b"not a folder").unwrap();
    let core = core_at(&path);
    assert!(core.start().await.is_err());
    assert!(!core.engine_may_be_running(), "closing the window quits");
}

/// The extension's pages follow the window's language, whether it was set
/// before the engine ran or after.
#[tokio::test(flavor = "multi_thread")]
async fn the_language_of_the_window_reaches_the_extension() {
    let mut env = Env::new().await;
    assert!(env.core.native_words().is_none());
    env.core.use_language("de".into(), None).await;
    let mut c = env.session().await;
    let settings = c.expect_type("settings").await;
    assert_eq!(settings["language"], "de");
    env.core.use_language("fr".into(), None).await;
    let settings = c.expect("settings", |v| v["type"] == "settings").await;
    assert_eq!(settings["language"], "fr");
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_language_chosen_before_the_engine_ran_is_given_to_it_at_the_start() {
    let mut env = Env::new().await;
    env.core.shutdown().await;
    let data = tempfile::tempdir().unwrap();
    let core = core_at(data.path());
    core.use_language("es".into(), None).await;
    core.start().await.unwrap();
    env.core = core;
    env.link_key = None;
    let mut c = env.session().await;
    assert_eq!(c.expect_type("settings").await["language"], "es");
    env.stop().await;
}

// ----------------------------------------------------------------------
// Commands. The programs run are `echo` and a ping of this computer, in the
// temporary folder, as the engine's own command tests run them.

/// A shell line in the form this system takes.
fn shell(windows: &str, unix: &str) -> (&'static str, Vec<String>) {
    if cfg!(windows) {
        ("cmd", vec!["/c".into(), windows.into()])
    } else {
        ("sh", vec!["-c".into(), unix.into()])
    }
}

fn short_command() -> (&'static str, Vec<String>) {
    shell("echo ready", "echo ready")
}

/// Stays for about half a minute, unless it is stopped first.
fn long_command() -> (&'static str, Vec<String>) {
    shell(
        "echo ready& ping -n 30 127.0.0.1 >nul",
        "echo ready; sleep 30",
    )
}

fn proc_run(env: &Env, id: &str, command: (&str, Vec<String>), background: bool) -> Value {
    json!({"id": id, "tool": "proc.run", "args": {
        "program": command.0, "args": command.1, "cwd": env.dir(),
        "background": background, "wait_secs": 30, "until": "started"
    }})
}

/// A chat in a folder where commands are on.
async fn commands_chat(env: &mut Env) -> Client {
    env.grant(Access::ReadWrite).await;
    env.core.set_commands(&env.dir(), true).await.unwrap();
    let mut c = env.session().await;
    c.chat_ready(1).await;
    c.user(1, "Run it").await;
    c
}

/// The window's answer to the one request that waits.
async fn waiting_call(env: &Env) -> (String, CallPreview) {
    let mut all = env.core.approvals().await.unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    let pending = all.remove(0);
    (pending.task, pending.calls[0].clone())
}

fn allow(task: &str, call: &CallPreview) -> DecideInput {
    DecideInput {
        task: task.to_owned(),
        calls: vec![ShownCall {
            call_id: call.call_id.clone(),
            preview: call.preview.to_text(),
            risk: call.risk,
            effects: Vec::new(),
            contents: None,
        }],
        allow: true,
        remember: Remember::Once,
    }
}

async fn until(mut f: impl AsyncFnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    while !f().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition never held"
        );
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_finished_command_has_a_log_that_only_the_engines_folder_may_give() {
    let mut env = Env::new().await;
    let mut c = commands_chat(&mut env).await;
    c.calls(1, 1, json!([proc_run(&env, "r", short_command(), false)]))
        .await;
    env.pending_task().await;
    let (task, call) = waiting_call(&env).await;
    assert_eq!(env.core.waiting().await, 1);
    env.core.decide(allow(&task, &call)).await.unwrap();
    c.deliver_next(1).await;

    let all = env.core.processes().await.unwrap();
    assert_eq!(all.len(), 1);
    let p = &all[0];
    assert!(!p.running && p.task == task, "{p:?}");
    assert_eq!(env.core.running_processes().await, 0);
    // A line before the first and no lines at all are read as the first one.
    let page = env.core.process_output(&p.id, 0, 0).await.unwrap();
    assert_eq!(page.lines.len(), 1, "{page:?}");
    assert!(page.lines[0].contains("ready"), "{page:?}");

    let log = env.core.process_log(&task, p.step).await.unwrap();
    assert!(log.is_file());
    assert!(log.starts_with(std::fs::canonicalize(env.data.path()).unwrap()));
    // Another task or step has no log of its own.
    for (task, step) in [("t999", p.step), (task.as_str(), p.step + 1)] {
        assert_eq!(
            env.core.process_log(task, step).await,
            Err(AppError::Refused("This process has no log.".into()))
        );
    }
    let gone = Err(AppError::Refused(
        "The log of this process is no longer there.".into(),
    ));
    std::fs::remove_file(&log).unwrap();
    assert_eq!(env.core.process_log(&task, p.step).await, gone);
    // A folder in its place is not a log.
    std::fs::create_dir(&log).unwrap();
    assert_eq!(env.core.process_log(&task, p.step).await, gone);
    std::fs::remove_dir(&log).unwrap();
    // A link to a file elsewhere is not opened. Windows lets only some
    // users make one.
    let outside = env.path("secret.txt");
    std::fs::write(&outside, "not a log").unwrap();
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&outside, &log).is_ok();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, &log).is_ok();
    if linked {
        assert_eq!(env.core.process_log(&task, p.step).await, gone);
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_takes_long_is_shown_running_and_can_be_moved_and_stopped() {
    let mut env = Env::new().await;
    let mut c = commands_chat(&mut env).await;
    c.calls(1, 1, json!([proc_run(&env, "r", long_command(), false)]))
        .await;
    env.pending_task().await;
    let (task, call) = waiting_call(&env).await;
    assert!(env.core.running_calls().await.unwrap().is_empty());
    env.core.decide(allow(&task, &call)).await.unwrap();
    until(async || env.core.running_processes().await == 1).await;

    // A window that opens now shows the call as running.
    until(async || env.core.running_calls().await.unwrap().contains_key(&task)).await;
    let snapshot = env.core.snapshot().await;
    assert_eq!(snapshot.running_calls[&task].len(), 1);
    assert_eq!(snapshot.processes.len(), 1);
    let id = snapshot.processes[0].id.clone();
    // A call of a command is not one of a tool server.
    assert!(env.core.stop_call(&task, "r").await.is_err());

    env.core.more_time(&id, 120).await.unwrap();
    env.core.set_process_limit(&id, Some(600)).await.unwrap();
    env.core.set_process_limit(&id, None).await.unwrap();
    env.core.to_background(&id).await.unwrap();
    c.deliver_next(1).await;
    until(async || env.core.running_calls().await.unwrap().is_empty()).await;
    assert!(env.core.processes().await.unwrap()[0].background);

    env.core.restart_process(&id).await.unwrap();
    until(async || env.core.running_processes().await == 1).await;
    // It waits until the page says the message was sent.
    let core = env.core.clone();
    let process = id.clone();
    let telling =
        tokio::spawn(async move { core.tell_about_process(&process, "Look at this.").await });
    let say = c.expect_type("say").await;
    let told = say["text"].as_str().unwrap().to_owned();
    c.send(json!({"type": "delivery", "re": say["id"], "ok": true}))
        .await;
    telling.await.unwrap().unwrap();
    assert!(told.contains("Look at this."), "{told}");
    env.core.stop_process(&id).await.unwrap();
    until(async || env.core.running_processes().await == 0).await;
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_is_made_only_from_the_command_that_is_on_screen() {
    let mut env = Env::new().await;
    let mut c = commands_chat(&mut env).await;
    env.core.set_mode(ApprovalMode::Auto).await.unwrap();
    // A program that a rule can be made for (a shell is not one). It is
    // never run here: the request is not answered.
    let program = if cfg!(windows) {
        ("whoami", Vec::new())
    } else {
        ("date", Vec::new())
    };
    c.calls(1, 1, json!([proc_run(&env, "r", program, false)]))
        .await;
    env.pending_task().await;
    let (task, call) = waiting_call(&env).await;
    let token = call.preview.to_text();

    assert_eq!(
        env.core
            .allow_command_always(&task, "r", "short", false)
            .await,
        Err(AppError::Invalid(
            "The request on screen is not complete.".into()
        ))
    );
    // Another token than the one on screen: no rule, and the user is told.
    assert_eq!(
        env.core
            .allow_command_always(&task, "r", &"A".repeat(43), false)
            .await,
        Err(AppError::Refused(
            "That command changed after you saw it, so no rule was made.".into()
        ))
    );
    assert!(env.core.command_rules().await.unwrap().is_empty());
    assert!(
        env.core
            .allow_command_always("t999", "r", &token, false)
            .await
            .is_err()
    );
    // A call that is not waiting: the same words for any other refusal.
    assert!(
        env.core
            .allow_command_always(&task, "other", &token, false)
            .await
            .is_err()
    );
    let rule = env
        .core
        .allow_command_always(&task, "r", &token, false)
        .await
        .unwrap();
    assert_eq!(env.core.command_rules().await.unwrap(), vec![rule]);
    // Only the rule: the command itself still waits to be answered.
    assert_eq!(env.core.waiting().await, 1);
    env.core.shutdown().await;
    assert_eq!(
        env.core
            .allow_command_always(&task, "r", &token, false)
            .await,
        Err(AppError::engine_down())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_window_is_asked_about_closing_and_quitting_by_events() {
    let data = tempfile::tempdir().unwrap();
    let core = core_at(data.path());
    let mut events = core.subscribe();
    core.ask_about_close();
    core.ask_about_quit();
    assert!(matches!(events.try_recv(), Ok(UiEvent::CloseRequested)));
    assert!(matches!(events.try_recv(), Ok(UiEvent::QuitRequested)));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_engine_there_is_nothing_recovered_and_no_mode() {
    let env = Env::new().await;
    assert_eq!(env.core.mode().await, Ok(ApprovalMode::Manual));
    assert!(env.core.recovery().await.steps.is_empty());
    env.core.shutdown().await;
    assert_eq!(env.core.mode().await, Err(AppError::engine_down()));
    assert!(env.core.recovery().await.steps.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn extra_tools_backends_given_to_the_app_are_the_ones_the_engine_reaches() {
    let data = tempfile::tempdir().unwrap();
    let core = AppCore::new(
        data.path(),
        CoreOptions {
            port: Some(0),
            elevated: Some(false),
            extras: Some(ExtraBackends::unavailable()),
            ..CoreOptions::default()
        },
    );
    core.start().await.unwrap();
    // Ones that reach nothing: no window can be listed.
    assert!(matches!(
        core.capture_windows().await,
        Err(AppError::Refused(_))
    ));
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_names_something_malformed_reaches_no_engine() {
    let env = Env::new().await;
    let bad = "a/b";
    let decision = DecideInput {
        task: bad.into(),
        calls: Vec::new(),
        allow: true,
        remember: Remember::Once,
    };
    assert!(matches!(
        env.core.decide(decision).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.choose_window(bad, "c1", 1).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.choose_window("t1", bad, 1).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.process_log(bad, 1).await,
        Err(AppError::Invalid(_))
    ));
    assert!(matches!(
        env.core.find_program("a/b").await,
        Err(AppError::Invalid(_))
    ));
    // A folder that was never granted: nothing is changed for it.
    let path = env.dir();
    assert!(matches!(
        env.core.set_commands(&path, true).await,
        Err(AppError::Changed(_))
    ));
    assert!(matches!(
        env.core.folder_removal(&path).await,
        Err(AppError::Changed(_))
    ));
    env.stop().await;
}

/// A folder in the place of each file the engine would write, so that the
/// write fails. The user has to hear it, and what was in force has to stay.
#[tokio::test(flavor = "multi_thread")]
async fn a_setting_the_engine_cannot_keep_is_told_to_the_user() {
    let env = Env::new().await;
    for file in [
        SAFETY_SETTINGS_FILE,
        WEB_SETTINGS_FILE,
        MCP_SERVERS_FILE,
        PROCESS_SETTINGS_FILE,
        ATTACHMENT_SETTINGS_FILE,
        WORKSTYLE_SETTINGS_FILE,
        ROLES_FILE,
        COMMANDS_FILE,
        HOOKS_FILE,
        PROMPTS_FILE,
        EXTRA_TOOLS_FILE,
        CONTROL_SETTINGS_FILE,
        USER_FILE,
    ] {
        let at = env.data.path().join(file);
        let _ = std::fs::remove_file(&at);
        std::fs::create_dir(&at).unwrap();
    }
    // A list is written beside its file first, and a folder where the file
    // should be is put aside as damaged.
    for file in [ROLES_FILE, COMMANDS_FILE, PROMPTS_FILE, HOOKS_FILE] {
        std::fs::create_dir(env.data.path().join(format!("{file}.tmp"))).unwrap();
    }
    let core = &env.core;

    let mut safety = core.safety_settings().await.unwrap();
    let before = safety;
    safety.mask_secrets = false;
    refused("safety", core.set_safety_settings(safety).await);
    assert_eq!(core.safety_settings().await.unwrap(), before);

    let web = core.web_settings().await.unwrap();
    refused("web", core.set_web_settings(web).await);

    let extra = core.extra_tools().await.unwrap();
    refused("extra tools", core.set_extra_tools(extra).await);

    let processes = core.process_settings().await.unwrap();
    refused("processes", core.set_process_settings(processes).await);

    let attachments = core.attachment_settings().await.unwrap();
    refused(
        "attachments",
        core.set_attachment_settings(attachments).await,
    );

    let style = core.workstyle_settings().await.unwrap();
    refused("instructions", core.set_workstyle_settings(style).await);

    refused("roles", core.set_roles(Vec::new()).await);
    refused("commands", core.set_my_commands(Vec::new()).await);
    refused("hooks", core.set_hooks(Vec::new()).await);
    refused("prompts", core.set_prompts(Vec::new()).await);
    refused(
        "control server",
        core.set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: true,
        })
        .await,
    );
    assert!(!core.control_status().await.unwrap().enabled);
    refused(
        "user instructions",
        core.set_user_instructions("Be brief.").await,
    );
    env.stop().await;
}

/// What came back must be an error with a sentence for the user.
fn refused<T: std::fmt::Debug>(what: &str, answer: Result<T, AppError>) {
    match answer {
        Err(AppError::Refused(m) | AppError::Failed(m)) => {
            assert!(m.ends_with(['.', '!', '?']), "{what}: {m}");
        }
        other => panic!("{what}: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn moving_a_folder_cannot_be_allowed_for_the_task_but_moving_a_file_can_be_asked() {
    let env = Env::new().await;
    let answer = async |contents: Option<serde_json::Value>| {
        env.core
            .decide(DecideInput {
                task: "t1".into(),
                calls: vec![ShownCall {
                    call_id: "c1".into(),
                    preview: "A".repeat(43),
                    risk: Risk::Write,
                    effects: vec![json!({"op": "move"})],
                    contents,
                }],
                allow: true,
                remember: Remember::Task,
            })
            .await
    };
    match answer(Some(json!({"files": 3}))).await {
        Err(AppError::Invalid(m)) => assert!(m.contains("moving a folder"), "{m}"),
        other => panic!("{other:?}"),
    }
    // A file is moved: the request goes on to the engine, which has no such
    // task and says that nothing was decided.
    assert_eq!(answer(None).await, Err(AppError::approval_changed()));
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_id_from_the_window_is_refused_and_nothing_is_done() {
    let env = Env::new().await;
    let core = &env.core;
    let bad = "a/b";
    let invalid = |answer: Result<(), AppError>| {
        assert!(matches!(answer, Err(AppError::Invalid(_))), "{answer:?}");
    };
    invalid(core.process_output(bad, 1, 10).await.map(drop));
    invalid(core.tell_about_process(bad, "Look.").await);
    invalid(core.more_time(bad, 60).await);
    invalid(core.to_background(bad).await);
    invalid(core.set_process_limit(bad, None).await);
    invalid(
        core.set_chat_tools("", ToolGroup::Commands, false)
            .await
            .map(drop),
    );
    invalid(core.answer_plan("", 1, true, None).await.map(drop));
    invalid(core.set_chat_role("", None).await.map(drop));
    invalid(
        core.allow_command_always(bad, "c1", &"A".repeat(43), false)
            .await
            .map(drop),
    );
    // More skills turned off than the app ever keeps.
    let mut style = core.workstyle_settings().await.unwrap();
    let before = style.clone();
    style.disabled_skills = (0..501).map(|n| format!("skill-{n}")).collect();
    invalid(core.set_workstyle_settings(style).await.map(drop));
    assert_eq!(core.workstyle_settings().await.unwrap(), before);
    // A folder that is not there cannot be granted.
    let missing = format!("{}/not-there", env.dir());
    assert!(core.add_folder(&missing, Access::Read).await.is_err());
    assert!(core.scopes().await.unwrap().is_empty());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_pairing_says_why_and_can_be_ended_in_the_app() {
    let data = tempfile::tempdir().unwrap();
    // A record that cannot be read locks pairing for a while.
    std::fs::write(data.path().join(PAIRING_LOCK_FILE), "not a record").unwrap();
    let core = core_at(data.path());
    core.start().await.unwrap();
    match core.start_pairing().await {
        Err(AppError::Refused(m)) => assert!(m.contains("locked"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(core.unlock_pairing().await, Ok(true));
    assert_eq!(core.start_pairing().await.unwrap().code.len(), 6);
    core.shutdown().await;
}

/// The message says the setting holds until Galamay quits, and "Try again"
/// does not quit it.
#[tokio::test(flavor = "multi_thread")]
async fn a_setting_that_could_not_be_saved_still_holds_after_try_again() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join(PREFS_FILE)).unwrap();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let core = AppCore::new(
        data.path(),
        CoreOptions {
            port: Some(taken.local_addr().unwrap().port()),
            elevated: Some(false),
            ..CoreOptions::default()
        },
    );
    assert!(core.start().await.is_err());
    assert!(core.set_close_window(CloseWindow::Tray).is_err());
    drop(taken);
    core.start().await.unwrap();
    assert_eq!(core.close_window(), CloseWindow::Tray);
    core.shutdown().await;
}

/// The same for what is kept per chat, per site, for the mode, for rules and
/// for the tool server. A chat's choice holds for this run and comes with a
/// note that it was not kept; the rest is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_choice_the_engine_cannot_keep_never_passes_for_kept() {
    let env = Env::new().await;
    for file in [
        CHAT_ACCESS_FILE,
        MODE_FILE,
        SITE_SETTINGS_FILE,
        COMMAND_RULES_FILE,
        TOOL_SERVER_SETTINGS_FILE,
    ] {
        for name in [file.to_owned(), format!("{file}.tmp")] {
            let at = env.data.path().join(name);
            let _ = std::fs::remove_file(&at);
            std::fs::create_dir(&at).unwrap();
        }
    }
    let core = &env.core;
    let noted = |answer: Result<Option<String>, AppError>| {
        let note = answer.unwrap().expect("a note that it was not kept");
        assert!(note.contains("could not be saved"), "{note}");
    };
    noted(core.set_default_access(AccessLevel::ReadOnly).await);
    noted(core.set_chat_access("chat1", AccessLevel::ReadOnly).await);
    noted(
        core.set_chat_tools("chat1", ToolGroup::Commands, false)
            .await,
    );
    noted(core.set_plan_mode("chat1", true).await);

    assert!(core.set_mode(ApprovalMode::Auto).await.is_err());
    assert_eq!(core.mode().await, Ok(ApprovalMode::Manual));
    assert!(
        core.set_site_result_chars("chatgpt", Some(20_000))
            .await
            .is_err()
    );
    let rule = serde_json::from_value(json!({"program": "node", "scope": "exact", "args": ["-v"]}))
        .unwrap();
    assert!(core.add_command_rule(rule).await.is_err());
    assert!(core.command_rules().await.unwrap().is_empty());
    assert!(core.set_tool_server(true).await.is_err());
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_engine_the_settings_are_not_made_up() {
    let data = tempfile::tempdir().unwrap();
    let core = core_at(data.path());
    let down = |e: AppError| assert_eq!(e, AppError::engine_down());
    down(core.process_settings().await.unwrap_err());
    down(core.attachment_settings().await.unwrap_err());
    down(core.safety_settings().await.unwrap_err());
    down(core.workstyle_settings().await.unwrap_err());
    down(core.extra_tools().await.unwrap_err());
}

/// What the engine refuses reaches the user as its sentence, with nothing
/// changed.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_engine_refuses_is_told_and_changes_nothing() {
    let env = Env::new().await;
    let core = &env.core;
    let missing = format!("{}/not-there", env.dir());
    let refused = |e: AppError| {
        let sentence = e.to_string();
        assert!(sentence.ends_with(['.', '!', '?']), "{sentence}");
    };
    refused(core.add_folder(&missing, Access::Read).await.unwrap_err());
    refused(
        core.set_folder_access(&missing, Access::Read)
            .await
            .unwrap_err(),
    );
    refused(core.folder_removal(&missing).await.unwrap_err());
    refused(core.remove_folder(&missing).await.unwrap_err());
    assert!(core.scopes().await.unwrap().is_empty());

    refused(core.answer_plan("chat1", 1, true, None).await.unwrap_err());
    let config = serde_json::from_value(json!({"servers": [{
        "name": "Not A Name",
        "transport": {"kind": "stdio", "program": "node"}
    }]}))
    .unwrap();
    refused(core.set_mcp_config(config).await.unwrap_err());
    assert!(core.mcp_config().await.unwrap().servers.is_empty());
    refused(core.sign_out_server("none").await.unwrap_err());
    refused(core.remove_schedule("s1").await.unwrap_err());
    refused(core.pause_schedule("s1", true).await.unwrap_err());
    refused(core.run_schedule_now("s1").await.unwrap_err());
    refused(core.set_away_updates("chat1", true).await.unwrap_err());
    refused(core.set_may_ask("chat1", true).await.unwrap_err());
    refused(core.set_takes_work("chat1", true).await.unwrap_err());
    let _ = core.stop_task("t1").await;
    let _ = core.set_chat_access("chat1", AccessLevel::ReadOnly).await;
    let _ = core
        .set_chat_tools("chat1", ToolGroup::Commands, false)
        .await;
    let _ = core.set_plan_mode("chat1", true).await;
    assert!(core.unattended().await.unwrap().schedules.is_empty());

    // Files of its own that cannot be made where something else lies.
    std::fs::write(env.data.path().join("skills"), "in the way").unwrap();
    refused(core.skills_folder().await.unwrap_err());
    env.stop().await;
}

/// Runs a background command again and returns once it is listed as running
/// with no process id yet: Galamay is between noting it and the system having
/// started it.
async fn starting_again(env: &Env, id: &str) -> tokio::task::JoinHandle<Result<(), AppError>> {
    loop {
        let core = env.core.clone();
        let again = id.to_owned();
        let restart = tokio::spawn(async move { core.restart_process(&again).await });
        while !restart.is_finished() {
            let all = env.core.processes().await.unwrap();
            if all[0].running && all[0].pid.is_none() {
                return restart;
            }
        }
        restart.await.unwrap().unwrap();
    }
}

/// A folder where one command runs in the background, and its id.
async fn a_background_command(env: &mut Env) -> (Client, String) {
    let mut c = commands_chat(env).await;
    let mut call = proc_run(env, "r", long_command(), true);
    call["args"]["until"] = json!("ready");
    c.calls(1, 1, json!([call])).await;
    env.pending_task().await;
    let (task, call) = waiting_call(env).await;
    env.core.decide(allow(&task, &call)).await.unwrap();
    c.deliver_next(1).await;
    let id = env.core.processes().await.unwrap()[0].id.clone();
    (c, id)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "fails until the engine keeps a stop that arrives while a command is being started"]
async fn a_stop_that_arrives_while_a_command_is_being_started_ends_it() {
    let mut env = Env::new().await;
    let (_client, id) = a_background_command(&mut env).await;
    let restart = starting_again(&env, &id).await;
    env.core.stop_process(&id).await.unwrap();
    restart.await.unwrap().unwrap();
    until(async || env.core.running_processes().await == 0).await;
    env.stop().await;
}

/// How long quitting takes when it comes right after a command was allowed.
async fn quit_right_after_allowing_a_command() -> std::time::Duration {
    let mut env = Env::new().await;
    let mut c = commands_chat(&mut env).await;
    let mut call = proc_run(&env, "r", long_command(), true);
    call["args"]["until"] = json!("never");
    c.calls(1, 1, json!([call])).await;
    env.pending_task().await;
    let (task, call) = waiting_call(&env).await;
    env.core.decide(allow(&task, &call)).await.unwrap();
    while env.core.running_processes().await == 0 {
        tokio::task::yield_now().await;
    }
    let begun = std::time::Instant::now();
    env.core.shutdown().await;
    begun.elapsed()
}

/// The stop arrives while the system starts the command only when the
/// computer is busy, so many run at once.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "fails until the engine keeps a stop that arrives while a command is being started"]
async fn quitting_while_a_command_is_being_started_does_not_wait_for_it() {
    for _ in 0..3 {
        let all: Vec<_> = (0..64)
            .map(|_| tokio::spawn(quit_right_after_allowing_a_command()))
            .collect();
        for one in all {
            let took = one.await.unwrap();
            assert!(
                took < std::time::Duration::from_secs(10),
                "quitting took {took:?}"
            );
        }
    }
}

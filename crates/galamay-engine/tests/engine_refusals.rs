//! What the desktop app is told when the engine cannot do what it asks: the
//! start that fails, settings that cannot be written, and names that are not
//! there. Nothing changes when the answer is an error.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use galamay_engine::{
    Access, AttachmentSettings, CONTROL_SETTINGS_FILE, ControlSettings, Engine, EngineError,
    Limits, ManualClock, McpConfig, NodeOptions, SETTINGS_LOG_FILE, SavedCommand, SavedPrompt,
    ServerConfig, ServerRule, Transport, WEB_SETTINGS_FILE,
};

/// The file at `dir/name` can no longer be written.
fn block_file(dir: &Path, name: &str) {
    let file = dir.join(name);
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir_all(file.join("in-the-way")).unwrap();
}

fn refused<T: std::fmt::Debug>(r: Result<T, EngineError>) -> String {
    match r {
        Err(EngineError::Refused(why)) => why,
        other => panic!("not refused: {other:?}"),
    }
}

fn server(name: &str, rule: ServerRule) -> McpConfig {
    McpConfig {
        servers: vec![ServerConfig {
            name: name.into(),
            // Off, so that nothing is started.
            enabled: false,
            transport: Transport::Stdio {
                program: std::env::current_exe().unwrap().display().to_string(),
                args: Vec::new(),
                cwd: None,
                env: Default::default(),
            },
            tools: Default::default(),
            call_secs: 20,
            rule,
        }],
    }
}

#[tokio::test]
async fn a_start_that_cannot_work_says_why() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("data");
    std::fs::write(&file, "not a folder").unwrap();
    let cfg = config(
        &file,
        Arc::new(ManualClock::new()),
        NodeOptions::default(),
        Limits::default(),
    );
    match Engine::start(cfg).await {
        Err(EngineError::Io(why)) => assert!(why.contains("could not be created"), "{why}"),
        other => panic!("started: {other:?}"),
    }

    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = taken.local_addr().unwrap().port();
    let mut cfg = config(
        &t.path().join("other"),
        Arc::new(ManualClock::new()),
        NodeOptions::default(),
        Limits::default(),
    );
    cfg.port = Some(port);
    match Engine::start(cfg).await {
        Err(EngineError::Bind { port: at, .. }) => assert_eq!(at, port),
        other => panic!("started: {other:?}"),
    }
}

/// A change that allows more is only made when it can be written into the
/// settings record; one that allows less goes through all the same.
#[tokio::test]
async fn what_allows_more_needs_the_settings_record() {
    let env = Env::new().await;
    let engine = env.engine();
    assert!(format!("{engine:?}").contains(&engine.port().to_string()));
    let mut web = engine.web_settings();
    web.enabled = false;
    engine.set_web_settings(web.clone()).await.unwrap();
    engine
        .set_mcp_config(server("stub", ServerRule::Block))
        .await
        .unwrap();

    block_file(env.data.path(), SETTINGS_LOG_FILE);
    web.enabled = true;
    assert!(matches!(
        engine.set_web_settings(web.clone()).await,
        Err(EngineError::Io(_))
    ));
    assert!(!engine.web_settings().enabled);
    assert!(matches!(
        engine.set_mcp_config(server("stub", ServerRule::Ask)).await,
        Err(EngineError::Io(_))
    ));
    assert_eq!(engine.mcp_config().servers[0].rule, ServerRule::Block);

    // Stricter: made though it cannot be recorded.
    engine
        .set_mcp_config(server("stub", ServerRule::Allow))
        .await
        .unwrap_err();
    let mut strict = engine.mcp_config();
    strict.servers[0].enabled = false;
    engine.set_mcp_config(strict).await.unwrap();
}

#[tokio::test]
async fn a_tightening_goes_through_without_the_settings_record() {
    let env = Env::new().await;
    let engine = env.engine();
    engine
        .set_mcp_config(server("stub", ServerRule::Ask))
        .await
        .unwrap();
    block_file(env.data.path(), SETTINGS_LOG_FILE);
    let mut web = engine.web_settings();
    web.enabled = false;
    engine.set_web_settings(web).await.unwrap();
    assert!(!engine.web_settings().enabled);
    engine
        .set_mcp_config(server("stub", ServerRule::Block))
        .await
        .unwrap();
    assert_eq!(engine.mcp_config().servers[0].rule, ServerRule::Block);
}

#[tokio::test]
async fn settings_that_cannot_be_written_are_not_changed() {
    let env = Env::new().await;
    let engine = env.engine();
    let attach = engine.attachment_settings();
    let safety = engine.safety_settings();
    let control = engine.control_settings();
    block_file(env.data.path(), WEB_SETTINGS_FILE);
    block_file(env.data.path(), galamay_engine::ATTACHMENT_SETTINGS_FILE);
    block_file(env.data.path(), galamay_engine::SAFETY_SETTINGS_FILE);
    block_file(env.data.path(), CONTROL_SETTINGS_FILE);

    let web = engine.web_settings();
    let mut changed = web.clone();
    changed.enabled = !web.enabled;
    assert!(matches!(
        engine.set_web_settings(changed).await,
        Err(EngineError::Io(_))
    ));
    assert_eq!(engine.web_settings(), web);

    let new = AttachmentSettings {
        long_results_as_file: !attach.long_results_as_file,
        ..attach
    };
    assert!(matches!(
        engine.set_attachment_settings(new).await,
        Err(EngineError::Io(_))
    ));
    assert_eq!(engine.attachment_settings(), attach);

    let mut new = safety;
    new.mask_secrets = !safety.mask_secrets;
    assert!(matches!(
        engine.set_safety_settings(new).await,
        Err(EngineError::Io(_))
    ));
    assert_eq!(engine.safety_settings(), safety);

    // The control server is stopped again when its switch cannot be kept.
    let on = ControlSettings {
        enabled: true,
        ..control
    };
    assert!(matches!(
        engine.set_control_settings(on).await,
        Err(EngineError::Io(_))
    ));
    assert_eq!(engine.control_settings(), control);
    assert!(engine.control_endpoint().is_none());
    assert!(!env.data.path().join(galamay_engine::CONTROL_FILE).exists());
}

#[tokio::test]
async fn names_that_are_not_there_are_refused() {
    let env = Env::new().await;
    let engine = env.engine();
    for why in [
        refused(engine.process_output("p9", 1, 10).await),
        refused(engine.stop_process("p9").await),
        refused(engine.restart_process("p9").await),
        refused(engine.more_time("p9", 60).await),
        refused(engine.to_background("p9").await),
        refused(engine.set_process_limit("p9", None).await),
    ] {
        assert!(!why.is_empty());
    }
    assert!(refused(engine.tell_about_process("p9", "look").await).contains("not in the list"));
    assert!(refused(engine.tell_about_process("p9", &"x".repeat(2_001)).await).contains("longer"));
    assert!(refused(engine.tell_about_process("p9", "a\u{7}b").await).contains("cannot be typed"));

    assert!(engine.prepare_sign_in("none").await.is_err());
    assert!(
        engine
            .start_sign_in("none", None, None, false)
            .await
            .is_err()
    );
    assert!(engine.sign_out_server("none").await.is_err());
    engine.cancel_sign_in("none");
    assert!(refused(engine.set_chat_role("chat1", Some("none")).await).contains("No role"));
    assert!(
        engine
            .set_mcp_config(server("No Name", ServerRule::Ask))
            .await
            .is_err()
    );
    assert!(engine.mcp_config().servers.is_empty());

    let why = refused(
        engine
            .set_my_commands(vec![SavedCommand {
                name: "Not A Name".into(),
                description: String::new(),
                program: "x".into(),
                args: Vec::new(),
                cwd: ".".into(),
            }])
            .await,
    );
    assert!(why.starts_with("Nothing was saved: "), "{why}");
    let why = refused(
        engine
            .set_prompts(vec![SavedPrompt {
                name: String::new(),
                text: "x".into(),
            }])
            .await,
    );
    assert!(why.starts_with("Nothing was saved: "), "{why}");
    assert!(engine.my_commands().is_empty());

    assert!(!engine.unpair().await.unwrap(), "nothing was paired");
    assert!(!engine.rename_pairing(Some("Mine")).unwrap());
    assert!(engine.todo_lists().await.unwrap().is_empty());
    assert!(engine.scopes().await.unwrap().is_empty());
}

/// The instruction block lists the granted folders and has a limit: a grant
/// that would pass it is taken back.
#[tokio::test]
async fn a_grant_that_no_longer_fits_the_instructions_is_taken_back() {
    let env = Env::new().await;
    let engine = env.engine();
    let long = "n".repeat(100);
    let mut granted = 0usize;
    let why = loop {
        let dir = env.root.path().join(format!("{long}{granted:05}"));
        std::fs::create_dir(&dir).unwrap();
        // The same long path every time, so the block fills up.
        match engine.add_scope(&fwd(&dir), Access::Read).await {
            Ok(_) => granted += 1,
            Err(e) => break e.to_string(),
        }
        assert!(granted < 2_000, "no limit was met");
    };
    assert!(why.contains("cannot grant more folders"), "{why}");
    assert_eq!(engine.scopes().await.unwrap().len(), granted);
}

//! The last paths of the engine's public face and of the control tools:
//! what is refused when it cannot be written down, and what the app and a
//! control client are told then.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ControlSettings, EngineError};
use galamay_node::allow::{RuleDraft, RuleScope};
use galamay_protocol::access::AccessLevel;

/// A folder where the file that is written first belongs: nothing can be
/// saved there.
fn unwritable(env: &Env, file: &str) {
    std::fs::create_dir_all(env.data.path().join(format!("{file}.tmp")).join("x")).unwrap();
}

#[tokio::test]
async fn a_choice_that_cannot_be_written_is_refused_and_not_in_force() {
    let env = Env::new().await;

    let before = env.engine().site_sizes();
    unwritable(&env, "site-settings.json");
    let why = env
        .engine()
        .set_site_result_chars("chatgpt", Some(5_000))
        .await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    let chars =
        |list: &[galamay_engine::SiteSize]| list.iter().map(|s| s.result_chars).collect::<Vec<_>>();
    assert_eq!(chars(&env.engine().site_sizes()), chars(&before));

    let was = env.engine().extra_tools();
    unwritable(&env, "extra-tools.json");
    let mut on = was;
    on.clipboard = true;
    let why = env.engine().set_extra_tools(on).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert_eq!(env.engine().extra_tools(), was);

    unwritable(&env, "workstyle-settings.json");
    let style = env.engine().workstyle_settings();
    let why = env.engine().set_workstyle_settings(style).await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    env.stop().await;
}

#[tokio::test]
async fn control_is_not_switched_on_when_the_choice_cannot_be_kept() {
    let env = Env::new().await;
    unwritable(&env, "control-settings.json");
    let why = env
        .engine()
        .set_control_settings(ControlSettings {
            enabled: true,
            allow_send: false,
            allow_mode_switch: false,
        })
        .await;
    assert!(matches!(why, Err(EngineError::Io(_))), "{why:?}");
    assert!(!env.engine().control_settings().enabled);
    assert!(env.engine().control_endpoint().is_none());
    env.stop().await;
}

/// A removal of a command rule or a folder that is not there changes nothing.
#[tokio::test]
async fn removing_what_is_not_there_says_so() {
    let env = Env::new().await;
    env.grant(Access::Read).await;
    assert!(!env.engine().remove_command_rule("r-none").await.unwrap());
    let other = tempfile::tempdir().unwrap();
    let plan = env
        .engine()
        .scope_removal(&fwd(other.path()))
        .await
        .unwrap();
    assert!(plan.changes.is_empty(), "{plan:?}");
    env.stop().await;
}

#[tokio::test]
async fn a_level_or_a_list_that_cannot_be_saved_is_refused_with_a_reason() {
    let env = Env::new().await;
    let engine = env.engine();
    let long = "c".repeat(300);
    let why = engine
        .set_chat_access(&long, AccessLevel::ReadOnly)
        .await
        .unwrap_err()
        .to_string();
    assert!(why.contains("no id to keep a level for"), "{why}");

    // A level that cannot be written still holds, and the app is told.
    unwritable(&env, "chat-access.json");
    for note in [
        engine.set_default_access(AccessLevel::ReadOnly).await,
        engine.set_chat_access("chat1", AccessLevel::ReadOnly).await,
    ] {
        let note = note.unwrap().unwrap();
        assert!(note.contains("could not be saved"), "{note}");
    }
    assert_eq!(engine.default_access(), AccessLevel::ReadOnly);

    unwritable(&env, "roles.json");
    let why = engine.set_roles(Vec::new()).await.unwrap_err().to_string();
    assert!(why.contains("Nothing was saved"), "{why}");

    unwritable(&env, "hooks.json");
    let why = engine.set_hooks(Vec::new()).await.unwrap_err().to_string();
    assert!(why.contains("Nothing was saved"), "{why}");

    let program = if cfg!(windows) { "ping" } else { "sleep" };
    let rule = engine
        .add_command_rule(RuleDraft {
            program: program.into(),
            scope: RuleScope::Any,
            args: Vec::new(),
        })
        .unwrap();
    unwritable(&env, "command-rules.json");
    let why = engine.remove_command_rule(&rule.id).await;
    assert!(matches!(why, Err(EngineError::Refused(_))), "{why:?}");
    assert_eq!(engine.command_rules().len(), 1);
    env.stop().await;
}

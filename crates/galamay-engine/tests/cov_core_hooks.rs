//! What saving the user's hooks answers when it cannot be done. It stands
//! outside the engine, as nothing inside it changes the list.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::ErrorKind::Other;

use galamay_engine::{Engine, EngineConfig, EngineError, HOOKS_FILE};

async fn engine() -> (tempfile::TempDir, Engine) {
    let data = tempfile::tempdir().unwrap();
    let mut cfg = EngineConfig::new(data.path());
    cfg.port = Some(0);
    let engine = Engine::start(cfg).await.unwrap();
    (data, engine)
}

#[tokio::test]
async fn a_save_that_does_not_come_back_says_the_engine_stopped() {
    let (data, engine) = engine().await;
    // Each step of the save in turn, until it gets through all of them.
    let mut steps = 0;
    loop {
        let fails = galamay_node::fault::arm("engine.step", data.path(), steps, Other);
        let got = engine.set_hooks(Vec::new()).await;
        if fails.fired() == 0 {
            got.unwrap();
            break;
        }
        assert!(matches!(got, Err(EngineError::Stopped)), "step {steps}");
        assert!(!data.path().join(HOOKS_FILE).exists(), "step {steps}");
        steps += 1;
    }
    assert_eq!(steps, 2);
    engine.stop().await;
}

#[tokio::test]
async fn a_list_that_cannot_be_written_is_said() {
    let (data, engine) = engine().await;
    // A folder where the new list is written first.
    std::fs::create_dir(data.path().join(format!("{HOOKS_FILE}.tmp"))).unwrap();
    let why = engine.set_hooks(Vec::new()).await.unwrap_err();
    assert!(matches!(why, EngineError::Refused(_)), "{why}");
    assert!(engine.hooks().is_empty());
    engine.stop().await;
}

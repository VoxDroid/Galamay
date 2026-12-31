//! A listed folder's level set in one step, and what happens to the grants
//! when the instruction block has no room for the change.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::ErrorKind::Other;
use std::path::Path;

use common::*;
use galamay_engine::{Access, Engine, EngineError, Scope};

/// The grant of the folder named as `path` is.
async fn listed(engine: &Engine, path: &str) -> Scope {
    let name = Path::new(path).file_name().unwrap();
    engine
        .scopes()
        .await
        .unwrap()
        .into_iter()
        .find(|s| Path::new(&s.path).file_name() == Some(name))
        .expect("still granted")
}

fn folder(env: &Env, name: &str) -> String {
    let dir = env.root.path().join(name);
    std::fs::create_dir(&dir).unwrap();
    fwd(&dir)
}

#[tokio::test]
async fn a_level_is_set_at_once_and_told_to_the_chats() {
    let mut env = Env::new().await;
    let dir = env.dir();
    env.grant(Access::Read).await;
    let mut c = env.ready(1).await;

    for commands in [true, false] {
        let set = env.engine().set_scope_write(&dir, commands).await.unwrap();
        assert_eq!((set.access, set.commands), (Access::ReadWrite, commands));
        let told = c.expect_type("instructions").await;
        let text = told["text"].as_str().unwrap();
        assert_eq!(text.contains("proc.run"), commands, "{text}");
    }

    // A step that does not come back is said, whichever it is.
    let mut steps = 0;
    loop {
        let fails = galamay_node::fault::arm("engine.step", env.data.path(), steps, Other);
        let got = env.engine().set_scope_write(&dir, false).await;
        if fails.fired() == 0 {
            got.unwrap();
            break;
        }
        assert!(matches!(got, Err(EngineError::Stopped)), "step {steps}");
        steps += 1;
    }
    assert!(steps >= 2, "{steps}");
    env.stop().await;
}

/// Grants folders named `prefix` and a number, for reading, until one no
/// longer fits.
async fn fill(env: &Env, prefix: &str) -> Vec<String> {
    let mut dirs = Vec::new();
    loop {
        let dir = folder(env, &format!("{prefix}{:05}", dirs.len()));
        if env.engine().add_scope(&dir, Access::Read).await.is_err() {
            return dirs;
        }
        dirs.push(dir);
        assert!(dirs.len() < 2_000, "no limit was met");
    }
}

/// With the block full: a moved folder keeps its grant when its longer path
/// does not fit, and a level that does not fit is taken back.
#[tokio::test]
async fn a_change_that_no_longer_fits_the_instructions_is_taken_back() {
    let env = Env::new().await;
    let engine = env.engine();
    let writable = folder(&env, "writable");
    engine
        .add_scope(&writable, Access::ReadWrite)
        .await
        .unwrap();
    let long = fill(&env, &"n".repeat(140)).await;
    // Short names take most of the room that is left.
    let short = fill(&env, "s").await;
    let granted = 1 + long.len() + short.len();

    let moved = format!("{}{}", long[0], "m".repeat(105));
    std::fs::rename(&long[0], &moved).unwrap();
    let why = engine.add_scope(&moved, Access::Read).await.unwrap_err();
    assert!(why.to_string().contains("cannot grant more folders"));
    assert_eq!(engine.scopes().await.unwrap().len(), granted);
    assert_eq!(listed(engine, &moved).await.access, Access::Read);

    // Each raise makes a line a little longer, until one does not fit.
    let mut refused = None;
    for dir in &long[1..] {
        if let Err(why) = engine.set_scope_write(dir, false).await {
            assert!(why.to_string().contains("cannot grant more folders"));
            refused = Some(dir);
            break;
        }
    }
    let refused = refused.expect("every folder was raised");
    assert_eq!(listed(engine, refused).await.access, Access::Read);

    // Commands add their tools to the block: more than the room left. The
    // third step takes the change back; when that does not come back, it is
    // not said to have been taken back.
    let fails = galamay_node::fault::arm("engine.step", env.data.path(), 2, Other);
    let got = engine.set_scope_write(&writable, true).await;
    assert!(matches!(got, Err(EngineError::Stopped)));
    assert_eq!(fails.fired(), 1);
    drop(fails);
    assert!(listed(engine, &writable).await.commands);
    engine.set_commands(&writable, false).await.unwrap();
    let why = engine.set_scope_write(&writable, true).await.unwrap_err();
    assert!(why.to_string().contains("cannot grant more folders"));
    let kept = listed(engine, &writable).await;
    assert_eq!((kept.access, kept.commands), (Access::ReadWrite, false));

    // With the block over its limit, what takes something away still holds.
    engine.set_commands(&writable, true).await.unwrap();
    let less = engine.set_scope_write(&writable, false).await.unwrap();
    assert_eq!((less.access, less.commands), (Access::ReadWrite, false));
    engine.set_commands(&writable, true).await.unwrap();
    let less = engine.add_scope(&writable, Access::Read).await.unwrap();
    assert_eq!((less.access, less.commands), (Access::Read, false));
    env.stop().await;
}

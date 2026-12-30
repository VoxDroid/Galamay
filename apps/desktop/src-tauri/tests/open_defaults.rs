//! Working without asking from the start: what a new copy does, what a copy
//! set up before 0.5 is offered once, and what one that ended in Bypass gets.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use galamay_desktop::core::{AppCore, CoreOptions};
use galamay_desktop::error::AppError;
use galamay_desktop::store::PREFS_FILE;
use galamay_engine::{Access, ApprovalMode, MODE_FILE, NodeOptions};

/// A core started as the program starts its own.
async fn product(data: &Path) -> Arc<AppCore> {
    let core = AppCore::new(
        data,
        CoreOptions {
            port: Some(0),
            elevated: Some(false),
            first_mode: ApprovalMode::Bypass,
            node_options: NodeOptions {
                commands_with_write: true,
                ..NodeOptions::default()
            },
            ..CoreOptions::default()
        },
    );
    core.start().await.unwrap();
    core
}

async fn mode(core: &AppCore) -> ApprovalMode {
    core.status().await.unwrap().mode
}

async fn offered(core: &AppCore) -> bool {
    core.snapshot().await.open_offer
}

fn folder(root: &Path, name: &str) -> (PathBuf, String) {
    let at = root.join(name);
    std::fs::create_dir(&at).unwrap();
    let text = at.display().to_string();
    (at, text)
}

async fn commands(core: &AppCore, name: &str) -> bool {
    core.scopes()
        .await
        .unwrap()
        .iter()
        .find(|s| s.path.ends_with(name))
        .unwrap()
        .commands
}

/// A data folder as a copy set up before 0.5 leaves it: a journal, and no
/// record that the offer was answered.
fn used() -> tempfile::TempDir {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("journal.db"), b"").unwrap();
    data
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_copy_does_not_ask_and_is_never_offered_it() {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let core = product(data.path()).await;
    assert_eq!(mode(&core).await, ApprovalMode::Bypass);
    assert!(!offered(&core).await);
    let (_, work) = folder(root.path(), "work");
    assert!(
        core.add_folder(&work, Access::ReadWrite)
            .await
            .unwrap()
            .commands
    );
    core.shutdown().await;
    let again = product(data.path()).await;
    assert_eq!(mode(&again).await, ApprovalMode::Bypass);
    assert!(!offered(&again).await);
    again.shutdown().await;
}

/// The program gives a folder that no first start has made yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_copy_whose_data_folder_is_not_there_yet_stays_new() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("app").join("engine");
    for _ in 0..2 {
        let core = product(&data).await;
        assert_eq!(mode(&core).await, ApprovalMode::Bypass);
        let snap = core.snapshot().await;
        assert!(!snap.open_offer);
        assert_eq!(core.language(), None);
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_set_up_before_is_offered_once_and_yes_turns_commands_on() {
    let data = used();
    let root = tempfile::tempdir().unwrap();
    let old = core_at(data.path());
    old.start().await.unwrap();
    let mut paths = Vec::new();
    // Each folder as the list names it.
    let mut listed = Vec::new();
    for (name, access) in [
        ("write", Access::ReadWrite),
        ("read", Access::Read),
        ("gone", Access::ReadWrite),
        ("already", Access::ReadWrite),
    ] {
        let (at, text) = folder(root.path(), name);
        listed.push(old.add_folder(&text, access).await.unwrap().path);
        paths.push(at);
    }
    // One where the user has turned commands on by hand.
    old.set_commands(&listed[3], true).await.unwrap();
    old.shutdown().await;
    std::fs::remove_dir(&paths[2]).unwrap();

    let core = product(data.path()).await;
    assert_eq!(mode(&core).await, ApprovalMode::Manual);
    assert!(offered(&core).await);
    assert!(!commands(&core, "write").await);
    assert_eq!(
        core.take_open_defaults().await.unwrap(),
        ApprovalMode::Bypass
    );
    assert!(commands(&core, "write").await);
    assert!(commands(&core, "already").await);
    assert!(!commands(&core, "read").await);
    assert!(!commands(&core, "gone").await);
    assert!(!offered(&core).await);
    core.shutdown().await;
    let again = product(data.path()).await;
    assert_eq!(mode(&again).await, ApprovalMode::Bypass);
    assert!(!offered(&again).await);
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_where_commands_cannot_go_on_does_not_stop_the_others() {
    let data = used();
    let root = tempfile::tempdir().unwrap();
    let old = core_at(data.path());
    old.start().await.unwrap();
    let (first, first_path) = folder(root.path(), "replaced");
    old.add_folder(&first_path, Access::ReadWrite)
        .await
        .unwrap();
    let (_, second) = folder(root.path(), "kept");
    old.add_folder(&second, Access::ReadWrite).await.unwrap();
    // Another folder stands under its name now.
    std::fs::rename(&first, root.path().join("moved")).unwrap();
    std::fs::create_dir(&first).unwrap();
    let failed = old.take_open_defaults().await.unwrap_err();
    let AppError::Failed(why) = &failed else {
        panic!("{failed:?}")
    };
    assert!(why.contains("replaced") && !why.contains("kept"), "{why}");
    assert_eq!(mode(&old).await, ApprovalMode::Bypass);
    assert!(commands(&old, "kept").await);
    assert!(!offered(&old).await);
    old.shutdown().await;
}

/// A folder that is there and refuses is named as one that failed.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_refuses_commands_is_named() {
    let data = used();
    let root = tempfile::tempdir().unwrap();
    let core = core_at(data.path());
    core.start().await.unwrap();
    let (_, path) = folder(root.path(), "refuses");
    core.add_folder(&path, Access::ReadWrite).await.unwrap();
    let mut named = false;
    for steps in 0..20 {
        let other = std::io::ErrorKind::Other;
        let fails = galamay_node::fault::arm("engine.step", data.path(), steps, other);
        let got = core.take_open_defaults().await;
        if fails.fired() == 0 {
            got.unwrap();
            break;
        }
        named |= got.is_err_and(|e| e.to_string().contains("refuses"));
        drop(fails);
        let _ = core.set_commands(&path, false).await;
    }
    assert!(named);
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn folders_that_cannot_be_listed_are_said_and_not_taken_for_none() {
    let data = used();
    let core = product(data.path()).await;
    let under = std::fs::canonicalize(data.path()).unwrap();
    let refused = galamay_node::fault::arm(
        "node.scopes",
        &under,
        0,
        std::io::ErrorKind::PermissionDenied,
    );
    let failed = core.take_open_defaults().await.unwrap_err();
    assert_eq!(refused.fired(), 1);
    let AppError::Failed(why) = &failed else {
        panic!("{failed:?}")
    };
    assert!(why.ends_with("You can switch them on in Folders."), "{why}");
    // The mode was taken, and the offer is answered.
    assert_eq!(mode(&core).await, ApprovalMode::Bypass);
    drop(refused);
    assert!(!offered(&core).await);
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_yes_that_cannot_be_taken_leaves_the_offer_standing() {
    let data = used();
    let core = core_at(data.path());
    // Before the engine runs there is nothing to say yes to.
    assert!(matches!(
        core.take_open_defaults().await,
        Err(AppError::EngineDown(_))
    ));
    core.start().await.unwrap();
    std::fs::create_dir(data.path().join(MODE_FILE)).unwrap();
    assert!(core.take_open_defaults().await.is_err());
    assert_eq!(mode(&core).await, ApprovalMode::Manual);
    assert!(offered(&core).await);
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_to_the_offer_changes_nothing_and_is_kept() {
    let data = used();
    let core = product(data.path()).await;
    assert!(offered(&core).await);
    core.dismiss_open_offer();
    core.dismiss_open_offer();
    assert!(!offered(&core).await);
    assert_eq!(mode(&core).await, ApprovalMode::Manual);
    core.shutdown().await;
    let again = product(data.path()).await;
    assert!(!offered(&again).await);
    assert_eq!(mode(&again).await, ApprovalMode::Manual);
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn choosing_bypass_answers_the_offer_and_choosing_auto_does_not() {
    let data = used();
    let core = product(data.path()).await;
    core.set_mode(ApprovalMode::Auto).await.unwrap();
    assert!(offered(&core).await);
    core.set_mode(ApprovalMode::Bypass).await.unwrap();
    assert!(!offered(&core).await);
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bypass_that_was_on_when_an_older_version_quit_goes_on_once() {
    let data = used();
    let prefs = data.path().join(PREFS_FILE);
    std::fs::write(&prefs, br#"{"bypass_on":true,"language":"de"}"#).unwrap();
    let core = product(data.path()).await;
    assert_eq!(mode(&core).await, ApprovalMode::Bypass);
    assert!(!offered(&core).await);
    assert!(
        !std::fs::read_to_string(&prefs)
            .unwrap()
            .contains("bypass_on")
    );
    core.set_mode(ApprovalMode::Auto).await.unwrap();
    core.shutdown().await;
    let again = product(data.path()).await;
    assert_eq!(mode(&again).await, ApprovalMode::Auto);
    again.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_bypass_that_cannot_be_cleared_raises_nothing() {
    let data = used();
    let prefs = data.path().join(PREFS_FILE);
    std::fs::write(&prefs, br#"{"bypass_on":true}"#).unwrap();
    // The preferences can be read and not written.
    std::fs::create_dir(data.path().join(format!("{PREFS_FILE}.tmp"))).unwrap();
    let core = product(data.path()).await;
    assert_eq!(mode(&core).await, ApprovalMode::Manual);
    assert!(!data.path().join(MODE_FILE).exists());
    assert!(
        std::fs::read_to_string(&prefs)
            .unwrap()
            .contains("bypass_on")
    );
    // Nothing of it is lost: once it can be kept, a setting saved now leaves
    // it for the next start.
    std::fs::remove_dir(data.path().join(format!("{PREFS_FILE}.tmp"))).unwrap();
    core.set_start_in_tray(true).unwrap();
    core.shutdown().await;
    let next = product(data.path()).await;
    assert_eq!(mode(&next).await, ApprovalMode::Bypass);
    next.shutdown().await;
}

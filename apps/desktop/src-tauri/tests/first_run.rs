//! What a new copy sets up by itself when its first browser pairs: the folder
//! `Galamay` in the home folder and starting with the computer, each once ever
//! and only where nothing of the user's is touched. And "stop everything"
//! when there is no engine.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use galamay_desktop::core::{AppCore, CoreOptions, FirstRun};
use galamay_desktop::store::{FirstSetup, PREFS_FILE};
use galamay_engine::Access;
use tempfile::TempDir;

/// A new copy over `data` whose user's home folder is `home`.
fn copy(data: &Path, home: &Path, at_sign_in: bool, no_tray: bool) -> Arc<AppCore> {
    AppCore::new(
        data,
        CoreOptions {
            port: Some(0),
            elevated: Some(false),
            no_tray,
            first_run: Some(FirstRun {
                home: home.to_owned(),
                at_sign_in,
            }),
            ..CoreOptions::default()
        },
    )
}

struct New {
    data: TempDir,
    home: TempDir,
    core: Arc<AppCore>,
}

async fn new_copy() -> New {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let core = copy(data.path(), home.path(), true, false);
    core.start().await.unwrap();
    New { data, home, core }
}

/// Sets the copy up; says whether anything was done and how often it was asked
/// to start with the computer, which answers `works`.
async fn set_up(core: &AppCore, works: bool) -> (bool, usize) {
    let asked = AtomicUsize::new(0);
    let done = core
        .set_up_new_copy(|| {
            asked.fetch_add(1, Ordering::SeqCst);
            works
        })
        .await;
    (done, asked.load(Ordering::SeqCst))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_first_pairing_makes_and_grants_the_folder_and_starts_with_the_computer_once() {
    let n = new_copy().await;
    assert_eq!(n.core.snapshot().await.first_setup, None);
    assert_eq!(set_up(&n.core, true).await, (true, 1));
    let scopes = n.core.scopes().await.unwrap();
    assert_eq!(scopes.len(), 1);
    assert!(scopes[0].path.ends_with("Galamay"), "{}", scopes[0].path);
    assert_eq!(scopes[0].access, Access::ReadWrite);
    assert!(scopes[0].commands, "everything is allowed there");
    assert!(n.home.path().join("Galamay").is_dir());
    let done = Some(FirstSetup {
        folder: Some(scopes[0].path.clone()),
        starts_with_computer: true,
    });
    assert_eq!(n.core.snapshot().await.first_setup, done);
    assert!(n.core.start_in_tray());
    // Kept until seen, also over a restart, and never done again.
    n.core.shutdown().await;
    let again = copy(n.data.path(), n.home.path(), true, false);
    again.start().await.unwrap();
    assert_eq!(again.first_setup(), done);
    again.remove_folder(&scopes[0].path).await.unwrap();
    // The folder is gone, so it is not told of any more.
    assert_eq!(
        again.first_setup(),
        Some(FirstSetup {
            folder: None,
            starts_with_computer: true,
        })
    );
    again.set_start_in_tray(false).unwrap();
    assert_eq!(set_up(&again, true).await, (false, 0));
    assert!(again.scopes().await.unwrap().is_empty());
    assert!(!again.start_in_tray());
    again.dismiss_first_setup();
    assert_eq!(again.first_setup(), None);
    again.shutdown().await;
}

/// The switch was used before the first browser paired: whatever it was set to
/// stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_choice_made_with_the_switch_is_not_overridden() {
    let n = new_copy().await;
    n.core.note_start_choice();
    assert_eq!(set_up(&n.core, true).await, (true, 0));
    let done = n.core.first_setup().unwrap();
    assert!(!done.starts_with_computer);
    assert!(!n.core.start_in_tray());
    // With only the folder in it, removing that leaves nothing to tell of.
    n.core.remove_folder(&done.folder.unwrap()).await.unwrap();
    assert_eq!(n.core.first_setup(), None);
    // Nothing set up: removing a folder of the user's own is as before.
    let mine = tempfile::tempdir().unwrap();
    let granted = n
        .core
        .add_folder(mine.path().to_str().unwrap(), Access::Read)
        .await
        .unwrap();
    n.core.remove_folder(&granted.path).await.unwrap();
    assert_eq!(n.core.first_setup(), None);
    n.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_of_that_name_that_holds_something_is_left_alone() {
    for held in ["folder", "file"] {
        let n = new_copy().await;
        let galamay = n.home.path().join("Galamay");
        if held == "folder" {
            std::fs::create_dir(&galamay).unwrap();
            std::fs::write(galamay.join("mine.txt"), "mine").unwrap();
        } else {
            std::fs::write(&galamay, "mine").unwrap();
        }
        // Nothing done at all: it could not start with the computer either.
        assert_eq!(set_up(&n.core, false).await, (false, 1), "{held}");
        assert!(n.core.scopes().await.unwrap().is_empty());
        assert_eq!(n.core.first_setup(), None);
        assert!(!n.core.start_in_tray());
        n.core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_folder_of_that_name_is_granted() {
    let n = new_copy().await;
    std::fs::create_dir(n.home.path().join("Galamay")).unwrap();
    assert_eq!(set_up(&n.core, false).await, (true, 1));
    let done = n.core.first_setup().unwrap();
    assert!(done.folder.is_some());
    assert!(!done.starts_with_computer);
    n.core.shutdown().await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_link_of_that_name_is_left_alone() {
    let n = new_copy().await;
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), n.home.path().join("Galamay")).unwrap();
    assert_eq!(set_up(&n.core, false).await, (false, 1));
    assert!(n.core.scopes().await.unwrap().is_empty());
    n.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_cannot_be_made_or_granted_is_left_out_without_a_word() {
    // No home folder to make it in.
    let data = tempfile::tempdir().unwrap();
    let core = copy(
        data.path(),
        &data.path().join("no").join("home"),
        true,
        false,
    );
    core.start().await.unwrap();
    assert_eq!(set_up(&core, true).await, (true, 1));
    assert_eq!(core.first_setup().unwrap().folder, None);
    core.shutdown().await;
    // A home inside Galamay's own data folder: the engine refuses the grant.
    let data = tempfile::tempdir().unwrap();
    let home = data.path().join("home");
    let core = copy(data.path(), &home, false, false);
    core.start().await.unwrap();
    std::fs::create_dir(&home).unwrap();
    assert_eq!(set_up(&core, true).await, (false, 0));
    assert!(core.scopes().await.unwrap().is_empty());
    core.shutdown().await;
    // No engine to grant it.
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let core = copy(data.path(), home.path(), false, false);
    assert_eq!(set_up(&core, true).await, (false, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_folder_was_granted_none_is_made_even_when_it_was_removed() {
    let n = new_copy().await;
    let mine = tempfile::tempdir().unwrap();
    let granted = n
        .core
        .add_folder(mine.path().to_str().unwrap(), Access::Read)
        .await
        .unwrap();
    n.core
        .add_folder(mine.path().to_str().unwrap(), Access::ReadWrite)
        .await
        .unwrap();
    n.core.remove_folder(&granted.path).await.unwrap();
    assert_eq!(set_up(&n.core, true).await, (true, 1));
    assert!(!n.home.path().join("Galamay").exists());
    let done = n.core.first_setup().unwrap();
    assert_eq!((done.folder, done.starts_with_computer), (None, true));
    n.core.shutdown().await;
}

/// A folder granted before, whose note was never kept, still counts.
#[tokio::test(flavor = "multi_thread")]
async fn none_is_made_beside_a_folder_the_journal_knows() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let mine = tempfile::tempdir().unwrap();
    let core = copy(data.path(), home.path(), true, false);
    core.start().await.unwrap();
    core.add_folder(mine.path().to_str().unwrap(), Access::Read)
        .await
        .unwrap();
    core.shutdown().await;
    let prefs = data.path().join(PREFS_FILE);
    let kept = std::fs::read_to_string(&prefs).unwrap();
    let lost = kept.replace("\"folder_granted\": true", "\"folder_granted\": false");
    assert_ne!(kept, lost);
    std::fs::write(&prefs, lost).unwrap();
    let core = copy(data.path(), home.path(), true, false);
    core.start().await.unwrap();
    assert_eq!(set_up(&core, true).await, (true, 1));
    assert!(!home.path().join("Galamay").exists());
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_portable_copy_and_a_desktop_without_a_tray_do_not_start_with_the_computer() {
    for (at_sign_in, no_tray) in [(false, false), (true, true)] {
        let data = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let core = copy(data.path(), home.path(), at_sign_in, no_tray);
        core.start().await.unwrap();
        assert_eq!(
            set_up(&core, true).await,
            (true, 0),
            "{at_sign_in} {no_tray}"
        );
        assert!(!core.first_setup().unwrap().starts_with_computer);
        assert!(!core.start_in_tray());
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_used_before_and_one_that_may_set_up_nothing_do_nothing() {
    let data = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join(PREFS_FILE), b"{}").unwrap();
    let core = copy(data.path(), home.path(), true, false);
    core.start().await.unwrap();
    assert_eq!(set_up(&core, true).await, (false, 0));
    assert!(!home.path().join("Galamay").exists());
    // Nor is anything noted of a folder it is given.
    let mine = tempfile::tempdir().unwrap();
    let path = mine.path().to_str().unwrap();
    core.add_folder(path, Access::Read).await.unwrap();
    let kept = std::fs::read_to_string(data.path().join(PREFS_FILE)).unwrap();
    assert!(!kept.contains(r#""folder_granted":true"#), "{kept}");
    core.shutdown().await;
    // Tests and builds of a developer: the first pairing passes unused.
    let data = tempfile::tempdir().unwrap();
    let core = common::core_at(data.path());
    core.start().await.unwrap();
    assert_eq!(set_up(&core, true).await, (false, 0));
    assert!(core.scopes().await.unwrap().is_empty());
    core.shutdown().await;
}

/// Not kept as done, it would be done again after the next start.
#[tokio::test(flavor = "multi_thread")]
async fn a_setup_that_cannot_be_noted_is_not_made() {
    let n = new_copy().await;
    std::fs::remove_file(n.data.path().join(PREFS_FILE)).unwrap();
    std::fs::create_dir(n.data.path().join(PREFS_FILE)).unwrap();
    assert_eq!(set_up(&n.core, true).await, (false, 0));
    assert!(!n.home.path().join("Galamay").exists());
    n.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_everything_without_an_engine_says_so() {
    let data = tempfile::tempdir().unwrap();
    let core = common::core_at(data.path());
    assert!(core.stop_all().await.is_err());
    core.start().await.unwrap();
    assert_eq!(core.stop_all().await, Ok(()));
    core.shutdown().await;
}

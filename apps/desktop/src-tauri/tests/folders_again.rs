//! Adding a folder that is listed already, however its path is spelled, one
//! that was moved or made again, and a level chosen for a listed one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
#[path = "../../../../crates/galamay-node/tests/common/link.rs"]
mod link;

use std::path::Path;

use common::{Env, fwd};
use galamay_node::Access;

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_is_listed_is_never_changed_by_adding_it_again() {
    let env = Env::new().await;
    let first = env.core.add_folder(&env.dir(), Access::Read).await.unwrap();

    // The same folder, spelled three ways; on Windows its name's case too.
    let mut spellings = vec![
        env.dir(),
        format!("{}/", env.dir()),
        format!("{}/./", env.dir()),
    ];
    if cfg!(windows) {
        spellings.push(env.dir().to_uppercase());
    }
    for path in spellings {
        let again = env.core.add_folder(&path, Access::ReadWrite).await.unwrap();
        assert_eq!(again.access, Access::Read, "{path}");
        assert_eq!(again.path, first.path, "{path}");
    }
    let scopes = env.core.scopes().await.unwrap();
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].access, Access::Read);

    // A folder inside it has no grant of its own, so it gets one.
    let sub = env.path("inside");
    std::fs::create_dir(&sub).unwrap();
    let inner = env
        .core
        .add_folder(&fwd(&sub), Access::ReadWrite)
        .await
        .unwrap();
    assert_eq!(inner.access, Access::ReadWrite);
    assert_eq!(env.core.scopes().await.unwrap().len(), 2);
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn adding_it_again_keeps_the_commands_that_were_chosen() {
    let env = Env::new().await;
    let first = env
        .core
        .add_folder(&env.dir(), Access::ReadWrite)
        .await
        .unwrap();
    for commands in [false, true] {
        env.core.set_commands(&first.path, commands).await.unwrap();
        let again = env.core.add_folder(&env.dir(), Access::Read).await.unwrap();
        assert_eq!(again.access, Access::ReadWrite);
        assert_eq!(again.commands, commands);
        assert_eq!(again.added_at, first.added_at);
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_moved_folder_is_listed_where_it_is_now_and_one_made_again_is_refused() {
    let env = Env::new().await;
    let notes = env.path("Notes");
    std::fs::create_dir(&notes).unwrap();
    let first = env
        .core
        .add_folder(&fwd(&notes), Access::Read)
        .await
        .unwrap();

    // Moved: the same folder under its new path, with what was chosen for it.
    let moved = env.path("Moved");
    std::fs::rename(&notes, &moved).unwrap();
    let again = env
        .core
        .add_folder(&fwd(&moved), Access::ReadWrite)
        .await
        .unwrap();
    assert!(again.path.ends_with("/Moved"), "{}", again.path);
    assert_eq!(again.access, Access::Read);
    let scopes = env.core.scopes().await.unwrap();
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].path, again.path);
    assert!(scopes[0].exists);

    // Made again at the listed path: another folder, which has no grant. It
    // is refused with what to do, not answered as the one that was listed.
    std::fs::remove_dir(&moved).unwrap();
    std::fs::create_dir(&moved).unwrap();
    // Some file systems hand the new folder the old one's identity; then it
    // is the listed folder to Galamay, and there is nothing to refuse.
    match env.core.add_folder(&fwd(&moved), Access::ReadWrite).await {
        Err(e) => assert!(e.to_string().contains("Remove that grant first"), "{e}"),
        Ok(same) => assert_eq!(same.added_at, first.added_at),
    }
    env.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_level_is_set_in_one_step_for_a_folder_that_is_listed_and_there() {
    let env = Env::new().await;
    let first = env.core.add_folder(&env.dir(), Access::Read).await.unwrap();
    for commands in [false, true] {
        let set = env
            .core
            .set_folder_write(&first.path, commands)
            .await
            .unwrap();
        assert_eq!(set.access, Access::ReadWrite);
        assert_eq!(set.commands, commands);
        assert_eq!(env.core.scopes().await.unwrap()[0].commands, commands);
    }

    // A step of the engine that does not come back is said, whichever it is.
    for steps in 0.. {
        let other = std::io::ErrorKind::Other;
        let fails = galamay_node::fault::arm("engine.step", env.data.path(), steps, other);
        let set = env.core.set_folder_write(&first.path, true).await;
        if fails.fired() == 0 {
            assert!(set.unwrap().commands && steps > 0);
            break;
        }
        assert!(set.is_err(), "step {steps}");
    }

    let gone = env.path("Gone");
    std::fs::create_dir(&gone).unwrap();
    let listed = env
        .core
        .add_folder(&fwd(&gone), Access::Read)
        .await
        .unwrap();
    std::fs::remove_dir(&gone).unwrap();
    let missing = env.core.set_folder_write(&listed.path, false).await;
    assert!(missing.unwrap_err().to_string().contains("no longer there"));
    let unlisted = env.core.set_folder_write("C:/nowhere-listed", false).await;
    assert!(
        unlisted
            .unwrap_err()
            .to_string()
            .contains("no longer in the list")
    );

    // Another folder under the listed path has no grant, so none is changed.
    std::fs::create_dir(&gone).unwrap();
    std::fs::rename(&gone, env.path("Aside")).unwrap();
    std::fs::create_dir(&gone).unwrap();
    let other = env.core.set_folder_write(&listed.path, true).await;
    assert!(other.unwrap_err().to_string().contains("no longer there"));

    // Nor is another folder of the list, reached by a link in its place.
    std::fs::remove_dir(&gone).unwrap();
    link::dir_link(&gone, Path::new(&first.path));
    env.core
        .set_folder_access(&first.path, Access::Read)
        .await
        .unwrap();
    for refused in [
        env.core.set_folder_write(&listed.path, true).await,
        env.core
            .set_folder_access(&listed.path, Access::ReadWrite)
            .await,
    ] {
        let why = refused.unwrap_err().to_string();
        assert!(why.contains("no longer there"), "{why}");
    }
    let mut scopes = env.core.scopes().await.unwrap().into_iter();
    let kept = scopes.find(|s| s.path == first.path).unwrap();
    assert_eq!((kept.access, kept.commands), (Access::Read, false));
    env.stop().await;
}

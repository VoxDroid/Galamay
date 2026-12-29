//! Adding a folder that is listed already, however its path is spelled.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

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

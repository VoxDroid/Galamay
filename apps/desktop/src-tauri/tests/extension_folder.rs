//! The extension's folder through the command layer: the packaged one is put
//! into the data folder before the engine listens, the window is told where it
//! is, and `welcome` names its version.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;

use common::Client;
use galamay_desktop::core::{AppCore, CoreOptions};

fn core(data: &Path, source: Option<&Path>) -> Arc<AppCore> {
    AppCore::new(
        data,
        CoreOptions {
            port: Some(0),
            elevated: Some(false),
            extension_source: source.map(Path::to_owned),
            ..CoreOptions::default()
        },
    )
}

fn packaged(dir: &Path, version: &str) {
    fs::write(
        dir.join("manifest.json"),
        format!(r#"{{"version":"{version}"}}"#),
    )
    .unwrap();
}

/// What a browser hears when it connects.
async fn welcome(core: &AppCore) -> serde_json::Value {
    let code = core.start_pairing().await.unwrap().code;
    let port = core.status().await.unwrap().port;
    let mut c = Client::connect(port).await;
    let key = c.pair(port, &code).await;
    let mut c = Client::connect(port).await;
    c.hello(port, &key).await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_packaged_extension_is_there_to_load_and_welcome_names_its_version() {
    let data = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    packaged(source.path(), "7.1.0");
    let core = core(data.path(), Some(source.path()));
    assert!(core.extension_folder().is_err(), "nothing before the start");
    core.start().await.unwrap();

    let folder = core.extension_folder().unwrap();
    assert_eq!(folder, data.path().join("browser-extension"));
    let s = core.snapshot().await;
    assert_eq!(s.extension_folder, Some(folder.display().to_string()));
    assert_eq!(s.extension_problem, None);
    assert_eq!(welcome(&core).await["extension_version"], "7.1.0");

    // Gone since: the window is not sent to a folder that is not there.
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        core.extension_folder().unwrap_err().to_string(),
        "The browser extension's folder is not there."
    );
    core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_build_without_the_extension_offers_no_folder_and_says_no_version() {
    for source in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let core = core(data.path(), source.then(|| empty.path()));
        core.start().await.unwrap();
        let s = core.snapshot().await;
        assert_eq!((s.extension_folder, s.extension_problem), (None, None));
        assert_eq!(welcome(&core).await.get("extension_version"), None);
        core.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_cannot_be_written_is_said_and_the_engine_still_starts() {
    let data = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    fs::write(source.path().join("manifest.json"), "not json").unwrap();
    let core = core(data.path(), Some(source.path()));
    core.start().await.unwrap();
    let s = core.snapshot().await;
    assert_eq!(s.extension_folder, None);
    assert!(
        s.extension_problem
            .is_some_and(|p| p.contains("could not write"))
    );
    core.shutdown().await;
}

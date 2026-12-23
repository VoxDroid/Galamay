//! The tool server when the data folder cannot keep its settings.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::TOOL_SERVER_SETTINGS_FILE;

#[tokio::test]
async fn it_does_not_start_when_its_port_cannot_be_kept() {
    let env = Env::new().await;
    // A folder where the settings file goes: it cannot be written.
    let file = env.data.path().join(TOOL_SERVER_SETTINGS_FILE);
    std::fs::create_dir(&file).unwrap();
    let status = env.engine().set_tool_server(true).await;
    let why = match status {
        Ok(s) => {
            assert_eq!(s.url, None, "{s:?}");
            s.problem.expect("no reason was given")
        }
        Err(e) => e.to_string(),
    };
    assert!(why.contains("could not be saved"), "{why}");
    env.stop().await;
}

//! What a command is started with: none of the variables of Galamay itself.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, ApprovalMode};
use serde_json::json;

const OWN: &str = "GALAMAY_TEST_OWN";
const SHELL: &str = "TAURI_TEST_SHELL";
const WEBVIEW: &str = "WEBVIEW2_TEST_VIEW";
const PLAIN: &str = "PLAIN_TEST_VARIABLE";

/// The other half of the test below, run as a program with those variables
/// set: an engine that runs one command which prints its environment.
#[tokio::test]
async fn an_engine_with_variables_of_its_own() {
    if std::env::var(PLAIN).is_err() {
        return;
    }
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.engine().set_commands(&env.dir(), true).await.unwrap();
    env.engine().set_mode(ApprovalMode::Bypass).await.unwrap();
    let mut c = env.ready(1).await;
    let (program, args) = if cfg!(windows) {
        (
            "cmd",
            [
                "/c",
                "set GALAMAY_& set TAURI_& set WEBVIEW2_& set PLAIN_& exit 0",
            ],
        )
    } else {
        (
            "sh",
            [
                "-c",
                "env | grep -E '^(GALAMAY_|TAURI_|WEBVIEW2_|PLAIN_)'; exit 0",
            ],
        )
    };
    let call = json!({"id": "r", "tool": "proc.run",
        "args": {"program": program, "args": args, "cwd": env.dir(), "wait_secs": 60}});
    let st = c.step(1, 1, json!([call])).await;
    println!(
        "command-said {}",
        st["text"].as_str().unwrap().replace('\n', " | ")
    );
    env.stop().await;
}

#[test]
fn a_command_gets_none_of_galamays_own_variables() {
    let mut helper = std::process::Command::new(std::env::current_exe().unwrap());
    helper.args([
        "an_engine_with_variables_of_its_own",
        "--exact",
        "--nocapture",
    ]);
    for name in [OWN, SHELL, WEBVIEW, PLAIN] {
        helper.env(name, "set-by-the-test");
    }
    let out = helper.output().unwrap();
    let printed = String::from_utf8_lossy(&out.stdout);
    let said = printed
        .lines()
        .find(|l| l.contains("command-said "))
        .unwrap_or_else(|| panic!("{printed}\n{}", String::from_utf8_lossy(&out.stderr)));
    assert!(
        said.contains("PLAIN_TEST_VARIABLE=set-by-the-test"),
        "{said}"
    );
    for name in [OWN, SHELL, WEBVIEW] {
        assert!(!said.contains(&format!("{name}=")), "{name}: {said}");
    }
}

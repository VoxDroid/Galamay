//! What the node does for connected servers besides asking about their calls:
//! a server that could not be reached says so, and the `PATH` a server is
//! started with holds no folder the AI may write to.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::Verdict;
use serde_json::json;

#[test]
fn a_call_of_a_server_that_is_not_connected_says_so_and_runs_nothing() {
    let e = Env::new();
    e.node.set_failed_servers(vec!["blender".into()]).unwrap();
    let p = e
        .plan("t", &[req("c", "mcp.blender.get_scene", json!({}))])
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(
        p.reason
            .contains("blender is added but not connected now. Galamay tries to connect it again"),
        "{}",
        p.reason
    );
    // Once it is reached again, the call is judged as any other.
    e.node.set_failed_servers(Vec::new()).unwrap();
    let p = e
        .plan("t", &[req("c", "mcp.blender.get_scene", json!({}))])
        .remove(0);
    assert!(!p.reason.contains("not connected now"), "{}", p.reason);
}

#[test]
fn a_server_is_started_with_no_folder_the_ai_may_write_to_on_its_path() {
    let e = Env::new();
    let kept: Vec<_> = std::env::split_paths(&e.node.server_path().unwrap()).collect();
    // Galamay's own folders are there, each of them a full path.
    assert!(!kept.is_empty());
    assert!(kept.iter().all(|p| p.is_absolute()));
    let all: Vec<_> = std::env::split_paths(&galamay_node::childenv::search_path()).collect();
    assert!(kept.iter().all(|p| all.contains(p)));
}

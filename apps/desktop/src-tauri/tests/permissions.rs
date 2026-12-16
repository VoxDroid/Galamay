//! Every command the window can call is declared in `build.rs` and granted in
//! `capabilities/main.json`. A command that is registered in `shell.rs` but
//! missing from either list is refused by the webview at run time, so the
//! screen that calls it shows an error (the Pairing screen's "End the lock
//! now" did). The unit tests do not go through the webview, so this test reads
//! the three files.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::Path;

fn read(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(name)).unwrap()
}

/// The last path segment of every entry of the handler list in `shell.rs`.
fn registered() -> BTreeSet<String> {
    let shell = read("src/shell.rs");
    let start =
        shell.find("tauri::generate_handler![").unwrap() + "tauri::generate_handler![".len();
    let end = start + shell[start..].find(']').unwrap();
    shell[start..end]
        .split(',')
        .map(|p| p.trim().rsplit("::").next().unwrap().to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The command names `build.rs` declares.
fn declared() -> BTreeSet<String> {
    let build = read("build.rs");
    let start = build.find(".commands(&[").unwrap() + ".commands(&[".len();
    let end = start + build[start..].find(']').unwrap();
    build[start..end]
        .split(',')
        .map(|p| p.trim().trim_matches('"').to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

/// The commands `capabilities/main.json` allows (`allow-some-name`).
fn granted() -> BTreeSet<String> {
    let caps: serde_json::Value = serde_json::from_str(&read("capabilities/main.json")).unwrap();
    caps["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_owned())
        .filter_map(|p| p.strip_prefix("allow-").map(|n| n.replace('-', "_")))
        .collect()
}

#[test]
fn every_registered_command_is_declared_and_granted() {
    let registered = registered();
    assert!(registered.len() > 50, "the handler list was not read");
    let declared = declared();
    let granted = granted();
    let missing_declared: Vec<_> = registered.difference(&declared).collect();
    let missing_granted: Vec<_> = registered.difference(&granted).collect();
    assert!(
        missing_declared.is_empty(),
        "registered in shell.rs but not declared in build.rs: {missing_declared:?}"
    );
    assert!(
        missing_granted.is_empty(),
        "registered in shell.rs but not granted in capabilities/main.json: {missing_granted:?}"
    );
}

#[test]
fn nothing_is_declared_or_granted_that_is_not_registered() {
    let registered = registered();
    let stale_declared: Vec<_> = declared().difference(&registered).cloned().collect();
    let stale_granted: Vec<_> = granted().difference(&registered).cloned().collect();
    assert!(
        stale_declared.is_empty(),
        "declared in build.rs, not registered: {stale_declared:?}"
    );
    assert!(
        stale_granted.is_empty(),
        "granted in capabilities, not registered: {stale_granted:?}"
    );
}

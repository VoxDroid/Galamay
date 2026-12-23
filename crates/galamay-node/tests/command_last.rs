//! Entries of PATH that cannot be used when a program is looked for by its
//! bare name (section 7 item 15). The programs are only looked for, never
//! started. Each case runs in a process of its own with its own PATH.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(windows)]

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::process::Command;

use common::*;
use galamay_node::{Access, Verdict};
use serde_json::json;

const CHILD: &str = "GALAMAY_TEST_ODD_PATH";

#[test]
fn an_entry_of_path_that_cannot_be_used_is_passed_over() {
    const NAME: &str = "an_entry_of_path_that_cannot_be_used_is_passed_over";
    if let Some(found_in) = std::env::var_os(CHILD) {
        let found_in = PathBuf::from(found_in);
        let e = Env::new();
        // A folder Galamay may only read can hold the program: the AI cannot
        // put one there.
        e.node
            .add_scope(&found_in.to_string_lossy(), Access::Read)
            .unwrap();
        let found = e.node.find_program("tool").unwrap().unwrap();
        assert!(found.ends_with("read/tool.exe"), "{found}");
        // A program kept in a stream of another file is not one to run.
        e.node.set_commands(&e.p(""), true).unwrap();
        e.node.set_elevated(false).unwrap();
        let run = req(
            "r",
            "proc.run",
            json!({"program": "host:hidden.exe", "args": [], "cwd": e.p("")}),
        );
        let p = e.plan("t", &[run]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].summary);
        return;
    }
    let tmp = tempfile::Builder::new()
        .prefix("galamay-test-")
        .tempdir()
        .unwrap();
    let read = tmp.path().join("read");
    fs::create_dir(&read).unwrap();
    fs::write(read.join("tool.exe"), "never started").unwrap();
    fs::write(read.join("host"), "x").unwrap();
    fs::write(read.join("host:hidden.exe"), "never started").unwrap();
    // A folder whose name is no text, and a link that leads nowhere.
    let odd = tmp
        .path()
        .join(OsString::from_wide(&[u16::from(b'n'), 0xd800]));
    fs::create_dir(&odd).unwrap();
    let gone = tmp.path().join("gone");
    fs::create_dir(&gone).unwrap();
    let nowhere = tmp.path().join("nowhere");
    dir_link(&nowhere, &gone);
    fs::remove_dir(&gone).unwrap();

    let path = std::env::join_paths([odd, nowhere, read.clone()]).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact", "--nocapture"])
        .env(CHILD, &read)
        .env("PATH", path)
        .env_remove("PATHEXT")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}{said}");
    assert!(text.contains("1 passed"), "{text}");
}

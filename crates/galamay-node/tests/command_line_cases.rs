//! The line the approval shows for a batch file, held against the line
//! cmd.exe really gets. The batch file only prints that line.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::process::Command;

use common::*;
use galamay_node::Verdict;
use serde_json::json;

#[test]
fn the_line_shown_for_a_batch_file_is_the_line_cmd_gets() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let bat = e.sp("show.cmd");
    fs::write(&bat, "@echo off\r\nchcp 65001>nul\r\necho %CMDCMDLINE%\r\n").unwrap();
    let after_the_name = |line: &str| line.rsplit("show.cmd\"").next().unwrap().to_owned();
    // Every kind of argument a batch file is allowed to get.
    let mut differs = Vec::new();
    for arg in [
        "plain-1.2:3/4",
        "two words",
        "a,b",
        "x=y",
        "@x",
        "a+b",
        "a~1",
        "#1",
        "",
        "C:\\dir\\",
        "caf\u{e9}",
        " x",
        "a\\b",
        "-_.",
        "/c",
        "a=",
        ",",
    ] {
        let call = req(
            "c",
            "proc.run",
            json!({"program": e.p("show.cmd"), "args": [arg], "cwd": e.p("")}),
        );
        let p = e.plan("t", &[call]).remove(0);
        assert_ne!(p.verdict, Verdict::Blocked, "{arg}: {}", p.reason);
        let shown = p.command.unwrap().line;
        let out = Command::new(&bat).arg(arg).output().unwrap();
        let got = String::from_utf8_lossy(&out.stdout).trim_end().to_owned();
        if after_the_name(&shown) != after_the_name(&got) {
            differs.push((arg, after_the_name(&shown), after_the_name(&got)));
        }
    }
    assert!(
        differs.is_empty(),
        "(argument, shown, passed): {differs:#?}"
    );
}

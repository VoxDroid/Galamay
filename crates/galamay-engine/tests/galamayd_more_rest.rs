//! galamayd with options that lack their value, a read grant and lines that
//! arrive in pieces.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

#[test]
fn an_option_without_its_value_is_said() {
    for option in ["--data", "--port"] {
        let out = Command::new(env!("CARGO_BIN_EXE_galamayd"))
            .arg(option)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{option}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains(option), "{err}");
    }
}

#[test]
fn a_folder_can_be_granted_for_reading_by_a_line_sent_in_pieces() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_galamayd"))
        .arg("--data")
        .arg(data.path())
        .args(["--port", "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let line = json!({"cmd": "add_scope", "path": folder.path(), "access": "read"}).to_string();
    let (a, b) = line.split_at(line.len() / 2);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    stdin.write_all(a.as_bytes()).unwrap();
    stdin.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    writeln!(stdin, "{b}").unwrap();
    let reply = loop {
        let v: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
        if v["cmd"] == "add_scope" {
            break v;
        }
    };
    assert_eq!(reply["ok"], true, "{reply}");
    drop(stdin);
    // Read to the end so the daemon is never held up writing.
    for _ in lines {}
    assert_eq!(child.wait().unwrap().code(), Some(0));
}

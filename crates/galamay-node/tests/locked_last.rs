//! Files of which another program holds some bytes locked: they are opened
//! but not read. Nothing is replaced, and no copy is left behind.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use common::*;
use galamay_node::{ExtraTools, Status};
use galamay_protocol::wire::ChatLabel;
use serde_json::json;

/// Another program that holds a lock on some bytes of a file until it is
/// dropped.
struct Holder(Child);

impl Holder {
    fn lock(path: &Path, from: u64, bytes: u64) -> Holder {
        let script = format!(
            "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock({from}, {bytes}); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
            path.to_string_lossy().replace('\'', "''")
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line.trim(), "held");
        Holder(child)
    }
}

impl Drop for Holder {
    fn drop(&mut self) {
        // Its input ends, so it ends by itself.
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

#[test]
fn a_database_with_bytes_locked_is_said_and_no_copy_stays() {
    let e = Env::new();
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: false,
            sqlite: true,
            clipboard: false,
            screen: false,
        })
        .unwrap();
    let p = e.sp("t.db");
    let c = rusqlite::Connection::open(&p).unwrap();
    c.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE t(a); INSERT INTO t VALUES (7)")
        .unwrap();
    drop(c);
    let query = || {
        e.run1(
            "t",
            "sqlite.query",
            json!({"path": e.p("t.db"), "sql": "SELECT a FROM t"}),
        )
    };
    for (from, words) in [
        // The start of the file cannot even be read.
        (0, "Could not read "),
        // The header can, the rest cannot be copied.
        (512, "Could not copy "),
    ] {
        let held = Holder::lock(&p, from, 100);
        let o = query();
        drop(held);
        assert_eq!(o.status, Status::Error, "{}", o.body);
        assert!(o.body.starts_with(words), "{}", o.body);
        let left = fs::read_dir(e.data.join("sqlite-snapshots")).map_or(0, |d| d.count());
        assert_eq!(left, 0);
    }
    let o = query();
    assert!(o.body.contains("1| 7"), "{}", o.body);
}

#[test]
fn a_locked_picture_is_said_to_be_unreadable() {
    let e = Env::new();
    fs::write(e.sp("a.png"), b"\x89PNG\r\n\x1a\n and the rest of it").unwrap();
    let held = Holder::lock(&e.sp("a.png"), 0, 8);
    let o = e.run1("t", "fs.read", json!({"path": e.p("a.png")}));
    drop(held);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("a.png"), "{}", o.body);
}

#[test]
fn a_locked_file_is_not_replaced_also_after_the_chat_has_read_it() {
    let e = Env::new();
    e.node
        .set_task_chat(
            "t",
            ChatLabel {
                chat: "chat-a".to_owned(),
                ..ChatLabel::default()
            },
        )
        .unwrap();
    fs::write(e.sp("a.txt"), "the old words").unwrap();
    e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
    let held = Holder::lock(&e.sp("a.txt"), 0, 4);
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "new", "overwrite": true}),
    );
    drop(held);
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "the old words");
    assert_no_temps(&e.scope);
}

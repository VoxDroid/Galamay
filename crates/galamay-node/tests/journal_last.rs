//! What happens when the journal cannot be written: nothing is made, and no
//! content that was read is handed out.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::Write;

use common::*;
use galamay_node::{ExtraTools, Node, Status};
use serde_json::{Value, json};

/// A node whose journal refuses what `trigger` says.
fn env_with(trigger: &str) -> Env {
    let e = Env::new();
    let Env {
        node, data, opts, ..
    } = e;
    // The journal is opened only while the node is closed.
    drop(node);
    let c = rusqlite::Connection::open(data.join("journal.db")).unwrap();
    c.execute_batch(&format!(
        "CREATE TRIGGER refuse {trigger} BEGIN SELECT RAISE(ABORT, 'refused'); END"
    ))
    .unwrap();
    drop(c);
    let (node, _) = Node::open_with(&data, opts.clone()).unwrap();
    Env {
        node,
        data,
        opts,
        ..e
    }
}

fn refused(e: &Env, tool: &str, args: Value, words: &str) -> String {
    let o = e.run1("t", tool, args);
    assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
    assert!(o.body.contains(words), "{tool}: {}", o.body);
    o.body
}

#[test]
fn an_archive_is_not_made_when_it_cannot_be_recorded() {
    let e = env_with("BEFORE UPDATE ON journal");
    fs::write(e.sp("a.txt"), "1").unwrap();
    refused(
        &e,
        "fs.zip",
        json!({"paths": [e.p("a.txt")], "to": e.p("out.zip")}),
        "could not record the archive",
    );
    assert!(!e.sp("out.zip").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn an_archive_is_not_extracted_when_it_cannot_be_recorded() {
    let e = env_with("BEFORE UPDATE ON journal");
    let mut z = zip::ZipWriter::new(fs::File::create(e.sp("a.zip")).unwrap());
    z.start_file("a.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    z.write_all(b"1").unwrap();
    z.finish().unwrap();
    refused(
        &e,
        "fs.unzip",
        json!({"path": e.p("a.zip"), "to": e.p("out")}),
        "could not record the extraction",
    );
    assert!(!e.sp("out").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn what_was_read_is_not_handed_out_when_the_task_cannot_be_marked() {
    let e = env_with("BEFORE UPDATE OF tainted ON tasks");
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: false,
            sqlite: true,
            clipboard: false,
            screen: false,
        })
        .unwrap();
    fs::write(
        e.sp("a.ipynb"),
        r#"{"cells": [{"cell_type": "raw", "metadata": {}, "source": "quiet words"}], "metadata": {}, "nbformat": 4, "nbformat_minor": 4}"#,
    )
    .unwrap();
    let c = rusqlite::Connection::open(e.sp("t.db")).unwrap();
    c.execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES ('quiet words')")
        .unwrap();
    drop(c);
    for (tool, args) in [
        ("notebook.read", json!({"path": e.p("a.ipynb")})),
        (
            "sqlite.query",
            json!({"path": e.p("t.db"), "sql": "SELECT a FROM t"}),
        ),
    ] {
        let body = refused(&e, tool, args, "");
        assert!(!body.contains("quiet words"), "{tool}: {body}");
    }
}

#[test]
fn the_clipboard_is_not_read_when_no_step_can_be_written() {
    let e = env_with("BEFORE INSERT ON journal");
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: false,
            sqlite: false,
            clipboard: true,
            screen: false,
        })
        .unwrap();
    let r = req("c", "clipboard.read", json!({}));
    e.plan("t", std::slice::from_ref(&r));
    let (o, start) = e
        .node
        .execute_extra("t", &r, &[galamay_node::Approval::allow_once("c")])
        .unwrap();
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(start.is_none());
}

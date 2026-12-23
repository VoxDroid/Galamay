//! What a chat knows of its files after its own calls: a file it removed, a
//! folder it moved, and calls that show and change no file.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Outcome, Status};
use galamay_protocol::wire::ChatLabel;
use serde_json::{Value, json};

fn chat(e: &Env) {
    e.node
        .set_task_chat(
            "t",
            ChatLabel {
                chat: "chat-a".to_owned(),
                ..ChatLabel::default()
            },
        )
        .unwrap();
}

fn call(e: &Env, tool: &str, args: Value) -> Outcome {
    e.ok1("t", tool, args)
}

#[test]
fn a_file_the_chat_removed_by_a_patch_is_forgotten() {
    let e = Env::new();
    chat(&e);
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    call(&e, "fs.read", json!({"path": e.p("a.txt")}));
    call(
        &e,
        "fs.patch",
        json!({"root": e.p(""), "patch": "--- a/a.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-one\n"}),
    );
    assert!(!e.sp("a.txt").exists());
    // The user makes a new file of the same name; the chat never saw it, so
    // nothing holds its change back.
    fs::write(e.sp("a.txt"), "new\n").unwrap();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "from the chat\n", "overwrite": true}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn a_moved_folder_and_a_new_folder_leave_what_was_read_elsewhere() {
    let e = Env::new();
    chat(&e);
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    fs::create_dir(e.sp("sub")).unwrap();
    call(&e, "fs.read", json!({"path": e.p("a.txt")}));
    call(&e, "fs.mkdir", json!({"path": e.p("made")}));
    call(
        &e,
        "fs.move",
        json!({"from": e.p("sub"), "to": e.p("made/sub")}),
    );
    fs::write(e.sp("a.txt"), "the user's own\n").unwrap();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "from the chat\n", "overwrite": true}),
    );
    assert_eq!(o.code(), Some("changed_since_read"), "{}", o.body);
}

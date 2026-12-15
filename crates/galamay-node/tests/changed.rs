//! A change to a file that changed since the chat last read it is refused
//! (section 6, "Files that changed since the AI read them"), and text that
//! holds a masked value is never written.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{
    Approval, CHANGED_SINCE_READ, MASK_TEXT, MASKED_TEXT, Node, Outcome, Request, Status, Verdict,
};
use galamay_protocol::wire::ChatLabel;
use serde_json::{Value, json};

const SAID: &str = "This file changed after you last read it. Read it again, then make the change.";

/// A task that belongs to `chat`.
fn task_of(e: &Env, task: &str, chat: &str) {
    e.node
        .set_task_chat(
            task,
            ChatLabel {
                chat: chat.to_owned(),
                ..ChatLabel::default()
            },
        )
        .unwrap();
}

fn call(e: &Env, task: &str, tool: &str, args: Value) -> Outcome {
    e.run(task, &[req("c1", tool, args)]).remove(0)
}

fn edit_a(e: &Env, task: &str, old: &str, new: &str) -> Outcome {
    call(
        e,
        task,
        "fs.edit",
        json!({"path": e.p("a.txt"), "edits": [{"old": old, "new": new}]}),
    )
}

fn content(e: &Env) -> String {
    fs::read_to_string(e.sp("a.txt")).unwrap()
}

fn assert_refused(o: &Outcome) {
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert_eq!(o.body, SAID);
    assert_eq!(o.code(), Some("changed_since_read"));
}

#[test]
fn the_sentence_and_code_are_the_ones_the_design_names() {
    assert_eq!(CHANGED_SINCE_READ, SAID);
    assert_eq!(
        MASKED_TEXT,
        "This text contains a value Galamay masked. Galamay cannot write a masked value into a file. Leave that line out of the change."
    );
    assert_eq!(MASK_TEXT, "[masked by Galamay]");
}

#[test]
fn an_outside_write_between_a_read_and_an_edit_refuses_the_edit() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "alpha\nbeta\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    // The user changes the file with another program.
    fs::write(e.sp("a.txt"), "alpha\nbeta\nthe user's own line\n").unwrap();
    // The preview is already the error, so the user is not asked.
    let p = e
        .plan(
            "t1",
            &[req(
                "c1",
                "fs.edit",
                json!({"path": e.p("a.txt"), "edits": [{"old": "beta", "new": "gamma"}]}),
            )],
        )
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert_eq!(p.reason, SAID);
    let o = edit_a(&e, "t1", "beta", "gamma");
    assert_refused(&o);
    assert_eq!(content(&e), "alpha\nbeta\nthe user's own line\n");
    // Reading it again makes the same edit pass.
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    let o = edit_a(&e, "t1", "beta", "gamma");
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(content(&e), "alpha\ngamma\nthe user's own line\n");
}

#[test]
fn every_way_of_showing_a_file_to_the_chat_counts_as_a_read() {
    let forms = [
        ("lines", "fs.read", json!({"line": 1, "lines": 1})),
        ("tail", "fs.read", json!({"tail": 1})),
        ("hex", "fs.read", json!({"hex": true})),
        ("offset", "fs.read", json!({"offset": 2, "max_bytes": 4})),
        ("hash", "fs.hash", json!({})),
        ("hash512", "fs.hash", json!({"algorithm": "sha512"})),
    ];
    for (name, tool, extra) in forms {
        let e = Env::new();
        task_of(&e, "t1", "chat-a");
        fs::write(e.sp("a.txt"), "one\ntwo\n").unwrap();
        let mut args = extra.clone();
        args["path"] = json!(e.p("a.txt"));
        e.ok1("t1", tool, args);
        fs::write(e.sp("a.txt"), "one\nTWO\n").unwrap();
        let o = edit_a(&e, "t1", "one", "uno");
        assert_eq!(o.body, SAID, "{name}");
        assert_eq!(content(&e), "one\nTWO\n", "{name}");
    }
}

#[test]
fn reading_several_files_and_diffing_count_as_reads() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    fs::write(e.sp("b.txt"), "two\n").unwrap();
    fs::write(e.sp("c.txt"), "three\n").unwrap();
    e.ok1(
        "t1",
        "fs.read",
        json!({"paths": [e.p("a.txt"), e.p("b.txt")]}),
    );
    fs::write(e.sp("b.txt"), "TWO\n").unwrap();
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("b.txt"), "edits": [{"old": "TWO", "new": "2"}]}),
    );
    assert_refused(&o);
    // `a.txt` is unchanged, so its edit passes.
    assert_eq!(edit_a(&e, "t1", "one", "1").status, Status::Ok);
    // fs.diff shows both files.
    e.ok1(
        "t1",
        "fs.diff",
        json!({"path": e.p("c.txt"), "other": e.p("b.txt")}),
    );
    fs::write(e.sp("c.txt"), "3\n").unwrap();
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("c.txt"), "edits": [{"old": "3", "new": "III"}]}),
    );
    assert_refused(&o);
    fs::write(e.sp("b.txt"), "second\n").unwrap();
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("b.txt"), "edits": [{"old": "second", "new": "2"}]}),
    );
    assert_refused(&o);
}

#[test]
fn a_chat_that_wrote_a_file_knows_it_and_can_edit_it_again() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "start\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    // Its own writes in turn: overwrite, edit, append, replace.
    e.ok1(
        "t1",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "one\n", "overwrite": true}),
    );
    assert_eq!(edit_a(&e, "t1", "one", "two").status, Status::Ok);
    e.ok1(
        "t1",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "three\n", "append": true}),
    );
    e.ok1(
        "t1",
        "fs.replace",
        json!({"path": e.p("a.txt"), "old": "three", "new": "3"}),
    );
    assert_eq!(edit_a(&e, "t1", "two", "2").status, Status::Ok);
    assert_eq!(content(&e), "2\n3\n");
    // A file the chat created is known too.
    e.ok1(
        "t1",
        "fs.write",
        json!({"path": e.p("n.txt"), "content": "new\n"}),
    );
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("n.txt"), "edits": [{"old": "new", "new": "newer"}]}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    // And so is a file it restored.
    e.ok1("t1", "fs.restore", json!({"path": e.p("a.txt")}));
    assert_eq!(content(&e), "start\n");
    assert_eq!(edit_a(&e, "t1", "start", "again").status, Status::Ok);
}

#[test]
fn a_file_never_read_is_not_checked() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "x = 1\n").unwrap();
    // Nothing read: the exact-match rule of fs.edit alone applies.
    assert_eq!(edit_a(&e, "t1", "x = 1", "x = 2").status, Status::Ok);
    // A task with no chat is never checked either.
    fs::write(e.sp("b.txt"), "b\n").unwrap();
    e.ok1("loose", "fs.read", json!({"path": e.p("b.txt")}));
    fs::write(e.sp("b.txt"), "B\n").unwrap();
    let o = call(
        &e,
        "loose",
        "fs.edit",
        json!({"path": e.p("b.txt"), "edits": [{"old": "B", "new": "b2"}]}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn another_chat_writing_the_file_makes_this_chats_edit_refuse() {
    let e = Env::new();
    task_of(&e, "ta", "chat-a");
    task_of(&e, "tb", "chat-b");
    fs::write(e.sp("a.txt"), "shared\nline\n").unwrap();
    e.ok1("ta", "fs.read", json!({"path": e.p("a.txt")}));
    e.ok1("tb", "fs.read", json!({"path": e.p("a.txt")}));
    // Chat B changes it first.
    assert_eq!(edit_a(&e, "tb", "line", "from chat b").status, Status::Ok);
    // Chat A is refused, and nothing of its edit is written.
    let o = edit_a(&e, "ta", "shared", "from chat a");
    assert_refused(&o);
    assert_eq!(content(&e), "shared\nfrom chat b\n");
    // Chat B is not refused by its own change.
    assert_eq!(edit_a(&e, "tb", "shared", "B").status, Status::Ok);
    // Chat A reads again and goes on.
    e.ok1("ta", "fs.read", json!({"path": e.p("a.txt")}));
    assert_eq!(edit_a(&e, "ta", "B", "A").status, Status::Ok);
    assert_eq!(content(&e), "A\nfrom chat b\n");
}

#[test]
fn the_record_belongs_to_the_chat_not_to_the_task() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    task_of(&e, "t2", "chat-a");
    fs::write(e.sp("a.txt"), "x\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    fs::write(e.sp("a.txt"), "y\n").unwrap();
    // A later task of the same chat is held to what the chat saw.
    assert_refused(&edit_a(&e, "t2", "y", "z"));
    // Dropping the chat's state forgets it.
    e.node.forget_chat("chat-a");
    assert_eq!(edit_a(&e, "t2", "y", "z").status, Status::Ok);
}

#[test]
fn a_change_between_the_approval_shown_and_given_is_refused_at_run_time() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "keep\nme\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    let r = req(
        "c1",
        "fs.edit",
        json!({"path": e.p("a.txt"), "edits": [{"old": "me", "new": "you"}]}),
    );
    // The preview is fine: the file is as it was read.
    let plans = e.plan("t1", std::slice::from_ref(&r));
    assert_eq!(
        plans[0].verdict,
        Verdict::NeedsApproval,
        "{}",
        plans[0].reason
    );
    // While the approval waits, the file changes.
    fs::write(e.sp("a.txt"), "keep\nme\nand more\n").unwrap();
    let o = e
        .node
        .execute("t1", &[r], &[Approval::allow_once("c1")])
        .unwrap()
        .remove(0);
    assert_refused(&o);
    assert_eq!(content(&e), "keep\nme\nand more\n");
}

#[test]
fn a_several_file_change_fails_whole_when_one_file_changed() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "a1\n").unwrap();
    fs::write(e.sp("b.txt"), "b1\n").unwrap();
    e.ok1(
        "t1",
        "fs.read",
        json!({"paths": [e.p("a.txt"), e.p("b.txt")]}),
    );
    fs::write(e.sp("b.txt"), "b1 outside\n").unwrap();
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"files": [
            {"path": e.p("a.txt"), "edits": [{"old": "a1", "new": "a2"}]},
            {"path": e.p("b.txt"), "edits": [{"old": "b1 outside", "new": "b2"}]}
        ]}),
    );
    assert_refused(&o);
    assert_eq!(content(&e), "a1\n", "nothing is written");
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "b1 outside\n");
    // The same for fs.replace over a folder.
    let o = call(
        &e,
        "t1",
        "fs.replace",
        json!({"path": e.p(""), "old": "1", "new": "9", "pattern": "*.txt"}),
    );
    assert_refused(&o);
    assert_eq!(content(&e), "a1\n");
}

#[test]
fn append_delete_and_move_are_checked_and_a_move_keeps_what_the_chat_knows() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    for name in ["a.txt", "d.txt", "m.txt"] {
        fs::write(e.sp(name), format!("{name}\n")).unwrap();
        e.ok1("t1", "fs.read", json!({"path": e.p(name)}));
        fs::write(e.sp(name), format!("{name} outside\n")).unwrap();
    }
    let o = call(
        &e,
        "t1",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "more\n", "append": true}),
    );
    assert_refused(&o);
    let o = call(&e, "t1", "fs.delete", json!({"path": e.p("d.txt")}));
    assert_refused(&o);
    assert!(e.sp("d.txt").exists());
    let o = call(
        &e,
        "t1",
        "fs.move",
        json!({"from": e.p("m.txt"), "to": e.p("m2.txt")}),
    );
    assert_refused(&o);
    assert!(e.sp("m.txt").exists() && !e.sp("m2.txt").exists());
    // Read again: the checks pass. A move keeps what the chat knows of the
    // file at its new place, and nothing at the old one.
    e.ok1("t1", "fs.read", json!({"path": e.p("m.txt")}));
    e.ok1(
        "t1",
        "fs.move",
        json!({"from": e.p("m.txt"), "to": e.p("m2.txt")}),
    );
    fs::write(e.sp("m2.txt"), "m moved, then outside\n").unwrap();
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("m2.txt"), "edits": [{"old": "moved", "new": "X"}]}),
    );
    assert_refused(&o);
    e.ok1("t1", "fs.read", json!({"path": e.p("d.txt")}));
    e.ok1("t1", "fs.delete", json!({"path": e.p("d.txt")}));
    assert!(!e.sp("d.txt").exists());
    // A copy is known at its target.
    e.ok1(
        "t1",
        "fs.copy",
        json!({"from": e.p("a.txt"), "to": e.p("a-copy.txt")}),
    );
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("a-copy.txt"), "edits": [{"old": "outside", "new": "copied"}]}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn a_file_that_is_gone_takes_the_ordinary_not_found_path() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "x\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    fs::remove_file(e.sp("a.txt")).unwrap();
    let o = edit_a(&e, "t1", "x", "y");
    assert_ne!(o.body, SAID, "{}", o.body);
    assert_eq!(o.code(), None);
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
}

#[test]
fn a_file_over_the_hashing_limit_is_compared_by_size_and_time() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    // A sparse file one byte over the 64 MiB the node hashes.
    let big = e.sp("big.bin");
    let f = fs::File::create(&big).unwrap();
    f.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(f);
    e.ok1(
        "t1",
        "fs.read",
        json!({"path": e.p("big.bin"), "hex": true, "max_bytes": 16}),
    );
    // Untouched: the preview of a change to it is not an error.
    let r = req(
        "c1",
        "fs.write",
        json!({"path": e.p("big.bin"), "content": "x", "overwrite": true}),
    );
    let p = e.plan("t1", std::slice::from_ref(&r)).remove(0);
    assert_ne!(p.reason, SAID);
    // Its size changes outside.
    let f = fs::OpenOptions::new().write(true).open(&big).unwrap();
    f.set_len(64 * 1024 * 1024 + 2).unwrap();
    drop(f);
    let p = e.plan("t1", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert_eq!(p.reason, SAID);
    let o = call(
        &e,
        "t1",
        "fs.write",
        json!({"path": e.p("big.bin"), "content": "x", "overwrite": true}),
    );
    assert_refused(&o);
    assert_eq!(fs::metadata(&big).unwrap().len(), 64 * 1024 * 1024 + 2);
}

#[test]
fn text_with_a_masked_value_is_never_written() {
    let e = Env::new();
    task_of(&e, "t1", "chat-a");
    fs::write(e.sp("a.txt"), "token=[masked by Galamay]\nother\n").unwrap();
    let cases = [
        (
            "fs.edit",
            json!({"path": e.p("a.txt"), "edits": [{"old": "token=[masked by Galamay]", "new": "token=x"}]}),
        ),
        (
            "fs.edit",
            json!({"path": e.p("a.txt"), "edits": [{"old": "other", "new": "token=[masked by Galamay]"}]}),
        ),
        (
            "fs.edit",
            json!({"files": [{"path": e.p("a.txt"), "edits": [{"old": "other", "new": "a [masked by Galamay] b"}]}]}),
        ),
        (
            "fs.replace",
            json!({"path": e.p("a.txt"), "old": "other", "new": "[masked by Galamay]"}),
        ),
        (
            "fs.replace",
            json!({"path": e.p("a.txt"), "old": "[masked by Galamay]", "new": "gone"}),
        ),
        (
            "fs.write",
            json!({"path": e.p("n.txt"), "content": "key: [masked by Galamay]\n"}),
        ),
        (
            "fs.write",
            json!({"path": e.p("a.txt"), "content": "[masked by Galamay]", "overwrite": true}),
        ),
        (
            "fs.write",
            json!({"path": e.p("a.txt"), "content": "[masked by Galamay]", "append": true}),
        ),
    ];
    for (tool, args) in cases {
        let r: Request = req("c1", tool, args.clone());
        let p = e.plan("t1", std::slice::from_ref(&r)).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}");
        assert_eq!(p.reason, MASKED_TEXT, "{tool} {args}");
        let o = e.run("t1", &[r]).remove(0);
        assert_eq!(o.status, Status::Blocked, "{tool} {args}");
        assert_eq!(o.body, MASKED_TEXT);
        assert_eq!(o.code(), Some("masked_text"));
    }
    assert_eq!(content(&e), "token=[masked by Galamay]\nother\n");
    assert!(!e.sp("n.txt").exists());
    // Text that only looks alike is not refused.
    let o = call(
        &e,
        "t1",
        "fs.edit",
        json!({"path": e.p("a.txt"), "edits": [{"old": "other", "new": "[masked by someone]"}]}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn the_node_survives_a_chat_it_was_never_told_about() {
    // `forget_chat` of an unknown chat and a record for a chat with an
    // empty id do nothing.
    let e = Env::new();
    e.node.forget_chat("nobody");
    task_of(&e, "t1", "");
    fs::write(e.sp("a.txt"), "x\n").unwrap();
    e.ok1("t1", "fs.read", json!({"path": e.p("a.txt")}));
    fs::write(e.sp("a.txt"), "y\n").unwrap();
    assert_eq!(edit_a(&e, "t1", "y", "z").status, Status::Ok);
    let _: Option<&Node> = Some(&e.node);
}

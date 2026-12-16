//! fs.tree, fs.search with regex, fs.replace and fs.edit with files
//! (section 6): one approval and one undo for a change to several files.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Approval, Kind, Status, Verdict};
use galamay_protocol::wire::{ContentKind, LineOp};
use serde_json::json;

#[test]
fn a_tree_is_indented_with_folders_marked_and_sizes_shown() {
    let e = Env::new();
    fs::create_dir_all(e.sp("src/inner")).unwrap();
    fs::write(e.sp("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(e.sp("src/inner/deep.txt"), "x").unwrap();
    fs::write(e.sp("README.md"), "hello").unwrap();
    let o = e.ok1("t", "fs.tree", json!({"path": e.p("")}));
    assert!(o.body.contains("\nREADME.md (5 bytes)"), "{}", o.body);
    assert!(o.body.contains("\nsrc/\n"), "{}", o.body);
    assert!(
        o.body.contains("\n  inner/\n    deep.txt (1 byte"),
        "{}",
        o.body
    );
    assert!(o.body.contains("\n  main.rs (13 bytes)"), "{}", o.body);
    let o = e.ok1("t", "fs.tree", json!({"path": e.p(""), "depth": 1}));
    assert!(!o.body.contains("main.rs"), "{}", o.body);
    let o = e.run1("t", "fs.tree", json!({"path": e.p("README.md")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    let p = e.plan(
        "t",
        &[req("c", "fs.tree", json!({"path": e.p(""), "depth": 9}))],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

#[test]
fn search_takes_a_regular_expression_when_asked() {
    let e = Env::new();
    fs::write(
        e.sp("a.rs"),
        "let x = 10;\nlet yy = 7;\r\nconst Z: u8 = 1;\n",
    )
    .unwrap();
    let o = e.ok1(
        "t",
        "fs.search",
        json!({"path": e.p(""), "text": r"^let \w+ = \d+;$", "regex": true}),
    );
    assert!(o.body.contains("a.rs:1| let x = 10;"), "{}", o.body);
    assert!(o.body.contains("a.rs:2| let yy = 7;"), "{}", o.body);
    assert!(!o.body.contains("const"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.search",
        json!({"path": e.p(""), "text": "CONST z", "regex": true, "ignore_case": true}),
    );
    assert!(o.body.contains("a.rs:3|"), "{}", o.body);
    // Without regex the same text is plain.
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": r"\d+"}));
    assert!(o.body.starts_with("No lines"), "{}", o.body);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.search",
            json!({"path": e.p(""), "text": "(", "regex": true}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("not valid"), "{}", p[0].reason);
}

#[test]
fn replace_across_files_is_one_approval_and_one_undo() {
    let e = Env::new();
    fs::create_dir_all(e.sp("d/sub")).unwrap();
    fs::write(e.sp("d/a.txt"), "old one\nkeep\n").unwrap();
    fs::write(e.sp("d/sub/b.txt"), "x old y old\n").unwrap();
    fs::write(e.sp("d/c.md"), "old in markdown\n").unwrap();
    fs::write(e.sp("d/none.txt"), "nothing here\n").unwrap();
    let r = req(
        "c",
        "fs.replace",
        json!({"path": e.p("d"), "old": "old", "new": "new", "pattern": "*.txt"}),
    );
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    assert_eq!(p.effects.len(), 2);
    assert!(p.effects.iter().all(|f| f.op == "overwrite"));
    assert!(
        p.summary.contains("3 replacements in 2 files"),
        "{}",
        p.summary
    );
    let c = p.content.unwrap();
    assert_eq!(c.kind, ContentKind::Diff);
    assert_eq!((c.added, c.removed), (2, 2));
    let heads: Vec<&str> = c
        .lines
        .iter()
        .filter(|l| l.op == LineOp::Gap && l.text.starts_with("File "))
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(heads.len(), 2, "{heads:?}");
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("d/a.txt")).unwrap(),
        "new one\nkeep\n"
    );
    assert_eq!(
        fs::read_to_string(e.sp("d/sub/b.txt")).unwrap(),
        "x new y new\n"
    );
    assert_eq!(
        fs::read_to_string(e.sp("d/c.md")).unwrap(),
        "old in markdown\n"
    );
    let step = o.step.unwrap();
    let u = e.node.undo("t", Some(step)).unwrap();
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!(u.restored, 2);
    assert_eq!(
        fs::read_to_string(e.sp("d/a.txt")).unwrap(),
        "old one\nkeep\n"
    );
    assert_eq!(
        fs::read_to_string(e.sp("d/sub/b.txt")).unwrap(),
        "x old y old\n"
    );
}

#[test]
fn replace_with_a_regular_expression_uses_its_groups() {
    let e = Env::new();
    fs::write(e.sp("v.toml"), "version = \"1.2.3\"\r\nname = \"a\"\r\n").unwrap();
    e.ok1(
        "t",
        "fs.replace",
        json!({"path": e.p("v.toml"), "old": r#"^version = "(\d+)\.(\d+)\.\d+"$"#, "new": "version = \"$1.${2}.9\"", "regex": true}),
    );
    assert_eq!(
        fs::read_to_string(e.sp("v.toml")).unwrap(),
        "version = \"1.2.9\"\r\nname = \"a\"\r\n"
    );
    // Plain text with letter case ignored keeps a dollar as it is.
    e.ok1(
        "t",
        "fs.replace",
        json!({"path": e.p("v.toml"), "old": "NAME", "new": "$1name", "ignore_case": true}),
    );
    assert!(
        fs::read_to_string(e.sp("v.toml"))
            .unwrap()
            .contains("$1name = ")
    );
}

#[test]
fn replace_refuses_too_many_files_and_nothing_to_change() {
    let e = Env::new();
    for i in 0..6 {
        fs::write(e.sp(&format!("f{i}.txt")), "abc\n").unwrap();
    }
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.replace",
            json!({"path": e.p(""), "old": "abc", "new": "x"}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("more than 5 files"), "{}", p[0].reason);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.replace",
            json!({"path": e.p(""), "old": "zzz", "new": "x"}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(p[0].reason.contains("Nothing in"), "{}", p[0].reason);
    let p = e.plan(
        "t",
        &[req(
            "c",
            "fs.replace",
            json!({"path": e.p(""), "old": "", "new": "x"}),
        )],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    assert!(
        snapshot(&e.sp(""))
            .values()
            .all(|v| v.as_deref() == Some(b"abc\n".as_slice()))
    );
}

#[test]
fn edit_with_files_changes_several_files_together() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "alpha\n").unwrap();
    fs::write(e.sp("b.txt"), "beta\n").unwrap();
    let r = req(
        "c",
        "fs.edit",
        json!({"files": [
            {"path": e.p("a.txt"), "edits": [{"old": "alpha", "new": "ALPHA"}]},
            {"path": e.p("b.txt"), "edits": [{"old": "beta", "new": "BETA"}]}
        ]}),
    );
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.effects.len(), 2);
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "BETA\n");
    e.node.undo("t", o.step).unwrap();
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "alpha\n");
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "beta\n");

    // One edit that cannot apply blocks the whole call.
    let bad = req(
        "c",
        "fs.edit",
        json!({"files": [
            {"path": e.p("a.txt"), "edits": [{"old": "alpha", "new": "ALPHA"}]},
            {"path": e.p("b.txt"), "edits": [{"old": "missing", "new": "x"}]}
        ]}),
    );
    let p = e.plan("t", std::slice::from_ref(&bad)).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(p.reason.contains("b.txt"), "{}", p.reason);
    for args in [
        json!({"files": [], }),
        json!({"files": [{"path": e.p("a.txt"), "edits": [{"old": "a", "new": "b"}]}], "path": e.p("a.txt")}),
        json!({"files": [
            {"path": e.p("a.txt"), "edits": [{"old": "a", "new": "b"}]},
            {"path": e.p("a.txt"), "edits": [{"old": "l", "new": "b"}]}
        ]}),
        json!({}),
    ] {
        let p = e.plan("t", &[req("c", "fs.edit", args.clone())]).remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{args}");
    }
}

#[test]
fn a_file_that_fails_puts_back_the_files_changed_before_it() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    fs::write(e.sp("b.txt"), "one\n").unwrap();
    let r = req(
        "c",
        "fs.replace",
        json!({"path": e.p(""), "old": "one", "new": "two"}),
    );
    let plans = e.plan("t", std::slice::from_ref(&r));
    assert_eq!(
        plans[0].verdict,
        Verdict::NeedsApproval,
        "{}",
        plans[0].reason
    );
    let mut perm = fs::metadata(e.sp("b.txt")).unwrap().permissions();
    perm.set_readonly(true);
    fs::set_permissions(e.sp("b.txt"), perm.clone()).unwrap();
    let o = e
        .node
        .execute("t", &[r], &[Approval::allow_once("c".to_string())])
        .unwrap()
        .remove(0);
    #[allow(clippy::permissions_set_readonly_false)]
    perm.set_readonly(false);
    fs::set_permissions(e.sp("b.txt"), perm).unwrap();
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("put back"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "one\n");
    assert_no_temps(&e.sp(""));
}

#[test]
fn an_outline_shows_what_files_define_and_finds_a_name() {
    let e = Env::new();
    fs::create_dir_all(e.sp("src")).unwrap();
    fs::write(
        e.sp("src/a.rs"),
        "use x;\npub fn go() {\n    go();\n}\nstruct Big;\n",
    )
    .unwrap();
    fs::write(e.sp("src/b.py"), "def go():\n    pass\n").unwrap();
    fs::write(e.sp("notes.txt"), "fn go() in a text\n").unwrap();
    let o = e.ok1("t", "fs.outline", json!({"path": e.p("")}));
    for line in [
        "src/a.rs:2| pub fn go() {",
        "src/a.rs:5| struct Big;",
        "src/b.py:1| def go():",
    ] {
        assert!(o.body.contains(line), "{}", o.body);
    }
    assert!(!o.body.contains("notes.txt"), "{}", o.body);
    assert!(
        o.body.contains("3 definitions. Searched 2 files."),
        "{}",
        o.body
    );
    let o = e.ok1(
        "t",
        "fs.outline",
        json!({"path": e.p("src"), "name": "go", "pattern": "*.rs"}),
    );
    assert!(
        o.body.contains("a.rs:2|") && !o.body.contains("b.py:1") && !o.body.contains("Big"),
        "{}",
        o.body
    );
    let o = e.ok1(
        "t",
        "fs.outline",
        json!({"path": e.p("src"), "name": "nothing"}),
    );
    assert!(o.body.starts_with("No lines in"), "{}", o.body);
    let o = e.run1("t", "fs.outline", json!({"path": e.p("notes.txt")}));
    assert!(o.body.contains("does not know the language"), "{}", o.body);
}

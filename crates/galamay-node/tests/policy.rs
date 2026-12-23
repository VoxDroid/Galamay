//! Refusals and previews of the planning step (sections 6 and 7) that the
//! tests of the single tools do not reach: what is blocked before anything
//! is asked, and what the person is told when they are asked.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use galamay_node::{Access, Approval, CallContext, ExternalTool, Kind, Planned, Status, Verdict};
use serde_json::{Value, json};

/// Ten megabytes: the most Galamay writes.
const WRITE_MAX: usize = 10 * 1024 * 1024;

fn plan(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

#[track_caller]
fn refused(p: &Planned, words: &str) {
    assert_eq!(p.verdict, Verdict::Blocked, "{}: {}", p.tool, p.reason);
    assert!(
        p.reason.contains(words),
        "{}: {words}: {}",
        p.tool,
        p.reason
    );
}

fn server_tool(server: &str, tool: &str) -> ExternalTool {
    ExternalTool {
        name: format!("mcp.{server}.{tool}"),
        server: server.into(),
        tool: tool.into(),
        signature: format!("{tool}()"),
        description: "A tool.".into(),
        allow: false,
        server_allow: false,
        read_only: false,
        destructive: false,
    }
}

// ---------------------------------------------------------------------------
// Connected servers

#[test]
fn a_servers_tool_is_asked_about_with_the_arguments_it_would_get() {
    let e = Env::new();
    e.node
        .set_external_tools(vec![server_tool("db", "query")])
        .unwrap();
    let p = plan(&e, "mcp.db.query", Value::Null);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.external.unwrap().arguments, "{}");

    refused(&plan(&e, "mcp.db.query", json!([1])), "must be an object");
    refused(
        &plan(&e, "mcp.db.query", json!({"q": "x".repeat(200_000)})),
        "too large",
    );
    // Too long to show in full: the person is told that it is cut.
    let p = plan(&e, "mcp.db.query", json!({"q": "x".repeat(20_000)}));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let shown = p.external.unwrap().arguments;
    assert!(shown.ends_with("(the rest is not shown)"), "{shown}");
    assert!(shown.chars().count() <= 12_000);

    refused(&plan(&e, "mcp.db.nothing", json!({})), "tools.list");
}

#[test]
fn a_blocked_server_or_one_that_wants_a_sign_in_runs_nothing() {
    let e = Env::new();
    let mut allowed = server_tool("db", "query");
    allowed.allow = true;
    e.node
        .set_external_tools(vec![allowed, server_tool("web", "get")])
        .unwrap();
    e.node.set_blocked_servers(vec!["db".into()]).unwrap();
    e.node.set_signin_servers(vec!["web".into()]).unwrap();
    refused(&plan(&e, "mcp.db.query", json!({})), "blocked the server");
    refused(&plan(&e, "mcp.web.get", json!({})), "sign-in");
}

#[test]
fn listing_the_tools_of_a_server_that_is_not_connected_names_those_that_are() {
    let e = Env::new();
    refused(
        &plan(&e, "tools.list", json!({"server": "db"})),
        "No server is connected now.",
    );
    e.node
        .set_external_tools(vec![
            server_tool("db", "a"),
            server_tool("db", "b"),
            server_tool("web", "get"),
        ])
        .unwrap();
    refused(
        &plan(&e, "tools.list", json!({"server": "mail"})),
        "The connected servers are: db, web.",
    );
    let p = plan(&e, "tools.list", json!({"server": "db"}));
    assert_eq!(p.verdict, Verdict::Allowed, "{}", p.reason);
}

// ---------------------------------------------------------------------------
// Processes and lists

#[test]
fn a_command_needs_a_working_folder_that_is_there() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let p = plan(&e, "proc.run", json!({"program": "x", "cwd": e.p("gone")}));
    refused(&p, "does not exist");
    let p = plan(&e, "proc.run", json!({"program": "x", "cwd": e.o("")}));
    refused(&p, "outside");
}

#[test]
fn typing_into_a_program_says_what_happens_with_the_line() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let typed = |args: Value, pending: &str| {
        let mut r = req("c", "proc.write", args);
        r.context = Some(CallContext::Input {
            instance: 1,
            program: PathBuf::from(e.p("tool.exe")),
            args: Vec::new(),
            cwd: PathBuf::from(e.p("")),
            pending: pending.into(),
        });
        let p = e.plan("t", &[r]).remove(0);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        p.summary
    };
    let s = typed(json!({"id": "p1", "text": "ls", "enter": true}), "");
    assert!(s.starts_with("Type into p1 (tool.exe): ls"), "{s}");
    assert!(!s.contains("without Enter") && !s.contains("close"), "{s}");
    let s = typed(json!({"id": "p1", "text": "ls", "enter": false}), "");
    assert!(s.contains("without Enter"), "{s}");
    let s = typed(
        json!({"id": "p1", "text": "ls", "enter": true, "end": true}),
        "rm ",
    );
    assert!(s.contains("then close its input"), "{s}");
    assert!(s.contains("typed before without Enter"), "{s}");
    let s = typed(json!({"id": "p1", "text": "", "enter": true}), "");
    assert!(s.starts_with("Press Enter in p1"), "{s}");
    let s = typed(
        json!({"id": "p1", "text": "", "enter": true, "end": true}),
        "",
    );
    assert!(s.starts_with("Press Enter in p1"), "{s}");
    assert!(s.contains("then close its input"), "{s}");
    let s = typed(
        json!({"id": "p1", "text": "", "enter": false, "end": true}),
        "",
    );
    assert_eq!(s, "Close the input of p1 (tool.exe)");

    // A process that was not started for typing takes none.
    let p = plan(&e, "proc.write", json!({"id": "p1", "text": "ls"}));
    refused(&p, "takes no input");
}

#[test]
fn the_task_list_is_counted_in_words() {
    let e = Env::new();
    let item = json!({"text": "a", "status": "todo"});
    for (items, want) in [(json!([item]), "1 item"), (json!([item, item]), "2 items")] {
        let p = plan(&e, "todo.write", json!({"items": items}));
        assert_eq!(
            p.summary,
            format!("Update the task list: {want}"),
            "{}",
            p.reason
        );
    }
}

// ---------------------------------------------------------------------------
// Paths every tool checks

#[test]
fn every_file_tool_refuses_a_path_outside_the_grants_or_to_secrets() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    let inside = e.p("a.txt");
    for bad in [e.o("a.txt"), e.p(".ssh/id_rsa")] {
        for (tool, args) in [
            ("fs.list", json!({"path": bad})),
            ("fs.stat", json!({"path": bad})),
            ("fs.read", json!({"path": bad})),
            ("fs.read", json!({"path": bad, "line": 1})),
            ("fs.read", json!({"path": bad, "tail": 1})),
            ("fs.read", json!({"path": bad, "hex": true})),
            ("fs.read", json!({"paths": [inside, bad]})),
            ("fs.find", json!({"path": bad})),
            ("fs.search", json!({"path": bad, "text": "x"})),
            ("fs.outline", json!({"path": bad})),
            ("fs.tree", json!({"path": bad})),
            ("fs.count", json!({"path": bad})),
            ("fs.hash", json!({"path": bad})),
            ("fs.attach", json!({"path": bad})),
            ("fs.mkdir", json!({"path": bad})),
            ("fs.delete", json!({"path": bad})),
            ("fs.write", json!({"path": bad, "content": "x"})),
            (
                "fs.write",
                json!({"path": bad, "content": "x", "append": true}),
            ),
            (
                "fs.edit",
                json!({"path": bad, "edits": [{"old": "x", "new": "y"}]}),
            ),
            (
                "fs.edit",
                json!({"files": [{"path": bad, "edits": [{"old": "x", "new": "y"}]}]}),
            ),
            ("fs.replace", json!({"path": bad, "old": "x", "new": "y"})),
            ("fs.copy", json!({"from": bad, "to": e.p("b")})),
            ("fs.copy", json!({"from": inside, "to": bad})),
            ("fs.move", json!({"from": bad, "to": e.p("b")})),
            ("fs.move", json!({"from": inside, "to": bad})),
            ("fs.diff", json!({"path": bad, "other": inside})),
            ("fs.diff", json!({"path": inside, "other": bad})),
            ("fs.diff", json!({"path": bad, "before": "first"})),
            ("fs.restore", json!({"path": bad})),
            ("fs.zip", json!({"paths": [bad], "to": e.p("z.zip")})),
            ("fs.zip", json!({"paths": [inside], "to": bad})),
            ("fs.unzip", json!({"path": bad, "to": e.p("out")})),
            ("fs.unzip", json!({"path": inside, "to": bad})),
            ("notes.read", json!({"path": bad})),
            ("notes.write", json!({"path": bad, "content": "x"})),
            ("notebook.read", json!({"path": bad})),
            (
                "notebook.edit",
                json!({"path": bad, "edits": [{"op": "delete", "cell": 0}]}),
            ),
            ("fs.watch", json!({"path": bad})),
            ("git.status", json!({"path": bad})),
            // `project.instructions` checks its folder when the engine runs it.
        ] {
            let p = plan(&e, tool, args.clone());
            assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.reason);
        }
    }
}

#[test]
fn a_link_that_leads_to_secrets_is_refused_by_what_it_leads_to() {
    let e = Env::new();
    fs::create_dir(e.sp(".ssh")).unwrap();
    fs::write(e.sp(".ssh/key"), "k").unwrap();
    dir_link(&e.sp("keys"), &e.sp(".ssh"));
    refused(
        &plan(&e, "fs.read", json!({"path": e.p("keys/key")})),
        "is protected",
    );
}

#[test]
fn a_refusal_lists_the_first_ten_grants_and_counts_the_rest() {
    let e = Env::new();
    for i in 0..11 {
        let dir = e.base().join(format!("grant{i}"));
        fs::create_dir(&dir).unwrap();
        e.node.add_scope(&fwd(&dir), Access::Read).unwrap();
    }
    refused(
        &plan(&e, "fs.read", json!({"path": e.o("x")})),
        "and 2 more",
    );
}

#[test]
fn a_folder_is_not_made_together_with_one_above_the_grant() {
    let e = Env::new();
    let top = e.base().join("top");
    let grant = top.join("grant");
    fs::create_dir_all(&grant).unwrap();
    e.node.add_scope(&fwd(&grant), Access::ReadWrite).unwrap();
    fs::remove_dir_all(&top).unwrap();
    let p = plan(&e, "fs.mkdir", json!({"path": fwd(&grant.join("new"))}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    assert!(!top.exists());
}

#[test]
fn moving_a_file_onto_another_name_of_itself_replaces_nothing() {
    let e = Env::new();
    fs::create_dir_all(e.sp("one")).unwrap();
    fs::create_dir_all(e.sp("two")).unwrap();
    fs::write(e.sp("one/a.txt"), "x").unwrap();
    // The same file under another name, in the same folder and elsewhere.
    fs::hard_link(e.sp("one/a.txt"), e.sp("one/b.txt")).unwrap();
    fs::hard_link(e.sp("one/a.txt"), e.sp("two/a.txt")).unwrap();
    for (to, status) in [
        ("one/b.txt", Status::Error),
        ("two/a.txt", Status::Error),
        // Its own place: the user is not even asked.
        ("one/a.txt", Status::Blocked),
    ] {
        let p = plan(
            &e,
            "fs.move",
            json!({"from": e.p("one/a.txt"), "to": e.p(to)}),
        );
        assert_eq!(p.kind, Some(Kind::Write), "{to}: {}", p.reason);
        let o = e.run1(
            "t",
            "fs.move",
            json!({"from": e.p("one/a.txt"), "to": e.p(to)}),
        );
        assert_eq!(o.status, status, "{to}: {}", o.body);
        assert!(o.body.contains("already exists"), "{to}: {}", o.body);
        for name in ["one/a.txt", "one/b.txt", "two/a.txt"] {
            assert_eq!(fs::read_to_string(e.sp(name)).unwrap(), "x", "{to}: {name}");
        }
    }
}

// ---------------------------------------------------------------------------
// Writing

#[test]
fn a_change_that_would_leave_a_file_too_large_to_write_is_refused() {
    let e = Env::new();
    fs::write(e.sp("big.txt"), format!("x\n{}", "a".repeat(WRITE_MAX - 4))).unwrap();
    let path = e.p("big.txt");
    let more = "y".repeat(64);
    let p = plan(
        &e,
        "fs.write",
        json!({"path": path, "content": more, "append": true}),
    );
    refused(&p, "would grow past");
    let edit = json!({"old": "x\n", "new": more});
    let p = plan(&e, "fs.edit", json!({"path": path, "edits": [edit]}));
    refused(&p, "would grow past");
    let p = plan(
        &e,
        "fs.edit",
        json!({"files": [{"path": path, "edits": [edit]}]}),
    );
    refused(&p, "would grow past");
    let p = plan(
        &e,
        "fs.replace",
        json!({"path": path, "old": "x", "new": more}),
    );
    refused(&p, "would grow past");
    let patch = format!("--- a/big.txt\n+++ b/big.txt\n@@ -1 +1 @@\n-x\n+{more}\n");
    let p = plan(&e, "fs.patch", json!({"root": e.p(""), "patch": patch}));
    refused(&p, "would grow past");
}

#[test]
fn several_files_are_edited_only_when_each_is_named_once_and_changes() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    let change = |new: &str| json!({"path": e.p("a.txt"), "edits": [{"old": "x", "new": new}]});
    let p = plan(&e, "fs.edit", json!({"files": [change("y"), change("z")]}));
    refused(&p, "listed twice");
    let p = plan(&e, "fs.edit", json!({"files": [change("x")]}));
    refused(&p, "change nothing");
}

#[test]
fn a_patch_that_changes_nothing_is_refused_and_one_hunk_is_said_as_one() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\n").unwrap();
    let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n one\n-two\n+two\n";
    let p = plan(&e, "fs.patch", json!({"root": e.p(""), "patch": patch}));
    refused(&p, "changes nothing");
    let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-one\n+1\n@@ -2 +2 @@\n-two\n+2\n";
    let o = e.run1("t", "fs.patch", json!({"root": e.p(""), "patch": patch}));
    assert!(o.body.contains("2 hunks applied"), "{}", o.body);
}

#[test]
fn a_patch_asks_every_time_even_when_it_only_creates_files() {
    let e = Env::new();
    let new = |name: &str| {
        let patch = format!("--- /dev/null\n+++ b/{name}\n@@ -0,0 +1 @@\n+x\n");
        req("c", "fs.patch", json!({"root": e.p(""), "patch": patch}))
    };
    let first = new("one.txt");
    let p = e.plan("t", std::slice::from_ref(&first)).remove(0);
    assert_eq!(p.kind, Some(Kind::Overwrite), "{}", p.reason);
    let o = e
        .node
        .execute("t", &[first], &[Approval::allow_for_task("c")])
        .unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    let p = e.plan("t", &[new("two.txt")]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
}

#[test]
fn a_notebook_edit_must_change_the_notebook_and_leave_it_small_enough() {
    let e = Env::new();
    let nb = concat!(
        "{\n \"cells\": [\n  {\n   \"cell_type\": \"markdown\",\n",
        "   \"metadata\": {},\n   \"source\": [\n    \"a\"\n   ]\n  }\n ],\n",
        " \"metadata\": {},\n \"nbformat\": 4,\n \"nbformat_minor\": 4\n}\n"
    );
    fs::write(e.sp("n.ipynb"), nb).unwrap();
    let edit = |source: String| {
        json!({"path": e.p("n.ipynb"), "edits": [
            {"op": "replace", "cell": 0, "source": source}
        ]})
    };
    refused(
        &plan(&e, "notebook.edit", edit("a".into())),
        "change nothing",
    );
    let p = plan(&e, "notebook.edit", edit("b".into()));
    assert!(p.summary.ends_with("1 change"), "{}", p.summary);
    let p = plan(&e, "notebook.edit", edit("b".repeat(WRITE_MAX)));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

#[test]
fn notes_added_start_on_their_own_line_and_stay_small() {
    let e = Env::new();
    let write = |content: &str, append: bool| json!({"path": e.p(""), "content": content, "append": append});
    e.ok1("t", "notes.write", write("one", false));
    e.ok1("t", "notes.write", write("two\n", true));
    e.ok1("t", "notes.write", write("three", true));
    let o = e.ok1("t", "notes.read", json!({"path": e.p("")}));
    assert!(o.body.contains("one\ntwo\nthree"), "{}", o.body);
    let p = plan(&e, "notes.write", write(&"x".repeat(5_999), true));
    refused(&p, "shorter");
}

// ---------------------------------------------------------------------------
// fs.replace

#[test]
fn replace_says_how_many_files_it_could_not_look_at() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    fs::write(e.sp("bin"), b"old\0").unwrap();
    fs::write(e.sp("latin"), b"old\xff").unwrap();
    fs::File::create(e.sp("huge"))
        .unwrap()
        .set_len(WRITE_MAX as u64 + 1)
        .unwrap();
    let args = |old: &str| json!({"path": e.p(""), "old": old, "new": "new"});
    let p = plan(&e, "fs.replace", args("old"));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(
        p.summary.contains("3 files were not looked at"),
        "{}",
        p.summary
    );
    refused(
        &plan(&e, "fs.replace", args("absent")),
        "3 files were not looked at",
    );
}

#[test]
fn replace_with_the_same_text_finds_nothing_to_do() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "word").unwrap();
    let p = plan(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "WORD", "new": "word", "ignore_case": true}),
    );
    refused(&p, "nothing to replace.");
}

#[test]
fn replace_passes_over_a_protected_file() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    fs::write(e.sp("id_rsa"), "old").unwrap();
    let p = plan(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
    );
    assert!(!p.summary.contains("id_rsa"), "{}", p.summary);
    let o = e.run1(
        "t",
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.sp("id_rsa")).unwrap(), "old");
}

/// A name ending in a dot, which only the long form of a path can make.
#[cfg(windows)]
#[test]
fn replace_changes_nothing_when_a_file_cannot_be_checked_by_its_name() {
    let e = Env::new();
    let odd = format!(r"\\?\{}", e.sp("odd.").display()).replace('/', r"\");
    fs::write(&odd, "old").unwrap();
    let p = plan(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
    );
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    fs::remove_file(&odd).unwrap();
}

#[test]
fn replace_stops_rather_than_plan_from_half_of_what_is_there() {
    let e = Env::new();
    for i in 0..20_001 {
        fs::File::create(e.sp(&format!("f{i}"))).unwrap();
    }
    let p = plan(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "a", "new": "b"}),
    );
    refused(&p, "changes nothing");
}

// ---------------------------------------------------------------------------
// fs.restore

#[test]
fn restore_brings_back_only_a_saved_text_that_differs_from_what_is_there() {
    let e = Env::new();
    let path = e.p("a.txt");
    let restore = json!({"path": path});
    let over = |content: &str| json!({"path": path, "content": content, "overwrite": true});

    fs::write(e.sp("a.txt"), "first").unwrap();
    e.ok1("t", "fs.write", over("second"));
    let p = plan(&e, "fs.restore", restore.clone());
    assert_eq!(p.kind, Some(Kind::Overwrite), "{}", p.reason);
    fs::write(e.sp("a.txt"), "first").unwrap();
    refused(
        &plan(&e, "fs.restore", restore.clone()),
        "already as it was",
    );
    fs::write(e.sp("a.txt"), b"\xff").unwrap();
    refused(&plan(&e, "fs.restore", restore.clone()), "not a UTF-8");
    fs::remove_file(e.sp("a.txt")).unwrap();
    let p = plan(&e, "fs.restore", restore.clone());
    assert_eq!(p.kind, Some(Kind::Write), "{}", p.reason);

    // A file that was not text before the change.
    fs::write(e.sp("b.bin"), b"\xff\xfe").unwrap();
    let path = e.p("b.bin");
    e.ok1(
        "t",
        "fs.write",
        json!({"path": path, "content": "x", "overwrite": true}),
    );
    refused(
        &plan(&e, "fs.restore", json!({"path": path})),
        "not UTF-8 text",
    );

    // The store lost what it saved.
    fs::remove_dir_all(e.data.join("blobs")).unwrap();
    refused(&plan(&e, "fs.restore", restore), "no longer in");
}

#[test]
fn a_file_the_task_created_has_no_earlier_version() {
    let e = Env::new();
    let path = e.p("new.txt");
    e.ok1("t", "fs.write", json!({"path": path, "content": "x"}));
    let p = plan(&e, "fs.restore", json!({"path": path}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    let p = plan(&e, "fs.diff", json!({"path": path, "before": "first"}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    let p = plan(&e, "fs.restore", json!({"path": e.p("never.txt")}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

// ---------------------------------------------------------------------------
// What changed between the preview and the run

/// Plans `tool`, lets `change` happen, then runs it as approved and gives
/// the reason it was stopped with.
fn changed_in_between(e: &Env, tool: &str, args: Value, change: impl FnOnce()) -> String {
    let r = req("c", tool, args);
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    change();
    let o = e
        .node
        .execute("t", &[r], &[Approval::allow_once("c")])
        .unwrap()
        .remove(0);
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    o.body
}

#[test]
fn what_is_not_as_the_preview_showed_is_named() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    let body = changed_in_between(&e, "fs.delete", json!({"path": e.p("a.txt")}), || {
        fs::remove_file(e.sp("a.txt")).unwrap();
        fs::create_dir(e.sp("a.txt")).unwrap();
    });
    assert!(body.contains("it was a file"), "{body}");
    assert!(body.contains("a folder"), "{body}");

    fs::create_dir(e.sp("d")).unwrap();
    let body = changed_in_between(&e, "fs.delete", json!({"path": e.p("d")}), || {
        fs::write(e.sp("d/late.txt"), "x").unwrap();
    });
    assert!(body.contains("what is inside the folder changed"), "{body}");

    fs::write(e.sp("b.txt"), "x").unwrap();
    let body = changed_in_between(&e, "fs.delete", json!({"path": e.p("b.txt")}), || {
        fs::remove_file(e.sp("b.txt")).unwrap();
    });
    assert!(!body.is_empty());
}

#[test]
fn a_large_delete_says_what_is_inside() {
    let e = Env::new();
    fs::create_dir_all(e.sp("empty")).unwrap();
    fs::create_dir_all(e.sp("full/sub")).unwrap();
    fs::write(e.sp("full/sub/a"), "12345").unwrap();
    let p = plan(&e, "fs.delete", json!({"path": e.p("empty")}));
    assert!(p.summary.ends_with("It is empty"), "{}", p.summary);
    let p = plan(&e, "fs.delete", json!({"path": e.p("full")}));
    assert!(
        p.summary.contains("Files inside: 1, folders inside: 1"),
        "{}",
        p.summary
    );
}

// ---------------------------------------------------------------------------
// git

#[test]
fn a_commit_is_of_one_repository_that_may_be_written() {
    let e = git_env();
    for repo in ["one", "two"] {
        fs::create_dir(e.sp(repo)).unwrap();
        if !git_in(&e.sp(repo), &["init", "-q"]) {
            skip("git is not installed");
            return;
        }
        fs::write(e.sp(repo).join("a.txt"), "x").unwrap();
    }
    let commit = |paths: Value| json!({"paths": paths, "message": "m"});
    let p = plan(
        &e,
        "git.commit",
        commit(json!([e.p("one/a.txt"), e.p("two/a.txt")])),
    );
    refused(&p, "two repositories");
    let p = plan(
        &e,
        "git.commit",
        commit(json!([e.p("one/a.txt"), e.p("one/a.txt")])),
    );
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.always_asks && !p.reversible);

    // Only a sub folder of the repository is granted for writing.
    let outer = e.base().join("repo");
    let inner = outer.join("sub");
    fs::create_dir_all(&inner).unwrap();
    assert!(git_in(&outer, &["init", "-q"]));
    fs::write(inner.join("a.txt"), "x").unwrap();
    e.node.add_scope(&fwd(&inner), Access::ReadWrite).unwrap();
    let p = plan(&e, "git.commit", commit(json!([fwd(&inner.join("a.txt"))])));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);

    let p = plan(&e, "git.status", json!({"path": e.p("")}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    for (args, want) in [
        (
            json!({"path": e.p("one"), "staged": true}),
            "staged changes",
        ),
        (
            json!({"path": e.p("one"), "commit": "HEAD"}),
            "changes since",
        ),
        (json!({"path": e.p("one/a.txt")}), "changes not staged"),
    ] {
        let p = plan(&e, "git.diff", args);
        assert!(p.summary.contains(want), "{}: {}", p.summary, p.reason);
    }
}

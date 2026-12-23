//! What a plan says: how each call is described to the user, and what is
//! refused before the user is asked (section 7).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use galamay_node::{Access, CallContext, Planned, Request, Verdict};
use serde_json::{Value, json};

fn plan1(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

// ---- links ------------------------------------------------------------------

#[test]
fn no_call_changes_a_link_itself() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    fs::create_dir(e.sp("real")).unwrap();
    fs::write(e.sp("real/f.txt"), "one\n").unwrap();
    fs::write(e.sp("plain.txt"), "p").unwrap();
    dir_link(&e.sp("way"), &e.sp("real"));
    let link = e.p("way");
    let edit = json!([{"old": "one", "new": "x"}]);
    let cases: Vec<(&str, Value)> = vec![
        (
            "fs.write",
            json!({"path": link, "content": "x", "overwrite": true}),
        ),
        (
            "fs.write",
            json!({"path": link, "content": "x", "append": true}),
        ),
        ("fs.mkdir", json!({"path": link})),
        ("fs.edit", json!({"path": link, "edits": edit})),
        ("fs.edit", json!({"files": [{"path": link, "edits": edit}]})),
        (
            "fs.replace",
            json!({"path": link, "old": "one", "new": "x"}),
        ),
        ("fs.restore", json!({"path": link})),
        ("fs.zip", json!({"paths": [e.p("plain.txt")], "to": link})),
        ("fs.unzip", json!({"path": e.p("plain.txt"), "to": link})),
        ("fs.delete", json!({"path": link})),
        ("fs.move", json!({"from": link, "to": e.p("other")})),
        ("fs.move", json!({"from": e.p("plain.txt"), "to": link})),
        ("fs.copy", json!({"from": e.p("plain.txt"), "to": link})),
        (
            "proc.run",
            json!({"program": "cmd", "args": [], "cwd": link}),
        ),
    ];
    let before = snapshot(&e.scope);
    for (tool, args) in cases {
        let p = plan1(&e, tool, args.clone());
        assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
        assert!(p.reason.contains("link"), "{tool} {args}: {}", p.reason);
    }
    let why = e.node.watch_root(&link).unwrap_err();
    assert!(why.contains("is a link"), "{why}");
    assert_eq!(snapshot(&e.scope), before);
    // A path that only passes through the link is shown as where it leads.
    let p = plan1(
        &e,
        "fs.write",
        json!({"path": e.p("way/f.txt"), "content": "x", "overwrite": true}),
    );
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.summary.contains("/real/f.txt"), "{}", p.summary);
    remove_dir_link(&e.sp("way"));
}

#[test]
fn a_watch_needs_something_that_is_there() {
    let e = Env::new();
    let why = e.node.watch_root(&e.p("none")).unwrap_err();
    assert!(why.contains("there is nothing to watch"), "{why}");
    assert!(e.node.watch_root(&e.o("")).is_err());
    let p = plan1(&e, "fs.watch", json!({"path": e.p(""), "recursive": true}));
    assert!(
        p.summary.contains("and everything below it"),
        "{}",
        p.summary
    );
    let p = plan1(&e, "fs.watch", json!({"path": e.p("")}));
    assert!(!p.summary.contains("below"), "{}", p.summary);
    for (tool, words) in [
        ("fs.watch.read", "Read the changes seen by watch w2"),
        ("fs.watch.stop", "Stop watch w2"),
    ] {
        assert_eq!(plan1(&e, tool, json!({"id": "w2"})).summary, words);
    }
}

// ---- the engine's tools -----------------------------------------------------

#[test]
fn each_tool_of_the_engine_is_described_and_needs_no_approval() {
    let e = Env::new();
    let item = json!({"text": "a", "status": "todo"});
    for (tool, args, words) in [
        (
            "proc.read",
            json!({"id": "p1"}),
            "Read the output of process p1",
        ),
        ("proc.stop", json!({"id": "p1"}), "Stop process p1"),
        ("proc.list", json!({}), "List your processes"),
        (
            "proc.ports",
            json!({}),
            "List the TCP ports your processes listen on",
        ),
        (
            "proc.ports",
            json!({"stop": 8080}),
            "listens on TCP port 8080",
        ),
        (
            "todo.write",
            json!({"items": [item]}),
            "Update the task list: 1 item",
        ),
        (
            "todo.write",
            json!({"items": [item, item]}),
            "Update the task list: 2 items",
        ),
        ("todo.read", json!({}), "Read the task list"),
        (
            "project.instructions",
            json!({}),
            "Read the user's instruction files",
        ),
        ("skills.list", json!({}), "List the skills"),
        (
            "skills.read",
            json!({"name": "tidy"}),
            "Read the skill tidy",
        ),
        ("plan.enter", json!({}), "Turn on plan mode"),
        (
            "plan.submit",
            json!({"text": "Step one"}),
            "Send a plan for the user to approve",
        ),
    ] {
        let p = plan1(&e, tool, args);
        assert_eq!(p.verdict, Verdict::Allowed, "{tool}: {}", p.reason);
        assert!(p.summary.contains(words), "{tool}: {}", p.summary);
    }
}

#[test]
fn what_only_the_engine_can_prepare_is_refused_as_it_arrives() {
    let e = Env::new();
    for (tool, args, words) in [
        (
            "proc.restart",
            json!({"id": "p3"}),
            "p3 cannot be restarted",
        ),
        (
            "proc.shell",
            json!({"command": "echo a"}),
            "this terminal cannot take a line now",
        ),
        (
            "proc.write",
            json!({"id": "p3", "text": "y"}),
            "p3 takes no input",
        ),
    ] {
        let p = plan1(&e, tool, args);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.summary);
        assert!(p.reason.contains(words), "{tool}: {}", p.reason);
    }
}

fn typing(e: &Env, args: Value, pending: &str) -> Planned {
    let mut r: Request = req("c", "proc.write", args);
    r.context = Some(CallContext::Input {
        instance: 1,
        program: PathBuf::from(if cfg!(windows) {
            "C:/Windows/System32/cmd.exe"
        } else {
            "/bin/sh"
        }),
        args: Vec::new(),
        cwd: e.scope.clone(),
        pending: pending.to_string(),
    });
    e.plan("t", &[r]).remove(0)
}

#[test]
fn typing_into_a_process_is_shown_as_what_will_happen() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    for (args, pending, starts, ends) in [
        (
            json!({"id": "p1", "end": true}),
            "",
            "Close the input of p1",
            ")",
        ),
        (
            json!({"id": "p1", "text": "", "enter": true}),
            "",
            "Press Enter in p1",
            ")",
        ),
        (
            json!({"id": "p1", "text": "yes"}),
            "",
            "Type into p1",
            ": yes",
        ),
        (
            json!({"id": "p1", "text": "ye", "enter": false, "end": true}),
            "",
            "Type into p1",
            "ye, without Enter, then close its input",
        ),
        (
            json!({"id": "p1", "text": "s", "enter": true}),
            "ye",
            "Type into p1",
            ", after text typed before without Enter",
        ),
    ] {
        let p = typing(&e, args.clone(), pending);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{args}: {}", p.reason);
        assert!(p.summary.starts_with(starts), "{args}: {}", p.summary);
        assert!(p.summary.ends_with(ends), "{args}: {}", p.summary);
    }
}

#[test]
fn a_command_is_summed_up_with_its_arguments_cut_and_how_it_runs() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    let p = plan1(
        &e,
        "proc.run",
        json!({"program": program, "cwd": e.p(""), "background": true}),
    );
    assert!(p.summary.contains("in the background in "), "{}", p.summary);
    let p = plan1(
        &e,
        "proc.run",
        json!({"program": program, "args": ["a".repeat(400)], "cwd": e.p("")}),
    );
    assert!(p.summary.contains('…'), "{}", p.summary);
    assert!(p.summary.chars().count() < 500, "{}", p.summary);
    for (cwd, words) in [(e.p("none"), "does not exist"), (e.o(""), "outside")] {
        let p = plan1(&e, "proc.run", json!({"program": program, "cwd": cwd}));
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
        assert!(p.reason.contains(words), "{}", p.reason);
    }
    let mut line = req(
        "c",
        "proc.run",
        json!({"program": program, "args": ["echo a"], "cwd": e.p("")}),
    );
    line.context = Some(CallContext::Terminal {
        name: "main".into(),
        carried: false,
    });
    let p = e.plan("t", &[line]).remove(0);
    assert!(
        p.summary.starts_with("Run in the terminal main ("),
        "{}: {}",
        p.summary,
        p.reason
    );
    assert!(p.run.is_none(), "no rule covers a line of a terminal");
}

#[test]
fn a_tool_nobody_offers_is_refused_with_the_names_there_are() {
    let e = Env::new();
    let p = plan1(&e, "fs.destroy", json!({}));
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(p.reason.contains("fs.read"), "{}", p.reason);
    let p = e
        .plan("t", &[req("not an id", "fs.stat", json!({}))])
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert!(p.reason.contains("is not valid"), "{}", p.reason);
}

// ---- what is read before a change ------------------------------------------

#[test]
fn an_edit_needs_a_file_of_a_size_galamay_edits() {
    let e = Env::new();
    fs::create_dir(e.sp("dir")).unwrap();
    fs::write(e.sp("big.txt"), vec![b'a'; 11 * 1024 * 1024]).unwrap();
    fs::write(e.sp("bin"), [0xff, 0x00]).unwrap();
    fs::write(e.sp("ok.txt"), "x\n").unwrap();
    let edits = json!([{"old": "x", "new": "y"}]);
    for (rel, words) in [
        ("dir", "is not a file"),
        ("big.txt", "is larger than"),
        ("none.txt", "does not exist"),
        ("bin", "is not a UTF-8 text file"),
    ] {
        let p = plan1(&e, "fs.edit", json!({"path": e.p(rel), "edits": edits}));
        assert_eq!(p.verdict, Verdict::Blocked, "{rel}: {}", p.summary);
        assert!(p.reason.contains(words), "{rel}: {}", p.reason);
    }
    // The same file under two spellings is one file of the call.
    let p = plan1(
        &e,
        "fs.edit",
        json!({"files": [
            {"path": e.p("ok.txt"), "edits": edits},
            {"path": e.p("./ok.txt"), "edits": edits},
        ]}),
    );
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains("listed twice"), "{}", p.reason);
}

#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_read_is_not_edited() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::write(e.sp("held.txt"), "x\n").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(e.sp("held.txt"))
        .unwrap();
    let edits = json!([{"old": "x", "new": "y"}]);
    for (tool, args) in [
        ("fs.edit", json!({"path": e.p("held.txt"), "edits": edits})),
        (
            "fs.write",
            json!({"path": e.p("held.txt"), "content": "y", "append": true}),
        ),
    ] {
        let p = plan1(&e, tool, args);
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.summary);
        assert!(p.reason.contains("Could not read"), "{tool}: {}", p.reason);
    }
    drop(held);
}

#[test]
fn nothing_is_created_outside_the_grant_on_the_way_to_a_new_file() {
    let e = Env::new();
    e.node.remove_scope(&e.p("")).unwrap();
    fs::create_dir_all(e.sp("a/b")).unwrap();
    e.node.add_scope(&e.p("a/b"), Access::ReadWrite).unwrap();
    fs::remove_dir(e.sp("a/b")).unwrap();
    let p = plan1(
        &e,
        "fs.write",
        json!({"path": e.p("a/b/c.txt"), "content": "x"}),
    );
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(!e.sp("a/b").exists());
}

// ---- what is run ------------------------------------------------------------

#[test]
fn a_line_of_a_terminal_that_changed_its_environment_is_never_called_safe() {
    use galamay_protocol::wire::CommandClass;
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    for (carried, class) in [(false, CommandClass::Safe), (true, CommandClass::Caution)] {
        let mut line = req(
            "c",
            "proc.run",
            json!({"program": program, "args": ["/c", "echo a"], "cwd": e.p("")}),
        );
        line.context = Some(CallContext::Terminal {
            name: "main".into(),
            carried,
        });
        let p = e.plan("t", &[line]).remove(0);
        let c = p.command.unwrap();
        if cfg!(windows) {
            assert_eq!(c.class, Some(class), "{:?}", c.class_why);
        }
        assert_eq!(c.terminal.as_deref(), Some("main"));
    }
}

#[test]
fn a_program_in_galamays_own_folder_is_not_run() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = e.data.join(if cfg!(windows) { "x.exe" } else { "x" });
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let p = plan1(
        &e,
        "proc.run",
        json!({"program": fwd(&program), "cwd": e.p("")}),
    );
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains("own data folder"), "{}", p.reason);
    let p = plan1(&e, "proc.run", json!({"program": e.p(""), "cwd": e.p("")}));
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
}

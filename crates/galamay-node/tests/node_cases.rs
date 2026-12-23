//! The node's own calls: opening its data folder, granting and removing
//! folders, the user's hooks, and what the engine reports about commands.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{
    Access, AccessAfter, Approval, BeforeAnswer, CallHooks, CallPlace, Checkpoint, Node, NodeError,
    NodeOptions, RemovalChange, Request, RunEnd, Status, StepStatus,
};
use serde_json::json;

// ---- the data folder --------------------------------------------------------

#[test]
fn a_data_folder_that_cannot_be_used_is_refused_with_its_name() {
    let tmp = tempfile::tempdir().unwrap();
    for made in ["data", "data/blobs", "data/trash"] {
        let base = tmp.path().join(made.replace('/', "-"));
        let target = base.join(made);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, "in the way").unwrap();
        let e = Node::open(base.join("data")).map(|_| ()).unwrap_err();
        assert!(matches!(e, NodeError::DataDir { .. }), "{made}: {e}");
        let shown = e.to_string();
        assert!(
            shown.contains(made.rsplit('/').next().unwrap()),
            "{made}: {shown}"
        );
    }
}

#[test]
fn printing_the_node_and_its_options_shows_no_content_of_the_hooks() {
    let options = NodeOptions {
        checkpoint: Some(Arc::new(|_| {})),
        ..NodeOptions::default()
    };
    let shown = format!("{options:?}");
    assert!(shown.contains("checkpoint: Some(\"set\")"), "{shown}");
    assert!(shown.contains("git: None"), "{shown}");
    let e = Env::new();
    assert_eq!(format!("{:?}", e.node), "Node { .. }");
    assert!(e.node.data_dir().unwrap().ends_with("data"));
}

#[test]
fn after_a_crash_in_the_middle_of_a_change_every_call_says_to_restart() {
    let e = Env::with(NodeOptions {
        checkpoint: Some(Arc::new(|c| {
            assert!(c != Checkpoint::Pending, "stop here, on purpose");
        })),
        ..NodeOptions::default()
    });
    let r = req("c", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    let approvals = [Approval::allow_once("c")];
    e.plan("t", std::slice::from_ref(&r));
    let crashed = catch_unwind(AssertUnwindSafe(|| {
        e.node.execute("t", std::slice::from_ref(&r), &approvals)
    }));
    assert!(crashed.is_err());
    let why = e.node.scopes().unwrap_err().to_string();
    assert!(why.contains("restart Galamay"), "{why}");
    assert_eq!(
        e.node.resolve_folder(&e.p("")).unwrap_err(),
        "Galamay's node stopped unexpectedly."
    );
    assert!(e.node.watch_root(&e.p("")).is_err());
    assert!(e.node.folder_notes().is_empty());
    assert!(e.node.take_files("c").is_empty());
}

// ---- granting and removing --------------------------------------------------

#[test]
fn a_file_cannot_be_granted() {
    let e = Env::new();
    fs::write(e.outside.join("f.txt"), "x").unwrap();
    let why = e
        .node
        .add_scope(&e.o("f.txt"), Access::Read)
        .unwrap_err()
        .to_string();
    assert!(why.contains("is a file, not a folder"), "{why}");
    let why = e
        .node
        .add_scope(&e.o("none"), Access::Read)
        .unwrap_err()
        .to_string();
    assert!(why.contains("does not exist"), "{why}");
}

/// A node with only these grants, each a folder below `outside`.
fn granted(folders: &[(&str, Access)]) -> Env {
    let e = Env::new();
    assert!(e.node.remove_scope(&e.p("")).unwrap());
    for (rel, access) in folders {
        fs::create_dir_all(e.outside.join(rel)).unwrap();
        e.node.add_scope(&e.o(rel), *access).unwrap();
    }
    e
}

#[test]
fn removing_the_only_grant_says_that_nothing_is_left() {
    let e = granted(&[("a", Access::ReadWrite)]);
    assert!(e.node.scope_removal_notice(&e.o("a")).unwrap().is_none());
    let before = e.node.scope_removal(&e.o("a")).unwrap();
    assert!(
        before
            .message
            .contains("will no longer be able to read or change"),
        "{}",
        before.message
    );
    assert_eq!(e.node.scopes().unwrap().len(), 1, "asking changes nothing");
    let after = e.node.remove_scope_report(&e.o("a")).unwrap();
    assert!(
        after.message.contains("can no longer read or change"),
        "{}",
        after.message
    );
    assert!(matches!(
        after.changes.as_slice(),
        [RemovalChange::Removed {
            after: AccessAfter::None,
            ..
        }]
    ));
    assert!(e.node.scopes().unwrap().is_empty());
    // A second removal finds nothing.
    assert!(!e.node.remove_scope(&e.o("a")).unwrap());
    assert!(e.node.scope_removal(&e.o("a")).unwrap().changes.is_empty());
}

#[test]
fn removing_an_inner_grant_says_what_the_outer_one_still_allows() {
    use Access::{Read, ReadWrite};
    for (outer, inner, will, is, notice) in [
        (ReadWrite, Read, "would make", "is now writable", true),
        (
            ReadWrite,
            ReadWrite,
            "will still be able to read and change",
            "can still read and change",
            false,
        ),
        (
            Read,
            ReadWrite,
            "will still be able to read",
            "can still read",
            false,
        ),
    ] {
        let e = granted(&[("a", outer), ("a/in", inner)]);
        let path = e.o("a/in");
        let note = e.node.scope_removal_notice(&path).unwrap();
        assert_eq!(note.is_some(), notice, "{outer:?} {inner:?}: {note:?}");
        let before = e.node.scope_removal(&path).unwrap();
        assert!(before.message.contains(will), "{}", before.message);
        let after = e.node.remove_scope_report(&path).unwrap();
        assert!(after.message.contains(is), "{}", after.message);
        let RemovalChange::Removed { after: left, .. } = &after.changes[0] else {
            panic!("{after:?}");
        };
        match outer {
            Read => assert!(matches!(left, AccessAfter::Read { .. }), "{left:?}"),
            ReadWrite => assert!(matches!(left, AccessAfter::ReadWrite { .. }), "{left:?}"),
        }
    }
}

#[test]
fn a_grant_whose_folder_was_moved_is_listed_again_where_the_folder_is() {
    for access in [Access::Read, Access::ReadWrite] {
        let e = granted(&[("top", Access::ReadWrite), ("kept", access)]);
        fs::rename(e.outside.join("kept"), e.outside.join("top/moved")).unwrap();
        let note = e.node.scope_removal_notice(&e.o("kept")).unwrap().unwrap();
        assert!(note.contains("is out of date"), "{note}");
        assert_eq!(
            note.contains("would make"),
            access == Access::Read,
            "{note}"
        );
        let before = e.node.scope_removal(&e.o("kept")).unwrap();
        assert!(
            before.message.contains("is out of date"),
            "{}",
            before.message
        );
        let after = e.node.remove_scope_report(&e.o("kept")).unwrap();
        assert!(
            after.message.contains("was out of date"),
            "{}",
            after.message
        );
        assert!(matches!(
            after.changes.as_slice(),
            [RemovalChange::Relisted { .. }]
        ));
        let paths: Vec<String> = e
            .node
            .scopes()
            .unwrap()
            .into_iter()
            .map(|s| s.path)
            .collect();
        assert!(paths.iter().any(|p| p.ends_with("/top/moved")), "{paths:?}");
    }
}

#[test]
fn a_grant_whose_folder_is_gone_is_removed_with_what_galamay_cannot_tell() {
    // With another grant the folder might still be inside it.
    let e = granted(&[("top", Access::ReadWrite), ("gone", Access::Read)]);
    fs::remove_dir(e.outside.join("gone")).unwrap();
    let path = e.o("gone");
    let note = e.node.scope_removal_notice(&path).unwrap().unwrap();
    assert!(note.contains("it becomes writable"), "{note}");
    let before = e.node.scope_removal(&path).unwrap();
    assert!(
        before.message.contains("will be removed"),
        "{}",
        before.message
    );
    let after = e.node.remove_scope_report(&path).unwrap();
    assert!(after.message.contains("was removed"), "{}", after.message);
    assert!(matches!(
        after.changes.as_slice(),
        [RemovalChange::Removed {
            after: AccessAfter::Unknown { .. },
            folder: None,
            ..
        }]
    ));

    // With none it cannot.
    let e = granted(&[("gone", Access::Read)]);
    fs::remove_dir(e.outside.join("gone")).unwrap();
    let path = e.o("gone");
    assert!(e.node.scope_removal_notice(&path).unwrap().is_none());
    let before = e.node.scope_removal(&path).unwrap();
    assert!(
        before
            .message
            .contains("so it will no longer be able to use"),
        "{}",
        before.message
    );
    let after = e.node.remove_scope_report(&path).unwrap();
    assert!(
        after.message.contains("so it can no longer use"),
        "{}",
        after.message
    );
}

#[test]
fn a_new_folder_under_the_name_of_a_vanished_read_grant_is_refused_with_a_warning() {
    let e = granted(&[("top", Access::ReadWrite), ("name", Access::Read)]);
    fs::remove_dir(e.outside.join("name")).unwrap();
    fs::create_dir(e.outside.join("name")).unwrap();
    let why = e
        .node
        .add_scope(&e.o("name"), Access::ReadWrite)
        .unwrap_err()
        .to_string();
    assert!(why.contains("could not find it"), "{why}");
    assert!(why.contains("makes it writable"), "{why}");
}

// ---- commands -----------------------------------------------------------

#[test]
fn commands_can_be_switched_on_only_for_a_granted_read_and_write_folder() {
    let e = Env::new();
    let why = e.node.set_commands(&e.o(""), true).unwrap_err().to_string();
    assert!(why.contains("is not a granted folder"), "{why}");
    fs::create_dir(e.outside.join("r")).unwrap();
    e.node.add_scope(&e.o("r"), Access::Read).unwrap();
    let why = e
        .node
        .set_commands(&e.o("r"), true)
        .unwrap_err()
        .to_string();
    assert!(why.contains("granted for reading only"), "{why}");
    assert!(!e.node.commands_on().unwrap());
    assert!(e.node.set_commands(&e.p(""), true).unwrap().commands);
    assert!(e.node.commands_on().unwrap());
    assert!(!e.node.set_commands(&e.p(""), false).unwrap().commands);
    assert!(!e.node.commands_on().unwrap());
}

#[test]
fn a_program_is_looked_up_only_by_a_bare_name() {
    let e = Env::new();
    for name in ["", "  ", "a/b", "a\\b", "C:x", &"a".repeat(256)] {
        assert_eq!(e.node.find_program(name).unwrap(), None, "{name}");
    }
    assert_eq!(
        e.node.find_program("galamay-no-such-program").unwrap(),
        None
    );
    let known = if cfg!(windows) { "cmd" } else { "sh" };
    let found = e.node.find_program(known).unwrap().unwrap();
    assert!(!found.contains("?"), "{found}");
}

fn a_command(e: &Env) -> Request {
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    req(
        "r",
        "proc.run",
        json!({"program": program, "args": [], "cwd": e.p("")}),
    )
}

#[test]
fn each_way_into_the_node_runs_only_its_own_tools() {
    let e = Env::new();
    let r = req("c", "fs.stat", json!({"path": e.p("")}));
    for why in [
        e.node.execute_run("t", &r, &[]).unwrap_err(),
        e.node.execute_run_by_user("t", &r).unwrap_err(),
        e.node.execute_external("t", &r, &[]).unwrap_err(),
        e.node.execute_extra("t", &r, &[]).unwrap_err(),
        e.node.execute_input("t", &r, &[]).unwrap_err(),
    ] {
        assert!(matches!(why, NodeError::Invalid(_)), "{why}");
    }
}

#[test]
fn a_command_the_user_runs_again_is_checked_like_any_other() {
    let e = Env::new();
    let run = a_command(&e);
    // Too long a task id.
    let (o, start) = e.node.execute_run_by_user(&"t".repeat(200), &run).unwrap();
    assert!(start.is_none());
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    // Commands switched off again since.
    e.node.set_commands(&e.p(""), false).unwrap();
    let (o, start) = e.node.execute_run_by_user("t", &run).unwrap();
    assert!(start.is_none());
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(o.body.contains("Commands are off"), "{}", o.body);
}

#[test]
fn what_became_of_a_command_is_written_to_its_journal_step() {
    let e = Env::new();
    let run = a_command(&e);
    let (o, _) = e.node.execute_run_by_user("t", &run).unwrap();
    let step = o.step.unwrap();
    e.node
        .run_not_started("t", step, "no such program")
        .unwrap();
    let j = e.node.journal("t").unwrap();
    assert_eq!(j[0].status, StepStatus::Failed);
    assert_eq!(j[0].note.as_deref(), Some("no such program"));
    for why in [
        e.node.run_started("t", step + 1, 1, None, false),
        e.node.run_not_started("t", step + 1, "x"),
        e.node.run_ended(
            "t",
            step + 1,
            RunEnd {
                state: "x".into(),
                exit_code: None,
                ran_ms: 0,
                stopped_by: None,
                left_running: false,
            },
        ),
        e.node
            .external_ended("t", step, true, "a call that was a command"),
    ] {
        let why = why.unwrap_err().to_string();
        assert!(why.contains("at step"), "{why}");
    }
}

#[test]
fn a_command_left_open_by_an_earlier_run_is_listed_with_what_is_known() {
    let e = Env::new();
    let run = a_command(&e);
    let mut steps = Vec::new();
    for task in ["ended", "lost", "kept"] {
        let (o, _) = e.node.execute_run_by_user(task, &run).unwrap();
        steps.push((task, o.step.unwrap()));
    }
    e.node
        .run_started("lost", steps[1].1, 11, None, false)
        .unwrap();
    e.node
        .run_started("kept", steps[2].1, 12, Some("log".into()), true)
        .unwrap();
    let open = e.node.open_runs(3600).unwrap();
    let of = |task: &str| open.iter().find(|r| r.task == task).unwrap();
    assert_eq!(of("lost").state, "ended when Galamay stopped");
    assert_eq!(of("lost").pid, Some(11));
    assert!(
        of("kept").state.contains("may still be running"),
        "{:?}",
        of("kept")
    );
    assert_eq!(of("kept").log.as_deref(), Some("log"));
}

#[test]
fn a_very_long_note_is_cut_and_shown_in_the_journal() {
    let e = Env::new();
    let step = e
        .node
        .record_note("t", "note", &"word ".repeat(1_000))
        .unwrap();
    let j = e.node.journal("t").unwrap();
    assert_eq!(j[0].step, step);
    assert!(j[0].summary.chars().count() <= 520, "{}", j[0].summary);
    assert_eq!(j[0].status, StepStatus::Done);
}

#[test]
fn a_tool_of_the_engine_is_not_run_by_a_plain_batch() {
    let e = Env::new();
    let calls = [
        req("a", "todo.read", json!({})),
        req("b", "project.instructions", json!({})),
        req("c", "skills.list", json!({})),
        req("d", "plan.enter", json!({})),
        req("e", "proc.list", json!({})),
        req("f", "chat.list", json!({})),
        req("g", "mcp.db.query", json!({})),
    ];
    for o in e.node.execute("t", &calls, &[]).unwrap() {
        if o.body == "Nothing was run: this tool is run by Galamay's engine." {
            assert_eq!(o.status, Status::Blocked);
        } else {
            // Reads after a blocked change may be skipped, never run.
            assert_ne!(o.status, Status::Ok, "{}: {}", o.tool, o.body);
        }
    }
}

// ---- the user's hooks ---------------------------------------------------

#[derive(Default)]
struct Hooks {
    refusal: Option<String>,
    tainted: bool,
    halted: Option<String>,
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    places: Mutex<Vec<(&'static str, CallPlace)>>,
}

impl CallHooks for Hooks {
    fn wants(&self, _: &str, r: &Request) -> bool {
        r.tool != "fs.stat"
    }
    fn before(&self, _: &str, _: &Request, place: &CallPlace) -> BeforeAnswer {
        self.places.lock().unwrap().push(("before", place.clone()));
        if let Some(act) = self.during.lock().unwrap().take() {
            act();
        }
        BeforeAnswer {
            refusal: self.refusal.clone(),
            notes: vec!["a hook looked".into()],
            tainted: self.tainted,
        }
    }
    fn halted(&self, _: &str, _: &Request) -> Option<String> {
        self.halted.clone()
    }
    fn ran(&self, _: &str, _: &Request, place: &CallPlace) {
        self.places.lock().unwrap().push(("ran", place.clone()));
    }
}

fn with_hooks(hooks: Hooks) -> (Env, Arc<Hooks>) {
    let e = Env::new();
    let hooks = Arc::new(hooks);
    e.node.set_call_hooks(hooks.clone());
    (e, hooks)
}

#[test]
fn a_hook_that_refuses_stops_the_call_and_is_noted() {
    let (e, _) = with_hooks(Hooks {
        refusal: Some("the hook says no".into()),
        tainted: true,
        ..Hooks::default()
    });
    let o = e.run1("t", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert_eq!(o.body, "the hook says no");
    assert!(!e.sp("a").exists());
    let j = e.node.journal("t").unwrap();
    assert!(j.iter().any(|r| r.summary == "a hook looked"), "{j:?}");
    assert!(e.node.tasks().unwrap()[0].tainted);
}

#[test]
fn a_call_the_user_stopped_while_the_hooks_ran_is_not_run() {
    let (e, hooks) = with_hooks(Hooks {
        halted: Some("stopped by the user".into()),
        ..Hooks::default()
    });
    let o = e.run1("t", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    assert_eq!(o.body, "stopped by the user");
    assert!(!e.sp("a").exists());
    assert!(hooks.places.lock().unwrap().iter().all(|p| p.0 != "ran"));
}

#[test]
fn a_file_changed_while_the_hooks_ran_is_not_replaced() {
    let e = Env::new();
    fs::write(e.sp("a"), "old").unwrap();
    let file: PathBuf = e.sp("a");
    let hooks = Arc::new(Hooks {
        during: Mutex::new(Some(Box::new(move || {
            fs::write(file, "written by the hook").unwrap();
        }))),
        ..Hooks::default()
    });
    e.node.set_call_hooks(hooks.clone());
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a"), "content": "new", "overwrite": true}),
    );
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("a")).unwrap(),
        "written by the hook"
    );
}

#[test]
fn a_grant_removed_while_the_hooks_ran_stops_the_call() {
    let e = Env::new();
    let node_scope = e.p("");
    let (e, node) = {
        let e = Arc::new(e);
        (e.clone(), e)
    };
    struct Removes(Arc<Env>, String);
    impl CallHooks for Removes {
        fn wants(&self, _: &str, _: &Request) -> bool {
            true
        }
        fn before(&self, _: &str, _: &Request, _: &CallPlace) -> BeforeAnswer {
            self.0.node.remove_scope(&self.1).unwrap();
            BeforeAnswer::default()
        }
        fn halted(&self, _: &str, _: &Request) -> Option<String> {
            None
        }
        fn ran(&self, _: &str, _: &Request, _: &CallPlace) {}
    }
    node.node
        .set_call_hooks(Arc::new(Removes(node.clone(), node_scope)));
    let o = e.run1("t", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(!e.sp("a").exists());
}

#[test]
fn hooks_are_told_where_a_call_acts_and_that_it_ran() {
    let (e, hooks) = with_hooks(Hooks::default());
    e.ok1("t", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    e.ok1("t", "fs.stat", json!({"path": e.p("a")}));
    let seen = hooks.places.lock().unwrap().clone();
    let kinds: Vec<&str> = seen.iter().map(|p| p.0).collect();
    // The second call is one no hook looks at; it is still reported as run.
    assert_eq!(kinds, ["before", "ran", "ran"]);
    assert!(seen[0].1.paths.iter().any(|p| p.ends_with("a")));
    assert!(seen[0].1.run.is_none());

    let run = a_command(&e);
    e.plan("u", std::slice::from_ref(&run));
    e.node
        .execute_run("u", &run, &[Approval::allow_once("r")])
        .unwrap();
    let seen = hooks.places.lock().unwrap().clone();
    let last = &seen.last().unwrap().1;
    let command = last.run.as_ref().expect("a command");
    assert!(last.paths.contains(&command.cwd), "{last:?}");
}

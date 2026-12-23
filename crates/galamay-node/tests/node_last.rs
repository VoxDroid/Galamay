//! What the node answers when it cannot go on: after a crash in the middle of
//! a change, and when its journal can be read but not written.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use common::*;
use galamay_node::{
    Access, Approval, Checkpoint, Node, NodeError, NodeOptions, Outcome, Request, RunEnd, Status,
};
use galamay_protocol::extras::ExtraTools;
use serde_json::json;

/// Closes the node, runs `sql` on its journal and opens it again.
fn with_journal(e: Env, sql: &str) -> Env {
    let Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    } = e;
    drop(node);
    rusqlite::Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let node = Node::open_with(&data, opts.clone()).unwrap().0;
    Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    }
}

fn refuse(table: &str, event: &str, when: &str) -> String {
    format!(
        "CREATE TRIGGER refuse BEFORE {event} ON {table} {when}
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;"
    )
}

/// The call fails and names what went wrong.
#[track_caller]
fn fails<T>(r: Result<T, NodeError>, says: &str) {
    match r {
        Ok(_) => panic!("it succeeded"),
        Err(e) => assert!(e.to_string().contains(says), "{e}"),
    }
}

#[test]
fn after_a_crash_every_way_into_the_node_says_to_restart_it() {
    let e = Env::with(NodeOptions {
        checkpoint: Some(Arc::new(|c| {
            assert!(c != Checkpoint::Pending, "stop here, on purpose");
        })),
        ..NodeOptions::default()
    });
    let r = req("c", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    let ok = [Approval::allow_once("c")];
    e.plan("t", std::slice::from_ref(&r));
    let crashed = catch_unwind(AssertUnwindSafe(|| {
        e.node.execute("t", std::slice::from_ref(&r), &ok)
    }));
    assert!(crashed.is_err());

    let tool = |name: &str| req("x", name, json!({}));
    let end = RunEnd {
        state: "done".into(),
        exit_code: Some(0),
        ran_ms: 1,
        stopped_by: None,
        left_running: false,
    };
    let n = &e.node;
    let folder = e.p("");
    let why = "restart Galamay";
    fails(n.data_dir(), why);
    fails(n.add_scope(&folder, Access::Read), why);
    fails(n.remove_scope(&folder), why);
    fails(n.scope_removal(&folder), why);
    fails(n.remove_scope_report(&folder), why);
    fails(n.scope_removal_notice(&folder), why);
    fails(n.scopes(), why);
    fails(n.plan("t", std::slice::from_ref(&r)), why);
    fails(n.execute("t", std::slice::from_ref(&r), &ok), why);
    fails(n.execute_run("t", &tool("proc.run"), &[]), why);
    fails(n.execute_run_by_user("t", &tool("proc.run")), why);
    fails(n.execute_external("t", &tool("mcp.a.b"), &[]), why);
    fails(n.execute_extra("t", &tool("sys.info"), &[]), why);
    fails(n.execute_input("t", &tool("proc.write"), &[]), why);
    fails(n.set_extra_tools(ExtraTools::default()), why);
    fails(n.extra_tools(), why);
    fails(n.external_ended("t", 1, true, ""), why);
    fails(n.set_external_tools(Vec::new()), why);
    fails(n.set_skill_roots(&[]), why);
    fails(n.set_blocked_servers(Vec::new()), why);
    fails(n.set_signin_servers(Vec::new()), why);
    fails(n.set_web_policy(Default::default()), why);
    fails(n.run_started("t", 1, 1, None, false), why);
    fails(n.run_not_started("t", 1, ""), why);
    fails(n.run_ended("t", 1, end), why);
    fails(n.open_runs(60), why);
    fails(n.set_elevated(false), why);
    fails(n.set_tainted("t"), why);
    fails(n.set_commands(&folder, true), why);
    fails(n.commands_on(), why);
    fails(n.undo("t", None), why);
    fails(n.find_program("cmd"), why);
    fails(n.record_note("t", "note", "n"), why);
    fails(n.tasks(), why);
    fails(n.journal("t"), why);
    fails(n.newest_steps(3), why);
}

fn command(e: &Env) -> Request {
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let program = if cfg!(windows) { "cmd" } else { "sh" };
    req(
        "r",
        "proc.run",
        json!({"program": program, "args": [], "cwd": e.p("")}),
    )
}

/// A journal row for a command and one for a call the engine runs.
fn two_open_steps(e: &Env) -> (u32, u32) {
    let run = command(e);
    let (o, _) = e.node.execute_run_by_user("t", &run).unwrap();
    let run_step = o.step.unwrap_or_else(|| panic!("{}", o.body));
    e.node
        .set_extra_tools(ExtraTools {
            sys_info: true,
            ..ExtraTools::default()
        })
        .unwrap();
    let info = req("i", "sys.info", json!({}));
    e.plan("t", std::slice::from_ref(&info));
    let (o, start) = e
        .node
        .execute_extra("t", &info, &[Approval::allow_once("i")])
        .unwrap();
    assert!(start.is_some(), "{}", o.body);
    (run_step, o.step.unwrap())
}

fn ended(state: &str) -> RunEnd {
    RunEnd {
        state: state.into(),
        exit_code: None,
        ran_ms: 0,
        stopped_by: None,
        left_running: false,
    }
}

#[test]
fn how_a_call_of_the_engine_went_is_not_lost_without_an_error() {
    // The journal refuses whatever carries the word.
    let e = with_journal(
        Env::new(),
        &refuse(
            "journal",
            "UPDATE",
            "WHEN NEW.note = 'boom' OR NEW.data LIKE '%boom%'",
        ),
    );
    let (run, info) = two_open_steps(&e);
    let why = "the disk is full";
    fails(
        e.node.run_started("t", run, 7, Some("boom".into()), false),
        why,
    );
    fails(e.node.run_not_started("t", run, "boom"), why);
    fails(e.node.run_ended("t", run, ended("boom")), why);
    fails(e.node.external_ended("t", info, false, "boom"), why);
    // The steps are as they were, so what is true can still be written.
    e.node.run_not_started("t", run, "no such program").unwrap();
    e.node.external_ended("t", info, true, "read").unwrap();
    let notes: Vec<Option<String>> = e
        .node
        .journal("t")
        .unwrap()
        .into_iter()
        .map(|r| r.note)
        .collect();
    assert_eq!(notes, [Some("no such program".into()), Some("read".into())]);
}

#[test]
fn a_damaged_journal_row_is_an_error_wherever_it_is_read() {
    let e = Env::new();
    let (run, info) = two_open_steps(&e);
    // Ended rows are not read while the node opens, so it still opens.
    e.node.run_started("t", run, 7, None, false).unwrap();
    e.node.external_ended("t", info, true, "read").unwrap();
    let e = with_journal(e, "UPDATE journal SET data = '{}'");
    let why = "journal";
    fails(e.node.journal("t"), why);
    fails(e.node.newest_steps(5), why);
    fails(e.node.run_started("t", run, 7, None, false), why);
    fails(e.node.run_not_started("t", run, "x"), why);
    fails(e.node.run_ended("t", run, ended("x")), why);
    fails(e.node.external_ended("t", info, true, "x"), why);
}

#[test]
fn a_task_table_that_cannot_be_read_or_written_is_an_error() {
    let e = with_journal(
        Env::new(),
        "CREATE TRIGGER refuse_tasks BEFORE INSERT ON tasks
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
    );
    fails(e.node.set_tainted("t"), "the disk is full");
    fails(e.node.record_note("t", "note", "n"), "the disk is full");

    let e = Env::new();
    e.node.record_note("t", "note", "n").unwrap();
    let e = with_journal(
        e,
        "ALTER TABLE tasks RENAME TO kept;
         CREATE VIEW tasks AS SELECT * FROM kept WHERE abs(-9223372036854775807 - 1) > 0;",
    );
    fails(e.node.journal("t"), "journal");
}

#[test]
fn a_note_that_cannot_be_written_is_an_error() {
    let e = with_journal(Env::new(), &refuse("journal", "INSERT", ""));
    fails(e.node.record_note("t", "note", "n"), "the disk is full");
    let e = with_journal(Env::new(), &refuse("journal", "UPDATE", ""));
    fails(e.node.record_note("t", "note", "n"), "the disk is full");
}

// ---- the list of granted folders --------------------------------------------

/// A node with one more grant, `outside/g`, whose list then refuses `event`.
fn grant_refusing(event: &str) -> Env {
    let e = Env::new();
    fs::create_dir(e.outside.join("g")).unwrap();
    e.node.add_scope(&e.o("g"), Access::ReadWrite).unwrap();
    with_journal(e, &refuse("grants", event, ""))
}

#[test]
fn a_grant_the_list_cannot_take_is_not_reported_as_made_or_removed() {
    let why = "the disk is full";
    let e = grant_refusing("INSERT");
    fails(e.node.add_scope(&e.o(""), Access::Read), why);
    assert_eq!(e.node.scopes().unwrap().len(), 2);

    let e = grant_refusing("DELETE");
    fails(e.node.remove_scope_report(&e.o("g")), why);
    assert_eq!(e.node.scopes().unwrap().len(), 2);

    let e = grant_refusing("UPDATE");
    fails(e.node.set_commands(&e.o("g"), true), why);
    assert!(!e.node.commands_on().unwrap());
}

#[test]
fn a_new_name_of_a_granted_folder_that_cannot_be_stored_is_an_error() {
    let why = "the disk is full";
    // Only a new path is refused, so commands can still be switched on.
    let renamed = || {
        let e = grant_refusing("UPDATE OF path");
        fs::rename(e.outside.join("g"), e.outside.join("h")).unwrap();
        e
    };
    let call = |e: &Env| req("s", "fs.stat", json!({"path": e.o("h")}));

    let e = renamed();
    fails(e.node.plan("t", &[call(&e)]), why);

    let e = renamed();
    fails(e.node.execute("t", &[call(&e)], &[]), why);

    let e = renamed();
    let run = command(&e);
    e.node.set_commands(&e.o("h"), true).unwrap();
    let run = req(
        "r",
        "proc.run",
        json!({"program": run.args["program"], "args": [], "cwd": e.o("h")}),
    );
    fails(e.node.execute_run_by_user("t", &run), why);

    // Removing the old name only corrects the list, which cannot be stored.
    let e = grant_refusing("UPDATE OF path");
    fs::rename(e.outside.join("g"), e.sp("h")).unwrap();
    fails(e.node.remove_scope_report(&e.o("g")), why);
}

#[test]
fn a_list_of_grants_that_is_damaged_while_changed_is_an_error() {
    // Each change of the list leaves another row unreadable.
    let damage = |event: &str, which: &str| {
        format!(
            "CREATE TRIGGER damage AFTER {event} ON grants
             BEGIN UPDATE grants SET added_at = 'x' WHERE id <> {which}.id; END;"
        )
    };
    let with_two = |sql: String| {
        let e = Env::new();
        fs::create_dir(e.outside.join("g")).unwrap();
        e.node.add_scope(&e.o("g"), Access::ReadWrite).unwrap();
        with_journal(e, &sql)
    };
    let e = with_two(damage("INSERT", "NEW"));
    fs::create_dir(e.outside.join("n")).unwrap();
    fails(e.node.add_scope(&e.o("n"), Access::Read), "journal");

    let e = with_two(damage("DELETE", "OLD"));
    fails(e.node.remove_scope_report(&e.o("g")), "journal");

    let e = with_two(damage("UPDATE", "NEW"));
    fails(e.node.set_commands(&e.o("g"), true), "journal");
}

// ---- opening ----------------------------------------------------------------

#[test]
fn a_journal_that_cannot_be_brought_up_to_date_stops_the_opening() {
    // Grants from an older format have no identity yet; storing it fails.
    for path_of in ["outside/g", "outside/gone"] {
        let e = Env::new();
        fs::create_dir(e.outside.join("g")).unwrap();
        let Env {
            node, data, tmp, ..
        } = e;
        drop(node);
        let path = tmp.path().join(path_of);
        rusqlite::Connection::open(data.join("journal.db"))
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO grants(ident, path, access, added_at)
                 VALUES(NULL, '{}', 'read', 1);
                 {}",
                path.display(),
                refuse("grants", "UPDATE", "")
            ))
            .unwrap();
        fails(Node::open(&data).map(|_| ()), "the disk is full");
    }
}

#[cfg(windows)]
#[test]
fn a_data_folder_whose_ignore_file_cannot_be_written_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    fs::create_dir(&data).unwrap();
    // A junction to nowhere: not there to look at, and not writable.
    let gone = tmp.path().join("gone");
    fs::create_dir(&gone).unwrap();
    dir_link(&data.join(".gitignore"), &gone);
    fs::remove_dir(&gone).unwrap();
    let e = Node::open(&data).map(|_| ()).unwrap_err();
    assert!(matches!(e, NodeError::DataDir { .. }), "{e}");
    assert!(e.to_string().contains(".gitignore"), "{e}");
}

#[test]
fn a_question_to_another_chat_and_typed_input_are_checked_by_their_own_way_in() {
    let e = Env::new();
    for o in [
        only(
            e.node
                .execute_extra("t", &req("q", "chat.ask", json!({})), &[]),
        ),
        only(
            e.node
                .execute_input("t", &req("w", "proc.write", json!({})), &[]),
        ),
    ] {
        assert_eq!(o.status, Status::Blocked, "{}", o.body);
        assert_ne!(
            o.body,
            "Nothing was run: this tool is run by Galamay's engine."
        );
    }
}

#[track_caller]
fn only<T>(r: Result<(Outcome, Option<T>), NodeError>) -> Outcome {
    let (o, start) = r.unwrap();
    assert!(start.is_none());
    o
}

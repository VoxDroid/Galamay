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
    fails(n.set_failed_servers(Vec::new()), why);
    fails(n.server_path(), why);
    fails(n.set_web_policy(Default::default()), why);
    fails(n.run_started("t", 1, 1, None, false), why);
    fails(n.run_not_started("t", 1, ""), why);
    fails(n.run_ended("t", 1, end), why);
    fails(n.open_runs(60), why);
    fails(n.set_elevated(false), why);
    fails(n.set_tainted("t"), why);
    fails(n.set_commands(&folder, true), why);
    fails(n.set_scope_write(&folder, true), why);
    assert_eq!(n.listed_scope(&folder), None);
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
    fs::write(e.sp("a"), "x").unwrap();
    let (run, info) = two_open_steps(&e);
    // Ended rows are not read while the node opens, so it still opens.
    e.node.run_started("t", run, 7, None, false).unwrap();
    e.node.external_ended("t", info, true, "read").unwrap();
    let e = with_journal(e, "UPDATE journal SET data = '{}'");
    let why = "journal";
    // A version saved earlier cannot be looked up either.
    let asked = req("d", "fs.diff", json!({"path": e.p("a")}));
    let plan = e.plan("t", &[asked]);
    assert!(plan[0].reason.contains(why), "{}", plan[0].reason);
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

// ---- folders that moved, vanished or cannot be looked at ----------------------

/// A node whose only grants are these folders below `outside`.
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
fn a_grant_from_an_older_format_that_is_no_folder_matches_nothing() {
    let e = Env::new();
    fs::write(e.outside.join("file"), "x").unwrap();
    let file = e.outside.join("file").to_string_lossy().into_owned();
    let e = with_journal(
        e,
        &format!(
            "DELETE FROM grants;
             INSERT INTO grants(ident, path, access, added_at) VALUES(NULL, '{file}', 'read', 1);
             INSERT INTO grants(ident, path, access, added_at) VALUES(NULL, '.', 'read_write', 1);"
        ),
    );
    assert_eq!(e.node.scopes().unwrap().len(), 2);
    let here = std::env::current_dir().unwrap().join("Cargo.toml");
    let here = here.to_string_lossy().replace('\\', "/");
    for path in [e.o("file"), here] {
        let p = e.plan("t", &[req("s", "fs.stat", json!({"path": path}))]);
        assert_eq!(
            p[0].verdict,
            galamay_node::Verdict::Blocked,
            "{}",
            p[0].reason
        );
    }
}

#[test]
fn what_cannot_be_a_folder_is_not_asked_about_for_removal() {
    let e = Env::new();
    fails(e.node.scope_removal("relative/path"), "full path");
    fails(e.node.remove_scope_report("relative/path"), "full path");
    fails(e.node.scope_removal_notice("relative/path"), "full path");
    fails(e.node.set_commands("relative/path", true), "full path");
}

#[test]
fn removing_a_read_grant_that_nothing_would_make_writable_needs_no_warning() {
    // Standing alone, and there.
    let e = granted(&[("r", Access::Read)]);
    assert_eq!(e.node.scope_removal_notice(&e.o("r")).unwrap(), None);
    // Gone, with no folder Galamay may change.
    fs::remove_dir(e.outside.join("r")).unwrap();
    assert_eq!(e.node.scope_removal_notice(&e.o("r")).unwrap(), None);
    // Gone, with one: it may be in there, unseen.
    fs::create_dir(e.outside.join("w")).unwrap();
    e.node.add_scope(&e.o("w"), Access::ReadWrite).unwrap();
    let w = e.node.scope_removal_notice(&e.o("r")).unwrap().unwrap();
    assert!(w.contains("becomes writable"), "{w}");
}

#[test]
fn a_new_folder_where_a_changeable_grant_vanished_is_refused_without_the_read_warning() {
    let e = granted(&[("g", Access::ReadWrite)]);
    fs::remove_dir(e.outside.join("g")).unwrap();
    fs::create_dir(e.outside.join("g")).unwrap();
    let why = e
        .node
        .add_scope(&e.o("g"), Access::ReadWrite)
        .unwrap_err()
        .to_string();
    assert!(why.contains("Remove that grant first"), "{why}");
    assert!(!why.contains("makes it writable"), "{why}");
}

#[cfg(windows)]
#[test]
fn a_folder_that_cannot_be_listed_does_not_end_the_search_for_a_moved_grant() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = granted(&[("outer", Access::ReadWrite), ("g", Access::Read)]);
    fs::create_dir_all(e.outside.join("outer/locked")).unwrap();
    fs::create_dir_all(e.outside.join("outer/sub")).unwrap();
    fs::rename(e.outside.join("g"), e.outside.join("outer/sub/g")).unwrap();
    // FILE_FLAG_BACKUP_SEMANTICS opens folders.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(e.outside.join("outer/locked"))
        .unwrap();
    let report = e.node.scope_removal(&e.o("g")).unwrap();
    drop(held);
    assert!(
        report.message.contains("only updates the list"),
        "{}",
        report.message
    );
}

/// No walk goes through more than 100,000 entries, so that no call can take
/// for ever; each one that stops there says so instead of guessing.
#[test]
fn a_folder_of_more_than_a_hundred_thousand_entries_is_not_walked_to_its_end() {
    let e = granted(&[("outer", Access::ReadWrite), ("g", Access::Read)]);
    let many = e.outside.join("outer/a");
    fs::create_dir(&many).unwrap();
    for i in 0..100_000 {
        fs::File::create(many.join(i.to_string())).unwrap();
    }
    fs::create_dir(many.join("z")).unwrap();
    fs::rename(e.outside.join("g"), many.join("z/g")).unwrap();

    // The search for a granted folder that was moved.
    let report = e.node.scope_removal(&e.o("g")).unwrap();
    assert!(
        report.message.contains("could not find the folder"),
        "{}",
        report.message
    );
    // What a delete would take with it.
    let delete = req("d", "fs.delete", json!({"path": e.o("outer/a")}));
    let replace = req(
        "r",
        "fs.replace",
        json!({"path": e.o("outer/a"), "old": "x", "new": "y"}),
    );
    // Also when no file is one to look into.
    let none = req(
        "n",
        "fs.replace",
        json!({"path": e.o("outer/a"), "old": "x", "new": "y", "pattern": "*.none"}),
    );
    for (call, says) in [
        (delete, "too many to check"),
        (replace, "changes nothing"),
        (none, "holds more than 100,000 entries"),
    ] {
        let p = e.plan("t", &[call]);
        assert_eq!(p[0].verdict, galamay_node::Verdict::Blocked);
        assert!(p[0].reason.contains(says), "{}", p[0].reason);
    }
}

/// A folder name the system allows and no text can hold, and the short name
/// Windows gives it, by which a link can still be made to it.
#[cfg(windows)]
fn unwritable_name() -> (std::ffi::OsString, &'static str) {
    use std::os::windows::ffi::OsStringExt;
    let mut name: Vec<u16> = "odd".encode_utf16().collect();
    name.push(0xd800);
    name.extend(" name".encode_utf16());
    (std::ffi::OsString::from_wide(&name), "ODDNAM~1")
}

#[cfg(windows)]
#[test]
fn a_folder_whose_name_is_not_unicode_is_not_stored() {
    let (name, short) = unwritable_name();
    // Granted through a link to it.
    let e = Env::new();
    fs::create_dir(e.outside.join(&name)).unwrap();
    // A drive that gives no short names leaves no way to type this folder.
    if !e.outside.join(short).is_dir() {
        return;
    }
    dir_link(&e.outside.join("way"), &e.outside.join(short));
    fails(
        e.node.add_scope(&e.o("way"), Access::Read),
        "not valid Unicode",
    );

    // Renamed to such a name after it was granted: the old one stays listed.
    let e = granted(&[("g", Access::Read)]);
    fs::rename(e.outside.join("g"), e.outside.join(&name)).unwrap();
    dir_link(&e.outside.join("way"), &e.outside.join(short));
    let call = req("s", "fs.list", json!({"path": e.o("way")}));
    e.plan("t", std::slice::from_ref(&call));
    let listed = &e.node.scopes().unwrap()[0].path;
    assert!(listed.ends_with("/g"), "{listed}");
}

#[test]
fn a_renamed_grant_seen_by_two_calls_is_listed_once() {
    let e = granted(&[("g", Access::Read)]);
    fs::rename(e.outside.join("g"), e.outside.join("h")).unwrap();
    let stat = |id: &str| req(id, "fs.stat", json!({"path": e.o("h")}));
    e.plan("t", &[stat("a"), stat("b")]);
    let listed = e.node.scopes().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].path.ends_with("/h"), "{}", listed[0].path);
}

// ---- what runs is what was shown ----------------------------------------------

#[test]
fn a_call_is_not_run_when_the_task_cannot_be_read() {
    let e = Env::new();
    e.node.record_note("t", "note", "n").unwrap();
    let e = with_journal(
        e,
        "ALTER TABLE tasks RENAME TO kept;
         CREATE VIEW tasks AS SELECT * FROM kept WHERE abs(-9223372036854775807 - 1) > 0;",
    );
    let call = req("c", "fs.write", json!({"path": e.p("a"), "content": "a"}));
    let out = e
        .node
        .execute("t", &[call], &[Approval::allow_once("c")])
        .unwrap();
    assert_eq!(out[0].status, Status::Error, "{}", out[0].body);
    assert!(
        out[0].body.starts_with("Nothing was run: "),
        "{}",
        out[0].body
    );
    assert!(!e.sp("a").exists());
}

#[test]
fn commands_switched_off_after_the_preview_are_not_run() {
    for approvals in [vec![Approval::allow_once("r")], Vec::new()] {
        let e = Env::new();
        let run = command(&e);
        e.plan("t", std::slice::from_ref(&run));
        e.node.set_commands(&e.p(""), false).unwrap();
        let (o, start) = e.node.execute_run("t", &run, &approvals).unwrap();
        assert!(start.is_none());
        assert_eq!(o.status, Status::Blocked, "{}", o.body);
        assert!(o.body.contains("Commands are off"), "{}", o.body);
    }
}

#[test]
fn a_rule_of_the_allow_list_without_a_mode_lets_nothing_run() {
    let e = Env::new();
    let run = command(&e);
    e.plan("t", std::slice::from_ref(&run));
    let mut yes = Approval::allow_once("r");
    yes.rule = Some(("id".into(), "words".into()));
    let (o, start) = e.node.execute_run("t", &run, &[yes]).unwrap();
    assert!(start.is_none());
    assert_eq!(o.status, Status::Error, "{}", o.body);
}

#[test]
fn a_program_that_is_another_one_than_shown_is_not_started() {
    let e = Env::new();
    let name = if cfg!(windows) { "tool.exe" } else { "tool" };
    for folder in ["one", "two"] {
        fs::create_dir(e.outside.join(folder)).unwrap();
        let program = e.outside.join(folder).join(name);
        fs::write(&program, "never started by the node").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let way = e.outside.join("way");
    dir_link(&way, &e.outside.join("one"));
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let run = req(
        "r",
        "proc.run",
        json!({"program": format!("{}/{name}", e.o("way")), "args": [], "cwd": e.p("")}),
    );
    let shown = e.plan("t", std::slice::from_ref(&run));
    assert_eq!(
        shown[0].verdict,
        galamay_node::Verdict::NeedsApproval,
        "{}",
        shown[0].reason
    );
    remove_dir_link(&way);
    dir_link(&way, &e.outside.join("two"));
    let (o, start) = e
        .node
        .execute_run("t", &run, &[Approval::allow_once("r")])
        .unwrap();
    assert!(start.is_none(), "{}", o.body);
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(o.body.contains("no longer"), "{}", o.body);
}

/// Hooks that only remember what they were told of each call.
#[derive(Default)]
struct Told(std::sync::Mutex<Vec<galamay_node::CallPlace>>);

impl galamay_node::CallHooks for Told {
    fn wants(&self, _: &str, _: &Request) -> bool {
        true
    }
    fn before(
        &self,
        _: &str,
        _: &Request,
        place: &galamay_node::CallPlace,
    ) -> galamay_node::BeforeAnswer {
        self.0.lock().unwrap().push(place.clone());
        galamay_node::BeforeAnswer::default()
    }
    fn halted(&self, _: &str, _: &Request) -> Option<String> {
        None
    }
    fn ran(&self, _: &str, _: &Request, _: &galamay_node::CallPlace) {}
}

#[test]
fn hooks_are_told_the_program_that_input_is_typed_into() {
    let e = Env::new();
    command(&e);
    let told = Arc::new(Told::default());
    e.node.set_call_hooks(told.clone());
    let mut typed = req("w", "proc.write", json!({"id": "p1", "text": "yes"}));
    typed.context = Some(galamay_node::CallContext::Input {
        instance: 1,
        program: e.outside.join("tool"),
        args: vec!["-i".into()],
        cwd: e.scope.clone(),
        pending: String::new(),
    });
    e.plan("t", std::slice::from_ref(&typed));
    let (o, _) = e
        .node
        .execute_input("t", &typed, &[Approval::allow_once("w")])
        .unwrap();
    let told = told.0.lock().unwrap();
    let run = told
        .first()
        .and_then(|p| p.run.clone())
        .unwrap_or_else(|| panic!("{}", o.body));
    assert_eq!(run.args, ["-i"]);
    assert!(told[0].paths.contains(&run.cwd), "{:?}", told[0]);
}

#[test]
fn a_list_of_remembered_tools_that_cannot_be_read_stops_planning_and_running() {
    let e = with_journal(
        Env::new(),
        "INSERT INTO remembered(task, tool) VALUES('t', X'00')",
    );
    let why = "journal";
    let call = req("s", "fs.stat", json!({"path": e.p("")}));
    fails(e.node.plan("t", std::slice::from_ref(&call)), why);
    let run = command(&e);
    fails(e.node.execute_run_by_user("t", &run), why);
}

/// Removing a grant inside a renamed one finds the new name, which has to be
/// stored too.
#[test]
fn a_new_name_seen_while_another_grant_is_removed_must_be_stored() {
    let e = granted(&[("g", Access::ReadWrite), ("g/in", Access::Read)]);
    let e = with_journal(e, &refuse("grants", "UPDATE OF path", ""));
    fs::rename(e.outside.join("g"), e.outside.join("h")).unwrap();
    fails(e.node.remove_scope_report(&e.o("h/in")), "the disk is full");
}

/// A granted folder is a folder whose name is text: its short name, which
/// is, does not get round that.
#[cfg(windows)]
#[test]
fn a_folder_whose_name_is_no_text_is_not_granted_by_its_short_name() {
    use std::os::windows::ffi::OsStringExt;
    let e = Env::new();
    let odd = std::ffi::OsString::from_wide(&[0x6f, 0x64, 0x64, 0x20, 0xd800]);
    fs::create_dir(e.outside.join(odd)).unwrap();
    if !e.outside.join("ODD~1").is_dir() {
        skip("this volume gives no short names");
        return;
    }
    fails(
        e.node.add_scope(&e.o("ODD~1"), Access::Read),
        "not valid Unicode",
    );
    assert_eq!(e.node.scopes().unwrap().len(), 1);
}

#[test]
fn commands_left_running_are_listed_after_a_restart_and_a_damaged_row_is_an_error() {
    let e = Env::new();
    let (run, _) = two_open_steps(&e);
    let left = RunEnd {
        left_running: true,
        ..ended("left")
    };
    e.node.run_started("t", run, 7, None, false).unwrap();
    e.node.run_ended("t", run, left).unwrap();
    let (e, _) = e.reopen();
    let open = e.node.open_runs(3600).unwrap();
    assert_eq!(open.len(), 1);
    assert!(open[0].state.contains("left running"), "{}", open[0].state);

    let e = with_journal(e, "UPDATE journal SET data = '{}'");
    fails(e.node.open_runs(3600), "journal");
}

#[test]
fn a_task_that_cannot_be_marked_as_tainted_is_an_error() {
    let e = Env::new();
    e.node.set_tainted("t").unwrap();
    let e = with_journal(e, &refuse("tasks", "UPDATE", ""));
    fails(e.node.set_tainted("t"), "the disk is full");
}

#[test]
fn only_folders_that_have_notes_give_any() {
    let e = granted(&[("a", Access::ReadWrite), ("b", Access::ReadWrite)]);
    let note = json!({"path": e.o("a"), "content": "mind the gap"});
    e.ok1("t", "notes.write", note);
    let notes = e.node.folder_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].1.contains("mind the gap"));
}

#[test]
fn removing_a_grant_warns_only_of_what_it_would_open() {
    // The folder is gone and nothing else may be changed.
    let e = granted(&[("only", Access::Read)]);
    fs::remove_dir(e.outside.join("only")).unwrap();
    assert_eq!(e.node.scope_removal_notice(&e.o("only")).unwrap(), None);
    assert!(e.node.remove_scope(&e.o("only")).unwrap());

    // A renamed read and write grant holds nothing back.
    let e = granted(&[("p", Access::ReadWrite), ("p/old", Access::ReadWrite)]);
    fs::rename(e.outside.join("p/old"), e.outside.join("p/new")).unwrap();
    fs::create_dir(e.outside.join("p/old")).unwrap();
    let refusal = e
        .node
        .add_scope(&e.o("p/old"), Access::Read)
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("it is now at"), "{refusal}");
    assert!(!refusal.contains("writable"), "{refusal}");

    // Nor is there anything to warn of when its folder is gone.
    let e = granted(&[("gone", Access::ReadWrite)]);
    fs::remove_dir(e.outside.join("gone")).unwrap();
    assert_eq!(e.node.scope_removal_notice(&e.o("gone")).unwrap(), None);
}

#[test]
fn an_older_grant_of_a_folder_that_is_gone_stays_listed() {
    let e = Env::new();
    let gone = e.outside.join("gone").to_string_lossy().into_owned();
    let e = with_journal(
        e,
        &format!(
            "INSERT INTO grants(ident, path, access, added_at)
             VALUES(NULL, '{gone}', 'read', 1);"
        ),
    );
    assert_eq!(e.node.scopes().unwrap().len(), 2);
}

/// A granted folder renamed to a name that is no text cannot be listed under
/// it: the old name stays, and nothing fails.
#[cfg(windows)]
#[test]
fn a_grant_renamed_to_a_name_that_is_no_text_keeps_its_old_name() {
    use std::os::windows::ffi::OsStringExt;
    let e = Env::new();
    fs::create_dir(e.sp("inner")).unwrap();
    e.node.add_scope(&e.p("inner"), Access::Read).unwrap();
    let odd = std::ffi::OsString::from_wide(&[0x6f, 0x64, 0x64, 0x20, 0xd800]);
    fs::rename(e.sp("inner"), e.sp("").join(odd)).unwrap();
    // Windows names it in eight and three characters too.
    let call = req("s", "fs.list", json!({"path": e.p("ODD~1")}));
    e.plan("t", &[call.clone(), call]);
    e.node.scope_removal_notice(&e.p("inner")).unwrap();
    let listed = e.node.scopes().unwrap();
    assert!(
        listed.iter().any(|s| s.path.ends_with("/inner")),
        "{listed:?}"
    );
}

#[test]
fn a_new_name_seen_by_a_look_at_a_folder_is_stored_by_the_list() {
    let e = grant_refusing("UPDATE OF path");
    fs::rename(e.outside.join("g"), e.sp("h")).unwrap();
    e.node.resolve_folder(&e.p("h")).unwrap();
    fails(e.node.scopes(), "the disk is full");
}

#[cfg(windows)]
#[test]
fn commands_are_not_switched_on_for_a_folder_that_cannot_be_told_apart() {
    let e = Env::new();
    let gone = e.sp("gone");
    fs::create_dir(&gone).unwrap();
    dir_link(&e.sp("way"), &gone);
    fs::remove_dir(&gone).unwrap();
    for path in [e.p("way"), e.p("missing")] {
        assert!(e.node.set_commands(&path, true).is_err(), "{path}");
        assert!(!e.node.commands_on().unwrap());
    }
}

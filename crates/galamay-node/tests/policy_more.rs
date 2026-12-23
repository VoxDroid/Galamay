//! What is checked again between the approval and the run (section 7 item
//! 12), and the plans that are refused before the user is asked.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::*;
use galamay_node::{Approval, ExternalTool, Outcome, Planned, Request, Status, Verdict};
use serde_json::{Value, json};

/// Plans `reqs`, lets `change` happen, then runs with every offered call
/// allowed.
fn changed_before_the_run(e: &Env, reqs: &[Request], change: impl FnOnce()) -> Vec<Outcome> {
    let plans = e.plan("t", reqs);
    let approvals: Vec<Approval> = plans
        .iter()
        .filter(|p| p.verdict == Verdict::NeedsApproval)
        .map(|p| Approval::allow_once(p.call_id.clone()))
        .collect();
    assert_eq!(approvals.len(), reqs.len(), "{plans:?}");
    change();
    e.node.execute("t", reqs, &approvals).unwrap()
}

fn plan1(e: &Env, tool: &str, args: Value) -> Planned {
    e.plan("t", &[req("c", tool, args)]).remove(0)
}

fn refused(e: &Env, tool: &str, args: Value, words: &str) {
    let p = plan1(e, tool, args.clone());
    assert_eq!(p.verdict, Verdict::Blocked, "{tool} {args}: {}", p.summary);
    assert!(p.reason.contains(words), "{tool} {args}: {}", p.reason);
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A repository in `dir` with its settings; `false` without git.
fn repo(dir: &Path) -> bool {
    if !git_in(dir, &["init", "-q", "-b", "main"]) {
        skip("git is not installed");
        return false;
    }
    for (k, v) in [
        ("user.name", "Test"),
        ("user.email", "nobody"),
        ("core.autocrlf", "false"),
    ] {
        git(dir, &["config", k, v]);
    }
    true
}

// ---- between the approval and the run ----------------------------------------

#[test]
fn a_write_whose_folder_now_leads_elsewhere_is_not_made() {
    let e = Env::new();
    fs::create_dir(e.sp("meant")).unwrap();
    fs::create_dir(e.sp("other")).unwrap();
    let calls = [req(
        "c",
        "fs.write",
        json!({"path": e.p("meant/new.txt"), "content": "x"}),
    )];
    let o = changed_before_the_run(&e, &calls, || {
        fs::remove_dir(e.sp("meant")).unwrap();
        dir_link(&e.sp("meant"), &e.sp("other"));
    });
    assert_eq!(o[0].status, Status::Blocked, "{}", o[0].body);
    assert!(
        o[0].body.contains("no longer does what the user approved"),
        "{}",
        o[0].body
    );
    assert!(!e.sp("other/new.txt").exists());
    remove_dir_link(&e.sp("meant"));
}

#[test]
fn a_folder_swapped_for_a_link_is_neither_deleted_nor_moved_through_it() {
    for tool in ["fs.delete", "fs.move"] {
        let e = Env::new();
        fs::create_dir(e.sp("d")).unwrap();
        fs::write(e.outside.join("kept.txt"), "kept").unwrap();
        let args = if tool == "fs.delete" {
            json!({"path": e.p("d")})
        } else {
            json!({"from": e.p("d"), "to": e.p("moved")})
        };
        let o = changed_before_the_run(&e, &[req("c", tool, args)], || {
            fs::remove_dir(e.sp("d")).unwrap();
            dir_link(&e.sp("d"), &e.outside);
        });
        assert_eq!(o[0].status, Status::Blocked, "{tool}: {}", o[0].body);
        assert_eq!(
            fs::read_to_string(e.outside.join("kept.txt")).unwrap(),
            "kept"
        );
        assert!(!e.sp("moved").exists(), "{tool}");
        remove_dir_link(&e.sp("d"));
    }
}

#[test]
fn a_replace_that_would_now_change_one_more_file_changes_none() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    fs::write(e.sp("b.txt"), "other").unwrap();
    let calls = [req(
        "c",
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
    )];
    let o = changed_before_the_run(&e, &calls, || {
        fs::write(e.sp("b.txt"), "old as well").unwrap();
    });
    assert_eq!(o[0].status, Status::Blocked, "{}", o[0].body);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "old");
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "old as well");
}

fn server_tool(destructive: bool) -> ExternalTool {
    ExternalTool {
        name: "mcp.db.query".into(),
        server: "db".into(),
        tool: "query".into(),
        signature: "query()".into(),
        description: "A tool.".into(),
        allow: false,
        server_allow: false,
        read_only: !destructive,
        destructive,
    }
}

#[test]
fn a_servers_tool_that_changed_what_it_says_it_does_is_asked_about_again() {
    let e = Env::new();
    e.node.set_external_tools(vec![server_tool(false)]).unwrap();
    let call = req("c", "mcp.db.query", json!({"q": "x"}));
    let plans = e.plan("t", std::slice::from_ref(&call));
    assert_eq!(plans[0].verdict, Verdict::NeedsApproval);
    // The server now says the same tool destroys things.
    e.node.set_external_tools(vec![server_tool(true)]).unwrap();
    let (o, start) = e
        .node
        .execute_external("t", &call, &[Approval::allow_once("c")])
        .unwrap();
    assert!(start.is_none(), "nothing may be sent");
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
}

#[test]
fn a_restore_after_a_write_in_the_same_message_waits_for_the_next_one() {
    let e = Env::new();
    let path = e.p("a.txt");
    let over = |content: &str| json!({"path": path, "content": content, "overwrite": true});
    fs::write(e.sp("a.txt"), "first").unwrap();
    e.ok1("t", "fs.write", over("second"));
    let calls = [
        req("w", "fs.write", over("third")),
        req("r", "fs.restore", json!({"path": path, "before": "last"})),
    ];
    // Its approval would show another version than the one it puts back.
    let plans = e.plan("t", &calls);
    assert_eq!(plans[0].verdict, Verdict::NeedsApproval);
    assert_eq!(plans[1].verdict, Verdict::Blocked, "{}", plans[1].summary);
    assert!(
        plans[1].reason.contains("in your next message"),
        "{}",
        plans[1].reason
    );
    let o = e.node.execute("t", &calls, &[Approval::allow_once("w")]);
    assert_eq!(o.unwrap()[1].status, Status::Blocked);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "third");
}

#[test]
fn a_commit_whose_path_now_leads_to_another_file_is_not_made() {
    let e = git_env();
    let dir = e.sp("");
    if !repo(&dir) {
        return;
    }
    fs::create_dir(e.sp("meant")).unwrap();
    fs::create_dir(e.sp("other")).unwrap();
    fs::write(e.sp("meant/a.txt"), "1\n").unwrap();
    fs::write(e.sp("other/a.txt"), "1\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "--no-verify", "-m", "First"]);
    fs::write(e.sp("meant/a.txt"), "meant\n").unwrap();
    fs::write(e.sp("other/a.txt"), "not shown to the user\n").unwrap();
    let calls = [req(
        "c",
        "git.commit",
        json!({"paths": [e.p("meant/a.txt")], "message": "m"}),
    )];
    let o = changed_before_the_run(&e, &calls, || {
        fs::remove_dir_all(e.sp("meant")).unwrap();
        dir_link(&e.sp("meant"), &e.sp("other"));
    });
    let head = git(&dir, &["show", "HEAD:other/a.txt"]);
    remove_dir_link(&e.sp("meant"));
    assert_eq!(head, "1\n", "{}", o[0].body);
}

// ---- refused before the user is asked ----------------------------------------

#[test]
fn no_archive_call_creates_a_name_that_reads_as_another() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "x").unwrap();
    let odd = "a\u{202E}piz.zip";
    refused(
        &e,
        "fs.zip",
        json!({"paths": [e.p("a.txt")], "to": e.p(odd)}),
        "direction of text",
    );
    refused(
        &e,
        "fs.unzip",
        json!({"path": e.p("a.txt"), "to": e.p("out\u{202E}")}),
        "direction of text",
    );
    assert_eq!(snapshot(&e.scope).len(), 1);
}

#[test]
fn notes_added_where_there_are_none_hold_only_what_was_given() {
    let e = Env::new();
    let args = json!({"path": e.p(""), "content": "one", "append": true});
    e.ok1("t", "notes.write", args);
    let notes = e.node.folder_notes();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].1, "one");
}

#[test]
fn notes_that_cannot_be_read_as_text_are_not_added_to() {
    let e = Env::new();
    e.ok1(
        "t",
        "notes.write",
        json!({"path": e.p(""), "content": "one"}),
    );
    let dir = e.data.join("notes");
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    fs::write(&file, b"\xff\xfe").unwrap();
    for append in [true, false] {
        refused(
            &e,
            "notes.write",
            json!({"path": e.p(""), "content": "two", "append": append}),
            "not a UTF-8 text file",
        );
    }
    assert_eq!(fs::read(&file).unwrap(), b"\xff\xfe");
}

#[test]
fn a_replace_that_cannot_be_carried_out_says_why() {
    let e = Env::new();
    fs::write(e.sp("latin"), b"old\xff").unwrap();
    let args = |path: &str, old: &str, regex: bool| json!({"path": path, "old": old, "new": "new", "regex": regex});
    refused(
        &e,
        "fs.replace",
        args(&e.p("none.txt"), "old", false),
        "Could not look at",
    );
    refused(&e, "fs.replace", args(&e.p(""), "(", true), "fs.replace");
    refused(
        &e,
        "fs.replace",
        args(&e.p("latin"), "old", false),
        "not a UTF-8 text file",
    );
}

#[test]
fn a_replace_does_not_reach_through_a_link_in_the_folder() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    fs::write(e.outside.join("b.txt"), "old").unwrap();
    dir_link(&e.sp("way"), &e.outside);
    let o = e.ok1(
        "t",
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
    );
    assert!(!o.body.contains("b.txt"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "new");
    assert_eq!(fs::read_to_string(e.outside.join("b.txt")).unwrap(), "old");
    remove_dir_link(&e.sp("way"));
}

/// A name with half of a surrogate pair cannot be given to any tool, so a
/// replace that would have to change such a file changes nothing at all.
#[cfg(windows)]
#[test]
fn a_replace_that_would_change_a_file_no_name_can_reach_changes_nothing() {
    use std::os::windows::ffi::OsStringExt;
    let e = Env::new();
    fs::write(e.sp("a.txt"), "old").unwrap();
    let mut wide: Vec<u16> = "odd-".encode_utf16().collect();
    wide.push(0xD800);
    let odd = e.scope.join(std::ffi::OsString::from_wide(&wide));
    fs::write(&odd, "old").unwrap();
    refused(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
        "by its name",
    );
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "old");
    assert_eq!(fs::read_to_string(&odd).unwrap(), "old");
}

#[test]
fn a_replace_stops_after_reading_the_most_bytes_it_reads() {
    let e = Env::new();
    for i in 0..27 {
        fs::File::create(e.sp(&format!("f{i:02}")))
            .unwrap()
            .set_len(10 * 1024 * 1024)
            .unwrap();
    }
    fs::write(e.sp("z.txt"), "old").unwrap();
    refused(
        &e,
        "fs.replace",
        json!({"path": e.p(""), "old": "old", "new": "new"}),
        "before it could be sure",
    );
}

#[test]
fn a_several_file_edit_of_a_file_that_is_not_there_changes_nothing() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one").unwrap();
    let edit = json!([{"old": "one", "new": "two"}]);
    refused(
        &e,
        "fs.edit",
        json!({"files": [
            {"path": e.p("a.txt"), "edits": edit},
            {"path": e.p("none.txt"), "edits": edit},
        ]}),
        "does not exist",
    );
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "one");
}

#[test]
fn a_patch_that_does_not_fit_what_is_on_disk_is_refused() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\ntwo\n").unwrap();
    fs::create_dir(e.sp("real")).unwrap();
    dir_link(&e.sp("way"), &e.sp("real"));
    let patch = |text: String| json!({"root": e.p(""), "patch": text});
    for (text, words) in [
        (
            "--- a/none.txt\n+++ b/none.txt\n@@ -1 +1 @@\n-one\n+1\n".to_string(),
            "does not exist",
        ),
        (
            "--- a/none.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-one\n".to_string(),
            "does not exist",
        ),
        (
            "--- a/a.txt\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-three\n-four\n".to_string(),
            "a.txt",
        ),
        (
            "--- /dev/null\n+++ b/new\u{202E}.txt\n@@ -0,0 +1 @@\n+x\n".to_string(),
            "direction of text",
        ),
        (
            "--- a/way\n+++ b/way\n@@ -1 +1 @@\n-one\n+1\n".to_string(),
            "is a link",
        ),
    ] {
        refused(&e, "fs.patch", patch(text), words);
    }
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "one\ntwo\n");
    remove_dir_link(&e.sp("way"));
}

#[test]
fn a_notebook_that_is_not_there_or_is_a_link_is_not_edited() {
    let e = Env::new();
    fs::create_dir(e.sp("real")).unwrap();
    dir_link(&e.sp("way"), &e.sp("real"));
    let edit = json!([{"cell": 1, "op": "delete"}]);
    refused(
        &e,
        "notebook.edit",
        json!({"path": e.p("none.ipynb"), "edits": edit}),
        "does not exist",
    );
    refused(
        &e,
        "notebook.edit",
        json!({"path": e.p("way"), "edits": edit}),
        "is a link",
    );
    remove_dir_link(&e.sp("way"));
}

#[test]
fn git_looks_only_at_paths_in_a_granted_folder() {
    let e = git_env();
    for tool in ["git.status", "git.diff", "git.log"] {
        refused(&e, tool, json!({"path": e.o("a")}), "outside the folders");
    }
}

/// A repository whose settings put its files somewhere else is not the
/// repository of the folder the path is in.
#[test]
fn a_repository_that_keeps_its_files_elsewhere_is_refused() {
    let e = git_env();
    let dir = e.sp("repo");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(e.sp("elsewhere")).unwrap();
    if !repo(&dir) {
        return;
    }
    git(&dir, &["config", "core.worktree", &e.p("elsewhere")]);
    fs::write(dir.join("a.txt"), "x").unwrap();
    for tool in ["git.status", "git.diff", "git.log"] {
        let p = plan1(&e, tool, json!({"path": e.p("repo/a.txt")}));
        assert_eq!(p.verdict, Verdict::Blocked, "{tool}: {}", p.summary);
    }
}

#[test]
fn a_commit_of_a_file_kept_by_lfs_is_refused() {
    let e = git_env();
    let dir = e.sp("");
    if !repo(&dir) {
        return;
    }
    fs::write(e.sp(".gitattributes"), "*.bin filter=lfs\n").unwrap();
    fs::write(e.sp("a.bin"), "data").unwrap();
    let p = plan1(
        &e,
        "git.commit",
        json!({"paths": [e.p("a.bin")], "message": "m"}),
    );
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.to_lowercase().contains("lfs"), "{}", p.reason);
}

/// Sets or lifts a rule that stops the current user from listing `dir`.
#[cfg(windows)]
fn deny_listing(dir: &Path, deny: bool) -> bool {
    let path = dir.to_string_lossy().replace('/', "\\");
    // S-1-1-0 is Everyone.
    let args: &[&str] = if deny {
        &["/deny", "*S-1-1-0:(RD)"]
    } else {
        &["/remove:d", "*S-1-1-0"]
    };
    Command::new("icacls")
        .arg(path)
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[cfg(windows)]
#[test]
fn a_folder_that_holds_something_that_cannot_be_looked_into_stays() {
    let e = Env::new();
    fs::create_dir_all(e.sp("top/closed")).unwrap();
    fs::write(e.sp("top/closed/a.txt"), "a").unwrap();
    if !deny_listing(&e.sp("top/closed"), true) || fs::read_dir(e.sp("top/closed")).is_ok() {
        skip("listing cannot be denied here");
        return;
    }
    let delete = plan1(&e, "fs.delete", json!({"path": e.p("top")}));
    let moved = plan1(
        &e,
        "fs.move",
        json!({"from": e.p("top"), "to": e.p("other")}),
    );
    assert!(deny_listing(&e.sp("top/closed"), false));
    for p in [delete, moved] {
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
        assert!(p.reason.contains("could not look inside"), "{}", p.reason);
    }
    assert_eq!(fs::read_to_string(e.sp("top/closed/a.txt")).unwrap(), "a");
}

#[test]
fn an_unknown_tool_is_answered_with_the_names_of_the_servers_tools_too() {
    let e = Env::new();
    e.node.set_external_tools(vec![server_tool(false)]).unwrap();
    refused(&e, "mcp_db_query", json!({}), "mcp.db.query");
}

#[cfg(windows)]
#[test]
fn a_program_with_its_input_open_is_covered_by_no_rule() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    // Planned only: nothing is run.
    let args = |input: bool| {
        json!({"program": "cmd", "args": ["/c", "echo"], "cwd": e.p(""),
               "background": true, "input": input})
    };
    let open = plan1(&e, "proc.run", args(true));
    assert_eq!(open.verdict, Verdict::NeedsApproval, "{}", open.reason);
    assert!(open.run.is_none(), "{:?}", open.run);
    let closed = plan1(&e, "proc.run", args(false));
    assert!(closed.run.is_some(), "{}", closed.reason);
}

/// The data folder stays closed whatever way leads to it.
#[cfg(windows)]
#[test]
fn the_data_folder_is_closed_through_a_share_of_its_drive_too() {
    let e = Env::new();
    let plain = fwd(&e.data);
    let Some((letter, rest)) = plain.split_once(':') else {
        return;
    };
    let shared = format!("//localhost/{letter}${rest}");
    if fs::metadata(&shared).is_err() {
        skip("the administrative share is not reachable");
        return;
    }
    refused(
        &e,
        "fs.list",
        json!({"path": shared}),
        "Galamay's own data folder",
    );
}

#[test]
fn a_replace_over_a_folder_leaves_files_without_a_match_and_very_large_files() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/crlf.txt"), "one\r\ntwo\r\nend\r\n").unwrap();
    fs::write(e.sp("d/other.txt"), "nothing here\n").unwrap();
    let mut large = String::from("one\ntwo\n");
    large.push_str(&"x".repeat(11 * 1024 * 1024));
    fs::write(e.sp("d/large.txt"), &large).unwrap();
    for (args, expected) in [
        (
            json!({"old": "one\ntwo", "new": "1\n2"}),
            "1\r\n2\r\nend\r\n",
        ),
        (
            json!({"old": "e.d", "new": "fin", "regex": true}),
            "1\r\n2\r\nfin\r\n",
        ),
    ] {
        let mut args = args;
        args["path"] = json!(e.p("d"));
        let o = e.ok1("t", "fs.replace", args);
        assert!(!o.body.contains("other.txt"), "{}", o.body);
        assert_eq!(fs::read_to_string(e.sp("d/crlf.txt")).unwrap(), expected);
    }
    assert_eq!(fs::read(e.sp("d/large.txt")).unwrap().len(), large.len());
    assert_eq!(
        fs::read_to_string(e.sp("d/other.txt")).unwrap(),
        "nothing here\n"
    );
}

#[test]
fn an_edit_of_several_files_that_would_write_the_mask_is_refused() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    refused(
        &e,
        "fs.edit",
        json!({"files": [{"path": e.p("a.txt"),
            "edits": [{"old": "one", "new": "[masked by Galamay]"}]}]}),
        "masked",
    );
}

#[test]
fn a_patch_does_not_delete_a_file_that_changed_since_the_chat_read_it() {
    let e = Env::new();
    e.node
        .set_task_chat(
            "t",
            galamay_protocol::wire::ChatLabel {
                chat: "c1".into(),
                ..Default::default()
            },
        )
        .unwrap();
    fs::write(e.sp("a.txt"), "one\n").unwrap();
    e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
    fs::write(e.sp("a.txt"), "two\n").unwrap();
    refused(
        &e,
        "fs.patch",
        json!({"root": e.p(""), "patch": "--- a/a.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-two\n"}),
        "changed",
    );
    assert!(e.sp("a.txt").exists());
}

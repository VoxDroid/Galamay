//! Planning and journaling of `proc.run` (section 6, "Commands"). The node
//! never starts the program; the engine does, so these tests stop at the
//! journal.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_node::{Approval, Kind, RunEnd, StepStatus, Verdict};
use serde_json::json;

fn cmd(e: &Env, args: serde_json::Value) -> galamay_node::Request {
    let given: Vec<String> = serde_json::from_value(args).unwrap();
    let (program, args) = native("cmd", &given);
    req(
        "r",
        "proc.run",
        json!({"program": program, "args": args, "cwd": e.p("")}),
    )
}

#[test]
fn a_command_is_blocked_until_commands_are_on_and_galamay_is_not_elevated() {
    let e = Env::new();
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    assert!(p.reason.contains("Commands are off"), "{}", p.reason);

    e.node.set_commands(&e.p(""), true).unwrap();
    // The node does not know yet whether Galamay is elevated: refused.
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);

    e.node.set_elevated(false).unwrap();
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Run));
    assert!(!p.reversible);
    let c = p.command.as_ref().unwrap();
    let end = if cfg!(windows) { "cmd.exe" } else { "/sh" };
    assert!(
        c.program.to_ascii_lowercase().ends_with(end),
        "{}",
        c.program
    );
    assert!(c.line.contains("echo hi"), "{}", c.line);
    assert!(p.content.is_none());
    assert!(
        p.reason.contains("Commands are not limited"),
        "{}",
        p.reason
    );
}

#[test]
fn a_command_is_classed_before_it_is_shown_and_the_class_is_journaled() {
    use galamay_protocol::wire::CommandClass;
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let cases = [
        (json!(["/c", "echo hi"]), CommandClass::Safe, "Safe: "),
        (json!(["/c", "mkdir x"]), CommandClass::Caution, "Caution: "),
        (
            json!(["/c", "dir & rd /s /q x"]),
            CommandClass::Dangerous,
            "Dangerous: ",
        ),
    ];
    for (args, class, start) in cases {
        let r = cmd(&e, args.clone());
        let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        let c = p.command.as_ref().unwrap();
        assert_eq!(c.class, Some(class), "{args}");
        assert!(c.class_why.as_deref().is_some_and(|w| !w.is_empty()));
        assert!(p.reason.starts_with(start), "{}", p.reason);
        assert!(p.reason.contains("Commands are not limited"));
        assert_eq!(
            p.reason
                .contains("asks in every approval mode except Bypass"),
            class == CommandClass::Dangerous
        );
        // The preview as the engine sends it stays within the wire limits.
        assert!(c.class_why.as_ref().unwrap().chars().count() <= 200);
    }
    let r = cmd(&e, json!(["/c", "dir & rd /s /q x"]));
    e.plan("u", std::slice::from_ref(&r));
    e.node
        .execute_run("u", &r, &[Approval::allow_once("r")])
        .unwrap();
    let journal = e.node.journal("u").unwrap();
    assert_eq!(journal[0].class.as_deref(), Some("dangerous"));
}

#[cfg(windows)]
#[test]
fn a_plan_says_what_a_rule_of_the_allow_list_is_matched_on() {
    use galamay_node::allow::{CommandRule, RuleScope, offers};
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let rule = |program: &str, scope, args: &[&str]| CommandRule {
        id: "r1".into(),
        program: program.into(),
        scope,
        args: args.iter().map(|s| (*s).to_string()).collect(),
        added_at: 0,
    };
    // A program found through PATH by its bare name.
    let p = e.plan("t", &[cmd(&e, json!(["/c", "echo hi"]))]).remove(0);
    let f = p.run.as_ref().expect("a command plan has facts");
    assert!(f.by_name && !f.writable);
    assert_eq!(f.name, "cmd.exe");
    assert!(
        f.path.ends_with("/cmd.exe") && !f.path.contains('\\') && !f.path.starts_with("//?/"),
        "{}",
        f.path
    );
    assert_eq!(f.args, ["/c", "echo hi"]);
    assert!(rule("cmd", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    // Rules are stored in lower case; the store makes them so.
    assert!(!rule("CMD.EXE", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    assert!(rule("cmd.exe", RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    assert!(!rule("cmd", RuleScope::Exact, &["/c", "echo no"]).matches(f));
    // Only exact arguments for a shell, however the rule came to be.
    assert!(f.runs_code);
    assert!(!rule("cmd", RuleScope::Prefix, &["/c"]).matches(f));
    assert!(rule(&f.path, RuleScope::Exact, &["/c", "echo hi"]).matches(f));
    // The class of the command is the class in the preview.
    assert_eq!(Some(f.class), p.command.as_ref().unwrap().class);
    // cmd runs code: nothing is offered for it.
    assert_eq!(offers(f), Default::default());

    // A program the AI wrote into the working folder: given by a path, so
    // no name rule matches; it lies inside a read and write grant, so no
    // path rule matches either, and nothing is offered.
    let planted = std::env::var_os("ComSpec").unwrap();
    std::fs::copy(&planted, e.sp("helper.exe")).unwrap();
    let r = req(
        "r",
        "proc.run",
        json!({"program": "./helper.exe", "args": ["/c", "echo hi"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[r]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let f = p.run.as_ref().unwrap();
    assert!(!f.by_name && f.writable, "{f:?}");
    assert!(!rule("helper", RuleScope::Any, &[]).matches(f));
    assert!(!rule("helper.exe", RuleScope::Any, &[]).matches(f));
    assert!(!rule(&f.path, RuleScope::Any, &[]).matches(f));
    assert_eq!(offers(f), Default::default());
    // By a bare name it is not found at all: Galamay never looks in the
    // working folder.
    let r = req(
        "r",
        "proc.run",
        json!({"program": "helper", "args": [], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[r]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

#[test]
fn the_node_refuses_a_rule_decision_for_a_dangerous_command() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "dir & rd /s /q x"]));
    e.plan("t", std::slice::from_ref(&r));
    let a = Approval::by_rule("r", "auto", "r1", "cmd");
    let (outcome, start) = e.node.execute_run("t", &r, &[a]).unwrap();
    assert!(start.is_none());
    assert_eq!(
        outcome.status,
        galamay_node::Status::Error,
        "{}",
        outcome.body
    );
    assert!(outcome.body.contains("no rule"), "{}", outcome.body);
    // A caution command is let through and journaled as by the rule.
    let r = cmd(&e, json!(["/c", "mkdir x"]));
    e.plan("u", std::slice::from_ref(&r));
    let a = Approval::by_rule("r", "auto", "r1", "cmd.exe with any arguments");
    let (_, start) = e.node.execute_run("u", &r, &[a]).unwrap();
    assert!(start.is_some());
    let j = e.node.journal("u").unwrap();
    assert_eq!(
        j[0].allowed_by,
        Some(galamay_node::AllowedBy::Rule {
            rule: "r1".into(),
            text: "cmd.exe with any arguments".into()
        })
    );
}

#[cfg(windows)]
#[test]
fn a_batch_file_argument_cmd_would_read_as_its_own_is_refused() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    std::fs::write(e.sp("t.cmd"), "@echo %1\r\n").unwrap();
    let ok = req(
        "r",
        "proc.run",
        json!({"program": "./t.cmd", "args": ["plain"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[ok]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert!(p.command.unwrap().line.contains("cmd.exe"));
    let bad = req(
        "r",
        "proc.run",
        json!({"program": "./t.cmd", "args": ["a&calc"], "cwd": e.p("")}),
    );
    let p = e.plan("t", &[bad]).remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
}

#[test]
fn a_command_is_journaled_and_undo_reports_it_cannot_be_undone() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "echo hi"]));
    e.plan("t", std::slice::from_ref(&r));
    let (outcome, start) = e
        .node
        .execute_run("t", &r, &[Approval::allow_once("r")])
        .unwrap();
    let start = start.expect("the engine is told to start it");
    let step = outcome.step.unwrap();
    assert_eq!(start.step, step);
    e.node
        .run_started("t", step, 4242, Some("log".into()), false)
        .unwrap();
    e.node
        .run_ended(
            "t",
            step,
            RunEnd {
                state: "exited with code 0".into(),
                exit_code: Some(0),
                ran_ms: 10,
                stopped_by: None,
                left_running: false,
            },
        )
        .unwrap();
    let journal = e.node.journal("t").unwrap();
    assert_eq!(journal[0].status, StepStatus::Done);
    let report = e.node.undo("t", None).unwrap();
    assert_eq!(report.restored, 0);
    assert_eq!(report.failed.len(), 1);
    assert!(
        report.failed[0]
            .reason
            .contains("A command cannot be undone")
    );
}

#[test]
fn a_command_that_never_started_is_failed_by_recovery() {
    let e = Env::new();
    e.node.set_commands(&e.p(""), true).unwrap();
    e.node.set_elevated(false).unwrap();
    let r = cmd(&e, json!(["/c", "echo hi"]));
    e.plan("t", std::slice::from_ref(&r));
    let (_, start) = e
        .node
        .execute_run("t", &r, &[Approval::allow_once("r")])
        .unwrap();
    assert!(start.is_some());
    let (e, report) = e.reopen();
    assert!(!report.is_empty());
    let journal = e.node.journal("t").unwrap();
    assert_eq!(journal[0].status, StepStatus::Failed);
}

/// Links, names and the run permission on Linux and macOS.
#[cfg(unix)]
mod unix {
    use super::*;
    use galamay_node::allow::{CommandRule, RuleScope, offers};
    use galamay_protocol::wire::CommandClass;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn ready() -> Env {
        let e = Env::new();
        e.node.set_commands(&e.p(""), true).unwrap();
        e.node.set_elevated(false).unwrap();
        e
    }

    fn plan(e: &Env, program: &str, args: &[&str]) -> galamay_node::Planned {
        let r = req(
            "r",
            "proc.run",
            json!({"program": program, "args": args, "cwd": e.p("")}),
        );
        e.plan("t", &[r]).remove(0)
    }

    fn rule(program: &str, scope: RuleScope, args: &[&str]) -> CommandRule {
        CommandRule {
            id: "r1".into(),
            program: program.into(),
            scope,
            args: args.iter().map(|s| (*s).to_string()).collect(),
            added_at: 0,
        }
    }

    /// A folder outside the grant, for programs and links.
    fn outside(e: &Env) -> std::path::PathBuf {
        let d = e.base().join("tools");
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_plan_says_what_a_rule_is_matched_on() {
        let e = ready();
        let p = plan(&e, "sh", &["-c", "echo hi"]);
        let f = p.run.as_ref().unwrap();
        assert!(f.by_name && !f.writable && f.runs_code, "{f:?}");
        assert_eq!(f.name, "sh");
        assert!(f.path.starts_with('/') && f.path.ends_with("/sh"), "{f:?}");
        assert!(rule("sh", RuleScope::Exact, &["-c", "echo hi"]).matches(f));
        assert!(rule(&f.path, RuleScope::Exact, &["-c", "echo hi"]).matches(f));
        assert!(!rule("SH", RuleScope::Exact, &["-c", "echo hi"]).matches(f));
        // Only exact arguments for a shell, however the rule came to be.
        assert!(!rule("sh", RuleScope::Prefix, &["-c"]).matches(f));
        assert!(!rule("sh", RuleScope::Any, &[]).matches(f));
        assert_eq!(offers(f), Default::default());
        assert!(p.command.unwrap().line.ends_with("/sh -c 'echo hi'"));
    }

    #[test]
    fn a_program_the_ai_may_have_written_is_never_called_safe() {
        let e = ready();
        let own = std::path::PathBuf::from(e.p("ls"));
        std::fs::write(&own, "#!/bin/sh\necho no\n").unwrap();
        std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
        for args in [&["-la"][..], &["--version"]] {
            let p = plan(&e, own.to_str().unwrap(), args);
            let c = p.command.unwrap();
            assert_eq!(c.class, Some(CommandClass::Caution));
            assert!(c.class_why.unwrap().contains("you gave the AI to change"));
        }
    }

    #[test]
    fn a_link_is_judged_by_its_name_and_by_what_it_leads_to() {
        let e = ready();
        let d = outside(&e);
        symlink("/bin/rm", d.join("show")).unwrap();
        symlink("/bin/sh", d.join("lint")).unwrap();
        symlink("show", d.join("show-twice")).unwrap();
        for name in ["show", "show-twice"] {
            let p = plan(&e, d.join(name).to_str().unwrap(), &["-rf", "x"]);
            assert_eq!(
                p.command.unwrap().class,
                Some(CommandClass::Dangerous),
                "{name}"
            );
        }
        let p = plan(&e, d.join("lint").to_str().unwrap(), &["x"]);
        let f = p.run.as_ref().unwrap();
        assert!(f.runs_code, "{f:?}");
        assert!(!rule(&f.path, RuleScope::Any, &[]).matches(f));
        assert_eq!(offers(f), Default::default());
    }

    #[test]
    fn a_link_into_a_granted_folder_counts_as_writable() {
        let e = ready();
        let d = outside(&e);
        std::fs::copy("/bin/sh", e.sp("mine")).unwrap();
        symlink(e.sp("mine"), d.join("tool")).unwrap();
        // Also when the granted folder is only a step on the way.
        symlink("/bin/hostname", e.sp("step")).unwrap();
        symlink(e.sp("step"), d.join("by-step")).unwrap();
        for name in ["tool", "by-step"] {
            let p = plan(&e, d.join(name).to_str().unwrap(), &[]);
            let f = p.run.as_ref().unwrap_or_else(|| panic!("{name}: {p:?}"));
            assert!(f.writable, "{name}");
            assert!(!rule(&f.path, RuleScope::Any, &[]).matches(f), "{name}");
            assert!(!rule(&f.path, RuleScope::Exact, &[]).matches(f), "{name}");
        }
    }

    #[test]
    fn programs_with_other_rights_are_refused_also_through_a_link() {
        let e = ready();
        let d = outside(&e);
        for name in ["sudo", "su", "pkexec", "doas", "run0"] {
            std::fs::copy("/bin/sh", d.join(name)).unwrap();
            let p = plan(&e, d.join(name).to_str().unwrap(), &["id"]);
            assert_eq!(p.verdict, Verdict::Blocked, "{name}");
            assert!(p.reason.contains("other rights"), "{}", p.reason);
        }
        symlink(d.join("sudo"), d.join("helper")).unwrap();
        let p = plan(&e, d.join("helper").to_str().unwrap(), &["id"]);
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    }

    #[test]
    fn a_file_that_is_not_marked_as_a_program_is_refused() {
        let e = ready();
        std::fs::write(e.sp("run.sh"), "#!/bin/sh\necho hi\n").unwrap();
        let p = plan(&e, "./run.sh", &[]);
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
        assert!(p.reason.contains("not marked as a program"), "{}", p.reason);
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(e.sp("run.sh"), mode).unwrap();
        let p = plan(&e, "./run.sh", &[]);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        // By its bare name it is not found: never the working folder.
        let p = plan(&e, "run.sh", &[]);
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
    }
}

/// Where a command may run and which program is taken, on Windows.
#[cfg(windows)]
mod windows_only {
    use super::*;
    use galamay_node::{CallContext, Planned};
    use galamay_protocol::wire::{AtLimit, CommandClass, MAX_COMMAND_LINE_CHARS};
    use std::path::{Path, PathBuf};

    fn ready() -> Env {
        let e = Env::new();
        e.node.set_commands(&e.p(""), true).unwrap();
        e.node.set_elevated(false).unwrap();
        e
    }

    fn run(e: &Env, args: serde_json::Value) -> Planned {
        e.plan("t", &[req("r", "proc.run", args)]).remove(0)
    }

    fn start(e: &Env, program: &str, args: &[&str]) -> Planned {
        run(e, json!({"program": program, "args": args, "cwd": e.p("")}))
    }

    #[track_caller]
    fn refused(p: &Planned, words: &str) {
        assert_eq!(p.verdict, Verdict::Blocked, "{}", p.reason);
        assert!(p.reason.contains(words), "{words}: {}", p.reason);
    }

    /// Any program will do as the content: nothing is ever started.
    fn program_at(at: &Path) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::copy(std::env::var_os("ComSpec").unwrap(), at).unwrap();
    }

    fn slashed(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "/")
    }

    #[test]
    fn only_a_program_file_that_may_be_run_is_planned() {
        let e = ready();
        std::fs::write(e.sp("notes.txt"), "x").unwrap();
        std::fs::create_dir(e.sp("folder.exe")).unwrap();
        program_at(&e.sp("sudo.exe"));
        program_at(&e.sp(".ssh/tool.exe"));
        refused(&start(&e, "./notes.txt", &[]), "must end in .exe");
        refused(&start(&e, "./folder.exe", &[]), "is not a file");
        refused(&start(&e, "./sudo.exe", &[]), "with other rights");
        refused(&start(&e, "./.ssh/tool.exe", &[]), "is protected");
        refused(&start(&e, "./missing.exe", &[]), "does not exist");
        refused(&start(&e, r"\\.\NUL", &[]), "does not exist");
        refused(&start(&e, "./notes.txt/x.exe", &[]), "does not exist");

        let kept = e.data.join("helper.exe");
        program_at(&kept);
        refused(
            &start(&e, &slashed(&kept), &[]),
            "Galamay's own data folder",
        );

        let own = std::env::current_exe().unwrap();
        refused(
            &start(&e, &slashed(&own), &[]),
            "may not run Galamay itself",
        );

        refused(
            &run(&e, json!({"program": "cmd", "cwd": e.p("notes.txt")})),
            "is not a folder",
        );
        refused(
            &run(&e, json!({"program": "cmd", "cwd": e.p("gone")})),
            "does not exist",
        );
    }

    #[test]
    fn a_line_too_long_to_take_or_to_show_is_refused() {
        let e = ready();
        let long = "x".repeat(MAX_COMMAND_LINE_CHARS / 90);
        let args = vec![long.as_str(); 100];
        refused(&start(&e, "cmd", &args), "characters long");
        // Few units for Windows, many once each mark is written out.
        let marks = "\u{202E}".repeat(2_000);
        refused(&start(&e, "cmd", &[&marks]), "shown escaped");
    }

    #[test]
    fn a_program_whose_path_is_too_long_to_show_is_refused() {
        let e = ready();
        let mut deep = e.sp("d");
        for _ in 0..6 {
            deep.push("n".repeat(200));
        }
        program_at(&deep.join("deep.exe"));
        // A short name of a program in a deep folder: the whole path is
        // what has to be shown.
        let p = run(&e, json!({"program": "./deep.exe", "cwd": slashed(&deep)}));
        refused(&p, "path is too long to show");
        // The same for typing into one that is running.
        let p = typed(&e, &deep.join("deep.exe"), "", "x");
        refused(&p, "path is too long to show");
    }

    #[test]
    fn an_empty_argument_reaches_a_batch_file_as_one() {
        let e = ready();
        std::fs::write(e.sp("t.cmd"), "@echo %1\r\n").unwrap();
        let p = start(&e, "./t.cmd", &["", "b"]);
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
        let line = p.command.unwrap().line;
        assert!(line.ends_with(r#"t.cmd" "" b""#), "{line}");
    }

    #[test]
    fn the_preview_says_whether_the_command_is_stopped_at_the_end_of_its_wait() {
        let e = ready();
        for (at_limit, want) in [
            (json!({"program": "cmd"}), AtLimit::Background),
            (json!({"program": "cmd", "at_limit": "stop"}), AtLimit::Stop),
        ] {
            let mut args = at_limit;
            args["cwd"] = json!(e.p(""));
            let p = run(&e, args);
            assert_eq!(p.command.unwrap().at_limit, want, "{}", p.reason);
        }
    }

    #[test]
    fn a_program_the_ai_may_have_written_is_never_called_safe() {
        let e = ready();
        program_at(&e.sp("ls.exe"));
        let c = start(&e, "./ls.exe", &[]).command.unwrap();
        assert_eq!(c.class, Some(CommandClass::Caution));
        let why = c.class_why.unwrap();
        assert!(why.contains("folder you gave the AI"), "{why}");
        // The same name outside the granted folders is what it says.
        let far = e.outside.join("ls.exe");
        program_at(&far);
        let c = start(&e, &slashed(&far), &[]).command.unwrap();
        assert_eq!(c.class, Some(CommandClass::Safe));
    }

    /// Plans `proc.write` into a process of `program`, after `pending`.
    fn typed(e: &Env, program: &Path, pending: &str, text: &str) -> Planned {
        let mut r = req(
            "r",
            "proc.write",
            json!({"id": "p1", "text": text, "enter": true}),
        );
        r.context = Some(CallContext::Input {
            instance: 1,
            program: program.to_path_buf(),
            args: Vec::new(),
            cwd: PathBuf::from(e.p("")),
            pending: pending.to_string(),
        });
        e.plan("t", &[r]).remove(0)
    }

    #[test]
    fn typing_into_a_program_needs_commands_on_and_a_line_that_can_be_shown() {
        let e = ready();
        let program = Path::new(r"C:\Tools\sh.exe");
        let p = typed(&e, program, "", "ls");
        assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);

        let marks = "\u{202E}".repeat(2_000);
        refused(&typed(&e, program, "", &marks), "shown escaped");
        refused(&typed(&e, program, &marks, "x"), "without Enter");

        e.node.set_elevated(true).unwrap();
        refused(&typed(&e, program, "", "ls"), "administrator rights");
        e.node.set_elevated(false).unwrap();
        e.node.set_commands(&e.p(""), false).unwrap();
        refused(&typed(&e, program, "", "ls"), "no longer on");
    }

    const IN_CHILD: &str = "GALAMAY_TEST_PATH_CHILD";

    /// Runs the test `name` of this file again in a process of its own, with
    /// `PATH` as given and no `PATHEXT`: the tests beside it keep theirs.
    fn again_with_path(name: &str, path: std::ffi::OsString) {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture"])
            .env(IN_CHILD, "1")
            .env("PATH", path)
            .env_remove("PATHEXT")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{text}");
        assert!(text.contains("1 passed"), "{text}");
    }

    #[test]
    fn a_bare_name_is_looked_for_only_where_the_ai_cannot_put_it() {
        const NAME: &str = "a_bare_name_is_looked_for_only_where_the_ai_cannot_put_it";
        if std::env::var_os(IN_CHILD).is_some() {
            let planted = std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .find(|p| p.ends_with("planted"))
                .unwrap();
            let e = ready();
            e.node
                .add_scope(&slashed(&planted), galamay_node::Access::ReadWrite)
                .unwrap();
            // Not the one in the folder the AI may write to, which comes
            // first on PATH.
            let found = e.node.find_program("tool").unwrap().unwrap();
            assert!(found.ends_with("tool.cmd"), "{found}");
            assert!(found.contains("outside"), "{found}");
            // Nothing is taken from Galamay's own folder.
            let own = std::env::current_exe().unwrap();
            let own = own.file_name().unwrap().to_str().unwrap();
            assert_eq!(e.node.find_program(own).unwrap(), None);
            refused(&start(&e, "galamay-absent", &[]), "No program named");
            return;
        }
        let tmp = tempfile::Builder::new()
            .prefix("galamay-test-")
            .tempdir()
            .unwrap();
        let folders = ["planted", "outside"].map(|n| tmp.path().join(n));
        for f in &folders {
            std::fs::create_dir(f).unwrap();
            std::fs::write(f.join("tool.cmd"), "@echo off\r\n").unwrap();
        }
        let own = std::env::current_exe().unwrap();
        let [planted, outside] = folders;
        let path = std::env::join_paths([
            PathBuf::new(),
            PathBuf::from("relative"),
            tmp.path().join("gone"),
            own.parent().unwrap().to_path_buf(),
            planted,
            outside,
        ])
        .unwrap();
        again_with_path(&format!("windows_only::{NAME}"), path);
    }

    #[test]
    fn a_git_tool_says_that_git_was_not_found() {
        if std::env::var_os(IN_CHILD).is_some() {
            let e = git_env();
            let p = e
                .plan(
                    "t",
                    &[req(
                        "r",
                        "git.commit",
                        json!({"paths": [e.p("a.txt")], "message": "x"}),
                    )],
                )
                .remove(0);
            refused(&p, "Git was not found");
            return;
        }
        let tmp = tempfile::Builder::new()
            .prefix("galamay-test-")
            .tempdir()
            .unwrap();
        again_with_path(
            "windows_only::a_git_tool_says_that_git_was_not_found",
            tmp.path().as_os_str().to_owned(),
        );
    }
}

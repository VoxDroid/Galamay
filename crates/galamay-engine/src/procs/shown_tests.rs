//! How a process is shown to people: its state, how it ended, what it is
//! called and which ends are news. Entries are put in by hand, so no program
//! is started.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::rest_tests::{Rig, ended, proc, rig};
use super::*;

/// The notices the engine gave so far.
fn notices(r: &mut Rig) -> Vec<(String, String)> {
    std::iter::from_fn(|| r.events.try_recv().ok())
        .filter_map(|e| match e {
            EngineEvent::ProcessNotice { id, name, what } => {
                assert!(what.starts_with(&name), "{what}");
                Some((id, what))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn how_a_process_ended_is_said_plainly_to_the_window_and_the_extension() {
    let r = rig();
    r.put(proc(1, "c"));
    r.put(ended(2, "c", Some(0)));
    r.put(ended(3, "c", Some(1)));
    // Ended by a signal: no exit code, and nobody stopped it.
    r.put(ended(4, "c", None));
    r.put(Proc {
        stop_by: Some(StopBy::Ai),
        ..ended(5, "c", None)
    });
    r.put(Proc {
        stop_by: Some(StopBy::User),
        ..ended(6, "c", None)
    });
    r.put(Proc {
        stop_by: Some(StopBy::Limit),
        ..ended(7, "c", None)
    });
    r.put(Proc {
        stop_by: Some(StopBy::TooMuch),
        ..ended(8, "c", None)
    });
    r.put(Proc {
        could_not_start: Some("no".into()),
        ..proc(9, "c")
    });
    let want = [
        ("p1", None, "running"),
        ("p2", Some(ProcessEnd::Ok), "exited with code 0"),
        ("p3", Some(ProcessEnd::Failed), "exited with code 1"),
        ("p4", Some(ProcessEnd::Failed), "ended"),
        ("p5", Some(ProcessEnd::Stopped), "stopped by the AI"),
        ("p6", Some(ProcessEnd::Stopped), "stopped by you"),
        ("p7", Some(ProcessEnd::Stopped), "stopped at its time limit"),
        ("p8", Some(ProcessEnd::Failed), "stopped: too much output"),
        ("p9", Some(ProcessEnd::Failed), "could not start: no"),
    ];
    let listed = r.procs.list();
    let entries = r.procs.entries("c");
    for (id, how, state) in want {
        let info = listed.iter().find(|p| p.id == id).unwrap();
        assert_eq!((info.ended, info.state.as_str()), (how, state), "{id}");
        let entry = entries.iter().find(|p| p.id == id).unwrap();
        assert_eq!((entry.ended, entry.state.as_str()), (how, state), "{id}");
    }
}

#[test]
fn a_process_of_an_earlier_run_that_may_still_run_has_not_ended() {
    let r = rig();
    for (state, may_run) in [
        ("ended when Galamay stopped", false),
        (
            "left running when Galamay quit; Galamay can no longer stop it",
            true,
        ),
        (
            "Galamay stopped while it ran; it may still be running, and Galamay can no longer stop it",
            true,
        ),
    ] {
        r.procs.lock().earlier.push(OpenRun {
            task: "t".into(),
            step: 1,
            line: "tool".into(),
            cwd: "C:/".into(),
            pid: None,
            log: None,
            may_run,
            state: state.into(),
            started_at: 0,
        });
    }
    let listed: Vec<(Option<ProcessEnd>, bool)> = r
        .procs
        .list()
        .iter()
        .map(|p| (p.ended, p.detached))
        .collect();
    assert_eq!(
        listed,
        [
            (Some(ProcessEnd::Stopped), false),
            (None, true),
            (None, true)
        ]
    );
}

#[test]
fn a_line_of_a_terminal_is_called_by_the_line_and_not_by_the_shells_flags() {
    let r = rig();
    let line = " npm run dev\n";
    r.put(Proc {
        program: PathBuf::from("pwsh.exe"),
        args: vec!["-NoProfile".into(), "-Command".into(), line.into()],
        line: "pwsh.exe -NoProfile -Command npm run dev".into(),
        typed: Some(line.into()),
        ..proc(1, "c")
    });
    assert_eq!(r.procs.entries("c")[0].command, "npm run dev");
    assert_eq!(r.procs.list()[0].line, line);
    // A program keeps its file name and arguments.
    r.put(proc(2, "d"));
    assert_eq!(r.procs.entries("d")[0].command, "tool one");
    assert_eq!(r.procs.list()[1].line, "tool one");
}

#[test]
fn a_notification_names_a_process_by_its_program_and_the_command_of_a_tool() {
    let name = |typed: &str| {
        Proc {
            typed: Some(typed.into()),
            ..proc(1, "c")
        }
        .news_name()
    };
    assert_eq!(name("npm run dev"), "npm run dev (p1)");
    assert_eq!(name("NPM.cmd run dev now"), "NPM.cmd run dev (p1)");
    assert_eq!(name("cargo test -p node"), "cargo test (p1)");
    assert_eq!(name("node server.js --port 80"), "node server.js (p1)");
    assert_eq!(name("docker compose up web"), "docker compose (p1)");
    assert_eq!(name("npm run"), "npm run (p1)");
    assert_eq!(name("make"), "make (p1)");
    assert_eq!(name("cargo --version"), "cargo (p1)");
    // A `cd` before the command does not name it.
    for typed in [
        "cd frontend && npm run dev",
        "cd frontend; npm run dev",
        "CD frontend\npushd web\r\nnpm run dev",
        "Set-Location app && npm run dev",
    ] {
        assert_eq!(name(typed), "npm run dev (p1)", "{typed:?}");
    }
    // After any other program a word may be anything, a password too.
    assert_eq!(name("login admin hunter2"), "login (p1)");
    assert_eq!(name("sshpass hunter2 ssh host"), "sshpass (p1)");
    assert_eq!(name("deploy --token abc"), "deploy (p1)");
    assert_eq!(name("curl https://user:pass@host"), "curl (p1)");
    assert_eq!(name("echo hi\nsecret"), "echo (p1)");
    // After a tool, a word with a digit, an option and a path are left out.
    assert_eq!(name("docker hunter2"), "docker (p1)");
    assert_eq!(name("npm run hunter2"), "npm run (p1)");
    assert_eq!(name("python C:\\Users\\x\\a.py"), "python (p1)");
    // A key in the shape the masking knows, and a word too long to be a name.
    assert_eq!(name("node AKIAIOSFODNN7EXAMPLE"), "node (p1)");
    assert_eq!(name(&format!("git {}", "y".repeat(25))), "git (p1)");
    // Nothing plain to say: the id alone.
    for typed in ["API_KEY=1 node", "./run.sh", "", "$env:A", "cd frontend"] {
        assert_eq!(name(typed), "p1", "{typed:?}");
    }
    // A program is named without the folder and the ending of its file.
    let by_program = Proc {
        program: std::env::temp_dir().join("node.exe"),
        args: vec!["server.js".into()],
        ..proc(2, "c")
    };
    assert_eq!(by_program.news_name(), "node server.js (p2)");
}

#[test]
fn only_a_background_program_that_failed_is_news() {
    let mut r = rig();
    for n in 1..=4 {
        r.put(proc(n, "c"));
    }
    r.put(Proc {
        background: false,
        ..proc(5, "c")
    });
    r.put(Proc {
        stop_by: Some(StopBy::Limit),
        ..proc(6, "c")
    });
    r.put(Proc {
        stop_by: Some(StopBy::User),
        ..proc(7, "c")
    });
    // It ended well, was waited for, was stopped: nothing to say.
    r.procs.finish(1, Some(0));
    r.procs.finish(5, Some(1));
    r.procs.finish(6, None);
    r.procs.finish(7, None);
    assert_eq!(notices(&mut r), []);
    r.procs.finish(2, Some(3));
    r.procs.finish(3, None);
    assert_eq!(
        notices(&mut r),
        [
            (
                "p2".to_string(),
                "tool (p2) exited with code 3.".to_string()
            ),
            ("p3".to_string(), "tool (p3) ended.".to_string()),
        ]
    );
}

#[test]
fn a_stop_from_the_side_panel_reaches_only_a_running_process_of_that_chat() {
    let r = rig();
    let (control, mut told) = tokio::sync::mpsc::unbounded_channel();
    r.put(Proc {
        control: Some(control),
        ..proc(1, "c")
    });
    r.put(ended(2, "c", Some(0)));
    for (id, chat) in [("p1", "other"), ("p2", "c"), ("p9", "c")] {
        assert_eq!(
            r.procs.stop_in_chat(id, chat),
            Err(format!("No running process {id} in this chat."))
        );
    }
    assert!(told.try_recv().is_err());
    assert_eq!(r.procs.stop_in_chat("p1", "c"), Ok(()));
    assert_eq!(told.try_recv(), Ok(Control::Kill));
    assert_eq!(r.procs.lock().procs[&1].stop_by, Some(StopBy::User));
}

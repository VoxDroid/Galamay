//! The list's rules, matching, what a hook is given and how one is run.

#![allow(clippy::unwrap_used)]

use std::fs;

use galamay_node::Access;
use galamay_protocol::CallId;
use serde_json::json;

use super::*;

const SECRET: &str = "AKIAIOSFODNN7EXAMPLE";

fn hook(name: &str, program: &str) -> SavedHook {
    SavedHook {
        name: name.into(),
        when: HookWhen::Before,
        tools: vec!["fs.write".into()],
        folder: None,
        program: program.into(),
        args: Vec::new(),
        timeout_secs: DEFAULT_TIMEOUT_SECS,
        enabled: true,
    }
}

fn shell() -> String {
    if cfg!(windows) {
        format!(
            "{}\\System32\\cmd.exe",
            std::env::var("SystemRoot").unwrap()
        )
    } else {
        "/bin/sh".into()
    }
}

/// A hook that runs a script written to `dir`, in this system's shell.
fn script(dir: &Path, name: &str, windows: &str, unix: &str) -> SavedHook {
    let file = dir.join(format!(
        "{name}.{}",
        if cfg!(windows) { "cmd" } else { "sh" }
    ));
    let body = if cfg!(windows) {
        format!("@echo off\r\n{}\r\n", windows.replace('\n', "\r\n"))
    } else {
        format!("{unix}\n")
    };
    fs::write(&file, body).unwrap();
    let mut h = hook(name, &shell());
    if cfg!(windows) {
        h.args = vec!["/d".into(), "/c".into()];
    }
    h.args.push(file.to_string_lossy().into_owned());
    h
}

async fn run(h: &SavedHook, input: &[u8]) -> Ran {
    run_one(h, input.to_vec(), &[], &Stops::default()).await
}

fn scope(path: &Path, access: Access) -> Scope {
    Scope {
        path: path.to_string_lossy().replace('\\', "/"),
        access,
        added_at: 0,
        commands: false,
    }
}

#[test]
fn a_pattern_is_a_name_or_a_start_with_a_star() {
    assert!(pattern_matches("fs.write", "fs.write"));
    assert!(!pattern_matches("fs.write", "fs.writes"));
    assert!(pattern_matches("fs.*", "fs.delete"));
    assert!(!pattern_matches("fs.*", "proc.run"));
    assert!(pattern_matches("*", "mcp.blender.render"));
}

#[test]
fn a_restart_a_line_in_a_terminal_and_typed_text_count_as_runs() {
    for pattern in ["proc.run", "proc.ru*", "proc.*"] {
        let h = SavedHook {
            tools: vec![pattern.into()],
            ..hook("a", "/x")
        };
        for tool in ["proc.run", "proc.restart", "proc.shell", "proc.write"] {
            assert!(h.is_for(&names_of(tool)), "{pattern} {tool}");
        }
        assert!(!h.is_for(&names_of("fs.write")), "{pattern}");
    }
}

fn file_call(args: serde_json::Value) -> Call {
    Call {
        id: CallId::new("c").unwrap(),
        tool: "fs.write".into(),
        args: args.as_object().unwrap().clone(),
    }
}

#[test]
fn a_folder_limits_a_hook_to_calls_that_touch_it() {
    let h = SavedHook {
        folder: Some("/work/private".into()),
        ..hook("a", "/x")
    };
    let hit = |args: serde_json::Value| h.matches(&["fs.write"], &paths_of(None, &file_call(args)));
    for inside in [
        json!({"path": "/work/private/x.txt"}),
        json!({"path": "/work/private"}),
        // A folder that holds it: what is done there is done to it.
        json!({"path": "/work"}),
        json!({"path": "/"}),
        json!({"from": "/other/x", "to": "/work/private/x"}),
        json!({"paths": ["/other/x", "/work"], "to": "/other/a.zip"}),
        json!({"path": "/work/other/../private/x"}),
    ] {
        assert!(hit(inside.clone()), "{inside}");
    }
    for out in [
        json!({"path": "/work/privateer/x"}),
        json!({"path": "/work/other"}),
        json!({"path": "server/tool"}),
        json!({"path": ""}),
        json!({"text": "/work/private"}),
    ] {
        assert!(!hit(out.clone()), "{out}");
    }
    // The folder of the document: the innermost grant of the first place.
    let scopes = [
        scope(Path::new("/work"), Access::ReadWrite),
        scope(Path::new("/work/private"), Access::ReadWrite),
    ];
    let folder = folder_of(&scopes, &["/work/private/x".into()]);
    assert_eq!(folder.as_deref(), Some("/work/private"));
    assert_eq!(folder_of(&scopes, &["/other".into()]), None);
}

#[test]
fn a_path_is_compared_in_one_form() {
    assert_eq!(norm(r"\\?\UNC\srv\share\a"), norm(r"\\srv\share\a"));
    assert_eq!(norm(r"\\?\unc\srv\share\"), norm("//srv/share"));
    assert_ne!(norm(r"\\srv\share"), norm("/srv/share"));
    assert_eq!(norm(r"\\?\C:\a\.\b\..\c\"), norm("C:/a/c"));
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(norm("C:/Work/Private"), norm("c:/work/private"));
    } else {
        assert_ne!(norm("/Work"), norm("/work"));
    }
}

#[test]
fn the_rules_of_the_list() {
    let ok = hook("a", &shell());
    assert_eq!(check(std::slice::from_ref(&ok)), Ok(()));
    let bad = |h: SavedHook| check(&[h]).unwrap_err();
    assert!(
        bad(SavedHook {
            program: "cargo".into(),
            ..ok.clone()
        })
        .contains("full path")
    );
    for name in ["", "Has Space", "UPPER", &"x".repeat(33)] {
        assert!(
            bad(SavedHook {
                name: name.into(),
                ..ok.clone()
            })
            .contains("name"),
            "{name}"
        );
    }
    for t in [0, MAX_TIMEOUT_SECS + 1] {
        assert!(
            bad(SavedHook {
                timeout_secs: t,
                ..ok.clone()
            })
            .contains("time limit")
        );
    }
    assert!(
        bad(SavedHook {
            tools: Vec::new(),
            ..ok.clone()
        })
        .contains("tools")
    );
    assert!(
        bad(SavedHook {
            tools: vec!["fs.*.x".into()],
            ..ok.clone()
        })
        .contains("not a tool name")
    );
    assert!(
        bad(SavedHook {
            args: vec!["two\nlines".into()],
            ..ok.clone()
        })
        .contains("argument")
    );
    assert!(
        check(&[ok.clone(), ok.clone()])
            .unwrap_err()
            .contains("two hooks")
    );
    let many: Vec<_> = (0..=MAX_HOOKS)
        .map(|i| hook(&format!("h{i}"), &shell()))
        .collect();
    assert!(check(&many).unwrap_err().contains("at most"));
}

#[test]
fn a_hook_is_saved_only_when_it_can_run_out_of_the_ais_reach() {
    let tools = tempfile::tempdir().unwrap();
    let granted_dir = tempfile::tempdir().unwrap();
    let read_only = tempfile::tempdir().unwrap();
    let file = |d: &Path, n: &str| {
        let p = d.join(n);
        fs::write(&p, "x").unwrap();
        p.to_string_lossy().into_owned()
    };
    let outside = file(tools.path(), "hook");
    let inside = file(granted_dir.path(), "hook");
    let readable = file(read_only.path(), "hook");
    let scopes = [
        scope(
            &fs::canonicalize(granted_dir.path()).unwrap(),
            Access::ReadWrite,
        ),
        scope(&fs::canonicalize(read_only.path()).unwrap(), Access::Read),
    ];
    let save = |h: SavedHook| save_problem(&[], &[h], &scopes);
    assert_eq!(save(hook("a", &outside)), None);
    assert_eq!(save(hook("a", &readable)), None);
    let why = save(hook("a", &inside)).unwrap();
    assert!(why.contains("may write to"), "{why}");
    let missing = tools.path().join("none").to_string_lossy().into_owned();
    assert!(
        save(hook("a", &missing))
            .unwrap()
            .contains("does not exist")
    );
    let folder = tools.path().to_string_lossy().into_owned();
    assert!(save(hook("a", &folder)).unwrap().contains("not a file"));
    // A script the AI could rewrite, also behind an option's `=`.
    let folder_in = granted_dir.path().to_string_lossy().into_owned();
    let not_there = granted_dir
        .path()
        .join("later")
        .to_string_lossy()
        .into_owned();
    let deeper = tools
        .path()
        .join("..")
        .join(granted_dir.path().file_name().unwrap())
        .join("new")
        .join("x")
        .to_string_lossy()
        .into_owned();
    for arg in [
        inside.clone(),
        format!("--require={inside}"),
        // A folder, a name without an ending, and what is not there yet.
        folder_in.clone(),
        not_there.clone(),
        format!("--out={not_there}"),
        format!("-Dlib.path={folder_in}"),
        deeper,
    ] {
        let h = SavedHook {
            args: vec![arg],
            ..hook("a", &outside)
        };
        assert!(save(h).unwrap().contains("in its arguments"));
    }
    let elsewhere = SavedHook {
        folder: Some(folder),
        ..hook("a", &outside)
    };
    assert!(
        save(elsewhere)
            .unwrap()
            .contains("not one you gave access to")
    );
    let tool = |t: &str| {
        save(SavedHook {
            tools: vec![t.into()],
            ..hook("a", &outside)
        })
    };
    for good in [
        "*",
        "fs.*",
        "fs.write",
        "proc.run",
        "mcp.*",
        "mcp.blender.render",
        "screen.capture",
        "web.fetch",
        "http.request",
    ] {
        assert_eq!(tool(good), None, "{good}");
    }
    assert!(tool("fs.wirte").unwrap().contains("no tool called"));
    assert!(tool("file.*").unwrap().contains("starts with"));
    assert!(tool("my.deploy").unwrap().contains("proc.run"));
    for own in [
        "galamay.help",
        "todo.write",
        "plan.*",
        "fs.watch",
        "chat.list",
        "chat.answer",
    ] {
        assert!(tool(own).is_some(), "{own}");
    }
}

#[test]
fn a_hook_that_broke_does_not_stand_in_the_way_of_other_changes() {
    let tools = tempfile::tempdir().unwrap();
    let program = tools.path().join("hook");
    fs::write(&program, "x").unwrap();
    let gone = hook("gone", &tools.path().join("none").to_string_lossy());
    let other = hook("other", &program.to_string_lossy());
    let old = [gone.clone()];
    // Left as it is, and switched off: saved.
    assert_eq!(save_problem(&old, &[gone.clone(), other], &[]), None);
    let off = SavedHook {
        enabled: false,
        ..gone.clone()
    };
    assert_eq!(save_problem(&old, std::slice::from_ref(&off), &[]), None);
    // Switched on again: looked at.
    assert!(save_problem(&[off], &old, &[]).is_some());
}

#[test]
fn what_lets_more_run_is_told_from_what_does_not() {
    let a = hook("a", "/x");
    let off = SavedHook {
        enabled: false,
        ..a.clone()
    };
    let after = SavedHook {
        when: HookWhen::After,
        ..hook("b", "/x")
    };
    let loosens = |old: &[SavedHook], new: &[SavedHook]| changes(old, new).1;
    assert!(loosens(&[], std::slice::from_ref(&a)));
    assert!(!loosens(&[], std::slice::from_ref(&off)));
    // Taking a guard away lets more run.
    assert!(loosens(
        std::slice::from_ref(&a),
        std::slice::from_ref(&off)
    ));
    assert!(loosens(std::slice::from_ref(&a), &[]));
    assert!(!loosens(std::slice::from_ref(&after), &[]));
    let (lines, _) = changes(&[a.clone(), after.clone()], &[after, a]);
    assert_eq!(lines, ["The order of the hooks was changed."]);
}

#[test]
fn the_list_is_kept_and_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let (store, warning) = Hooks::open(dir.path());
    assert!(warning.is_none() && store.list().is_empty() && store.lost().is_none());
    let list = vec![
        hook("b", &shell()),
        SavedHook {
            folder: Some("/work".into()),
            when: HookWhen::After,
            args: vec!["a b".into(), "{path}".into()],
            enabled: false,
            ..hook("a", &shell())
        },
    ];
    store.set(list.clone()).unwrap();
    assert_eq!(Hooks::open(dir.path()).0.list(), list);
    // Left out, a hook is off.
    fs::write(
        dir.path().join(HOOKS_FILE),
        json!([{"name": "a", "when": "before", "tools": ["*"], "program": shell()}]).to_string(),
    )
    .unwrap();
    let read = Hooks::open(dir.path()).0.list();
    assert!(!read[0].enabled);
    assert_eq!(read[0].timeout_secs, DEFAULT_TIMEOUT_SECS);
}

#[test]
fn a_list_that_cannot_be_read_is_lost_until_one_is_saved() {
    let unknown =
        json!([{"name": "a", "when": "before", "tools": ["*"], "program": shell(), "new": 1}]);
    for damaged in ["not a list".to_owned(), unknown.to_string()] {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(HOOKS_FILE);
        fs::write(&file, &damaged).unwrap();
        let (store, warning) = Hooks::open(dir.path());
        assert!(warning.unwrap().contains("Nothing the AI asks for is run"));
        assert!(store.list().is_empty());
        assert!(store.lost().unwrap().ends_with(HOOKS_FILE));
        let runner = HookRunner::new(store.clone());
        assert!(runner.may_refuse());
        store.set(Vec::new()).unwrap();
        assert!(store.lost().is_none() && !runner.may_refuse());
        assert!(Hooks::open(dir.path()).0.lost().is_none());
        // Only the file put aside is left: lost again, also after a restart.
        fs::remove_file(&file).unwrap();
        let (store, warning) = Hooks::open(dir.path());
        assert!(warning.unwrap().contains("hooks.damaged.json"));
        assert!(store.lost().unwrap().ends_with("hooks.damaged.json"));
        store.set(Vec::new()).unwrap();
        assert!(Hooks::open(dir.path()).0.lost().is_none());
    }
}

fn batch(scopes: Option<Vec<Scope>>) -> Batch {
    Batch {
        site: "Gemini".into(),
        scopes,
        calls: HashMap::new(),
        stop: Arc::default(),
        call_stops: HashMap::new(),
        still_allowed: Box::new(|_, _| None),
    }
}

#[test]
fn a_call_is_refused_when_the_hooks_cannot_look_at_it() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Hooks::open(dir.path());
    store.set(vec![hook("guard", &shell())]).unwrap();
    let runner = HookRunner::new(store);
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    // The granted folders could not be read.
    runner.begin("t", batch(None));
    assert!(runner.wants("t", &request));
    let answer = runner.before("t", &request, &CallPlace::default());
    assert!(
        answer
            .refusal
            .unwrap()
            .contains("granted folders could not be read"),
        "{:?}",
        answer.notes
    );
    // A call no hook is for goes on.
    let other = Request::new("c", "fs.read", json!({"path": "/work/a"}));
    assert!(!runner.wants("t", &other));
    assert_eq!(
        runner.before("t", &other, &CallPlace::default()),
        BeforeAnswer::default()
    );
    // And a call that was stopped is halted.
    let stopped = batch(Some(Vec::new()));
    stopped.stop.store(true, Ordering::SeqCst);
    runner.begin("t", stopped);
    assert_eq!(runner.halted("t", &request).as_deref(), Some(STOPPED));
}

#[test]
fn a_hook_is_given_the_arguments_whole_and_a_capped_masked_result() {
    let text = format!("key {SECRET} {}", "x".repeat(200_000));
    let edits: Vec<_> = (0..20)
        .map(|i| json!({"old": format!("{i}-{text}"), "new": format!("new {i}")}))
        .collect();
    let args = json!({"path": "/w/a", "edits": edits});
    let call = CallFacts {
        tool: "fs.edit".into(),
        args: args.as_object().unwrap().clone(),
        paths: vec!["/w/a".into()],
        folder: Some("/w".into()),
    };
    let h = hook("a", "/x");
    let v: serde_json::Value =
        serde_json::from_slice(&document(&h, &call, None, "Gemini", None)).unwrap();
    assert_eq!(v["event"], "before");
    assert_eq!(v["tool"], "fs.edit");
    assert_eq!(v["site"], "Gemini");
    assert_eq!(v["folder"], "/w");
    assert_eq!(v["args"], args);
    assert!(v.get("run").is_none() && v.get("succeeded").is_none());

    let place = CallPlace {
        paths: Vec::new(),
        run: Some(galamay_node::CommandPlace {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "ls".into()],
            cwd: PathBuf::from("/w"),
        }),
    };
    let out = Outcome {
        call_id: "c".into(),
        tool: "proc.run".into(),
        status: Status::Error,
        body: format!("{SECRET} {}", "y".repeat(RESULT_TO_HOOK)),
        step: None,
        skipped_after: None,
    };
    let text = String::from_utf8(document(&h, &call, Some(&place), "Gemini", Some(&out))).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["run"]["program"], "/bin/sh");
    assert_eq!(v["run"]["args"], json!(["-c", "ls"]));
    assert_eq!(v["run"]["cwd"], "/w");
    assert_eq!(v["succeeded"], false);
    assert_eq!(v["result_cut"], true);
    assert!(!v["result"].as_str().unwrap().contains(SECRET));
}

#[test]
fn the_notes_of_one_call_are_bounded_together() {
    let notes: Vec<String> = (0..5).map(|_| "n".repeat(NOTE_CHARS)).collect();
    assert_eq!(all_notes(&notes).chars().count(), NOTES_CHARS);
    assert_eq!(all_notes(&["a".into(), "b".into()]), "a\n\nb");
}

#[test]
fn what_the_ai_is_told_is_masked_and_short() {
    let h = hook("guard", "/x");
    let ran = Ran {
        ended: Ended::Exit(1),
        stdout: "not this".into(),
        stderr: format!("token {SECRET}\x1b[31m\n2\n3\n4\n5\n6\n"),
        took: Duration::ZERO,
    };
    let text = refusal_text(&h, &ran);
    assert!(text.starts_with("The user's own hook guard refused this call (exit code 1)."));
    assert!(!text.contains(SECRET) && !text.contains('\x1b') && !text.contains("not this"));
    assert!(text.contains("\n5\n") && !text.contains("\n6"), "{text}");
    let long = Ran {
        stderr: "z".repeat(10_000),
        ..ran.clone()
    };
    assert!(refusal_text(&h, &long).chars().count() < REFUSAL_CHARS + 400);

    let after = |ended, out: &str| {
        after_note(
            &h,
            &Ran {
                ended,
                stdout: out.into(),
                stderr: String::new(),
                took: Duration::ZERO,
            },
        )
    };
    assert_eq!(after(Ended::Exit(0), ""), None);
    assert_eq!(
        after(Ended::Exit(0), "formatted\n"),
        Some(("From your hook guard:\nformatted".into(), true))
    );
    assert_eq!(
        after(Ended::TimedOut, ""),
        Some((
            "From your hook guard: it did not finish within 10 s and was stopped.".into(),
            false
        ))
    );
    let (note, _) = after(Ended::Exit(0), &"w".repeat(100_000)).unwrap();
    assert!(note.chars().count() < NOTE_CHARS + 100);
}

#[tokio::test]
async fn a_hook_gets_its_input_and_says_how_it_ended() {
    let dir = tempfile::tempdir().unwrap();
    let h = script(
        dir.path(),
        "a",
        "findstr \"^\" > \"%~dp0got.json\"\necho out\necho bad 1>&2\nexit /b 3",
        &format!(
            "cat > '{}'\necho out\necho bad >&2\nexit 3",
            dir.path().join("got.json").display()
        ),
    );
    let ran = run(&h, b"{\"tool\":\"fs.write\"}\n").await;
    assert_eq!(ran.ended, Ended::Exit(3), "{ran:?}");
    assert_eq!(ran.stdout.trim(), "out");
    assert_eq!(ran.stderr.trim(), "bad");
    let got = fs::read_to_string(dir.path().join("got.json")).unwrap();
    assert_eq!(got.trim(), "{\"tool\":\"fs.write\"}");
}

#[tokio::test]
async fn arguments_are_given_as_written_and_nothing_is_put_into_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = script(dir.path(), "a", "echo %1 %2", "printf '%s\\n' \"$@\"");
    h.args.push("{path}".into());
    h.args.push("$HOME".into());
    let ran = run(&h, b"{\"args\":{\"path\":\"/etc/passwd\"}}").await;
    assert!(ran.ok(), "{ran:?}");
    assert!(ran.stdout.contains("{path}"), "{ran:?}");
    assert!(ran.stdout.contains("$HOME"), "{ran:?}");
    assert!(!ran.stdout.contains("passwd"), "{ran:?}");
}

#[tokio::test]
async fn a_hook_that_does_not_read_its_input_is_not_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let h = script(dir.path(), "a", "exit /b 0", "exit 0");
    let ran = run(&h, &vec![b'x'; 4 * 1024 * 1024]).await;
    assert_eq!(ran.ended, Ended::Exit(0), "{ran:?}");
}

/// A script that leaves `marker` behind after a few seconds, unless it is
/// ended first.
fn slow(dir: &Path, name: &str) -> (SavedHook, PathBuf) {
    let marker = dir.join(format!("{name}.done"));
    let started = marker.with_extension("started");
    let h = script(
        dir,
        name,
        &format!(
            "echo x > \"{}\"\nping -n 5 127.0.0.1 >nul\necho x > \"{}\"",
            started.display(),
            marker.display()
        ),
        &format!(
            "echo x > '{}'\nsleep 4\necho x > '{}'",
            started.display(),
            marker.display()
        ),
    );
    (h, marker)
}

/// Waits until `file` is there.
async fn there(file: &Path) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !file.exists() {
        assert!(Instant::now() < deadline, "{} never came", file.display());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_hook_is_ended_at_its_time_limit_with_what_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let (mut h, marker) = slow(dir.path(), "a");
    h.timeout_secs = 1;
    let ran = run(&h, b"{}").await;
    assert_eq!(ran.ended, Ended::TimedOut, "{ran:?}");
    // One that ends in time leaves nothing running behind.
    let (_, child_marker) = slow(dir.path(), "child");
    let parent = script(
        dir.path(),
        "parent",
        "start \"\" /b cmd /d /c \"%~dp0child.cmd\"\nexit /b 0",
        &format!(
            "sh '{}' >/dev/null 2>&1 &\nexit 0",
            dir.path().join("child.sh").display()
        ),
    );
    let ran = run(&parent, b"{}").await;
    assert_eq!(ran.ended, Ended::Exit(0), "{ran:?}");
    assert!(ran.took < Duration::from_secs(4), "{ran:?}");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!marker.exists(), "the hook went on after its time");
    assert!(!child_marker.exists(), "what the hook started went on");
}

#[tokio::test]
async fn a_stop_ends_a_running_hook() {
    let dir = tempfile::tempdir().unwrap();
    let (h, marker) = slow(dir.path(), "a");
    let stop = Arc::new(AtomicBool::new(false));
    let stops = Stops(vec![stop.clone()]);
    let started = marker.with_extension("started");
    let press = tokio::spawn(async move {
        there(&started).await;
        stop.store(true, Ordering::SeqCst);
    });
    let ran = run_one(&h, b"{}".to_vec(), &[], &stops).await;
    press.await.unwrap();
    assert_eq!(ran.ended, Ended::Stopped, "{ran:?}");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!marker.exists());
}

#[tokio::test]
async fn a_hook_that_floods_its_output_fills_no_more_than_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = script(
        dir.path(),
        "a",
        ":again\necho xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\necho yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy 1>&2\ngoto again",
        "yes yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy >&2 &\nyes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    );
    h.timeout_secs = 2;
    let ran = run(&h, b"{}").await;
    assert_eq!(ran.ended, Ended::TimedOut, "{:?}", ran.ended);
    for text in [&ran.stdout, &ran.stderr] {
        assert!(
            !text.is_empty() && text.len() <= KEEP_BYTES,
            "{}",
            text.len()
        );
    }
}

#[tokio::test]
async fn a_hook_whose_program_is_gone_or_reachable_does_not_run() {
    let dir = tempfile::tempdir().unwrap();
    let gone = hook("a", &dir.path().join("none").to_string_lossy());
    assert!(matches!(run(&gone, b"{}").await.ended, Ended::NotRun(_)));
    // The folder was granted for writing after the hook was saved.
    let h = script(dir.path(), "b", "exit /b 0", "exit 0");
    let grants = granted(&[scope(
        &fs::canonicalize(dir.path()).unwrap(),
        Access::ReadWrite,
    )]);
    let ran = run_one(&h, Vec::new(), &grants, &Stops::default()).await;
    assert!(matches!(ran.ended, Ended::NotRun(_)), "{ran:?}");
}

#[test]
fn every_text_of_a_hook_has_its_bounds() {
    let ok = hook("a", &shell());
    let bad = |h: SavedHook| check(&[h]).unwrap_err();
    let with_program = |program: String| SavedHook {
        program,
        ..ok.clone()
    };
    assert!(bad(with_program("  ".into())).contains("program"));
    assert!(bad(with_program(format!("/{}", "x".repeat(MAX_PROGRAM)))).contains("longer"));
    assert!(bad(with_program("/a\tb".into())).contains("one line"));
    for folder in ["", "/a\nb"] {
        let why = bad(SavedHook {
            folder: Some(folder.into()),
            ..ok.clone()
        });
        assert!(why.contains("folder"), "{why}");
    }
    let why = bad(SavedHook {
        args: vec![String::new(); MAX_ARGS + 1],
        ..ok.clone()
    });
    assert!(why.contains("arguments"), "{why}");
    let why = bad(SavedHook {
        args: vec!["x".repeat(MAX_ARG + 1)],
        ..ok.clone()
    });
    assert!(why.contains("argument"), "{why}");
}

#[test]
fn only_a_hook_that_is_on_and_runs_before_may_refuse() {
    let off = SavedHook {
        enabled: false,
        ..hook("a", &shell())
    };
    let after = SavedHook {
        when: HookWhen::After,
        ..hook("b", &shell())
    };
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Hooks::open(dir.path());
    store.set(vec![off.clone(), after]).unwrap();
    let runner = HookRunner::new(store);
    assert!(!runner.may_refuse());
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    assert!(!runner.wants("t", &request));
    // Changing a guard that was off takes nothing away.
    let changed = SavedHook {
        tools: vec!["fs.delete".into()],
        ..off.clone()
    };
    assert!(!changes(&[off], &[changed]).1);
}

/// A data folder that cannot be looked through may hold a list that was put
/// aside, so nothing is run.
#[test]
fn a_data_folder_that_cannot_be_listed_counts_as_a_lost_list() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a-file");
    fs::write(&file, "x").unwrap();
    let (store, warning) = Hooks::open(&file);
    assert!(warning.unwrap().contains("hooks.damaged.json"));
    assert!(store.lost().is_some());
}

/// What the AI is told when the guard did not get to say yes.
#[tokio::test(flavor = "multi_thread")]
async fn a_guard_that_is_slow_broken_or_stopped_refuses_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let (mut late, marker) = slow(dir.path(), "late");
    late.timeout_secs = 1;
    let data = tempfile::tempdir().unwrap();
    let plain = data.path().join("plain.txt");
    fs::write(&plain, "not a program").unwrap();
    let broken = hook("broken", &plain.to_string_lossy());
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    for (h, words) in [
        (late.clone(), "did not finish within 1 s"),
        (broken, "could not run"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = Hooks::open(dir.path());
        store.set(vec![h]).unwrap();
        let runner = HookRunner::new(store);
        runner.begin("t", batch(Some(Vec::new())));
        let request = request.clone();
        let answer = tokio::task::spawn_blocking(move || {
            runner.before("t", &request, &CallPlace::default())
        })
        .await
        .unwrap();
        let why = answer.refusal.clone().unwrap();
        assert!(why.contains(words), "{why}");
        assert!(why.contains("Nothing was run"), "{why}");
        assert!(!answer.tainted, "it said nothing");
        assert!(
            answer.notes[0].contains("the call was not run"),
            "{answer:?}"
        );
    }

    // Stopped before the guard was started, and while it ran.
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Hooks::open(dir.path());
    late.timeout_secs = 30;
    store.set(vec![late]).unwrap();
    let runner = Arc::new(HookRunner::new(store));
    let before = batch(Some(Vec::new()));
    before.stop.store(true, Ordering::SeqCst);
    runner.begin("t", before);
    let answer = runner.before("t", &request, &CallPlace::default());
    assert_eq!(answer.refusal.as_deref(), Some(STOPPED));
    assert!(answer.notes.is_empty(), "nothing was started: {answer:?}");

    let during = batch(Some(Vec::new()));
    let stop = during.stop.clone();
    runner.begin("t", during);
    let running = runner.clone();
    let asked = request.clone();
    // Left by the run that took too long, above.
    let started = marker.with_extension("started");
    let _ = fs::remove_file(&started);
    let answer =
        tokio::task::spawn_blocking(move || running.before("t", &asked, &CallPlace::default()));
    there(&started).await;
    stop.store(true, Ordering::SeqCst);
    let answer = answer.await.unwrap();
    let why = answer.refusal.clone().unwrap();
    assert!(why.contains("was stopped while"), "{why}");
    assert!(
        answer.notes[0].contains("was stopped with the call"),
        "{answer:?}"
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!marker.exists());
}

#[test]
fn outside_the_engine_no_guard_runs_and_so_the_call_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = Hooks::open(dir.path());
    store.set(vec![hook("guard", &shell())]).unwrap();
    let runner = HookRunner::new(store);
    runner.begin("t", batch(Some(Vec::new())));
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    let answer = runner.before("t", &request, &CallPlace::default());
    assert!(answer.refusal.unwrap().contains("could not run"));
    assert!(
        answer.notes[0].contains("not running"),
        "{:?}",
        answer.notes
    );
    // Bookkeeping is never held up.
    let own = Request::new("c", "todo.write", json!({}));
    assert!(!runner.wants("t", &own));
    assert_eq!(
        runner.before("t", &own, &CallPlace::default()),
        BeforeAnswer::default()
    );
}

#[test]
fn a_pattern_has_a_length_and_a_hook_a_plain_name_and_a_tool() {
    assert!(!valid_pattern(""));
    assert!(!valid_pattern(&"a".repeat(MAX_PATTERN + 1)));
    let good = hook("ok-name_1", &shell());
    assert_eq!(check(std::slice::from_ref(&good)), Ok(()));
    let mut capital = good.clone();
    capital.name = "Guard".into();
    assert!(check(&[capital]).unwrap_err().contains("name is 1 to"));
    let mut none = good;
    none.tools.clear();
    assert!(check(&[none]).unwrap_err().contains("tools to be for"));
}

#[test]
fn a_relative_path_and_an_argument_that_leads_to_the_ai_are_refused_when_run() {
    let relative = hook("guard", "guard.cmd");
    assert_eq!(
        program_problem(&relative, &[]).as_deref(),
        Some("its program is not given by its full path")
    );
    let own = tempfile::tempdir().unwrap();
    let ai = tempfile::tempdir_in(own.path()).unwrap();
    let program = own.path().join("guard");
    fs::write(&program, "x").unwrap();
    fs::write(ai.path().join("rules"), "x").unwrap();
    let grants = granted(&[scope(ai.path(), Access::ReadWrite)]);
    let mut h = hook("guard", &program.to_string_lossy());
    let inside = format!("{}/rules", ai.path().file_name().unwrap().to_string_lossy());
    for arg in [inside.clone(), format!("--rules={inside}")] {
        h.args = vec![arg];
        let why = program_problem(&h, &grants).unwrap();
        assert!(why.contains("a path in its arguments"), "{why}");
    }
    // A word that names nothing there is just a word.
    h.args = vec!["--quiet".into(), "nothing".into()];
    assert_eq!(program_problem(&h, &grants), None);
}

#[tokio::test]
async fn a_hook_stopped_before_it_starts_is_not_started() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("ran");
    let h = script(
        dir.path(),
        "mark",
        &format!("echo x> \"{}\"", mark.display()),
        &format!("echo x > '{}'", mark.display()),
    );
    let stop = Arc::new(AtomicBool::new(true));
    let ran = run_one(&h, Vec::new(), &[], &Stops(vec![stop])).await;
    assert_eq!(ran.ended, Ended::Stopped);
    assert!(!mark.exists());
    let (note, own) = after_note(&h, &ran).unwrap();
    assert_eq!(note, "From your hook mark: it was stopped with the call.");
    assert!(!own);
    let (note, _) = after_note(&h, &Ran::not_run("gone".into())).unwrap();
    assert!(note.contains("could not run"), "{note}");
    read_capped(None::<tokio::io::Empty>, Kept::default()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_hooks_run_only_for_calls_that_ran_and_not_once_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let mark = dir.path().join("ran");
    let mut h = script(
        dir.path(),
        "tell",
        &format!("echo x> \"{}\"", mark.display()),
        &format!("echo x > '{}'", mark.display()),
    );
    h.when = HookWhen::After;
    let (store, _) = Hooks::open(tempfile::tempdir().unwrap().keep().as_path());
    store.set(vec![h]).unwrap();
    let runner = Arc::new(HookRunner::new(store));
    let data = tempfile::tempdir().unwrap();
    let node = Arc::new(Node::open(data.path()).unwrap().0);
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    let out = Outcome {
        call_id: "c".into(),
        tool: "fs.write".into(),
        status: Status::Ok,
        body: "written".into(),
        step: None,
        skipped_after: None,
    };
    // No batch: nothing is known of the call, and nothing is run.
    assert_eq!(runner.halted("t", &request), None);
    runner.ran("t", &request, &CallPlace::default());
    let after = |runner: Arc<HookRunner>, node: Arc<Node>, out: Outcome| {
        tokio::task::spawn_blocking(move || runner.after(&node, "t", out))
    };
    let same = after(runner.clone(), node.clone(), out.clone())
        .await
        .unwrap();
    assert_eq!(same.body, "written");
    // A batch whose call was not run.
    runner.begin("t", batch(Some(Vec::new())));
    let same = after(runner.clone(), node.clone(), out.clone())
        .await
        .unwrap();
    assert_eq!(same.body, "written");
    // Stopped after the call ran: the hook is not started.
    let stopped = batch(Some(Vec::new()));
    stopped.stop.store(true, Ordering::SeqCst);
    runner.begin("t", stopped);
    runner.ran("t", &request, &CallPlace::default());
    let same = after(runner.clone(), node.clone(), out.clone())
        .await
        .unwrap();
    assert_eq!(same.body, "written");
    assert!(!mark.exists());
    // Not stopped: it runs, and a silent success adds nothing.
    runner.begin("t", batch(Some(Vec::new())));
    runner.ran("t", &request, &CallPlace::default());
    let same = after(runner.clone(), node, out).await.unwrap();
    assert_eq!(same.body, "written");
    assert!(mark.exists());
}

#[test]
fn a_hook_names_at_most_so_many_tools() {
    let mut many = hook("guard", &shell());
    many.tools = vec!["fs.write".into(); MAX_TOOLS + 1];
    assert!(check(&[many]).unwrap_err().contains("tools to be for"));
}

#[test]
fn case_is_left_out_only_where_the_system_does() {
    assert_eq!(folded("/Work/A".into(), true), "/work/a");
    assert_eq!(folded("/Work/A".into(), false), "/Work/A");
    // Nothing of it exists: it stays as written.
    let gone = Path::new("no-such-relative-folder").join("file");
    assert_eq!(real_of(&gone), gone);
}

#[tokio::test]
async fn a_hook_that_cannot_be_waited_for_counts_as_not_run() {
    let dir = tempfile::tempdir().unwrap();
    // A program of this test's own, so that no other test's hook fails.
    let program = dir
        .path()
        .join(if cfg!(windows) { "where.exe" } else { "true" });
    #[cfg(windows)]
    fs::copy(PathBuf::from(shell()).with_file_name("where.exe"), &program).unwrap();
    // A link to the system's own: macOS keeps it in another folder and may
    // refuse to run a copy of it, and a file just written can be "busy" when
    // it is started on Linux.
    #[cfg(unix)]
    {
        let system = ["/bin/true", "/usr/bin/true"]
            .into_iter()
            .find(|p| Path::new(p).exists())
            .unwrap();
        std::os::unix::fs::symlink(system, &program).unwrap();
    }
    let h = hook("guard", &program.to_string_lossy());
    let armed = galamay_node::fault::arm("hooks.wait", &program, 0, std::io::ErrorKind::Other);
    let ran = run(&h, b"{}").await;
    assert_eq!(armed.fired(), 1);
    assert!(
        matches!(&ran.ended, Ended::NotRun(why) if why.contains("hooks.wait")),
        "{:?}",
        ran.ended
    );
}

/// A runner for one test with these hooks, and a batch begun as `t`.
fn runner_with(dir: &Path, hooks: Vec<SavedHook>) -> HookRunner {
    let (store, _) = Hooks::open(dir);
    store.set(hooks).unwrap();
    let runner = HookRunner::new(store);
    runner.begin("t", batch(Some(Vec::new())));
    runner
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hook_that_is_off_or_a_batch_that_is_unknown_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ran_file = dir.path().join("ran.txt");
    let on = script(
        dir.path(),
        "mark",
        &format!("echo x > \"{}\"", ran_file.display()),
        &format!("echo x > '{}'", ran_file.display()),
    );
    let mut off = on.clone();
    off.enabled = false;
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    let before = |runner: HookRunner, task: &'static str| {
        let request = request.clone();
        tokio::task::spawn_blocking(move || runner.before(task, &request, &CallPlace::default()))
    };

    // Off: the call goes on as if there were no hook.
    let data = tempfile::tempdir().unwrap();
    let answer = before(runner_with(data.path(), vec![off.clone()]), "t")
        .await
        .unwrap();
    assert_eq!(answer, BeforeAnswer::default());
    assert!(!ran_file.exists(), "a hook that is off ran");

    // A batch nobody told the runner of: the guard cannot look at the call.
    let data = tempfile::tempdir().unwrap();
    let answer = before(runner_with(data.path(), vec![on.clone()]), "other")
        .await
        .unwrap();
    let why = answer.refusal.unwrap();
    assert!(why.contains("Nothing was run"), "{why}");
    assert!(!ran_file.exists(), "a hook ran for an unknown batch");

    // The same hook, on and in a batch that is known, does run.
    let data = tempfile::tempdir().unwrap();
    let answer = before(runner_with(data.path(), vec![on]), "t")
        .await
        .unwrap();
    assert_eq!(answer.refusal, None, "{answer:?}");
    assert!(ran_file.exists());

    // Nor is a hook run by itself without a batch.
    let data = tempfile::tempdir().unwrap();
    let runner = runner_with(data.path(), Vec::new());
    let ran =
        tokio::task::spawn_blocking(move || runner.run(&off, Vec::new(), None, &Stops::default()))
            .await
            .unwrap();
    assert!(
        matches!(&ran.ended, Ended::NotRun(why) if why.contains("granted folders")),
        "{:?}",
        ran.ended
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hooks_of_one_call_have_a_time_limit_together() {
    let dir = tempfile::tempdir().unwrap();
    let waits = |name| script(dir.path(), name, "ping -n 2 127.0.0.1 >nul", "sleep 1");
    let data = tempfile::tempdir().unwrap();
    let mut runner = runner_with(data.path(), vec![waits("one"), waits("two")]);
    runner.chain = Duration::from_millis(200);
    let request = Request::new("c", "fs.write", json!({"path": "/work/a"}));
    let answer =
        tokio::task::spawn_blocking(move || runner.before("t", &request, &CallPlace::default()))
            .await
            .unwrap();
    let why = answer.refusal.unwrap();
    assert!(why.contains("took too long together"), "{why}");
    assert!(
        answer.notes.iter().any(|n| n.contains("were not run")),
        "{:?}",
        answer.notes
    );
}

/// What the after hooks of `runner` make of a call that is done.
async fn after_of(runner: HookRunner, dir: &Path) -> String {
    let (node, _) = Node::open(dir).unwrap();
    let request = Request::new("c", "fs.write", json!({}));
    runner.ran("t", &request, &CallPlace::default());
    let out = Outcome {
        call_id: "c".into(),
        tool: "fs.write".into(),
        status: Status::Ok,
        body: "written".into(),
        step: None,
        skipped_after: None,
    };
    tokio::task::spawn_blocking(move || runner.after(&node, "t", out).body)
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn after_hooks_say_what_failed_and_stop_when_they_take_too_long() {
    let dir = tempfile::tempdir().unwrap();
    let mut silent = script(dir.path(), "silent", "exit /b 3", "exit 3");
    silent.when = HookWhen::After;
    let data = tempfile::tempdir().unwrap();
    let runner = runner_with(data.path(), vec![silent]);
    let said = after_of(runner, &data.path().join("node")).await;
    assert!(said.starts_with("written"), "{said}");
    assert!(said.contains("exit code 3"), "{said}");

    let waits = |name| {
        let mut h = script(dir.path(), name, "ping -n 2 127.0.0.1 >nul", "sleep 1");
        h.when = HookWhen::After;
        h
    };
    let data = tempfile::tempdir().unwrap();
    let mut runner = runner_with(data.path(), vec![waits("one"), waits("two")]);
    runner.chain = Duration::from_millis(200);
    let said = after_of(runner, &data.path().join("node")).await;
    assert!(said.contains("they had taken too long"), "{said}");
}

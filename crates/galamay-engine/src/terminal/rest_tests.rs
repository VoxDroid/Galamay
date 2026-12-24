//! A shell state that is not what a shell leaves.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn a_shell_state_that_is_no_such_thing_is_not_taken() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("state");
    assert!(read_state(&file).is_none());
    for bytes in [
        "{",
        "{}",
        r#"{"env":{}}"#,
        r#"{"env":[],"cwd":"a"}"#,
        r#"{"env":{},"cwd":1}"#,
    ] {
        assert!(parse_state(bytes.as_bytes()).is_none(), "{bytes}");
    }
    // A value that is no text is left out.
    let (_, env) = parse_state(br#"{"cwd":"a","env":{"N":1,"T":"x"}}"#).unwrap();
    assert_eq!(env.len(), 1);
}

fn a_start() -> ShellStart {
    ShellStart {
        key: ("chat".into(), "main".into()),
        args: Vec::new(),
        line: "line".into(),
        env: None,
        state: PathBuf::from("state"),
        shell: "pwsh".into(),
    }
}

#[test]
fn a_terminal_takes_its_own_shell_again_and_keeps_its_variables_when_a_line_leaves_none() {
    let dir = tempfile::tempdir().unwrap();
    let terminals = Terminals::default();
    let start = ShellStart {
        state: dir.path().join("state"),
        ..a_start()
    };
    terminals.began(&start, "p1", dir.path());
    std::fs::write(&start.state, r#"{"cwd":"elsewhere","env":{}}"#).unwrap();
    terminals.ended(&start, &Vars::new());
    let call = ShellCall {
        command: "line".into(),
        cwd: None,
        terminal: "main".into(),
        shell: Some("pwsh".into()),
        fresh: false,
        wait_secs: None,
        stop_at_limit: false,
    };
    let request = terminals.request("chat", &call, "c1").unwrap();
    assert_eq!(request.args["program"], "pwsh");
    assert!(
        request.args["cwd"].as_str().unwrap().ends_with("elsewhere"),
        "{}",
        request.args
    );
}

/// A variable taken off the command is not part of what the line starts with.
#[cfg(windows)]
#[test]
fn a_variable_taken_off_the_command_is_not_given_to_the_line() {
    use std::os::windows::process::CommandExt as _;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // Never started.
    let mut c = std::process::Command::new("unused");
    c.creation_flags(CREATE_NO_WINDOW);
    c.env_remove("PATH");
    let out = a_start().prepare(&mut c);
    assert_eq!(out.get("GALAMAY_LINE").map(String::as_str), Some("line"));
    assert!(
        !out.keys().any(|k| k.eq_ignore_ascii_case("PATH")),
        "{out:?}"
    );
}

#[test]
fn a_name_is_compared_without_case_only_on_windows() {
    assert_eq!(folded_on(true, "Path"), "PATH");
    assert_eq!(folded_on(false, "Path"), "Path");
}

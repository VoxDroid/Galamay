//! Git that fails with blank lines, and output nobody opened.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use super::*;

#[test]
fn blank_lines_are_left_out_of_why_a_run_failed() {
    let (program, args) = if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap();
        (
            format!("{root}\\System32\\cmd.exe"),
            ["/c", "(echo first& echo.& echo last)1>&2& exit /b 1"],
        )
    } else {
        (
            "/bin/sh".to_owned(),
            ["-c", "printf 'first\\n\\nlast\\n' >&2; exit 1"],
        )
    };
    let run = GitRun {
        program: program.into(),
        cwd: std::env::temp_dir(),
        args: args.map(str::to_owned).to_vec(),
        stdin: None,
        reading: true,
        long: false,
    };
    let why = raw(&run.program, &run, Duration::from_secs(20))
        .err()
        .unwrap();
    assert!(why.contains("first") && why.contains("last"), "{why}");
    assert!(!why.contains("\n\n"), "{why}");
}

#[test]
fn an_output_that_is_not_there_ends_at_once_and_holds_nothing() {
    let reading = Reading::of(None, 10);
    assert!(
        reading
            .end
            .recv_timeout(Duration::from_secs(5))
            .is_err_and(|e| e == std::sync::mpsc::RecvTimeoutError::Disconnected)
    );
    assert!(reading.kept.lock().unwrap().0.is_empty());
}

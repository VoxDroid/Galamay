//! A temporary folder where no private folder can be made.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

/// A runner that must not be reached.
struct Never;

impl Runner for Never {
    fn run(&self, _: &Path, _: &[OsString], _: Duration) -> Result<Exit, String> {
        panic!("a program was started");
    }
}

#[test]
fn without_a_private_folder_no_screenshot_program_is_started() {
    let dir = tempfile::tempdir().unwrap();
    let grabber = Grabber::new(
        Arc::new(Never),
        Box::new(|_| true),
        Box::new(|_| None),
        true,
        dir.path().join("gone"),
    );
    let why = grabber.capture(1).unwrap_err();
    assert!(why.contains("no private folder"), "{why}");
}

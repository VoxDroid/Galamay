//! A temporary folder where no private folder can be made, a system step
//! that fails while a picture is taken, and what the real one is made of.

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

#[test]
fn a_private_folder_gets_a_name_nobody_has_or_is_not_made() {
    let dir = tempfile::tempdir().unwrap();
    let same = |id: &mut [u8]| -> Result<(), String> {
        id.fill(7);
        Ok(())
    };
    let first = PrivateDir::named_by(dir.path(), same).unwrap();
    // Every further name is the one that is taken: it is never shared.
    let why = PrivateDir::named_by(dir.path(), same)
        .map(|_| ())
        .unwrap_err();
    assert_eq!(why, "no private folder could be made");
    assert!(first.0.is_dir());
    let why = PrivateDir::named_by(dir.path(), |_| Err("no random bytes"))
        .map(|_| ())
        .unwrap_err();
    assert_eq!(why, "no private folder could be made (no random bytes)");
    drop(first);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_program_that_cannot_be_waited_for_is_ended_and_said() {
    // A program no other test starts this way, so the armed step is this
    // test's alone.
    let program = if cfg!(windows) {
        Path::new(&std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("whoami.exe")
    } else {
        PathBuf::from("/bin/sleep")
    };
    let _armed = galamay_node::fault::arm("grab.wait", &program, 0, std::io::ErrorKind::Other);
    let why = SystemRunner
        .run(&program, &[], Duration::from_secs(5))
        .unwrap_err();
    assert!(why.contains("grab.wait failed"), "{why}");
}

#[test]
fn a_picture_that_cannot_be_read_or_has_no_side_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("shot.png");
    std::fs::write(&file, b"\x89PNG\r\n\x1a\nrest").unwrap();
    let _armed = galamay_node::fault::arm(
        "grab.read_picture",
        dir.path(),
        0,
        std::io::ErrorKind::Other,
    );
    let why = read_picture(&file).map(|_| ()).unwrap_err().why;
    assert!(why.contains("could not be read"), "{why}");
    for (width, height) in [(0, 1), (1, 0)] {
        let why = with_something_in_it(image::RgbaImage::new(width, height))
            .map(|_| ())
            .unwrap_err()
            .why;
        assert!(why.contains("nothing in it"), "{why}");
    }
}

/// Made, but never asked for a picture or for the screens.
#[test]
fn the_real_one_looks_at_this_systems_programs_and_environment() {
    let g = Grabber::system();
    assert_eq!(g.mac, cfg!(target_os = "macos"));
    assert_eq!(g.temp, std::env::temp_dir());
    assert!((g.var)("PATH").is_some());
    assert!((g.exists)(&std::env::current_exe().unwrap()));
    assert!(!(g.exists)(&g.temp));
}

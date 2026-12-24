//! Where a long instruction file is cut.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn a_cut_ends_at_a_line_end_only_when_little_is_lost_by_it() {
    let text = format!("{}\n{}", "a".repeat(9), "b".repeat(20));
    assert_eq!(cut_at(&text, 10), "a".repeat(9));
    assert_eq!(cut_at(&text, 11), "a".repeat(9));
    // The line end lies too far back.
    assert_eq!(
        cut_at(&text, 20),
        format!("{}\n{}", "a".repeat(9), "b".repeat(10))
    );
    assert_eq!(cut_at("abcdef", 3), "abc");
}

fn folder_of(dir: &Path) -> Folder {
    let real = std::fs::canonicalize(dir).unwrap();
    Folder {
        working: real.clone(),
        root: real,
    }
}

fn gathered(folders: &[Folder], user: Option<&Path>) -> Gathered {
    let shown = |p: &Path| p.to_string_lossy().replace('\\', "/");
    gather(folders, user, START_CAP, false, &shown)
}

#[test]
fn a_file_that_cannot_be_looked_at_opened_or_read_is_not_used() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("GALAMAY.md"), "keep it short").unwrap();
    let folders = [folder_of(dir.path())];
    assert_eq!(gathered(&folders, None).files.len(), 1);
    for (step, why) in [
        ("instructions.stat", None),
        ("instructions.open", Some("it could not be opened")),
        ("instructions.read", Some("it could not be read")),
    ] {
        let under = &folders[0].root;
        let _armed = galamay_node::fault::arm(step, under, 0, std::io::ErrorKind::Other);
        let got = gathered(&folders, None);
        assert!(got.files.is_empty(), "{step}");
        // One that is gone meanwhile is not worth a word.
        let said: Vec<&str> = got
            .skipped
            .iter()
            .map(|s| s.rsplit_once(": ").unwrap().1)
            .collect();
        assert_eq!(said, why.into_iter().collect::<Vec<_>>(), "{step}");
    }
}

#[test]
fn your_own_file_that_is_not_a_file_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let got = gathered(&[], Some(dir.path()));
    assert!(got.sections.is_empty());
    assert!(
        got.skipped[0].ends_with(": it is not a file"),
        "{:?}",
        got.skipped
    );
}

#[test]
fn a_file_longer_than_is_read_says_it_was_cut_even_when_what_was_read_fits() {
    // Four bytes to a character: more bytes than are read, no more
    // characters than may be given.
    let dir = tempfile::tempdir().unwrap();
    let text = "\u{1D538}".repeat(START_CAP + 10);
    std::fs::write(dir.path().join("GALAMAY.md"), text).unwrap();
    let got = gathered(&[folder_of(dir.path())], None);
    assert!(got.files[0].cut);
    assert!(
        got.sections[0]
            .text
            .contains("(Cut: the rest of this file was left out.")
    );
}

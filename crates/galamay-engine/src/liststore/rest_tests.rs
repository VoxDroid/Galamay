//! Lists kept nowhere, and files that are too large, not a list the rules take, or cannot be moved.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

const KIND: Kind<String> = Kind {
    what: "words",
    file: "words.json",
    damaged: "words.damaged.json",
    check: |l| {
        if l.iter().any(String::is_empty) {
            Err("a word is empty".into())
        } else {
            Ok(())
        }
    },
    starters: Vec::new,
};

fn warning_for(write: impl FnOnce(&Path)) -> String {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join(KIND.file));
    let (list, warning) = ListStore::open(&KIND, dir.path());
    assert!(list.list().is_empty());
    warning.unwrap()
}

#[test]
fn a_list_without_a_folder_is_only_held() {
    let store = ListStore::none(&KIND);
    store.set(vec!["a".into()]).unwrap();
    assert_eq!(store.list(), ["a"]);
}

#[test]
fn a_file_that_is_not_a_usable_list_is_said_with_why() {
    let large = warning_for(|f| {
        let size = usize::try_from(FILE_MAX_BYTES).unwrap() + 1;
        std::fs::write(f, vec![b' '; size]).unwrap();
    });
    assert!(large.contains("too large"), "{large}");
    let refused = warning_for(|f| std::fs::write(f, r#"[""]"#).unwrap());
    assert!(refused.contains("a word is empty"), "{refused}");
    assert!(warning_for(|f| std::fs::create_dir(f).unwrap()).contains("could not be read"));
}

/// A damaged file that another program holds open is not written over.
#[cfg(windows)]
#[test]
fn a_damaged_file_that_cannot_be_put_aside_is_kept() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(KIND.file);
    std::fs::write(&path, "damaged").unwrap();
    let (store, _) = ListStore::open(&KIND, dir.path());
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let why = store.set(vec!["a".into()]).unwrap_err();
    assert!(why.contains("could not be put aside"), "{why}");
    assert!(put_aside(dir.path(), KIND.file, KIND.damaged).is_err());
    drop(held);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "damaged");
}

/// A file the system cannot even look at is not taken for a missing one, so
/// the starters do not stand in for what the user may have.
#[test]
fn a_file_that_cannot_be_looked_at_is_not_taken_for_a_missing_one() {
    // No system takes a name with a NUL byte.
    const NAMELESS: Kind<String> = Kind {
        file: "words\0.json",
        starters: || vec!["starter".into()],
        ..KIND
    };
    let dir = tempfile::tempdir().unwrap();
    let (list, warning) = ListStore::open(&NAMELESS, dir.path());
    assert!(list.list().is_empty());
    let warning = warning.unwrap();
    assert!(warning.contains("could not be read"), "{warning}");
}

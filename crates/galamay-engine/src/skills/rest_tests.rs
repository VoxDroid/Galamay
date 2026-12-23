//! A `SKILL.md` that another program holds open.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::windows::fs::OpenOptionsExt as _;

use super::*;

#[test]
fn a_skill_file_that_cannot_be_read_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(dir.path()).unwrap();
    let file = folder.join(SKILL_FILE);
    std::fs::write(&file, "---\nname: a\ndescription: b\n---\n").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&file)
        .unwrap();
    let why = load(&folder, "a").unwrap_err();
    assert!(why.ends_with("cannot be read."), "{why}");
    drop(held);
}

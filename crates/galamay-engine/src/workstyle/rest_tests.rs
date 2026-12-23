//! `project.instructions` where nothing usable or too much is found, settings
//! written by hand, and a data folder that is not there.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

/// A working style and a node with one granted folder.
fn granted() -> (tempfile::TempDir, tempfile::TempDir, WorkStyle, Node) {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let node = Node::open(data.path()).unwrap().0;
    node.add_scope(&root.path().to_string_lossy(), galamay_node::Access::Read)
        .unwrap();
    let ws = WorkStyle::open(data.path(), None);
    (data, root, ws, node)
}

fn ask(ws: &WorkStyle, node: &Node, folder: &std::path::Path) -> (String, bool) {
    ws.project_instructions(node, Some(&folder.to_string_lossy()), false)
        .unwrap()
}

#[test]
fn a_file_that_cannot_be_used_is_named_with_why() {
    let (_data, root, ws, node) = granted();
    std::fs::write(root.path().join("GALAMAY.md"), [0xff, 0xfe, 0x00]).unwrap();
    let (text, content) = ask(&ws, &node, root.path());
    assert!(!content);
    assert!(
        text.starts_with("No instruction files were found"),
        "{text}"
    );
    assert!(text.contains("\nNot used: "), "{text}");

    std::fs::write(root.path().join("AGENTS.md"), "Be brief.").unwrap();
    let (text, content) = ask(&ws, &node, root.path());
    assert!(content);
    assert!(text.contains("Be brief."), "{text}");
    assert!(text.contains("\nNot used: "), "{text}");
}

#[test]
fn files_left_out_for_room_are_mentioned() {
    let (_data, root, ws, node) = granted();
    let mut folder = root.path().to_owned();
    for name in ["a", "b", "c"] {
        std::fs::write(folder.join("GALAMAY.md"), "word ".repeat(1_200)).unwrap();
        folder = folder.join(name);
        std::fs::create_dir(&folder).unwrap();
    }
    let (text, _) = ask(&ws, &node, &folder);
    assert!(text.contains("files were left out"), "{text}");
}

#[test]
fn a_settings_file_that_names_nothing_gives_the_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(WORKSTYLE_SETTINGS_FILE), "{}").unwrap();
    assert!(WorkStyleSettings::load(dir.path()).project_instructions);
    // What is printed of the working style holds none of the user's text.
    let printed = format!("{:?}", WorkStyle::open(dir.path(), None));
    assert_eq!(printed, "WorkStyle { .. }");
}

#[test]
fn a_user_file_that_cannot_be_made_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let ws = WorkStyle::open(&dir.path().join("gone"), None);
    let why = ws.ensure_user_file().unwrap_err();
    assert!(why.contains("could not be made"), "{why}");
}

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

#[test]
fn a_folder_that_is_gone_after_the_node_looked_at_it_is_said() {
    let (_data, root, ws, node) = granted();
    let real = std::fs::canonicalize(root.path()).unwrap();
    let path = root.path().to_string_lossy().into_owned();
    // The folder itself, then the granted folder it is in.
    for passes in [0, 1] {
        let _armed =
            galamay_node::fault::arm("workstyle.folder", &real, passes, std::io::ErrorKind::Other);
        assert_eq!(
            ws.project_instructions(&node, Some(&path), false)
                .map(|p| p.0),
            Err("That folder could not be found.".to_owned()),
            "{passes}"
        );
    }
}

#[test]
fn the_line_before_the_files_is_written_without_files_only_when_asked_for() {
    let (_data, _root, ws, _node) = granted();
    let nothing = Gathered::default();
    assert_eq!(ws.render_project(&nothing, false), "");
    assert!(
        ws.render_project(&nothing, true)
            .starts_with("Instructions from the user's own files.")
    );
}

#[test]
fn a_skill_that_stops_being_readable_after_it_was_listed_is_said() {
    let (data, _root, ws, node) = granted();
    let folder = data.path().join("skills").join("tidy");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("SKILL.md"),
        "---\nname: tidy\ndescription: Tidies\n---\nSweep.\n",
    )
    .unwrap();
    assert!(ws.skills_read(&node, "tidy").unwrap().contains("Sweep."));
    let real = std::fs::canonicalize(&folder).unwrap();
    // The file is read to tell the node which skill folders it may read, then
    // to list the skills, and then for the text asked for.
    let armed = galamay_node::fault::arm("skills.read", &real, 2, std::io::ErrorKind::Other);
    assert_eq!(
        ws.skills_read(&node, "tidy"),
        Err("SKILL.md cannot be read.".to_owned())
    );
    assert_eq!(armed.fired(), 1);
}

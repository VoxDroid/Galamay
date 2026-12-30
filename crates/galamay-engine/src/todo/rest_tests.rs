//! Task lists with no file, or a file that cannot be written.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn write(t: &Todos, chat: &str) -> String {
    let label = ChatLabel {
        chat: chat.into(),
        ..ChatLabel::default()
    };
    t.write(chat, "t1", &label, vec![("sweep".into(), "todo".into())])
}

#[test]
fn a_list_is_kept_while_running_when_no_file_can_be_written() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(TODOS_FILE).with_extension("json.tmp")).unwrap();
    for todos in [Todos::default(), Todos::open(dir.path())] {
        assert!(write(&todos, "a").contains("sweep"));
        write(&todos, "a");
        let lists = todos.lists();
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].items[0].text, "sweep");
    }
    assert!(!dir.path().join(TODOS_FILE).exists());
}

#[test]
fn a_list_kept_without_its_label_is_shown_by_its_chat() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(TODOS_FILE),
        r#"{"chats":[["b",[["mop","done"]]]]}"#,
    )
    .unwrap();
    let lists = Todos::open(dir.path()).lists();
    assert_eq!(lists[0].chat.chat, "b");
    assert_eq!(lists[0].items[0].status, "done");
}

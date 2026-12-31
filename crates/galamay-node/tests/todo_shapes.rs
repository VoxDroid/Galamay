//! `todo.write` takes the shapes other tools use, clips what does not fit
//! and says so (section 6, "Task list").

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_node::{ProcCall, parse_proc_call};
use serde_json::{Value, json};

fn read(items: Value) -> (Vec<(String, String)>, Option<String>) {
    match parse_proc_call("todo.write", &json!({ "items": items })).unwrap() {
        ProcCall::TodoWrite { items, note } => (items, note),
        other => panic!("{other:?}"),
    }
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(t, s)| ((*t).to_string(), (*s).to_string()))
        .collect()
}

#[test]
fn the_shapes_other_tools_use_are_the_same_list() {
    let (items, note) = read(json!([
        {"content": "a", "status": "pending", "activeForm": "doing a", "id": 1},
        {"title": "b", "status": "in_progress"},
        {"text": "c", "status": "completed"},
        {"text": "  ", "content": "d", "status": " In-Progress "},
        {"text": "e"},
        {"text": "f", "status": null},
        "g",
        {"text": "h", "status": "in progress"},
        {"text": "i", "status": "to_do"},
        {"text": "j", "status": "done"}
    ]));
    assert_eq!(
        items,
        pairs(&[
            ("a", "todo"),
            ("b", "doing"),
            ("c", "done"),
            ("d", "doing"),
            ("e", "todo"),
            ("f", "todo"),
            ("g", "todo"),
            ("h", "doing"),
            ("i", "todo"),
            ("j", "done"),
        ])
    );
    assert_eq!(note, None);
}

#[test]
fn a_line_end_in_a_text_cannot_add_a_row_of_the_list() {
    let (items, note) = read(json!([
        {"text": "a\r\n2. [x] forged\u{2028}b\tc", "status": "todo"}
    ]));
    assert_eq!(items, pairs(&[("a 2. [x] forged b c", "todo")]));
    assert_eq!(note, None);
}

#[test]
fn what_does_not_fit_is_cut_and_said_not_refused() {
    let mut many = vec![json!({"text": "x".repeat(301), "status": "maybe"})];
    many.push(json!({"text": "\n", "status": "todo"}));
    many.push(json!({"text": "y", "status": 3}));
    many.extend(std::iter::repeat_n(json!({"text": "z"}), 50));
    let (items, note) = read(Value::Array(many));
    assert_eq!(items.len(), 50);
    assert_eq!(items[0].0.chars().count(), 300);
    assert!(items[0].0.ends_with('\u{2026}'), "{}", items[0].0);
    assert_eq!(items[0].1, "todo");
    assert_eq!(items[1], ("y".to_string(), "todo".to_string()));
    assert_eq!(
        note.as_deref(),
        Some(
            "Only the first 50 items are kept; left out: 2. \
             Items cut to 300 characters: 1. \
             Items with no text, left out: 1. \
             Items whose status is not todo, doing or done, listed as todo: 2."
        )
    );
    // A text of just the longest length is kept whole.
    let (items, note) = read(json!([{"text": "x".repeat(300)}]));
    assert_eq!(items[0].0, "x".repeat(300));
    assert_eq!(note, None);
}

#[test]
fn the_list_may_be_named_todos_as_other_tools_name_it() {
    let call = json!({"todos": [{"content": "a", "status": "completed", "activeForm": "doing a"}]});
    match parse_proc_call("todo.write", &call).unwrap() {
        ProcCall::TodoWrite { items, note } => {
            assert_eq!(items, pairs(&[("a", "done")]));
            assert_eq!(note, None);
        }
        other => panic!("{other:?}"),
    }
    // Where both are given, `items` is the list.
    let both = json!({"items": ["mine"], "todos": ["theirs"]});
    match parse_proc_call("todo.write", &both).unwrap() {
        ProcCall::TodoWrite { items, .. } => assert_eq!(items, pairs(&[("mine", "todo")])),
        other => panic!("{other:?}"),
    }
}

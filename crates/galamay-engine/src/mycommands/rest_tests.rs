//! The bounds of the user's own commands.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::CallId;
use serde_json::json;

use super::*;

fn command(name: &str) -> SavedCommand {
    SavedCommand {
        name: name.into(),
        description: "d".into(),
        program: "p".into(),
        args: Vec::new(),
        cwd: "c".into(),
    }
}

#[test]
fn a_list_past_a_bound_is_refused_by_name() {
    let refused = |c: SavedCommand| check(&[c]).unwrap_err();
    let many: Vec<SavedCommand> = (0..=MAX_COMMANDS)
        .map(|i| command(&format!("c{i}")))
        .collect();
    assert!(check(&many).unwrap_err().contains("at most 30 commands"));
    assert!(check(&many[1..]).is_ok());
    for name in ["", "Upper", &"n".repeat(MAX_NAME + 1)] {
        assert!(
            refused(command(name)).contains("a command's name is"),
            "{name}"
        );
    }
    assert!(
        check(&[command("a"), command("a")])
            .unwrap_err()
            .contains("two commands are called a")
    );
    let mut c = command("a");
    c.description = "x".repeat(MAX_DESCRIPTION + 1);
    assert_eq!(
        refused(c),
        "the description of a is longer than 160 characters"
    );
    let mut c = command("a");
    c.program = " ".into();
    assert_eq!(refused(c), "the program of a is empty");
    let mut c = command("a");
    c.cwd = "one\ntwo".into();
    assert_eq!(refused(c), "the folder of a must be one line");
    let mut c = command("a");
    c.args = vec![String::new(); MAX_ARGS + 1];
    assert_eq!(refused(c), "a has more than 50 arguments");
    for bad in ["x".repeat(MAX_ARG + 1), "a\tb".into()] {
        let mut c = command("a");
        c.args = vec![bad];
        assert!(refused(c).starts_with("an argument of a"));
    }
    let mut c = command("a");
    c.args = vec!["{until}".into()];
    assert!(refused(c).contains("a value called until"));
}

#[test]
fn a_number_is_a_value_and_a_command_without_values_takes_none() {
    let mut with = command("n");
    with.args = vec!["{count}".into()];
    let list = [with, command("plain")];
    let call = |tool: &str, args: Value| Call {
        id: CallId::new("a").unwrap(),
        tool: tool.into(),
        args: args.as_object().unwrap().clone(),
    };
    let mut c = call("my.n", json!({"count": 3}));
    assert_eq!(resolve(&list, &mut c), None);
    assert_eq!(c.args["args"], json!(["3"]));
    let mut c = call("my.plain", json!({"count": 3}));
    let why = resolve(&list, &mut c).unwrap();
    assert!(why.contains("it takes: nothing"), "{why}");
}

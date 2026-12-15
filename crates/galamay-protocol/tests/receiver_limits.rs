//! The receiver's limits for engine messages, at their edges, from
//! `fixtures/limits/engine_messages.json` (section 3, "Limits are strict on
//! receipt"). The extension checks the same file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use galamay_protocol::wire::{ClosedCause, EngineMessage, ExtensionMessage, decode};
use serde_json::Value;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn read(path: PathBuf) -> Value {
    serde_json::from_str(&fs::read_to_string(&path).unwrap())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The value at `at`, which must exist.
fn place<'a>(root: &'a mut Value, at: &[Value]) -> &'a mut Value {
    at.iter().fold(root, |v, step| match step {
        Value::String(k) => v.get_mut(k.as_str()).unwrap_or_else(|| panic!("no {k}")),
        Value::Number(i) => {
            let i = usize::try_from(i.as_u64().unwrap()).unwrap();
            v.get_mut(i).unwrap_or_else(|| panic!("no [{i}]"))
        }
        other => panic!("bad step {other}"),
    })
}

fn apply(message: &mut Value, edit: &Value) {
    let at = edit["at"].as_array().unwrap();
    let (parent, last) = at.split_at(at.len() - 1);
    if let Some(value) = edit.get("value") {
        match &last[0] {
            Value::String(k) => {
                place(message, parent)
                    .as_object_mut()
                    .unwrap()
                    .insert(k.clone(), value.clone());
            }
            _ => *place(message, at) = value.clone(),
        }
    } else if edit.get("remove").is_some() {
        let key = last[0].as_str().unwrap();
        assert!(
            place(message, parent)
                .as_object_mut()
                .unwrap()
                .remove(key)
                .is_some(),
            "nothing to remove at {key}"
        );
    } else if let Some(fill) = edit.get("fill") {
        let fill = fill.as_str().unwrap();
        assert_eq!(fill.chars().count(), 1, "`fill` is one character");
        let chars = usize::try_from(edit["chars"].as_u64().unwrap()).unwrap();
        let target = place(message, at);
        let mut text = target.as_str().unwrap().to_owned();
        let have = text.chars().count();
        assert!(have <= chars, "the text at {at:?} is already longer");
        text.push_str(&fill.repeat(chars - have));
        *target = Value::String(text);
    } else if let Some(copies) = edit.get("copies") {
        let copies = usize::try_from(copies.as_u64().unwrap()).unwrap();
        let target = place(message, at);
        let first = target[0].clone();
        *target = Value::Array(vec![first; copies]);
    } else {
        panic!("unknown edit {edit}");
    }
}

/// What a receiver reads as the cause of an `error`, as the fixture writes
/// it.
fn cause_read(m: &EngineMessage) -> Value {
    let EngineMessage::Error { cause, .. } = m else {
        panic!("not an error");
    };
    match cause {
        None => Value::Null,
        Some(ClosedCause::NotKnown) => "not_known".into(),
        Some(c) => serde_json::to_value(c).unwrap(),
    }
}

#[test]
fn engine_messages_at_and_past_their_limits() {
    let all = read(fixtures().join("limits").join("engine_messages.json"));
    let cases = all["cases"].as_array().unwrap();
    let mut names = BTreeSet::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        assert!(names.insert(name), "two cases named {name}");
        let base = case["base"].as_str().unwrap();
        let mut message = read(fixtures().join("wire").join(format!("{base}.json")));
        for edit in case["edits"].as_array().unwrap() {
            apply(&mut message, edit);
        }
        let frame = serde_json::to_string(&message).unwrap();
        let got = decode::<EngineMessage>(&frame);
        if case["valid"].as_bool().unwrap() {
            let env = got.unwrap_or_else(|e| panic!("{name}: refused: {e}"));
            if let Some(want) = case.get("cause") {
                assert_eq!(&cause_read(&env.message), want, "{name}");
            }
        } else {
            let e = got.expect_err(name);
            assert_eq!(
                e.code().map(|c| c.as_str()),
                Some("bad_message"),
                "{name}: {e}"
            );
        }
    }
    assert!(cases.len() >= 60, "{} cases", cases.len());
}

/// The same edits for the messages the extension sends to the engine
/// (`fixtures/limits/extension_messages.json`). The engine refuses a
/// message that breaks a limit as a whole, with `bad_message`.
#[test]
fn extension_messages_at_and_past_their_limits() {
    let all = read(fixtures().join("limits").join("extension_messages.json"));
    let cases = all["cases"].as_array().unwrap();
    let mut names = BTreeSet::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        assert!(names.insert(name), "two cases named {name}");
        let base = case["base"].as_str().unwrap();
        let mut message = read(fixtures().join("wire").join(format!("{base}.json")));
        for edit in case["edits"].as_array().unwrap() {
            apply(&mut message, edit);
        }
        let frame = serde_json::to_string(&message).unwrap();
        let got = decode::<ExtensionMessage>(&frame);
        if case["valid"].as_bool().unwrap() {
            got.unwrap_or_else(|e| panic!("{name}: refused: {e}"));
        } else {
            let e = got.expect_err(name);
            assert_eq!(
                e.code().map(|c| c.as_str()),
                Some("bad_message"),
                "{name}: {e}"
            );
        }
    }
    assert!(cases.len() >= 30, "{} cases", cases.len());
}

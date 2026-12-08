//! Wire fixtures (section 3): one valid example per message type in
//! `fixtures/wire/<type>.json`. Every fixture must decode, and re-encode to
//! the same JSON value, so a fixture can hold no field the Rust types do not
//! know and leave out no field they write.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use galamay_protocol::parse::{ParseOutcome, parse_reply};
use galamay_protocol::wire::{EngineMessage, ExtensionMessage, WireMessage, decode, encode};
use serde_json::Value;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("wire")
}

fn fixtures() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(fixture_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .map(|path| {
            let stem = path.file_stem().unwrap().to_str().unwrap().to_owned();
            (stem, fs::read_to_string(&path).unwrap())
        })
        .collect();
    out.sort();
    out
}

fn round_trip<M: WireMessage>(name: &str, text: &str) {
    let envelope = decode::<M>(text).unwrap_or_else(|e| panic!("{name}.json does not decode: {e}"));
    assert_eq!(
        envelope.message.type_name(),
        name,
        "{name}.json has another type"
    );
    let again: Value = serde_json::from_str(&encode(&envelope).unwrap()).unwrap();
    let original: Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        again, original,
        "{name}.json does not re-encode to the same JSON"
    );
}

#[test]
fn every_fixture_decodes_and_reencodes_to_equivalent_json() {
    let all = fixtures();
    assert!(!all.is_empty());
    for (name, text) in &all {
        if ExtensionMessage::TYPES.contains(&name.as_str()) {
            round_trip::<ExtensionMessage>(name, text);
        } else if EngineMessage::TYPES.contains(&name.as_str()) {
            round_trip::<EngineMessage>(name, text);
        } else {
            panic!("{name}.json is not named after a message type");
        }
    }
}

#[test]
fn every_message_type_has_a_fixture() {
    let have: BTreeSet<String> = fixtures().into_iter().map(|(name, _)| name).collect();
    let want: BTreeSet<String> = ExtensionMessage::TYPES
        .iter()
        .chain(EngineMessage::TYPES)
        .map(|t| (*t).to_owned())
        .collect();
    assert_eq!(have, want);
    assert_eq!(want.len(), 21);
}

#[test]
fn directions_share_no_type_name() {
    for t in ExtensionMessage::TYPES {
        assert!(!EngineMessage::TYPES.contains(t), "{t}");
    }
}

#[test]
fn every_fixture_has_the_common_fields() {
    for (name, text) in fixtures() {
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["v"], Value::from(1), "{name}");
        assert_eq!(value["type"], Value::from(name.clone()), "{name}");
        assert!(value["id"].is_string(), "{name}");
    }
}

#[test]
fn assistant_done_fixture_text_parses_as_one_call() {
    let text = fs::read_to_string(fixture_dir().join("assistant_done.json")).unwrap();
    let envelope = decode::<ExtensionMessage>(&text).unwrap();
    let ExtensionMessage::AssistantDone { text, complete, .. } = envelope.message else {
        panic!("not assistant_done");
    };
    match parse_reply(&text, complete) {
        ParseOutcome::Calls(batch) => assert_eq!(batch.calls.len(), 1),
        other => panic!("{other:?}"),
    }
}

#[test]
fn optional_fields_appear_in_fixtures() {
    // The extension team checks optional fields against these files, so each
    // optional field of section 3 appears at least once.
    let read = |name: &str| -> Value {
        serde_json::from_str(
            &fs::read_to_string(fixture_dir().join(format!("{name}.json"))).unwrap(),
        )
        .unwrap()
    };
    assert!(read("delivery")["error"].is_string());
    assert!(read("undo")["step"].is_number());
    assert!(read("task_state")["reason"].is_string());
    assert!(read("error")["re"].is_string());
}

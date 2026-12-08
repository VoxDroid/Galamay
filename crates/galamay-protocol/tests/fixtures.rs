//! Wire fixtures (section 3): one valid example per message type in
//! `fixtures/wire/<type>.json`. Every fixture must decode, and re-encode to
//! the same JSON value, so a fixture can hold no field the Rust types do not
//! know and leave out no field they write.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use galamay_protocol::auth::{self, Label};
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

/// The message type a fixture is named after: `<type>.json`, or
/// `<type>.<variant>.json` for another example of the same type.
fn type_of(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

fn round_trip<M: WireMessage>(name: &str, text: &str) {
    let envelope = decode::<M>(text).unwrap_or_else(|e| panic!("{name}.json does not decode: {e}"));
    assert_eq!(
        envelope.message.type_name(),
        type_of(name),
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
        if ExtensionMessage::TYPES.contains(&type_of(name)) {
            round_trip::<ExtensionMessage>(name, text);
        } else if EngineMessage::TYPES.contains(&type_of(name)) {
            round_trip::<EngineMessage>(name, text);
        } else {
            panic!("{name}.json is not named after a message type");
        }
    }
}

#[test]
fn every_message_type_has_a_fixture() {
    let have: BTreeSet<String> = fixtures()
        .into_iter()
        .map(|(name, _)| type_of(&name).to_owned())
        .collect();
    let want: BTreeSet<String> = ExtensionMessage::TYPES
        .iter()
        .chain(EngineMessage::TYPES)
        .map(|t| (*t).to_owned())
        .collect();
    assert_eq!(have, want);
    assert_eq!(want.len(), 25);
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
        assert_eq!(value["v"], Value::from(2), "{name}");
        assert_eq!(value["type"], Value::from(type_of(&name)), "{name}");
        assert!(value["id"].is_string(), "{name}");
    }
}

#[test]
fn assistant_done_fixture_text_parses_as_one_call() {
    let text = fs::read_to_string(fixture_dir().join("assistant_done.json")).unwrap();
    let envelope = decode::<ExtensionMessage>(&text).unwrap();
    let ExtensionMessage::AssistantDone {
        text: Some(text),
        complete,
        ..
    } = envelope.message
    else {
        panic!("not assistant_done with text");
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
    assert!(read("approval")["calls"][1]["contents"].is_object());
    let oversize = read("assistant_done.oversize");
    assert!(oversize["oversize"].is_object());
    assert!(oversize.get("text").is_none());
    // An approval sent whole has no part numbers; one sent in parts has both.
    assert!(read("approval").get("part").is_none());
    assert!(read("approval").get("parts").is_none());
    let part = read("approval.parts");
    assert_eq!(
        (part["part"].as_u64(), part["parts"].as_u64()),
        (Some(2), Some(3))
    );
    assert!(read("undo_report").get("more_failed").is_none());
    assert!(read("undo_report.more_failed")["more_failed"].is_number());
}

fn vectors() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("link")
        .join("vectors.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn raw(v: &Value) -> [u8; 32] {
    auth::decode_b64(v.as_str().unwrap()).unwrap()
}

#[test]
fn link_vectors_match_the_rust_implementation() {
    let v = vectors();
    let port = u16::try_from(v["port"].as_u64().unwrap()).unwrap();
    let token = v["token"].as_str().unwrap();
    let code = v["code"].as_str().unwrap();
    assert_eq!(token.len(), auth::B64_LEN);
    assert!(auth::is_code(code));
    let k = auth::link_key(token);
    let c = auth::code_key(code);
    assert_eq!(auth::encode_hex(&k), v["link_key_hex"].as_str().unwrap());
    assert_eq!(auth::encode_hex(&c), v["code_key_hex"].as_str().unwrap());

    let p = &v["pairing"];
    let (ne, ng) = (raw(&p["extension_nonce"]), raw(&p["engine_nonce"]));
    let ext = auth::proof(&c, Label::PairExtension, port, &ne, &ng);
    let eng = auth::proof(&c, Label::PairEngine, port, &ne, &ng);
    assert_eq!(
        auth::encode_b64(&ext),
        p["extension_proof"].as_str().unwrap()
    );
    assert_eq!(auth::encode_b64(&eng), p["engine_proof"].as_str().unwrap());

    let s = &v["session"];
    let (ne, ng) = (raw(&s["extension_nonce"]), raw(&s["engine_nonce"]));
    let eng = raw(&s["engine_proof"]);
    let ext = raw(&s["extension_proof"]);
    assert!(auth::verify(&k, Label::LinkEngine, port, &ne, &ng, &eng));
    assert!(auth::verify(&k, Label::LinkExtension, port, &ne, &ng, &ext));
    // A reflected proof: the engine's own proof sent back as the extension's.
    assert!(!auth::verify(
        &k,
        Label::LinkExtension,
        port,
        &ne,
        &ng,
        &eng
    ));
    let w = &v["wrong"];
    assert!(!auth::verify(
        &k,
        Label::LinkEngine,
        port,
        &ne,
        &ng,
        &raw(&w["session_engine_proof_on_port_47616"])
    ));
    assert!(auth::verify(
        &k,
        Label::LinkEngine,
        port + 1,
        &ne,
        &ng,
        &raw(&w["session_engine_proof_on_port_47616"])
    ));
    assert!(!auth::verify(
        &k,
        Label::LinkExtension,
        port,
        &ne,
        &ng,
        &raw(&w["session_extension_proof_with_code_key"])
    ));
}

#[test]
fn wire_fixtures_of_the_exchanges_use_the_vectors() {
    let v = vectors();
    let read = |name: &str| -> Value {
        serde_json::from_str(
            &fs::read_to_string(fixture_dir().join(format!("{name}.json"))).unwrap(),
        )
        .unwrap()
    };
    assert_eq!(read("pair")["nonce"], v["pairing"]["extension_nonce"]);
    assert_eq!(
        read("pair_challenge")["nonce"],
        v["pairing"]["engine_nonce"]
    );
    assert_eq!(read("pair_proof")["proof"], v["pairing"]["extension_proof"]);
    assert_eq!(read("paired")["proof"], v["pairing"]["engine_proof"]);
    assert_eq!(read("paired")["token"], v["token"]);
    assert_eq!(read("hello")["nonce"], v["session"]["extension_nonce"]);
    assert_eq!(read("challenge")["nonce"], v["session"]["engine_nonce"]);
    assert_eq!(read("challenge")["proof"], v["session"]["engine_proof"]);
    assert_eq!(read("prove")["proof"], v["session"]["extension_proof"]);
}

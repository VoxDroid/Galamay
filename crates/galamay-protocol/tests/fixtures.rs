//! Wire fixtures (section 3): one valid example per message type in
//! `fixtures/wire/<type>.json`. Every fixture must decode, and re-encode to
//! the same JSON value, so a fixture can hold no field the Rust types do not
//! know and leave out no field they write.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use galamay_protocol::auth::{self, Label, Party, Role};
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
    assert_eq!(want.len(), 41);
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
        assert_eq!(value["v"], Value::from(3), "{name}");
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
    assert!(read("error").get("cause").is_none());
    assert_eq!(read("error.pairing_closed")["cause"], "replaced");
    let turn_used = read("error.turn_used");
    assert_eq!(turn_used["code"], "turn_used");
    assert!(turn_used["re"].is_string());
    assert!(turn_used.get("cause").is_none());
    assert!(read("approval")["calls"][1]["contents"].is_object());
    assert_eq!(
        read("approval.run")["calls"][0]["command"]["class"],
        "caution"
    );
    assert_eq!(
        read("approval.run.dangerous")["calls"][0]["command"]["class"],
        "dangerous"
    );
    assert!(read("approval.run.dangerous")["calls"][0]["command"]["class_why"].is_string());
    assert!(
        read("approval.run.dangerous")["calls"][0]["command"]
            .get("limit_secs")
            .is_none()
    );
    assert!(read("cards")["cards"][0]["paths"].is_array());
    assert_eq!(read("cards")["cards"][3]["allowed_by_mode"], "accept_edits");
    assert!(read("cards")["cards"][0].get("allowed_by_mode").is_none());
    assert_eq!(read("cards")["cards"][2]["skipped_after"], "c1");
    assert!(read("cards")["cards"][0].get("skipped_after").is_none());
    assert!(read("mode")["re"].is_string());
    assert!(read("mode.changed").get("re").is_none());
    let refused = read("error.mode_refused");
    assert_eq!(refused["code"], "mode_refused");
    assert!(refused["re"].is_string());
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
    // The browser's details come in `client_info`; a `hello` that still
    // carries a `client` is read and its content ignored.
    assert!(read("client_info")["browser_version"].is_string());
    assert!(read("client_info")["platform"].is_string());
    assert!(read("client_info.minimal").get("browser_version").is_none());
    assert!(read("client_info.minimal").get("platform").is_none());
    assert!(read("hello.client")["client"].is_object());
    assert!(read("hello").get("client").is_none());
    assert_eq!(read("probe_result")["ok"], true);
    assert_eq!(read("probe_result.failed")["ok"], false);
    assert!(read("probe_result")["checks"].as_array().unwrap().len() <= 12);
    assert!(read("undo_report").get("more_failed").is_none());
    assert!(read("undo_report.more_failed")["more_failed"].is_number());
}

#[test]
fn a_command_class_is_checked_on_receipt() {
    let text = fs::read_to_string(fixture_dir().join("approval.run.dangerous.json")).unwrap();
    let ok = decode::<EngineMessage>(&text).unwrap();
    let EngineMessage::Approval { calls, .. } = &ok.message else {
        panic!("not an approval");
    };
    assert!(calls[0].check().is_ok());
    // `class_why` is at most 100 characters, and only with `class`.
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["calls"][0]["command"]["class_why"] = Value::from("x".repeat(101));
    let long = serde_json::to_string(&v).unwrap();
    assert!(decode::<EngineMessage>(&long).is_err());
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["calls"][0]["command"]
        .as_object_mut()
        .unwrap()
        .remove("class");
    let alone = serde_json::to_string(&v).unwrap();
    assert!(decode::<EngineMessage>(&alone).is_err());
    // An unknown class is refused like any unknown value.
    let mut v: Value = serde_json::from_str(&text).unwrap();
    v["calls"][0]["command"]["class"] = Value::from("fine");
    assert!(decode::<EngineMessage>(&serde_json::to_string(&v).unwrap()).is_err());
}

fn vectors() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("link")
        .join("vectors.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixed inputs of the vectors. Real exchanges draw nonces and scalar
/// seeds at random; these are fixed for the vectors only.
const PORT: u16 = 47615;
const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
const CODE: &str = "482913";

fn counting<const N: usize>(start: u8) -> [u8; N] {
    std::array::from_fn(|i| start.wrapping_add(i as u8))
}

fn b64<const N: usize>(b: &[u8; N]) -> Value {
    Value::from(auth::encode_b64(b))
}

fn hex(b: &[u8]) -> Value {
    Value::from(auth::encode_hex(b))
}

fn party(role: Role, code: &str, port: u16, seed: &[u8; 64]) -> Party {
    let (ne, ng) = (counting::<32>(0x20), counting::<32>(0x40));
    Party::new(role, code, ORIGIN, port, &ne, &ng, seed).unwrap()
}

/// Everything `fixtures/link/vectors.json` holds, computed by this crate.
fn computed_vectors() -> Value {
    let (ne, ng) = (counting::<32>(0x20), counting::<32>(0x40));
    let seed_a = counting::<64>(0xa0);
    let seed_b = counting::<64>(0x10);
    let ci = auth::channel_id(ORIGIN, PORT);
    let sid = auth::session_id(&ne, &ng);
    let a = party(Role::Extension, CODE, PORT, &seed_a);
    let b = party(Role::Engine, CODE, PORT, &seed_b);
    let ka = a.finish(&b.share()).unwrap();
    let kb = b.finish(&a.share()).unwrap();
    assert_eq!(ka.link_key, kb.link_key);
    assert!(kb.check_peer_tag(&ka.ta) && ka.check_peer_tag(&kb.tb));
    let k = kb.link_key;

    let (sne, sng) = (counting::<32>(0x60), counting::<32>(0x80));
    let engine_proof = auth::proof(&k, Label::LinkEngine, PORT, &sne, &sng);
    let extension_proof = auth::proof(&k, Label::LinkExtension, PORT, &sne, &sng);

    // The engine side of the same exchange with another code, and on
    // another port: the extension's checks of their tags fail.
    let wrong_code = party(Role::Engine, "482914", PORT, &seed_b);
    let wrong_code_keys = wrong_code.finish(&a.share()).unwrap();
    let other_port = party(Role::Engine, CODE, PORT + 1, &seed_b);
    let other_port_keys = other_port.finish(&a.share()).unwrap();

    let mut not_canonical = [0xffu8; 32];
    not_canonical[31] = 0x7f;
    let mut sign_bit = b.share();
    sign_bit[31] |= 0x80;
    let not_a_point =
        auth::decode_hex("2b3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c")
            .unwrap();

    serde_json::json!({
        "about": "Worked values for docs/protocol.md section 2, \"Pairing\" and \"Session proofs\": CPace (draft-irtf-cfrg-cpace-21) over ristretto255 with SHA-512. Values sent on the wire are base64url without padding; values named _hex are lowercase hex. Nonces and scalar seeds are fixed for these vectors only. Generated by crates/galamay-protocol/tests/fixtures.rs (GALAMAY_WRITE_VECTORS=1).",
        "draft": "draft-irtf-cfrg-cpace-21",
        "port": PORT,
        "origin": ORIGIN,
        "code": CODE,
        "pairing": {
            "extension_nonce": b64(&ne),
            "engine_nonce": b64(&ng),
            "ci_hex": hex(&ci),
            "sid_hex": hex(&sid),
            "generator_string_hex": hex(&auth::generator_string(CODE.as_bytes(), &ci, &sid)),
            "generator_hex": hex(&auth::generator_bytes(CODE.as_bytes(), &ci, &sid)),
            "extension_scalar_seed_hex": hex(&seed_a),
            "engine_scalar_seed_hex": hex(&seed_b),
            "extension_share": b64(&a.share()),
            "engine_share": b64(&b.share()),
            "shared_point_hex": hex(&kb.shared),
            "isk_hex": hex(&kb.isk),
            "mac_key_hex": hex(&kb.mac_key),
            "extension_confirm": b64(&kb.ta),
            "engine_confirm": b64(&kb.tb),
            "link_key_hex": hex(&k),
        },
        "session": {
            "extension_nonce": b64(&sne),
            "engine_nonce": b64(&sng),
            "engine_proof": b64(&engine_proof),
            "extension_proof": b64(&extension_proof),
        },
        "wrong": {
            "engine_with_code_482914": {
                "engine_share": b64(&wrong_code.share()),
                "engine_confirm": b64(&wrong_code_keys.tb),
                "extension_confirm_it_expects": b64(&wrong_code_keys.ta),
            },
            "engine_on_port_47616": {
                "engine_share": b64(&other_port.share()),
                "engine_confirm": b64(&other_port_keys.tb),
                "extension_confirm_it_expects": b64(&other_port_keys.ta),
            },
            "session_engine_proof_on_port_47616":
                b64(&auth::proof(&k, Label::LinkEngine, PORT + 1, &sne, &sng)),
        },
        "refused_shares": [
            { "why": "the identity", "share": b64(&[0u8; 32]) },
            { "why": "not a canonical encoding: a field element above p", "share": b64(&not_canonical) },
            { "why": "not a canonical encoding: the high bit set", "share": b64(&sign_bit) },
            { "why": "not a valid point (draft-21 B.3.11 Y_i1)", "share": b64(&not_a_point) },
            { "why": "the receiver's own share sent back (the engine's, sent to the engine)", "share": b64(&b.share()) },
        ],
    })
}

#[test]
fn link_vectors_match_the_rust_implementation() {
    let want = computed_vectors();
    if std::env::var_os("GALAMAY_WRITE_VECTORS").is_some() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join("link")
            .join("vectors.json");
        let mut text = serde_json::to_string_pretty(&want).unwrap();
        text.push('\n');
        fs::write(path, text).unwrap();
    }
    assert_eq!(vectors(), want);
}

fn raw32(v: &Value) -> [u8; 32] {
    auth::decode_b64(v.as_str().unwrap()).unwrap()
}

fn raw64(v: &Value) -> [u8; 64] {
    auth::decode_b64_exact::<64>(v.as_str().unwrap()).unwrap()
}

#[test]
fn the_vectors_reject_what_they_say_is_wrong() {
    let v = vectors();
    let p = &v["pairing"];
    let seed_a =
        auth::decode_hex_exact::<64>(p["extension_scalar_seed_hex"].as_str().unwrap()).unwrap();
    let seed_b =
        auth::decode_hex_exact::<64>(p["engine_scalar_seed_hex"].as_str().unwrap()).unwrap();
    let a = party(Role::Extension, CODE, PORT, &seed_a);
    let b = party(Role::Engine, CODE, PORT, &seed_b);
    let kb = b.finish(&raw32(&p["extension_share"])).unwrap();
    // The engine accepts the right Ta and never its own tag sent back.
    assert!(kb.check_peer_tag(&raw64(&p["extension_confirm"])));
    assert!(!kb.check_peer_tag(&raw64(&p["engine_confirm"])));
    for case in ["engine_with_code_482914", "engine_on_port_47616"] {
        let w = &v["wrong"][case];
        let ka = a.finish(&raw32(&w["engine_share"])).unwrap();
        assert!(!ka.check_peer_tag(&raw64(&w["engine_confirm"])), "{case}");
        assert_ne!(ka.ta, raw64(&w["extension_confirm_it_expects"]), "{case}");
    }
    for r in v["refused_shares"].as_array().unwrap() {
        assert!(b.finish(&raw32(&r["share"])).is_none(), "{}", r["why"]);
    }
    // Session proofs: right ones pass, a reflected one and one made for
    // another port do not.
    let k = auth::decode_hex(p["link_key_hex"].as_str().unwrap()).unwrap();
    let s = &v["session"];
    let (ne, ng) = (raw32(&s["extension_nonce"]), raw32(&s["engine_nonce"]));
    let eng = raw32(&s["engine_proof"]);
    let ext = raw32(&s["extension_proof"]);
    assert!(auth::verify(&k, Label::LinkEngine, PORT, &ne, &ng, &eng));
    assert!(auth::verify(&k, Label::LinkExtension, PORT, &ne, &ng, &ext));
    assert!(!auth::verify(
        &k,
        Label::LinkExtension,
        PORT,
        &ne,
        &ng,
        &eng
    ));
    let other = raw32(&v["wrong"]["session_engine_proof_on_port_47616"]);
    assert!(!auth::verify(&k, Label::LinkEngine, PORT, &ne, &ng, &other));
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
    let p = &v["pairing"];
    assert_eq!(read("pair")["nonce"], p["extension_nonce"]);
    assert_eq!(read("pair_challenge")["nonce"], p["engine_nonce"]);
    assert_eq!(read("pair_share")["share"], p["extension_share"]);
    assert_eq!(read("pair_reply")["share"], p["engine_share"]);
    assert_eq!(read("pair_confirm")["confirm"], p["extension_confirm"]);
    assert_eq!(read("paired")["confirm"], p["engine_confirm"]);
    assert!(read("paired").get("token").is_none());
    assert_eq!(read("hello")["nonce"], v["session"]["extension_nonce"]);
    assert_eq!(read("challenge")["nonce"], v["session"]["engine_nonce"]);
    assert_eq!(read("challenge")["proof"], v["session"]["engine_proof"]);
    assert_eq!(read("prove")["proof"], v["session"]["extension_proof"]);
}

//! The smaller rules of the protocol: what a mode runs without asking, what
//! is refused at a limit, and that nothing printed holds a key.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::access::{AccessLevel, ToolGroup, group_refusal};
use galamay_protocol::auth::{
    self, Label, Party, Role, decode_b64_exact, decode_hex_exact, encode_b64, encode_hex,
};
use galamay_protocol::wire::{
    Activity, ActivityKind, ApprovalMode, Attachment, ClosedCause, CommandClass,
    MAX_ATTACHMENT_BYTES, MAX_CAUSE_CHARS, MAX_PROMPT_CHARS, MAX_PROMPT_NAME_CHARS, MAX_PROMPTS,
    MAX_PROMPTS_CHARS, Risk, SavedPrompt, check_prompts,
};

#[test]
fn a_mode_runs_without_asking_only_what_its_rule_says() {
    use ApprovalMode::{AcceptEdits, Auto, Bypass, Manual};
    use Risk::{Delete, External, Overwrite, Run, Write};
    // (mode, risk, after reading nothing, after reading file content)
    let table = [
        (Manual, Write, false, false),
        (Manual, Run, false, false),
        (AcceptEdits, Write, true, true),
        (AcceptEdits, Overwrite, true, false),
        (AcceptEdits, Delete, false, false),
        (AcceptEdits, Run, false, false),
        (AcceptEdits, External, false, false),
        (Auto, Write, true, true),
        (Auto, Overwrite, true, true),
        (Auto, Delete, true, false),
        (Auto, Run, false, false),
        (Auto, External, false, false),
        (Bypass, Delete, true, true),
        (Bypass, Run, true, true),
    ];
    for (mode, risk, clean, read) in table {
        assert_eq!(mode.allows(risk, false), clean, "{mode:?} {risk:?}");
        assert_eq!(mode.allows(risk, true), read, "{mode:?} {risk:?} tainted");
    }
    assert_eq!(
        [Manual, AcceptEdits, Auto, Bypass].map(ApprovalMode::label),
        ["Manual", "Accept edits", "Auto", "Bypass"]
    );
}

#[test]
fn refusals_name_the_level_and_the_group_in_words() {
    assert_eq!(
        AccessLevel::ALL.map(AccessLevel::label),
        ["Read only", "Read and write", "Full"]
    );
    for group in ToolGroup::ALL {
        let said = group_refusal("x.y", group);
        assert!(
            said.starts_with("Not run:") && said.contains(group.words()) && said.contains("`x.y`"),
            "{said}"
        );
    }
}

#[test]
fn a_class_of_a_command_and_a_closed_cause_read_as_they_are_written() {
    for (class, wire, label) in [
        (CommandClass::Safe, "safe", "Safe"),
        (CommandClass::Caution, "caution", "Caution"),
        (CommandClass::Dangerous, "dangerous", "Dangerous"),
    ] {
        assert_eq!((class.as_str(), class.label()), (wire, label));
    }
    for (text, cause) in [
        ("none_open", ClosedCause::NoneOpen),
        ("expired", ClosedCause::Expired),
        ("replaced", ClosedCause::Replaced),
        ("cancelled", ClosedCause::Cancelled),
        ("used", ClosedCause::Used),
        ("attempts", ClosedCause::Attempts),
        ("all_started", ClosedCause::AllStarted),
        ("finishing", ClosedCause::Finishing),
        ("unfinished", ClosedCause::Unfinished),
        ("locked", ClosedCause::Locked),
        ("something newer", ClosedCause::NotKnown),
    ] {
        assert_eq!(ClosedCause::try_from(text.to_owned()), Ok(cause), "{text}");
    }
    assert!(ClosedCause::try_from("x".repeat(MAX_CAUSE_CHARS + 1)).is_err());
}

#[test]
fn an_attachment_that_could_name_a_path_or_does_not_match_its_form_is_refused() {
    let good = Attachment {
        id: "a1".into(),
        name: "shot-1.png".into(),
        mime: "image/png".into(),
        bytes: 3,
        sha256: "0f".repeat(32),
    };
    assert_eq!(good.check(), Ok(()));
    let bad = |change: fn(&mut Attachment)| {
        let mut a = good.clone();
        change(&mut a);
        assert!(a.check().is_err(), "{a:?}");
    };
    bad(|a| a.id = String::new());
    bad(|a| a.id = "A1".into());
    bad(|a| a.id = "a".repeat(17));
    bad(|a| a.name = " ".into());
    bad(|a| a.name = "../x".into());
    bad(|a| a.name = "a\\b".into());
    bad(|a| a.name = "a\nb".into());
    bad(|a| a.name = "c:".into());
    bad(|a| a.name = "x".repeat(10_000));
    bad(|a| a.mime = "x".repeat(10_000));
    bad(|a| a.bytes = MAX_ATTACHMENT_BYTES + 1);
    bad(|a| a.sha256 = "0F".repeat(32));
    bad(|a| a.sha256 = "0f".repeat(31));
}

#[test]
fn a_list_of_prompts_past_a_limit_is_refused() {
    let prompt = |name: &str, text: &str| SavedPrompt {
        name: name.into(),
        text: text.into(),
    };
    assert_eq!(
        check_prompts(&[prompt("a-1_b", "one\n\ttwo {input}")]),
        Ok(())
    );
    let refused = |list: Vec<SavedPrompt>, why: &str| {
        let e = check_prompts(&list).unwrap_err();
        assert!(e.contains(why), "{e}");
    };
    refused(
        (0..=MAX_PROMPTS)
            .map(|n| prompt(&format!("p{n}"), "x"))
            .collect(),
        "more than",
    );
    for name in ["", "A", "a b", &"a".repeat(MAX_PROMPT_NAME_CHARS + 1)] {
        refused(vec![prompt(name, "x")], "name must be");
    }
    refused(vec![prompt("a", "x"), prompt("a", "y")], "two prompts");
    refused(vec![prompt("a", " \n ")], "no text");
    refused(vec![prompt("a", "x\u{1b}y")], "not text");
    refused(
        vec![prompt("a", &"x".repeat(MAX_PROMPT_CHARS + 1))],
        "longer than",
    );
    let many = MAX_PROMPTS_CHARS / MAX_PROMPT_CHARS + 1;
    refused(
        (0..many)
            .map(|n| prompt(&format!("p{n}"), &"x".repeat(MAX_PROMPT_CHARS)))
            .collect(),
        "together",
    );
}

#[test]
fn only_what_waits_for_the_page_is_said_to_wait_for_a_hidden_tab() {
    use ActivityKind::{Paused, Running, TypingResults, WaitingForAi, WaitingForChat};
    let activity = |kind| Activity {
        kind,
        text: "Waiting".into(),
        why: None,
    };
    for kind in [WaitingForAi, WaitingForChat, TypingResults] {
        assert!(
            activity(kind).with_tab_hidden(true).why.is_some(),
            "{kind:?}"
        );
        assert!(
            activity(kind).with_tab_hidden(false).why.is_none(),
            "{kind:?}"
        );
    }
    for kind in [Running, Paused] {
        assert!(
            activity(kind).with_tab_hidden(true).why.is_none(),
            "{kind:?}"
        );
    }
}

#[test]
fn nothing_printed_of_an_exchange_holds_its_secrets() {
    let engine = Party::from_parts(Role::Engine, b"123456", b"ci", b"sid", b"a", b"b", &[7; 64]);
    let extension = Party::from_parts(
        Role::Extension,
        b"123456",
        b"ci",
        b"sid",
        b"a",
        b"b",
        &[9; 64],
    );
    let (engine, extension) = (engine.unwrap(), extension.unwrap());
    let keys = engine.finish(&extension.share()).unwrap();
    for said in [format!("{engine:?}"), format!("{keys:?}")] {
        assert!(!said.contains("123456"), "{said}");
        for secret in [&keys.link_key[..], &keys.shared[..], &keys.mac_key[..8]] {
            assert!(!said.contains(&encode_hex(secret)), "{said}");
            assert!(!said.contains(&format!("{:?}", &secret[..4]).replace(']', "")));
        }
    }
    // One's own share handed back is refused.
    assert!(engine.finish(&engine.share()).is_none());
    assert!(engine.finish(&[0; 32]).is_none());
    assert!(engine.finish(&[0xff; 32]).is_none());
    assert_eq!(Label::ALL.map(Label::as_str).len(), 2);
    assert_ne!(Label::LinkEngine.as_str(), Label::LinkExtension.as_str());
    // A preview's token differs with the card and with what is shown.
    let token = auth::preview_digest("c1", b"fields");
    assert_ne!(token, auth::preview_digest("c2", b"fields"));
    assert_ne!(token, auth::preview_digest("c1", b"other"));
    assert_ne!(token, auth::preview_digest("c", b"1fields"));
}

#[test]
fn every_value_has_one_spelling() {
    let bytes = [1u8, 2, 3, 250];
    let text = encode_b64(&bytes);
    assert_eq!(decode_b64_exact::<4>(&text), Some(bytes));
    // The same bytes with a spare bit set in the last character.
    let mut other = text.clone().into_bytes();
    let last = other.len() - 1;
    other[last] += 1;
    assert_eq!(
        decode_b64_exact::<4>(&String::from_utf8(other).unwrap()),
        None
    );
    // Two bytes end in three characters, with two spare bits.
    let two = encode_b64(&[1u8, 2]);
    assert_eq!(decode_b64_exact::<2>(&two), Some([1, 2]));
    assert_eq!(decode_b64_exact::<2>(&format!("{}J", &two[..2])), None);
    for bad in ["", "AAAA", "A*AAAA", "AAAAAAA"] {
        assert_eq!(decode_b64_exact::<4>(bad), None, "{bad}");
    }
    assert_eq!(decode_hex_exact::<2>("0aFF"), Some([10, 255]));
    for bad in ["0a", "0aFg", "0aFF0"] {
        assert_eq!(decode_hex_exact::<2>(bad), None, "{bad}");
    }
}

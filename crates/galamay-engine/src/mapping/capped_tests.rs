//! The sentence a card adds when Bypass does not count for its call.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_node::{Planned, Verdict};
use galamay_protocol::wire::{Bytes32, CallPreview, Risk};

use super::*;

fn plan(reason: &str) -> Planned {
    Planned {
        call_id: "c1".into(),
        tool: "fs.delete".into(),
        verdict: Verdict::NeedsApproval,
        reason: reason.into(),
        kind: Some(Kind::Delete),
        reversible: true,
        summary: "Delete a.txt".into(),
        effects: Vec::new(),
        contents: None,
        tainted: true,
        moves_folder: false,
        always_asks: false,
        critical: false,
        auto_allow: false,
        auto_run: None,
        content: None,
        command: None,
        external: None,
        run: None,
    }
}

fn preview(reason: &str) -> CallPreview {
    CallPreview {
        call_id: "c1".into(),
        tool: "fs.delete".into(),
        summary: "Delete a.txt".into(),
        risk: Risk::Delete,
        reversible: true,
        reason: reason.into(),
        effects: Vec::new(),
        preview: Bytes32::new([0; 32]),
        contents: None,
        content: None,
        command: None,
        external: None,
        extra: None,
    }
}

#[test]
fn a_preview_that_would_not_fit_is_left_as_it_was() {
    // One whose summary is past its limit is no preview at all.
    let (mut p, mut pv) = (plan("It asks."), preview("It asks."));
    pv.summary = "x".repeat(MAX_SUMMARY_CHARS + 1);
    assert!(!say_why_capped(CAPPED_WHY, "k", &mut p, &mut pv));
    assert_eq!(
        (p.reason.as_str(), pv.reason.as_str()),
        ("It asks.", "It asks.")
    );
    // Nor is it said twice.
    let said = format!("It asks. {CAPPED_WHY}");
    let (mut p, mut pv) = (plan(&said), preview(&said));
    assert!(!say_why_capped(CAPPED_WHY, "k", &mut p, &mut pv));
    assert_eq!(p.reason, said);
}

#[test]
fn a_long_reason_makes_room_for_the_sentence() {
    let long = "x".repeat(MAX_SUMMARY_CHARS);
    let (mut p, mut pv) = (plan(&long), preview(&long));
    pv.effects.push(
        effect(&galamay_node::Effect {
            op: "delete".into(),
            from: Some("C:/a.txt".into()),
            to: None,
        })
        .unwrap(),
    );
    assert!(say_why_capped(CAPPED_WHY, "k", &mut p, &mut pv));
    assert!(p.reason.ends_with(CAPPED_WHY), "{}", p.reason);
    assert_eq!(p.reason.chars().count(), MAX_SUMMARY_CHARS);
    assert_eq!(pv.reason, p.reason);
    assert_eq!(Some(pv.preview), preview_token("k", &pv));
}

#[test]
fn the_sentence_is_taken_back_and_the_preview_signed_again() {
    let (mut p, mut pv) = (plan("It asks."), preview("It asks."));
    pv.preview = preview_token("k", &pv).unwrap();
    let before = pv.clone();
    assert!(say_why_capped(CAPPED_WHY, "k", &mut p, &mut pv));
    assert!(unsay_why_capped("k", &mut p, &mut pv));
    assert_eq!(p.reason, "It asks.");
    assert_eq!(pv, before);
    // Nothing to take back: nothing changes.
    assert!(!unsay_why_capped("k", &mut p, &mut pv));
    assert_eq!(pv, before);
}

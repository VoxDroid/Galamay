//! Effects with a path missing, plans with too many paths, and empty details.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::MAX_CARD_PATHS;

use super::*;

fn effect_of(op: &str, from: Option<&str>, to: Option<&str>) -> NodeEffect {
    NodeEffect {
        op: op.into(),
        from: from.map(Into::into),
        to: to.map(Into::into),
    }
}

#[test]
fn a_move_without_both_paths_has_no_wire_form() {
    for (from, to) in [(None, Some("b")), (Some("a"), None)] {
        assert_eq!(effect(&effect_of("move", from, to)), None);
    }
}

#[test]
fn an_empty_text_gives_no_detail() {
    assert!(text_detail(DetailKind::Text, "").is_none());
}

#[test]
fn a_card_never_shows_only_some_of_a_plans_paths() {
    let planned = |n: usize| Planned {
        call_id: "c1".into(),
        tool: "fs.write".into(),
        verdict: Verdict::Allowed,
        reason: String::new(),
        kind: None,
        reversible: false,
        summary: "write".into(),
        effects: vec![effect_of("write", None, Some("a")); n],
        contents: None,
        tainted: false,
        moves_folder: false,
        always_asks: false,
        critical: false,
        auto_allow: false,
        auto_run: None,
        content: None,
        command: None,
        external: None,
        run: None,
    };
    assert_eq!(
        card_paths(&planned(MAX_CARD_PATHS)).unwrap().len(),
        MAX_CARD_PATHS
    );
    assert_eq!(card_paths(&planned(MAX_CARD_PATHS + 1)), None);
}

//! Mapping between the node's plans and outcomes and the wire's cards,
//! previews and result blocks (sections 3 and 5).

use galamay_node::{
    Effect as NodeEffect, FolderContents as NodeContents, Kind, Outcome, Planned, Status, Verdict,
};
use galamay_protocol::auth;
use galamay_protocol::parse::Call;
use galamay_protocol::text::{MAX_PREAMBLE_CHARS, ResultStatus, ToolResult};
use galamay_protocol::wire::{
    ApprovalMode, Bytes32, CallPreview, Card, CardDetail, CardStatus, DetailKind, Effect, EffectOp,
    FolderContents, MAX_CARD_PATH_CHARS, MAX_CARD_PATHS, Risk,
};

/// Longest card detail text, in characters. Cards go to the side panel,
/// whose frames are limited to 1 MiB like ours.
pub(crate) const MAX_DETAIL_CHARS: usize = 4000;
/// Longest `raw` text of a card, in characters (an `fs.write` call can carry
/// megabytes of content).
pub(crate) const MAX_RAW_CHARS: usize = 4000;
/// Longest summary, in characters: the node's own bound, so a summary is
/// never cut by the engine.
pub(crate) const MAX_SUMMARY_CHARS: usize = galamay_node::PREVIEW_TEXT_CHARS;

/// Cuts `s` to at most `max` characters; a cut text ends with an ellipsis.
pub(crate) fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        None => s.to_owned(),
        Some((end, _)) => {
            let keep = s[..end]
                .char_indices()
                .nth(max.saturating_sub(1))
                .map_or(end, |(i, _)| i);
            let mut out = s[..keep].to_owned();
            out.push('\u{2026}');
            out
        }
    }
}

/// The risk of a call that needs approval, from the node's kind.
pub(crate) fn risk(kind: Option<Kind>) -> Option<Risk> {
    match kind? {
        Kind::Write => Some(Risk::Write),
        Kind::Overwrite => Some(Risk::Overwrite),
        Kind::Delete => Some(Risk::Delete),
        Kind::Run => Some(Risk::Run),
        Kind::External => Some(Risk::External),
        Kind::Read => None,
    }
}

/// One node effect as a wire effect (section 3): `copy` and `move` carry
/// `from` and `to`; every other operation carries `path`. An operation
/// the wire does not know, or a missing path, has no wire form.
pub(crate) fn effect(e: &NodeEffect) -> Option<Effect> {
    let (op, two) = match e.op.as_str() {
        "list" => (EffectOp::List, false),
        "stat" => (EffectOp::Stat, false),
        "read" => (EffectOp::Read, false),
        "mkdir" => (EffectOp::Mkdir, false),
        "write" => (EffectOp::Write, false),
        "overwrite" => (EffectOp::Overwrite, false),
        "copy" => (EffectOp::Copy, true),
        "move" => (EffectOp::Move, true),
        "delete" => (EffectOp::Delete, false),
        "run" => (EffectOp::Run, false),
        "call" => (EffectOp::Call, false),
        _ => return None,
    };
    if two {
        Some(Effect {
            op,
            path: None,
            from: Some(e.from.clone()?),
            to: Some(e.to.clone()?),
        })
    } else {
        let path = e.to.clone().or_else(|| e.from.clone())?;
        Some(Effect {
            op,
            path: Some(path),
            from: None,
            to: None,
        })
    }
}

/// The node's folder contents as the wire carries them: unchanged.
pub(crate) fn contents(c: &NodeContents) -> FolderContents {
    FolderContents {
        files: c.files,
        folders: c.folders,
        bytes: c.bytes,
        sample: c.sample.clone(),
        more: c.more,
        complete: c.complete,
    }
}

/// The preview token of section 3: SHA-256 over the label, the card id and
/// the preview's other fields as compact JSON in field order. Two previews
/// that differ in anything shown have different tokens; the same call in a
/// later step has another card id, so another token.
pub(crate) fn preview_token(card_id: &str, p: &CallPreview) -> Option<Bytes32> {
    let mut unsigned = p.clone();
    unsigned.preview = Bytes32::new([0; 32]);
    serde_json::to_vec(&unsigned)
        .ok()
        .map(|fields| Bytes32::new(auth::preview_digest(card_id, &fields)))
}

/// The approval preview of a planned call, with its preview token for
/// `card_id`. `None` when the plan cannot be shown faithfully (no risk, an
/// effect without a wire form, or texts beyond the frame-size limits of
/// section 3); such a call is never offered and never runs (fail closed).
#[cfg(test)]
pub(crate) fn preview(p: &Planned, card_id: &str) -> Option<CallPreview> {
    preview_with(p, card_id, None)
}

/// [`preview`], with what the desktop app shows of a clipboard or screen
/// tool's call beyond text. It is part of what the token names.
pub(crate) fn preview_with(
    p: &Planned,
    card_id: &str,
    extra: Option<galamay_protocol::wire::ExtraPreview>,
) -> Option<CallPreview> {
    if p.verdict != Verdict::NeedsApproval {
        return None;
    }
    let risk = risk(p.kind)?;
    let effects = p.effects.iter().map(effect).collect::<Option<Vec<_>>>()?;
    if effects.is_empty() {
        return None;
    }
    // Summary and reason are passed on exactly as the node wrote them; one
    // beyond the node's bound fails `preview_fits` instead of being cut.
    let pv = CallPreview {
        call_id: p.call_id.clone(),
        tool: p.tool.clone(),
        summary: p.summary.clone(),
        risk,
        reversible: p.reversible,
        reason: p.reason.clone(),
        effects,
        preview: Bytes32::new([0; 32]),
        contents: p.contents.as_ref().map(contents),
        content: p.content.clone(),
        command: p.command.clone(),
        external: p.external.clone(),
        extra,
    };
    // Within the limits every approval frame is sized from (section 3,
    // "Frame size"); a preview beyond them is not offered.
    if !crate::frames::preview_fits(&pv) {
        return None;
    }
    preview_token(card_id, &pv).map(|preview| CallPreview { preview, ..pv })
}

/// Why a call asks although the mode reads Bypass.
pub(crate) const CAPPED_WHY: &str =
    "Bypass does not count here: you did not type the message this answers.";
/// The same for a call of a connected program.
pub(crate) const PROGRAM_WHY: &str = "Bypass does not count for a connected program.";

/// Adds `why`, one of the two above, to the reason of a call offered for approval, in its
/// plan and in its preview, which is signed again. False, with both left as
/// they were, when it says so already or the longer preview would not fit.
pub(crate) fn say_why_capped(
    why: &str,
    card_id: &str,
    plan: &mut Planned,
    preview: &mut CallPreview,
) -> bool {
    if plan.reason.ends_with(why) {
        return false;
    }
    let room = MAX_SUMMARY_CHARS - why.len() - 1;
    let reason = format!("{} {why}", crate::frames::clip_middle(&plan.reason, room));
    let mut longer = CallPreview {
        reason: reason.clone(),
        ..preview.clone()
    };
    let token = crate::frames::preview_fits(&longer)
        .then(|| preview_token(card_id, &longer))
        .flatten();
    let Some(token) = token else {
        return false;
    };
    longer.preview = token;
    *preview = longer;
    plan.reason = reason;
    true
}

/// Takes what [`say_why_capped`] added back out of a call that waits, once the mode is not
/// Bypass any more, and signs the preview again. False when it was not said.
pub(crate) fn unsay_why_capped(
    card_id: &str,
    plan: &mut Planned,
    preview: &mut CallPreview,
) -> bool {
    let said = [CAPPED_WHY, PROGRAM_WHY];
    let Some(reason) = said.iter().find_map(|w| plan.reason.strip_suffix(w)) else {
        return false;
    };
    let mut shorter = CallPreview {
        reason: reason.trim_end().to_owned(),
        ..preview.clone()
    };
    preview_token(card_id, &shorter)
        .map(|token| {
            shorter.preview = token;
            plan.reason.clone_from(&shorter.reason);
            *preview = shorter;
        })
        .is_some()
}

/// The card status for a plan verdict.
pub(crate) fn plan_status(v: Verdict) -> CardStatus {
    match v {
        Verdict::Allowed => CardStatus::Waiting,
        Verdict::NeedsApproval => CardStatus::NeedsApproval,
        Verdict::Blocked => CardStatus::Blocked,
    }
}

/// The card status for an outcome.
pub(crate) fn outcome_status(s: Status) -> CardStatus {
    match s {
        Status::Ok | Status::Running => CardStatus::Done,
        Status::Error => CardStatus::Failed,
        Status::Skipped => CardStatus::Skipped,
        Status::Denied => CardStatus::Denied,
        Status::Blocked => CardStatus::Blocked,
    }
}

/// The result-block status for an outcome.
pub(crate) fn result_status(s: Status) -> ResultStatus {
    match s {
        Status::Ok => ResultStatus::Ok,
        Status::Error => ResultStatus::Error,
        Status::Denied => ResultStatus::Denied,
        Status::Blocked => ResultStatus::Blocked,
        Status::Skipped => ResultStatus::Skipped,
        Status::Running => ResultStatus::Running,
    }
}

/// A text detail.
pub(crate) fn text_detail(kind: DetailKind, text: &str) -> Option<CardDetail> {
    if text.is_empty() {
        return None;
    }
    Some(CardDetail {
        kind,
        text: Some(clip(text, MAX_DETAIL_CHARS)),
        items: None,
    })
}

/// The `raw` text of a card: the call as the AI sent it, as compact JSON.
pub(crate) fn raw(call: &Call) -> String {
    clip(&call.to_value().to_string(), MAX_RAW_CHARS)
}

/// The first card of a call, made when its batch is accepted and before
/// the node planned it.
pub(crate) fn new_card(id: String, call: &Call) -> Card {
    Card {
        id,
        call_id: call.id.as_str().to_owned(),
        tool: clip(&call.tool, 64),
        summary: clip(&call.tool, MAX_SUMMARY_CHARS),
        status: CardStatus::Waiting,
        reversible: false,
        paths: None,
        detail: None,
        raw: Some(raw(call)),
        allowed_by_mode: None,
        skipped_after: None,
        started_at: None,
        ends_at: None,
        progress: None,
    }
}

/// The paths of a plan's effects as its approval preview shows them, in the
/// order of its effects, `from` before `to` (section 3, `Card.paths`).
/// `None` when the plan names no path, or when the paths break the card's
/// limits: they are never cut.
pub(crate) fn card_paths(p: &Planned) -> Option<Vec<String>> {
    let effects = p.effects.iter().map(effect).collect::<Option<Vec<_>>>()?;
    let paths: Vec<String> = effects
        .into_iter()
        .flat_map(|e| [e.path, e.from, e.to])
        .flatten()
        .collect();
    let fits = !paths.is_empty()
        && paths.len() <= MAX_CARD_PATHS
        && paths
            .iter()
            .all(|s| s.chars().count() <= MAX_CARD_PATH_CHARS);
    fits.then_some(paths)
}

/// Updates a card with the node's plan. The summary is the node's, unchanged
/// (it is cut in the middle only if it breaks the node's own bound, which
/// the node never does).
pub(crate) fn apply_plan(card: &mut Card, p: &Planned) {
    card.summary = crate::frames::clip_middle(&p.summary, MAX_SUMMARY_CHARS);
    card.paths = card_paths(p);
    card.reversible = p.reversible;
    card.status = plan_status(p.verdict);
    card.detail = match p.verdict {
        Verdict::Allowed => None,
        Verdict::NeedsApproval => text_detail(DetailKind::Text, &p.reason),
        Verdict::Blocked => text_detail(DetailKind::Error, &p.reason),
    };
}

/// Marks a card whose call the approval mode allowed without asking
/// (section 7, "Approval modes"). The card keeps `allowed_by_mode` whatever
/// happens to the call later.
pub(crate) fn allow_by_mode(card: &mut Card, mode: ApprovalMode) {
    card.status = CardStatus::Waiting;
    card.detail = text_detail(
        DetailKind::Text,
        &format!(
            "Allowed without asking: the approval mode is {}.",
            mode.label()
        ),
    );
    card.allowed_by_mode = Some(mode);
}

/// Updates a card with a call's outcome.
pub(crate) fn apply_outcome(card: &mut Card, o: &Outcome) {
    card.status = outcome_status(o.status);
    card.skipped_after = o.skipped_after.clone();
    let kind = if o.status == Status::Ok {
        DetailKind::Text
    } else {
        DetailKind::Error
    };
    card.detail = text_detail(kind, &o.body);
}

/// The results message of section 5 for a batch.
/// `home`: the home folder to write as `~` in the bodies, if any.
#[cfg(test)]
pub(crate) fn results_text(
    outcomes: &[Outcome],
    home: Option<&std::path::Path>,
    texts: (&str, &str),
    mask_secrets: bool,
) -> String {
    results_text_sized(
        outcomes,
        home,
        texts,
        mask_secrets,
        galamay_protocol::text::MAX_BODY_CHARS,
    )
}

/// [`results_text`] with each body limited to `body_chars` characters, the
/// size of the chat's site (section 5, "Result size per site").
pub(crate) fn results_text_sized(
    outcomes: &[Outcome],
    home: Option<&std::path::Path>,
    (preamble, processes): (&str, &str),
    mask_secrets: bool,
    body_chars: usize,
) -> String {
    // The one place where the text of every tool's result, and the news of
    // the processes, are made ready for the chat (section 5, "Masked
    // values").
    let bodies: Vec<String> = outcomes
        .iter()
        .map(|o| shown_body(o, home, mask_secrets))
        .collect();
    let blocks: Vec<ToolResult<'_>> = outcomes
        .iter()
        .zip(&bodies)
        .map(|(o, body)| ToolResult {
            id: &o.call_id,
            tool: &o.tool,
            status: result_status(o.status),
            body,
            more_hint: None,
        })
        .collect();
    let mut processes = match home {
        Some(h) => galamay_node::home_as_tilde(processes, h),
        None => processes.to_owned(),
    };
    if mask_secrets {
        if let Some(m) = crate::mask::mask_for_chat(&processes, false, MAX_PREAMBLE_CHARS) {
            processes = m;
        }
    }
    galamay_protocol::text::results_message_sized(&blocks, preamble, &processes, body_chars)
}

/// The text of one result as it is typed into the chat: the home folder as
/// `~`, secrets masked (with the line that says so), before the cut and the
/// escaping of section 5. The control server shows exactly this.
pub(crate) fn shown_body(
    o: &Outcome,
    home: Option<&std::path::Path>,
    mask_secrets: bool,
) -> String {
    let body = match home {
        Some(h) => galamay_node::result_body_for_ai(&o.tool, o.status == Status::Ok, &o.body, h),
        None => o.body.clone(),
    };
    if !mask_secrets {
        return body;
    }
    let file = o.tool.starts_with("fs.");
    crate::mask::mask_for_chat(&body, file, galamay_protocol::text::MAX_BODY_CHARS).unwrap_or(body)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn planned(verdict: Verdict, kind: Option<Kind>, effects: Vec<NodeEffect>) -> Planned {
        Planned {
            call_id: "c1".into(),
            tool: "fs.move".into(),
            verdict,
            reason: "why".into(),
            kind,
            reversible: true,
            summary: "Move a to b".into(),
            effects,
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
        }
    }

    fn eff(op: &str, from: Option<&str>, to: Option<&str>) -> NodeEffect {
        NodeEffect {
            op: op.into(),
            from: from.map(Into::into),
            to: to.map(Into::into),
        }
    }

    #[test]
    fn move_and_copy_effects_keep_from_and_to() {
        let e = effect(&eff("move", Some("C:/a"), Some("C:/b"))).unwrap();
        assert_eq!(e.op, EffectOp::Move);
        assert_eq!(e.from.as_deref(), Some("C:/a"));
        assert_eq!(e.to.as_deref(), Some("C:/b"));
        assert_eq!(e.path, None);
        let e = effect(&eff("copy", Some("C:/a"), Some("C:/b"))).unwrap();
        assert_eq!(e.op, EffectOp::Copy);
    }

    #[test]
    fn single_path_effects_use_path() {
        assert_eq!(
            effect(&eff("mkdir", None, Some("C:/d")))
                .unwrap()
                .path
                .as_deref(),
            Some("C:/d")
        );
        assert_eq!(
            effect(&eff("write", None, Some("C:/f")))
                .unwrap()
                .path
                .as_deref(),
            Some("C:/f")
        );
        assert_eq!(
            effect(&eff("overwrite", None, Some("C:/f")))
                .unwrap()
                .path
                .as_deref(),
            Some("C:/f")
        );
        assert_eq!(
            effect(&eff("delete", Some("C:/f"), None))
                .unwrap()
                .path
                .as_deref(),
            Some("C:/f")
        );
    }

    #[test]
    fn reading_effects_use_path() {
        for (op, want) in [
            ("list", EffectOp::List),
            ("stat", EffectOp::Stat),
            ("read", EffectOp::Read),
        ] {
            let e = effect(&eff(op, Some("C:/a"), None)).unwrap();
            assert_eq!(e.op, want);
            assert_eq!(e.path.as_deref(), Some("C:/a"));
            assert_eq!((e.from, e.to), (None, None));
        }
    }

    #[test]
    fn wire_effects_have_the_shape_the_protocol_decodes() {
        for e in [
            eff("move", Some("C:/a"), Some("C:/b")),
            eff("delete", Some("C:/a"), None),
            eff("list", Some("C:/a"), None),
            eff("mkdir", None, Some("C:/d")),
        ] {
            let w = effect(&e).unwrap();
            let text = serde_json::to_string(&w).unwrap();
            let back: Effect = serde_json::from_str(&text).unwrap();
            assert_eq!(back, w);
        }
    }

    #[test]
    fn unknown_or_incomplete_effects_are_refused() {
        assert!(effect(&eff("format", Some("C:/a"), None)).is_none());
        assert!(effect(&eff("move", Some("C:/a"), None)).is_none());
        assert!(effect(&eff("delete", None, None)).is_none());
    }

    #[test]
    fn preview_requires_a_risk_and_mappable_effects() {
        let ok = planned(
            Verdict::NeedsApproval,
            Some(Kind::Write),
            vec![eff("move", Some("C:/a"), Some("C:/b"))],
        );
        let p = preview(&ok, "t1:1:c1").unwrap();
        assert_eq!(p.risk, Risk::Write);
        assert_eq!(p.effects.len(), 1);
        assert_eq!(p.contents, None);
        let read = planned(
            Verdict::NeedsApproval,
            Some(Kind::Read),
            vec![eff("move", Some("C:/a"), Some("C:/b"))],
        );
        assert!(preview(&read, "t1:1:c1").is_none());
        let none = planned(Verdict::NeedsApproval, Some(Kind::Write), vec![]);
        assert!(preview(&none, "t1:1:c1").is_none());
        let bad = planned(
            Verdict::NeedsApproval,
            Some(Kind::Delete),
            vec![eff("shred", Some("C:/a"), None)],
        );
        assert!(preview(&bad, "t1:1:c1").is_none());
        let allowed = planned(
            Verdict::Allowed,
            Some(Kind::Write),
            vec![eff("move", Some("C:/a"), Some("C:/b"))],
        );
        assert!(preview(&allowed, "t1:1:c1").is_none());
    }

    fn folder() -> NodeContents {
        NodeContents {
            files: 4,
            folders: 1,
            bytes: 1300,
            sample: vec!["a/".into(), "a/\\u{202E}b.txt".into()],
            more: 3,
            complete: true,
        }
    }

    #[test]
    fn folder_contents_are_carried_unchanged() {
        let mut p = planned(
            Verdict::NeedsApproval,
            Some(Kind::Delete),
            vec![eff("delete", Some("C:/a"), None)],
        );
        p.contents = Some(folder());
        let pv = preview(&p, "t1:1:c1").unwrap();
        let c = pv.contents.clone().unwrap();
        assert_eq!(
            (c.files, c.folders, c.bytes, c.more, c.complete),
            (4, 1, 1300, 3, true)
        );
        assert_eq!(c.sample, folder().sample);
        // The node's own serde form and the wire's are the same JSON.
        assert_eq!(
            serde_json::to_value(&c).unwrap(),
            serde_json::to_value(folder()).unwrap()
        );
    }

    #[test]
    fn the_preview_token_names_everything_shown_and_the_card() {
        let mut p = planned(
            Verdict::NeedsApproval,
            Some(Kind::Delete),
            vec![eff("delete", Some("C:/a"), None)],
        );
        p.contents = Some(folder());
        let base = preview(&p, "t1:1:c1").unwrap();
        assert_eq!(preview(&p, "t1:1:c1").unwrap().preview, base.preview);
        assert_ne!(preview(&p, "t1:2:c1").unwrap().preview, base.preview);
        let mut changed = p.clone();
        changed.summary = "Delete b".into();
        assert_ne!(preview(&changed, "t1:1:c1").unwrap().preview, base.preview);
        let mut changed = p.clone();
        changed.contents.as_mut().unwrap().files = 5;
        assert_ne!(preview(&changed, "t1:1:c1").unwrap().preview, base.preview);
        let mut changed = p.clone();
        changed.effects = vec![eff("delete", Some("C:/b"), None)];
        assert_ne!(preview(&changed, "t1:1:c1").unwrap().preview, base.preview);
        assert_eq!(
            preview_token("t1:1:c1", &base).unwrap(),
            base.preview,
            "the token does not depend on the token field itself"
        );
    }

    #[test]
    fn risks_follow_kinds() {
        assert_eq!(risk(Some(Kind::Write)), Some(Risk::Write));
        assert_eq!(risk(Some(Kind::Overwrite)), Some(Risk::Overwrite));
        assert_eq!(risk(Some(Kind::Delete)), Some(Risk::Delete));
        assert_eq!(risk(Some(Kind::Read)), None);
        assert_eq!(risk(None), None);
    }

    #[test]
    fn skipped_shows_as_skipped_card_and_skipped_result() {
        assert_eq!(outcome_status(Status::Skipped), CardStatus::Skipped);
        assert_eq!(result_status(Status::Skipped), ResultStatus::Skipped);
        assert_eq!(outcome_status(Status::Ok), CardStatus::Done);
        assert_eq!(outcome_status(Status::Denied), CardStatus::Denied);
        assert_eq!(outcome_status(Status::Blocked), CardStatus::Blocked);
        assert_eq!(outcome_status(Status::Error), CardStatus::Failed);
    }

    #[test]
    fn plan_verdicts_map_to_card_statuses() {
        assert_eq!(plan_status(Verdict::Allowed), CardStatus::Waiting);
        assert_eq!(
            plan_status(Verdict::NeedsApproval),
            CardStatus::NeedsApproval
        );
        assert_eq!(plan_status(Verdict::Blocked), CardStatus::Blocked);
    }

    #[test]
    fn clip_counts_characters_and_marks_the_cut() {
        assert_eq!(clip("abc", 3), "abc");
        assert_eq!(clip("abcd", 3).chars().count(), 3);
        assert!(clip("abcd", 3).ends_with('\u{2026}'));
        assert_eq!(clip(&"\u{0436}".repeat(10), 4).chars().count(), 4);
        assert_eq!(clip("", 0), "");
    }

    #[test]
    fn card_raw_and_detail_are_bounded() {
        let mut args = serde_json::Map::new();
        args.insert("content".into(), "x".repeat(100_000).into());
        let call = Call {
            id: galamay_protocol::CallId::new("c1").unwrap(),
            tool: "fs.write".into(),
            args,
        };
        let mut card = new_card("t:1:c1".into(), &call);
        assert!(card.raw.as_ref().unwrap().chars().count() <= MAX_RAW_CHARS);
        apply_outcome(
            &mut card,
            &Outcome {
                call_id: "c1".into(),
                tool: "fs.write".into(),
                status: Status::Error,
                body: "e".repeat(100_000),
                step: None,
                skipped_after: None,
            },
        );
        let d = card.detail.unwrap();
        assert_eq!(d.kind, DetailKind::Error);
        assert!(d.text.unwrap().chars().count() <= MAX_DETAIL_CHARS);
    }

    #[test]
    fn a_result_that_is_cut_still_ends_with_the_masking_line() {
        let body = format!(
            "TOKEN=abcdefgh12345678\n{}",
            "some more text\n".repeat(2_000)
        );
        let o = |tool: &str| Outcome {
            call_id: "c1".into(),
            tool: tool.into(),
            status: Status::Ok,
            body: body.clone(),
            step: None,
            skipped_after: None,
        };
        let text = results_text(&[o("fs.read")], None, ("", ""), true);
        let block = &text[text.find("[result id=c1").unwrap()..text.find("[/result]").unwrap()];
        assert!(
            block.trim_end().ends_with("The file on disk is unchanged."),
            "{block}"
        );
        assert!(block.contains("more characters were left out."), "{block}");
        assert!(!block.contains("abcdefgh12345678"));
        // Not about a file: no second sentence.
        let text = results_text(&[o("proc.read")], None, ("", ""), true);
        let block = &text[text.find("[result id=c1").unwrap()..text.find("[/result]").unwrap()];
        assert!(
            block
                .trim_end()
                .ends_with("Galamay masked 1 value that looks like a secret."),
            "{block}"
        );
        // Off: nothing masked, cut as before.
        let text = results_text(&[o("proc.read")], None, ("", ""), false);
        assert!(text.contains("abcdefgh12345678"));
        assert!(!text.contains("Galamay masked"));
        // The news of processes is masked too.
        let text = results_text(
            &[],
            None,
            ("", "p1 echo TOKEN=abcdefgh12345678: running\n"),
            true,
        );
        assert!(!text.contains("abcdefgh12345678"), "{text}");
        assert!(text.contains("[masked by Galamay]"), "{text}");
    }
}

#[cfg(test)]
mod rest_tests;

#[cfg(test)]
mod capped_tests;

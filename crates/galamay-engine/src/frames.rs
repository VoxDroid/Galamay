//! Every engine message fits one frame (section 3, "Frame size").
//!
//! The bounds below are computed from the limits of the other crates and
//! checked against [`MAX_FRAME_BYTES`] when the engine is compiled. Lists
//! that can outgrow one frame (approval previews, cards) are split into
//! several messages, each holding as many items as fit; texts that have no
//! limit of their own are cut. [`encode_checked`] is the last guard: a frame
//! over the limit is never sent.

use galamay_node::{CONTENTS_SAMPLE, PLANNED_TEXT_MAX};
use galamay_protocol::parse::{MAX_CALL_ID_CHARS, MAX_TOOL_CHARS};
use galamay_protocol::text::MAX_MESSAGE_CHARS;
use galamay_protocol::wire::{
    CallPreview, Card, EngineMessage, EngineMessage as M, Envelope, MAX_CARD_PATH_CHARS,
    MAX_CARD_PATHS, MAX_FRAME_BYTES, MAX_UNDO_FAILURES_LISTED, TabId,
    UndoFailure as WireUndoFailure, encode,
};
use serde::Serialize;

use crate::mapping::{MAX_DETAIL_CHARS, MAX_RAW_CHARS, MAX_SUMMARY_CHARS, clip};

/// Most bytes JSON writes for one character: a control character becomes
/// `\u001f`. A 4-byte UTF-8 character is one character, so 6 covers it.
pub(crate) const BYTES_PER_CHAR: usize = 6;

/// Most bytes of a message outside its lists and long texts: `v`, `type`,
/// `id`, `re`, `tab`, `task`, `part`, `parts`, numbers, field names and
/// punctuation.
pub(crate) const ENVELOPE_BYTES: usize = 2_048;

/// What is left of a frame for the lists and long texts of one message.
pub(crate) const BUDGET: usize = MAX_FRAME_BYTES - ENVELOPE_BYTES;

/// Most bytes of one `CallPreview` outside its call id, tool and texts:
/// field names, punctuation, `risk`, `reversible`, `preview`, the effects'
/// structure, the folder counts and the quotes of the sample entries.
const PREVIEW_FIXED_BYTES: usize = 1_280;

/// Most bytes of one `content` line outside its text: `{"op":"same",`, two
/// line numbers of up to 20 digits with their names, `"text":""` and the
/// braces and comma.
const CONTENT_LINE_FIXED_BYTES: usize = 80;

/// Most bytes of a preview's `content` (section 3): the field names, kind,
/// counts and `complete`, each line's fixed part, and every line's text.
const MAX_CONTENT_BYTES: usize = 128
    + galamay_protocol::wire::MAX_CONTENT_LINES * CONTENT_LINE_FIXED_BYTES
    + BYTES_PER_CHAR * galamay_protocol::wire::MAX_CONTENT_CHARS;

/// Most bytes of a preview's `command` outside its texts: the field names,
/// `background`, two numbers of up to 20 digits, `at_limit`, `class` and
/// the field names of `class_why` and of `input` or `terminal` (never both),
/// the braces.
const COMMAND_FIXED_BYTES: usize = 220;

/// Most bytes of a preview's `command` (section 3): the fixed part, the
/// quotes and comma of each argument, and the program, line, arguments and
/// `class_why`.
const MAX_COMMAND_BYTES: usize = COMMAND_FIXED_BYTES
    + 3 * galamay_protocol::wire::MAX_COMMAND_ARGS
    + BYTES_PER_CHAR
        * (galamay_protocol::wire::MAX_COMMAND_PROGRAM_CHARS
            + 2 * galamay_protocol::wire::MAX_COMMAND_LINE_CHARS
            + galamay_protocol::wire::MAX_COMMAND_CLASS_WHY_CHARS)
    // Letters, digits, `_` and `-` only: one byte each.
    + galamay_protocol::wire::MAX_COMMAND_NAME_CHARS;

/// The larger of `content` and `command`; a preview never has both.
const MAX_DETAIL_BYTES: usize = if MAX_CONTENT_BYTES > MAX_COMMAND_BYTES {
    MAX_CONTENT_BYTES
} else {
    MAX_COMMAND_BYTES
};

/// Most bytes of one `CallPreview` as JSON.
pub(crate) const MAX_PREVIEW_BYTES: usize = PREVIEW_FIXED_BYTES
    + BYTES_PER_CHAR * (PLANNED_TEXT_MAX + MAX_CALL_ID_CHARS + MAX_TOOL_CHARS)
    + MAX_DETAIL_BYTES;

/// Longest card id: `<task>:<step>:<call id>`, with a task id of at most 64
/// characters (the engine's own are 17) and a step of at most 10 digits.
pub(crate) const MAX_CARD_ID_CHARS: usize = 64 + 1 + 10 + 1 + MAX_CALL_ID_CHARS;

/// Most bytes of one `Card` outside its texts: field names, punctuation,
/// `status`, `reversible`, the detail's kind and the quotes and commas of
/// up to [`MAX_CARD_PATHS`] paths and of the detail's items. The detail's
/// `text` and items share its [`MAX_DETAIL_CHARS`] characters.
const CARD_FIXED_BYTES: usize = 800;

/// Most bytes of one `Card` as JSON.
pub(crate) const MAX_CARD_BYTES: usize = CARD_FIXED_BYTES
    + BYTES_PER_CHAR
        * (MAX_CARD_ID_CHARS
            + 2 * MAX_CALL_ID_CHARS
            + MAX_TOOL_CHARS
            + MAX_SUMMARY_CHARS
            + MAX_CARD_PATHS * MAX_CARD_PATH_CHARS
            + MAX_DETAIL_CHARS
            + MAX_RAW_CHARS
            + galamay_protocol::wire::MAX_PROGRESS_MESSAGE_CHARS);
const _: () = assert!(MAX_CARD_BYTES == 88_280);
const _: () = assert!(MAX_COMMAND_BYTES == 105_588);
const _: () = assert!(MAX_PREVIEW_BYTES == 209_300);

// The engine's limits are the receiver's (section 3, "Limits are strict on
// receipt"), so nothing it sends can be refused for its size.
const _: () = {
    use galamay_protocol::wire as w;
    assert!(MAX_DETAIL_CHARS == w::MAX_DETAIL_TEXT_CHARS);
    assert!(MAX_RAW_CHARS == w::MAX_RAW_CHARS);
    assert!(MAX_SUMMARY_CHARS == w::MAX_SUMMARY_CHARS);
    assert!(MAX_CARD_ID_CHARS == w::MAX_CARD_ID_CHARS);
    assert!(MAX_MESSAGE_CHARS == w::MAX_SEND_TEXT_CHARS);
    assert!(galamay_node::PREVIEW_TEXT_CHARS == w::MAX_SUMMARY_CHARS);
    assert!(galamay_node::PREVIEW_PATH_CHARS == w::MAX_EFFECT_PATH_CHARS);
    assert!(galamay_node::PREVIEW_PATH_CHARS == w::MAX_SAMPLE_ENTRY_CHARS);
    assert!(CONTENTS_SAMPLE == w::MAX_SAMPLE_ENTRIES);
    assert!(PLANNED_TEXT_MAX == w::MAX_PREVIEW_TEXT_CHARS);
};

/// Longest path of a listed undo failure, in characters.
pub(crate) use galamay_protocol::wire::MAX_UNDO_PATH_CHARS;
/// Longest reason of a listed undo failure, in characters.
pub(crate) use galamay_protocol::wire::MAX_UNDO_REASON_CHARS;
/// Most bytes of one listed undo failure outside its texts.
const UNDO_FAILURE_FIXED_BYTES: usize = 64;
/// Most bytes of one listed undo failure as JSON.
pub(crate) const MAX_UNDO_FAILURE_BYTES: usize =
    UNDO_FAILURE_FIXED_BYTES + BYTES_PER_CHAR * (MAX_UNDO_PATH_CHARS + MAX_UNDO_REASON_CHARS);

/// Longest `task_state.reason` and `error.message`, in characters.
pub(crate) use galamay_protocol::wire::MAX_NOTE_CHARS;

/// Longest instruction block, in characters. A folder that would make it
/// longer is not granted.
pub(crate) use galamay_protocol::wire::MAX_INSTRUCTIONS_CHARS;

// One preview and one card always fit a message on their own, with the
// comma that follows them; a full undo list fits; the texts fit.
const _: () = assert!(MAX_PREVIEW_BYTES < BUDGET);
const _: () = assert!(MAX_CARD_BYTES < BUDGET);
const _: () = assert!(MAX_UNDO_FAILURES_LISTED * (MAX_UNDO_FAILURE_BYTES + 1) <= BUDGET);
const _: () = assert!(BYTES_PER_CHAR * MAX_MESSAGE_CHARS <= BUDGET);
const _: () = assert!(
    BYTES_PER_CHAR * (MAX_INSTRUCTIONS_CHARS + galamay_protocol::wire::MAX_NOTES_CHARS) <= BUDGET
);
const _: () = assert!(BYTES_PER_CHAR * MAX_NOTE_CHARS <= BUDGET);

/// Fewest previews that always fit one `approval` (section 3 states it).
pub(crate) const MIN_PREVIEWS_PER_MESSAGE: usize = BUDGET / (MAX_PREVIEW_BYTES + 1);
const _: () = assert!(MIN_PREVIEWS_PER_MESSAGE >= 5);

/// Cuts `s` to at most `max` characters, keeping its start and end around
/// an ellipsis, so a long path still shows its file name.
pub(crate) fn clip_middle(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let head = (max - 1) / 2;
    let tail = max - 1 - head;
    let mut out: String = s.chars().take(head).collect();
    out.push('\u{2026}');
    out.extend(s.chars().skip(n - tail));
    out
}

fn op_chars<T: Serialize>(op: &T) -> usize {
    serde_json::to_value(op)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.chars().count()))
        .unwrap_or(PLANNED_TEXT_MAX)
}

fn chars(s: &str) -> usize {
    s.chars().count()
}

/// Whether a preview is within the limits a receiver checks and those
/// [`MAX_PREVIEW_BYTES`] is computed from. A preview that is not is never
/// offered (fail closed).
pub(crate) fn preview_fits(p: &CallPreview) -> bool {
    if p.check().is_err() {
        return false;
    }
    let mut text = chars(&p.summary) + chars(&p.reason);
    for e in &p.effects {
        text += op_chars(&e.op);
        for path in [&e.path, &e.from, &e.to].into_iter().flatten() {
            text += chars(path);
        }
    }
    if let Some(c) = &p.contents {
        text += c.sample.iter().map(|s| chars(s)).sum::<usize>();
    }
    text <= PLANNED_TEXT_MAX
}

/// Splits `items` into groups that each fit one message beside
/// [`ENVELOPE_BYTES`], keeping their order. Every group has at least one
/// item; by the bounds above a single item always fits.
pub(crate) fn pack<T: Serialize + Clone>(items: &[T]) -> Vec<Vec<T>> {
    let mut groups = Vec::new();
    let mut group: Vec<T> = Vec::new();
    let mut used = 0usize;
    for item in items {
        // The item and the comma after it.
        let len = serde_json::to_vec(item).map_or(BUDGET, |v| v.len()) + 1;
        if !group.is_empty() && used + len > BUDGET {
            groups.push(std::mem::take(&mut group));
            used = 0;
        }
        group.push(item.clone());
        used += len;
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

/// The `approval` messages for the waiting calls of one step: one without
/// part numbers when they fit, otherwise numbered parts in order.
#[cfg(test)]
pub(crate) fn approval_messages(
    tab: TabId,
    task: &str,
    calls: &[CallPreview],
) -> Vec<EngineMessage> {
    approval_messages_for(tab, task, calls, None)
}

/// [`approval_messages`], each carrying the access level of the task's chat.
pub(crate) fn approval_messages_for(
    tab: TabId,
    task: &str,
    calls: &[CallPreview],
    access: Option<galamay_protocol::access::AccessLevel>,
) -> Vec<EngineMessage> {
    let groups = pack(calls);
    if groups.len() <= 1 {
        return vec![M::Approval {
            tab,
            task: task.to_owned(),
            calls: groups.into_iter().next().unwrap_or_default(),
            part: None,
            parts: None,
            access,
        }];
    }
    let parts = groups.len() as u64;
    groups
        .into_iter()
        .zip(1u64..)
        .map(|(calls, part)| M::Approval {
            tab,
            task: task.to_owned(),
            calls,
            part: Some(part),
            parts: Some(parts),
            access,
        })
        .collect()
}

/// The `cards` messages for some cards of a task, as many cards in each as
/// fit.
pub(crate) fn card_messages(tab: TabId, task: &str, cards: &[Card]) -> Vec<EngineMessage> {
    pack(cards)
        .into_iter()
        .map(|cards| M::Cards {
            tab,
            task: task.to_owned(),
            cards,
        })
        .collect()
}

/// The undo failures as `undo_report` lists them: at most
/// [`MAX_UNDO_FAILURES_LISTED`], each shortened, and how many more there
/// are.
pub(crate) fn undo_failures(
    failed: Vec<galamay_node::UndoFailure>,
) -> (Vec<WireUndoFailure>, Option<u64>) {
    let more = failed.len().saturating_sub(MAX_UNDO_FAILURES_LISTED) as u64;
    let listed = failed
        .into_iter()
        .take(MAX_UNDO_FAILURES_LISTED)
        .map(|f| WireUndoFailure {
            step: u64::from(f.step),
            path: clip_middle(&f.path, MAX_UNDO_PATH_CHARS),
            reason: clip(&f.reason, MAX_UNDO_REASON_CHARS),
            kept: f.kept,
        })
        .collect();
    (listed, (more > 0).then_some(more))
}

/// Cuts the texts of a message that have no limit of their own: a task
/// state's reason and an error's message.
pub(crate) fn bounded(message: EngineMessage) -> EngineMessage {
    match message {
        M::TaskState {
            tab,
            task,
            state,
            reason,
            by_user,
            activity,
            todo,
        } => M::TaskState {
            tab,
            task,
            state,
            reason: reason.map(|r| clip(&r, MAX_NOTE_CHARS)),
            by_user,
            todo,
            activity: activity.map(|a| galamay_protocol::wire::Activity {
                kind: a.kind,
                text: clip(&a.text, galamay_protocol::wire::MAX_ACTIVITY_CHARS),
                why: a.why,
            }),
        },
        M::Error {
            re,
            code,
            message,
            cause,
        } => M::Error {
            re,
            code,
            message: clip(&message, MAX_NOTE_CHARS),
            cause,
        },
        other => other,
    }
}

/// Encodes a message after [`bounded`]. `Err` holds the encoded length
/// when the frame would be over [`MAX_FRAME_BYTES`] (or the encoding
/// failed, as 0): such a frame is never sent.
pub(crate) fn encode_checked(envelope: Envelope<EngineMessage>) -> Result<String, usize> {
    let Envelope { id, message } = envelope;
    encode(&Envelope::new(id, bounded(message)))
        .ok()
        .map_or(Err(0), |text| {
            if text.len() > MAX_FRAME_BYTES {
                Err(text.len())
            } else {
                Ok(text)
            }
        })
}

/// The warning shown when [`encode_checked`] refused a frame.
pub(crate) fn too_large_warning(kind: &str, len: usize) -> String {
    format!(
        "A `{kind}` message for the extension was {len} bytes, over the 1 MiB frame, and was not sent. This is a fault in Galamay; please report it."
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use galamay_node::{
        Effect as NodeEffect, FolderContents as NodeContents, Kind, Outcome, PREVIEW_TEXT_CHARS,
        Planned, Status, Verdict,
    };
    use galamay_protocol::CallId;
    use galamay_protocol::parse::Call;
    use galamay_protocol::text::format_error_message;
    use galamay_protocol::wire::MAX_PREVIEW_EFFECTS;
    use galamay_protocol::wire::{
        Bytes32, CardDetail, CardStatus, ClosedCause, DetailKind, Effect, EffectOp, ErrorCode,
        FolderContents, MessageId, Risk, TaskState, WireMessage as _, decode,
    };

    use crate::mapping;

    /// Characters JSON escapes to 6 bytes, and 4-byte UTF-8 characters.
    const SIX: char = '\u{1F}';
    const FOUR: char = '\u{1D11E}';

    fn rep(c: char, n: usize) -> String {
        std::iter::repeat_n(c, n).collect()
    }

    /// The longest message id, of characters JSON writes as 6 bytes.
    fn worst_id() -> MessageId {
        MessageId::new(rep('\u{1}', 64)).unwrap()
    }

    fn frame(m: EngineMessage) -> String {
        encode_checked(Envelope::new(worst_id(), m)).unwrap()
    }

    fn worst_task() -> String {
        rep(SIX, 64)
    }

    fn empty_preview() -> CallPreview {
        CallPreview {
            call_id: String::new(),
            tool: String::new(),
            summary: String::new(),
            risk: Risk::Overwrite,
            reversible: false,
            reason: String::new(),
            effects: (0..MAX_PREVIEW_EFFECTS)
                .map(|_| Effect {
                    op: EffectOp::Overwrite,
                    path: Some(String::new()),
                    from: Some(String::new()),
                    to: Some(String::new()),
                })
                .collect(),
            preview: Bytes32::new([0xff; 32]),
            contents: Some(FolderContents {
                files: u64::MAX,
                folders: u64::MAX,
                bytes: u64::MAX,
                sample: vec![String::new(); CONTENTS_SAMPLE],
                more: u64::MAX,
                complete: false,
            }),
            content: None,
            command: None,
            external: None,
            extra: None,
        }
    }

    /// The largest `content` a preview may carry: every line with both line
    /// numbers at their largest, and every character of the texts written
    /// as `c` (six bytes for a control character).
    fn worst_content(c: char) -> galamay_protocol::wire::ContentPreview {
        use galamay_protocol::wire as w;
        let full = w::MAX_CONTENT_CHARS / w::MAX_CONTENT_LINE_CHARS;
        let lines = (0..w::MAX_CONTENT_LINES)
            .map(|i| w::ContentLine {
                op: w::LineOp::Same,
                old: Some(u64::MAX),
                new: Some(u64::MAX),
                text: if i < full {
                    rep(c, w::MAX_CONTENT_LINE_CHARS)
                } else {
                    String::new()
                },
            })
            .collect();
        w::ContentPreview {
            kind: w::ContentKind::Summary,
            lines,
            added: u64::MAX,
            removed: u64::MAX,
            complete: false,
        }
    }

    #[test]
    fn the_fixed_parts_are_within_their_bounds() {
        let p = serde_json::to_vec(&empty_preview()).unwrap();
        assert!(p.len() <= PREVIEW_FIXED_BYTES, "{}", p.len());
        for c in [SIX, FOUR] {
            let content = serde_json::to_vec(&worst_content(c)).unwrap();
            assert!(
                content.len() + ",\"content\":".len() <= MAX_CONTENT_BYTES,
                "{}",
                content.len()
            );
        }
        let card = Card {
            id: String::new(),
            call_id: String::new(),
            tool: String::new(),
            summary: String::new(),
            status: CardStatus::NeedsApproval,
            reversible: false,
            paths: Some(vec![String::new(); MAX_CARD_PATHS]),
            detail: Some(CardDetail {
                kind: DetailKind::Error,
                text: Some(String::new()),
                items: Some(vec![
                    String::new();
                    galamay_protocol::wire::MAX_DETAIL_ITEMS
                ]),
            }),
            raw: Some(String::new()),
            allowed_by_mode: Some(galamay_protocol::wire::ApprovalMode::AcceptEdits),
            skipped_after: Some(String::new()),
            started_at: Some(i64::MIN),
            ends_at: Some(i64::MIN),
            progress: Some(galamay_protocol::wire::CardProgress {
                done: u64::MAX,
                total: Some(u64::MAX),
                message: Some(String::new()),
            }),
        };
        let c = serde_json::to_vec(&card).unwrap();
        assert!(c.len() <= CARD_FIXED_BYTES, "{}", c.len());
        let f = serde_json::to_vec(&WireUndoFailure {
            step: u64::MAX,
            path: String::new(),
            reason: String::new(),
            kept: true,
        })
        .unwrap();
        assert!(f.len() <= UNDO_FAILURE_FIXED_BYTES, "{}", f.len());
    }

    #[test]
    fn every_message_outside_its_lists_and_texts_is_within_the_envelope() {
        let task = worst_task;
        let re = || worst_id();
        let messages = vec![
            M::Approval {
                tab: i64::MIN,
                task: task(),
                calls: vec![],
                part: Some(u64::MAX),
                parts: Some(u64::MAX),
                access: Some(galamay_protocol::access::AccessLevel::ReadWrite),
            },
            M::Cards {
                tab: i64::MIN,
                task: task(),
                cards: vec![],
            },
            M::UndoReport {
                re: re(),
                task: task(),
                restored: u64::MAX,
                failed: vec![],
                more_failed: Some(u64::MAX),
            },
            M::TaskState {
                tab: i64::MIN,
                task: task(),
                state: TaskState::WaitingApproval,
                reason: Some(String::new()),
                by_user: true,
                activity: Some(galamay_protocol::wire::Activity {
                    kind: galamay_protocol::wire::ActivityKind::WaitingForChat,
                    text: String::new(),
                    why: None,
                }),
                todo: None,
            },
            M::SendText {
                tab: i64::MIN,
                task: task(),
                seq: u64::MAX,
                text: String::new(),
                attachments: Vec::new(),
                chat: Some(rep('c', 64)),
            },
            M::Instructions {
                tab: i64::MIN,
                text: String::new(),
                notes: Some(String::new()),
                limits: None,
            },
            M::Error {
                re: Some(re()),
                code: ErrorCode::PairingClosed,
                message: String::new(),
                cause: Some(ClosedCause::AllStarted),
            },
            M::Pong { re: re() },
        ];
        for m in messages {
            let name = m.type_name();
            // Encoded without the check, so a wrong bound shows its size.
            let text = encode(&Envelope::new(worst_id(), m)).unwrap();
            assert!(text.len() <= ENVELOPE_BYTES, "{name}: {}", text.len());
        }
    }

    /// The worst plan the node may make (section 7 item 14), written with
    /// `c`: every text at its limit (summary and reason at 2,048 characters,
    /// both paths and every sample entry at 512), which the engine passes on
    /// uncut.
    fn worst_plan(i: usize, c: char) -> Planned {
        let path = rep(c, 512);
        let sample: Vec<String> = (0..CONTENTS_SAMPLE).map(|_| rep(c, 512)).collect();
        let used = 2 * PREVIEW_TEXT_CHARS + "move".len() + 2 * 512 + CONTENTS_SAMPLE * 512;
        assert!(used <= PLANNED_TEXT_MAX);
        Planned {
            call_id: format!("c{i:0>31}"),
            tool: rep(c, MAX_TOOL_CHARS),
            verdict: Verdict::NeedsApproval,
            reason: rep(c, PREVIEW_TEXT_CHARS),
            kind: Some(Kind::Delete),
            reversible: true,
            summary: rep(c, PREVIEW_TEXT_CHARS),
            effects: vec![NodeEffect {
                op: "move".into(),
                from: Some(path.clone()),
                to: Some(path),
            }],
            contents: Some(NodeContents {
                files: u64::MAX,
                folders: u64::MAX,
                bytes: u64::MAX,
                sample,
                more: u64::MAX,
                complete: true,
            }),
            tainted: false,
            moves_folder: false,
            always_asks: false,
            critical: false,
            auto_allow: false,
            auto_run: None,
            content: Some(worst_content(c)),
            command: None,
            external: None,
            run: None,
        }
    }

    /// A server call preview at every limit, every character written in
    /// `c`'s width.
    fn worst_external_plan(i: usize, c: char) -> Planned {
        use galamay_protocol::wire as w;
        Planned {
            kind: Some(Kind::External),
            reversible: false,
            content: None,
            contents: None,
            effects: vec![galamay_node::Effect {
                op: "call".into(),
                from: Some(rep(c, w::MAX_EFFECT_PATH_CHARS)),
                to: None,
            }],
            external: Some(w::ExternalPreview {
                server: rep(c, w::MAX_SERVER_NAME_CHARS),
                tool: rep(c, w::MAX_EXTERNAL_TOOL_CHARS),
                arguments: rep(c, w::MAX_EXTERNAL_ARGUMENTS_CHARS),
                complete: false,
                read_only: true,
                destructive: true,
            }),
            ..worst_plan(i, c)
        }
    }

    #[test]
    fn the_worst_external_preview_fits_its_bound() {
        for c in [SIX, FOUR] {
            let previews: Vec<CallPreview> = (0..MIN_PREVIEWS_PER_MESSAGE)
                .map(|i| mapping::preview(&worst_external_plan(i, c), &worst_card_id(i)).unwrap())
                .collect();
            for p in &previews {
                let len = serde_json::to_vec(p).unwrap().len();
                assert!(len <= MAX_PREVIEW_BYTES, "{len}");
            }
            let messages = approval_messages(i64::MIN, &worst_task(), &previews);
            assert_eq!(messages.len(), 1);
            for m in messages {
                assert!(frame(m).len() <= MAX_FRAME_BYTES);
            }
        }
    }

    /// A command preview at every limit: the longest program, line and
    /// arguments, every character written in `c`'s width.
    fn worst_run_plan(i: usize, c: char) -> Planned {
        use galamay_protocol::wire as w;
        let mut args: Vec<String> = (0..w::MAX_COMMAND_ARGS - 1).map(|_| rep(c, 81)).collect();
        let used: usize = args.iter().map(|a| a.chars().count()).sum();
        args.push(rep(c, w::MAX_COMMAND_LINE_CHARS - used));
        Planned {
            kind: Some(Kind::Run),
            reversible: false,
            content: None,
            command: Some(w::CommandPreview {
                program: rep(c, w::MAX_COMMAND_PROGRAM_CHARS),
                args,
                line: rep(c, w::MAX_COMMAND_LINE_CHARS),
                background: false,
                wait_secs: u64::MAX,
                at_limit: w::AtLimit::Background,
                limit_secs: Some(u64::MAX),
                class: Some(w::CommandClass::Dangerous),
                class_why: Some(rep(c, w::MAX_COMMAND_CLASS_WHY_CHARS)),
                input: None,
                terminal: Some("t".repeat(w::MAX_COMMAND_NAME_CHARS)),
            }),
            ..worst_plan(i, c)
        }
    }

    #[test]
    fn the_worst_command_preview_fits_its_bound() {
        for c in [SIX, FOUR] {
            let previews: Vec<CallPreview> = (0..MIN_PREVIEWS_PER_MESSAGE)
                .map(|i| mapping::preview(&worst_run_plan(i, c), &worst_card_id(i)).unwrap())
                .collect();
            for p in &previews {
                let len = serde_json::to_vec(p).unwrap().len();
                assert!(len <= MAX_PREVIEW_BYTES, "{len}");
            }
            let messages = approval_messages(i64::MIN, &worst_task(), &previews);
            assert_eq!(messages.len(), 1);
            for m in messages {
                assert!(frame(m).len() <= MAX_FRAME_BYTES);
            }
        }
    }

    fn worst_card_id(i: usize) -> String {
        format!("{}:{}:c{i:0>31}", worst_task(), u32::MAX)
    }

    #[test]
    fn the_worst_allowed_approval_is_sent_in_parts_that_each_fit() {
        for c in [SIX, FOUR] {
            let previews: Vec<CallPreview> = (0..galamay_node::MAX_CALLS)
                .map(|i| mapping::preview(&worst_plan(i, c), &worst_card_id(i)).unwrap())
                .collect();
            for (i, p) in previews.iter().enumerate() {
                assert!(preview_fits(p));
                // Nothing of the node's text is cut.
                let plan = worst_plan(i, c);
                assert_eq!(p.summary, plan.summary);
                assert_eq!(p.reason, plan.reason);
                let len = serde_json::to_vec(p).unwrap().len();
                assert!(len <= MAX_PREVIEW_BYTES, "{len}");
            }
            let messages = approval_messages(i64::MIN, &worst_task(), &previews);
            assert!(messages.len() >= 2);
            assert!(messages.len() <= galamay_node::MAX_CALLS.div_ceil(MIN_PREVIEWS_PER_MESSAGE));
            let mut seen = Vec::new();
            let n = messages.len() as u64;
            for (m, want) in messages.into_iter().zip(1u64..) {
                let M::Approval {
                    calls, part, parts, ..
                } = &m
                else {
                    panic!("not an approval");
                };
                assert_eq!((*part, *parts), (Some(want), Some(n)));
                if want < n {
                    assert!(calls.len() >= MIN_PREVIEWS_PER_MESSAGE);
                }
                seen.extend(calls.iter().map(|p| p.call_id.clone()));
                let text = frame(m);
                assert!(text.len() <= MAX_FRAME_BYTES, "{}", text.len());
                // And the other side reads it.
                assert!(decode::<EngineMessage>(&text).is_ok());
            }
            let all: Vec<String> = previews.iter().map(|p| p.call_id.clone()).collect();
            assert_eq!(seen, all, "every call once, in order");
        }
    }

    #[test]
    fn the_largest_card_allowed_fits_its_bound() {
        for c in [SIX, FOUR] {
            let card = Card {
                id: rep(c, MAX_CARD_ID_CHARS),
                call_id: rep(c, MAX_CALL_ID_CHARS),
                tool: rep(c, MAX_TOOL_CHARS),
                summary: rep(c, MAX_SUMMARY_CHARS),
                status: CardStatus::NeedsApproval,
                reversible: true,
                paths: Some(vec![rep(c, MAX_CARD_PATH_CHARS); MAX_CARD_PATHS]),
                detail: Some(CardDetail {
                    kind: DetailKind::Error,
                    text: Some(rep(c, MAX_DETAIL_CHARS)),
                    items: None,
                }),
                raw: Some(rep(c, MAX_RAW_CHARS)),
                allowed_by_mode: Some(galamay_protocol::wire::ApprovalMode::AcceptEdits),
                skipped_after: Some(rep(c, MAX_CALL_ID_CHARS)),
                started_at: Some(i64::MIN),
                ends_at: Some(i64::MIN),
                progress: Some(galamay_protocol::wire::CardProgress {
                    done: u64::MAX,
                    total: Some(u64::MAX),
                    message: Some(rep(c, galamay_protocol::wire::MAX_PROGRESS_MESSAGE_CHARS)),
                }),
            };
            let len = serde_json::to_vec(&card).unwrap().len();
            assert!(len <= MAX_CARD_BYTES, "{len}");
            let text = frame(M::Cards {
                tab: i64::MIN,
                task: worst_task(),
                cards: vec![card],
            });
            assert!(text.len() <= MAX_FRAME_BYTES);
        }
    }

    #[test]
    fn card_paths_are_never_cut() {
        let mut p = worst_plan(1, 'a');
        assert_eq!(mapping::card_paths(&p).unwrap().len(), 2);
        p.effects[0].to = Some(rep('a', MAX_CARD_PATH_CHARS + 1));
        assert_eq!(mapping::card_paths(&p), None, "too long: left out, not cut");
        p.effects.clear();
        assert_eq!(mapping::card_paths(&p), None);
    }

    #[test]
    fn a_summary_or_reason_beyond_the_node_bound_is_not_offered() {
        let mut p = worst_plan(1, 'a');
        p.summary.push('x');
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
    }

    #[test]
    fn a_small_approval_is_one_message_without_part_numbers() {
        let p = mapping::preview(&worst_plan(1, 'a'), "t1:1:c1").unwrap();
        let messages = approval_messages(1, "t1", &[p.clone(), p]);
        assert_eq!(messages.len(), 1);
        assert!(!frame(messages[0].clone()).contains("\"part"));
    }

    #[test]
    fn a_preview_over_its_limits_is_not_offered() {
        let mut p = worst_plan(1, SIX);
        p.reason.push('x');
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
        let mut p = worst_plan(1, SIX);
        p.tool.push('x');
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
        let mut p = worst_plan(1, 'a');
        p.call_id = rep('a', MAX_CALL_ID_CHARS + 1);
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
        let mut p = worst_plan(1, 'a');
        p.contents.as_mut().unwrap().sample.clear();
        p.effects = (0..=MAX_PREVIEW_EFFECTS)
            .map(|_| NodeEffect {
                op: "delete".into(),
                from: Some("C:/a".into()),
                to: None,
            })
            .collect();
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
        let mut p = worst_plan(1, 'a');
        p.contents.as_mut().unwrap().sample = vec!["a".into(); CONTENTS_SAMPLE + 1];
        p.reason.clear();
        assert!(mapping::preview(&p, "t1:1:c1").is_none());
    }

    #[test]
    fn the_worst_cards_of_a_batch_are_sent_in_messages_that_each_fit() {
        for c in [SIX, FOUR] {
            let mut cards = Vec::new();
            for i in 0..galamay_node::MAX_CALLS {
                let mut args = serde_json::Map::new();
                args.insert("content".into(), rep(c, 100_000).into());
                let call = Call {
                    id: CallId::new(format!("c{i:0>31}")).unwrap(),
                    tool: rep(c, MAX_TOOL_CHARS),
                    args,
                };
                let mut card = mapping::new_card(worst_card_id(i), &call);
                mapping::apply_plan(&mut card, &worst_plan(i, c));
                mapping::apply_outcome(
                    &mut card,
                    &Outcome {
                        call_id: call.id.as_str().to_owned(),
                        tool: call.tool.clone(),
                        status: Status::Skipped,
                        body: rep(c, 100_000),
                        step: None,
                        skipped_after: Some(rep(c, MAX_CALL_ID_CHARS)),
                    },
                );
                let plan = worst_plan(i, c);
                assert_eq!(card.summary, plan.summary, "the summary is not cut");
                let paths = card.paths.clone().unwrap();
                assert_eq!(paths.len(), 2);
                assert_eq!(Some(&paths[0]), plan.effects[0].from.as_ref());
                assert_eq!(Some(&paths[1]), plan.effects[0].to.as_ref());
                let len = serde_json::to_vec(&card).unwrap().len();
                assert!(len <= MAX_CARD_BYTES, "{len}");
                cards.push(card);
            }
            let messages = card_messages(i64::MIN, &worst_task(), &cards);
            assert!(messages.len() >= 2);
            let mut seen = 0;
            for m in messages {
                if let M::Cards { cards, .. } = &m {
                    seen += cards.len();
                }
                assert!(frame(m).len() <= MAX_FRAME_BYTES);
            }
            assert_eq!(seen, cards.len());
        }
    }

    #[test]
    fn the_worst_results_and_texts_fit() {
        for c in [SIX, FOUR] {
            let outcomes: Vec<Outcome> = (0..galamay_node::MAX_CALLS)
                .map(|i| Outcome {
                    call_id: format!("c{i:0>31}"),
                    tool: rep(c, MAX_TOOL_CHARS),
                    status: Status::Ok,
                    body: rep(c, 50_000),
                    step: None,
                    skipped_after: None,
                })
                .collect();
            let text = mapping::results_text(&outcomes, None, ("", ""), false);
            assert!(text.chars().count() <= MAX_MESSAGE_CHARS);
            // With every attachment at its longest.
            let attachments = vec![
                galamay_protocol::wire::Attachment {
                    id: rep('a', galamay_protocol::wire::MAX_ATTACHMENT_ID_CHARS),
                    name: rep(c, galamay_protocol::wire::MAX_ATTACHMENT_NAME_CHARS),
                    mime: rep(c, galamay_protocol::wire::MAX_ATTACHMENT_MIME_CHARS),
                    bytes: u64::MAX,
                    sha256: rep('f', 64),
                };
                galamay_protocol::wire::MAX_ATTACHMENTS
            ];
            let send = M::SendText {
                tab: i64::MIN,
                task: worst_task(),
                seq: u64::MAX,
                text,
                attachments,
                chat: Some(rep('c', 64)),
            };
            assert!(frame(send).len() <= MAX_FRAME_BYTES);
            let send = M::SendText {
                tab: 1,
                task: worst_task(),
                seq: 1,
                text: format_error_message(rep(c, 100_000)),
                attachments: Vec::new(),
                chat: Some(rep('c', 64)),
            };
            assert!(frame(send).len() <= MAX_FRAME_BYTES);
            // Notes are cut.
            let state = frame(M::TaskState {
                tab: 1,
                task: worst_task(),
                state: TaskState::Failed,
                reason: Some(rep(c, 1_000_000)),
                by_user: true,
                activity: Some(galamay_protocol::wire::Activity {
                    kind: galamay_protocol::wire::ActivityKind::Paused,
                    text: rep(c, 1_000_000),
                    why: None,
                }),
                todo: None,
            });
            assert!(state.len() <= MAX_FRAME_BYTES);
            let error = frame(M::Error {
                re: Some(worst_id()),
                code: ErrorCode::PairingClosed,
                message: rep(c, 1_000_000),
                cause: Some(ClosedCause::AllStarted),
            });
            assert!(error.len() <= MAX_FRAME_BYTES);
            // The longest instruction block allowed.
            let instructions = frame(M::Instructions {
                tab: 1,
                text: rep(c, MAX_INSTRUCTIONS_CHARS),
                notes: Some(rep(c, galamay_protocol::wire::MAX_NOTES_CHARS)),
                limits: Some(galamay_protocol::wire::ChatLimits {
                    access: galamay_protocol::access::AccessLevel::ReadWrite,
                    plan: false,
                    off: galamay_protocol::access::ToolGroup::ALL.to_vec(),
                }),
            });
            assert!(instructions.len() <= MAX_FRAME_BYTES);
        }
    }

    #[test]
    fn the_worst_undo_report_fits_and_counts_what_it_leaves_out() {
        for c in [SIX, FOUR] {
            let failed: Vec<galamay_node::UndoFailure> = (0..1_250)
                .map(|i| galamay_node::UndoFailure {
                    step: i,
                    path: format!("{}/end.txt", rep(c, 30_000)),
                    reason: rep(c, 5_000),
                    kept: true,
                })
                .collect();
            let (listed, more) = undo_failures(failed);
            assert_eq!(listed.len(), MAX_UNDO_FAILURES_LISTED);
            assert_eq!(more, Some(1_150));
            assert!(
                listed[0].path.ends_with("/end.txt"),
                "the end of a path stays"
            );
            assert_eq!(listed[0].path.chars().count(), MAX_UNDO_PATH_CHARS);
            let text = frame(M::UndoReport {
                re: worst_id(),
                task: worst_task(),
                restored: u64::MAX,
                failed: listed,
                more_failed: more,
            });
            assert!(text.len() <= MAX_FRAME_BYTES, "{}", text.len());
            assert!(decode::<EngineMessage>(&text).is_ok());
        }
        let (listed, more) = undo_failures(vec![galamay_node::UndoFailure {
            step: 1,
            path: "C:/a".into(),
            reason: "r".into(),
            kept: false,
        }]);
        assert_eq!((listed.len(), more), (1, None));
    }

    #[test]
    fn a_frame_over_the_limit_is_never_encoded() {
        let m = M::SendText {
            tab: 1,
            task: "t1".into(),
            seq: 1,
            text: rep('a', MAX_FRAME_BYTES),
            attachments: Vec::new(),
            chat: None,
        };
        let len = encode_checked(Envelope::new(worst_id(), m)).unwrap_err();
        assert!(len > MAX_FRAME_BYTES);
        assert!(too_large_warning("send_text", len).contains("not sent"));
    }

    #[test]
    fn clip_middle_keeps_both_ends() {
        assert_eq!(clip_middle("abc", 3), "abc");
        assert_eq!(clip_middle("abcdefgh", 5), "ab\u{2026}gh");
        assert_eq!(clip_middle("abcdefgh", 4), "a\u{2026}gh");
        assert_eq!(clip_middle("abcdefgh", 1), "\u{2026}");
        assert_eq!(clip_middle("abcdefgh", 0), "");
        assert_eq!(clip_middle(&rep(FOUR, 10), 5).chars().count(), 5);
    }
}

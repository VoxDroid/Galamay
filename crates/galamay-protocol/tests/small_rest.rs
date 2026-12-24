//! Limits of single fields a receiver checks, and the words printed for
//! values that have no other test.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::access::{AccessLevel, refusal};
use galamay_protocol::wire::{
    ATTACHMENT_PART_BYTES, Bytes32, CallPreview, EngineMessage, ErrorCode, ExtensionMessage,
    MAX_ATTACHMENT_ID_CHARS, MAX_ATTACHMENTS, MAX_EXTERNAL_TOOL_CHARS, MAX_EXTRA_TEXT_CHARS,
    MAX_IMAGE_WHAT_CHARS, MAX_NOTES_CHARS, MAX_PROVIDER_NAME_CHARS, MAX_SERVER_NAME_CHARS,
    PathStyle, ProbeName, SiteEntry,
};
use galamay_protocol::{DecodeError, decode};
use serde_json::{Value, json};

#[test]
fn a_full_chat_is_named_and_error_codes_print_as_on_the_wire() {
    let said = refusal("x.y", AccessLevel::Full, false);
    assert!(said.contains("set this chat to full"), "{said}");
    assert_eq!(ErrorCode::Busy.to_string(), "busy");
    let native = if cfg!(windows) {
        PathStyle::Windows
    } else {
        PathStyle::Posix
    };
    assert_eq!(PathStyle::native(), native);
    use ProbeName::*;
    assert_eq!(
        [
            Composer,
            SendButton,
            StopButton,
            UserMessage,
            AssistantMessage,
            ChatId
        ]
        .map(ProbeName::as_str),
        [
            "composer",
            "send_button",
            "stop_button",
            "user_message",
            "assistant_message",
            "chat_id"
        ]
    );
}

#[test]
fn a_frame_that_cannot_be_read_has_nothing_to_answer() {
    for frame in ["not json".to_string(), "x".repeat(20 * 1024 * 1024)] {
        let e = decode::<EngineMessage>(&frame).unwrap_err();
        assert!(e.reply_to().is_none(), "{e:?}");
        assert!(e.closes_connection());
    }
    let e = decode::<EngineMessage>(r#"{"v": {}, "type": "pong", "id": "m"}"#).unwrap_err();
    assert!(
        matches!(e, DecodeError::BadMessage { .. }) && e.to_string().contains("an object"),
        "{e}"
    );
}

fn long(n: usize) -> String {
    "a".repeat(n + 1)
}

fn preview(more: Value) -> Result<(), String> {
    let mut v = json!({
        "call_id": "c1", "tool": "t", "summary": "s", "risk": "write",
        "reversible": false, "reason": "r", "effects": [],
        "preview": Bytes32::new([1; 32]).to_text(),
    });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value::<CallPreview>(v)
        .map_err(|e| e.to_string())?
        .check()
}

#[test]
fn every_text_of_a_preview_has_a_bound() {
    let external = |server: &str, tool: &str| {
        json!({"risk": "external", "external": {
            "server": server, "tool": tool, "arguments": "{}", "complete": true,
            "read_only": false, "destructive": false}})
    };
    let why = preview(external(&long(MAX_SERVER_NAME_CHARS), "t")).unwrap_err();
    assert!(why.contains("external `server`"), "{why}");
    let why = preview(external("s", &long(MAX_EXTERNAL_TOOL_CHARS))).unwrap_err();
    assert!(why.contains("external `tool`"), "{why}");
    let why =
        preview(json!({"extra": {"kind": "clipboard_read", "text": long(MAX_EXTRA_TEXT_CHARS)}}))
            .unwrap_err();
    assert!(why.contains("extra `text`"), "{why}");
    let why = preview(json!({"extra": {"kind": "screen", "image": {
        "mime": "image/png", "data": "A", "width": 1, "height": 1, "bytes": 1,
        "what": long(MAX_IMAGE_WHAT_CHARS)}}}))
    .unwrap_err();
    assert!(why.contains("image `what`"), "{why}");
    // One path where one is shown, and nothing beside it.
    let why = preview(json!({"effects": [{"op": "write", "path": "a", "from": "b"}]})).unwrap_err();
    assert!(why.contains("write"), "{why}");
}

fn refused<M: galamay_protocol::wire::WireMessage>(body: Value) -> String {
    let mut v = json!({"v": 3, "id": "m1"});
    for (k, x) in body.as_object().unwrap() {
        v[k] = x.clone();
    }
    match decode::<M>(&v.to_string()) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("accepted: {body}"),
    }
}

#[test]
fn messages_past_a_limit_are_refused_by_name() {
    let why = refused::<EngineMessage>(json!({"type": "instructions", "tab": 1, "text": "t",
        "notes": long(MAX_NOTES_CHARS)}));
    assert!(why.contains("notes"), "{why}");
    let one = json!({"id": "a1", "name": "n.png", "mime": "image/png", "bytes": 1,
        "sha256": "0".repeat(64)});
    let why = refused::<EngineMessage>(json!({"type": "send_text", "tab": 1, "task": "t",
        "seq": 1, "text": "x", "attachments": vec![one; MAX_ATTACHMENTS + 1]}));
    assert!(why.contains("names more than"), "{why}");
    let part = |attachment: String, data: String| {
        json!({"type": "attachment_part", "re": "m0", "task": "t", "attachment": attachment,
            "offset": 0, "data": data, "last": true})
    };
    let why = refused::<EngineMessage>(part(long(MAX_ATTACHMENT_ID_CHARS), "AAAA".into()));
    assert!(why.contains("attachment id"), "{why}");
    let why = refused::<EngineMessage>(part("a1".into(), "A".repeat(ATTACHMENT_PART_BYTES * 2)));
    assert!(why.contains("more than one part"), "{why}");
    let ready = |provider: &str, name: String| {
        json!({"type": "chat_ready", "tab": 1, "provider": provider, "chat": "c",
            "state": "ready", "provider_name": name})
    };
    let why = refused::<ExtensionMessage>(ready("Bad Id", "n".into()));
    assert!(why.contains("`provider`"), "{why}");
    let why = refused::<ExtensionMessage>(ready("p-1", long(MAX_PROVIDER_NAME_CHARS)));
    assert!(why.contains("provider_name"), "{why}");
}

#[test]
fn a_site_name_and_host_are_checked_and_hyphens_are_allowed_inside() {
    let site = |name: String, host: &str| {
        SiteEntry {
            id: "my-site".into(),
            name,
            origins: vec![format!("https://{host}")],
            new_chat_url: format!("https://{host}/new"),
        }
        .check()
    };
    assert_eq!(site("A".into(), "my-chat.example"), Ok(()));
    assert!(site(long(MAX_PROVIDER_NAME_CHARS), "a.example").is_err());
    assert!(site("A".into(), "Upper.example").is_err());
}

/// What the random replies of `hostile.rs` meet now and then, written out so
/// that it is checked every time.
#[test]
fn replies_at_the_edges_of_what_a_call_block_is() {
    use galamay_protocol::{ParseOutcome, parse_reply};
    let block = "```galamay\n{\"calls\":[{\"tool\":\"fs.list\"}]}\n```\n";
    // Two blocks are already one too many; a third changes nothing.
    let two = parse_reply(&block.repeat(2), true);
    assert!(matches!(two, ParseOutcome::Malformed(_)), "{two:?}");
    assert_eq!(parse_reply(&block.repeat(3), true), two);
    // Two backticks open no block.
    assert_eq!(
        parse_reply("``\nfs.list is a tool\n``", true),
        ParseOutcome::None
    );
    // Cut off, text in braces counts as a call begun when it names calls or a
    // tool.
    let cut = |text: &str| parse_reply(text, false);
    assert!(matches!(cut("{\"tool\": "), ParseOutcome::Malformed(_)));
    assert_eq!(cut("{\"name\": "), ParseOutcome::None);
    // A reply too long to be read is said to be one only when a call is in it.
    use galamay_protocol::Malformed;
    use galamay_protocol::parse::MAX_REPLY_BYTES;
    let long = |block: &str| format!("{block}\n{}", "x".repeat(MAX_REPLY_BYTES));
    assert_eq!(
        parse_reply(&long("```json\n{\"calls\":[]}\n```"), true),
        ParseOutcome::Malformed(Malformed::TooLong)
    );
    assert_eq!(
        parse_reply(&long("```json\n{\"a\":1}\n```"), true),
        ParseOutcome::None
    );
    // A closed block of other JSON is no call begun, however the reply ended.
    assert_eq!(cut("```json\n{\"a\":1}\n```"), ParseOutcome::None);
    // True, false and a number below zero reach the tool as they are.
    let said = "```galamay\n{\"calls\":[{\"tool\":\"t\",\"args\":{\"a\":true,\"b\":false,\"c\":-1}}]}\n```";
    let ParseOutcome::Calls(batch) = parse_reply(said, true) else {
        panic!("one call block");
    };
    assert_eq!(
        Value::Object(batch.calls[0].args.clone()),
        json!({"a": true, "b": false, "c": -1})
    );
}

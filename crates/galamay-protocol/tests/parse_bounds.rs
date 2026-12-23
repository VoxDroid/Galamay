//! What in a reply is not a call, and how a call's id is written out.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::{CallId, ParseOutcome, parse_reply};

#[test]
fn json_that_names_no_tool_is_no_call() {
    for text in [
        "{\"note\": \"nothing to run\"}",
        "```json\n[1, 2]\n```",
        "```json\n{\"calls\": \"none\"}\n```",
    ] {
        let read = parse_reply(text, true);
        assert!(matches!(read, ParseOutcome::None), "{text}: {read:?}");
    }
}

#[test]
fn a_call_id_is_written_as_it_is() {
    let id = CallId::new("step_1").unwrap();
    assert_eq!(id.to_string(), "step_1");
    assert_eq!(serde_json::to_string(&id).unwrap(), "\"step_1\"");
}

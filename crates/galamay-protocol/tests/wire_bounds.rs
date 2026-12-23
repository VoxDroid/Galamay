//! Rules of single parts of the wire: what a preview or a site entry may
//! hold, and how the raw values are written out.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::{
    Bytes32, Bytes64, CallPreview, MAX_CHAT_TITLE_CHARS, MAX_IMAGE_PREVIEW_BASE64,
    MAX_SITE_ORIGINS, MAX_SITE_URL_CHARS, MessageId, SiteEntry,
};
use serde_json::{Value, json};

#[test]
fn ids_and_raw_values_are_written_in_their_text_form() {
    let id = MessageId::new("m1").unwrap();
    assert_eq!(id.to_string(), "m1");
    let short = Bytes32::new([7; 32]);
    assert_eq!(short.to_string(), short.to_text());
    assert_eq!(
        format!("{short:?}"),
        format!("Bytes32({})", short.to_text())
    );
    let long = Bytes64::new([9; 64]);
    assert_eq!(long.to_string(), long.to_text());
    assert_eq!(format!("{long:?}"), format!("Bytes64({})", long.to_text()));
}

fn preview(risk: &str, more: Value) -> Result<(), String> {
    let mut v = json!({
        "call_id": "c1",
        "tool": "t",
        "summary": "s",
        "risk": risk,
        "reversible": false,
        "reason": "r",
        "effects": [],
        "preview": Bytes32::new([1; 32]).to_text(),
    });
    for (k, x) in more.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::from_value::<CallPreview>(v)
        .map_err(|e| e.to_string())?
        .check()
}

fn command(more: Value) -> Value {
    let mut c = json!({
        "program": "p",
        "args": [],
        "line": "p",
        "background": false,
        "wait_secs": 1,
        "at_limit": "stop",
    });
    for (k, x) in more.as_object().unwrap() {
        c[k] = x.clone();
    }
    json!({ "command": c })
}

fn external() -> Value {
    json!({
        "server": "s",
        "tool": "t",
        "arguments": "{}",
        "complete": true,
        "read_only": false,
        "destructive": false,
    })
}

#[test]
fn a_call_preview_says_exactly_one_kind_of_thing() {
    assert_eq!(preview("external", json!({"external": external()})), Ok(()));
    let why = preview("external", json!({})).unwrap_err();
    assert!(why.contains("exactly when"), "{why}");
    let why = preview("write", json!({"external": external()})).unwrap_err();
    assert!(why.contains("exactly when"), "{why}");
    for extra in [
        json!({"content": {"kind": "new", "lines": [], "added": 0, "removed": 0, "complete": true}}),
        json!({"contents": {"files": 1, "folders": 0, "bytes": 1, "sample": [], "more": 0, "complete": true}}),
    ] {
        let mut v = json!({"external": external()});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        let why = preview("external", v).unwrap_err();
        assert!(why.contains("no `content`"), "{why}");
    }
}

#[test]
fn a_commands_names_are_plain_and_one_of_them() {
    assert_eq!(
        preview("run", command(json!({"terminal": "main_1"}))),
        Ok(())
    );
    for (more, words) in [
        (json!({"terminal": "a b"}), "only letters"),
        (json!({"input": "p;1"}), "only letters"),
        (json!({"input": "p1", "terminal": "main"}), "never has both"),
        (
            json!({"class_why": "because"}),
            "only together with `class`",
        ),
    ] {
        let why = preview("run", command(more)).unwrap_err();
        assert!(why.contains(words), "{why}");
    }
}

#[test]
fn a_picture_in_a_preview_has_a_bound() {
    let image = |len: usize| {
        json!({"extra": {"kind": "screen", "image": {
            "mime": "image/png", "data": "A".repeat(len), "width": 1, "height": 1,
            "bytes": 1, "what": "Screen 1"}}})
    };
    assert_eq!(preview("write", image(8)), Ok(()));
    let why = preview("write", image(MAX_IMAGE_PREVIEW_BASE64 + 1)).unwrap_err();
    assert!(why.contains("extra image"), "{why}");
}

fn site(origins: &[&str], url: &str) -> Result<(), String> {
    SiteEntry {
        id: "a-site".into(),
        name: "A site".into(),
        origins: origins.iter().map(|s| (*s).to_owned()).collect(),
        new_chat_url: url.into(),
    }
    .check()
}

#[test]
fn a_site_opens_only_an_address_on_its_own_https_origins() {
    let ok = "https://chat.example";
    assert_eq!(site(&[ok], "https://chat.example/new?m=1"), Ok(()));
    assert_eq!(
        site(&["https://chat.example:8443"], "https://chat.example:8443"),
        Ok(())
    );
    assert!(site(&[], ok).is_err());
    assert!(site(&[ok; MAX_SITE_ORIGINS + 1], ok).is_err());
    let long = format!("https://{}.example", "a".repeat(MAX_SITE_URL_CHARS));
    for origin in [
        "http://chat.example",
        "https://",
        "https://localhost",
        "https://chat..example",
        "https://-chat.example",
        "https://chat-.example",
        "https://Chat.example",
        "https://chat.example:",
        "https://chat.example:123456",
        "https://chat.example:80a",
        "https://chat.example/",
        long.as_str(),
    ] {
        assert!(site(&[origin], origin).is_err(), "{origin}");
    }
    let tail = format!("{ok}/{}", "a".repeat(MAX_SITE_URL_CHARS));
    for url in [
        tail.as_str(),
        "https://chat.example.other.example/",
        "https://chat.example@other.example/",
        "https://chat.example/a b",
        "https://chat.example#x",
    ] {
        assert!(site(&[ok], url).is_err(), "{url}");
    }
    // The address is judged against origins that are themselves sound.
    let entry = SiteEntry {
        id: "a-site".into(),
        name: "A site".into(),
        origins: vec!["http://chat.example".into()],
        new_chat_url: "http://chat.example/".into(),
    };
    assert!(entry.check_address().is_err());
}

#[test]
fn a_chat_title_is_short_and_on_one_line() {
    use galamay_protocol::wire::{ExtensionMessage, decode};
    let ready = |title: String| {
        let frame = json!({"v": 3, "id": "m1", "type": "chat_ready", "tab": 1,
            "chat": "chat1", "title": title, "provider": "a-site", "state": "ready",
            "provider_name": "A site"});
        decode::<ExtensionMessage>(&frame.to_string())
    };
    assert!(ready(String::new()).is_ok());
    assert!(ready("t".repeat(MAX_CHAT_TITLE_CHARS)).is_ok());
    assert!(ready("t".repeat(MAX_CHAT_TITLE_CHARS + 1)).is_err());
    assert!(ready("two\nlines".into()).is_err());
}

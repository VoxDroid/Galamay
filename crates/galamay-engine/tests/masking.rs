//! Masking of values that look like secrets in what the AI reads (section
//! 5, "Masked values"), and the refusal to write a masked value back.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use galamay_engine::{Access, SAFETY_SETTINGS_FILE, SafetySettings};
use serde_json::json;

const KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\nabcdefghijklmnop\n-----END PRIVATE KEY-----\n";
const NOTICE_2: &str =
    "Galamay masked 2 values that look like secrets. The file on disk is unchanged.";
const MASKED_TEXT: &str = "This text contains a value Galamay masked. Galamay cannot write a masked value into a file. Leave that line out of the change.";

#[tokio::test]
async fn secrets_are_masked_in_what_is_typed_into_the_chat_and_nowhere_else() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    let file = format!("name = demo\nAPI_TOKEN=abcdefgh12345678\n{KEY}");
    env.put("conf.txt", &file);
    env.put("plain.txt", "nothing secret here\n");
    let mut c = env.ready(1).await;
    assert!(env.engine().safety_settings().mask_secrets);
    let st = c
        .step(
            1,
            1,
            json!([
                {"id": "a", "tool": "fs.read", "args": {"path": env.at("conf.txt")}},
                {"id": "b", "tool": "fs.read", "args": {"path": env.at("plain.txt")}}
            ]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    let a = result_of(text, "a");
    assert!(a.contains("API_TOKEN=[masked by Galamay]"), "{a}");
    assert!(a.contains("name = demo"), "{a}");
    assert!(a.contains("-----BEGIN PRIVATE KEY-----"), "{a}");
    assert!(a.contains("-----END PRIVATE KEY-----"), "{a}");
    assert!(
        !a.contains("abcdefgh12345678") && !a.contains("MIIEvQIB"),
        "{a}"
    );
    assert!(a.contains(NOTICE_2), "{a}");
    let b = result_of(text, "b");
    assert!(
        !b.contains("masked"),
        "no notice for a result with nothing masked: {b}"
    );
    // The file on disk is as it was.
    assert_eq!(std::fs::read_to_string(env.path("conf.txt")).unwrap(), file);
    env.stop().await;
}

#[tokio::test]
async fn turning_masking_off_shows_everything_and_is_kept_across_restarts() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("conf.txt", "PASSWORD=hunter2hunter2\n");
    let mut c = env.ready(1).await;
    let s = env
        .engine()
        .set_safety_settings(SafetySettings {
            mask_secrets: false,
            ..SafetySettings::default()
        })
        .await
        .unwrap();
    assert!(!s.mask_secrets);
    assert!(!env.engine().safety_settings().mask_secrets);
    let saved = std::fs::read_to_string(env.data.path().join(SAFETY_SETTINGS_FILE)).unwrap();
    assert!(saved.contains("\"mask_secrets\": false"), "{saved}");
    let st = c
        .step(
            1,
            1,
            json!([{"id": "a", "tool": "fs.read", "args": {"path": env.at("conf.txt")}}]),
        )
        .await;
    let a = result_of(st["text"].as_str().unwrap(), "a");
    assert!(a.contains("PASSWORD=hunter2hunter2"), "{a}");
    assert!(!a.contains("masked"), "{a}");
    // Even with masking off, a masked value is never written into a file.
    let st = c
        .step(
            1,
            2,
            json!([{"id": "w", "tool": "fs.write", "args": {"path": env.at("n.txt"), "content": "PASSWORD=[masked by Galamay]\n"}}]),
        )
        .await;
    let text = st["text"].as_str().unwrap();
    assert_eq!(status_of(text, "w"), "blocked", "{text}");
    assert!(result_of(text, "w").contains(MASKED_TEXT), "{text}");
    assert!(!env.path("n.txt").exists());
    c.close().await;
    env.restart().await;
    assert!(!env.engine().safety_settings().mask_secrets);
    // Back on.
    env.engine()
        .set_safety_settings(SafetySettings::default())
        .await
        .unwrap();
    let mut c = env.ready(1).await;
    let st = c
        .step(
            1,
            3,
            json!([{"id": "a", "tool": "fs.read", "args": {"path": env.at("conf.txt")}}]),
        )
        .await;
    let a = result_of(st["text"].as_str().unwrap(), "a");
    assert!(a.contains("PASSWORD=[masked by Galamay]"), "{a}");
    assert!(
        a.contains("Galamay masked 1 value that looks like a secret."),
        "{a}"
    );
    env.stop().await;
}

#[tokio::test]
async fn a_masked_value_cannot_be_written_back_with_edit_replace_or_write() {
    let mut env = Env::new().await;
    env.grant(Access::ReadWrite).await;
    env.put("conf.txt", "API_TOKEN=abcdefgh12345678\nother = 1\n");
    let mut c = env.ready(1).await;
    // The AI reads the file, sees the masked line, and tries to carry it on.
    let st = c
        .step(
            1,
            1,
            json!([{"id": "r", "tool": "fs.read", "args": {"path": env.at("conf.txt")}}]),
        )
        .await;
    assert!(st["text"].as_str().unwrap().contains("[masked by Galamay]"));
    let calls = [
        json!({"id": "e", "tool": "fs.edit", "args": {"path": env.at("conf.txt"), "edits": [{"old": "API_TOKEN=[masked by Galamay]", "new": "API_TOKEN=x"}]}}),
        json!({"id": "p", "tool": "fs.replace", "args": {"path": env.at("conf.txt"), "old": "other = 1", "new": "other = [masked by Galamay]"}}),
        json!({"id": "w", "tool": "fs.write", "args": {"path": env.at("conf.txt"), "content": "API_TOKEN=[masked by Galamay]\n", "overwrite": true}}),
    ];
    for (i, call) in calls.into_iter().enumerate() {
        let id = call["id"].as_str().unwrap().to_owned();
        let st = c.step(1, 2 + i as u64, json!([call])).await;
        let text = st["text"].as_str().unwrap();
        assert_eq!(status_of(text, &id), "blocked", "{id}: {text}");
        assert!(result_of(text, &id).contains(MASKED_TEXT), "{id}: {text}");
    }
    assert_eq!(
        std::fs::read_to_string(env.path("conf.txt")).unwrap(),
        "API_TOKEN=abcdefgh12345678\nother = 1\n"
    );
    env.stop().await;
}

#[tokio::test]
async fn no_message_from_the_extension_changes_the_safety_setting() {
    let mut env = Env::new().await;
    let mut c = env.ready(1).await;
    for m in [
        json!({"type": "safety_settings", "mask_secrets": false}),
        json!({"type": "settings", "mask_secrets": false}),
        json!({"type": "set_settings", "mask_secrets": false}),
    ] {
        c.send(m).await;
        c.error("unknown_type").await;
    }
    assert!(env.engine().safety_settings().mask_secrets);
    env.stop().await;
}

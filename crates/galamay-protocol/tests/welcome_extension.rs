//! `welcome.extension_version` (docs/protocol.md section 3): optional on both
//! sides, so that older and newer halves keep working together.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::{EngineMessage, decode};

fn welcome(frame: &str) -> Option<String> {
    match decode::<EngineMessage>(frame).unwrap().message {
        EngineMessage::Welcome {
            extension_version, ..
        } => extension_version,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_welcome_names_the_apps_copy_of_the_extension_only_when_there_is_one() {
    let old =
        r#"{"v":3,"type":"welcome","id":"w1","re":"p1","app_version":"1","path_style":"posix"}"#;
    assert_eq!(welcome(old), None);
    let new = r#"{"v":3,"type":"welcome","id":"w1","re":"p1","app_version":"1","path_style":"posix","extension_version":"0.5.0"}"#;
    assert_eq!(welcome(new).as_deref(), Some("0.5.0"));
}

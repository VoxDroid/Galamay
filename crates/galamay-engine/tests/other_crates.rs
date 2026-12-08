//! Problems found in other crates while building the engine, kept as tests
//! after they were fixed there.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::{EngineMessage, decode};

/// docs/protocol.md section 3: "An effect's `op` is one of `list`, `stat`,
/// `read`, `mkdir`, `write`, `overwrite`, `copy`, `move`, `delete`", and
/// every operation but `copy` and `move` carries `path`. The protocol crate
/// once knew only the six changing operations.
#[test]
fn protocol_accepts_every_effect_op_the_spec_lists() {
    for op in [
        "list",
        "stat",
        "read",
        "mkdir",
        "write",
        "overwrite",
        "delete",
    ] {
        let frame = format!(
            r#"{{"v":3,"type":"approval","id":"e1","tab":1,"task":"t1","calls":[{{"call_id":"c1","tool":"fs.read","summary":"s","risk":"write","reversible":true,"reason":"r","preview":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","effects":[{{"op":"{op}","path":"C:/a"}}]}}]}}"#
        );
        assert!(decode::<EngineMessage>(&frame).is_ok(), "{op}");
    }
    for op in ["copy", "move"] {
        let frame = format!(
            r#"{{"v":3,"type":"approval","id":"e1","tab":1,"task":"t1","calls":[{{"call_id":"c1","tool":"fs.move","summary":"s","risk":"write","reversible":true,"reason":"r","preview":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","effects":[{{"op":"{op}","from":"C:/a","to":"C:/b"}}]}}]}}"#
        );
        assert!(decode::<EngineMessage>(&frame).is_ok(), "{op}");
    }
}

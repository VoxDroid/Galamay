//! Problems found in other crates while building the engine. Each test
//! fails today and is ignored with the reason; the engine does not depend on
//! the behavior it shows.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use galamay_protocol::wire::{EngineMessage, decode};

/// docs/protocol.md section 3: "An effect's `op` is one of `list`, `stat`,
/// `read`, `mkdir`, `write`, `overwrite`, `copy`, `move`, `delete`." The
/// protocol crate's `EffectOp` has only the six changing operations, so an
/// `approval` the spec allows is refused as malformed. The engine is not
/// affected: it only offers calls that change something and refuses to
/// offer a call whose effects it cannot map.
#[test]
#[ignore = "galamay-protocol: EffectOp lacks list, stat and read, which section 3 allows"]
fn protocol_accepts_every_effect_op_the_spec_lists() {
    for op in ["list", "stat", "read"] {
        let frame = format!(
            r#"{{"v":1,"type":"approval","id":"e1","tab":1,"task":"t1","calls":[{{"call_id":"c1","tool":"fs.read","summary":"s","risk":"write","reversible":true,"reason":"r","effects":[{{"op":"{op}","from":"C:/a"}}]}}]}}"#
        );
        assert!(decode::<EngineMessage>(&frame).is_ok(), "{op}");
    }
}

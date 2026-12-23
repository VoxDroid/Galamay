//! Hex in either case, and text that is not hex.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn hex_is_read_in_either_case_and_nothing_else() {
    assert_eq!(unhex32(&"Ab".repeat(32)), Some([0xab; 32]));
    for bad in ["g0", "0g"] {
        assert_eq!(unhex32(&bad.repeat(32)), None, "{bad}");
    }
}

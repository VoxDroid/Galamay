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

/// The top of the range would make some codes more likely than others, so
/// such a draw is thrown away and another is made.
#[test]
fn a_draw_from_the_uneven_top_of_the_range_is_made_again() {
    let mut draws = [u32::MAX, 4_294_000_000, 4_293_999_999].into_iter();
    let code = code_from(|b| {
        b.copy_from_slice(&draws.next().unwrap().to_le_bytes());
        Ok(())
    });
    assert_eq!(code.unwrap(), "999999");
    assert_eq!(draws.next(), None);
}

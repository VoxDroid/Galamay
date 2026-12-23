//! Where a long instruction file is cut.

use super::*;

#[test]
fn a_cut_ends_at_a_line_end_only_when_little_is_lost_by_it() {
    let text = format!("{}\n{}", "a".repeat(9), "b".repeat(20));
    assert_eq!(cut_at(&text, 10), "a".repeat(9));
    assert_eq!(cut_at(&text, 11), "a".repeat(9));
    // The line end lies too far back.
    assert_eq!(
        cut_at(&text, 20),
        format!("{}\n{}", "a".repeat(9), "b".repeat(10))
    );
    assert_eq!(cut_at("abcdef", 3), "abc");
}

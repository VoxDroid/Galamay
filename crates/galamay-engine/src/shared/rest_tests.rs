//! Word of a connection that is gone changes nothing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn word_of_a_connection_that_is_gone_changes_nothing() {
    let mut t = ConnTable::default();
    t.touch(7, Duration::ZERO);
    t.set_phase(7, Phase::Authed);
    assert_eq!(t.len(), 0);
}

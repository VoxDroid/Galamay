//! Roles past the limits.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn too_many_roles_and_names_that_are_not_one_short_line_are_refused() {
    let base = starters().remove(0);
    let named = |name: String| Role {
        name,
        ..base.clone()
    };
    assert!(check(&[named("a".repeat(MAX_NAME))]).is_ok());
    for name in ["a".repeat(MAX_NAME + 1), "a\u{7}b".into()] {
        assert!(check(&[named(name)]).unwrap_err().contains("name"));
    }
    let many: Vec<Role> = (0..=MAX_ROLES).map(|i| named(format!("r{i}"))).collect();
    assert!(check(&many).unwrap_err().contains("more than"));
}

//! Text that only looks like a secret from a distance.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn unchanged(text: &str) {
    assert_eq!(mask(text), (text.to_owned(), 0), "{text}");
}

#[test]
fn a_key_block_with_nothing_inside_is_left_alone() {
    unchanged(&format!("{BEGIN}PRIVATE KEY-----\n{END}PRIVATE KEY-----\n"));
}

#[test]
fn a_token_with_only_two_parts_is_left_alone() {
    let part = "eyJ".to_owned() + "abcdefghijklmnop";
    unchanged(&format!("{part}.{part} and {part}.{part}."));
}

#[test]
fn an_unclosed_substitution_after_a_secret_name_is_not_a_placeholder() {
    let text = format!("API_KEY={}", "$(cat-the-key-file");
    let (masked, n) = mask(&text);
    assert_eq!(n, 1, "{masked}");
    unchanged("API_KEY=$(cat-the-key-file)");
}

//! The backends that reach nothing, a noisy picture that must be scaled
//! down, and report lines for unusual disks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::picture::{picture, thumbnail};
use super::*;

/// A picture that does not compress: every byte differs from its neighbour.
fn noise(side: u32) -> RawImage {
    let mut x = 0x2545_f491_u32;
    let rgba = (0..side * side * 4)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect();
    RawImage {
        width: side,
        height: side,
        rgba,
    }
}

#[test]
fn a_build_without_the_system_says_so_for_every_picture() {
    let b = ExtraBackends::unavailable();
    assert!(
        b.screen
            .capture_screen(1)
            .unwrap_err()
            .contains("not available")
    );
    assert!(
        b.screen
            .capture_window(1)
            .unwrap_err()
            .contains("not available")
    );
    assert_eq!(format!("{b:?}"), "ExtraBackends { .. }");
}

#[test]
fn text_of_the_system_is_shown_escaped() {
    assert!(!escape_for_display("a\u{202e}b").contains('\u{202e}'));
}

#[test]
fn a_picture_too_large_as_it_is_is_scaled_until_it_fits() {
    let p = picture(&noise(1_400)).unwrap();
    assert!(p.png.len() <= galamay_protocol::extras::SCREEN_MAX_BYTES);
    assert!(p.width < 1_400);
    assert_eq!(p.original, Some((1_400, 1_400)));
    let small = thumbnail(&p.png, galamay_protocol::wire::MAX_IMAGE_PREVIEW_BASE64).unwrap();
    assert!(small.len() <= galamay_protocol::wire::MAX_IMAGE_PREVIEW_BASE64);
}

#[test]
fn a_picture_without_height_or_that_is_no_picture_is_refused() {
    let empty = RawImage {
        width: 1,
        height: 0,
        rgba: Vec::new(),
    };
    assert!(picture(&empty).is_err());
    assert!(
        thumbnail(b"junk", 1_000)
            .unwrap_err()
            .contains("preview could not be made")
    );
}

#[test]
fn a_disk_named_oddly_is_numbered_and_no_missing_tool_line_is_made() {
    let facts = SystemFacts {
        disks: vec![DiskFact {
            mount: "ab".into(),
            total: 1,
            free: 1,
        }],
        ..SystemFacts::default()
    };
    let text = super::report::render(&facts, &[("git".into(), Some("2".into()))]);
    assert!(text.contains("disk 1 has"), "{text}");
    assert!(!text.contains("not found"), "{text}");
}

//! A settings file of result sizes that cannot be read, and ids and counts past the limits.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

#[test]
fn a_file_of_sizes_that_cannot_be_read_is_said() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(SITE_SETTINGS_FILE)).unwrap();
    let (s, warning) = SiteSettings::load(dir.path());
    assert_eq!(s, SiteSettings::default());
    assert!(warning.unwrap().contains("could not be read"));
}

#[test]
fn only_so_many_sites_have_a_size_of_their_own() {
    let mut s = SiteSettings::default();
    assert!(s.set(&"a".repeat(33), Some(MIN_RESULT_CHARS)).is_err());
    for i in 0..SITES_MAX {
        s.set(&format!("site-{i}"), Some(MIN_RESULT_CHARS)).unwrap();
    }
    assert!(s.set("one-more", Some(MIN_RESULT_CHARS)).is_err());
    // One that has a size already may still change it.
    s.set("site-0", Some(MIN_RESULT_CHARS + 1)).unwrap();
    let listed = s.list();
    let own = listed.iter().find(|x| x.site == "site-0").unwrap();
    assert_eq!(own.name, "site-0");
    assert!(own.changed);
}

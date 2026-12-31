//! What the preferences keep of a new copy, and how one from before is told
//! from it.

use std::fs;

use super::*;

#[test]
fn a_new_copy_goes_to_the_tray_and_one_used_before_goes_on_asking() {
    let new = tempfile::tempdir().unwrap();
    let p = PrefsFile::open(new.path());
    assert!(p.prefs.setup_due);
    assert_eq!(p.prefs.close_window, CloseWindow::Tray);
    // Its journal tells a copy that was used and never set anything.
    let old = tempfile::tempdir().unwrap();
    fs::write(old.path().join("journal.db"), b"").unwrap();
    let p = PrefsFile::open(old.path());
    assert!(!p.prefs.setup_due);
    assert_eq!(p.prefs.close_window, CloseWindow::Ask);
    // So does a file written before there was a setup.
    fs::write(old.path().join(PREFS_FILE), br#"{"start_in_tray":true}"#).unwrap();
    let p = PrefsFile::open(old.path());
    assert!(!p.prefs.setup_due);
    assert_eq!(p.prefs.close_window, CloseWindow::Ask);
    assert_eq!(p.prefs.first_setup, None);
}

#[test]
fn a_file_that_cannot_be_read_asks_before_the_window_goes_anywhere() {
    // Damaged, on a copy that was used.
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("journal.db"), b"").unwrap();
    fs::write(d.path().join(PREFS_FILE), br#"{"close_window":"qu"#).unwrap();
    assert_eq!(
        PrefsFile::open(d.path()).prefs.close_window,
        CloseWindow::Ask
    );
    // And at the next start, the damaged file now set aside.
    assert_eq!(
        PrefsFile::open(d.path()).prefs.close_window,
        CloseWindow::Ask
    );
    // There and not readable at all.
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join(PREFS_FILE)).unwrap();
    let p = PrefsFile::open(d.path());
    assert_eq!(p.prefs.close_window, CloseWindow::Ask);
    assert!(!p.prefs.setup_due);
}

#[test]
fn a_new_copy_without_a_tray_asks_and_an_older_one_keeps_its_choice() {
    let new = tempfile::tempdir().unwrap();
    let mut p = PrefsFile::open(new.path());
    p.ask_in_a_new_copy();
    assert_eq!(p.prefs.close_window, CloseWindow::Ask);
    let mut again = PrefsFile::open(new.path());
    assert_eq!(again.prefs.close_window, CloseWindow::Ask);
    again.prefs.close_window = CloseWindow::Tray;
    assert!(again.save());
    let mut later = PrefsFile::open(new.path());
    later.ask_in_a_new_copy();
    assert_eq!(later.prefs.close_window, CloseWindow::Tray);
}

#[test]
fn what_a_new_copy_knows_is_written_once_its_data_folder_can_be_made() {
    let d = tempfile::tempdir().unwrap();
    let parent = d.path().join("parent");
    let data = parent.join("data");
    // A file is where the folder above it belongs.
    fs::write(&parent, b"").unwrap();
    let mut p = PrefsFile::open(&data);
    p.write_if_missing();
    p.look_again(&data);
    assert!(!data.exists());
    // It is out of the way, and the engine made the folder and its journal.
    fs::remove_file(&parent).unwrap();
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("journal.db"), b"").unwrap();
    p.look_again(&data);
    let again = PrefsFile::open(&data);
    assert!(again.prefs.setup_due);
    assert_eq!(again.prefs.language, None);
    // A file that is there is not written over.
    let mut stale = p;
    stale.prefs.start_in_tray = true;
    stale.write_if_missing();
    assert!(!PrefsFile::open(&data).prefs.start_in_tray);
}

#[test]
fn what_was_set_up_is_kept_until_it_is_taken_away() {
    let d = tempfile::tempdir().unwrap();
    let mut p = PrefsFile::open(d.path());
    let done = FirstSetup {
        folder: Some("/home/me/Galamay".into()),
        starts_with_computer: true,
    };
    p.prefs.first_setup = Some(done.clone());
    assert!(p.save());
    let mut again = PrefsFile::open(d.path());
    assert_eq!(again.prefs.first_setup, Some(done));
    again.prefs.first_setup = None;
    assert!(again.save());
    assert_eq!(PrefsFile::open(d.path()).prefs.first_setup, None);
}

/// What this copy took away goes from a file another copy wrote since; what
/// that copy set stays.
#[test]
fn a_change_goes_into_a_file_another_copy_wrote_since() {
    let with = |old_bypass_on, start_in_tray| Prefs {
        old_bypass_on,
        start_in_tray,
        ..Prefs::default()
    };
    let gone = with_changes(&with(true, false), &with(false, false), with(true, true));
    assert_eq!((gone.old_bypass_on, gone.start_in_tray), (false, true));
    let theirs = with_changes(&with(false, false), &with(false, false), with(true, false));
    assert!(theirs.old_bypass_on);
}

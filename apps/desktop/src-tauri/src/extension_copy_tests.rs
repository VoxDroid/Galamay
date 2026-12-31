use std::cell::Cell;

use super::*;

struct Dirs {
    _keep: tempfile::TempDir,
    source: PathBuf,
    data: PathBuf,
}

fn dirs(version: &str) -> Dirs {
    let keep = tempfile::tempdir().unwrap();
    let source = keep.path().join("packaged");
    let data = keep.path().join("data");
    put(&source, version);
    Dirs {
        source,
        data,
        _keep: keep,
    }
}

fn put(source: &Path, version: &str) {
    fs::create_dir_all(source.join("ui")).unwrap();
    fs::write(
        source.join(MANIFEST),
        format!(r#"{{"manifest_version":3,"version":"{version}"}}"#),
    )
    .unwrap();
    fs::write(source.join("ui").join("page.js"), version).unwrap();
}

/// Makes `link` name the folder `to`: a junction on Windows, which needs no
/// right to make.
fn link(to: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, link).unwrap();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, to])
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

fn page(copy: &ExtensionCopy) -> String {
    fs::read_to_string(copy.folder.as_ref().unwrap().join("ui").join("page.js")).unwrap()
}

#[test]
fn a_build_without_the_extension_does_nothing() {
    let d = dirs("1.0.0");
    fs::remove_file(d.source.join(MANIFEST)).unwrap();
    assert_eq!(sync(&d.source, &d.data), ExtensionCopy::default());
    assert!(!d.data.exists());
}

#[test]
fn the_copy_is_whole_marked_as_the_apps_and_follows_the_package() {
    let d = dirs("1.0.0");
    let first = sync(&d.source, &d.data);
    assert_eq!(first.folder.as_deref(), Some(&*d.data.join(FOLDER)));
    assert_eq!(
        (first.version.as_deref(), first.problem),
        (Some("1.0.0"), false)
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(d.data.join(FOLDER).join(MANIFEST)).unwrap()).unwrap();
    assert_eq!(manifest["version_name"], "1.0.0 (from the Galamay app)");
    assert_eq!(manifest["manifest_version"], 3);

    // A newer app: the new files are there, the gone ones are not.
    put(&d.source, "1.1.0");
    fs::write(d.source.join("new.js"), "n").unwrap();
    fs::write(d.data.join(FOLDER).join("old.js"), "o").unwrap();
    let next = sync(&d.source, &d.data);
    assert_eq!(next.version.as_deref(), Some("1.1.0"));
    assert_eq!(page(&next), "1.1.0");
    assert_eq!(
        names(&d.data.join(FOLDER)),
        ["manifest.json", "new.js", "ui"]
    );
    assert_eq!(names(&d.data), [LOCK, FOLDER]);
}

#[test]
fn a_copy_that_is_as_it_should_be_is_not_written_again() {
    let d = dirs("1.0.0");
    sync(&d.source, &d.data);
    let never = |_: &Path, _: &Path| -> io::Result<()> { panic!("nothing to swap") };
    assert!(!sync_with(&d.source, &d.data, &never).problem);
}

#[test]
fn a_copy_that_lost_or_changed_a_file_is_made_whole_again() {
    let d = dirs("1.0.0");
    sync(&d.source, &d.data);
    let file = d.data.join(FOLDER).join("ui").join("page.js");
    fs::write(&file, "changed by someone").unwrap();
    assert_eq!(page(&sync(&d.source, &d.data)), "1.0.0");
    fs::remove_file(&file).unwrap();
    assert_eq!(page(&sync(&d.source, &d.data)), "1.0.0");
}

#[test]
fn what_a_cut_off_start_left_is_cleared_away() {
    let d = dirs("1.0.0");
    fs::create_dir_all(d.data.join(STAGING).join("half")).unwrap();
    fs::write(d.data.join(OUTGOING), "a file, not a folder").unwrap();
    assert!(!sync(&d.source, &d.data).problem);
    assert_eq!(names(&d.data), [LOCK, FOLDER]);
}

#[test]
fn a_link_in_the_copy_or_in_its_place_is_removed_and_never_followed() {
    let d = dirs("1.0.0");
    let outside = d.data.with_file_name("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("kept.txt"), "kept").unwrap();
    sync(&d.source, &d.data);

    // Inside the copy.
    link(&outside, &d.data.join(FOLDER).join("planted"));
    let again = sync(&d.source, &d.data);
    assert!(!again.problem);
    assert_eq!(names(&d.data.join(FOLDER)), ["manifest.json", "ui"]);

    // In place of the copy, of the staging folder, of the old one and of the lock.
    for name in [FOLDER, STAGING, OUTGOING, LOCK] {
        remove(&d.data.join(name)).unwrap();
        link(&outside, &d.data.join(name));
        let made = sync(&d.source, &d.data);
        assert!(!made.problem, "{name}");
        assert_eq!(page(&made), "1.0.0");
        assert_eq!(names(&d.data), [LOCK, FOLDER], "{name}");
    }
    assert_eq!(names(&outside), ["kept.txt"]);
}

#[test]
fn a_link_in_the_package_is_not_copied() {
    let d = dirs("1.0.0");
    let outside = d.data.with_file_name("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), "s").unwrap();
    link(&outside, &d.source.join("planted"));
    let made = sync(&d.source, &d.data);
    assert!(!made.problem);
    assert_eq!(names(&d.data.join(FOLDER)), ["manifest.json", "ui"]);
}

#[test]
fn a_data_folder_that_cannot_be_written_is_told_and_nothing_is_offered() {
    let d = dirs("1.0.0");
    fs::write(&d.data, "a file where the folder should be").unwrap();
    let made = sync(&d.source, &d.data);
    assert_eq!(
        made,
        ExtensionCopy {
            problem: true,
            ..ExtensionCopy::default()
        }
    );
}

#[test]
fn a_swap_that_fails_keeps_the_earlier_copy() {
    let d = dirs("1.0.0");
    sync(&d.source, &d.data);
    put(&d.source, "2.0.0");

    // The earlier copy cannot be moved aside.
    let held = |_: &Path, _: &Path| -> io::Result<()> { Err(io::Error::other("held")) };
    let kept = sync_with(&d.source, &d.data, &held);
    assert_eq!(
        (kept.version.as_deref(), kept.problem),
        (Some("1.0.0"), true)
    );
    assert_eq!(page(&kept), "1.0.0");

    // The new one cannot be moved in: the earlier one goes back.
    let no_entry = |from: &Path, to: &Path| {
        if from.ends_with(STAGING) {
            return Err(io::Error::other("held"));
        }
        fs::rename(from, to)
    };
    let kept = sync_with(&d.source, &d.data, &no_entry);
    assert_eq!(
        (kept.version.as_deref(), kept.problem),
        (Some("1.0.0"), true)
    );
    assert_eq!(page(&kept), "1.0.0");

    // With no earlier copy there is nothing to put back.
    remove(&d.data.join(FOLDER)).unwrap();
    let none = sync_with(&d.source, &d.data, &no_entry);
    assert_eq!((none.folder, none.problem), (None, true));
}

#[test]
fn a_file_held_for_a_moment_does_not_stop_the_update() {
    let d = dirs("1.0.0");
    let tries = Cell::new(0);
    let slow = |from: &Path, to: &Path| {
        tries.set(tries.get() + 1);
        if tries.get() < 3 {
            return Err(io::Error::other("held"));
        }
        fs::rename(from, to)
    };
    assert!(!sync_with(&d.source, &d.data, &slow).problem);
    assert_eq!(tries.get(), 3);
}

#[test]
fn while_another_start_writes_the_copy_this_one_leaves_it() {
    let d = dirs("1.0.0");
    sync(&d.source, &d.data);
    put(&d.source, "2.0.0");
    let other = lock(&d.data.join(LOCK)).unwrap().unwrap();
    let meanwhile = sync(&d.source, &d.data);
    assert_eq!(
        (meanwhile.version.as_deref(), meanwhile.problem),
        (Some("1.0.0"), false)
    );
    drop(other);
    assert_eq!(sync(&d.source, &d.data).version.as_deref(), Some("2.0.0"));
}

#[test]
fn a_package_with_a_manifest_that_says_no_version_is_not_copied() {
    for bad in ["not json", r#"{"manifest_version":3}"#] {
        let d = dirs("1.0.0");
        fs::write(d.source.join(MANIFEST), bad).unwrap();
        let made = sync(&d.source, &d.data);
        assert_eq!((made.folder, made.problem), (None, true), "{bad}");
    }
}

#[test]
fn only_a_real_folder_with_a_manifest_of_its_own_has_a_version() {
    let d = dirs("1.0.0");
    assert_eq!(version_in(&d.data), None);
    fs::create_dir_all(&d.data).unwrap();
    for (bad, what) in [
        ("x", "not json"),
        ("{}", "no version"),
        (r#"{"version":1}"#, "a number"),
        (r#"{"version":""}"#, "empty"),
    ] {
        fs::write(d.data.join(MANIFEST), bad).unwrap();
        assert_eq!(version_in(&d.data), None, "{what}");
    }
    fs::write(d.data.join(MANIFEST), r#"{"version":"3"}"#).unwrap();
    assert_eq!(version_in(&d.data).as_deref(), Some("3"));
    let other = d.data.with_file_name("linked");
    link(&d.data, &other);
    assert_eq!(version_in(&other), None);
}

#[test]
fn nothing_there_is_removed_without_complaint_and_a_bad_path_is_told() {
    let d = dirs("1.0.0");
    assert!(remove(&d.data).is_ok());
    // A name no file system takes.
    assert!(remove(Path::new("bad\0name")).is_err());
    assert!(tree(&d.data).is_err());
    assert!(
        write(
            &d.source.join(MANIFEST),
            &Files::from([("a/b".into(), vec![])])
        )
        .is_err()
    );
}

/// Keeps `file` from being read until the returned value goes.
fn unreadable(file: &Path) -> impl Drop + use<> {
    struct Held {
        _file: Option<File>,
        _path: PathBuf,
    }
    impl Drop for Held {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let _ = fs::set_permissions(&self._path, fs::Permissions::from_mode(0o600));
            }
        }
    }
    #[cfg(windows)]
    let held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        // Shared with nobody: a second open is refused.
        Some(File::options().read(true).share_mode(0).open(file).unwrap())
    };
    #[cfg(unix)]
    let held = {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(file, fs::Permissions::from_mode(0o000)).unwrap();
        None
    };
    Held {
        _file: held,
        _path: file.to_path_buf(),
    }
}

#[test]
fn a_file_that_cannot_be_read_is_told_or_the_copy_is_made_again() {
    // In the package: nothing is copied.
    let d = dirs("1.0.0");
    let held = unreadable(&d.source.join("ui").join("page.js"));
    let made = sync(&d.source, &d.data);
    assert_eq!((made.folder, made.problem), (None, true));
    drop(held);

    // The manifest of the copy: it has no version to offer meanwhile.
    sync(&d.source, &d.data);
    let held = unreadable(&d.data.join(FOLDER).join(MANIFEST));
    assert_eq!(version_in(&d.data.join(FOLDER)), None);
    drop(held);
}

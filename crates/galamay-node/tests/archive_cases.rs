//! `fs.zip` and `fs.unzip`: what is left out of a new archive, and archives
//! and targets that are refused with nothing left behind.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;

use common::*;
use galamay_node::Status;
use serde_json::json;

fn entries(zip: &Path) -> Vec<String> {
    let mut a = zip::ZipArchive::new(fs::File::open(zip).unwrap()).unwrap();
    (0..a.len())
        .map(|i| a.by_index(i).unwrap().name().to_owned())
        .collect()
}

fn pack(e: &Env, sources: &[&str]) -> galamay_node::Outcome {
    let paths: Vec<String> = sources.iter().map(|s| e.p(s)).collect();
    e.run1("t", "fs.zip", json!({"paths": paths, "to": e.p("out.zip")}))
}

#[test]
fn a_deep_file_is_packed_or_the_answer_says_that_it_was_left_out() {
    let e = Env::new();
    let deep = format!("top/{}", "d/".repeat(33));
    fs::create_dir_all(e.sp(&deep)).unwrap();
    fs::write(e.sp(&format!("{deep}deep.txt")), "deep").unwrap();
    let o = pack(&e, &["top"]);
    let packed = entries(&e.sp("out.zip"))
        .iter()
        .any(|n| n.ends_with("deep.txt"));
    assert!(
        o.status != Status::Ok || packed || o.body.contains("left out"),
        "{}",
        o.body
    );
}

#[cfg(windows)]
#[test]
fn an_unreadable_folder_fails_the_archive_or_is_said_to_be_left_out() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::create_dir_all(e.sp("top/locked")).unwrap();
    fs::write(e.sp("top/locked/in.txt"), "1").unwrap();
    fs::write(e.sp("top/seen.txt"), "2").unwrap();
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(e.sp("top/locked"))
        .unwrap();
    let o = pack(&e, &["top"]);
    assert!(
        o.status != Status::Ok || o.body.contains("left out") || o.body.contains("could not"),
        "{}",
        o.body
    );
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_fails_the_archive_and_leaves_none() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::create_dir(e.sp("top")).unwrap();
    fs::write(e.sp("top/a.txt"), "1").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(e.sp("top/a.txt"))
        .unwrap();
    let o = pack(&e, &["top"]);
    drop(held);
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("Could not make"), "{}", o.body);
    assert!(!e.sp("out.zip").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn files_and_folders_go_in_under_their_own_names_and_links_are_counted() {
    let e = Env::new();
    fs::create_dir_all(e.sp("top/sub")).unwrap();
    fs::write(e.sp("top/sub/a.txt"), "1").unwrap();
    fs::write(e.sp("alone.txt"), "2").unwrap();
    dir_link(&e.sp("top/way"), &e.outside);
    let o = pack(&e, &["top", "alone.txt"]);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("1 links or protected"), "{}", o.body);
    assert_eq!(
        entries(&e.sp("out.zip")),
        ["top/", "top/sub/", "top/sub/a.txt", "alone.txt"]
    );
}

fn archive(path: &Path, build: impl FnOnce(&mut zip::ZipWriter<fs::File>)) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    build(&mut z);
    z.finish().unwrap();
}

#[test]
fn an_archive_that_cannot_be_extracted_whole_leaves_nothing() {
    let e = Env::new();
    let options = zip::write::SimpleFileOptions::default;
    archive(&e.sp("twice.zip"), |z| {
        for name in ["Name.txt", "name.TXT"] {
            z.start_file(name, options()).unwrap();
            z.write_all(b"x").unwrap();
        }
    });
    archive(&e.sp("through.zip"), |z| {
        z.start_file("a", options()).unwrap();
        z.write_all(b"x").unwrap();
        z.add_directory("a/b", options()).unwrap();
    });
    archive(&e.sp("link.zip"), |z| {
        z.add_symlink("way", "elsewhere", options()).unwrap();
    });
    fs::write(e.sp("text.zip"), "not an archive").unwrap();
    for (zip, words) in [
        ("twice.zip", "two entries with the name"),
        ("through.zip", "Could not extract"),
        ("link.zip", "holds a link"),
        ("text.zip", "is not a zip archive"),
        ("missing.zip", "missing.zip"),
    ] {
        // Without letter case two names are one only where the disk says so.
        if zip == "twice.zip" && !cfg!(windows) {
            continue;
        }
        let o = e.run1("t", "fs.unzip", json!({"path": e.p(zip), "to": e.p("out")}));
        assert_ne!(o.status, Status::Ok, "{zip}: {}", o.body);
        assert!(o.body.contains(words), "{zip}: {}", o.body);
        assert!(!e.sp("out").exists(), "{zip}");
        assert_no_temps(&e.scope);
    }
}

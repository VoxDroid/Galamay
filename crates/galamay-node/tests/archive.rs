//! fs.zip and fs.unzip (section 6, "Archives").
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::json;
use zip::write::SimpleFileOptions;

fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, data) in entries {
        if name.ends_with('/') {
            z.add_directory(*name, SimpleFileOptions::default())
                .unwrap();
        } else {
            z.start_file(*name, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
    }
    z.finish().unwrap();
}

#[test]
fn zip_then_unzip_round_trips_and_both_undo() {
    let e = Env::new();
    fs::create_dir_all(e.sp("src/inner")).unwrap();
    fs::write(e.sp("src/a.txt"), "alpha").unwrap();
    fs::write(e.sp("src/inner/b.txt"), "beta").unwrap();
    fs::write(e.sp("c.txt"), "gamma").unwrap();
    let o = e.ok1(
        "t",
        "fs.zip",
        json!({"paths": [e.p("src"), e.p("c.txt")], "to": e.p("out.zip")}),
    );
    assert!(o.body.contains("3 files and 2 folders"), "{}", o.body);
    let zip_step = o.step;
    let o = e.ok1(
        "t",
        "fs.unzip",
        json!({"path": e.p("out.zip"), "to": e.p("x")}),
    );
    assert!(o.body.contains("Extracted 3 files"), "{}", o.body);
    let unzip_step = o.step;
    assert_eq!(
        fs::read_to_string(e.sp("x/src/inner/b.txt")).unwrap(),
        "beta"
    );
    assert_eq!(fs::read_to_string(e.sp("x/c.txt")).unwrap(), "gamma");
    // Into an existing folder: refused.
    let o = e.run1(
        "t",
        "fs.unzip",
        json!({"path": e.p("out.zip"), "to": e.p("x")}),
    );
    assert_eq!(o.status, Status::Error);
    // Undo removes the extracted folder, then the archive.
    e.node.undo("t", unzip_step).unwrap();
    assert!(!e.sp("x").exists(), "extracted folder still there");
    e.node.undo("t", zip_step).unwrap();
    assert!(!e.sp("out.zip").exists());
    assert_no_temps(&e.base());
}

#[test]
fn unzip_keeps_a_changed_folder_on_undo() {
    let e = Env::new();
    make_zip(&e.sp("a.zip"), &[("d/", b""), ("d/f.txt", b"x")]);
    let o = e.ok1(
        "t",
        "fs.unzip",
        json!({"path": e.p("a.zip"), "to": e.p("out")}),
    );
    fs::write(e.sp("out/d/new.txt"), "mine").unwrap();
    let r = e.node.undo("t", o.step).unwrap();
    assert!(r.restored == 0, "{r:?}");
    assert!(e.sp("out/d/new.txt").exists());
}

#[test]
fn dangerous_archives_are_refused_before_anything_is_written() {
    let e = Env::new();
    type Entries<'a> = Vec<(&'a str, &'a [u8])>;
    let mut cases: Vec<(&str, Entries)> = vec![
        ("slip.zip", vec![("../evil.txt", b"x")]),
        ("deep.zip", vec![("a/../../evil.txt", b"x")]),
        ("abs.zip", vec![("/evil.txt", b"x")]),
        ("drive.zip", vec![("C:/evil.txt", b"x")]),
        ("stream.zip", vec![("a.txt:hidden", b"x")]),
        ("device.zip", vec![("CON", b"x")]),
    ];
    // Where names differ only in letter case, they are one file.
    if cfg!(any(windows, target_os = "macos")) {
        cases.push(("dup.zip", vec![("A.txt", b"x"), ("a.txt", b"y")]));
    }
    for (name, entries) in &cases {
        make_zip(&e.sp(name), entries);
        let o = e.run1(
            "t",
            "fs.unzip",
            json!({"path": e.p(name), "to": e.p("out")}),
        );
        assert_eq!(o.status, Status::Error, "{name}: {}", o.body);
        assert!(!e.sp("out").exists(), "{name}");
        assert!(
            !e.sp("evil.txt").exists() && !e.base().join("evil.txt").exists(),
            "{name}"
        );
    }
    assert_no_temps(&e.base());
    // Too many entries: refused before anything is written.
    let many: Vec<String> = (0..10_001).map(|i| format!("f{i}")).collect();
    let mut z = zip::ZipWriter::new(fs::File::create(e.sp("many.zip")).unwrap());
    for n in &many {
        z.start_file(n.as_str(), SimpleFileOptions::default())
            .unwrap();
    }
    z.finish().unwrap();
    let o = e.run1(
        "t",
        "fs.unzip",
        json!({"path": e.p("many.zip"), "to": e.p("out")}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("10,000"), "{}", o.body);
}

#[test]
fn zip_plans_are_checked() {
    let e = Env::new();
    fs::create_dir_all(e.sp("d")).unwrap();
    for args in [
        json!({"paths": [e.p("d")], "to": e.p("d/in.zip")}),
        json!({"paths": [e.p("d")], "to": e.p("out.tar")}),
        json!({"paths": [], "to": e.p("out.zip")}),
        json!({"paths": [e.p("d")], "to": e.o("out.zip")}),
    ] {
        let p = e.plan("t", &[req("z", "fs.zip", args.clone())]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{args}");
    }
}

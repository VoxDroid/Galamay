//! Paths that cannot be followed to a place Galamay can judge: each one is
//! refused with the reason, and nothing is read or written.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::Command;

use common::*;
use galamay_node::{Access, Status};
use serde_json::json;

/// `p` as `mklink` wants it, with any part that is not Unicode kept.
fn back(p: &Path) -> OsString {
    let wide: Vec<u16> = p
        .as_os_str()
        .encode_wide()
        .map(|c| {
            if c == u16::from(b'/') {
                u16::from(b'\\')
            } else {
                c
            }
        })
        .collect();
    OsString::from_wide(&wide)
}

fn refused(e: &Env, path: &str, why: &str) {
    for (tool, args) in [
        ("fs.read", json!({ "path": path })),
        ("fs.write", json!({ "path": path, "content": "x" })),
    ] {
        let o = e.run1("t", tool, args);
        assert_eq!(o.status, Status::Blocked, "{tool} {path}: {}", o.body);
        assert!(o.body.contains(why), "{tool} {path}: {}", o.body);
    }
}

#[test]
fn a_drive_that_is_not_there_is_said_to_be_unreachable() {
    let e = Env::new();
    let letter = ('D'..='Z')
        .rev()
        .find(|l| fs::metadata(format!("{l}:\\")).is_err())
        .expect("a free drive letter");
    refused(&e, &format!("{letter}:/folder/a.txt"), "cannot be reached");
    let err = e
        .node
        .add_scope(&format!("{letter}:/folder"), Access::Read)
        .unwrap_err();
    assert!(err.to_string().contains("cannot be reached"), "{err}");
}

#[test]
fn a_link_that_leads_to_itself_is_refused() {
    let e = Env::new();
    // The target is the link's own name, so following it never ends.
    junction(&e.sp("round"), &e.sp("round"));
    refused(&e, &e.p("round"), "could not check where");
    refused(&e, &e.p("round/a.txt"), "could not check where");
    assert!(!e.sp("round/a.txt").exists());
}

#[test]
fn a_link_to_a_folder_with_a_name_that_is_not_unicode_is_refused() {
    let e = Env::new();
    let mut wide: Vec<u16> = "odd-".encode_utf16().collect();
    wide.push(0xD800);
    let odd = e.scope.join(OsString::from_wide(&wide));
    fs::create_dir(&odd).unwrap();
    fs::write(odd.join("a.txt"), "inside").unwrap();
    let out = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(back(&e.scope.join("way")))
        .arg(back(&odd))
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    refused(&e, &e.p("way/a.txt"), "not valid Unicode");
    assert_eq!(fs::read_to_string(odd.join("a.txt")).unwrap(), "inside");
    // The same file is not reachable as a new name either.
    refused(&e, &e.p("way/new.txt"), "not valid Unicode");
    assert!(!odd.join("new.txt").exists());
}

#[test]
fn a_link_whose_name_looks_like_a_short_name_is_still_judged_by_where_it_leads() {
    let e = Env::new();
    fs::write(e.outside.join("secret.txt"), "outside text").unwrap();
    junction(&e.sp("way~1"), &e.outside);
    refused(&e, &e.p("way~1/secret.txt"), "outside the folders");
    assert_eq!(
        fs::read_to_string(e.outside.join("secret.txt")).unwrap(),
        "outside text"
    );
}

#[test]
fn going_up_from_a_link_stays_where_windows_would_stay() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "in the folder").unwrap();
    fs::write(e.outside.parent().unwrap().join("a.txt"), "above").unwrap();
    junction(&e.sp("way"), &e.outside);
    // `..` is removed from the text, so the link is never entered.
    let o = e.ok1("t", "fs.read", json!({ "path": e.p("way/../a.txt") }));
    assert!(o.body.contains("in the folder"), "{}", o.body);
    assert!(!o.body.contains("above"), "{}", o.body);
}

#[test]
fn the_long_form_with_a_prefix_is_the_same_file() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "same file").unwrap();
    for path in [
        format!("//?/{}", e.p("a.txt")),
        format!(r"\\?\{}", e.p("a.txt").replace('/', "\\")),
    ] {
        let o = e.ok1("t", "fs.read", json!({ "path": path }));
        assert!(o.body.contains("same file"), "{}", o.body);
    }
}

#[test]
fn a_new_name_under_a_file_is_not_created() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    let before = snapshot(&e.scope);
    let o = e.run1(
        "t",
        "fs.write",
        json!({ "path": e.p("a.txt/new.txt"), "content": "x" }),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(snapshot(&e.scope), before);
    assert!(!Path::new(&e.p("a.txt/new.txt")).exists());
}

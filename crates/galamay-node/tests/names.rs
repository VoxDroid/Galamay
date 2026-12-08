//! Section 7 item 11: names are shown so that two different names never
//! look the same, including names that are not valid Unicode and names with
//! invisible characters.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsString;
use std::fs;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::json;

/// Names that differ only in parts that are not valid Unicode, and a valid
/// name that the old lossy display would have shown like them. `None` when
/// this system does not allow such names.
fn invalid_names() -> Option<Vec<(OsString, &'static str)>> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        Some(vec![
            (OsString::from_wide(&[0x61, 0xD800, 0x62]), "a\\u{D800}b"),
            (OsString::from_wide(&[0x61, 0xDFFF, 0x62]), "a\\u{DFFF}b"),
            (OsString::from("a\u{FFFD}b"), "a\u{FFFD}b"),
        ])
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(vec![
            (OsString::from_vec(b"a\xffb".to_vec()), "a\\u{DCFF}b"),
            (OsString::from_vec(b"a\xfeb".to_vec()), "a\\u{DCFE}b"),
            (OsString::from("a\u{FFFD}b"), "a\u{FFFD}b"),
        ])
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

#[test]
fn names_that_are_not_valid_unicode_are_shown_distinctly_and_still_handled() {
    let Some(names) = invalid_names() else {
        skip("no names that are not valid Unicode on this system");
        return;
    };
    let e = Env::new();
    let dir = e.sp("odd");
    fs::create_dir(&dir).unwrap();
    for (n, _) in &names {
        if let Err(err) = fs::write(dir.join(n), b"x") {
            // macOS refuses names that are not valid UTF-8.
            skip(&format!("this filesystem refuses such a name: {err}"));
            return;
        }
    }
    // The listing shows each one differently.
    let o = e.ok1("t", "fs.list", json!({"path": e.p("odd")}));
    let shown: Vec<&str> = o
        .body
        .lines()
        .skip(2)
        .filter_map(|l| l.rsplit('\t').next())
        .collect();
    for (_, expected) in &names {
        assert!(shown.contains(expected), "{expected} not in {shown:?}");
    }
    assert_eq!(shown.len(), names.len());
    // The approval for deleting the folder shows them differently too.
    let p = e.plan("t", &[req("c1", "fs.delete", json!({"path": e.p("odd")}))]);
    assert_eq!(p[0].verdict, Verdict::NeedsApproval, "{}", p[0].reason);
    let sample = &p[0].contents.as_ref().unwrap().sample;
    for (_, expected) in &names {
        assert!(
            sample.iter().any(|s| s == expected),
            "{expected} not in {sample:?}"
        );
    }
    // The sample is in the order of the listing (section 6): names that
    // are not valid Unicode sort where U+FFFD would, between the names
    // around them, not first.
    fs::write(dir.join("0.txt"), b"x").unwrap();
    fs::write(dir.join("b.txt"), b"x").unwrap();
    let o = e.ok1("t", "fs.list", json!({"path": e.p("odd")}));
    let listed: Vec<String> = o
        .body
        .lines()
        .skip(2)
        .filter_map(|l| l.rsplit('\t').next())
        .map(String::from)
        .collect();
    let p = e.plan("t", &[req("c1", "fs.delete", json!({"path": e.p("odd")}))]);
    let sample = &p[0].contents.as_ref().unwrap().sample;
    assert_eq!(sample, &listed);
    assert_eq!(listed.first().map(String::as_str), Some("0.txt"));
    assert_eq!(listed.last().map(String::as_str), Some("b.txt"));
    fs::remove_file(dir.join("0.txt")).unwrap();
    fs::remove_file(dir.join("b.txt")).unwrap();
    // Deleting and undoing act on the real names.
    let o = e.run1("t", "fs.delete", json!({"path": e.p("odd")}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(!dir.exists());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    for (n, _) in &names {
        assert_eq!(fs::read(dir.join(n)).unwrap(), b"x");
    }
}

#[test]
fn invisible_characters_in_names_are_shown_as_escapes() {
    let e = Env::new();
    let names = [
        ("zero\u{200B}width.txt", "zero\\u{200B}width.txt"),
        ("joiner\u{200D}.txt", "joiner\\u{200D}.txt"),
        ("bom\u{FEFF}.txt", "bom\\u{FEFF}.txt"),
        ("soft\u{AD}hyphen.txt", "soft\\u{AD}hyphen.txt"),
        ("blank\u{3164}.txt", "blank\\u{3164}.txt"),
        ("braille\u{2800}.txt", "braille\\u{2800}.txt"),
        (
            "e\u{301}\u{302}\u{303}\u{304}.txt",
            "e\u{301}\u{302}\u{303}\\u{304}.txt",
        ),
        ("spelled\\u{200B}.txt", "spelled\\u{5C}u{200B}.txt"),
        ("plain.txt", "plain.txt"),
    ];
    let names: Vec<_> = names
        .into_iter()
        .filter(|(n, _)| !n.contains('\\') || cfg!(unix))
        .collect();
    fs::create_dir(e.sp("inv")).unwrap();
    for (n, _) in &names {
        fs::write(e.sp("inv").join(n), b"x").unwrap();
    }
    let o = e.ok1("t", "fs.list", json!({"path": e.p("inv")}));
    for (_, shown) in &names {
        assert!(
            o.body.contains(&format!("\t{shown}\n")) || o.body.ends_with(&format!("\t{shown}")),
            "{shown} in {}",
            o.body
        );
    }
    let p = e.plan(
        "t",
        &[req(
            "c1",
            "fs.delete",
            json!({"path": e.p("inv/zero\u{200B}width.txt")}),
        )],
    );
    assert!(
        p[0].summary.contains("zero\\u{200B}width.txt"),
        "{}",
        p[0].summary
    );
    assert_eq!(
        p[0].effects[0].from.as_deref().unwrap().rsplit('/').next(),
        Some("zero\\u{200B}width.txt")
    );
}

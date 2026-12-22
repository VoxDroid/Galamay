//! The approval for deleting or moving a folder shows what is inside it
//! (section 7 item 12): counts, total size and a sample of paths.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{CONTENTS_SAMPLE, FolderContents, Planned, Status, Verdict};
use serde_json::json;

fn photos(e: &Env) {
    fs::create_dir_all(e.sp("photos/2024")).unwrap();
    for i in 0..3 {
        fs::write(e.sp(&format!("photos/p{i}.jpg")), vec![1u8; 100]).unwrap();
    }
    fs::write(e.sp("photos/2024/wedding.jpg"), vec![2u8; 1_000]).unwrap();
}

fn plan1(e: &Env, tool: &str, args: serde_json::Value) -> Planned {
    e.plan("t", &[req("c1", tool, args)]).remove(0)
}

fn photos_contents() -> FolderContents {
    FolderContents {
        files: 4,
        folders: 1,
        bytes: 1_300,
        sample: vec![
            "2024/".into(),
            "2024/wedding.jpg".into(),
            "p0.jpg".into(),
            "p1.jpg".into(),
            "p2.jpg".into(),
        ],
        more: 0,
        complete: true,
    }
}

#[test]
fn deleting_a_folder_shows_what_is_inside_it() {
    let e = Env::new();
    photos(&e);
    let p = plan1(&e, "fs.delete", json!({"path": e.p("photos")}));
    assert_eq!(p.verdict, Verdict::NeedsApproval);
    assert_eq!(p.contents, Some(photos_contents()));
    assert!(
        p.summary
            .ends_with("Files inside: 4, folders inside: 1 (1,300 bytes)"),
        "{}",
        p.summary
    );
    // The wire form carries the same, with these exact names.
    let v = serde_json::to_value(&p).unwrap();
    assert_eq!(
        v["contents"],
        json!({
            "files": 4, "folders": 1, "bytes": 1300,
            "sample": ["2024/", "2024/wedding.jpg", "p0.jpg", "p1.jpg", "p2.jpg"],
            "more": 0, "complete": true,
        })
    );
    // The approved call still runs, and undo brings everything back.
    let before = snapshot(&e.sp("photos"));
    let o = e
        .node
        .execute(
            "t",
            &[req("c1", "fs.delete", json!({"path": e.p("photos")}))],
            &[galamay_node::Approval::allow_once("c1")],
        )
        .unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    e.node.undo("t", None).unwrap();
    assert_eq!(snapshot(&e.sp("photos")), before);
}

#[test]
fn moving_a_folder_shows_what_is_inside_it() {
    let e = Env::new();
    photos(&e);
    let p = plan1(
        &e,
        "fs.move",
        json!({"from": e.p("photos"), "to": e.p("pictures")}),
    );
    assert_eq!(p.verdict, Verdict::NeedsApproval);
    assert_eq!(p.contents, Some(photos_contents()));
    assert!(
        p.summary
            .ends_with("Files inside: 4, folders inside: 1 (1,300 bytes)"),
        "{}",
        p.summary
    );
}

#[test]
fn calls_on_files_and_reads_have_no_contents() {
    let e = Env::new();
    photos(&e);
    fs::write(e.sp("a.txt"), "a").unwrap();
    for (tool, args) in [
        ("fs.delete", json!({"path": e.p("a.txt")})),
        ("fs.move", json!({"from": e.p("a.txt"), "to": e.p("b.txt")})),
        (
            "fs.write",
            json!({"path": e.p("a.txt"), "content": "b", "overwrite": true}),
        ),
        ("fs.list", json!({"path": e.p("photos")})),
        ("fs.stat", json!({"path": e.p("photos")})),
        ("fs.mkdir", json!({"path": e.p("new")})),
    ] {
        let p = plan1(&e, tool, args);
        assert_ne!(p.verdict, Verdict::Blocked, "{tool}: {}", p.reason);
        assert_eq!(p.contents, None, "{tool}");
        let v = serde_json::to_value(&p).unwrap();
        assert!(v.get("contents").is_none(), "{tool}: {v}");
    }
    // A folder copy is blocked, so there is no approval to show.
    let p = plan1(
        &e,
        "fs.copy",
        json!({"from": e.p("photos"), "to": e.p("copy")}),
    );
    assert_eq!(p.verdict, Verdict::Blocked);
    assert_eq!(p.contents, None);
}

#[test]
fn an_empty_folder_says_so() {
    let e = Env::new();
    fs::create_dir(e.sp("empty")).unwrap();
    let p = plan1(&e, "fs.delete", json!({"path": e.p("empty")}));
    let c = p.contents.unwrap();
    assert_eq!((c.files, c.folders, c.bytes, c.more), (0, 0, 0, 0));
    assert!(c.sample.is_empty() && c.complete);
    assert!(p.summary.ends_with("It is empty"), "{}", p.summary);
}

#[test]
fn the_sample_is_the_first_twenty_in_a_fixed_order_and_counts_the_rest() {
    let e = Env::new();
    fs::create_dir_all(e.sp("big/Sub")).unwrap();
    // Created in reverse, mixed case: the order must not depend on either.
    for i in (0..30).rev() {
        let name = if i % 2 == 0 {
            format!("File{i:02}.txt")
        } else {
            format!("file{i:02}.txt")
        };
        fs::write(e.sp("big").join(name), "12345").unwrap();
    }
    fs::write(e.sp("big/Sub/inner.txt"), "1").unwrap();
    fs::write(e.sp("big/a.txt"), "").unwrap();
    let p = plan1(&e, "fs.delete", json!({"path": e.p("big")}));
    let c = p.contents.unwrap();
    assert_eq!(c.files, 32);
    assert_eq!(c.folders, 1);
    assert_eq!(c.bytes, 30 * 5 + 1);
    assert_eq!(c.sample.len(), CONTENTS_SAMPLE);
    assert_eq!(c.more, 33 - CONTENTS_SAMPLE as u64);
    assert!(c.complete);
    let mut expected = vec!["a.txt".to_string()];
    for i in 0..19 {
        expected.push(if i % 2 == 0 {
            format!("File{i:02}.txt")
        } else {
            format!("file{i:02}.txt")
        });
    }
    assert_eq!(c.sample, expected);
    // Planning again gives exactly the same.
    let again = plan1(&e, "fs.delete", json!({"path": e.p("big")}));
    assert_eq!(again.contents.unwrap(), c);
}

#[test]
fn hidden_and_direction_characters_in_the_sample_are_escaped() {
    let e = Env::new();
    fs::create_dir_all(e.sp("odd/in\u{202E}gpj.exe")).unwrap();
    fs::write(e.sp("odd/in\u{202E}gpj.exe/x\u{2066}y.txt"), "x").unwrap();
    if cfg!(unix) {
        fs::write(e.sp("odd/new\nline.txt"), "x").unwrap();
    }
    let p = plan1(&e, "fs.delete", json!({"path": e.p("odd")}));
    let c = p.contents.unwrap();
    assert!(
        c.sample.contains(&"in\\u{202E}gpj.exe/".to_string()),
        "{:?}",
        c.sample
    );
    assert!(
        c.sample
            .contains(&"in\\u{202E}gpj.exe/x\\u{2066}y.txt".to_string()),
        "{:?}",
        c.sample
    );
    if cfg!(unix) {
        assert!(c.sample.contains(&"new\\u{A}line.txt".to_string()));
    }
    for s in &c.sample {
        assert!(
            !s.chars()
                .any(|ch| ch.is_control() || ch == '\u{202E}' || ch == '\u{2066}')
        );
    }
}

#[test]
fn links_inside_are_counted_but_not_followed() {
    let e = Env::new();
    fs::create_dir_all(e.sp("withlink")).unwrap();
    fs::write(e.sp("withlink/real.txt"), "abc").unwrap();
    // A folder outside the scope with many files; the link leads there.
    let far = e.outside.join("far");
    fs::create_dir_all(&far).unwrap();
    for i in 0..50 {
        fs::write(far.join(format!("{i}.bin")), vec![0u8; 1_000]).unwrap();
    }
    dir_link(&e.sp("withlink/link"), &far);
    let p = plan1(&e, "fs.delete", json!({"path": e.p("withlink")}));
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    let c = p.contents.unwrap();
    assert_eq!(c.files, 2, "{c:?}");
    assert_eq!(c.folders, 0);
    assert_eq!(c.bytes, 3);
    assert_eq!(c.sample, vec!["link".to_string(), "real.txt".to_string()]);
    assert!(c.complete);
    remove_dir_link(&e.sp("withlink/link"));
}

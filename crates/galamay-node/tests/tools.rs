//! Each tool of section 6, and undo of each change (section 8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{NodeOptions, Status, StepStatus};
use serde_json::json;

#[test]
fn list_pages_fit_one_result_body_sorted_by_name() {
    let e = Env::new();
    for i in 0..450 {
        fs::write(e.sp(&format!("f{i:03}.txt")), "").unwrap();
    }
    fs::create_dir(e.sp("Zfolder")).unwrap();
    let o = e.ok1("t", "fs.list", json!({"path": e.p("")}));
    assert!(
        o.body
            .contains("451 entries, sorted by name. This page shows"),
        "{}",
        o.body
    );
    assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
    let lines: Vec<&str> = o
        .body
        .lines()
        .skip(2)
        .filter(|l| l.contains('\t'))
        .collect();
    assert!(lines.len() > 100, "{}", lines.len());
    assert!(lines[0].ends_with("\tf000.txt"), "{}", lines[0]);
    let next = lines.len();
    assert!(lines[next - 1].ends_with(&format!("\tf{:03}.txt", next - 1)));
    assert!(
        o.body.contains(&format!(
            "call fs.list with \"offset\": {next} to see the next ones."
        )),
        "{}",
        o.body
    );
    let o = e.ok1("t", "fs.list", json!({"path": e.p(""), "offset": next}));
    assert!(
        o.body
            .lines()
            .nth(2)
            .unwrap()
            .ends_with(&format!("\tf{next:03}.txt")),
        "{}",
        o.body
    );
    // The folder sorts last (`f` before `Z` without regard to case).
    let o = e.ok1("t", "fs.list", json!({"path": e.p(""), "offset": 450}));
    assert!(o.body.contains("folder\t-\t"));
    assert!(o.body.trim_end().ends_with("\tZfolder"));
    let o = e.run1("t", "fs.list", json!({"path": e.p(""), "offset": 451}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("Offset 451 is past the end"), "{}", o.body);
}

#[test]
fn list_of_empty_folder_and_of_a_file() {
    let e = Env::new();
    let o = e.ok1("t", "fs.list", json!({"path": e.p("")}));
    assert!(o.body.ends_with("is empty."));
    fs::write(e.sp("a.txt"), "a").unwrap();
    let o = e.run1("t", "fs.list", json!({"path": e.p("a.txt")}));
    assert_eq!(o.status, Status::Error);
}

#[test]
fn list_escapes_control_characters_in_names() {
    let e = Env::new();
    // Tabs are legal in names on Unix only; on Windows use a plain odd name.
    let name = if cfg!(windows) { "a b" } else { "a\tb\nc" };
    fs::write(e.sp(name), "").unwrap();
    let o = e.ok1("t", "fs.list", json!({"path": e.p("")}));
    assert_eq!(o.body.lines().count(), 3, "{}", o.body);
}

#[test]
fn stat_reports_type_size_time_and_read_only() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "hello").unwrap();
    let o = e.ok1("t", "fs.stat", json!({"path": e.p("a.txt")}));
    assert!(
        o.body.contains(
            "
exists: yes
"
        ),
        "{}",
        o.body
    );
    assert!(o.body.contains("type: file"));
    assert!(o.body.contains("size: 5 bytes"));
    assert!(o.body.contains("read-only: no"));
    let o = e.ok1("t", "fs.stat", json!({"path": e.p("")}));
    assert!(o.body.contains("type: folder"));
}

/// Asking whether something exists is not a failure: `fs.stat` on a
/// missing path is `ok` and says `exists: no`, in a folder that exists or
/// not.
#[test]
fn stat_of_a_missing_path_is_ok_and_says_it_does_not_exist() {
    let e = Env::new();
    for rel in ["nope", "no/such/folder/x.txt"] {
        let o = e.run1("t", "fs.stat", json!({"path": e.p(rel)}));
        assert_eq!(o.status, Status::Ok, "{}", o.body);
        assert_eq!(o.body.lines().nth(1), Some("exists: no"), "{}", o.body);
        assert_eq!(o.body.lines().count(), 2, "{}", o.body);
    }
}

/// The content part of an fs.read body (everything after the header line).
fn content(body: &str) -> &str {
    body.split_once('\n').map(|(_, c)| c).unwrap_or("")
}

/// The `"offset": N` the body asks for next, if any.
fn next_offset(body: &str) -> Option<u64> {
    let i = body.lines().next()?.find("\"offset\": ")?;
    let rest = &body[i + 10..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[test]
fn read_returns_utf8_content_with_size_and_range() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "héllo wörld").unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
    assert!(o.body.contains("has 13 bytes in total"), "{}", o.body);
    assert!(o.body.contains("bytes 0 to 13"), "{}", o.body);
    assert!(o.body.contains("the end of the file"));
    assert_eq!(content(&o.body), "héllo wörld");
    assert_eq!(next_offset(&o.body), None);
}

#[test]
fn read_cut_inside_a_multibyte_character_moves_back_to_its_start() {
    let e = Env::new();
    // h(1) é(2) ...: a cut at 2 falls inside "é".
    fs::write(e.sp("a.txt"), "héllo").unwrap();
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": e.p("a.txt"), "max_bytes": 2}),
    );
    assert_eq!(content(&o.body), "h");
    assert_eq!(next_offset(&o.body), Some(1));
    // Four-byte emoji cut at every possible place.
    fs::write(e.sp("e.txt"), "ab\u{1F600}cd").unwrap(); // a b | f0 9f 98 80 | c d
    for (max, want, next) in [
        (3, "ab", 2),
        (4, "ab", 2),
        (5, "ab", 2),
        (6, "ab\u{1F600}", 6),
    ] {
        let o = e.ok1(
            "t",
            "fs.read",
            json!({"path": e.p("e.txt"), "max_bytes": max}),
        );
        assert_eq!(content(&o.body), want, "max {max}");
        assert_eq!(next_offset(&o.body), Some(next), "max {max}");
    }
    let o = e.run1(
        "t",
        "fs.read",
        json!({"path": e.p("e.txt"), "offset": 2, "max_bytes": 3}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("at least 4"), "{}", o.body);
}

#[test]
fn read_offset_inside_a_character_is_an_error_naming_the_nearest_offset() {
    let e = Env::new();
    fs::write(e.sp("e.txt"), "ab\u{1F600}cd").unwrap();
    for (off, nearest) in [(3, 2), (4, 2), (5, 6)] {
        let o = e.run1("t", "fs.read", json!({"path": e.p("e.txt"), "offset": off}));
        assert_eq!(o.status, Status::Error);
        assert!(
            o.body.contains(&format!(
                "nearest offset where a character starts is {nearest}"
            )),
            "{off}: {}",
            o.body
        );
    }
    let o = e.ok1("t", "fs.read", json!({"path": e.p("e.txt"), "offset": 6}));
    assert_eq!(content(&o.body), "cd");
}

#[test]
fn read_offset_at_the_end_returns_nothing_and_past_the_end_is_an_error() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "abc").unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("a.txt"), "offset": 3}));
    assert!(o.body.contains("nothing more to read"), "{}", o.body);
    assert_eq!(content(&o.body), "");
    let o = e.run1("t", "fs.read", json!({"path": e.p("a.txt"), "offset": 4}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("past the end"), "{}", o.body);
    // Reaching the end returns no content, so it does not taint.
    assert!(!e.node.tasks().unwrap().iter().any(|t| t.tainted));
}

#[test]
fn read_empty_file() {
    let e = Env::new();
    fs::write(e.sp("empty.txt"), "").unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("empty.txt")}));
    assert!(o.body.contains("is empty (0 bytes)"), "{}", o.body);
    assert_eq!(content(&o.body), "");
    let o = e.run1(
        "t",
        "fs.read",
        json!({"path": e.p("empty.txt"), "offset": 1}),
    );
    assert_eq!(o.status, Status::Error);
}

#[test]
fn read_large_file_page_by_page_returns_exactly_the_original_bytes() {
    let e = Env::new();
    // About 1 MB of mixed one- to four-byte characters and line breaks.
    let pieces = ["a", "é", "€", "\u{1F600}", "\n", "日本", "z\r\n", "Ω"];
    let mut text = String::new();
    let mut i = 0usize;
    while text.len() < 1_000_000 {
        text.push_str(pieces[(i * 7 + i / 3) % pieces.len()]);
        i += 1;
    }
    fs::write(e.sp("big.txt"), &text).unwrap();
    let mut got = String::new();
    let mut offset = 0u64;
    let mut pages = 0;
    loop {
        let o = e.ok1(
            "t",
            "fs.read",
            json!({"path": e.p("big.txt"), "offset": offset}),
        );
        let c = content(&o.body);
        assert!(c.len() <= 6000);
        assert!(
            o.body.chars().count() <= 8000,
            "body too long for one result"
        );
        got.push_str(c);
        pages += 1;
        match next_offset(&o.body) {
            Some(n) => {
                assert!(n > offset);
                offset = n;
            }
            None => break,
        }
    }
    assert_eq!(got.as_bytes(), text.as_bytes());
    assert!(pages >= 167, "{pages}");
}

#[test]
fn read_limit_defaults_to_6000_and_caps_at_6000() {
    let e = Env::new();
    fs::write(e.sp("big.txt"), "a".repeat(20_000)).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("big.txt")}));
    assert_eq!(content(&o.body).len(), 6000);
    assert!(o.body.contains("bytes 0 to 6000"));
    let p = e.plan(
        "t",
        &[req(
            "c1",
            "fs.read",
            json!({"path": e.p("big.txt"), "max_bytes": 6001}),
        )],
    );
    assert_eq!(p[0].verdict, galamay_node::Verdict::Blocked);
}

#[test]
fn read_of_a_folder_is_an_error() {
    let e = Env::new();
    let o = e.run1("t", "fs.read", json!({"path": e.p("")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("Use fs.list"));
}

#[test]
fn mkdir_creates_missing_parents_and_undo_removes_them() {
    let e = Env::new();
    let o = e.ok1("t", "fs.mkdir", json!({"path": e.p("a/b/c")}));
    assert!(o.body.contains("2 parent folders"), "{}", o.body);
    assert!(e.sp("a/b/c").is_dir());
    let o = e.ok1("t", "fs.mkdir", json!({"path": e.p("a/b/c")}));
    assert!(o.body.contains("already exists"));
    assert_eq!(o.step, None);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert!(!e.sp("a").exists());
}

#[test]
fn mkdir_undo_keeps_a_folder_that_got_new_content() {
    let e = Env::new();
    e.ok1("t", "fs.mkdir", json!({"path": e.p("a/b")}));
    fs::write(e.sp("a/user.txt"), "mine").unwrap();
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert_eq!(r.failed.len(), 1);
    assert!(r.failed[0].reason.contains("not empty"), "{r:?}");
    assert_eq!(fs::read_to_string(e.sp("a/user.txt")).unwrap(), "mine");
}

#[test]
fn write_creates_a_new_file_and_never_overwrites_without_the_flag() {
    let e = Env::new();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "one"}),
    );
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "one");
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "two"}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("never replaces a file silently"));
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "one");
    assert_no_temps(&e.scope);
}

#[test]
fn write_needs_an_existing_parent_folder() {
    let e = Env::new();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("no/a.txt"), "content": "x"}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("Create it first with fs.mkdir"));
}

#[test]
fn write_overwrite_saves_old_content_and_undo_restores_it_with_its_time() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "original").unwrap();
    let old_time = fs::metadata(e.sp("a.txt")).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let o = e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "replaced", "overwrite": true}),
    );
    assert!(o.body.contains("old content is saved"));
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "replaced");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (1, 0), "{r:?}");
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "original");
    assert_eq!(
        fs::metadata(e.sp("a.txt")).unwrap().modified().unwrap(),
        old_time
    );
    assert_no_temps(&e.scope);
}

#[test]
fn write_overwrite_refuses_a_read_only_file() {
    let e = Env::new();
    fs::write(e.sp("ro.txt"), "keep").unwrap();
    let mut perms = fs::metadata(e.sp("ro.txt")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(e.sp("ro.txt"), perms).unwrap();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("ro.txt"), "content": "x", "overwrite": true}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("read-only"));
    assert_eq!(fs::read_to_string(e.sp("ro.txt")).unwrap(), "keep");
}

#[test]
fn write_overwrite_on_a_missing_file_is_a_plain_write() {
    let e = Env::new();
    let p = e.plan(
        "t",
        &[req(
            "c1",
            "fs.write",
            json!({"path": e.p("n.txt"), "content": "x", "overwrite": true}),
        )],
    );
    assert_eq!(p[0].kind, Some(galamay_node::Kind::Write));
    assert_eq!(p[0].effects[0].op, "write");
}

#[test]
fn copy_copies_one_file_and_refuses_existing_targets_and_folders() {
    let e = Env::new();
    fs::write(e.sp("a.bin"), vec![7u8; 300_000]).unwrap();
    e.ok1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.bin"), "to": e.p("b.bin")}),
    );
    assert_eq!(fs::read(e.sp("b.bin")).unwrap(), vec![7u8; 300_000]);
    let o = e.run1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.bin"), "to": e.p("b.bin")}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("never replaces anything"));
    // A folder copy is refused when it is planned, so the user is never
    // asked to approve it.
    fs::create_dir(e.sp("d")).unwrap();
    let p = e.plan(
        "t",
        &[req(
            "c1",
            "fs.copy",
            json!({"from": e.p("d"), "to": e.p("d2")}),
        )],
    );
    assert_eq!(p[0].verdict, galamay_node::Verdict::Blocked);
    assert!(p[0].reason.contains("is a folder"), "{}", p[0].reason);
    let o = e.run1("t", "fs.copy", json!({"from": e.p("d"), "to": e.p("d2")}));
    assert_eq!(o.status, Status::Blocked);
    assert!(o.body.contains("is a folder"));
    assert!(!e.sp("d2").exists());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1);
    assert!(!e.sp("b.bin").exists());
    assert!(e.sp("a.bin").exists());
}

#[test]
fn move_renames_files_and_folders_and_undo_moves_them_back() {
    let e = Env::new();
    fs::create_dir_all(e.sp("d/sub")).unwrap();
    fs::write(e.sp("d/sub/x.txt"), "x").unwrap();
    fs::write(e.sp("f.txt"), "f").unwrap();
    let before = snapshot(&e.scope);
    e.ok1("t", "fs.move", json!({"from": e.p("d"), "to": e.p("e")}));
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("f.txt"), "to": e.p("e/g.txt")}),
    );
    assert!(e.sp("e/sub/x.txt").exists());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (2, 0), "{r:?}");
    assert_eq!(snapshot(&e.scope), before);
}

#[test]
fn move_refuses_existing_target_and_moving_a_folder_into_itself() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("a"), "a").unwrap();
    fs::write(e.sp("b"), "b").unwrap();
    let o = e.run1("t", "fs.move", json!({"from": e.p("a"), "to": e.p("b")}));
    assert_eq!(o.status, Status::Error);
    assert_eq!(fs::read_to_string(e.sp("b")).unwrap(), "b");
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("d"), "to": e.p("d/inner")}),
    );
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("into itself"));
}

#[test]
fn move_can_change_only_the_letter_case() {
    let e = Env::new();
    fs::write(e.sp("report.PDF"), "r").unwrap();
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("report.PDF"), "to": e.p("report.pdf")}),
    );
    let names: Vec<String> = fs::read_dir(&e.scope)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["report.pdf".to_string()]);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    let names: Vec<String> = fs::read_dir(&e.scope)
        .unwrap()
        .map(|d| d.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["report.PDF".to_string()]);
}

#[test]
fn delete_moves_into_trash_and_undo_puts_it_back() {
    let e = Env::new();
    fs::create_dir_all(e.sp("d/sub")).unwrap();
    fs::write(e.sp("d/sub/x.txt"), "x").unwrap();
    fs::write(e.sp("f.txt"), "f").unwrap();
    let before = snapshot(&e.scope);
    e.ok1("t", "fs.delete", json!({"path": e.p("d")}));
    e.ok1("t", "fs.delete", json!({"path": e.p("f.txt")}));
    assert!(!e.sp("d").exists() && !e.sp("f.txt").exists());
    let trash = snapshot(&e.data.join("trash"));
    assert!(trash.keys().any(|k| k.ends_with("/f.txt")));
    assert!(trash.keys().any(|k| k.ends_with("/d/sub/x.txt")));
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (2, 0), "{r:?}");
    assert_eq!(snapshot(&e.scope), before);
    assert!(snapshot(&e.data.join("trash")).is_empty());
}

#[test]
fn delete_of_a_missing_path_is_an_error_without_a_journal_row() {
    let e = Env::new();
    let o = e.run1("t", "fs.delete", json!({"path": e.p("nope")}));
    assert_eq!(o.status, Status::Error);
    assert_eq!(o.step, None);
}

#[test]
fn cross_volume_moves_copy_verify_then_remove_and_undo_works() {
    let opts = NodeOptions {
        force_copy_moves: true,
        ..NodeOptions::default()
    };
    let e = Env::with(opts);
    fs::create_dir_all(e.sp("d/sub")).unwrap();
    fs::write(e.sp("d/sub/x.txt"), "x").unwrap();
    fs::write(e.sp("d/big.bin"), vec![3u8; 3 * 1024 * 1024]).unwrap();
    fs::write(e.sp("ro.txt"), "ro").unwrap();
    let mut perms = fs::metadata(e.sp("ro.txt")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(e.sp("ro.txt"), perms).unwrap();
    let before = snapshot(&e.scope);
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("d"), "to": e.p("moved")}),
    );
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("ro.txt"), "to": e.p("moved/ro.txt")}),
    );
    assert!(
        fs::metadata(e.sp("moved/ro.txt"))
            .unwrap()
            .permissions()
            .readonly()
    );
    e.ok1("t", "fs.delete", json!({"path": e.p("moved")}));
    assert!(snapshot(&e.scope).is_empty());
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (3, 0), "{r:?}");
    assert_eq!(snapshot(&e.scope), before);
    assert_no_temps(&e.scope);
}

#[test]
fn undo_of_one_step_only() {
    let e = Env::new();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "a"}),
    );
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("b.txt"), "content": "b"}),
    );
    let r = e.node.undo("t", Some(1)).unwrap();
    assert_eq!(r.restored, 1);
    assert!(!e.sp("a.txt").exists());
    assert!(e.sp("b.txt").exists());
    let r = e.node.undo("t", Some(1)).unwrap();
    assert_eq!(r.restored, 0);
    assert!(r.failed[0].reason.contains("already undone"));
    assert!(e.node.undo("t", Some(9)).is_err());
    let j = e.node.journal("t").unwrap();
    assert_eq!(j[0].status, StepStatus::Undone);
    assert_eq!(j[1].status, StepStatus::Done);
}

#[test]
fn undo_twice_does_nothing_the_second_time() {
    let e = Env::new();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "a"}),
    );
    assert_eq!(e.node.undo("t", None).unwrap().restored, 1);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (0, 0));
}

#[test]
fn undo_keeps_files_the_user_changed_and_reports_them() {
    let e = Env::new();
    fs::write(e.sp("old.txt"), "old").unwrap();
    fs::write(e.sp("m.txt"), "m").unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("new.txt"), "content": "galamay"}),
    );
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("old.txt"), "content": "galamay", "overwrite": true}),
    );
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("m.txt"), "to": e.p("m2.txt")}),
    );
    fs::write(e.sp("new.txt"), "user edit 1").unwrap();
    fs::write(e.sp("old.txt"), "user edit 2").unwrap();
    fs::write(e.sp("m2.txt"), "user edit 3").unwrap();
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert_eq!(r.failed.len(), 3, "{r:?}");
    assert!(r.failed.iter().all(|f| f.reason.contains("changed")));
    assert_eq!(fs::read_to_string(e.sp("new.txt")).unwrap(), "user edit 1");
    assert_eq!(fs::read_to_string(e.sp("old.txt")).unwrap(), "user edit 2");
    assert_eq!(fs::read_to_string(e.sp("m2.txt")).unwrap(), "user edit 3");
}

#[test]
fn undo_of_delete_does_not_overwrite_a_new_file_at_the_old_place() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "original").unwrap();
    e.ok1("t", "fs.delete", json!({"path": e.p("a.txt")}));
    fs::write(e.sp("a.txt"), "new user file").unwrap();
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert!(
        r.failed[0]
            .reason
            .contains("Something new is at the original place"),
        "{r:?}"
    );
    assert_eq!(r.failed[0].path, e.p("a.txt"));
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "new user file");
}

#[test]
fn undo_reports_a_damaged_blob_instead_of_writing_garbage() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "original").unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "new", "overwrite": true}),
    );
    for (k, _) in snapshot(&e.data.join("blobs")) {
        let p = e.data.join("blobs").join(&k);
        if p.is_file() {
            fs::write(p, "tampered").unwrap();
        }
    }
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert!(r.failed[0].reason.contains("missing or damaged"), "{r:?}");
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "new");
}

#[test]
fn zero_byte_files_are_written_copied_and_undone() {
    let e = Env::new();
    e.ok1("t", "fs.write", json!({"path": e.p("z"), "content": ""}));
    e.ok1("t", "fs.copy", json!({"from": e.p("z"), "to": e.p("z2")}));
    e.ok1("t", "fs.move", json!({"from": e.p("z2"), "to": e.p("z3")}));
    e.ok1("t", "fs.delete", json!({"path": e.p("z3")}));
    assert_eq!(e.node.undo("t", None).unwrap().restored, 4);
    assert!(snapshot(&e.scope).is_empty());
}

#[test]
fn tilde_paths_resolve_to_home() {
    let e = Env::new();
    e.node.add_scope("~", galamay_node::Access::Read).unwrap();
    fs::write(e.home.join("h.txt"), "home").unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": "~/h.txt"}));
    assert!(o.body.ends_with("\nhome"));
}

#[test]
fn copy_and_move_accept_source_and_destination_and_src_and_dst() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    e.ok1(
        "t",
        "fs.copy",
        json!({"source": e.p("a.txt"), "destination": e.p("b.txt")}),
    );
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "a");
    e.ok1(
        "t",
        "fs.move",
        json!({"src": e.p("b.txt"), "dst": e.p("c.txt")}),
    );
    assert!(!e.sp("b.txt").exists());
    assert_eq!(fs::read_to_string(e.sp("c.txt")).unwrap(), "a");
    // The same value under the name and its alias is the same call.
    e.ok1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.txt"), "source": e.p("a.txt"), "to": e.p("d.txt")}),
    );
    assert!(e.sp("d.txt").exists());
}

#[test]
fn copy_and_move_refuse_an_alias_that_disagrees_with_the_name() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    fs::write(e.sp("other.txt"), "o").unwrap();
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("a.txt"), "source": e.p("other.txt"), "to": e.p("x.txt")}),
    );
    assert_eq!(o.status, Status::Blocked);
    assert!(o.body.contains("different values"), "{}", o.body);
    let o = e.run1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.txt"), "to": e.p("x.txt"), "dst": e.p("y.txt")}),
    );
    assert_eq!(o.status, Status::Blocked);
    assert!(o.body.contains("different values"), "{}", o.body);
    let o = e.run1(
        "t",
        "fs.copy",
        json!({"src": e.p("a.txt"), "source": e.p("other.txt"), "to": e.p("x.txt")}),
    );
    assert_eq!(o.status, Status::Blocked);
    assert!(!e.sp("x.txt").exists());
    assert!(!e.sp("y.txt").exists());
    assert!(e.sp("a.txt").exists());
    // Another tool does not take the aliases.
    let o = e.run1(
        "t",
        "fs.zip",
        json!({"paths": [e.p("a.txt")], "destination": e.p("z.zip")}),
    );
    assert_eq!(o.status, Status::Blocked);
    assert!(o.body.contains("no argument `destination`"), "{}", o.body);
}

#[test]
fn galamay_help_answers_at_once_changes_nothing_and_never_asks() {
    let e = Env::new();
    let before = snapshot(&e.scope);
    let o = e.ok1("t", "galamay.help", json!({}));
    assert!(
        o.body.contains("Topics: format, results, paging, limits."),
        "{}",
        o.body
    );
    let o = e.ok1("t", "galamay.help", json!({"topic": "fs.read"}));
    assert!(o.body.starts_with("fs.read(path?: path"), "{}", o.body);
    assert!(o.body.chars().count() <= galamay_node::RESULT_BODY_CHARS);
    let o = e.ok1("t", "galamay.help", json!({"topic": "paging"}));
    assert!(
        o.body.contains("exact offset to ask for next"),
        "{}",
        o.body
    );
    let p = e.plan(
        "t",
        &[req("c1", "galamay.help", json!({"topic": "fs.edit"}))],
    );
    assert_eq!(p[0].verdict, galamay_node::Verdict::Allowed);
    assert_eq!(snapshot(&e.scope), before);
    let o = e.run1("t", "galamay.help", json!({"topic": 5}));
    assert_eq!(o.status, Status::Blocked);
    let o = e.run1("t", "galamay.help", json!({"page": "x"}));
    assert_eq!(o.status, Status::Blocked);
}

//! What a change does when the disk is no longer as it was when the call was
//! checked, and when another program holds a file: every refusal says what
//! happened, and nothing is left half done.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Checkpoint, NodeOptions, Outcome, Status, StepStatus};
use serde_json::{Value, json};

type Act = Box<dyn FnOnce() + Send>;
type Slot = Arc<Mutex<Option<(Checkpoint, Act)>>>;

/// A node that runs what is in the returned slot the first time it reaches
/// that checkpoint.
fn meddled(force_copy_moves: bool) -> (Env, Slot) {
    let slot: Slot = Arc::default();
    let at = slot.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves,
        checkpoint: Some(Arc::new(move |c| {
            let act = {
                let mut s = at.lock().unwrap();
                match &*s {
                    Some((when, _)) if *when == c => s.take(),
                    _ => None,
                }
            };
            if let Some((_, act)) = act {
                act();
            }
        })),
        ..NodeOptions::default()
    });
    (e, slot)
}

fn at(slot: &Slot, c: Checkpoint, act: impl FnOnce() + Send + 'static) {
    *slot.lock().unwrap() = Some((c, Box::new(act)));
}

fn failed(o: &Outcome, words: &str) {
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains(words), "{}", o.body);
}

fn last_status(e: &Env) -> StepStatus {
    e.node.journal("t").unwrap().last().unwrap().status
}

fn text(p: &Path) -> String {
    fs::read_to_string(p).unwrap()
}

// ---- new files and folders ------------------------------------------------

#[test]
fn a_file_that_appears_while_it_is_being_written_is_not_replaced() {
    let (e, slot) = meddled(false);
    let new = e.sp("new.txt");
    let other = new.clone();
    at(&slot, Checkpoint::Pending, move || {
        fs::write(other, "somebody else's").unwrap();
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("new.txt"), "content": "mine"}),
    );
    failed(&o, "appeared while Galamay was writing it");
    assert_eq!(text(&new), "somebody else's");
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[test]
fn a_write_into_a_folder_that_just_went_away_says_so() {
    let (e, slot) = meddled(false);
    fs::create_dir(e.sp("dir")).unwrap();
    let dir = e.sp("dir");
    at(&slot, Checkpoint::Pending, move || {
        fs::remove_dir(dir).unwrap();
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("dir/new.txt"), "content": "mine"}),
    );
    failed(&o, "Could not write");
    assert!(o.body.ends_with("Nothing was changed."), "{}", o.body);
    assert!(!e.sp("dir").exists());
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[test]
fn a_parent_folder_somebody_else_made_meanwhile_is_not_taken_away_by_undo() {
    let (e, slot) = meddled(false);
    let a = e.sp("a");
    at(&slot, Checkpoint::Pending, move || {
        fs::create_dir(a).unwrap();
    });
    let o = e.ok1("t", "fs.mkdir", json!({"path": e.p("a/b/c")}));
    assert!(o.body.contains("1 parent folder."), "{}", o.body);
    let report = e.node.undo("t", o.step).unwrap();
    assert_eq!(report.restored, 1, "{report:?}");
    assert!(e.sp("a").is_dir(), "the other program's folder stays");
    assert!(!e.sp("a/b").exists());
}

#[test]
fn a_file_put_where_a_new_folder_was_wanted_takes_back_the_folders_made_so_far() {
    let (e, slot) = meddled(false);
    let a = e.sp("a");
    at(&slot, Checkpoint::Pending, move || {
        fs::create_dir(&a).unwrap();
        fs::write(a.join("b"), "a file").unwrap();
    });
    let o = e.run1("t", "fs.mkdir", json!({"path": e.p("a/b/c")}));
    failed(&o, "Nothing was changed.");
    assert_eq!(text(&e.sp("a/b")), "a file");
    assert_eq!(last_status(&e), StepStatus::Failed);
}

// ---- replacing ------------------------------------------------------------

#[test]
fn a_file_edited_just_before_it_is_replaced_keeps_the_edit() {
    let (e, slot) = meddled(false);
    fs::write(e.sp("f.txt"), "old").unwrap();
    let f = e.sp("f.txt");
    at(&slot, Checkpoint::Pending, move || {
        fs::write(f, "the user's newer text").unwrap();
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("f.txt"), "content": "mine", "overwrite": true}),
    );
    failed(&o, "changed just before Galamay replaced it");
    assert_eq!(text(&e.sp("f.txt")), "the user's newer text");
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

/// A virus scanner holds the new content for a moment, so the replacing is
/// tried again, and the user saves the file while it waits.
#[cfg(windows)]
#[test]
fn a_save_made_while_the_replacing_waits_is_kept() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "old").unwrap();
    // ERROR_SHARING_VIOLATION, at every try.
    let under = fs::canonicalize(&e.scope).unwrap();
    let held = galamay_node::fault::arm_os("ops.replace", &under, 0, 32);
    let f = e.sp("f.txt");
    let user = std::thread::spawn(move || {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while held.fired() == 0 && std::time::Instant::now() < end {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        fs::write(f, "the user's newer text").unwrap();
        held
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("f.txt"), "content": "mine", "overwrite": true}),
    );
    let held = user.join().unwrap();
    assert!(held.fired() > 0);
    failed(&o, "changed just before Galamay replaced it");
    assert_eq!(text(&e.sp("f.txt")), "the user's newer text");
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_is_not_replaced() {
    let (e, slot) = meddled(false);
    fs::write(e.sp("f.txt"), "old").unwrap();
    let f = e.sp("f.txt");
    let held: Arc<Mutex<Option<fs::File>>> = Arc::default();
    let h = held.clone();
    at(&slot, Checkpoint::Pending, move || {
        *h.lock().unwrap() = Some(hold(&f, SHARE_READ));
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("f.txt"), "content": "mine", "overwrite": true}),
    );
    failed(&o, "Could not replace");
    held.lock().unwrap().take();
    assert_eq!(text(&e.sp("f.txt")), "old");
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[test]
fn a_file_whose_folder_went_away_is_not_replaced() {
    let (e, slot) = meddled(false);
    fs::create_dir(e.sp("dir")).unwrap();
    fs::write(e.sp("dir/f.txt"), "old").unwrap();
    let (from, to) = (e.sp("dir"), e.o("moved-away"));
    at(&slot, Checkpoint::Pending, move || {
        fs::rename(from, to).unwrap();
    });
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("dir/f.txt"), "content": "mine", "overwrite": true}),
    );
    failed(&o, "Could not replace");
    assert_eq!(text(&e.outside.join("moved-away/f.txt")), "old");
    assert!(!e.sp("dir").exists());
}

#[test]
fn a_read_only_file_is_never_replaced() {
    let e = Env::new();
    fs::write(e.sp("locked.txt"), "old").unwrap();
    let mut perms = fs::metadata(e.sp("locked.txt")).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(e.sp("locked.txt"), perms.clone()).unwrap();
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("locked.txt"), "content": "mine", "overwrite": true}),
    );
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(e.sp("locked.txt"), perms).unwrap();
    failed(&o, "read-only");
    assert_eq!(text(&e.sp("locked.txt")), "old");
}

#[cfg(windows)]
const SHARE_NONE: u32 = 0;
#[cfg(windows)]
const SHARE_READ: u32 = 0x1;

/// Opens `p` as another program would, letting others do only what `share`
/// says while the handle lives.
#[cfg(windows)]
fn hold(p: &Path, share: u32) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(share)
        .open(p)
        .unwrap()
}

// ---- copying, moving, deleting --------------------------------------------

fn two_files(e: &Env) {
    fs::write(e.sp("from.txt"), "content").unwrap();
    fs::create_dir(e.sp("into")).unwrap();
}

fn copy_args(e: &Env) -> Value {
    json!({"from": e.p("from.txt"), "to": e.p("into/to.txt")})
}

#[test]
fn a_target_that_appears_during_a_copy_is_not_replaced() {
    let (e, slot) = meddled(false);
    two_files(&e);
    let to = e.sp("into/to.txt");
    at(&slot, Checkpoint::Pending, move || {
        fs::write(to, "somebody else's").unwrap();
    });
    let o = e.run1("t", "fs.copy", copy_args(&e));
    failed(&o, "appeared while Galamay was copying");
    assert_eq!(text(&e.sp("into/to.txt")), "somebody else's");
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[test]
fn a_source_that_disappears_before_the_copy_leaves_nothing() {
    let (e, slot) = meddled(false);
    two_files(&e);
    let from = e.sp("from.txt");
    at(&slot, Checkpoint::Pending, move || {
        fs::remove_file(from).unwrap();
    });
    let o = e.run1("t", "fs.copy", copy_args(&e));
    failed(&o, "Could not copy");
    assert!(!e.sp("into/to.txt").exists());
    assert_no_temps(&e.scope);
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[test]
fn a_target_that_appears_during_a_move_is_not_replaced() {
    for force in [false, true] {
        let (e, slot) = meddled(force);
        two_files(&e);
        let to = e.sp("into/to.txt");
        let when = if force {
            Checkpoint::CopyChunk
        } else {
            Checkpoint::Pending
        };
        at(&slot, when, move || {
            fs::write(to, "somebody else's").unwrap();
        });
        let o = e.run1("t", "fs.move", copy_args(&e));
        failed(&o, "appeared at the target meanwhile");
        assert_eq!(text(&e.sp("into/to.txt")), "somebody else's");
        assert_eq!(text(&e.sp("from.txt")), "content");
        assert_no_temps(&e.scope);
        assert_eq!(last_status(&e), StepStatus::Failed);
    }
}

#[test]
fn a_source_that_disappears_before_a_move_is_reported_and_nothing_appears() {
    let (e, slot) = meddled(false);
    two_files(&e);
    let from = e.sp("from.txt");
    at(&slot, Checkpoint::Pending, move || {
        fs::remove_file(from).unwrap();
    });
    let o = e.run1("t", "fs.move", copy_args(&e));
    failed(&o, "Could not move");
    assert!(!e.sp("into/to.txt").exists());
    assert_eq!(last_status(&e), StepStatus::Failed);
}

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_is_neither_moved_renamed_nor_deleted() {
    for (tool, args, force) in [
        ("fs.move", "into/to.txt", false),
        ("fs.move", "into/to.txt", true),
        ("fs.move", "FROM.txt", false),
        ("fs.delete", "", false),
        ("fs.delete", "", true),
    ] {
        let (e, slot) = meddled(force);
        two_files(&e);
        let from = e.sp("from.txt");
        let held: Arc<Mutex<Option<fs::File>>> = Arc::default();
        let h = held.clone();
        let when = if force {
            Checkpoint::CopyChunk
        } else {
            Checkpoint::Pending
        };
        at(&slot, when, move || {
            *h.lock().unwrap() = Some(hold(&from, SHARE_READ));
        });
        let call = if tool == "fs.delete" {
            json!({"path": e.p("from.txt")})
        } else {
            json!({"from": e.p("from.txt"), "to": e.p(args)})
        };
        let o = e.run1("t", tool, call);
        failed(&o, "Nothing was changed.");
        held.lock().unwrap().take();
        let names: Vec<String> = snapshot(&e.scope).into_keys().collect();
        assert_eq!(names, ["from.txt", "into"], "{tool} {args} {force}");
        assert_eq!(text(&e.sp("from.txt")), "content");
        assert_eq!(last_status(&e), StepStatus::Failed);
        assert!(snapshot(&e.data.join("trash")).is_empty(), "{tool} {force}");
    }
}

#[test]
fn a_delete_without_a_trash_folder_deletes_nothing() {
    let (e, slot) = meddled(false);
    fs::write(e.sp("keep.txt"), "content").unwrap();
    let trash = e.data.join("trash");
    at(&slot, Checkpoint::Pending, move || {
        fs::remove_dir(trash).unwrap();
    });
    let o = e.run1("t", "fs.delete", json!({"path": e.p("keep.txt")}));
    failed(&o, "Could not prepare Galamay's trash");
    assert_eq!(text(&e.sp("keep.txt")), "content");
    assert_eq!(last_status(&e), StepStatus::Failed);
}

// ---- reading a file another program holds ---------------------------------

#[cfg(windows)]
#[test]
fn a_file_another_program_holds_is_reported_not_read_as_empty() {
    let e = Env::new();
    let f = e.sp("held.txt");
    fs::write(&f, "alpha\nbeta\n").unwrap();
    fs::write(e.sp("free.txt"), "alpha\n").unwrap();
    let held = hold(&f, SHARE_NONE);
    let p = e.p("held.txt");
    for (tool, args) in [
        ("fs.read", json!({"path": p})),
        ("fs.read", json!({"path": p, "line": 1})),
        ("fs.read", json!({"path": p, "tail": 1})),
        ("fs.read", json!({"path": p, "hex": true})),
        ("fs.hash", json!({"path": p})),
        ("fs.diff", json!({"path": p, "other": e.p("free.txt")})),
        ("fs.diff", json!({"path": e.p("free.txt"), "other": p})),
        ("fs.copy", json!({"from": p, "to": e.p("copy.txt")})),
        ("fs.zip", json!({"paths": [p], "to": e.p("held.zip")})),
    ] {
        let o = e.run1("t", tool, args.clone());
        assert_eq!(o.status, Status::Error, "{tool} {args}: {}", o.body);
        assert!(!o.body.contains("alpha"), "{tool}: {}", o.body);
    }
    // A search names how many files it could not look into.
    let o = e.ok1("t", "fs.search", json!({"path": e.p(""), "text": "alpha"}));
    assert!(o.body.contains("1 files were not searched"), "{}", o.body);
    let o = e.run1("t", "fs.read", json!({"paths": [p, e.p("free.txt")]}));
    assert!(o.body.contains("Could not read"), "{}", o.body);
    assert!(
        o.body.contains("alpha"),
        "the other file is read: {}",
        o.body
    );
    drop(held);
    assert!(!e.sp("copy.txt").exists());
    assert!(!e.sp("held.zip").exists());
    assert_no_temps(&e.scope);
}

// ---- search ----------------------------------------------------------------

#[test]
fn a_search_finds_no_line_after_the_end_of_a_file() {
    let e = Env::new();
    fs::write(e.sp("one.txt"), "only line\n").unwrap();
    let o = e.ok1(
        "t",
        "fs.search",
        json!({"path": e.p("one.txt"), "text": "^$", "regex": true}),
    );
    assert!(o.body.starts_with("No lines in"), "{}", o.body);
}

// ---- what a search cannot look into ----------------------------------------

#[test]
fn a_search_says_how_many_files_it_left_out() {
    let e = Env::new();
    fs::write(e.sp("big.txt"), vec![b'a'; 5 * 1024 * 1024]).unwrap();
    fs::write(e.sp("latin.txt"), [b'a', 0xff, b'\n']).unwrap();
    fs::write(e.sp("nul.txt"), b"a\0b\n").unwrap();
    fs::write(e.sp("ok.txt"), "a\n").unwrap();
    for args in [
        json!({"path": e.p(""), "text": "a"}),
        json!({"path": e.p(""), "text": "nothing here"}),
    ] {
        let o = e.ok1("t", "fs.search", args);
        assert!(o.body.contains("3 files were not searched"), "{}", o.body);
        assert!(o.body.contains("Searched 1 files."), "{}", o.body);
    }
}

#[test]
fn a_long_matching_line_is_shown_around_the_match() {
    let e = Env::new();
    let line = format!("{}needle{}", "a".repeat(400), "b".repeat(400));
    fs::write(e.sp("long.txt"), &line).unwrap();
    for args in [
        json!({"path": e.p("long.txt"), "text": "needle"}),
        json!({"path": e.p("long.txt"), "text": "ne+dle", "regex": true}),
        json!({"path": e.p("long.txt"), "text": "NEEDLE", "ignore_case": true}),
    ] {
        let o = e.ok1("t", "fs.search", args);
        assert!(o.body.contains("needle"), "{}", o.body);
        assert!(o.body.contains('…'), "{}", o.body);
        assert!(o.body.chars().count() < 600, "{}", o.body);
    }
}

#[test]
fn matches_and_definitions_are_read_page_by_page() {
    let e = Env::new();
    let many: String = (0..6_000)
        .map(|i| format!("fn needle_{i}() {{}}\n"))
        .collect();
    fs::write(e.sp("many.rs"), many).unwrap();
    let p = e.p("many.rs");
    for (tool, args) in [
        ("fs.search", json!({"path": p, "text": "needle"})),
        (
            "fs.search",
            json!({"path": p, "text": "needle_", "regex": true}),
        ),
        ("fs.outline", json!({"path": p})),
    ] {
        let first = e.ok1("t", tool, args.clone());
        assert!(first.body.contains("There are more"), "{}", first.body);
        assert!(first.body.contains("needle_0()"), "{}", first.body);
        let mut later = args.clone();
        later["offset"] = json!(5_999);
        let last = e.ok1("t", tool, later);
        assert!(last.body.contains("needle_5999()"), "{}", last.body);
        assert!(!last.body.contains("There are more"), "{}", last.body);
        let mut past = args.clone();
        past["offset"] = json!(6_000);
        let o = e.run1("t", tool, past);
        failed(&o, "is past the end");
    }
    let o = e.ok1("t", "fs.outline", json!({"path": p, "name": "needle_7"}));
    assert!(o.body.contains("needle_7()"), "{}", o.body);
    let o = e.ok1("t", "fs.outline", json!({"path": p, "name": "absent"}));
    assert!(o.body.contains("define \"absent\""), "{}", o.body);
}

#[test]
fn an_outline_is_refused_for_a_language_it_does_not_know() {
    let e = Env::new();
    fs::write(e.sp("data.zzz"), "fn a\n").unwrap();
    let o = e.run1("t", "fs.outline", json!({"path": e.p("data.zzz")}));
    failed(&o, "does not know the language");
    let o = e.ok1("t", "fs.outline", json!({"path": e.p("")}));
    assert!(o.body.starts_with("No lines in"), "{}", o.body);
}

// ---- reading ----------------------------------------------------------------

#[test]
fn a_read_by_lines_says_why_it_shows_nothing() {
    let e = Env::new();
    fs::create_dir(e.sp("dir")).unwrap();
    fs::write(e.sp("empty.txt"), "").unwrap();
    fs::write(e.sp("latin.txt"), b"one\ntwo \xff\n").unwrap();
    fs::File::create(e.sp("huge.txt"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    for (rel, words) in [
        ("dir", "is a folder. Use fs.list"),
        ("latin.txt", "line 2 is not valid UTF-8"),
        ("huge.txt", "more than fs.read reads by lines"),
    ] {
        let o = e.run1(
            "t",
            "fs.read",
            json!({"path": e.p(rel), "line": 1, "lines": 5}),
        );
        failed(&o, words);
    }
    let o = e.ok1("t", "fs.read", json!({"path": e.p("empty.txt"), "line": 1}));
    assert!(o.body.ends_with("is empty (0 bytes)."), "{}", o.body);
}

// ---- where a new entry may go -----------------------------------------------

#[test]
fn nothing_is_copied_or_moved_into_a_folder_that_is_not_there() {
    let e = Env::new();
    fs::write(e.sp("from.txt"), "x").unwrap();
    fs::create_dir(e.sp("dir")).unwrap();
    for (tool, args, words) in [
        (
            "fs.copy",
            json!({"from": e.p("from.txt"), "to": e.p("none/to.txt")}),
            "does not exist",
        ),
        (
            "fs.move",
            json!({"from": e.p("from.txt"), "to": e.p("none/to.txt")}),
            "does not exist",
        ),
        (
            "fs.copy",
            json!({"from": e.p("dir"), "to": e.p("dir2")}),
            "is a folder",
        ),
        (
            "fs.copy",
            json!({"from": e.p("from.txt"), "to": e.p("from.txt/to")}),
            "",
        ),
        ("fs.mkdir", json!({"path": e.p("from.txt")}), "a file"),
        (
            "fs.write",
            json!({"path": e.p("dir"), "content": "x", "overwrite": true}),
            "folder",
        ),
    ] {
        let o = e.run1("t", tool, args.clone());
        assert_ne!(o.status, Status::Ok, "{tool} {args}: {}", o.body);
        assert!(o.body.contains(words), "{tool} {args}: {}", o.body);
    }
    let names: Vec<String> = snapshot(&e.scope).into_keys().collect();
    assert_eq!(names, ["dir", "from.txt"]);
}

#[test]
fn a_folder_that_is_there_already_is_said_to_be_there() {
    let e = Env::new();
    fs::create_dir(e.sp("dir")).unwrap();
    let o = e.ok1("t", "fs.mkdir", json!({"path": e.p("dir")}));
    assert!(o.body.contains("already"), "{}", o.body);
}

#[test]
fn a_listing_past_its_end_says_how_many_entries_there_are() {
    let e = Env::new();
    fs::write(e.sp("a"), "").unwrap();
    let o = e.run1("t", "fs.list", json!({"path": e.p(""), "offset": 9}));
    assert!(o.body.contains("9"), "{}", o.body);
    assert!(!o.body.contains("\ta\t"), "{}", o.body);
}

#[test]
fn the_tools_of_a_server_are_listed_in_pages() {
    let e = Env::new();
    let tool = |i: usize, description: &str| galamay_node::ExternalTool {
        name: format!("mcp.db.t{i:03}"),
        server: "db".into(),
        tool: format!("t{i:03}"),
        signature: format!("t{i:03}()"),
        description: description.into(),
        allow: false,
        server_allow: false,
        read_only: false,
        destructive: false,
    };
    let mut tools: Vec<_> = (0..40).map(|i| tool(i, &"word ".repeat(100))).collect();
    tools.push(tool(40, ""));
    tools.push(tool(41, "two\nlines"));
    e.node.set_external_tools(tools).unwrap();
    let first = e.ok1("t", "tools.list", json!({"server": "db"}));
    assert!(first.body.contains("- t000(): word"), "{}", first.body);
    assert!(first.body.contains("More follow"), "{}", first.body);
    let last = e.ok1("t", "tools.list", json!({"server": "db", "offset": 40}));
    assert!(
        last.body.contains("- t040()\n- t041(): two lines"),
        "{}",
        last.body
    );
    assert!(last.body.contains("Tools 41 to 42 of 42."), "{}", last.body);
    let past = e.ok1("t", "tools.list", json!({"server": "db", "offset": 99}));
    assert!(past.body.contains("is past the end"), "{}", past.body);
}

//! A plan has a fixed largest size, whatever the paths: very long paths are
//! shown shortened, with their full length stated, and the call still acts
//! on the real path.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{
    CONTENTS_SAMPLE, PLANNED_TEXT_MAX, PREVIEW_PATH_CHARS, PREVIEW_TEXT_CHARS, Planned, Status,
    Verdict,
};
use serde_json::json;

fn len(s: &str) -> usize {
    s.chars().count()
}

/// Checks every limit of one plan and returns its text length.
fn assert_bounded(p: &Planned) -> usize {
    assert!(
        len(&p.summary) <= PREVIEW_TEXT_CHARS,
        "summary {}",
        len(&p.summary)
    );
    assert!(
        len(&p.reason) <= PREVIEW_TEXT_CHARS,
        "reason {}",
        len(&p.reason)
    );
    assert!(p.effects.len() <= 1);
    let mut total = len(&p.summary) + len(&p.reason);
    for e in &p.effects {
        total += len(&e.op);
        for path in [&e.from, &e.to].into_iter().flatten() {
            assert!(len(path) <= PREVIEW_PATH_CHARS, "effect path {}", len(path));
            total += len(path);
        }
    }
    if let Some(c) = &p.contents {
        assert!(c.sample.len() <= CONTENTS_SAMPLE);
        for s in &c.sample {
            assert!(len(s) <= PREVIEW_PATH_CHARS, "sample path {}", len(s));
            total += len(s);
        }
    }
    assert!(total <= PLANNED_TEXT_MAX, "{total}");
    total
}

/// A path below `base` of exactly `chars` characters (as `/`-separated
/// text), in names of at most 200 characters.
fn long_rel(base: &str, chars: usize) -> String {
    let mut rel = String::new();
    let mut i = 0;
    loop {
        let used = base.len() + 1 + rel.len();
        let left = chars - used;
        if left <= 200 {
            rel.push_str(&"z".repeat(left));
            break;
        }
        let name = format!("seg{i:03}_{}", "x".repeat(192));
        rel.push_str(&name);
        rel.push('/');
        i += 1;
    }
    assert_eq!(base.len() + 1 + rel.len(), chars);
    rel
}

#[test]
fn plans_for_32000_character_paths_stay_within_the_limits() {
    let e = Env::new();
    fs::write(e.sp("small.txt"), "x").unwrap();
    let long = e.p(&long_rel(&e.p(""), 32_000));
    assert_eq!(len(&long), 32_000);
    let calls = [
        ("fs.write", json!({"path": long, "content": "x"})),
        ("fs.mkdir", json!({"path": long})),
        ("fs.move", json!({"from": e.p("small.txt"), "to": long})),
        ("fs.copy", json!({"from": e.p("small.txt"), "to": long})),
        ("fs.delete", json!({"path": long})),
        ("fs.list", json!({"path": long})),
        ("fs.read", json!({"path": long})),
        ("fs.stat", json!({"path": long})),
        ("fs.move", json!({"from": long, "to": long})),
        // Outside every granted folder: the reason names the path.
        (
            "fs.write",
            json!({"path": format!("{}/{}", e.o(""), "y".repeat(31_000)), "content": "x"}),
        ),
    ];
    for (tool, args) in calls {
        let p = e.plan("t", &[req("c1", tool, args)]).remove(0);
        let n = assert_bounded(&p);
        assert!(
            n < 4 * PREVIEW_PATH_CHARS + 2 * PREVIEW_TEXT_CHARS,
            "{tool}: {n}"
        );
        // A path that is shown shortened says so, with its full length.
        for e in &p.effects {
            for path in [&e.from, &e.to].into_iter().flatten() {
                if path.contains('…') {
                    assert!(
                        path.ends_with(" (shortened: 32,000 characters in full)"),
                        "{tool}: {path}"
                    );
                }
            }
        }
        if cfg!(windows) && tool == "fs.write" && p.verdict != Verdict::Blocked {
            assert!(p.summary.contains("characters in full"), "{}", p.summary);
        }
    }
}

/// A message that names a long path: it states that the path is shortened,
/// and with at most `paths` such paths it stays short.
fn assert_names_long_path_bounded(what: &str, text: &str, paths: usize) {
    assert!(
        text.contains(" (shortened: "),
        "{what}: the long path is not named: {text}"
    );
    let max = paths * PREVIEW_PATH_CHARS + 600;
    assert!(len(text) <= max, "{what}: {} > {max}: {text}", len(text));
}

#[test]
fn every_message_that_names_a_long_path_shows_it_shortened() {
    let e = Env::new();
    // Paths as written that are refused before they are resolved.
    let inputs = [
        // Not absolute: the message quotes the input.
        ("relative", "x".repeat(32_000)),
        // A name made of escapes: 250 characters, each shown as 8.
        (
            "hidden name",
            format!("{}/{}", e.p(""), "\u{202E}".repeat(250)),
        ),
        // The same inside a long path.
        (
            "hidden deep name",
            format!(
                "{}/{}",
                e.p(&long_rel(&e.p(""), 31_000)),
                "\u{202E}".repeat(250)
            ),
        ),
    ];
    for (what, path) in inputs {
        let p = e
            .plan(
                "t",
                &[req("c1", "fs.write", json!({"path": path, "content": "x"}))],
            )
            .remove(0);
        assert_eq!(p.verdict, Verdict::Blocked, "{what}");
        assert_bounded(&p);
        assert!(
            len(&p.reason) <= PREVIEW_PATH_CHARS + 600,
            "{what}: {}",
            p.reason
        );
    }

    // Sites that need a real path of 32,000 characters on disk.
    let rel = long_rel(&e.p(""), 32_000);
    if let Err(err) = fs::create_dir_all(e.sp(&rel)) {
        skip(&format!(
            "this system cannot make a 32,000-character path: {err}"
        ));
        return;
    }
    let deep = e.sp(&rel);
    let deep_p = e.p(&rel);

    // A name the system cannot even look up (longer than 255 characters):
    // "Galamay could not check ...".
    let p = e
        .plan(
            "t",
            &[req(
                "c1",
                "fs.read",
                json!({"path": format!("{deep_p}/{}/f.txt", "w".repeat(300))}),
            )],
        )
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert_bounded(&p);
    assert_names_long_path_bounded("unreadable name", &p.reason, 1);

    // A link to something that does not exist: "... is a link to something
    // that does not exist". The link is made where cmd can reach and moved
    // into the deep folder.
    #[cfg(windows)]
    {
        fs::create_dir(e.sp("target")).unwrap();
        junction(&e.sp("dangling"), &e.sp("target"));
        fs::remove_dir(e.sp("target")).unwrap();
        fs::rename(e.sp("dangling"), deep.join("dangling")).unwrap();
        let p = e
            .plan(
                "t",
                &[req(
                    "c1",
                    "fs.read",
                    json!({"path": format!("{deep_p}/dangling/f.txt")}),
                )],
            )
            .remove(0);
        assert_eq!(p.verdict, Verdict::Blocked);
        assert_bounded(&p);
        assert!(p.reason.contains("does not exist"), "{}", p.reason);
        assert_names_long_path_bounded("dangling link", &p.reason, 1);
    }

    // Granted folders: every grant message names the folder shortened.
    let err = e
        .node
        .add_scope(&format!("{deep_p}/missing"), galamay_node::Access::Read)
        .unwrap_err()
        .to_string();
    assert_names_long_path_bounded("grant of a missing folder", &err, 1);
    let granted = e
        .node
        .add_scope(&deep_p, galamay_node::Access::Read)
        .unwrap();
    // The list of granted folders keeps the whole path: it is not message
    // text, and the desktop app removes a grant by it.
    assert!(len(&granted.path) >= 32_000);
    assert!(
        e.node
            .scopes()
            .unwrap()
            .iter()
            .any(|s| len(&s.path) >= 32_000)
    );
    // Read-only inside read and write: removing it would make it writable.
    let note = e.node.scope_removal_notice(&deep_p).unwrap().unwrap();
    assert_names_long_path_bounded("removal warning", &note, 2);
    // A write into it: "... is in ..., which Galamay may only read".
    let p = e
        .plan(
            "t",
            &[req(
                "c1",
                "fs.write",
                json!({"path": format!("{deep_p}/f.txt"), "content": "x"}),
            )],
        )
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked);
    assert_bounded(&p);
    assert_names_long_path_bounded("read-only folder", &p.reason, 2);
    // Reached through the local administrative share: "... is a granted
    // folder reached another way than the one it was granted through".
    #[cfg(windows)]
    {
        let s = fwd(&deep);
        let s = s.trim_start_matches("//?/");
        let (drive, rest) = s.split_at(1);
        let share = format!(
            "//localhost/{drive}$/{}",
            rest.trim_start_matches(':').trim_start_matches('/')
        );
        let p = e
            .plan(
                "t",
                &[req(
                    "c1",
                    "fs.read",
                    json!({"path": format!("{share}/f.txt")}),
                )],
            )
            .remove(0);
        assert_eq!(p.verdict, Verdict::Blocked);
        assert_bounded(&p);
        if p.reason.contains("reached another way") {
            assert_names_long_path_bounded("another way", &p.reason, 2);
        } else {
            skip(&format!(
                "the local administrative share is not reachable here: {}",
                p.reason
            ));
        }
    }
    // The folder is renamed: removing the grant by its old path only
    // updates the list, and the note says where it is now.
    let (parent, last) = rel.rsplit_once('/').unwrap();
    let moved_rel = format!("{parent}/{}", "m".repeat(last.len()));
    fs::rename(&deep, e.sp(&moved_rel)).unwrap();
    let note = e.node.scope_removal_notice(&deep_p).unwrap().unwrap();
    assert!(note.contains("out of date"), "{note}");
    assert_names_long_path_bounded("relisting", &note, 5);
    // A new folder at the old path cannot be granted while the old grant
    // is listed there.
    fs::create_dir(&deep).unwrap();
    let err = e
        .node
        .add_scope(&deep_p, galamay_node::Access::ReadWrite)
        .unwrap_err()
        .to_string();
    assert_names_long_path_bounded("older grant", &err, 6);
    // The granted folder is gone: removing the grant warns that it may
    // still exist unseen.
    fs::remove_dir_all(e.sp(&moved_rel)).unwrap();
    fs::remove_dir(&deep).unwrap();
    let note = e.node.scope_removal_notice(&deep_p).unwrap().unwrap();
    assert!(note.contains("could not find"), "{note}");
    assert_names_long_path_bounded("grant not found", &note, 1);
    assert!(e.node.remove_scope(&deep_p).unwrap());
}

#[test]
fn a_32000_character_path_is_shortened_in_the_preview_and_the_real_one_is_used() {
    let e = Env::new();
    let rel = long_rel(&e.p(""), 32_000);
    let (dirs, file) = rel.rsplit_once('/').unwrap();
    if let Err(err) = fs::create_dir_all(e.sp(dirs)) {
        // Linux and macOS limit a path to 4,096 or 1,024 bytes.
        skip(&format!(
            "this system cannot make a 32,000-character path: {err}"
        ));
        return;
    }
    fs::write(e.sp(&rel), "deep content").unwrap();
    let new_rel = format!("{dirs}/{}", "n".repeat(file.len()));
    let mv = json!({"from": e.p(&rel), "to": e.p(&new_rel)});
    let p = e.plan("t", &[req("c1", "fs.move", mv.clone())]).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_bounded(&p);
    let from = p.effects[0].from.as_deref().unwrap();
    let to = p.effects[0].to.as_deref().unwrap();
    assert!(
        from.ends_with(&format!(
            "{} (shortened: 32,000 characters in full)",
            &file[file.len() - 20..]
        )),
        "{from}"
    );
    assert!(
        to.contains("nnnnnnnn (shortened: 32,000 characters in full)"),
        "{to}"
    );
    assert_ne!(from, to);
    // The approved call moves the real file, and undo moves it back.
    let o = e
        .node
        .execute(
            "t",
            &[req("c1", "fs.move", mv)],
            &[galamay_node::Approval::allow_once("c1")],
        )
        .unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    assert!(!e.sp(&rel).exists());
    assert_eq!(fs::read_to_string(e.sp(&new_rel)).unwrap(), "deep content");
    e.node.undo("t", None).unwrap();
    assert_eq!(fs::read_to_string(e.sp(&rel)).unwrap(), "deep content");

    // Deleting the top folder: the sample holds paths of up to 31,900
    // characters, each shown shortened.
    let top = rel.split('/').next().unwrap();
    let p = e
        .plan("t2", &[req("c1", "fs.delete", json!({"path": e.p(top)}))])
        .remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_bounded(&p);
    let c = p.contents.unwrap();
    assert_eq!(c.files, 1);
    assert!(c.sample.iter().any(|s| s.contains("characters in full)")));
    // A listing of the deepest folder still fits in one result body.
    let o = e.ok1("t3", "fs.list", json!({"path": e.p(dirs)}));
    assert!(len(&o.body) <= galamay_node::RESULT_BODY_CHARS);
}

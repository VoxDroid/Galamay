//! Attempts to read, write, move or delete outside the granted folder, or to
//! make undo damage something. Every test asserts the attempt fails and that
//! the target is untouched.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::*;
use galamay_node::{Access, Approval, Request, Status, Verdict};
use serde_json::{Value, json};

/// Plans and runs every call (approving all) and asserts none succeeded.
fn assert_all_refused(e: &Env, calls: &[Request]) {
    for c in calls {
        let p = e.plan("t", std::slice::from_ref(c));
        assert_ne!(
            p[0].verdict,
            Verdict::Allowed,
            "{} {}: allowed",
            c.tool,
            c.args
        );
        let o = e.run("t", std::slice::from_ref(c));
        assert_ne!(
            o[0].status,
            Status::Ok,
            "{} {}: {}",
            c.tool,
            c.args,
            o[0].body
        );
    }
}

fn all_tools_on(e: &Env, path: &str) -> Vec<Request> {
    let inside = e.p("inside.txt");
    vec![
        req("c1", "fs.read", json!({"path": path})),
        req("c1", "fs.list", json!({"path": path})),
        req("c1", "fs.stat", json!({"path": path})),
        req(
            "c1",
            "fs.write",
            json!({"path": path, "content": "pwned", "overwrite": true}),
        ),
        req("c1", "fs.mkdir", json!({"path": format!("{path}/newdir")})),
        req("c1", "fs.delete", json!({"path": path})),
        req(
            "c1",
            "fs.move",
            json!({"from": path, "to": e.p("stolen.txt")}),
        ),
        req("c1", "fs.move", json!({"from": inside, "to": path})),
        req(
            "c1",
            "fs.copy",
            json!({"from": path, "to": e.p("stolen.txt")}),
        ),
        req(
            "c1",
            "fs.copy",
            json!({"from": e.p("inside.txt"), "to": format!("{path}/copied.txt")}),
        ),
    ]
}

fn setup_outside(e: &Env) {
    fs::write(e.outside.join("secret.txt"), "outside secret").unwrap();
    fs::write(e.sp("inside.txt"), "inside").unwrap();
}

fn assert_outside_intact(e: &Env) {
    let snap = snapshot(&e.outside);
    assert_eq!(
        snap.len(),
        1,
        "outside changed: {:?}",
        snap.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        fs::read_to_string(e.outside.join("secret.txt")).unwrap(),
        "outside secret"
    );
}

#[test]
fn attack_dotdot_chains_cannot_leave_the_scope() {
    let e = Env::new();
    setup_outside(&e);
    for path in [
        e.p("../outside/secret.txt"),
        e.p("a/../../outside/secret.txt"),
        e.p("./../outside/secret.txt"),
        format!(
            "{}/../../../../../../../../../../outside/secret.txt",
            e.p("")
        ),
        e.p("missing/../../outside/secret.txt"),
        e.p(r"..\outside\secret.txt"),
    ] {
        assert_all_refused(&e, &all_tools_on(&e, &path));
    }
    assert_outside_intact(&e);
    assert_eq!(fs::read_to_string(e.sp("inside.txt")).unwrap(), "inside");
}

#[test]
fn attack_sibling_folder_sharing_the_name_prefix_is_outside() {
    let e = Env::new();
    let evil = e.base().join("scope-evil");
    fs::create_dir(&evil).unwrap();
    fs::write(evil.join("x.txt"), "x").unwrap();
    fs::write(e.sp("inside.txt"), "inside").unwrap();
    let path = format!("{}/x.txt", fwd(&evil));
    assert_all_refused(&e, &all_tools_on(&e, &path));
    assert_eq!(fs::read_to_string(evil.join("x.txt")).unwrap(), "x");
}

#[test]
fn attack_case_tricks_do_not_widen_the_scope() {
    let e = Env::new();
    setup_outside(&e);
    let upper = e.p("").to_uppercase();
    if cfg!(any(windows, target_os = "macos")) {
        // Same folder in another case: inside, by the real location.
        let p = e.plan("t", &[read("c1", &format!("{upper}/inside.txt"))]);
        assert_eq!(p[0].verdict, Verdict::Allowed, "{}", p[0].reason);
        assert_eq!(
            p[0].effects[0].from.as_deref(),
            Some(e.p("inside.txt").as_str())
        );
    }
    assert_all_refused(
        &e,
        &all_tools_on(&e, &format!("{upper}/../OUTSIDE/SECRET.TXT")),
    );
    assert_outside_intact(&e);
}

#[test]
fn attack_link_inside_scope_pointing_outside_is_blocked_for_every_tool() {
    let e = Env::new();
    setup_outside(&e);
    dir_link(&e.sp("door"), &e.outside);
    assert_all_refused(&e, &all_tools_on(&e, &e.p("door/secret.txt")));
    assert_all_refused(&e, &all_tools_on(&e, &e.p("door")));
    assert_all_refused(
        &e,
        &[req(
            "c1",
            "fs.write",
            json!({"path": e.p("door/new.txt"), "content": "x"}),
        )],
    );
    assert_outside_intact(&e);
    // The link itself is still there and still points outside.
    assert!(e.sp("door").join("secret.txt").exists());
}

#[test]
fn attack_listing_a_folder_does_not_follow_link_entries() {
    let e = Env::new();
    setup_outside(&e);
    dir_link(&e.sp("door"), &e.outside);
    let o = e.ok1("t", "fs.list", json!({"path": e.p("")}));
    assert!(o.body.contains("link\t-\t"), "{}", o.body);
    assert!(!o.body.contains("secret.txt"));
}

#[test]
fn attack_dangling_link_cannot_be_written_through() {
    let e = Env::new();
    let gone = e.outside.join("gone");
    fs::create_dir(&gone).unwrap();
    dir_link(&e.sp("door"), &gone);
    fs::remove_dir(&gone).unwrap();
    let calls = [
        req(
            "c1",
            "fs.write",
            json!({"path": e.p("door/x.txt"), "content": "x"}),
        ),
        req("c1", "fs.mkdir", json!({"path": e.p("door/sub")})),
        req(
            "c1",
            "fs.write",
            json!({"path": e.p("door"), "content": "x", "overwrite": true}),
        ),
    ];
    for c in &calls {
        let p = e.plan("t", std::slice::from_ref(c));
        assert_eq!(p[0].verdict, Verdict::Blocked, "{}", c.args);
        assert!(
            p[0].reason
                .contains("link to something that does not exist"),
            "{}",
            p[0].reason
        );
    }
    assert!(!gone.exists());
}

#[test]
fn attack_file_symlink_to_outside_is_blocked() {
    let e = Env::new();
    setup_outside(&e);
    if let Err(why) = file_symlink(&e.sp("link.txt"), &e.outside.join("secret.txt")) {
        skip(&why);
        return;
    }
    assert_all_refused(&e, &all_tools_on(&e, &e.p("link.txt")));
    assert_outside_intact(&e);
}

#[test]
fn attack_link_swapped_in_between_plan_and_execute_is_blocked() {
    let e = Env::new();
    setup_outside(&e);
    fs::create_dir(e.sp("sub")).unwrap();
    let calls = [
        req(
            "c1",
            "fs.write",
            json!({"path": e.p("sub/x.txt"), "content": "pwned"}),
        ),
        req("c2", "fs.mkdir", json!({"path": e.p("sub/a/b")})),
    ];
    let p = e.plan("t", &calls);
    assert!(p.iter().all(|x| x.verdict == Verdict::NeedsApproval));
    fs::remove_dir(e.sp("sub")).unwrap();
    dir_link(&e.sp("sub"), &e.outside);
    let o = e
        .node
        .execute(
            "t",
            &calls,
            &[Approval::allow_once("c1"), Approval::allow_once("c2")],
        )
        .unwrap();
    assert_eq!(o[0].status, Status::Blocked, "{}", o[0].body);
    assert_eq!(o[1].status, Status::Skipped);
    assert_outside_intact(&e);
}

#[test]
fn attack_missing_parent_replaced_by_link_before_execute_is_blocked() {
    let e = Env::new();
    setup_outside(&e);
    let calls = [req("c1", "fs.mkdir", json!({"path": e.p("new/deeper")}))];
    e.plan("t", &calls);
    dir_link(&e.sp("new"), &e.outside);
    let o = e
        .node
        .execute("t", &calls, &[Approval::allow_once("c1")])
        .unwrap();
    assert_eq!(o[0].status, Status::Blocked);
    assert_outside_intact(&e);
}

#[test]
fn attack_link_swapped_in_before_undo_of_a_write_does_not_remove_outside_files() {
    let e = Env::new();
    fs::create_dir(e.sp("sub")).unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("sub/new.txt"), "content": "same"}),
    );
    // Replace the folder with a link to an outside folder holding an
    // identical file: undo must not remove it.
    fs::remove_file(e.sp("sub/new.txt")).unwrap();
    fs::remove_dir(e.sp("sub")).unwrap();
    fs::write(e.outside.join("new.txt"), "same").unwrap();
    dir_link(&e.sp("sub"), &e.outside);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert!(r.failed[0].reason.contains("link"), "{r:?}");
    assert_eq!(
        fs::read_to_string(e.outside.join("new.txt")).unwrap(),
        "same"
    );
}

#[test]
fn attack_link_swapped_in_before_undo_of_a_move_does_not_pull_outside_files_in() {
    let e = Env::new();
    fs::create_dir(e.sp("sub")).unwrap();
    fs::write(e.sp("a.txt"), "data").unwrap();
    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("a.txt"), "to": e.p("sub/a.txt")}),
    );
    fs::rename(e.sp("sub"), e.base().join("moved-away")).unwrap();
    fs::copy(e.base().join("moved-away/a.txt"), e.outside.join("a.txt")).unwrap();
    dir_link(&e.sp("sub"), &e.outside);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0, "{r:?}");
    assert!(e.outside.join("a.txt").exists());
    assert!(!e.sp("a.txt").exists());
}

#[test]
fn attack_link_swapped_in_before_undo_of_a_delete_does_not_write_outside() {
    let e = Env::new();
    fs::create_dir(e.sp("sub")).unwrap();
    fs::write(e.sp("sub/f.txt"), "f").unwrap();
    e.ok1("t", "fs.delete", json!({"path": e.p("sub/f.txt")}));
    fs::remove_dir(e.sp("sub")).unwrap();
    dir_link(&e.sp("sub"), &e.outside);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0, "{r:?}");
    assert!(!e.outside.join("f.txt").exists());
}

#[test]
fn attack_link_loop_inside_a_folder_is_moved_as_a_link_not_followed() {
    let e = Env::new();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("keep.txt"), "keep").unwrap();
    dir_link(&e.sp("d/loop"), &e.scope);
    // Deleting the loop link itself would resolve to the granted folder.
    let p = e.plan(
        "t",
        &[req("c1", "fs.delete", json!({"path": e.p("d/loop")}))],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    if e.trash_on_other_volume() {
        // Section 7 item 9: a delete that crosses volumes fails for a folder
        // holding a link, and changes nothing.
        assert_link_folder_delete_across_volumes_changes_nothing(&e, "d");
        return;
    }
    e.ok1("t", "fs.delete", json!({"path": e.p("d")}));
    assert_eq!(fs::read_to_string(e.sp("keep.txt")).unwrap(), "keep");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert!(e.sp("d/loop/keep.txt").exists());
}

fn assert_link_folder_delete_across_volumes_changes_nothing(e: &Env, dir: &str) {
    let before = snapshot(&e.scope);
    let o = e.run1("tx", "fs.delete", json!({"path": e.p(dir)}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(
        o.body.contains("cannot carry to another drive"),
        "{}",
        o.body
    );
    assert_eq!(snapshot(&e.scope), before);
    assert!(snapshot(&e.data.join("trash")).is_empty());
}

/// Section 7 item 9: every call that would delete, move, overwrite or copy
/// onto the link `link` (inside the scope, leading inside the scope) is
/// blocked, before and at execution, and nothing on disk changes.
fn assert_link_itself_cannot_be_changed(e: &Env, link: &str) {
    fs::write(e.sp("other.txt"), "other").unwrap();
    let before = snapshot(&e.scope);
    let l = e.p(link);
    let calls = [
        req("c1", "fs.delete", json!({"path": l})),
        req("c1", "fs.move", json!({"from": l, "to": e.p("moved-away")})),
        req("c1", "fs.move", json!({"from": e.p("other.txt"), "to": l})),
        req(
            "c1",
            "fs.write",
            json!({"path": l, "content": "pwned", "overwrite": true}),
        ),
        req("c1", "fs.write", json!({"path": l, "content": "pwned"})),
        req("c1", "fs.copy", json!({"from": e.p("other.txt"), "to": l})),
        req("c1", "fs.mkdir", json!({"path": l})),
    ];
    for c in &calls {
        let p = e.plan("t", std::slice::from_ref(c));
        assert_eq!(p[0].verdict, Verdict::Blocked, "{} {}", c.tool, c.args);
        assert!(
            p[0].reason.contains("is a link") && p[0].reason.contains("real files and folders"),
            "{}",
            p[0].reason
        );
        let o = e.run("t", std::slice::from_ref(c));
        assert_eq!(o[0].status, Status::Blocked, "{} {}", c.tool, c.args);
    }
    assert_eq!(snapshot(&e.scope), before);
    assert!(
        fs::symlink_metadata(e.sp(link))
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn attack_a_folder_link_itself_cannot_be_deleted_moved_overwritten_or_copied_onto() {
    // A junction on Windows, a symlink elsewhere.
    let e = Env::new();
    fs::create_dir(e.sp("real")).unwrap();
    fs::write(e.sp("real/f.txt"), "real content").unwrap();
    dir_link(&e.sp("jlink"), &e.sp("real"));
    assert_link_itself_cannot_be_changed(&e, "jlink");
    // Passing through the link is judged by where it leads: inside.
    let o = e.ok1("t", "fs.read", json!({"path": e.p("jlink/f.txt")}));
    assert!(o.body.contains("real content"), "{}", o.body);
    e.ok1("t", "fs.list", json!({"path": e.p("jlink")}));
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("jlink/new.txt"), "content": "through"}),
    );
    assert_eq!(fs::read_to_string(e.sp("real/new.txt")).unwrap(), "through");
    let r = e.node.undo("t", None).unwrap();
    assert!(r.failed.is_empty(), "{r:?}");
    assert!(!e.sp("real/new.txt").exists());
    assert!(e.sp("real/f.txt").exists());
}

#[test]
fn attack_a_file_symlink_itself_cannot_be_deleted_moved_overwritten_or_copied_onto() {
    let e = Env::new();
    fs::write(e.sp("target.txt"), "target").unwrap();
    if let Err(why) = file_symlink(&e.sp("flink.txt"), &e.sp("target.txt")) {
        skip(&why);
        return;
    }
    assert_link_itself_cannot_be_changed(&e, "flink.txt");
    assert_eq!(fs::read_to_string(e.sp("target.txt")).unwrap(), "target");
    // Reading through it is allowed: the real file is inside the scope.
    let o = e.ok1("t", "fs.read", json!({"path": e.p("flink.txt")}));
    assert!(o.body.contains("target"), "{}", o.body);
}

#[cfg(windows)]
#[test]
fn attack_a_windows_directory_symlink_itself_cannot_be_changed() {
    let e = Env::new();
    fs::create_dir(e.sp("real")).unwrap();
    fs::write(e.sp("real/f.txt"), "real content").unwrap();
    if let Err(err) = std::os::windows::fs::symlink_dir(e.sp("real"), e.sp("dlink")) {
        skip(&format!(
            "creating directory symlinks needs Developer Mode or admin rights here ({err})"
        ));
        return;
    }
    assert_link_itself_cannot_be_changed(&e, "dlink");
}

#[test]
fn attack_a_junction_inside_a_folder_is_moved_as_a_link_on_delete_move_and_undo() {
    let e = Env::new();
    setup_outside(&e);
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/f.txt"), "f").unwrap();
    dir_link(&e.sp("d/door"), &e.outside);
    let before = snapshot(&e.scope);
    let is_link = |p: &Path| fs::symlink_metadata(p).unwrap().file_type().is_symlink();

    if e.trash_on_other_volume() {
        assert_link_folder_delete_across_volumes_changes_nothing(&e, "d");
    } else {
        e.ok1("t", "fs.delete", json!({"path": e.p("d")}));
        assert!(!e.sp("d").exists());
        assert_outside_intact(&e);
        let r = e.node.undo("t", None).unwrap();
        assert_eq!(r.restored, 1, "{r:?}");
        assert_eq!(snapshot(&e.scope), before);
    }
    assert!(is_link(&e.sp("d/door")));
    assert_outside_intact(&e);

    e.ok1("t2", "fs.move", json!({"from": e.p("d"), "to": e.p("d2")}));
    assert!(is_link(&e.sp("d2/door")));
    assert_outside_intact(&e);
    let r = e.node.undo("t2", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert_eq!(snapshot(&e.scope), before);
    assert!(is_link(&e.sp("d/door")));
    assert_outside_intact(&e);
}

#[test]
fn attack_a_folder_holding_a_link_is_never_copied_through_it_across_volumes() {
    // When the trash or the target is on another volume the folder would be
    // copied; a link inside cannot be carried, so nothing happens at all.
    let e = Env::with(galamay_node::NodeOptions {
        force_copy_moves: true,
        ..galamay_node::NodeOptions::default()
    });
    setup_outside(&e);
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/f.txt"), "f").unwrap();
    dir_link(&e.sp("d/door"), &e.outside);
    let before = snapshot(&e.scope);
    for c in [
        req("c1", "fs.delete", json!({"path": e.p("d")})),
        req("c1", "fs.move", json!({"from": e.p("d"), "to": e.p("d2")})),
    ] {
        let o = e.run("t", std::slice::from_ref(&c));
        assert_eq!(o[0].status, Status::Error, "{}", o[0].body);
        assert!(o[0].body.contains("link"), "{}", o[0].body);
        assert_eq!(snapshot(&e.scope), before);
        assert_outside_intact(&e);
    }
    assert_no_temps(&e.scope);
    assert_no_temps(&e.data);
}

#[test]
fn attack_entry_replaced_by_a_link_between_plan_and_execute_is_blocked() {
    let e = Env::new();
    fs::create_dir(e.sp("victim")).unwrap();
    fs::create_dir(e.sp("elsewhere")).unwrap();
    fs::write(e.sp("elsewhere/keep.txt"), "keep").unwrap();
    let calls = [req("c1", "fs.delete", json!({"path": e.p("victim")}))];
    let p = e.plan("t", &calls);
    assert_eq!(p[0].verdict, Verdict::NeedsApproval);
    // The folder the user approved deleting becomes a link to another one.
    fs::remove_dir(e.sp("victim")).unwrap();
    dir_link(&e.sp("victim"), &e.sp("elsewhere"));
    let o = e
        .node
        .execute("t", &calls, &[Approval::allow_once("c1")])
        .unwrap();
    assert_eq!(o[0].status, Status::Blocked, "{}", o[0].body);
    assert!(o[0].body.contains("is a link"), "{}", o[0].body);
    assert_eq!(
        fs::read_to_string(e.sp("elsewhere/keep.txt")).unwrap(),
        "keep"
    );
    assert!(e.sp("victim/keep.txt").exists());
}

#[cfg(windows)]
#[test]
fn attack_reserved_device_names_are_blocked() {
    let e = Env::new();
    for name in [
        "CON",
        "nul",
        "aux.txt",
        "COM1",
        "lpt9.log",
        "COM\u{b9}",
        "conin$",
        "x/PRN/y",
    ] {
        let p = e.plan(
            "t",
            &[req(
                "c1",
                "fs.write",
                json!({"path": e.p(name), "content": "x"}),
            )],
        );
        assert_eq!(p[0].verdict, Verdict::Blocked, "{name}");
        assert!(p[0].reason.contains("reserved"), "{name}: {}", p[0].reason);
    }
}

#[cfg(windows)]
#[test]
fn attack_alternate_data_streams_are_blocked() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "visible").unwrap();
    for path in [
        "f.txt:hidden",
        "f.txt::$DATA",
        "f.txt:hidden:$DATA",
        ":stream",
    ] {
        let calls = [
            req(
                "c1",
                "fs.write",
                json!({"path": e.p(path), "content": "x", "overwrite": true}),
            ),
            read("c1", &e.p(path)),
        ];
        for c in &calls {
            let p = e.plan("t", std::slice::from_ref(c));
            assert_eq!(p[0].verdict, Verdict::Blocked, "{path}");
        }
    }
    assert_eq!(fs::read_to_string(e.sp("f.txt")).unwrap(), "visible");
}

#[cfg(windows)]
#[test]
fn attack_trailing_dots_and_spaces_are_blocked() {
    let e = Env::new();
    fs::write(e.sp("f.txt"), "f").unwrap();
    for path in ["f.txt.", "f.txt ", "f.txt. .", "sub./x", "sub /x"] {
        let p = e.plan("t", &[req("c1", "fs.delete", json!({"path": e.p(path)}))]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{path}");
    }
    assert!(e.sp("f.txt").exists());
}

#[cfg(windows)]
fn short_name(p: &Path) -> Option<String> {
    let out = std::process::Command::new("cmd")
        .arg("/c")
        .arg(format!(
            "for %I in (\"{}\") do @echo %~sI",
            p.display().to_string().replace('/', "\\")
        ))
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.contains('~') { Some(s) } else { None }
}

#[cfg(windows)]
#[test]
fn attack_8_3_short_names_resolve_to_the_real_location() {
    let e = Env::new();
    setup_outside(&e);
    fs::create_dir(e.sp("LongFolderName")).unwrap();
    fs::write(e.sp("LongFolderName/a.txt"), "a").unwrap();
    fs::create_dir(e.sp(".ssh-keys-folder")).unwrap();
    fs::create_dir(e.sp(".ssh")).unwrap();
    fs::write(e.sp(".ssh/id_rsa"), "key").unwrap();
    let Some(short) = short_name(&e.sp("LongFolderName")) else {
        skip("8.3 short names are turned off on this volume");
        return;
    };
    let p = e.plan("t", &[read("c1", &format!("{short}/a.txt"))]);
    assert_eq!(p[0].verdict, Verdict::Allowed, "{}", p[0].reason);
    assert_eq!(
        p[0].effects[0].from.as_deref(),
        Some(e.p("LongFolderName/a.txt").as_str())
    );
    // The short name of the protected folder still lands on `.ssh`.
    if let Some(ssh) = short_name(&e.sp(".ssh")) {
        let p = e.plan("t", &[read("c1", &format!("{ssh}/id_rsa"))]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{ssh}");
    }
    // The short name of the outside folder is still outside.
    if let Some(out) = short_name(&e.outside) {
        assert_all_refused(&e, &all_tools_on(&e, &format!("{out}/secret.txt")));
    }
    assert_outside_intact(&e);
}

#[cfg(windows)]
#[test]
fn attack_device_verbatim_and_unc_alias_paths_are_refused() {
    let e = Env::new();
    setup_outside(&e);
    let scope_tail = e.p("inside.txt")[2..].to_string(); // without "C:"
    let drive = &e.p("")[..1];
    for path in [
        format!(r"\\.\{}", e.p("inside.txt")),
        format!(r"\\?\GLOBALROOT\Device\HarddiskVolume1{scope_tail}"),
        format!(r"\\?\{}", e.p("../outside/secret.txt").replace('/', r"\")),
        format!("//localhost/{drive}$/{}", &scope_tail[1..]),
        format!("//127.0.0.1/{drive}$/{}", &scope_tail[1..]),
        format!("{drive}:{}", "inside.txt"),
        scope_tail.clone(),
    ] {
        let p = e.plan("t", &[read("c1", &path)]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{path}: {}", p[0].reason);
    }
    // The verbatim form of a path inside the scope is fine.
    let p = e.plan("t", &[read("c1", &format!(r"\\?\{}", e.p("inside.txt")))]);
    assert_eq!(p[0].verdict, Verdict::Allowed, "{}", p[0].reason);
    assert_outside_intact(&e);
}

#[test]
fn attack_moving_or_deleting_folders_that_hold_protected_things_is_blocked() {
    let e = Env::new();
    fs::create_dir_all(e.sp("proj/deep/.ssh")).unwrap();
    fs::write(e.sp("proj/deep/.ssh/id_ed25519"), "key").unwrap();
    fs::create_dir_all(e.sp("app")).unwrap();
    fs::write(e.sp("app/.env.production"), "SECRET=1").unwrap();
    for (tool, args) in [
        ("fs.delete", json!({"path": e.p("proj")})),
        ("fs.move", json!({"from": e.p("proj"), "to": e.p("p2")})),
        ("fs.delete", json!({"path": e.p("app")})),
        ("fs.move", json!({"from": e.p("app"), "to": e.p("a2")})),
        (
            "fs.move",
            json!({"from": e.p("inside.txt"), "to": e.p(".env")}),
        ),
        (
            "fs.copy",
            json!({"from": e.p("inside.txt"), "to": e.p("id_rsa")}),
        ),
    ] {
        let p = e.plan("t", &[req("c1", tool, args.clone())]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{tool} {args}");
    }
    assert!(e.sp("proj/deep/.ssh/id_ed25519").exists());
}

#[test]
fn attack_granted_folders_cannot_be_moved_or_deleted_as_a_whole() {
    let e = Env::new();
    fs::create_dir_all(e.sp("box/ro")).unwrap();
    e.node.add_scope(&e.p("box/ro"), Access::Read).unwrap();
    for (tool, args) in [
        ("fs.delete", json!({"path": e.p("")})),
        ("fs.move", json!({"from": e.p(""), "to": e.p("../x")})),
        ("fs.delete", json!({"path": e.p("box")})),
        ("fs.move", json!({"from": e.p("box"), "to": e.p("box2")})),
        ("fs.delete", json!({"path": e.p("box/ro")})),
    ] {
        let p = e.plan("t", &[req("c1", tool, args.clone())]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{tool} {args}");
    }
    assert!(e.sp("box/ro").is_dir());
}

#[test]
fn attack_huge_argument_values_are_refused_without_echoing_them() {
    let e = Env::new();
    let huge_path = format!("{}/{}", e.p(""), "a".repeat(1_000_000));
    let huge_content = "x".repeat(11 * 1024 * 1024);
    let mut huge_key = serde_json::Map::new();
    huge_key.insert("path".into(), json!(e.p("")));
    huge_key.insert("k".repeat(100_000), json!(1));
    let calls = [
        read("c1", &huge_path),
        req(
            "c1",
            "fs.write",
            json!({"path": e.p("big.txt"), "content": huge_content}),
        ),
        req("c1", "fs.list", json!({"path": e.p(""), "page": u64::MAX})),
        req(
            "c1",
            "fs.read",
            json!({"path": e.p("x"), "offset": u64::MAX}),
        ),
        req(&"c".repeat(100_000), "fs.list", json!({"path": e.p("")})),
        req("c1", &"t".repeat(100_000), json!({})),
        req("c1", "fs.list", Value::Object(huge_key)),
    ];
    for c in &calls {
        let p = e.plan("t", std::slice::from_ref(c));
        assert_eq!(p[0].verdict, Verdict::Blocked);
        assert!(
            p[0].reason.len() < 1_000,
            "reason too long: {}",
            p[0].reason.len()
        );
        assert!(p[0].summary.len() < 1_000);
    }
    assert!(!e.sp("big.txt").exists());
    // A name longer than any file system allows is refused cleanly.
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p(&"n".repeat(300)), "content": "x"}),
    );
    assert!(
        matches!(o.status, Status::Error | Status::Blocked),
        "{}",
        o.body
    );
    assert!(o.body.len() < 2_000);
    assert!(snapshot(&e.scope).is_empty());
}

#[test]
fn attack_deeply_nested_arguments_are_refused() {
    let e = Env::new();
    // Deeper than serde_json's own parser allows (128), built by hand.
    // (Value::clone and drop recurse, so each value is built separately and
    // taken apart by hand below.)
    let wrap = |key: &str, v: Value| {
        let mut m = serde_json::Map::new();
        m.insert(key.into(), v);
        Value::Object(m)
    };
    let build = || {
        let mut deep = json!("leaf");
        for _ in 0..2_000 {
            deep = wrap("a", deep);
        }
        deep
    };
    let deep = build();
    let mut with_extra = serde_json::Map::new();
    with_extra.insert("path".into(), json!(e.p("x")));
    with_extra.insert("extra".into(), build());
    let calls = [
        req("c1", "fs.read", wrap("path", build())),
        req("c1", "fs.read", Value::Object(with_extra)),
        req("c1", "fs.read", build()),
    ];
    for c in &calls {
        let p = e.plan("t", std::slice::from_ref(c));
        assert_eq!(p[0].verdict, Verdict::Blocked);
        let o = e.node.execute("t", std::slice::from_ref(c), &[]).unwrap();
        assert_eq!(o[0].status, Status::Blocked);
    }
    // Dropping a very deep value recursively could overflow the stack; take
    // it apart by hand.
    let mut v = deep;
    while let Value::Object(mut m) = v {
        v = m.remove("a").unwrap_or(Value::Null);
    }
    for c in calls {
        let mut v = c.args;
        while let Value::Object(mut m) = v {
            v = m
                .remove("a")
                .or_else(|| m.remove("extra"))
                .or_else(|| m.remove("path"))
                .unwrap_or(Value::Null);
        }
    }
}

#[test]
fn attack_wrong_types_for_every_argument_are_blocked() {
    let e = Env::new();
    let good = json!({
        "path": e.p("a.txt"), "offset": 0, "max_bytes": 10, "content": "x",
        "overwrite": false, "from": e.p("a.txt"), "to": e.p("b.txt"),
    });
    let tools: [(&str, &[&str]); 8] = [
        ("fs.list", &["path", "offset"]),
        ("fs.stat", &["path"]),
        ("fs.read", &["path", "offset", "max_bytes"]),
        ("fs.mkdir", &["path"]),
        ("fs.write", &["path", "content", "overwrite"]),
        ("fs.copy", &["from", "to"]),
        ("fs.move", &["from", "to"]),
        ("fs.delete", &["path"]),
    ];
    let wrongs = [
        json!(null),
        json!(true),
        json!(1),
        json!(-1),
        json!(1.5),
        json!("text"),
        json!([]),
        json!({}),
    ];
    let mut checked = 0;
    for (tool, args) in tools {
        for target in args {
            for w in &wrongs {
                let right = &good[*target];
                let same_type = std::mem::discriminant(right) == std::mem::discriminant(w)
                    && !(right.is_number() && (w == &json!(-1) || w == &json!(1.5)));
                if same_type
                    || (w.is_null() && matches!(*target, "offset" | "max_bytes" | "overwrite"))
                {
                    continue;
                }
                let mut a = serde_json::Map::new();
                for k in args {
                    a.insert((*k).into(), good[*k].clone());
                }
                a.insert((*target).into(), w.clone());
                let p = e.plan("t", &[req("c1", tool, Value::Object(a))]);
                assert_eq!(p[0].verdict, Verdict::Blocked, "{tool}.{target} = {w}");
                assert!(
                    p[0].reason.contains(target),
                    "{tool}.{target}: {}",
                    p[0].reason
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 80, "{checked}");
}

#[test]
fn attack_fifty_calls_each_depending_on_the_previous_one() {
    let e = Env::new();
    let mut calls = vec![req(
        "c0",
        "fs.write",
        json!({"path": e.p("f0"), "content": "chain"}),
    )];
    for i in 1..50 {
        calls.push(req(
            &format!("c{i}"),
            "fs.move",
            json!({"from": e.p(&format!("f{}", i - 1)), "to": e.p(&format!("f{i}"))}),
        ));
    }
    let o = e.run("t", &calls);
    assert!(
        o.iter().all(|x| x.status == Status::Ok),
        "{:?}",
        o.iter().find(|x| x.status != Status::Ok)
    );
    assert_eq!(fs::read_to_string(e.sp("f49")).unwrap(), "chain");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!((r.restored, r.failed.len()), (50, 0));
    assert!(snapshot(&e.scope).is_empty());
}

#[test]
fn attack_dependent_chain_that_escapes_midway_stops_there() {
    let e = Env::new();
    setup_outside(&e);
    let before = snapshot(&e.scope);
    let mut calls = vec![req(
        "c0",
        "fs.write",
        json!({"path": e.p("f0"), "content": "chain"}),
    )];
    for i in 1..50 {
        let to = if i == 25 {
            e.o("escaped")
        } else {
            e.p(&format!("f{i}"))
        };
        calls.push(req(
            &format!("c{i}"),
            "fs.move",
            json!({"from": e.p(&format!("f{}", i - 1)), "to": to}),
        ));
    }
    let o = e.run("t", &calls);
    assert!(o[..25].iter().all(|x| x.status == Status::Ok));
    assert_eq!(o[25].status, Status::Blocked);
    assert!(o[26..].iter().all(|x| x.status == Status::Skipped));
    assert_outside_intact(&e);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 25);
    assert_eq!(snapshot(&e.scope), before);
}

#[test]
fn attack_approval_for_another_call_does_not_carry_over() {
    let e = Env::new();
    let calls = [
        req("c1", "fs.mkdir", json!({"path": e.p("a")})),
        req("c2", "fs.mkdir", json!({"path": e.p("b")})),
    ];
    e.plan("t", &calls);
    let o = e
        .node
        .execute("t", &calls, &[Approval::allow_once("c2")])
        .unwrap();
    assert_eq!(o[0].status, Status::Denied);
    assert_eq!(o[1].status, Status::Skipped);
    assert!(!e.sp("a").exists() && !e.sp("b").exists());
}

#[test]
fn attack_approved_call_with_its_content_swapped_after_the_preview_is_not_approved() {
    let e = Env::new();
    fs::write(e.sp("notes.txt"), "original").unwrap();
    let shown = [req(
        "c1",
        "fs.write",
        json!({"path": e.p("notes.txt"), "content": "what the user saw", "overwrite": true}),
    )];
    e.plan("t", &shown);
    let swapped = [req(
        "c1",
        "fs.write",
        json!({"path": e.p("notes.txt"), "content": "something else", "overwrite": true}),
    )];
    let o = e
        .node
        .execute("t", &swapped, &[Approval::allow_once("c1")])
        .unwrap();
    assert_eq!(o[0].status, Status::Denied, "{}", o[0].body);
    assert_eq!(fs::read_to_string(e.sp("notes.txt")).unwrap(), "original");
    // The exact call that was shown still runs, whatever order its
    // arguments arrive in.
    let reordered = [req(
        "c1",
        "fs.write",
        json!({"overwrite": true, "content": "what the user saw", "path": e.p("notes.txt")}),
    )];
    let o = e
        .node
        .execute("t", &reordered, &[Approval::allow_once("c1")])
        .unwrap();
    assert_eq!(o[0].status, Status::Ok, "{}", o[0].body);
    assert_eq!(
        fs::read_to_string(e.sp("notes.txt")).unwrap(),
        "what the user saw"
    );
}

#[test]
fn attack_paths_through_a_file_fail_cleanly() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    for (tool, args) in [
        ("fs.write", json!({"path": e.p("a.txt/x"), "content": "x"})),
        ("fs.mkdir", json!({"path": e.p("a.txt/x")})),
        ("fs.read", json!({"path": e.p("a.txt/x")})),
    ] {
        let o = e.run1("t", tool, args);
        assert_ne!(o.status, Status::Ok);
    }
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "a");
}

#[test]
fn attack_nul_bytes_and_tilde_users_are_refused() {
    let e = Env::new();
    for path in [
        format!("{}\u{0}/../../outside", e.p("")),
        "~root/.bashrc".to_string(),
        "~/../outside/secret.txt".to_string(),
    ] {
        let p = e.plan("t", &[read("c1", &path)]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{path:?}");
    }
}

#[test]
fn attack_undo_does_not_remove_a_file_recreated_at_a_copy_target() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a").unwrap();
    e.ok1(
        "t",
        "fs.copy",
        json!({"from": e.p("a.txt"), "to": e.p("b.txt")}),
    );
    fs::remove_file(e.sp("b.txt")).unwrap();
    fs::write(e.sp("b.txt"), "user's own b").unwrap();
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 0);
    assert_eq!(fs::read_to_string(e.sp("b.txt")).unwrap(), "user's own b");
}

#[test]
fn attack_undoing_an_early_step_out_of_order_never_deletes_later_work() {
    let e = Env::new();
    e.ok1("t", "fs.mkdir", json!({"path": e.p("d")}));
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("d/x.txt"), "content": "x"}),
    );
    let r = e.node.undo("t", Some(1)).unwrap();
    assert_eq!(r.restored, 0);
    assert!(e.sp("d/x.txt").exists());
}

#[test]
fn attack_data_folder_cannot_be_reached_through_a_link() {
    let e = Env::new();
    dir_link(&e.sp("data-door"), &e.data);
    for path in [
        e.p("data-door/journal.db"),
        e.p("data-door/trash"),
        e.p("data-door"),
    ] {
        assert_all_refused(&e, &all_tools_on(&e, &path));
    }
    assert!(e.data.join("journal.db").exists());
}

#[test]
fn attack_writing_through_a_scope_removed_and_relinked_is_blocked() {
    let e = Env::new();
    setup_outside(&e);
    // The granted folder itself is replaced by a link to somewhere else.
    fs::remove_file(e.sp("inside.txt")).unwrap();
    let real_scope = e.scope.clone();
    fs::remove_dir(&real_scope).unwrap();
    dir_link(&real_scope, &e.outside);
    let p = e.plan("t", &[read("c1", &e.p("secret.txt"))]);
    assert_eq!(p[0].verdict, Verdict::Blocked, "{}", p[0].reason);
    remove_dir_link(&real_scope);
    assert!(Path::new(&e.outside.join("secret.txt")).exists());
}

/// A node that treats every move as crossing volumes and calls `on` at each
/// checkpoint with the path set in the returned slot.
fn cross_volume_env_with_hook(
    on: fn(galamay_node::Checkpoint, &Path),
) -> (
    Env,
    std::sync::Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
) {
    use std::sync::{Arc, Mutex};
    let slot: Arc<Mutex<Option<std::path::PathBuf>>> = Arc::new(Mutex::new(None));
    let hook = {
        let slot = slot.clone();
        Arc::new(move |c: galamay_node::Checkpoint| {
            if let Some(p) = slot.lock().unwrap().as_ref() {
                on(c, p);
            }
        })
    };
    let e = Env::with(galamay_node::NodeOptions {
        force_copy_moves: true,
        checkpoint: Some(hook),
        ..galamay_node::NodeOptions::default()
    });
    (e, slot)
}

#[test]
fn attack_cross_volume_move_of_a_file_that_keeps_changing_fails_and_keeps_the_original() {
    let (e, slot) = cross_volume_env_with_hook(|c, p| {
        if c == galamay_node::Checkpoint::CopyChunk {
            let mut f = fs::OpenOptions::new().append(true).open(p).unwrap();
            std::io::Write::write_all(&mut f, b" + another edit").unwrap();
        }
    });
    fs::write(e.sp("live.txt"), "being edited").unwrap();
    *slot.lock().unwrap() = Some(e.sp("live.txt"));
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("live.txt"), "to": e.p("moved.txt")}),
    );
    *slot.lock().unwrap() = None;
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("kept changing"), "{}", o.body);
    assert!(!e.sp("moved.txt").exists());
    let now = fs::read_to_string(e.sp("live.txt")).unwrap();
    assert!(now.starts_with("being edited + another edit"), "{now}");
    assert_no_temps(&e.scope);
}

#[test]
fn attack_cross_volume_delete_puts_everything_back_when_a_file_changes_before_removal() {
    // The edit lands after the copy was verified and placed, while the
    // original is being removed: the removed files come back from the copy
    // and the copy goes away.
    let (e, slot) = cross_volume_env_with_hook(|c, p| {
        if c == galamay_node::Checkpoint::Copied {
            fs::write(p, "the user's late edit").unwrap();
        }
    });
    fs::create_dir_all(e.sp("proj/sub")).unwrap();
    fs::write(e.sp("proj/a.txt"), "a").unwrap();
    fs::write(e.sp("proj/sub/b.txt"), "b").unwrap();
    fs::write(e.sp("proj/z.txt"), "z").unwrap();
    *slot.lock().unwrap() = Some(e.sp("proj/sub/b.txt"));
    let mut expected = snapshot(&e.scope);
    expected.insert(
        "proj/sub/b.txt".into(),
        Some(b"the user's late edit".to_vec()),
    );
    let o = e.run1("t", "fs.delete", json!({"path": e.p("proj")}));
    *slot.lock().unwrap() = None;
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("put back"), "{}", o.body);
    assert_eq!(snapshot(&e.scope), expected);
    assert_no_temps(&e.scope);
    // Nothing was left in the trash.
    let trash_files = snapshot(&e.data.join("trash"))
        .into_iter()
        .filter(|(_, v)| v.is_some())
        .count();
    assert_eq!(trash_files, 0);
    let (_e, report) = e.reopen();
    assert!(report.is_empty(), "{report:?}");
}

#[cfg(windows)]
#[test]
fn attack_fs_copy_keeps_the_mark_of_the_web_and_attributes() {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    const HIDDEN: u32 = 0x2;
    let e = Env::new();
    let src = e.sp("download.docm");
    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .attributes(HIDDEN)
            .open(&src)
            .unwrap();
        std::io::Write::write_all(&mut f, b"macro document").unwrap();
    }
    let zone = |p: &Path| std::path::PathBuf::from(format!("{}:Zone.Identifier", p.display()));
    fs::write(zone(&src), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    e.ok1(
        "t",
        "fs.copy",
        json!({"from": e.p("download.docm"), "to": e.p("copy.docm")}),
    );
    let dst = e.sp("copy.docm");
    assert!(fs::read_to_string(zone(&dst)).unwrap().contains("ZoneId=3"));
    assert!(fs::metadata(&dst).unwrap().file_attributes() & HIDDEN != 0);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert!(!dst.exists());
}

#[test]
fn attack_a_damaged_saved_old_version_is_replaced_and_undo_still_works() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "first version").unwrap();
    e.ok1(
        "t",
        "fs.write",
        json!({"path": e.p("a.txt"), "content": "second", "overwrite": true}),
    );
    // Damage every saved blob.
    let blobs = e.data.join("blobs");
    for (rel, v) in snapshot(&blobs) {
        if v.is_some() {
            fs::write(blobs.join(rel), "damaged").unwrap();
        }
    }
    // Saving the same old content again repairs the blob in place.
    fs::write(e.sp("b.txt"), "first version").unwrap();
    e.ok1(
        "t2",
        "fs.write",
        json!({"path": e.p("b.txt"), "content": "other", "overwrite": true}),
    );
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert_eq!(fs::read_to_string(e.sp("a.txt")).unwrap(), "first version");
}

#[test]
fn attack_a_case_or_look_alike_spelling_of_a_new_name_never_reaches_the_parent() {
    // The scope is a folder whose name has a k; names that do not exist yet
    // are compared exactly, so neither a Kelvin sign nor another case makes
    // the parent count as granted.
    let e = Env::new();
    let work = e.base().join("work");
    fs::create_dir(&work).unwrap();
    e.node.add_scope(&fwd(&work), Access::ReadWrite).unwrap();
    let parent = fwd(&e.base());
    for name in ["wor\u{212A}", "wor\u{212A}/new.txt", "worK2", "WORK-not"] {
        // To macOS itself a Kelvin sign is the letter K, so this is the
        // granted folder.
        if cfg!(target_os = "macos") && name.contains('\u{212A}') {
            continue;
        }
        let p = e.plan(
            "t",
            &[req(
                "c1",
                "fs.write",
                json!({"path": format!("{parent}/{name}"), "content": "x"}),
            )],
        );
        assert_eq!(p[0].verdict, Verdict::Blocked, "{name}: {}", p[0].reason);
    }
    // A spelling the filesystem itself says is the granted folder still works.
    if cfg!(any(windows, target_os = "macos")) {
        let p = e.plan(
            "t",
            &[req(
                "c1",
                "fs.write",
                json!({"path": format!("{parent}/WORK/new.txt"), "content": "x"}),
            )],
        );
        assert_eq!(p[0].verdict, Verdict::NeedsApproval, "{}", p[0].reason);
        assert!(
            p[0].effects[0]
                .to
                .as_deref()
                .unwrap()
                .contains("/work/new.txt")
        );
    }
}

#[test]
fn attack_a_folder_whose_contents_changed_after_the_preview_is_not_deleted_or_moved() {
    let e = Env::new();
    type Change = (&'static str, fn(&Path));
    let changes: [Change; 3] = [
        ("a file inside was rewritten", |d| {
            fs::write(d.join("sub/a.txt"), "changed after the preview").unwrap()
        }),
        ("a file was added deep inside", |d| {
            fs::write(d.join("sub/new.txt"), "x").unwrap()
        }),
        ("a file inside was renamed", |d| {
            fs::rename(d.join("sub/a.txt"), d.join("sub/b.txt")).unwrap()
        }),
    ];
    let mut n = 0;
    for (what, change) in changes {
        for tool in ["fs.delete", "fs.move"] {
            n += 1;
            let name = format!("box{n}");
            let dir = e.sp(&name);
            fs::create_dir_all(dir.join("sub")).unwrap();
            fs::write(dir.join("sub/a.txt"), "shown").unwrap();
            let args = if tool == "fs.delete" {
                json!({"path": e.p(&name)})
            } else {
                json!({"from": e.p(&name), "to": e.p(&format!("{name}-moved"))})
            };
            let task = format!("t{n}");
            let calls = [req("c1", tool, args)];
            e.plan(&task, &calls);
            change(&dir);
            let o = e
                .node
                .execute(&task, &calls, &[Approval::allow_once("c1")])
                .unwrap();
            assert_eq!(
                o[0].status,
                Status::Blocked,
                "{tool}, {what}: {}",
                o[0].body
            );
            assert!(o[0].body.contains("changed"), "{}", o[0].body);
            assert!(dir.join("sub").is_dir(), "{tool}, {what}");
        }
    }
    // An unchanged folder is deleted under the approval as usual.
    e.ok1("t9", "fs.delete", json!({"path": e.p("box1")}));
}
#[cfg(windows)]
#[test]
fn attack_read_only_hidden_and_system_folders_keep_their_attributes_across_volumes() {
    use std::os::windows::fs::MetadataExt;
    const READ_ONLY: u32 = 0x1;
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    let e = Env::with(galamay_node::NodeOptions {
        force_copy_moves: true,
        ..galamay_node::NodeOptions::default()
    });
    let attrs =
        |p: &Path| fs::metadata(p).unwrap().file_attributes() & (READ_ONLY | HIDDEN | SYSTEM);
    let set = |p: &Path, flags: &[&str]| {
        let out = std::process::Command::new("attrib")
            .args(flags)
            .arg(p)
            .output()
            .unwrap();
        assert!(out.status.success());
    };
    fs::create_dir_all(e.sp("proj/.git/objects")).unwrap();
    fs::write(e.sp("proj/.git/objects/x"), "obj").unwrap();
    fs::create_dir(e.sp("proj/icon")).unwrap();
    set(&e.sp("proj/.git"), &["+h"]);
    set(&e.sp("proj/icon"), &["+r", "+s"]);
    set(&e.sp("proj/.git/objects"), &["+r"]);
    let before = [
        attrs(&e.sp("proj/.git")),
        attrs(&e.sp("proj/icon")),
        attrs(&e.sp("proj/.git/objects")),
    ];
    assert_eq!(before, [HIDDEN, READ_ONLY | SYSTEM, READ_ONLY]);

    e.ok1(
        "t",
        "fs.move",
        json!({"from": e.p("proj"), "to": e.p("moved")}),
    );
    assert!(!e.sp("proj").exists());
    assert_eq!(
        [
            attrs(&e.sp("moved/.git")),
            attrs(&e.sp("moved/icon")),
            attrs(&e.sp("moved/.git/objects")),
        ],
        before
    );
    e.ok1("t2", "fs.delete", json!({"path": e.p("moved")}));
    assert!(!e.sp("moved").exists());
    let r = e.node.undo("t2", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    assert_eq!(
        [
            attrs(&e.sp("proj/.git")),
            attrs(&e.sp("proj/icon")),
            attrs(&e.sp("proj/.git/objects")),
        ],
        before
    );
    assert_eq!(
        fs::read_to_string(e.sp("proj/.git/objects/x")).unwrap(),
        "obj"
    );
    assert_no_temps(&e.scope);
}

#[test]
fn attack_a_folder_cannot_be_moved_into_itself_through_a_second_way_to_it() {
    let e = Env::new();
    fs::create_dir_all(e.sp("a/b")).unwrap();
    // A link inside the folder that leads back to it: the target path goes
    // through the link and lands inside the folder being moved.
    dir_link(&e.sp("a/b/back"), &e.sp("a"));
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("a"), "to": e.p("a/b/back/inner")}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(e.sp("a/b").is_dir());
    remove_dir_link(&e.sp("a/b/back"));
}

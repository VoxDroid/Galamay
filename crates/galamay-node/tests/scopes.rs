//! Section 7 item 2: a granted folder is recognized by its identity on disk,
//! never by how its name is spelled.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::*;
use galamay_node::{Access, Node, NodeOptions, Status};
use serde_json::json;

fn write_status(e: &Env, task: &str, path: &str) -> Status {
    e.run1(task, "fs.write", json!({"path": path, "content": "x"}))
        .status
}

fn read_status(e: &Env, task: &str, path: &str) -> Status {
    e.run1(task, "fs.read", json!({"path": path})).status
}

fn listed(e: &Env) -> Vec<(String, Access)> {
    e.node
        .scopes()
        .unwrap()
        .into_iter()
        .map(|s| (s.path, s.access))
        .collect()
}

#[test]
fn a_read_only_folder_renamed_in_case_stays_read_only_and_is_listed_by_its_new_name() {
    let e = Env::new();
    fs::create_dir(e.sp("Notes")).unwrap();
    fs::write(e.sp("Notes/a.txt"), "keep").unwrap();
    e.node
        .add_scope(&fwd(&e.sp("Notes")), Access::Read)
        .unwrap();
    fs::rename(e.sp("Notes"), e.sp("NOTES")).unwrap();

    assert_eq!(write_status(&e, "t1", &e.p("NOTES/b.txt")), Status::Blocked);
    assert_eq!(read_status(&e, "t2", &e.p("NOTES/a.txt")), Status::Ok);
    assert!(!e.sp("NOTES/b.txt").exists());
    let now = listed(&e);
    assert!(
        now.contains(&(fwd(&e.sp("NOTES")), Access::Read)),
        "{now:?}"
    );
    assert!(!now.iter().any(|(p, _)| p.ends_with("/Notes")), "{now:?}");
}

#[test]
fn a_granted_folder_renamed_or_moved_keeps_its_grant_and_its_old_name_grants_nothing() {
    let e = Env::new();
    let extra = e.base().join("extra");
    fs::create_dir(&extra).unwrap();
    e.node.add_scope(&fwd(&extra), Access::ReadWrite).unwrap();

    // Full rename.
    let renamed = e.base().join("renamed");
    fs::rename(&extra, &renamed).unwrap();
    let in_renamed = format!("{}/a.txt", fwd(&renamed));
    assert_eq!(write_status(&e, "t1", &in_renamed), Status::Ok);
    assert!(renamed.join("a.txt").exists());
    assert!(listed(&e).contains(&(fwd(&renamed), Access::ReadWrite)));

    // A new folder under the old name is a different folder.
    fs::create_dir(&extra).unwrap();
    let in_new = format!("{}/b.txt", fwd(&extra));
    assert_eq!(write_status(&e, "t2", &in_new), Status::Blocked);
    assert_eq!(read_status(&e, "t3", &in_new), Status::Blocked);
    assert!(!extra.join("b.txt").exists());

    // Move within the volume, into a folder that is not granted.
    let deep = e.outside.join("deep");
    fs::create_dir(&deep).unwrap();
    let moved = deep.join("moved");
    fs::rename(&renamed, &moved).unwrap();
    let in_moved = format!("{}/c.txt", fwd(&moved));
    assert_eq!(write_status(&e, "t4", &in_moved), Status::Ok);
    assert!(moved.join("c.txt").exists());
    // Its new neighbours are not granted.
    let beside = format!("{}/d.txt", fwd(&deep));
    assert_eq!(write_status(&e, "t5", &beside), Status::Blocked);

    // The new name is stored, so it survives a restart.
    let (e, _) = e.reopen();
    let now = listed(&e);
    assert!(now.contains(&(fwd(&moved), Access::ReadWrite)), "{now:?}");
    assert_eq!(now.len(), 2, "{now:?}");
}

#[test]
fn a_granted_folder_deleted_and_recreated_under_the_same_name_is_not_granted() {
    let e = Env::new();
    let gone = e.base().join("gone");
    fs::create_dir(&gone).unwrap();
    e.node.add_scope(&fwd(&gone), Access::ReadWrite).unwrap();
    // Some filesystems give the new folder the old number; the birth time
    // tells them apart, and the system clock behind it moves in ticks of a few
    // milliseconds. A granted folder is never that young.
    std::thread::sleep(std::time::Duration::from_millis(50));
    fs::remove_dir(&gone).unwrap();
    fs::create_dir(&gone).unwrap();
    let inside = format!("{}/a.txt", fwd(&gone));
    let o = e.run1("t", "fs.write", json!({"path": inside, "content": "x"}));
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(
        o.body.contains("outside the folders you granted"),
        "{}",
        o.body
    );
    assert!(!gone.join("a.txt").exists());

    // Granting the new folder is refused while the old grant is listed under
    // its name; once the user removes the old grant, it works.
    let err = e
        .node
        .add_scope(&fwd(&gone), Access::ReadWrite)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Remove that grant first"), "{err}");
    assert!(e.node.remove_scope(&fwd(&gone)).unwrap());
    e.node.add_scope(&fwd(&gone), Access::ReadWrite).unwrap();
    let now = listed(&e);
    assert_eq!(
        now.iter().filter(|(p, _)| *p == fwd(&gone)).count(),
        1,
        "{now:?}"
    );
    assert_eq!(write_status(&e, "t2", &inside), Status::Ok);
}

#[test]
fn nested_scopes_the_deepest_decides_in_every_order_of_granting() {
    let e = Env::new();
    // (outer access, inner access, inner granted first)
    let cases = [
        (Access::ReadWrite, Access::Read, false),
        (Access::ReadWrite, Access::Read, true),
        (Access::Read, Access::ReadWrite, false),
        (Access::Read, Access::ReadWrite, true),
    ];
    for (i, (outer_access, inner_access, inner_first)) in cases.into_iter().enumerate() {
        let outer = e.outside.join(format!("outer{i}"));
        let inner = outer.join("Inner");
        fs::create_dir_all(&inner).unwrap();
        let grant = |p: &Path, a: Access| {
            e.node.add_scope(&fwd(p), a).unwrap();
        };
        if inner_first {
            grant(&inner, inner_access);
            grant(&outer, outer_access);
        } else {
            grant(&outer, outer_access);
            grant(&inner, inner_access);
        }
        let expect = |a: Access| {
            if a == Access::ReadWrite {
                Status::Ok
            } else {
                Status::Blocked
            }
        };
        let task = format!("t{i}");
        let in_inner = format!("{}/a.txt", fwd(&inner));
        let in_outer = format!("{}/b.txt", fwd(&outer));
        assert_eq!(
            write_status(&e, &format!("{task}a"), &in_inner),
            expect(inner_access),
            "case {i}: inner"
        );
        assert_eq!(
            write_status(&e, &format!("{task}b"), &in_outer),
            expect(outer_access),
            "case {i}: outer"
        );
        // Still so after the inner folder's name changes.
        let inner2 = outer.join("inner-renamed");
        fs::rename(&inner, &inner2).unwrap();
        let in_inner2 = format!("{}/c.txt", fwd(&inner2));
        assert_eq!(
            write_status(&e, &format!("{task}c"), &in_inner2),
            expect(inner_access),
            "case {i}: inner after rename"
        );
        // A deeper folder that is not granted follows the inner grant.
        fs::create_dir(inner2.join("deeper")).unwrap();
        let in_deeper = format!("{}/deeper/d.txt", fwd(&inner2));
        assert_eq!(
            write_status(&e, &format!("{task}d"), &in_deeper),
            expect(inner_access),
            "case {i}: below inner"
        );
    }
}

#[test]
fn a_granted_folder_cannot_be_moved_or_deleted_after_it_was_renamed() {
    let e = Env::new();
    fs::create_dir_all(e.sp("box/Kept")).unwrap();
    e.node
        .add_scope(&fwd(&e.sp("box/Kept")), Access::Read)
        .unwrap();
    fs::rename(e.sp("box/Kept"), e.sp("box/kept-now")).unwrap();
    let o = e.run1("t", "fs.delete", json!({"path": e.p("box")}));
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(o.body.contains("granted separately"), "{}", o.body);
    let o = e.run1(
        "t2",
        "fs.move",
        json!({"from": e.p("box/kept-now"), "to": e.p("elsewhere")}),
    );
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert!(e.sp("box/kept-now").is_dir());

    // A new folder that took the old name is an ordinary folder.
    fs::create_dir(e.sp("box/Kept")).unwrap();
    let o = e.run1("t3", "fs.delete", json!({"path": e.p("box/Kept")}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
}

#[test]
fn a_scope_reached_through_a_link_is_the_folder_it_leads_to() {
    let e = Env::new();
    let real = e.base().join("real");
    fs::create_dir(&real).unwrap();
    fs::write(real.join("a.txt"), "data").unwrap();
    let via = e.outside.join("via");
    dir_link(&via, &real);

    // Granted through the link: the folder itself is granted, shown where it is.
    let s = e.node.add_scope(&fwd(&via), Access::Read).unwrap();
    assert_eq!(s.path, fwd(&real));
    let through = format!("{}/a.txt", fwd(&via));
    assert_eq!(read_status(&e, "t1", &through), Status::Ok);
    assert_eq!(
        write_status(&e, "t2", &format!("{}/b.txt", fwd(&via))),
        Status::Blocked
    );

    // A link inside the read-write scope that leads into the read-only one
    // does not make it writable.
    let inner_link = e.sp("shortcut");
    dir_link(&inner_link, &real);
    assert_eq!(
        write_status(&e, "t3", &e.p("shortcut/c.txt")),
        Status::Blocked
    );
    assert!(!real.join("b.txt").exists() && !real.join("c.txt").exists());

    // Granting it again through the link or directly is one grant.
    e.node.add_scope(&fwd(&real), Access::ReadWrite).unwrap();
    e.node.add_scope(&fwd(&via), Access::ReadWrite).unwrap();
    assert_eq!(listed(&e).len(), 2, "{:?}", listed(&e));
    assert_eq!(write_status(&e, "t4", &e.p("shortcut/c.txt")), Status::Ok);
    remove_dir_link(&inner_link);
    remove_dir_link(&via);
}

#[test]
fn one_folder_granted_twice_under_two_spellings_is_one_grant_with_the_last_access() {
    let e = Env::new();
    let two = e.base().join("Two");
    fs::create_dir(&two).unwrap();
    e.node.add_scope(&fwd(&two), Access::ReadWrite).unwrap();
    let other = if cfg!(any(windows, target_os = "macos")) {
        fwd(&two).replace("/Two", "/tWO")
    } else {
        format!("{}/", fwd(&two))
    };
    let s = e.node.add_scope(&other, Access::Read).unwrap();
    assert_eq!(s.path, fwd(&two));
    let now = listed(&e);
    assert_eq!(now.len(), 2, "{now:?}");
    assert!(now.contains(&(fwd(&two), Access::Read)), "{now:?}");
    let inside = format!("{}/a.txt", fwd(&two));
    assert_eq!(write_status(&e, "t", &inside), Status::Blocked);
    // Removing it under either spelling removes the one grant.
    assert!(e.node.remove_scope(&other).unwrap());
    assert_eq!(listed(&e).len(), 1);
    assert_eq!(read_status(&e, "t2", &inside), Status::Blocked);
}

#[test]
fn removing_a_grant_by_the_name_it_is_listed_under_works_after_the_folder_moved() {
    let e = Env::new();
    let a = e.base().join("a");
    fs::create_dir(&a).unwrap();
    e.node.add_scope(&fwd(&a), Access::ReadWrite).unwrap();
    fs::rename(&a, e.base().join("b")).unwrap();
    // Not seen under its new name yet: listed under the old one.
    assert!(listed(&e).iter().any(|(p, _)| *p == fwd(&a)));
    assert!(e.node.remove_scope(&fwd(&a)).unwrap());
    let in_b = format!("{}/x.txt", fwd(&e.base().join("b")));
    assert_eq!(write_status(&e, "t", &in_b), Status::Blocked);
}

#[test]
fn grants_from_the_older_journal_format_are_carried_over_by_resolving_them_once() {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let base = std::path::PathBuf::from(fwd(&base).trim_start_matches("//?/"));
    let data = base.join("data");
    let kept = base.join("kept");
    let missing = base.join("missing");
    fs::create_dir_all(&data).unwrap();
    fs::create_dir(&kept).unwrap();
    {
        let conn = rusqlite::Connection::open(data.join("journal.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE scopes(
                path TEXT PRIMARY KEY,
                access TEXT NOT NULL CHECK(access IN ('read','read_write')),
                added_at INTEGER NOT NULL);
             PRAGMA user_version = 1;",
        )
        .unwrap();
        for (p, a) in [(&kept, "read"), (&missing, "read_write")] {
            conn.execute(
                "INSERT INTO scopes(path, access, added_at) VALUES(?1, ?2, 1)",
                rusqlite::params![p.to_str().unwrap(), a],
            )
            .unwrap();
        }
    }
    let opts = NodeOptions {
        home: Some(base.clone()),
        ..NodeOptions::default()
    };
    let (node, report) = Node::open_with(&data, opts.clone()).unwrap();
    assert!(report.is_empty());
    let scopes = node.scopes().unwrap();
    assert_eq!(scopes.len(), 2, "{scopes:?}");
    assert!(scopes.iter().all(|s| s.added_at == 1));

    // The folder found there is the granted one, and it keeps its grant
    // when renamed.
    let kept2 = base.join("kept-renamed");
    fs::rename(&kept, &kept2).unwrap();
    let read = |node: &Node, task: &str, p: &Path| {
        let r = [common::read("c1", &fwd(p))];
        node.plan(task, &r).unwrap();
        node.execute(task, &r, &[]).unwrap().remove(0).status
    };
    fs::write(kept2.join("a.txt"), "x").unwrap();
    assert_eq!(read(&node, "t1", &kept2.join("a.txt")), Status::Ok);

    // The row whose folder was not found stays listed but grants nothing,
    // not even to a folder created later under that name.
    fs::create_dir(&missing).unwrap();
    fs::write(missing.join("b.txt"), "x").unwrap();
    assert_eq!(read(&node, "t2", &missing.join("b.txt")), Status::Blocked);
    drop(node);
    let (node, _) = Node::open_with(&data, opts).unwrap();
    assert_eq!(read(&node, "t3", &missing.join("b.txt")), Status::Blocked);
    assert_eq!(node.scopes().unwrap().len(), 2);

    // Granting it now is refused until the old row is removed.
    assert!(node.add_scope(&fwd(&missing), Access::Read).is_err());
    assert_eq!(read(&node, "t4", &missing.join("b.txt")), Status::Blocked);
    assert!(node.remove_scope(&fwd(&missing)).unwrap());
    node.add_scope(&fwd(&missing), Access::Read).unwrap();
    assert_eq!(node.scopes().unwrap().len(), 2);
    assert_eq!(read(&node, "t5", &missing.join("b.txt")), Status::Ok);
}

#[test]
fn a_new_grant_under_a_name_an_older_grant_is_listed_under_is_refused_and_changes_nothing() {
    let e = Env::new();
    fs::create_dir(e.sp("Secrets")).unwrap();
    fs::write(e.sp("Secrets/keep.txt"), "read only please").unwrap();
    e.node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap();
    fs::rename(e.sp("Secrets"), e.sp("Secrets 2025")).unwrap();
    fs::create_dir(e.sp("Secrets")).unwrap();
    let err = e
        .node
        .add_scope(&fwd(&e.sp("Secrets")), Access::Read)
        .unwrap_err()
        .to_string();
    // The refusal says where the old grant's folder is now, and warns that
    // removing the grant on that folder itself would make it writable.
    assert!(err.contains("Remove that grant first"), "{err}");
    assert!(
        err.contains("it is now at") && err.contains("Secrets 2025"),
        "{err}"
    );
    assert!(
        err.contains("would make") && err.contains("writable"),
        "{err}"
    );
    // The notice for removing by the old name says only the list changes;
    // for removing by the folder's real name it warns about writability.
    let by_old = e
        .node
        .scope_removal_notice(&fwd(&e.sp("Secrets")))
        .unwrap()
        .unwrap();
    assert!(by_old.contains("only updates the list"), "{by_old}");
    let by_new = e
        .node
        .scope_removal_notice(&fwd(&e.sp("Secrets 2025")))
        .unwrap()
        .unwrap();
    assert!(
        by_new.contains("would make") && by_new.contains("writable"),
        "{by_new}"
    );
    // A plain grant gives no notice.
    assert_eq!(e.node.scope_removal_notice(&e.p("")).unwrap(), None);
    // The moved folder is still read-only.
    let o = e.run1(
        "t",
        "fs.write",
        json!({"path": e.p("Secrets 2025/keep.txt"), "content": "replaced", "overwrite": true}),
    );
    assert_eq!(o.status, Status::Blocked, "{}", o.body);
    assert_eq!(
        fs::read_to_string(e.sp("Secrets 2025/keep.txt")).unwrap(),
        "read only please"
    );
    assert_eq!(listed(&e).len(), 2);
}

#[cfg(windows)]
#[test]
fn a_folder_on_a_network_share_is_moved_to_the_trash_quickly_and_keeps_its_attributes() {
    use std::os::windows::fs::MetadataExt;
    const HIDDEN: u32 = 0x2;
    let e = Env::new();
    let nas = e.base().join("nas");
    fs::create_dir_all(nas.join("album/.meta")).unwrap();
    fs::write(nas.join("album/photo.txt"), "photo").unwrap();
    let out = std::process::Command::new("attrib")
        .arg("+h")
        .arg(nas.join("album/.meta"))
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = fwd(&nas);
    let s = s.trim_start_matches("//?/");
    let share = format!(
        "//localhost/{}$/{}",
        &s[..1],
        s[2..].trim_start_matches('/')
    );
    if let Err(err) = e.node.add_scope(&share, Access::ReadWrite) {
        skip(&format!(
            "the local administrative share is not reachable here ({err})"
        ));
        return;
    }
    let started = std::time::Instant::now();
    let o = e.run1("t", "fs.delete", json!({"path": format!("{share}/album")}));
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let r = e.node.undo("t", None).unwrap();
    assert_eq!(r.restored, 1, "{r:?}");
    let took = started.elapsed();
    assert!(took.as_secs() < 20, "took {took:?}");
    assert_eq!(
        fs::read_to_string(nas.join("album/photo.txt")).unwrap(),
        "photo"
    );
    assert!(
        fs::metadata(nas.join("album/.meta"))
            .unwrap()
            .file_attributes()
            & HIDDEN
            != 0
    );
}

#[test]
fn removing_a_grant_by_its_out_of_date_name_keeps_the_moved_folder_read_only() {
    let e = Env::new();
    fs::create_dir_all(e.sp("deep/Ro")).unwrap();
    e.node
        .add_scope(&fwd(&e.sp("deep/Ro")), Access::Read)
        .unwrap();
    fs::create_dir(e.sp("other")).unwrap();
    fs::rename(e.sp("deep/Ro"), e.sp("other/Ro moved")).unwrap();
    // By the old name: only the list changes.
    assert!(e.node.remove_scope(&fwd(&e.sp("deep/Ro"))).unwrap());
    let now = listed(&e);
    assert!(
        now.contains(&(fwd(&e.sp("other/Ro moved")), Access::Read)),
        "{now:?}"
    );
    assert_eq!(
        write_status(&e, "t", &e.p("other/Ro moved/a.txt")),
        Status::Blocked
    );
    // By the folder's real name: the grant goes, after a warning.
    let notice = e
        .node
        .scope_removal_notice(&e.p("other/Ro moved"))
        .unwrap()
        .unwrap();
    assert!(notice.contains("writable"), "{notice}");
    assert!(e.node.remove_scope(&e.p("other/Ro moved")).unwrap());
    assert_eq!(listed(&e).len(), 1);
}

/// Section 7 item 2: before a grant is removed the user is told what would
/// change, and afterwards what is true, read from the grants as they are.
#[test]
fn removing_a_grant_says_what_galamay_may_still_do_there() {
    use galamay_node::{AccessAfter, RemovalChange};
    let e = Env::new();
    fs::create_dir(e.sp("Inner")).unwrap();
    e.node.add_scope(&e.p("Inner"), Access::Read).unwrap();
    let before = listed(&e);

    // A read-only grant inside a read and write one: removing it makes the
    // folder writable, and both the preview and the report say so.
    let preview = e.node.scope_removal(&e.p("Inner")).unwrap();
    assert_eq!(listed(&e), before, "the preview changed the grants");
    let RemovalChange::Removed {
        access,
        after,
        folder,
        ..
    } = &preview.changes[0]
    else {
        panic!("{preview:?}");
    };
    assert_eq!(*access, Access::Read);
    assert_eq!(folder.as_deref(), Some(e.p("Inner").as_str()));
    assert_eq!(*after, AccessAfter::ReadWrite { through: e.p("") });
    assert!(
        preview
            .message
            .starts_with("Removing this read-only grant would make"),
        "{}",
        preview.message
    );
    assert!(write_status(&e, "t1", &e.p("Inner/a.txt")) == Status::Blocked);
    let done = e.node.remove_scope_report(&e.p("Inner")).unwrap();
    assert_eq!(done.changes, preview.changes);
    assert!(done.message.contains("is now writable"), "{}", done.message);
    // What the report says is what the rules now do.
    let p = e.plan(
        "t2",
        &[req(
            "c1",
            "fs.write",
            json!({"path": e.p("Inner/a.txt"), "content": "x"}),
        )],
    );
    assert_eq!(p[0].verdict, galamay_node::Verdict::NeedsApproval);

    // A read and write grant inside a read-only one stays readable.
    fs::create_dir(e.sp("Inner/Deep")).unwrap();
    e.node.add_scope(&e.p("Inner"), Access::Read).unwrap();
    e.node
        .add_scope(&e.p("Inner/Deep"), Access::ReadWrite)
        .unwrap();
    let done = e.node.remove_scope_report(&e.p("Inner/Deep")).unwrap();
    let RemovalChange::Removed { after, .. } = &done.changes[0] else {
        panic!("{done:?}");
    };
    assert_eq!(
        *after,
        AccessAfter::Read {
            through: e.p("Inner")
        }
    );
    assert!(
        done.message.starts_with("Galamay can still read"),
        "{}",
        done.message
    );

    // The outermost grant: nothing is left there.
    e.node.remove_scope(&e.p("Inner")).unwrap();
    let preview = e.node.scope_removal(&e.p("")).unwrap();
    let RemovalChange::Removed { after, .. } = &preview.changes[0] else {
        panic!("{preview:?}");
    };
    assert_eq!(*after, AccessAfter::None);
    assert!(
        preview.message.contains("will no longer be able"),
        "{}",
        preview.message
    );
    let done = e.node.remove_scope_report(&e.p("")).unwrap();
    assert!(
        done.message.starts_with("Galamay can no longer"),
        "{}",
        done.message
    );

    // A path that names no grant changes nothing, and says so.
    let none = e.node.scope_removal(&e.o("x")).unwrap();
    assert!(none.changes.is_empty());
    assert!(none.message.contains("changes nothing"), "{}", none.message);
    let none = e.node.remove_scope_report(&e.o("x")).unwrap();
    assert!(none.message.contains("nothing changed"), "{}", none.message);
}

/// A folder moved away under its grant: removing it by the old name only
/// corrects the list, and both texts say where the folder is.
#[test]
fn removing_a_grant_by_an_out_of_date_name_says_only_the_list_changes() {
    use galamay_node::RemovalChange;
    let e = Env::new();
    fs::create_dir(e.sp("Old")).unwrap();
    e.node.add_scope(&e.p("Old"), Access::Read).unwrap();
    fs::rename(e.sp("Old"), e.sp("New")).unwrap();
    let preview = e.node.scope_removal(&e.p("Old")).unwrap();
    let RemovalChange::Relisted {
        listed: was,
        now,
        access,
    } = &preview.changes[0]
    else {
        panic!("{preview:?}");
    };
    assert_eq!(
        (was.as_str(), now.as_str(), *access),
        (e.p("Old").as_str(), e.p("New").as_str(), Access::Read)
    );
    let done = e.node.remove_scope_report(&e.p("Old")).unwrap();
    assert!(
        done.message.contains("Only the list was corrected"),
        "{}",
        done.message
    );
    assert!(listed(&e).contains(&(e.p("New"), Access::Read)));
}

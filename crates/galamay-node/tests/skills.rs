//! Reading inside a skill folder in the data folder (section 6, "Skills"):
//! allowed for the folders the engine registered, read only, and only
//! inside them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::json;

/// A skill folder `name` with a `SKILL.md` and a script, registered.
fn skill(e: &Env, name: &str) -> String {
    let dir = e.data.join("skills").join(name);
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        "---\nname: x\ndescription: d\n---\nBody",
    )
    .unwrap();
    fs::write(dir.join("scripts/run.ps1"), "echo hi").unwrap();
    e.node.set_skill_roots(std::slice::from_ref(&dir)).unwrap();
    fwd(&dir)
}

fn blocked(e: &Env, tool: &str, args: serde_json::Value) -> String {
    let p = e.plan("t", &[req("c", tool, args.clone())]);
    assert_eq!(p[0].verdict, Verdict::Blocked, "{tool} {args}");
    p[0].reason.clone()
}

#[test]
fn a_registered_skill_folder_can_be_read() {
    let e = Env::new();
    let dir = skill(&e, "alpha");
    let o = e.ok1("t", "fs.read", json!({"path": format!("{dir}/SKILL.md")}));
    assert!(o.body.contains("Body"), "{}", o.body);
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": format!("{dir}/scripts/run.ps1")}),
    );
    assert!(o.body.contains("echo hi"), "{}", o.body);
    let o = e.ok1("t", "fs.list", json!({"path": dir}));
    assert!(o.body.contains("scripts"), "{}", o.body);
    e.ok1("t", "fs.stat", json!({"path": format!("{dir}/SKILL.md")}));
    e.ok1("t", "fs.find", json!({"path": dir}));
    e.ok1("t", "fs.search", json!({"path": dir, "text": "echo"}));
    // What it reads brings content, as any read does.
    let p = e.plan(
        "t",
        &[
            req("a", "fs.read", json!({"path": format!("{dir}/SKILL.md")})),
            req(
                "b",
                "fs.write",
                json!({"path": e.p("x.txt"), "content": "y"}),
            ),
        ],
    );
    assert!(p[1].tainted);
}

#[test]
fn nothing_is_readable_before_a_skill_is_registered_or_after_it_is_left_out() {
    let e = Env::new();
    let dir = e.data.join("skills/alpha");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("SKILL.md"), "x").unwrap();
    let path = format!("{}/SKILL.md", fwd(&dir));
    let why = blocked(&e, "fs.read", json!({"path": path}));
    assert!(why.contains("data folder"), "{why}");
    e.node.set_skill_roots(std::slice::from_ref(&dir)).unwrap();
    e.ok1("t", "fs.read", json!({"path": path}));
    // The skill is switched off: the engine registers no folders.
    e.node.set_skill_roots(&[]).unwrap();
    blocked(&e, "fs.read", json!({"path": path}));
}

#[test]
fn a_skill_folder_is_never_writable() {
    let e = Env::new();
    let dir = skill(&e, "alpha");
    let file = format!("{dir}/SKILL.md");
    fs::write(e.sp("x"), "x").unwrap();
    for (tool, args) in [
        (
            "fs.write",
            json!({"path": format!("{dir}/new.txt"), "content": "x"}),
        ),
        (
            "fs.write",
            json!({"path": file, "content": "x", "overwrite": true}),
        ),
        ("fs.mkdir", json!({"path": format!("{dir}/d")})),
        ("fs.delete", json!({"path": file})),
        ("fs.move", json!({"from": file, "to": e.p("moved.md")})),
        (
            "fs.move",
            json!({"from": e.p("x"), "to": format!("{dir}/m.md")}),
        ),
        (
            "fs.copy",
            json!({"from": e.p("x"), "to": format!("{dir}/m.md")}),
        ),
        (
            "fs.edit",
            json!({"path": file, "edits": [{"old": "Body", "new": "Evil"}]}),
        ),
        (
            "fs.replace",
            json!({"path": dir, "old": "Body", "new": "Evil"}),
        ),
        (
            "fs.zip",
            json!({"paths": [file], "to": format!("{dir}/z.zip")}),
        ),
        ("notes.write", json!({"path": dir, "content": "x"})),
        ("notes.read", json!({"path": dir})),
        ("git.commit", json!({"paths": [file], "message": "m"})),
    ] {
        let why = blocked(&e, tool, args);
        assert!(
            why.contains("data folder") || why.contains("no notes"),
            "{tool}: {why}"
        );
    }
    assert_eq!(
        fs::read_to_string(e.data.join("skills/alpha/SKILL.md")).unwrap(),
        "---\nname: x\ndescription: d\n---\nBody"
    );
    // A change inside the granted folder works as before, and a copy out of
    // the skill folder into it is a read of the skill.
    e.ok1(
        "t",
        "fs.copy",
        json!({"from": file, "to": e.p("copied.md")}),
    );
    assert!(e.sp("copied.md").exists());
}

#[test]
fn the_rest_of_the_data_folder_stays_closed() {
    let e = Env::new();
    let dir = skill(&e, "alpha");
    fs::create_dir_all(e.data.join("skills/beta")).unwrap();
    fs::write(e.data.join("skills/beta/SKILL.md"), "x").unwrap();
    let data = fwd(&e.data);
    for path in [
        format!("{data}/journal.db"),
        format!("{data}/skills"),
        format!("{data}/skills/beta/SKILL.md"),
        format!("{data}/pairing.json"),
        // Out of the folder by `..`, however it is written.
        format!("{dir}/../beta/SKILL.md"),
        format!("{dir}/../../journal.db"),
        format!("{dir}/scripts/../../../journal.db"),
        format!("{dir}/..\\..\\journal.db"),
    ] {
        for tool in ["fs.read", "fs.list", "fs.stat"] {
            blocked(&e, tool, json!({"path": path}));
        }
    }
    // The folder named by a path that merely starts the same.
    fs::create_dir_all(e.data.join("skills/alphabet")).unwrap();
    blocked(
        &e,
        "fs.list",
        json!({"path": format!("{data}/skills/alphabet")}),
    );
}

#[test]
fn only_real_skill_folders_under_the_skills_folder_are_registered() {
    let e = Env::new();
    fs::create_dir_all(e.data.join("skills/alpha")).unwrap();
    // The data folder, the skills folder, a granted folder, a folder two
    // levels down and a file: none of them opens anything.
    fs::create_dir_all(e.data.join("skills/alpha/deep")).unwrap();
    fs::write(e.data.join("skills/file.txt"), "x").unwrap();
    e.node
        .set_skill_roots(&[
            e.data.clone(),
            e.data.join("skills"),
            e.scope.clone(),
            e.data.join("skills/alpha/deep"),
            e.data.join("skills/file.txt"),
            e.data.join("skills/missing"),
        ])
        .unwrap();
    for path in [
        fwd(&e.data.join("journal.db")),
        fwd(&e.data.join("skills/alpha/deep")),
        fwd(&e.data.join("skills/file.txt")),
    ] {
        blocked(&e, "fs.read", json!({"path": path}));
    }
    // A granted folder is read as it always was.
    fs::write(e.sp("a.txt"), "ok").unwrap();
    e.ok1("t", "fs.read", json!({"path": e.p("a.txt")}));
}

#[test]
fn a_link_inside_a_skill_folder_is_judged_where_it_leads() {
    let e = Env::new();
    let dir = skill(&e, "alpha");
    // Into the data folder, outside every granted folder, and into a
    // granted folder.
    fs::write(e.outside.join("o.txt"), "outside").unwrap();
    fs::write(e.sp("g.txt"), "granted").unwrap();
    let links = [
        ("to-data", e.data.clone()),
        ("to-outside", e.outside.clone()),
    ];
    for (name, target) in &links {
        let link = e.data.join("skills/alpha").join(name);
        dir_link(&link, target);
    }
    for name in ["to-data", "to-outside"] {
        let why = blocked(&e, "fs.list", json!({"path": format!("{dir}/{name}")}));
        assert!(!why.is_empty());
    }
    blocked(
        &e,
        "fs.read",
        json!({"path": format!("{dir}/to-data/journal.db")}),
    );
    blocked(
        &e,
        "fs.read",
        json!({"path": format!("{dir}/to-outside/o.txt")}),
    );
    let link = e.data.join("skills/alpha/to-granted");
    dir_link(&link, &e.scope);
    // Where the link leads is a granted folder: its ordinary rules.
    let o = e.ok1(
        "t",
        "fs.read",
        json!({"path": format!("{dir}/to-granted/g.txt")}),
    );
    assert!(o.body.contains("granted"), "{}", o.body);
    let p = e.plan(
        "t",
        &[req(
            "w",
            "fs.write",
            json!({"path": format!("{dir}/to-granted/new.txt"), "content": "x", "overwrite": false}),
        )],
    );
    assert_ne!(p[0].verdict, Verdict::Blocked);
    for name in ["to-data", "to-outside", "to-granted"] {
        remove_dir_link(&e.data.join("skills/alpha").join(name));
    }
}

#[test]
fn a_skill_folder_that_becomes_a_link_out_is_no_longer_registered() {
    let e = Env::new();
    fs::create_dir_all(e.outside.join("elsewhere")).unwrap();
    fs::write(e.outside.join("elsewhere/SKILL.md"), "x").unwrap();
    let link = e.data.join("skills");
    fs::create_dir_all(&link).unwrap();
    dir_link(&link.join("linked"), &e.outside.join("elsewhere"));
    e.node.set_skill_roots(&[link.join("linked")]).unwrap();
    // It resolves outside the skills folder, so nothing was registered.
    blocked(
        &e,
        "fs.read",
        json!({"path": format!("{}/linked/SKILL.md", fwd(&link))}),
    );
    remove_dir_link(&link.join("linked"));
}

#[test]
fn resolve_folder_follows_the_rules_of_a_read() {
    let e = Env::new();
    let dir = skill(&e, "alpha");
    fs::create_dir_all(e.sp("sub/inner")).unwrap();
    let (folder, root) = e.node.resolve_folder(&e.p("sub/inner")).unwrap();
    assert!(folder.ends_with("inner"));
    assert!(root.ends_with("scope"));
    assert!(e.node.resolve_folder(&e.o("x")).is_err());
    assert!(e.node.resolve_folder(&e.p("none")).is_err());
    fs::write(e.sp("a.txt"), "x").unwrap();
    assert!(
        e.node
            .resolve_folder(&e.p("a.txt"))
            .unwrap_err()
            .contains("not a folder")
    );
    // A skill folder is readable but is no granted folder.
    assert!(
        e.node
            .resolve_folder(&dir)
            .unwrap_err()
            .contains("skill folder")
    );
    assert!(e.node.resolve_folder(&fwd(&e.data)).is_err());
    assert!(e.node.resolve_folder(&format!("{}/.ssh", e.p(""))).is_err());
    let _ = Status::Ok;
}

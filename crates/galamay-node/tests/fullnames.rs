//! Folder names compared in their full form (protocol section 7, item 2):
//! a short 8.3 name, a path in another letter case, a verbatim or forward
//! slash spelling, a data stream, trailing dots and spaces, and a link that
//! leaves a granted folder all lead to the same decision as the full name.
//! The tests that need short names make real ones in a temporary folder and
//! skip with a message where the volume keeps none.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
#[cfg(windows)]
use std::path::Path;

use common::*;
use galamay_node::Verdict;
#[cfg(windows)]
use galamay_node::{Access, NodeOptions, Status};
#[cfg(windows)]
use serde_json::json;

/// The short (8.3) spelling of an existing path, with `/` between names, or
/// `None` where the volume keeps no short names.
#[cfg(windows)]
fn short_of(p: &Path) -> Option<String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/c for %I in (\"{}\") do @echo %~sI",
            p.display().to_string().replace('/', "\\")
        ))
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (s.contains('~') && Path::new(&s).exists()).then(|| s.replace('\\', "/"))
}

#[cfg(windows)]
fn short_or_skip(p: &Path) -> Option<String> {
    let s = short_of(p);
    if s.is_none() {
        skip("8.3 short names are turned off on this volume");
    }
    s
}

#[cfg(windows)]
#[test]
fn a_short_name_for_every_part_of_a_path_reads_the_same_file() {
    let e = Env::new();
    fs::create_dir_all(e.sp("Documents And Settings/Some Long Folder")).unwrap();
    fs::write(
        e.sp("Documents And Settings/Some Long Folder/a long file name.txt"),
        "content",
    )
    .unwrap();
    let Some(short) =
        short_or_skip(&e.sp("Documents And Settings/Some Long Folder/a long file name.txt"))
    else {
        return;
    };
    assert!(short.contains('~'));
    let p = e.plan("t", &[read("c1", &short)]);
    assert_eq!(p[0].verdict, Verdict::Allowed, "{short}: {}", p[0].reason);
    assert_eq!(
        p[0].effects[0].from.as_deref(),
        Some(
            e.p("Documents And Settings/Some Long Folder/a long file name.txt")
                .as_str()
        ),
        "the plan names the full path"
    );
    let o = e.ok1("t", "fs.read", json!({"path": short}));
    assert!(o.body.contains("content"));
}

#[cfg(windows)]
#[test]
fn a_folder_granted_by_its_short_name_is_the_folder_and_is_listed_in_full() {
    let e = Env::new();
    fs::create_dir_all(e.outside.join("Another Long Folder Name")).unwrap();
    fs::write(e.outside.join("Another Long Folder Name/f.txt"), "f").unwrap();
    let Some(short) = short_or_skip(&e.outside.join("Another Long Folder Name")) else {
        return;
    };
    let scope = e.node.add_scope(&short, Access::Read).unwrap();
    assert_eq!(scope.path, e.o("Another Long Folder Name"));
    // Granted once, whatever the spelling, and read-only through both.
    let again = e
        .node
        .add_scope(&e.o("Another Long Folder Name"), Access::Read)
        .unwrap();
    assert_eq!(again.path, scope.path);
    let listed: Vec<_> = e
        .node
        .scopes()
        .unwrap()
        .into_iter()
        .map(|s| s.path)
        .collect();
    assert_eq!(
        listed
            .iter()
            .filter(|p| p.ends_with("Another Long Folder Name"))
            .count(),
        1,
        "{listed:?}"
    );
    for path in [&short, &e.o("Another Long Folder Name")] {
        let p = e.plan("t", &[read("c1", &format!("{path}/f.txt"))]);
        assert_eq!(p[0].verdict, Verdict::Allowed, "{path}: {}", p[0].reason);
        let w = e.plan(
            "t",
            &[req(
                "c1",
                "fs.write",
                json!({"path": format!("{path}/new.txt"), "content": "x"}),
            )],
        );
        assert_eq!(w[0].verdict, Verdict::Blocked, "{path}: read only");
    }
    // Removing the grant by its short name removes it.
    assert!(e.node.remove_scope(&short).unwrap());
    let p = e.plan("t", &[read("c1", &e.o("Another Long Folder Name/f.txt"))]);
    assert_eq!(p[0].verdict, Verdict::Blocked);
}

#[cfg(windows)]
#[test]
fn the_short_name_of_the_data_folder_or_a_protected_folder_is_still_protected() {
    let e = Env::new();
    // Grant the folder that holds the data folder, then try to reach the
    // data folder and a protected folder through short names.
    fs::create_dir_all(e.outside.join(".ssh")).unwrap();
    fs::write(e.outside.join(".ssh/id_rsa"), "key").unwrap();
    fs::create_dir_all(e.outside.join("Credentials Backup Folder")).unwrap();
    fs::write(e.outside.join("Credentials Backup Folder/.env"), "A=1").unwrap();
    e.node
        .add_scope(&fwd(&e.base()), Access::ReadWrite)
        .unwrap();
    let data_file = e.data.join("journal.db");
    let Some(short_db) = short_or_skip(&data_file) else {
        return;
    };
    for path in [
        short_db.clone(),
        fwd(&data_file),
        // The data folder's short name, below a short base.
        format!("{}/journal.db", short_of(&e.data).unwrap()),
    ] {
        let p = e.plan("t", &[read("c1", &path)]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{path}");
        assert!(
            p[0].reason.contains("data folder"),
            "{path}: {}",
            p[0].reason
        );
    }
    if let Some(ssh) = short_of(&e.outside.join(".ssh")) {
        let p = e.plan("t", &[read("c1", &format!("{ssh}/id_rsa"))]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{ssh}");
    }
    let path = format!(
        "{}/.env",
        short_of(&e.outside.join("Credentials Backup Folder")).unwrap()
    );
    let p = e.plan("t", &[read("c1", &path)]);
    assert_eq!(p[0].verdict, Verdict::Blocked, "{path}");
    // Writes through the short names change nothing.
    let w = e.plan(
        "t",
        &[req(
            "c1",
            "fs.write",
            json!({"path": short_db, "content": "x", "overwrite": true}),
        )],
    );
    assert_eq!(w[0].verdict, Verdict::Blocked);
}

#[cfg(windows)]
#[test]
fn a_home_folder_given_by_its_short_name_expands_and_is_written_as_a_tilde() {
    let base = tempfile::Builder::new()
        .prefix("galamay-home-")
        .tempdir()
        .unwrap();
    let home = base.path().join("Home Folder With A Long Name");
    fs::create_dir_all(home.join("docs")).unwrap();
    fs::write(home.join("docs/a.txt"), "a").unwrap();
    let Some(short_home) = short_or_skip(&home) else {
        return;
    };
    let data = base.path().join("data");
    let opts = NodeOptions {
        home: Some(short_home.replace('/', "\\").into()),
        ..NodeOptions::default()
    };
    let (node, _) = galamay_node::Node::open_with(&data, opts).unwrap();
    node.add_scope("~/docs", Access::ReadWrite).unwrap();
    let scopes = node.scopes().unwrap();
    assert_eq!(scopes.len(), 1);
    let shown = &scopes[0].path;
    assert!(
        shown.ends_with("Home Folder With A Long Name/docs"),
        "{shown}"
    );
    let outcome = node
        .execute("t", &[read("c1", "~/docs/a.txt")], &[])
        .unwrap();
    assert_eq!(outcome[0].status, Status::Ok, "{}", outcome[0].body);
    // The text for the AI shows the home folder as a tilde, though the
    // option was a short name and the text holds the full one.
    let body = galamay_node::result_body_for_ai(
        "fs.list",
        true,
        &format!("{shown}/a.txt"),
        Path::new(&short_home.replace('/', "\\")),
    );
    assert_eq!(body, "~/docs/a.txt");
}

#[cfg(windows)]
#[test]
fn a_junction_that_leaves_the_granted_folder_is_blocked_by_every_spelling() {
    use std::os::windows::process::CommandExt;
    let e = Env::new();
    fs::write(e.outside.join("secret.txt"), "outside secret").unwrap();
    let link = e.sp("Junction To Somewhere Else");
    let made = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/c mklink /J \"{}\" \"{}\"",
            link.display(),
            e.outside.display()
        ))
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !made {
        skip("a junction could not be made here");
        return;
    }
    let mut spellings = vec![
        e.p("Junction To Somewhere Else/secret.txt"),
        e.p("junction to somewhere else/SECRET.TXT"),
        format!(
            r"\\?\{}",
            e.p("Junction To Somewhere Else/secret.txt")
                .replace('/', r"\")
        ),
        e.p("Junction To Somewhere Else/secret.txt:stream"),
        e.p("Junction To Somewhere Else/secret.txt."),
        e.p("Junction To Somewhere Else /secret.txt"),
    ];
    if let Some(short) = short_of(&link) {
        spellings.push(format!("{short}/secret.txt"));
    }
    for path in &spellings {
        let p = e.plan("t", &[read("c1", path)]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{path}: {}", p[0].reason);
        let o = e.run("t", &[read("c1", path)]);
        assert_ne!(o[0].status, Status::Ok, "{path}");
    }
    assert_eq!(
        fs::read_to_string(e.outside.join("secret.txt")).unwrap(),
        "outside secret"
    );
}

#[cfg(windows)]
#[test]
fn spellings_of_one_file_all_reach_it_and_a_stream_never_does() {
    let e = Env::new();
    fs::write(e.sp("file.txt"), "visible").unwrap();
    let inside = e.p("file.txt");
    let upper = inside.to_uppercase();
    let verbatim = format!(r"\\?\{}", inside.replace('/', r"\"));
    let back = inside.replace('/', r"\");
    for ok in [&inside, &upper, &verbatim, &back] {
        let p = e.plan("t", &[read("c1", ok)]);
        assert_eq!(p[0].verdict, Verdict::Allowed, "{ok}: {}", p[0].reason);
        assert_eq!(
            p[0].effects[0].from.as_deref(),
            Some(inside.as_str()),
            "{ok}"
        );
    }
    for bad in [
        format!("{inside}:stream"),
        format!("{inside}::$DATA"),
        format!("{inside}:stream:$DATA"),
        format!("{inside}."),
        format!("{inside} "),
        format!("{inside}. ."),
        format!("{}:stream", e.p("")),
        format!("{}::$INDEX_ALLOCATION", e.p("")),
    ] {
        for call in [
            read("c1", &bad),
            req(
                "c1",
                "fs.write",
                json!({"path": bad, "content": "x", "overwrite": true}),
            ),
            req("c1", "fs.delete", json!({"path": bad})),
        ] {
            let p = e.plan("t", std::slice::from_ref(&call));
            assert_eq!(p[0].verdict, Verdict::Blocked, "{bad}: {}", p[0].reason);
        }
    }
    assert_eq!(fs::read_to_string(e.sp("file.txt")).unwrap(), "visible");
}

#[test]
fn a_sensitive_file_is_protected_under_any_trailing_dot_space_or_stream_on_every_system() {
    let e = Env::new();
    fs::write(e.sp(".env"), "A=1").unwrap();
    for name in [".env", ".ENV", ".env.production", "id_rsa", ".npmrc"] {
        let p = e.plan("t", &[read("c1", &e.p(name))]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{name}");
    }
    for name in [
        ".env:x",
        ".env::$DATA",
        ".env ",
        ".env.",
        "id_rsa:s",
        ".npmrc. ",
    ] {
        let p = e.plan("t", &[read("c1", &e.p(name))]);
        assert_eq!(p[0].verdict, Verdict::Blocked, "{name}");
    }
}

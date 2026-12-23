//! `fs.read` of a tail or as hex, `fs.count`, `fs.hash` and `notebook.read`
//! of files that are not there, are locked, or are unusual.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Outcome, Status};
use serde_json::{Value, json};

fn run(e: &Env, tool: &str, args: Value) -> Outcome {
    e.run1("t", tool, args)
}

fn ok(e: &Env, tool: &str, args: Value) -> String {
    e.ok1("t", tool, args).body
}

#[test]
fn reading_or_counting_what_is_not_there_says_so_by_its_name() {
    let e = Env::new();
    let gone = e.p("gone.txt");
    for (tool, args) in [
        ("fs.read", json!({"path": gone, "tail": 3})),
        ("fs.read", json!({"path": gone, "hex": true})),
        ("fs.count", json!({"path": gone})),
        ("fs.hash", json!({"path": gone})),
        ("notebook.read", json!({"path": gone})),
    ] {
        let o = run(&e, tool, args.clone());
        assert_ne!(o.status, Status::Ok, "{tool}: {}", o.body);
        assert!(o.body.contains("gone.txt"), "{tool}: {}", o.body);
    }
}

#[test]
fn a_space_is_shown_as_a_space_in_hex() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "a b\n").unwrap();
    let out = ok(&e, "fs.read", json!({"path": e.p("a.txt"), "hex": true}));
    assert!(out.contains("61 20 62 0a"), "{out}");
    assert!(out.contains("|a b.|"), "{out}");
}

#[test]
fn a_file_too_large_to_count_the_words_of_gives_its_size_only() {
    let e = Env::new();
    fs::File::create(e.sp("big.txt"))
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    let out = ok(&e, "fs.count", json!({"path": e.p("big.txt")}));
    assert!(out.contains("67,108,865 bytes"), "{out}");
    assert!(!out.contains("words"), "{out}");
}

#[test]
fn types_with_the_same_number_of_files_are_named_in_order() {
    let e = Env::new();
    fs::create_dir(e.sp("top")).unwrap();
    for name in ["b.md", "a.rs", "LICENSE"] {
        fs::write(e.sp("top").join(name), "x").unwrap();
    }
    let out = ok(&e, "fs.count", json!({"path": e.p("top")}));
    let at = |part: &str| out.find(part).unwrap_or_else(|| panic!("{part}: {out}"));
    assert!(at("(no extension)") < at(".md"), "{out}");
    assert!(at(".md") < at(".rs"), "{out}");
}

#[cfg(windows)]
#[test]
fn a_count_says_that_a_folder_could_not_be_read() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::create_dir_all(e.sp("top/locked")).unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(e.sp("top/locked"))
        .unwrap();
    let out = ok(&e, "fs.count", json!({"path": e.p("top")}));
    drop(held);
    assert!(out.contains("could not be read"), "{out}");
}

/// A lock that another program holds on part of a file makes it opened but
/// not read.
#[cfg(windows)]
#[test]
fn a_file_locked_by_another_program_is_said_to_be_unreadable() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let e = Env::new();
    fs::write(e.sp("a.ipynb"), "held by another program\n").unwrap();
    let script = format!(
        "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock(0, 4); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
        e.sp("a.ipynb").to_string_lossy().replace('\'', "''")
    );
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let path = e.p("a.ipynb");
    let answers: Vec<(&str, Outcome)> = [
        ("fs.read", json!({"path": path, "tail": 3})),
        ("fs.read", json!({"path": path, "hex": true})),
        ("fs.hash", json!({"path": path})),
        ("notebook.read", json!({"path": path})),
    ]
    .into_iter()
    .map(|(tool, args)| (tool, run(&e, tool, args)))
    .collect();
    let counted = run(&e, "fs.count", json!({"path": path}));
    // Its input ends, so it ends by itself.
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(line.trim(), "held");
    for (tool, o) in answers {
        assert_ne!(o.status, Status::Ok, "{tool}: {}", o.body);
        assert!(o.body.contains("Could not read"), "{tool}: {}", o.body);
    }
    // The size is known without reading; nothing is said of the words.
    assert_eq!(counted.status, Status::Ok, "{}", counted.body);
    assert!(!counted.body.contains("words"), "{}", counted.body);
}

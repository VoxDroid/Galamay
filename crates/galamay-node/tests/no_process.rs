//! The node never starts another program: every check and change goes
//! through the filesystem API of the process itself.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push((p.display().to_string(), fs::read_to_string(&p).unwrap()));
        }
    }
}

#[test]
fn the_crate_never_starts_a_process() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    assert!(files.len() > 5, "no sources found under {}", src.display());
    // The node plans commands (`CommandPreview`) but never starts one: the
    // engine does.
    let forbidden = [
        "process::Command",
        "Command::new",
        "CommandExt",
        "process::Child",
        ".spawn(",
        "CreateProcess",
        "ShellExecute",
        "WinExec",
        "libc::exec",
        "libc::fork",
        "posix_spawn",
        "system(",
    ];
    for (name, text) in &files {
        for word in forbidden {
            assert!(!text.contains(word), "{name} contains `{word}`");
        }
    }
}

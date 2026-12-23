//! Moves across drives of folders that hold a link, or that get one while
//! they are moved.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Checkpoint, NodeOptions, Status};
use serde_json::json;

#[test]
fn a_folder_that_holds_a_link_is_not_carried_to_another_drive() {
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        ..NodeOptions::default()
    });
    fs::create_dir_all(e.sp("from")).unwrap();
    fs::write(e.sp("from/a.txt"), "a").unwrap();
    fs::write(e.outside.join("keep.txt"), "keep").unwrap();
    junction(&e.sp("from/way"), &e.outside);
    for (tool, args) in [
        ("fs.move", json!({"from": e.p("from"), "to": e.p("to")})),
        ("fs.delete", json!({"path": e.p("from")})),
    ] {
        let o = e.run1("t", tool, args);
        assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
        assert!(o.body.contains("contains a link"), "{tool}: {}", o.body);
        assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "a");
        assert!(!e.sp("to").exists(), "{tool}");
        assert_no_temps(&e.scope);
    }
    assert_eq!(
        fs::read_to_string(e.outside.join("keep.txt")).unwrap(),
        "keep"
    );
}

#[test]
fn a_move_that_cannot_be_taken_back_keeps_the_copy_and_says_so() {
    type Meddle = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;
    let meddle: Meddle = Arc::default();
    let slot = meddle.clone();
    let e = Env::with(NodeOptions {
        force_copy_moves: true,
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::Copied
                && let Some(act) = slot.lock().unwrap().take()
            {
                act();
            }
        })),
        ..NodeOptions::default()
    });
    fs::create_dir_all(e.sp("from/empty")).unwrap();
    fs::write(e.sp("from/a.txt"), "a").unwrap();
    let held: Arc<Mutex<Vec<fs::File>>> = Arc::default();
    let (h, src, elsewhere) = (held.clone(), e.sp("from"), e.outside.clone());
    *meddle.lock().unwrap() = Some(Box::new(move || {
        // One file cannot leave the old place, and a link took the place of a
        // folder there; putting back does not go through it.
        h.lock().unwrap().push(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0x1)
                .open(src.join("a.txt"))
                .unwrap(),
        );
        fs::remove_dir(src.join("empty")).unwrap();
        junction(&src.join("empty"), &elsewhere);
    }));
    let o = e.run1(
        "t",
        "fs.move",
        json!({"from": e.p("from"), "to": e.p("to")}),
    );
    held.lock().unwrap().clear();
    assert!(o.body.contains("partly at both places"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("from/a.txt")).unwrap(), "a");
    assert_eq!(fs::read_to_string(e.sp("to/a.txt")).unwrap(), "a");
}

//! A watch outside the granted folders, one change told after another to the
//! same path, and watches that end or are stopped around a look.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::*;

fn watches() -> (tempfile::TempDir, tempfile::TempDir, Watches) {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let node = Node::open(data.path()).unwrap().0;
    node.add_scope(&root.path().to_string_lossy(), galamay_node::Access::Read)
        .unwrap();
    (data, root, Watches::new(Arc::new(node)))
}

fn start(w: &Watches, path: &Path) -> Result<String, String> {
    let label = ChatLabel {
        chat: "chat1".into(),
        site: None,
        site_name: None,
        title: None,
        model: None,
    };
    w.start(
        Duration::ZERO,
        "chat1",
        &label,
        "t",
        &path.to_string_lossy(),
        false,
    )
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

#[test]
fn nothing_outside_the_granted_folders_is_watched() {
    let (_data, _root, w) = watches();
    let other = tempfile::tempdir().unwrap();
    assert!(start(&w, other.path()).is_err());
    assert!(w.list(secs(1)).is_empty());
}

#[test]
fn a_file_changed_twice_before_a_read_is_told_once() {
    let (_data, root, w) = watches();
    let file = root.path().join("a.txt");
    std::fs::write(&file, "1").unwrap();
    start(&w, root.path()).unwrap();
    std::fs::write(&file, "22").unwrap();
    w.poll(secs(2));
    std::fs::write(&file, "333").unwrap();
    w.poll(secs(4));
    let read = w.read(secs(5), "chat1", "w1").unwrap();
    assert_eq!(read.matches("a.txt").count(), 1, "{read}");
}

/// A watch that has ended but was not read yet is not looked at again: the
/// reason it ended for stays.
#[test]
fn an_ended_watch_is_not_looked_at_again() {
    let (_data, root, w) = watches();
    let folder = root.path().join("out");
    std::fs::create_dir(&folder).unwrap();
    start(&w, &folder).unwrap();
    w.poll(WATCH_IDLE_STOP);
    std::fs::write(folder.join("later.txt"), "x").unwrap();
    w.poll(WATCH_IDLE_STOP + secs(2));
    let read = w.read(WATCH_IDLE_STOP + secs(3), "chat1", "w1").unwrap();
    assert!(!read.contains("later.txt"), "{read}");
    assert!(read.contains("did not read it"), "{read}");
}

#[test]
fn a_watch_stopped_while_it_is_being_looked_at_stays_stopped() {
    let (_data, root, w) = watches();
    let folder = root.path().join("many");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..4000 {
        std::fs::File::create(folder.join(format!("f{i:05}"))).unwrap();
    }
    start(&w, &folder).unwrap();
    let looking = w.clone();
    let poll = std::thread::spawn(move || looking.poll(secs(2)));
    // The look has begun once the watch is marked as being looked at.
    while !poll.is_finished() && !w.lock().watches.iter().any(|x| x.busy) {
        std::thread::yield_now();
    }
    w.stop("chat1", "w1").unwrap();
    poll.join().unwrap();
    assert!(w.list(secs(3)).is_empty());
    assert!(w.read(secs(4), "chat1", "w1").is_err());
}

#[test]
fn a_folder_that_cannot_be_looked_at_is_not_watched() {
    let (_data, root, w) = watches();
    let real = std::fs::canonicalize(root.path()).unwrap();
    let _armed = galamay_node::fault::arm("watch.look", &real, 0, std::io::ErrorKind::Other);
    let why = start(&w, root.path()).unwrap_err();
    assert!(why.contains("watch.look"), "{why}");
    assert!(w.list(secs(1)).is_empty());
}

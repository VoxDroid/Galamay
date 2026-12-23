//! A task record with empty lines, one that cannot be read or written, and a
//! run long enough for the record to be rewritten.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;

use super::*;

fn run(s: &mut TaskStore, task: &str) -> Option<String> {
    s.record(task, 1, "g", TaskState::Running, None, None)
}

fn lines(dir: &Path) -> usize {
    fs::read_to_string(dir.join(TASKS_FILE))
        .unwrap()
        .lines()
        .count()
}

#[test]
fn empty_lines_in_the_record_are_no_damage() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join(TASKS_FILE), "\n  \n").unwrap();
    let (s, w) = TaskStore::open(d.path());
    assert!(w.is_empty(), "{w:?}");
    assert!(s.all().is_empty());
}

#[test]
fn a_record_that_cannot_be_read_or_written_is_said_once_and_tasks_go_on() {
    let d = tempfile::tempdir().unwrap();
    fs::create_dir(d.path().join(TASKS_FILE)).unwrap();
    let (mut s, w) = TaskStore::open(d.path());
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].contains("could not be read"), "{w:?}");
    assert!(w[1].contains("could not be written"), "{w:?}");
    assert_eq!(run(&mut s, "t1"), None, "said at the start already");
    s.close_open();
    assert_eq!(s.all()[0].state, TaskState::Stopped);
}

#[test]
fn a_long_run_rewrites_the_record_with_the_newest_tasks() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = TaskStore::open(d.path());
    for i in 0..=MAX_KEPT_TASKS * 2 {
        assert_eq!(run(&mut s, &format!("t{i:05}")), None);
    }
    assert_eq!(s.all().len(), MAX_KEPT_TASKS);
    assert_eq!(lines(d.path()), MAX_KEPT_TASKS);
    assert!(s.all().iter().all(|r| r.task != "t00000"));
    // What follows is appended to the new file.
    run(&mut s, "after");
    assert_eq!(lines(d.path()), MAX_KEPT_TASKS + 1);
}

#[test]
fn a_rewrite_that_fails_during_a_run_is_warned_of_once() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = TaskStore::open(d.path());
    fs::create_dir(d.path().join(TASKS_FILE).with_extension("jsonl.tmp")).unwrap();
    let mut warnings = Vec::new();
    for i in 0..=MAX_KEPT_TASKS * 3 + 2 {
        warnings.extend(run(&mut s, &format!("t{i:05}")));
    }
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("could not be written"), "{warnings:?}");
}

#[test]
fn an_append_that_fails_is_warned_of() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = TaskStore::open(d.path());
    s.file = Some(fs::File::open(d.path().join(TASKS_FILE)).unwrap());
    assert!(run(&mut s, "t1").is_some_and(|w| w.contains("could not be written")));
    assert_eq!(run(&mut s, "t2"), None);
}

#[test]
fn tasks_recorded_at_one_moment_are_ordered_by_their_ids() {
    let d = tempfile::tempdir().unwrap();
    let line = |task: &str| {
        format!(r#"{{"task":"{task}","tab":1,"goal":"g","state":"done","started_at":5,"at":5}}"#)
    };
    let text = format!("{}\n{}\n{}\n", line("b"), line("a"), line("c"));
    fs::write(d.path().join(TASKS_FILE), text).unwrap();
    let (mut s, w) = TaskStore::open(d.path());
    assert!(w.is_empty(), "{w:?}");
    let ids: Vec<String> = summaries(s.all(), Vec::new())
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, ["c", "b", "a"]);
    // The rewritten record holds them in the order of their ids.
    s.compact().unwrap();
    let text = fs::read_to_string(d.path().join(TASKS_FILE)).unwrap();
    let written: Vec<bool> = ["a", "b", "c"]
        .iter()
        .zip(text.lines())
        .map(|(id, l)| l.contains(&format!(r#""task":"{id}""#)))
        .collect();
    assert_eq!(written, [true; 3]);
}

#[test]
fn of_more_tasks_than_are_kept_recorded_at_one_moment_the_highest_ids_stay() {
    let d = tempfile::tempdir().unwrap();
    let text: String = (0..=MAX_KEPT_TASKS)
        .map(|i| {
            format!(
                r#"{{"task":"t{i:05}","tab":1,"goal":"g","state":"done","started_at":5,"at":5}}"#
            ) + "\n"
        })
        .collect();
    fs::write(d.path().join(TASKS_FILE), text).unwrap();
    let (s, _) = TaskStore::open(d.path());
    assert_eq!(s.all().len(), MAX_KEPT_TASKS);
    assert!(s.all().iter().all(|r| r.task != "t00000"));
}

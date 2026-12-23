//! The newest steps of all tasks, as connected programs ask for them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use serde_json::json;

#[test]
fn the_newest_steps_come_first_whichever_task_they_are_of() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "1").unwrap();
    for (task, call) in [("z", "first"), ("a", "second"), ("z", "third")] {
        e.run(task, &[req(call, "fs.read", json!({"path": e.p("a.txt")}))]);
        e.run(
            task,
            &[req(
                call,
                "fs.mkdir",
                json!({"path": e.p(&format!("dir-{call}"))}),
            )],
        );
    }
    let told: Vec<(String, String)> = e
        .node
        .newest_steps(2)
        .unwrap()
        .into_iter()
        .map(|(task, row)| (task, row.call_id))
        .collect();
    assert_eq!(
        told,
        [
            ("z".to_owned(), "third".to_owned()),
            ("a".to_owned(), "second".to_owned()),
        ]
    );
}

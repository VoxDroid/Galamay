//! `notebook.read` and `notebook.edit` (section 6): a Jupyter notebook as
//! cells, edited by cell, with the edit guard, one journal step and undo.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Kind, Status, Verdict};
use serde_json::json;

const NB: &str = r##"{
  "cells": [
    {
      "cell_type": "markdown",
      "id": "aaaa1111",
      "metadata": {"tags": ["intro"]},
      "source": ["# Title\n", "text"]
    },
    {
      "cell_type": "code",
      "execution_count": 4,
      "id": "bbbb2222",
      "metadata": {},
      "outputs": [
        {"name": "stdout", "output_type": "stream", "text": ["hello\n"]},
        {"data": {"image/png": "iVBORw0KGgo="}, "metadata": {}, "output_type": "display_data"}
      ],
      "source": ["print('hello')"]
    }
  ],
  "metadata": {"kernelspec": {"display_name": "Python 3", "language": "python", "name": "python3"}},
  "nbformat": 4,
  "nbformat_minor": 5
}
"##;

fn write_nb(e: &Env) {
    fs::write(e.sp("n.ipynb"), NB).unwrap();
}

#[test]
fn a_notebook_is_read_as_cells_with_outputs_summarised() {
    let e = Env::new();
    write_nb(&e);
    let o = e.ok1("t", "notebook.read", json!({"path": e.p("n.ipynb")}));
    assert!(o.body.contains("[0] markdown"), "{}", o.body);
    assert!(o.body.contains("[1] code (run 4)"), "{}", o.body);
    assert!(o.body.contains("| print('hello')"), "{}", o.body);
    assert!(o.body.contains("image/png"), "{}", o.body);
    assert!(
        !o.body.contains("iVBOR"),
        "images are never dumped: {}",
        o.body
    );
    let o = e.ok1(
        "t",
        "notebook.read",
        json!({"path": e.p("n.ipynb"), "cell": 0}),
    );
    assert!(
        o.body.contains("# Title") && !o.body.contains("print("),
        "{}",
        o.body
    );
    let o = e.run1(
        "t",
        "notebook.read",
        json!({"path": e.p("n.ipynb"), "cell": 9}),
    );
    assert_eq!(o.status, Status::Error, "{}", o.body);
    fs::write(e.sp("plain.txt"), "not json").unwrap();
    let o = e.run1("t", "notebook.read", json!({"path": e.p("plain.txt")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    let o = e.run1("t", "notebook.read", json!({"path": e.o("x.ipynb")}));
    assert_ne!(o.status, Status::Ok);
}

#[test]
fn editing_cells_keeps_the_rest_of_the_file_and_undo_restores_it() {
    let e = Env::new();
    write_nb(&e);
    let args = json!({"path": e.p("n.ipynb"), "edits": [
        {"op": "replace", "cell": 1, "source": "print('bye')\nx = 1"},
        {"op": "insert", "cell": 0, "type": "markdown", "source": "Top"}
    ]});
    let r = req("c", "notebook.edit", args);
    let p = e.plan("t", std::slice::from_ref(&r)).remove(0);
    assert_eq!(p.verdict, Verdict::NeedsApproval, "{}", p.reason);
    assert_eq!(p.kind, Some(Kind::Overwrite));
    assert!(p.content.is_some());
    assert_eq!(fs::read_to_string(e.sp("n.ipynb")).unwrap(), NB);
    let o = e.run("t", &[r]).remove(0);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let now = fs::read_to_string(e.sp("n.ipynb")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&now).unwrap();
    assert_eq!(v["nbformat"], 4);
    let cells = v["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 3);
    assert_eq!(cells[0]["source"], json!(["Top"]));
    assert_eq!(cells[1]["id"], "aaaa1111");
    assert_eq!(cells[2]["outputs"], json!([]), "outputs cleared");
    assert_eq!(cells[2]["execution_count"], json!(null));
    assert_eq!(cells[2]["source"], json!(["print('bye')\n", "x = 1"]));
    // The same indent and the unrelated fields stay.
    assert!(now.contains("\n  \"cells\": ["), "{now}");
    assert!(
        now.contains("\"kernelspec\": {\"display_name\": \"Python 3\""),
        "{now}"
    );
    assert!(now.contains("\"tags\": [\"intro\"]"), "{now}");
    let u = e.node.undo("t", Some(o.step.unwrap())).unwrap();
    assert!(u.failed.is_empty(), "{u:?}");
    assert_eq!(fs::read_to_string(e.sp("n.ipynb")).unwrap(), NB);
}

#[test]
fn a_bad_edit_changes_nothing_and_the_edit_guard_applies() {
    let e = Env::new();
    write_nb(&e);
    e.node
        .set_task_chat(
            "t",
            galamay_protocol::wire::ChatLabel {
                chat: "chat1".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let bad = json!({"path": e.p("n.ipynb"), "edits": [{"op": "delete", "cell": 7}]});
    let o = e.run1("t", "notebook.edit", bad);
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    let unknown = json!({"path": e.p("n.ipynb"), "edits": [{"op": "run", "cell": 1}]});
    let o = e.run1("t", "notebook.edit", unknown);
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("n.ipynb")).unwrap(), NB);
    e.ok1("t", "notebook.read", json!({"path": e.p("n.ipynb")}));
    let edited = fs::read_to_string(e.sp("n.ipynb"))
        .unwrap()
        .replace("hello", "hullo");
    fs::write(e.sp("n.ipynb"), &edited).unwrap();
    let good = json!({"path": e.p("n.ipynb"), "edits": [{"op": "delete", "cell": 0}]});
    let o = e.run1("t", "notebook.edit", good.clone());
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("changed after you last read"), "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("n.ipynb")).unwrap(), edited);
    e.ok1("t", "notebook.read", json!({"path": e.p("n.ipynb")}));
    e.ok1("t", "notebook.edit", good);
}

#[test]
fn the_edit_tool_refuses_a_file_that_is_not_a_notebook() {
    let e = Env::new();
    fs::write(e.sp("x.json"), "{\"a\": 1}").unwrap();
    let o = e.run1(
        "t",
        "notebook.edit",
        json!({"path": e.p("x.json"), "edits": [{"op": "delete", "cell": 0}]}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert_eq!(fs::read_to_string(e.sp("x.json")).unwrap(), "{\"a\": 1}");
}

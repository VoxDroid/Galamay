//! `notebook.read` and `notebook.edit` with every kind of cell and output,
//! at their limits, and with files that are not quite notebooks.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn notebook(minor: u64, cells: &Value) -> String {
    serde_json::to_string_pretty(&json!({
        "cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": minor
    }))
    .unwrap()
}

fn code(source: &str, outputs: &Value) -> Value {
    json!({"cell_type": "code", "execution_count": null, "metadata": {},
           "outputs": outputs, "source": source})
}

fn put(e: &Env, text: &str) {
    fs::write(e.sp("n.ipynb"), text).unwrap();
}

fn now(e: &Env) -> Value {
    serde_json::from_str(&fs::read_to_string(e.sp("n.ipynb")).unwrap()).unwrap()
}

fn read(e: &Env, args: Value) -> (Status, String) {
    let mut a = json!({"path": e.p("n.ipynb")});
    for (k, v) in args.as_object().unwrap() {
        a[k] = v.clone();
    }
    let o = e.run1("t", "notebook.read", a);
    (o.status, o.body)
}

fn shown(e: &Env, args: Value) -> String {
    let (status, body) = read(e, args);
    assert_eq!(status, Status::Ok, "{body}");
    body
}

fn edit(e: &Env, edits: Value) -> (Status, String) {
    let o = e.run1(
        "t",
        "notebook.edit",
        json!({"path": e.p("n.ipynb"), "edits": edits}),
    );
    (o.status, o.body)
}

/// The edit is refused with `words` and the file stays as it is.
fn refused(e: &Env, edits: Value, words: &str) {
    let before = fs::read(e.sp("n.ipynb")).unwrap();
    let p = e
        .plan(
            "t",
            &[req(
                "c",
                "notebook.edit",
                json!({"path": e.p("n.ipynb"), "edits": edits}),
            )],
        )
        .remove(0);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains(words), "{}", p.reason);
    assert_eq!(fs::read(e.sp("n.ipynb")).unwrap(), before);
}

#[test]
fn every_kind_of_cell_and_output_is_shown_in_short() {
    let e = Env::new();
    let many: String = (0..20).map(|i| format!("line {i}\n")).collect();
    let cells = json!([
        {"cell_type": "raw", "metadata": {}, "source": 5},
        code("boom()", &json!([
            {"output_type": "error", "ename": "ValueError", "evalue": "bad\u{202e}value"},
            {"output_type": "stream", "name": "stdout", "text": many},
            {"output_type": "stream", "text": "x".repeat(1_000)},
            {"output_type": "execute_result"},
            {"output_type": "display_data", "data": {}},
            {"output_type": "execute_result", "data": {
                "text/plain": ["42"],
                "text/html": ["<b>", "</b>"],
                "image/svg+xml": "<svg/>",
                "application/json": {"a": 1}
            }},
            {"output_type": "something_new"},
            {}
        ])),
    ]);
    put(&e, &notebook(5, &cells));
    let body = shown(&e, json!({}));
    for words in [
        "[0] raw",
        "[1] code (not run)",
        "out error ValueError: bad",
        "out stream stdout, 20 lines",
        "> … 12 more lines",
        "out stream ?, 1 lines",
        "out execute_result, no data",
        "out display_data, no data",
        "out execute_result, 1 lines",
        "> 42",
        "out execute_result text/html (7 bytes, not shown)",
        "out execute_result image/svg+xml (6 bytes, not shown)",
        "out execute_result application/json (0 bytes, not shown)",
        "out something_new",
        "out ?",
    ] {
        assert!(body.contains(words), "{words}\n{body}");
    }
    assert!(!body.contains('\u{202e}'), "{body}");
    assert!(!body.contains(&"x".repeat(301)), "{body}");
    assert!(!body.contains("<svg"), "{body}");
}

#[test]
fn long_cells_are_cut_and_one_cell_can_be_asked_for() {
    let e = Env::new();
    let source: String = (0..80).map(|i| format!("s{i}\n")).collect();
    let wide: String = (0..30).map(|_| format!("{}\n", "w".repeat(600))).collect();
    let cells = json!([code(&source, &json!([])), code(&wide, &json!([]))]);
    put(&e, &notebook(5, &cells));
    let body = shown(&e, json!({}));
    assert!(body.contains("| s59\n| … 20 more lines"), "{body}");
    assert!(body.contains("\"offset\": 1"), "{body}");
    let body = shown(&e, json!({"cell": 0}));
    assert!(body.contains("| s79"), "{body}");
    // A cell larger than a whole result is cut, and says so.
    let body = shown(&e, json!({"cell": 1}));
    assert!(body.contains("does not fit in one result"), "{body}");
    let body = shown(&e, json!({"offset": 1}));
    assert!(body.contains("ask for one cell"), "{body}");
    assert!(body.chars().count() <= 8_000, "{}", body.len());
    let (status, body) = read(&e, json!({"cell": 2}));
    assert_ne!(status, Status::Ok, "{body}");
    assert!(body.contains("cells go from 0 to 1"), "{body}");
    let (status, body) = read(&e, json!({"offset": 2}));
    assert_ne!(status, Status::Ok, "{body}");
    assert!(body.contains("offsets go from 0 to 1"), "{body}");
    put(&e, &notebook(5, &json!([])));
    assert!(shown(&e, json!({})).contains("It has no cells."));
}

#[test]
fn a_file_that_is_not_quite_a_notebook_is_neither_read_nor_edited() {
    let e = Env::new();
    for (text, words) in [
        ("not json", "not valid JSON"),
        ("[1]", "not a JSON object"),
        ("{\"cells\": []}", "no `nbformat`"),
        ("{\"nbformat\": 3, \"cells\": []}", "nbformat 3"),
        ("{\"nbformat\": 4}", "no `cells`"),
        ("{\"nbformat\": 4, \"cells\": {}}", "not a list"),
    ] {
        put(&e, text);
        let (status, body) = read(&e, json!({}));
        assert_ne!(status, Status::Ok, "{text}: {body}");
        assert!(body.contains(words), "{text}: {body}");
    }
    put(&e, "{\"nbformat\": 4, \"cells\": [1]}");
    refused(
        &e,
        json!([{"op": "delete", "cell": 0}]),
        "A cell is not an object",
    );
}

#[test]
fn an_edit_that_is_not_well_formed_is_refused_with_what_is_wrong() {
    let e = Env::new();
    put(&e, &notebook(5, &json!([code("a", &json!([]))])));
    for (edits, words) in [
        (json!([1]), "must be a list of 1 to 20 objects"),
        (json!([{"cell": 0}]), "needs `op`"),
        (
            json!([{"op": "insert", "source": 1}]),
            "`source` must be text",
        ),
        (json!([{"op": "insert", "type": 1}]), "`type` must be text"),
        (
            json!([{"op": "insert", "type": "python"}]),
            "`type` must be code, markdown or raw",
        ),
        (json!([{"op": "type", "cell": 0}]), "needs `type`"),
        (json!([{"op": "insert", "cell": 9}]), "the place is 0 to 1"),
        (
            json!([{"op": "delete", "cell": 1}]),
            "there is no cell 1 to delete",
        ),
        (
            json!([{"op": "move", "cell": 1, "to": 0}]),
            "there is no cell 1 to move",
        ),
        (
            json!([{"op": "move", "cell": 0, "to": 1}]),
            "the places are 0 to 0",
        ),
        (
            json!([{"op": "type", "cell": 1, "type": "raw"}]),
            "there is no cell 1 to change",
        ),
        (
            json!([{"op": "replace", "cell": 1, "source": ""}]),
            "there is no cell 1 to replace",
        ),
        (
            json!([{"op": "type", "cell": 0, "type": "code"}]),
            "change nothing",
        ),
    ] {
        refused(&e, edits, words);
    }
}

#[test]
fn an_edit_past_a_limit_of_size_or_cells_is_refused() {
    let e = Env::new();
    let six = "y".repeat(6 * 1024 * 1024);
    put(&e, &notebook(5, &json!([code(&six, &json!([]))])));
    refused(
        &e,
        json!([{"op": "insert", "source": six}, {"op": "insert", "source": six}]),
        "too large",
    );
    refused(
        &e,
        json!([{"op": "insert", "source": six}]),
        "would grow past",
    );
    let cell = json!({"cell_type": "raw", "metadata": {}, "source": ""});
    put(&e, &notebook(4, &Value::Array(vec![cell.clone(); 5_000])));
    refused(
        &e,
        json!([{"op": "insert"}]),
        "would have more than 5,000 cells",
    );
    put(&e, &notebook(4, &Value::Array(vec![cell; 5_001])));
    refused(
        &e,
        json!([{"op": "delete", "cell": 0}]),
        "more than Galamay edits",
    );
}

#[test]
fn cells_change_type_and_every_cell_can_be_removed() {
    let e = Env::new();
    let cells = json!([
        {"cell_type": "markdown", "attachments": {"a.png": {}}, "metadata": {}, "source": "one"},
        code("two", &json!([{"output_type": "stream", "name": "stdout", "text": "out"}])),
    ]);
    // Before nbformat 4.5 a new cell gets no id.
    put(&e, &notebook(4, &cells));
    let (status, body) = edit(
        &e,
        json!([
            {"op": "type", "cell": 0, "type": "code"},
            {"op": "type", "cell": 1, "type": "raw"},
            {"op": "replace", "cell": 1, "source": "a\nb"},
            {"op": "insert", "type": "markdown", "source": "end"}
        ]),
    );
    assert_eq!(status, Status::Ok, "{body}");
    let v = now(&e);
    let c = v["cells"].as_array().unwrap();
    assert_eq!(c[0]["cell_type"], "code");
    assert_eq!(c[0]["outputs"], json!([]));
    assert!(c[0].get("attachments").is_none());
    assert_eq!(c[1]["cell_type"], "raw");
    assert!(c[1].get("outputs").is_none() && c[1].get("execution_count").is_none());
    // The source stays a single text where it was one.
    assert_eq!(c[1]["source"], "a\nb");
    assert!(c[2].get("id").is_none());
    let (status, body) = edit(
        &e,
        json!([{"op": "delete", "cell": 0}, {"op": "delete", "cell": 0}, {"op": "delete", "cell": 0}]),
    );
    assert_eq!(status, Status::Ok, "{body}");
    assert_eq!(now(&e)["cells"], json!([]));
    assert!(
        fs::read_to_string(e.sp("n.ipynb"))
            .unwrap()
            .contains("\"cells\": [],")
    );
}

#[test]
fn a_compact_notebook_stays_compact() {
    let e = Env::new();
    put(
        &e,
        r#"{"cells":[],"metadata":{},"nbformat":4,"nbformat_minor":5}"#,
    );
    let (status, body) = edit(&e, json!([{"op": "insert", "source": "a\nb"}]));
    assert_eq!(status, Status::Ok, "{body}");
    let text = fs::read_to_string(e.sp("n.ipynb")).unwrap();
    assert!(!text.contains('\n'), "{text}");
    assert_eq!(now(&e)["cells"][0]["source"], json!(["a\n", "b"]));
}

#[test]
fn a_new_cell_never_takes_the_id_of_another() {
    let e = Env::new();
    // The id the new cell would get first is already taken: place 1, one
    // cell, a source of one byte.
    let taken: String = Sha256::digest(b"1:1:1:0")
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    let cells = json!([{"cell_type": "raw", "id": taken, "metadata": {}, "source": ""}]);
    put(&e, &notebook(5, &cells));
    let (status, body) = edit(&e, json!([{"op": "insert", "source": "z"}]));
    assert_eq!(status, Status::Ok, "{body}");
    let v = now(&e);
    let new = v["cells"][1]["id"].as_str().unwrap();
    assert_eq!(new.len(), 8);
    assert_ne!(new, taken);
}

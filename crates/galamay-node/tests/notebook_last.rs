//! `notebook.read` and `notebook.edit` with edits that leave out a cell, and
//! with files that are odd in ways only a damaged or hand-made file is.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Planned, Status, Verdict};
use serde_json::{Value, json};

const ONE_CELL: &str = r#"{"cells":[{"cell_type":"raw","metadata":{},"source":"a"}],"metadata":{},"nbformat":4,"nbformat_minor":4}"#;

fn put(e: &Env, text: &str) {
    fs::write(e.sp("n.ipynb"), text).unwrap();
}

fn plan(e: &Env, edits: Value) -> Planned {
    e.plan(
        "t",
        &[req(
            "c",
            "notebook.edit",
            json!({"path": e.p("n.ipynb"), "edits": edits}),
        )],
    )
    .remove(0)
}

/// The edit is refused with `words` and the file stays as it is.
fn refused(e: &Env, edits: Value, words: &str) {
    let before = fs::read(e.sp("n.ipynb")).unwrap();
    let p = plan(e, edits);
    assert_eq!(p.verdict, Verdict::Blocked, "{}", p.summary);
    assert!(p.reason.contains(words), "{}", p.reason);
    assert_eq!(fs::read(e.sp("n.ipynb")).unwrap(), before);
}

fn read(e: &Env) -> (Status, String) {
    let o = e.run1("t", "notebook.read", json!({"path": e.p("n.ipynb")}));
    (o.status, o.body)
}

#[test]
fn a_new_cell_whose_source_is_no_text_is_refused() {
    let e = Env::new();
    fs::write(
        e.sp("a.ipynb"),
        "{\"cells\": [], \"metadata\": {}, \"nbformat\": 4, \"nbformat_minor\": 5}",
    )
    .unwrap();
    let o = e.run1(
        "t",
        "notebook.edit",
        json!({"path": e.p("a.ipynb"), "edits": [{"op": "insert", "type": "code", "source": 5}]}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("`source` must be text"), "{}", o.body);
    let o = e.run1(
        "t",
        "notebook.edit",
        json!({"path": e.p("a.ipynb"), "edits": [{"op": "replace", "cell": 0, "source": 5}]}),
    );
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("`source` must be text"), "{}", o.body);
}

#[test]
fn an_edit_that_names_no_cell_says_which_number_it_needs() {
    let e = Env::new();
    put(&e, ONE_CELL);
    for (edit, words) in [
        (
            json!({"op": "replace", "source": "b"}),
            "(op replace) needs `cell`",
        ),
        (
            json!({"op": "insert", "cell": "first"}),
            "(op insert) needs `cell`",
        ),
        (json!({"op": "delete"}), "(op delete) needs `cell`"),
        (json!({"op": "move", "to": 0}), "(op move) needs `cell`"),
        (json!({"op": "move", "cell": 0}), "(op move) needs `to`"),
        (
            json!({"op": "type", "type": "code"}),
            "(op type) needs `cell`",
        ),
    ] {
        refused(&e, json!([edit]), words);
    }
}

#[test]
fn a_source_over_ten_mebibytes_is_said_to_be_too_large() {
    let e = Env::new();
    put(&e, ONE_CELL);
    let big = "y".repeat(10 * 1024 * 1024 + 1);
    refused(&e, json!([{"op": "insert", "source": big}]), "too large");
}

#[test]
fn a_file_that_breaks_off_in_the_middle_is_not_edited() {
    let e = Env::new();
    for text in [
        r#"{"nbformat": 4, "cells": }"#,
        r#"{4: 1}"#,
        r#"{"nbformat": 4, "cells": [], "#,
    ] {
        put(&e, text);
        refused(&e, json!([{"op": "insert"}]), "not a JSON object");
    }
}

#[test]
fn a_notebook_nested_too_deeply_is_not_rewritten() {
    let e = Env::new();
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    put(
        &e,
        &format!(
            r#"{{"cells":[{{"cell_type":"raw","metadata":{{"x":{deep}}},"source":""}}],"metadata":{{}},"nbformat":4,"nbformat_minor":4}}"#
        ),
    );
    refused(
        &e,
        json!([{"op": "insert", "source": "new"}]),
        "Nothing was changed",
    );
    let (status, body) = read(&e);
    assert_ne!(status, Status::Ok, "{body}");
}

#[test]
fn a_second_list_of_cells_that_is_no_list_stops_the_reading() {
    let e = Env::new();
    put(&e, r#"{"nbformat": 4, "cells": [], "cells": 5}"#);
    let (status, body) = read(&e);
    assert_ne!(status, Status::Ok, "{body}");
    assert!(body.contains("is not a list"), "{body}");
}

#[test]
fn an_output_of_another_kind_than_text_or_picture_is_named_with_its_size() {
    let e = Env::new();
    put(
        &e,
        &json!({"nbformat": 4, "metadata": {}, "cells": [{
            "cell_type": "code", "metadata": {}, "source": "x",
            "outputs": [{"output_type": "display_data", "data": {
                "text/latex": "x^2",
                "image/png": "QUJDREVG\n"
            }}]
        }]})
        .to_string(),
    );
    let (status, body) = read(&e);
    assert_eq!(status, Status::Ok, "{body}");
    assert!(
        body.contains("out display_data text/latex (3 bytes, not shown)"),
        "{body}"
    );
    // A picture written in base64 is said to have the size of the picture.
    assert!(
        body.contains("out display_data image/png (6 bytes, not shown)"),
        "{body}"
    );
    assert!(!body.contains("QUJD"), "{body}");
}

#[test]
fn what_is_replaced_is_what_was_read_also_with_a_key_written_twice() {
    let e = Env::new();
    put(
        &e,
        r#"{"cells":[{"cell_type":"raw","metadata":{},"source":"first","source":"second"}],"metadata":{},"nbformat":4,"nbformat_minor":4}"#,
    );
    assert!(read(&e).1.contains("| second"));
    let o = e.run1(
        "t",
        "notebook.edit",
        json!({"path": e.p("n.ipynb"), "edits": [{"op": "replace", "cell": 0, "source": "new"}]}),
    );
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    let body = read(&e).1;
    assert!(body.contains("| new"), "{body}");
}

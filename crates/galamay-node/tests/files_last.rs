//! `fs.read` and `fs.attach` when the file cannot be read, when a PDF takes
//! too long, and when the journal cannot note that the task has read a file.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::ErrorKind;

use common::*;
use galamay_node::{Node, Status, fault};
use rusqlite::Connection;
use serde_json::json;

/// A PDF object `num`.
fn define(data: &mut Vec<u8>, num: u32, body: &str) {
    data.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
}

/// A PDF of two pages, the first of which shows `text`.
fn two_pages(text: &str) -> Vec<u8> {
    let mut data = b"%PDF-1.5\n".to_vec();
    define(&mut data, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    define(&mut data, 2, "<< /Kids [3 0 R 6 0 R] >>");
    define(
        &mut data,
        3,
        "<< /Type /Page /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    );
    let show = format!("BT /F1 12 Tf ({text}) Tj ET");
    define(
        &mut data,
        4,
        &format!("<< /Length {} >>\nstream\n{show}\nendstream", show.len()),
    );
    define(
        &mut data,
        5,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    define(&mut data, 6, "<< /Type /Page >>");
    data.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
    data
}

#[test]
fn a_file_another_program_holds_locked_is_reported_as_unreadable() {
    let e = Env::new();
    fs::write(e.sp("held.bin"), [1u8; 100]).unwrap();
    let held = fs::File::options()
        .read(true)
        .write(true)
        .open(e.sp("held.bin"))
        .unwrap();
    held.lock().unwrap();
    for tool in ["fs.attach", "fs.read"] {
        let o = e.run1("t", tool, json!({"path": e.p("held.bin")}));
        if cfg!(windows) {
            assert_eq!(o.status, Status::Error, "{tool}: {}", o.body);
            assert!(o.body.contains("Could not read"), "{tool}: {}", o.body);
            assert!(e.node.take_files("c1").is_empty(), "{tool}");
        }
    }
}

/// Nothing is attached of a file another program does not let be opened.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_opened_is_not_attached() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    fs::write(e.sp("held.txt"), "x").unwrap();
    let _held = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(e.sp("held.txt"))
        .unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("held.txt")}));
    assert_eq!(o.status, Status::Error, "{}", o.body);
    assert!(o.body.contains("Could not read"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
}

/// The index says that a file is encrypted, from an object and from a trailer.
/// Out of time it reads neither, so this says why it stopped; a loop of the
/// index that did not look at the time would find the file encrypted.
#[test]
fn a_pdf_that_takes_too_long_to_index_is_given_up() {
    let e = Env::new();
    let mut object = two_pages("never read");
    define(&mut object, 9, "<< /Type /XRef /Encrypt 8 0 R >>");
    let mut trailer = two_pages("never read");
    trailer.extend_from_slice(b"trailer << /Encrypt 8 0 R >>\n");
    fs::write(e.sp("object.pdf"), object).unwrap();
    fs::write(e.sp("trailer.pdf"), trailer).unwrap();
    let folder = fs::canonicalize(e.base()).unwrap();
    for name in ["object.pdf", "trailer.pdf"] {
        let read = || e.run1("t", "fs.read", json!({"path": e.p(name)}));
        {
            let late = fault::arm("pdf.late", &folder, 0, ErrorKind::TimedOut);
            let o = read();
            assert_eq!(o.status, Status::Error, "{}", o.body);
            assert!(o.body.contains("takes too long"), "{name}: {}", o.body);
            assert!(late.fired() > 0);
        }
        let o = read();
        assert!(o.body.contains("encrypted"), "{name}: {}", o.body);
    }
}

#[test]
fn a_pdf_stopped_by_the_time_limit_says_so_with_and_without_text() {
    let e = Env::new();
    fs::write(e.sp("blank.pdf"), two_pages("")).unwrap();
    fs::write(e.sp("first.pdf"), two_pages("hello")).unwrap();
    // The first page is read, and the time runs out before the second.
    let folder = fs::canonicalize(e.base()).unwrap();
    let read = |name: &str| {
        let _late = fault::arm("pdf.page", &folder, 1, ErrorKind::TimedOut);
        e.ok1("t", "fs.read", json!({"path": e.p(name)})).body
    };
    let body = read("blank.pdf");
    assert!(
        body.contains("No text was found in the pages read so far"),
        "{body}"
    );
    assert!(
        body.contains("Reading stopped early: reading took too long"),
        "{body}"
    );

    let body = read("first.pdf");
    assert!(body.contains("hello"), "{body}");
    assert!(
        body.contains("Reading stopped early: reading took too long"),
        "{body}"
    );
    // What the limit cut off is not offered as more to read.
    assert!(!body.contains("More remains"), "{body}");
}

/// Nothing a task read is handed on when the journal cannot note that the
/// task has read it.
#[test]
fn a_read_that_cannot_be_noted_returns_nothing_of_the_file() {
    let e = Env::new();
    let png = [
        &b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR"[..],
        &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0],
        &[0x90, 0x77, 0x53, 0xde],
        &b"\x00\x00\x00\x00IEND\xae\x42\x60\x82"[..],
    ]
    .concat();
    let blank = b"%PDF-1.5\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Kids [3 0 R] >>\nendobj\n3 0 obj\n<< /Type /Page >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n";
    fs::write(e.sp("dot.png"), png).unwrap();
    fs::write(e.sp("blank.pdf"), blank).unwrap();
    fs::write(e.sp("note.txt"), "secret words").unwrap();
    let text = b"%PDF-1.5\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Kids [3 0 R] >>\nendobj\n3 0 obj\n<< /Type /Page /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n4 0 obj\n<< /Length 30 >>\nstream\nBT /F1 12 Tf (secret) Tj ET\nendstream\nendobj\n5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n";
    fs::write(e.sp("text.pdf"), text).unwrap();
    let read = e.ok1("first", "fs.read", json!({"path": e.p("text.pdf")}));
    assert!(read.body.contains("secret"), "{}", read.body);
    let body = e.ok1("first", "fs.read", json!({"path": e.p("blank.pdf")}));
    assert!(body.body.contains("no text"), "{}", body.body);

    let Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    } = e;
    drop(node);
    Connection::open(data.join("journal.db"))
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON tasks
             BEGIN SELECT RAISE(ABORT,'the disk is full'); END;",
        )
        .unwrap();
    let (node, _) = Node::open_with(&data, opts.clone()).unwrap();
    let e = Env {
        node,
        data,
        scope,
        outside,
        home,
        opts,
        tmp,
        far_tmp,
    };
    for (tool, name) in [
        ("fs.read", "dot.png"),
        ("fs.read", "blank.pdf"),
        ("fs.read", "text.pdf"),
        ("fs.attach", "note.txt"),
    ] {
        let o = e.run1("t", tool, json!({"path": e.p(name)}));
        assert_eq!(o.status, Status::Error, "{tool} {name}: {}", o.body);
        assert!(!o.body.contains("secret"), "{}", o.body);
        assert!(e.node.take_files("c1").is_empty(), "{tool} {name}");
    }
}

/// A PDF of which a page is packed in a way that cannot be read says so.
#[test]
fn a_pdf_read_in_part_says_that_text_may_be_missing() {
    let e = Env::new();
    let mut data = b"%PDF-1.5\n".to_vec();
    define(&mut data, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    define(&mut data, 2, "<< /Kids [3 0 R 6 0 R] >>");
    define(
        &mut data,
        3,
        "<< /Type /Page /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    );
    let show = "BT /F1 12 Tf (first page) Tj ET";
    define(
        &mut data,
        4,
        &format!("<< /Length {} >>\nstream\n{show}\nendstream", show.len()),
    );
    define(
        &mut data,
        5,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );
    define(&mut data, 6, "<< /Type /Page /Contents 7 0 R >>");
    define(
        &mut data,
        7,
        "<< /Length 4 /Filter /NoSuchDecode >>\nstream\nabcd\nendstream",
    );
    data.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n");
    fs::write(e.sp("part.pdf"), data).unwrap();
    let body = e.ok1("t", "fs.read", json!({"path": e.p("part.pdf")})).body;
    assert!(body.contains("first page"), "{body}");
    assert!(body.contains("Text may be missing"), "{body}");
    assert!(!body.contains("the end of the text"), "{body}");
}

/// Only a short, plain extension is carried over to an attached file.
#[test]
fn a_long_extension_is_not_given_to_the_attached_file() {
    let e = Env::new();
    for (name, ext) in [("a.abc", Some("abc")), ("a.muchtoolongtobeone", None)] {
        fs::write(e.sp(name), "plain").unwrap();
        e.ok1("t", "fs.attach", json!({"path": e.p(name)}));
        let files = e.node.take_files("c1");
        assert_eq!(files[0].ext.as_deref(), ext, "{name}");
    }
}

#[test]
fn a_read_from_the_very_end_of_a_pdfs_text_gives_nothing_more() {
    let e = Env::new();
    fs::write(e.sp("a.pdf"), two_pages("some words")).unwrap();
    let whole = e.ok1("t", "fs.read", json!({"path": e.p("a.pdf")})).body;
    let total: usize = whole
        .split(" of its text (")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .unwrap()
        .parse()
        .unwrap();
    let end = e
        .ok1(
            "t",
            "fs.read",
            json!({"path": e.p("a.pdf"), "offset": total}),
        )
        .body;
    assert!(
        end.contains(&format!("This is bytes {total} to {total} of its text")),
        "{end}"
    );
    assert!(end.ends_with("the end of the text.\n"), "{end}");
}

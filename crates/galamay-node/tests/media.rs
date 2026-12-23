//! `fs.read` of images and PDFs, and `fs.attach` (section 6). What a file is
//! comes from its content; a file outside the granted folders behaves as for
//! any other read.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::*;
use galamay_node::{Status, Verdict};
use serde_json::json;

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut d = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    d.extend_from_slice(&13u32.to_be_bytes());
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&w.to_be_bytes());
    d.extend_from_slice(&h.to_be_bytes());
    d.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    d.extend_from_slice(&0u32.to_be_bytes());
    d.extend_from_slice(b"IEND");
    d.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
    d
}

/// A PDF with one line of text per page.
fn pdf(texts: &[String]) -> Vec<u8> {
    let n = texts.len();
    let mut out = b"%PDF-1.4\n".to_vec();
    out.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let kids: String = (0..n).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
    out.extend_from_slice(
        format!("2 0 obj\n<< /Type /Pages /Kids [{kids}] /Count {n} /Resources << /Font << /F1 3 0 R >> >> >>\nendobj\n").as_bytes(),
    );
    out.extend_from_slice(
        b"3 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
    );
    for (i, t) in texts.iter().enumerate() {
        let page = 4 + i * 2;
        let content = if t.is_empty() {
            "q 10 0 0 10 0 0 cm Q".to_string()
        } else {
            format!("BT /F1 12 Tf 72 700 Td ({t}) Tj ET")
        };
        out.extend_from_slice(
            format!(
                "{page} 0 obj\n<< /Type /Page /Parent 2 0 R /Contents {} 0 R >>\nendobj\n",
                page + 1
            )
            .as_bytes(),
        );
        out.extend_from_slice(
            format!(
                "{} 0 obj\n<< /Length {} >>\nstream\n{content}\nendstream\nendobj\n",
                page + 1,
                content.len()
            )
            .as_bytes(),
        );
    }
    out.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\n%%EOF\n");
    out
}

#[test]
fn an_image_is_described_and_handed_over_as_a_file() {
    let e = Env::new();
    fs::write(e.sp("shot.png"), png(640, 480)).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("shot.png")}));
    assert!(
        o.body.contains("is a PNG image: 640 x 480 pixels"),
        "{}",
        o.body
    );
    let files = e.node.take_files("c1");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].mime, "image/png");
    assert_eq!(files[0].stem, "shot");
    assert_eq!(files[0].bytes, png(640, 480));
    // Once only.
    assert!(e.node.take_files("c1").is_empty());
}

#[test]
fn the_type_comes_from_the_content_not_the_name() {
    let e = Env::new();
    // A PNG named as text is still an image.
    fs::write(e.sp("notes.txt"), png(2, 3)).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("notes.txt")}));
    assert!(
        o.body.contains("is a PNG image: 2 x 3 pixels"),
        "{}",
        o.body
    );
    assert_eq!(e.node.take_files("c1")[0].mime, "image/png");
    // Text named as a PNG is text.
    fs::write(e.sp("fake.png"), "just words\n").unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("fake.png")}));
    assert!(o.body.contains("just words"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
    // A PDF named as an image is read as a PDF.
    fs::write(e.sp("page.jpg"), pdf(&["Only page".into()])).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("page.jpg")}));
    assert!(o.body.contains("is a PDF of 1 page"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
    // SVG stays text.
    fs::write(
        e.sp("logo.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",
    )
    .unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("logo.svg")}));
    assert!(o.body.contains("<svg"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
}

#[test]
fn a_cut_off_a_huge_or_a_too_large_image_is_refused_and_nothing_is_handed_over() {
    let e = Env::new();
    let whole = png(100, 100);
    fs::write(e.sp("cut.png"), &whole[..whole.len() - 6]).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("cut.png")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("ends too early"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());

    // A tiny file whose header claims a size that would take gigabytes to decode.
    fs::write(e.sp("bomb.png"), png(65_000, 65_000)).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("bomb.png")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("not read"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());

    // Bigger than an attachment may be: described from its start, not read.
    let mut big = png(800, 600);
    big.resize(11 * 1024 * 1024, 0);
    fs::write(e.sp("big.png"), &big).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("big.png")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("800 x 600 pixels"), "{}", o.body);
    assert!(o.body.contains("at most 10.0 MB"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());

    // An offset means nothing for an image.
    fs::write(e.sp("ok.png"), png(4, 4)).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("ok.png"), "offset": 10}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("no byte offsets"), "{}", o.body);
    let o = e.run1("t", "fs.read", json!({"path": e.p("ok.png"), "line": 1}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("has no lines"), "{}", o.body);
}

#[test]
fn an_image_outside_the_granted_folders_is_blocked_like_any_read() {
    let e = Env::new();
    fs::write(e.outside.join("o.png"), png(5, 5)).unwrap();
    let p = e.plan("t", &[read("c1", &e.o("o.png"))]);
    assert_eq!(p[0].verdict, Verdict::Blocked);
    let o = e.run1("t", "fs.read", json!({"path": e.o("o.png")}));
    assert_ne!(o.status, Status::Ok);
    assert!(e.node.take_files("c1").is_empty());
    // And fs.attach.
    let p = e.plan(
        "t",
        &[req("c2", "fs.attach", json!({"path": e.o("o.png")}))],
    );
    assert_eq!(p[0].verdict, Verdict::Blocked);
    let o = e.run1("t", "fs.attach", json!({"path": e.o("o.png")}));
    assert_ne!(o.status, Status::Ok);
    assert!(e.node.take_files("c1").is_empty());
}

#[test]
fn a_pdf_gives_its_text_by_page_with_numbers() {
    let e = Env::new();
    fs::write(
        e.sp("doc.pdf"),
        pdf(&["First page text".into(), "Second page text".into()]),
    )
    .unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("doc.pdf")}));
    assert!(o.body.contains("is a PDF of 2 pages"), "{}", o.body);
    assert!(
        o.body.contains("--- page 1 ---\nFirst page text"),
        "{}",
        o.body
    );
    assert!(
        o.body.contains("--- page 2 ---\nSecond page text"),
        "{}",
        o.body
    );
    assert!(o.body.contains("the end of the text"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
}

#[test]
fn a_long_pdf_pages_by_offset_like_a_long_text() {
    let e = Env::new();
    let pages: Vec<String> = (1..=300)
        .map(|i| format!("Line of page {i} {}", "x".repeat(60)))
        .collect();
    fs::write(e.sp("long.pdf"), pdf(&pages)).unwrap();
    let mut offset = 0u64;
    let mut seen = String::new();
    let mut rounds = 0;
    loop {
        rounds += 1;
        assert!(rounds < 100);
        let o = e.ok1(
            "t",
            "fs.read",
            json!({"path": e.p("long.pdf"), "offset": offset}),
        );
        assert!(o.body.chars().count() <= 8000, "{}", o.body.chars().count());
        let (head, text) = o.body.split_once('\n').unwrap();
        seen.push_str(text);
        match head.split("\"offset\": ").nth(1) {
            Some(rest) => {
                offset = rest
                    .trim_end_matches(|c: char| !c.is_ascii_digit())
                    .parse()
                    .unwrap()
            }
            None => break,
        }
    }
    assert!(rounds > 3);
    assert!(seen.contains("--- page 1 ---"));
    assert!(seen.contains("--- page 300 ---"));
    assert!(seen.contains("Line of page 300"));
}

#[test]
fn a_pdf_with_thousands_of_pages_is_read_in_bounded_steps() {
    let e = Env::new();
    let pages: Vec<String> = (1..=6000).map(|i| format!("Page {i}")).collect();
    fs::write(e.sp("many.pdf"), pdf(&pages)).unwrap();
    let started = std::time::Instant::now();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("many.pdf")}));
    assert!(started.elapsed().as_secs() < 10);
    assert!(o.body.contains("is a PDF of 6,000 pages"), "{}", o.body);
    assert!(o.body.contains("More remains"), "{}", o.body);
    assert!(o.body.contains("--- page 1 ---\nPage 1"), "{}", o.body);
}

#[test]
fn a_scanned_or_encrypted_or_damaged_pdf_says_so_plainly() {
    let e = Env::new();
    fs::write(e.sp("scan.pdf"), pdf(&["".into(), "".into(), "".into()])).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("scan.pdf")}));
    assert!(o.body.contains("is a PDF of 3 pages"), "{}", o.body);
    assert!(
        o.body.contains("no text that Galamay can read"),
        "{}",
        o.body
    );
    assert!(o.body.contains("scan"), "{}", o.body);

    let enc = String::from_utf8(pdf(&["secret".into()]))
        .unwrap()
        .replace("/Root 1 0 R", "/Root 1 0 R /Encrypt 9 0 R");
    fs::write(e.sp("enc.pdf"), enc).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("enc.pdf")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("encrypted"), "{}", o.body);

    fs::write(e.sp("bad.pdf"), b"%PDF-1.7\nthis is not a pdf at all").unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("bad.pdf")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("no page could be found"), "{}", o.body);

    // Cut in the middle: whatever is still whole is read or refused, never a panic.
    let whole = pdf(&["alpha".into(), "beta".into()]);
    for cut in [30, 120, 300, whole.len() - 20] {
        fs::write(e.sp("cut.pdf"), &whole[..cut]).unwrap();
        let o = e.run1("t", "fs.read", json!({"path": e.p("cut.pdf")}));
        assert!(matches!(o.status, Status::Ok | Status::Error), "{}", o.body);
    }
}

#[test]
fn a_pdf_over_the_size_limit_is_not_read() {
    let e = Env::new();
    let mut big = pdf(&["text".into()]);
    big.resize(33 * 1024 * 1024, b' ');
    fs::write(e.sp("huge.pdf"), big).unwrap();
    let o = e.run1("t", "fs.read", json!({"path": e.p("huge.pdf")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("at most 32.0 MB"), "{}", o.body);
}

#[test]
fn a_pdf_cannot_make_the_node_unpack_without_end() {
    use std::io::Write;
    let e = Env::new();
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let chunk = vec![b'0'; 1 << 20];
    for _ in 0..40 {
        z.write_all(&chunk).unwrap();
    }
    let packed = z.finish().unwrap();
    let mut out = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec();
    out.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] >>\nendobj\n3 0 obj\n<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>\nendobj\n");
    out.extend_from_slice(
        format!(
            "4 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
            packed.len()
        )
        .as_bytes(),
    );
    out.extend_from_slice(&packed);
    out.extend_from_slice(b"\nendstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n");
    assert!(out.len() < 1024 * 1024, "{}", out.len());
    fs::write(e.sp("bomb.pdf"), out).unwrap();
    let started = std::time::Instant::now();
    let o = e.run1("t", "fs.read", json!({"path": e.p("bomb.pdf")}));
    assert!(started.elapsed().as_secs() < 8);
    assert_eq!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains("No text was found"), "{}", o.body);
    assert!(o.body.contains("Text may be missing"), "{}", o.body);
}

#[test]
fn a_pdf_is_never_followed_into_links_or_files() {
    // Links, scripts and embedded files are data: nothing is opened.
    let e = Env::new();
    let mut d = pdf(&["Visible words".into()]);
    d.extend_from_slice(b"50 0 obj\n<< /S /URI /URI (http://127.0.0.1:9/never) >>\nendobj\n51 0 obj\n<< /S /JavaScript /JS (app.alert(1)) >>\nendobj\n52 0 obj\n<< /S /Launch /F (C:/Windows/system32/calc.exe) >>\nendobj\n");
    fs::write(e.sp("links.pdf"), d).unwrap();
    let o = e.ok1("t", "fs.read", json!({"path": e.p("links.pdf")}));
    assert!(o.body.contains("Visible words"), "{}", o.body);
    assert!(
        !o.body.contains("never") && !o.body.contains("alert"),
        "{}",
        o.body
    );
}

#[test]
fn fs_attach_hands_over_a_file_and_is_planned_as_a_read() {
    let e = Env::new();
    fs::write(e.sp("report.txt"), "hello\n").unwrap();
    let r = req("c1", "fs.attach", json!({"path": e.p("report.txt")}));
    let p = e.plan("t", std::slice::from_ref(&r));
    assert_eq!(p[0].verdict, Verdict::Allowed);
    assert!(p[0].summary.starts_with("Attach "), "{}", p[0].summary);
    assert_eq!(p[0].effects.len(), 1);
    assert_eq!(p[0].effects[0].op, "read");
    let o = e.ok1("t", "fs.attach", json!({"path": e.p("report.txt")}));
    assert!(o.body.contains("text/plain"), "{}", o.body);
    let files = e.node.take_files("c1");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].bytes, b"hello\n");
    assert_eq!(files[0].ext.as_deref(), Some("txt"));
    assert_eq!(files[0].stem, "report");
}

#[test]
fn fs_attach_tells_the_type_by_content_and_refuses_what_it_cannot_take() {
    let e = Env::new();
    fs::write(e.sp("pic.dat"), png(3, 3)).unwrap();
    e.ok1("t", "fs.attach", json!({"path": e.p("pic.dat")}));
    let f = e.node.take_files("c1");
    assert_eq!(f[0].mime, "image/png");
    assert_eq!(f[0].ext, None);

    fs::write(e.sp("blob.bin"), [0u8, 159, 146, 150, 0, 1]).unwrap();
    e.ok1("t", "fs.attach", json!({"path": e.p("blob.bin")}));
    assert_eq!(e.node.take_files("c1")[0].mime, "application/octet-stream");

    let whole = png(10, 10);
    fs::write(e.sp("cut.png"), &whole[..whole.len() - 4]).unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("cut.png")}));
    assert_eq!(o.status, Status::Error);
    assert!(e.node.take_files("c1").is_empty());

    fs::write(e.sp("empty.txt"), "").unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("empty.txt")}));
    assert!(o.body.contains("empty"), "{}", o.body);
    fs::create_dir(e.sp("dir")).unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("dir")}));
    assert!(o.body.contains("is a folder"), "{}", o.body);
    let big = vec![b'a'; 10 * 1024 * 1024 + 1];
    fs::write(e.sp("big.txt"), big).unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("big.txt")}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("At most 10.0 MB"), "{}", o.body);
    assert!(e.node.take_files("c1").is_empty());
    let o = e.run1("t", "fs.attach", json!({"path": e.p("missing.txt")}));
    assert_eq!(o.status, Status::Error);
}

#[test]
fn a_secret_file_is_not_attached_just_because_attach_is_not_a_read() {
    // The protected-name rules of reads apply to fs.attach too.
    let e = Env::new();
    fs::write(e.sp(".env"), "TOKEN=abc\n").unwrap();
    let a = e.plan("t", &[req("c1", "fs.attach", json!({"path": e.p(".env")}))]);
    let b = e.plan("t", &[read("c2", &e.p(".env"))]);
    assert_eq!(a[0].verdict, b[0].verdict);
}

#[test]
fn reading_a_file_taints_the_task_so_later_changes_ask() {
    let e = Env::new();
    fs::write(e.sp("shot.png"), png(8, 8)).unwrap();
    let o = e.run1("t", "fs.attach", json!({"path": e.p("shot.png")}));
    assert_eq!(o.status, Status::Ok);
    let p = e.plan(
        "t",
        &[req(
            "c3",
            "fs.write",
            json!({"path": e.p("new.txt"), "content": "x"}),
        )],
    );
    assert!(p[0].tainted, "{:?}", p[0]);
}

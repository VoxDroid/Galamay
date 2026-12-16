//! fs.list paging (section 6): every page fits in one result body, so the
//! cut of section 5 never hides an entry, and following the offsets reaches
//! every entry exactly once, in a fixed order.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;

use common::*;
use galamay_node::{RESULT_BODY_CHARS, Status};
use proptest::prelude::*;
use serde_json::{Value, json};

/// One page as the AI sees it.
struct Page {
    body: String,
    /// The name column of every line, in order.
    names: Vec<String>,
    /// The offset the page says to continue from.
    next: Option<u64>,
}

fn parse(body: &str) -> Page {
    assert!(
        body.chars().count() <= RESULT_BODY_CHARS,
        "a page of {} characters would be cut",
        body.chars().count()
    );
    let mut lines = body.lines();
    let head = lines.next().unwrap();
    assert!(head.contains("sorted by name"), "{head}");
    assert_eq!(lines.next(), Some("type\tsize\tmodified\tname"));
    let mut names = Vec::new();
    let mut next = None;
    for l in lines {
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() == 4 {
            names.push(cols[3].to_string());
        } else if let Some((_, rest)) = l.split_once("\"offset\": ") {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            next = Some(digits.parse().unwrap());
        } else {
            assert!(
                l.starts_with("A name that ends in"),
                "unexpected line {l:?}"
            );
        }
    }
    Page {
        body: body.to_string(),
        names,
        next,
    }
}

fn list(e: &Env, args: Value) -> Page {
    let o = e.run1("t", "fs.list", args.clone());
    assert_eq!(o.status, Status::Ok, "{args}: {}", o.body);
    parse(&o.body)
}

/// Follows the offsets from the first page to the end, as an AI would.
fn walk_by_offset(e: &Env, dir: &str) -> Vec<Page> {
    let mut pages = vec![list(e, json!({ "path": dir }))];
    while let Some(next) = pages.last().unwrap().next {
        pages.push(list(e, json!({ "path": dir, "offset": next })));
        assert!(pages.len() < 10_000, "paging does not end");
    }
    pages
}

fn names(pages: &[Page]) -> Vec<String> {
    pages.iter().flat_map(|p| p.names.iter().cloned()).collect()
}

/// The listing order of section 6, written out independently: each
/// character lowercased when that gives one character, then code points.
fn order(a: &str, b: &str) -> Ordering {
    let low = |s: &str| -> Vec<char> {
        s.chars()
            .map(|c| {
                let mut l = c.to_lowercase();
                match (l.next(), l.next()) {
                    (Some(x), None) => x,
                    _ => c,
                }
            })
            .collect()
    };
    low(a).cmp(&low(b)).then_with(|| a.cmp(b))
}

/// What a name looks like in a listing: control and direction-changing
/// characters escaped.
fn shown(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}') {
                format!("\\u{{{:X}}}", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Checks that a walk shows every name exactly once, in order, and that the
/// offsets it gave were exact.
fn assert_complete(pages: &[Page], created: &[String]) {
    let mut expected: Vec<String> = created.to_vec();
    expected.sort_by(|a, b| order(a, b));
    let expected: Vec<String> = expected.iter().map(|n| shown(n)).collect();
    let seen = names(pages);
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for n in &seen {
        *counts.entry(n).or_default() += 1;
    }
    let twice: Vec<_> = counts.iter().filter(|(_, c)| **c > 1).collect();
    assert!(twice.is_empty(), "shown more than once: {twice:?}");
    assert_eq!(seen.len(), expected.len(), "entries shown: {}", seen.len());
    assert_eq!(seen, expected);
    // Each page continues exactly where the one before said it would.
    let mut at = 0u64;
    for p in pages {
        assert!(!p.names.is_empty(), "a page with no entries: {}", p.body);
        assert!(
            p.body.contains(&format!("from offset {at}")),
            "{}",
            p.body.lines().next().unwrap()
        );
        at += p.names.len() as u64;
        if let Some(n) = p.next {
            assert_eq!(n, at);
        }
    }
    assert_eq!(at, created.len() as u64);
}

fn make_files(e: &Env, dir: &str, names: &[String]) {
    fs::create_dir_all(e.sp(dir)).unwrap();
    for n in names {
        fs::write(e.sp(dir).join(n), b"x").unwrap();
    }
}

#[test]
fn four_hundred_fifty_long_names_are_all_reachable_in_full_pages() {
    let e = Env::new();
    // The folder of the end-to-end test.
    let created: Vec<String> = (0..450)
        .map(|i| format!("photo_from_the_summer_holiday_{i:04}.jpeg"))
        .collect();
    make_files(&e, "many", &created);
    let pages = walk_by_offset(&e, &e.p("many"));
    assert!(pages.len() > 1);
    assert_complete(&pages, &created);
    // The first line says how many there are in all.
    assert!(
        pages[0]
            .body
            .starts_with(&format!("{}: 450 entries", e.p("many")))
    );
    // Pages are as full as they can be: one more line would not fit.
    for p in &pages[..pages.len() - 1] {
        let longest_line = p.body.lines().map(|l| l.chars().count()).max().unwrap();
        assert!(p.body.chars().count() + longest_line > RESULT_BODY_CHARS - 200);
    }
    assert!(pages[0].body.ends_with(&format!(
        "call fs.list with \"offset\": {} to see the next ones.",
        pages[0].names.len()
    )));
}

#[test]
fn offsets_never_skip_an_entry_when_lines_change_length() {
    // A page's size depends on the length of its lines. Continuing from the
    // offset the last page gave reaches every entry even when lines got
    // shorter or longer in between (a size of 1,000 bytes that became 999,
    // an entry that turned `gone`).
    let e = Env::new();
    let created: Vec<String> = (0..400)
        .map(|i| format!("entry_{i:04}_{}.bin", "y".repeat(30)))
        .collect();
    fs::create_dir(e.sp("var")).unwrap();
    for n in &created {
        fs::write(e.sp("var").join(n), vec![0u8; 1_000]).unwrap();
    }
    let first = list(&e, json!({"path": e.p("var")}));
    for n in &created[..first.names.len()] {
        fs::write(e.sp("var").join(n), vec![0u8; 999]).unwrap();
    }
    let mut pages = vec![first];
    while let Some(next) = pages.last().unwrap().next {
        // Every file on the next page grows, so its lines get longer.
        for n in created
            .iter()
            .skip(usize::try_from(next).unwrap())
            .take(150)
        {
            fs::write(e.sp("var").join(n), vec![0u8; 10_000]).unwrap();
        }
        pages.push(list(&e, json!({"path": e.p("var"), "offset": next})));
    }
    assert_complete(&pages, &created);
}

#[test]
fn five_thousand_entries_are_all_reachable() {
    let e = Env::new();
    let mut created: Vec<String> = (0..4_990).map(|i| format!("f{i}.txt")).collect();
    make_files(&e, "big", &created);
    for i in 0..10 {
        let d = format!("Folder {i}");
        fs::create_dir(e.sp("big").join(&d)).unwrap();
        created.push(d);
    }
    let pages = walk_by_offset(&e, &e.p("big"));
    assert_complete(&pages, &created);
    assert!(pages[0].body.contains("5,000 entries"));
    // A page in the middle, asked for directly by its offset.
    let at = (pages[0].names.len() + pages[1].names.len()) as u64;
    let direct = list(&e, json!({"path": e.p("big"), "offset": at}));
    assert_eq!(direct.names, pages[2].names);
    // An offset need not be the start of a page.
    let odd = list(&e, json!({"path": e.p("big"), "offset": 4_999}));
    assert_eq!(odd.names.len(), 1);
    assert_eq!(odd.next, None);
}

#[test]
fn names_of_1_100_and_255_characters() {
    let e = Env::new();
    let mut created = Vec::new();
    for (len, count) in [(1usize, 26usize), (100, 60), (255, 60)] {
        for i in 0..count {
            let c = char::from(b'a' + (i % 26) as u8);
            let mut n = format!("{i:03}").repeat(len / 3 + 1);
            n.truncate(len - 1);
            n.insert(0, c);
            if len == 1 {
                n = c.to_string();
            }
            assert_eq!(n.chars().count(), len);
            created.push(n);
        }
    }
    // 26 one-letter names are unique; the longer ones start with a letter
    // and a number, so they are too.
    created.sort();
    created.dedup();
    make_files(&e, "lens", &created);
    let pages = walk_by_offset(&e, &e.p("lens"));
    assert!(pages.len() >= 3, "{} pages", pages.len());
    assert_complete(&pages, &created);
}

#[test]
fn names_whose_escapes_make_them_much_longer() {
    let e = Env::new();
    // Direction-changing characters are allowed in names everywhere and are
    // shown as 8-character escapes. A name of 200 of them is 1,600
    // characters in a listing. (A name on Linux holds 255 bytes, and each of
    // them takes three, so there are more files with fewer of them.)
    let (files, long) = if cfg!(windows) { (40, 200) } else { (99, 80) };
    let mut created: Vec<String> = (0..files)
        .map(|i| format!("{i:02}{}.txt", "\u{202E}".repeat(long)))
        .collect();
    created.push("plain.txt".into());
    created.push("a\u{2066}b\u{2069}c\u{200F}.txt".into());
    if cfg!(unix) {
        // Control characters, legal in names on Unix only.
        created.push("tab\there".into());
        created.push("line\nbreak".into());
    }
    make_files(&e, "esc", &created);
    let pages = walk_by_offset(&e, &e.p("esc"));
    // Four or so of the long ones fit on a page.
    assert!(pages.len() >= 8, "{} pages", pages.len());
    assert_complete(&pages, &created);
    for p in &pages {
        assert!(!p.body.contains('\u{202E}') && !p.body.contains('\u{2066}'));
        assert!(!p.body.contains("A name that ends in"));
    }
}

#[test]
fn offsets_past_the_end_are_errors_and_page_is_refused() {
    let e = Env::new();
    let created: Vec<String> = (0..300).map(|i| format!("name_{i:04}.bin")).collect();
    make_files(&e, "d", &created);
    let pages = walk_by_offset(&e, &e.p("d"));
    assert!(pages.len() > 1);
    // `page` is not an argument: the answer says to use the offset.
    for args in [
        json!({"path": e.p("d"), "page": 2}),
        json!({"path": e.p("d"), "offset": 1, "page": 1}),
    ] {
        let o = e.run1("t", "fs.list", args);
        assert_eq!(o.status, Status::Blocked);
        assert!(
            o.body
                .contains("pass the number from the last line of the previous result"),
            "{}",
            o.body
        );
    }
    // That is how every call with an argument the tool does not take, or a
    // malformed one, is answered (section 6): blocked, nothing runs.
    for args in [
        json!({"path": e.p("d"), "recursive": true}),
        json!({"path": e.p("d"), "offset": "1"}),
        json!({"path": e.p("d"), "offset": -1}),
        json!({"path": e.p("d"), "offset": 1.5}),
        json!({"offset": 1}),
    ] {
        let o = e.run1("t", "fs.list", args.clone());
        assert_eq!(o.status, Status::Blocked, "{args}: {}", o.body);
    }
    let o = e.run1("t", "fs.list", json!({"path": e.p("d"), "offset": 300}));
    assert_eq!(o.status, Status::Error);
    assert!(o.body.contains("offsets go from 0 to 299"), "{}", o.body);
    // An empty folder.
    fs::create_dir(e.sp("empty")).unwrap();
    let o = e.ok1("t", "fs.list", json!({"path": e.p("empty"), "offset": 0}));
    assert!(o.body.ends_with("is empty."));
    let o = e.run1("t", "fs.list", json!({"path": e.p("empty"), "offset": 1}));
    assert_eq!(o.status, Status::Error);
}

#[test]
fn a_page_shows_the_folder_as_it_is_now() {
    // Pages are not a snapshot: each call reads the folder again. An entry
    // added before the current position moves the rest down by one, and
    // the totals change.
    let e = Env::new();
    let created: Vec<String> = (0..400)
        .map(|i| format!("m_{i:04}_{}.dat", "x".repeat(40)))
        .collect();
    make_files(&e, "live", &created);
    let first = list(&e, json!({"path": e.p("live")}));
    fs::write(e.sp("live").join("a_new.dat"), "").unwrap();
    let second = list(
        &e,
        json!({"path": e.p("live"), "offset": first.next.unwrap()}),
    );
    assert!(second.body.contains("401 entries"));
    // The last name of page one is shown again, never skipped.
    assert_eq!(second.names[0], *first.names.last().unwrap());
}

fn name_strategy() -> impl Strategy<Value = String> {
    // Letters in both cases, digits, a few that fold or escape.
    let ch = prop::sample::select(vec![
        'a', 'b', 'c', 'A', 'B', 'C', 'z', 'Z', '0', '1', '9', '_', '-', '.', ' ', 'é', 'É', 'ß',
        '日', '\u{202E}', '\u{2066}',
    ]);
    prop::collection::vec(ch, 1..60).prop_map(|v| {
        // Windows drops spaces and dots at the end of a name and some
        // names are reserved; start and end with a plain letter.
        let mut s: String = v.into_iter().collect();
        s.insert(0, 'n');
        s.push('x');
        s
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn walking_all_pages_returns_every_entry_exactly_once(
        raw in prop::collection::vec(name_strategy(), 0..500),
        folders in prop::collection::vec(any::<bool>(), 500),
    ) {
        let e = Env::new();
        // Names that a case-insensitive filesystem takes for one are made
        // once.
        let mut created: Vec<String> = Vec::new();
        let mut folded = std::collections::HashSet::new();
        for n in raw {
            if folded.insert(n.to_lowercase()) {
                created.push(n);
            }
        }
        fs::create_dir(e.sp("p")).unwrap();
        for (i, n) in created.iter().enumerate() {
            if folders[i] {
                fs::create_dir(e.sp("p").join(n)).unwrap();
            } else {
                fs::write(e.sp("p").join(n), n.as_bytes()).unwrap();
            }
        }
        if created.is_empty() {
            let o = e.ok1("t", "fs.list", json!({"path": e.p("p")}));
            prop_assert!(o.body.ends_with("is empty."));
        } else {
            let pages = walk_by_offset(&e, &e.p("p"));
            assert_complete(&pages, &created);
        }
    }
}

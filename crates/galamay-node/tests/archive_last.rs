//! `fs.zip` and `fs.unzip` at their limits, with damaged and hostile
//! archives, and with names and files that cannot be packed or written.
//! Whatever is refused leaves no archive, no folder and no temporary file.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use common::*;
use galamay_node::{Checkpoint, NodeOptions, Outcome, Status, fault};
use serde_json::json;

/// Most bytes one archive may hold, as the program has it.
const BYTES_MAX: u64 = 1024 * 1024 * 1024;
/// Most entries one archive may hold.
const ENTRIES_MAX: usize = 10_000;

fn zip_to(e: &Env, sources: &[&str], to: &str) -> Outcome {
    let paths: Vec<String> = sources.iter().map(|s| e.p(s)).collect();
    e.run1("t", "fs.zip", json!({"paths": paths, "to": e.p(to)}))
}

fn unzip(e: &Env, zip: &str) -> Outcome {
    e.run1("t", "fs.unzip", json!({"path": e.p(zip), "to": e.p("out")}))
}

/// The call failed with `words` and left nothing behind.
fn refused(e: &Env, o: &Outcome, words: &str) {
    assert_ne!(o.status, Status::Ok, "{}", o.body);
    assert!(o.body.contains(words), "{words}: {}", o.body);
    assert!(!e.sp("out").exists(), "{}", o.body);
    assert_no_temps(&e.scope);
}

fn archive(path: &Path, names: &[&str]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for name in names {
        z.start_file(*name, stored()).unwrap();
        z.write_all(b"content").unwrap();
    }
    z.finish().unwrap();
}

fn stored() -> zip::write::SimpleFileOptions {
    zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

/// Writes `value` into every record of `signature` at `at` bytes from its
/// start.
fn patch_records(data: &mut [u8], signature: &[u8], at: usize, value: &[u8]) {
    let starts: Vec<usize> = data
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == signature)
        .map(|(i, _)| i)
        .collect();
    assert!(!starts.is_empty());
    for s in starts {
        data[s + at..s + at + value.len()].copy_from_slice(value);
    }
}

const LOCAL: &[u8] = b"PK\x03\x04";
const CENTRAL: &[u8] = b"PK\x01\x02";

#[test]
fn an_entry_that_would_land_elsewhere_or_on_a_protected_name_is_refused() {
    let e = Env::new();
    for (name, words) in [
        ("C:/x.txt", "an absolute path"),
        ("/x.txt", "an absolute path"),
        ("\\x.txt", "an absolute path"),
        ("a//b.txt", "outside the new folder"),
        ("a/./b.txt", "outside the new folder"),
        (".ssh/id_rsa", "which is protected"),
    ] {
        archive(&e.sp("bad.zip"), &["fine.txt", name]);
        let o = unzip(&e, "bad.zip");
        refused(&e, &o, words);
    }
}

#[test]
fn a_damaged_locked_or_unknown_entry_stops_the_extraction() {
    let e = Env::new();
    archive(&e.sp("good.zip"), &["a.txt"]);
    let good = fs::read(e.sp("good.zip")).unwrap();
    let write = |data: &[u8]| fs::write(e.sp("bad.zip"), data).unwrap();

    // Marked as encrypted in the list of entries.
    let mut d = good.clone();
    patch_records(&mut d, CENTRAL, 8, &[1, 0]);
    write(&d);
    refused(&e, &unzip(&e, "bad.zip"), "encrypted entries");

    // The entry's own header is gone.
    let mut d = good.clone();
    patch_records(&mut d, LOCAL, 0, b"XXXX");
    write(&d);
    refused(&e, &unzip(&e, "bad.zip"), "could not be read");

    // A way of packing that is not known.
    let mut d = good.clone();
    patch_records(&mut d, CENTRAL, 10, &[1, 0]);
    patch_records(&mut d, LOCAL, 8, &[1, 0]);
    write(&d);
    refused(&e, &unzip(&e, "bad.zip"), "could not be read");

    // The content does not match its checksum.
    let mut d = good.clone();
    patch_records(&mut d, CENTRAL, 16, &[1, 2, 3, 4]);
    patch_records(&mut d, LOCAL, 14, &[1, 2, 3, 4]);
    write(&d);
    refused(&e, &unzip(&e, "bad.zip"), "Could not extract");
}

#[test]
fn an_archive_that_declares_more_than_the_limit_is_not_extracted() {
    let e = Env::new();
    archive(&e.sp("big.zip"), &["a.bin", "b.bin"]);
    let mut d = fs::read(e.sp("big.zip")).unwrap();
    // 768 MiB each, more than 1 GiB together.
    patch_records(&mut d, CENTRAL, 24, &0x3000_0000u32.to_le_bytes());
    fs::write(e.sp("big.zip"), d).unwrap();
    refused(&e, &unzip(&e, "big.zip"), "would extract to");
}

/// A deflate stream of `1 + 258 * repeats` zero bytes, in one block of fixed
/// codes.
fn zeros(repeats: u64) -> Vec<u8> {
    struct Bits(Vec<u8>, u32, u32);
    impl Bits {
        fn bit(&mut self, b: u32) {
            self.1 |= b << self.2;
            self.2 += 1;
            if self.2 == 8 {
                self.0.push(self.1 as u8);
                (self.1, self.2) = (0, 0);
            }
        }
        /// A code is written with its first bit first.
        fn code(&mut self, value: u32, len: u32) {
            for i in (0..len).rev() {
                self.bit((value >> i) & 1);
            }
        }
    }
    let mut w = Bits(Vec::new(), 0, 0);
    // The last block, of fixed codes.
    w.bit(1);
    w.bit(1);
    w.bit(0);
    // A zero byte, then "the 258 bytes before again", then the end.
    w.code(0x30, 8);
    for _ in 0..repeats {
        w.code(0xC5, 8);
        w.code(0, 5);
    }
    w.code(0, 7);
    for _ in 0..7 {
        w.bit(0);
    }
    w.0
}

#[test]
fn an_entry_that_unpacks_to_more_than_it_declares_is_stopped_at_the_limit() {
    let e = Env::new();
    let packed = zeros(BYTES_MAX / 258 + 1);
    let mut z = zip::ZipWriter::new(fs::File::create(e.sp("bomb.zip")).unwrap());
    z.start_file("zeros.bin", stored()).unwrap();
    z.write_all(&packed).unwrap();
    z.finish().unwrap();
    let mut d = fs::read(e.sp("bomb.zip")).unwrap();
    // Say it is packed, and that it is 10 bytes long.
    patch_records(&mut d, CENTRAL, 10, &[8, 0]);
    patch_records(&mut d, LOCAL, 8, &[8, 0]);
    patch_records(&mut d, CENTRAL, 24, &10u32.to_le_bytes());
    patch_records(&mut d, LOCAL, 22, &10u32.to_le_bytes());
    fs::write(e.sp("bomb.zip"), d).unwrap();
    let o = unzip(&e, "bomb.zip");
    refused(&e, &o, "more than its entries declare");
}

#[test]
fn a_target_that_is_there_or_has_no_folder_is_refused() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "1").unwrap();
    fs::write(e.sp("there.zip"), "the user's").unwrap();
    let o = zip_to(&e, &["a.txt"], "there.zip");
    refused(&e, &o, "already exists");
    assert_eq!(fs::read(e.sp("there.zip")).unwrap(), b"the user's");
    let o = zip_to(&e, &["a.txt"], "nowhere/out.zip");
    refused(&e, &o, "nowhere");
    assert!(!e.sp("nowhere").exists());
    archive(&e.sp("good.zip"), &["a.txt"]);
    let o = e.run1(
        "t",
        "fs.unzip",
        json!({"path": e.p("good.zip"), "to": e.p("nowhere/out")}),
    );
    refused(&e, &o, "nowhere");
    assert!(!e.sp("nowhere").exists());
}

#[test]
fn a_target_with_a_name_the_disk_cannot_hold_leaves_nothing() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "1").unwrap();
    let long = "n".repeat(300);
    let o = zip_to(&e, &["a.txt"], &format!("{long}.zip"));
    refused(&e, &o, "");
    archive(&e.sp("good.zip"), &["a.txt"]);
    let o = e.run1(
        "t",
        "fs.unzip",
        json!({"path": e.p("good.zip"), "to": e.p(&long)}),
    );
    refused(&e, &o, "");
}

#[test]
fn two_sources_of_one_name_make_no_archive() {
    let e = Env::new();
    for dir in ["one/same", "two/same"] {
        fs::create_dir_all(e.sp(dir)).unwrap();
        fs::write(e.sp(&format!("{dir}/x.txt")), dir).unwrap();
    }
    for sources in [
        ["one/same/x.txt", "two/same/x.txt"],
        ["one/same", "two/same"],
        ["one/same", "three/SAME"],
    ] {
        fs::create_dir_all(e.sp("three/SAME")).unwrap();
        let o = zip_to(&e, &sources, "out.zip");
        refused(&e, &o, "have the same name");
        for source in sources {
            assert!(o.body.contains(source), "{}", o.body);
        }
        assert!(!e.sp("out.zip").exists());
    }
}

#[test]
fn a_source_that_is_not_there_makes_no_archive() {
    let e = Env::new();
    fs::write(e.sp("a.txt"), "1").unwrap();
    let o = zip_to(&e, &["a.txt", "gone.txt"], "out.zip");
    refused(&e, &o, "gone.txt");
    assert!(!e.sp("out.zip").exists());
}

/// A name with half of a pair of UTF-16 units is one Windows keeps and an
/// archive cannot.
#[cfg(windows)]
#[test]
fn a_file_with_a_name_that_is_no_text_makes_no_archive() {
    use std::os::windows::ffi::OsStringExt;
    let e = Env::new();
    fs::create_dir(e.sp("top")).unwrap();
    let odd = std::ffi::OsString::from_wide(&[u16::from(b'a'), 0xD800]);
    fs::write(e.sp("top").join(odd), "1").unwrap();
    let o = zip_to(&e, &["top"], "out.zip");
    refused(&e, &o, "a name an archive cannot hold");
    assert!(!e.sp("out.zip").exists());
}

/// A lock that another program holds on part of a file makes it opened but
/// not read.
#[cfg(windows)]
#[test]
fn a_file_locked_by_another_program_makes_no_archive() {
    use std::io::BufRead;
    use std::process::{Command, Stdio};
    let e = Env::new();
    fs::write(e.sp("a.txt"), "held").unwrap();
    let script = format!(
        "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock(0, 4); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
        e.sp("a.txt").to_string_lossy().replace('\'', "''")
    );
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let o = zip_to(&e, &["a.txt"], "out.zip");
    // Its input ends, so it ends by itself.
    drop(child.stdin.take());
    child.wait().unwrap();
    assert_eq!(line.trim(), "held");
    refused(&e, &o, "Could not make");
    assert!(!e.sp("out.zip").exists());
}

#[cfg(windows)]
#[test]
fn two_folders_that_cannot_be_read_are_said_in_the_plural() {
    use std::os::windows::fs::OpenOptionsExt;
    let e = Env::new();
    let mut held = Vec::new();
    for dir in ["top/one", "top/two"] {
        fs::create_dir_all(e.sp(dir)).unwrap();
        held.push(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .custom_flags(0x0200_0000)
                .open(e.sp(dir))
                .unwrap(),
        );
    }
    let o = zip_to(&e, &["top"], "out.zip");
    drop(held);
    refused(&e, &o, "2 folders in");
    assert!(o.body.contains("what they hold"), "{}", o.body);
}

#[test]
fn sources_with_more_entries_than_an_archive_holds_are_refused() {
    let e = Env::new();
    fs::create_dir(e.sp("top")).unwrap();
    fs::write(e.sp("one.txt"), "1").unwrap();
    fs::create_dir(e.sp("most")).unwrap();
    // With the folder itself, exactly as many as an archive holds.
    for i in 1..ENTRIES_MAX {
        fs::create_dir(e.sp("most").join(format!("d{i}"))).unwrap();
    }
    for more in ["one.txt", "top"] {
        let o = zip_to(&e, &["most", more], "out.zip");
        refused(&e, &o, "at most 10,000 entries");
    }
    fs::create_dir(e.sp("most").join("over")).unwrap();
    let o = zip_to(&e, &["most"], "out.zip");
    refused(&e, &o, "at most 10,000 entries");
    assert!(!e.sp("out.zip").exists());
}

#[test]
fn a_source_larger_than_an_archive_holds_is_refused() {
    let e = Env::new();
    fs::File::create(e.sp("big.bin"))
        .unwrap()
        .set_len(BYTES_MAX + 1)
        .unwrap();
    let o = zip_to(&e, &["big.bin"], "out.zip");
    refused(&e, &o, "these sources hold more");
    assert!(!e.sp("out.zip").exists());
}

/// The scope folder with a file and a folder to pack.
fn something_to_pack(e: &Env) {
    fs::write(e.sp("a.txt"), "a").unwrap();
    fs::create_dir(e.sp("d")).unwrap();
    fs::write(e.sp("d/b.txt"), "b").unwrap();
}

/// Refuses `point` the first time, then the second, and so on until the call
/// gets through; each refusal must leave nothing behind. How many there were.
fn every_refusal(e: &Env, point: &'static str, call: impl Fn() -> Outcome, made: &str) -> usize {
    let under = fs::canonicalize(&e.scope).unwrap();
    for passes in 0.. {
        let at = fault::arm(point, &under, passes, ErrorKind::StorageFull);
        let o = call();
        if at.fired() == 0 {
            assert_eq!(o.status, Status::Ok, "{}", o.body);
            return passes;
        }
        assert_eq!(o.status, Status::Error, "{point} {passes}: {}", o.body);
        assert!(o.body.contains("Nothing was changed."), "{}", o.body);
        assert!(!e.sp(made).exists(), "{point} {passes}: {}", o.body);
        assert_no_temps(&e.scope);
    }
    unreachable!()
}

#[test]
fn an_archive_the_system_refuses_at_any_step_is_not_made() {
    let e = Env::new();
    something_to_pack(&e);
    let zip = || zip_to(&e, &["a.txt", "d"], "new.zip");
    for point in ["archive.io", "archive.zip", "archive.hash", "durable.place"] {
        assert!(every_refusal(&e, point, zip, "new.zip") >= 1, "{point}");
        fs::remove_file(e.sp("new.zip")).unwrap();
    }
    // The journal refuses to record what was made.
    let at = fault::arm(
        "db.update",
        &fs::canonicalize(&e.data).unwrap(),
        0,
        ErrorKind::StorageFull,
    );
    let o = zip();
    assert!(at.fired() > 0);
    assert!(
        o.body
            .starts_with("Galamay could not record the archive in its journal ("),
        "{}",
        o.body
    );
    assert!(!e.sp("new.zip").exists());
    assert_no_temps(&e.scope);
}

#[test]
fn an_extraction_the_system_refuses_at_any_step_leaves_no_folder() {
    let e = Env::new();
    something_to_pack(&e);
    e.ok1(
        "t",
        "fs.zip",
        json!({"paths": [e.p("a.txt"), e.p("d")], "to": e.p("in.zip")}),
    );
    let out = || unzip(&e, "in.zip");
    for point in ["archive.extract", "archive.print", "archive.place"] {
        assert!(every_refusal(&e, point, out, "out") >= 1, "{point}");
        assert_eq!(fs::read_to_string(e.sp("out/d/b.txt")).unwrap(), "b");
        fs::remove_dir_all(e.sp("out")).unwrap();
    }
    let at = fault::arm(
        "db.update",
        &fs::canonicalize(&e.data).unwrap(),
        0,
        ErrorKind::StorageFull,
    );
    let o = out();
    assert!(at.fired() > 0);
    refused(
        &e,
        &o,
        "Galamay could not record the extraction in its journal (",
    );
}

#[test]
fn what_appears_while_extracting_is_not_replaced() {
    let target: Arc<Mutex<Option<(std::path::PathBuf, bool)>>> = Arc::default();
    let at = Arc::clone(&target);
    let e = Env::with(NodeOptions {
        checkpoint: Some(Arc::new(move |c| {
            if c == Checkpoint::Pending
                && let Some((p, folder)) = at.lock().unwrap().take()
            {
                if folder {
                    fs::create_dir(p).unwrap();
                } else {
                    fs::write(p, "mine").unwrap();
                }
            }
        })),
        ..NodeOptions::default()
    });
    archive(&e.sp("in.zip"), &["a.txt"]);
    for folder in [false, true] {
        *target.lock().unwrap() = Some((e.sp("out"), folder));
        let o = unzip(&e, "in.zip");
        assert_eq!(o.status, Status::Error, "{folder}: {}", o.body);
        assert!(
            o.body
                .contains("appeared while Galamay was extracting, so Galamay did not replace it."),
            "{}",
            o.body
        );
        if folder {
            assert_eq!(fs::read_dir(e.sp("out")).unwrap().count(), 0);
            fs::remove_dir(e.sp("out")).unwrap();
        } else {
            assert_eq!(fs::read_to_string(e.sp("out")).unwrap(), "mine");
            fs::remove_file(e.sp("out")).unwrap();
        }
        assert_no_temps(&e.scope);
    }
}

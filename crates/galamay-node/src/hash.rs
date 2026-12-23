//! SHA-256 of files and folder fingerprints.

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::tools::{CONTENTS_SAMPLE, PREVIEW_PATH_CHARS};
use crate::types::FolderContents;

pub(crate) const CHUNK: usize = 256 * 1024;

pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

pub(crate) fn hash_bytes(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// SHA-256 of a file's content, streamed.
pub(crate) fn hash_file(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Fingerprint of a file (its SHA-256) or of a folder (see [`dir_manifest`]).
pub(crate) fn fingerprint(path: &Path, is_dir: bool) -> io::Result<String> {
    if is_dir {
        dir_manifest(path)
    } else {
        hash_file(path)
    }
}

/// Fingerprint of a folder as Galamay left it: SHA-256 over every entry below
/// it (relative name, type, size and modified time of files, link targets).
/// Folder times are left out because adding and removing entries changes them;
/// the entries themselves are covered. Links are not followed.
pub(crate) fn dir_manifest(root: &Path) -> io::Result<String> {
    dir_manifest_bounded(root, usize::MAX)?
        .ok_or_else(|| io::Error::other("the folder holds too many entries"))
}

/// [`dir_manifest`], but `None` once more than `limit` entries were seen.
pub(crate) fn dir_manifest_bounded(root: &Path, limit: usize) -> io::Result<Option<String>> {
    walk_folder(root, limit).manifest
}

/// One walk below a folder, giving both its fingerprint and what is inside
/// it, so a preview never walks a folder twice.
pub(crate) struct FolderWalk {
    /// The fingerprint ([`dir_manifest`]); `Ok(None)` when the folder holds
    /// more than the limit, and the error when part of it could not be read.
    pub manifest: io::Result<Option<String>>,
    /// What the walk saw. Not complete when `manifest` is not `Ok(Some(_))`.
    pub contents: FolderContents,
}

/// What the walk collects.
#[derive(Default)]
struct Seen {
    lines: Vec<String>,
    /// Relative path as the system stores it (for the order), the same as
    /// shown, and whether it is a folder, for the sample.
    entries: Vec<(PathBuf, String, bool)>,
    files: u64,
    folders: u64,
    bytes: u64,
}

/// Walks below `root` without following links, stopping after `limit`
/// entries. Never fails: an error ends the walk and is returned in
/// `manifest`, with what was seen until then.
pub(crate) fn walk_folder(root: &Path, limit: usize) -> FolderWalk {
    let mut seen = Seen::default();
    let walked = walk_into(root, limit, &mut seen);
    let manifest = walked.map(|within| {
        within.then(|| {
            seen.lines.sort();
            let mut h = Sha256::new();
            for l in &seen.lines {
                h.update(l.as_bytes());
                h.update(b"\n");
            }
            hex(&h.finalize())
        })
    });
    let complete = matches!(manifest, Ok(Some(_)));
    let mut entries = seen.entries;
    let total = entries.len();
    if total > CONTENTS_SAMPLE {
        entries.select_nth_unstable_by(CONTENTS_SAMPLE - 1, |a, b| rel_order(&a.0, &b.0));
        entries.truncate(CONTENTS_SAMPLE);
    }
    entries.sort_by(|a, b| rel_order(&a.0, &b.0));
    let sample: Vec<String> = entries
        .iter()
        .map(|(_, shown, is_dir)| {
            // A folder's `/` counts toward the limit.
            let shown = if *is_dir {
                format!("{shown}/")
            } else {
                shown.clone()
            };
            crate::text::shorten_shown(&shown, PREVIEW_PATH_CHARS)
        })
        .collect();
    let more = (total - sample.len()) as u64;
    FolderWalk {
        manifest,
        contents: FolderContents {
            files: seen.files,
            folders: seen.folders,
            bytes: seen.bytes,
            sample,
            more,
            complete,
        },
    }
}

/// `Ok(false)` when there were more than `limit` entries.
fn walk_into(root: &Path, limit: usize, seen: &mut Seen) -> io::Result<bool> {
    let mut stack: Vec<(PathBuf, String, String)> =
        vec![(root.to_path_buf(), String::new(), String::new())];
    while let Some((dir, rel, rel_shown)) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if seen.lines.len() >= limit {
                return Ok(false);
            }
            let file_name = entry.file_name();
            let name = exact_text(&file_name);
            let shown = crate::text::shown_os(&file_name);
            let (rel_name, rel_shown_name) = if rel.is_empty() {
                (name, shown)
            } else {
                (format!("{rel}/{name}"), format!("{rel_shown}/{shown}"))
            };
            let path = entry.path();
            let rel_os = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            let meta = fs::symlink_metadata(&path)?;
            let ft = meta.file_type();
            if ft.is_symlink() {
                let target = fs::read_link(&path)
                    .map(|t| exact_text(t.as_os_str()))
                    .unwrap_or_default();
                seen.lines.push(format!("L\0{rel_name}\0{target}"));
                seen.files += 1;
                seen.entries.push((rel_os, rel_shown_name, false));
            } else if ft.is_dir() {
                seen.lines.push(format!("D\0{rel_name}"));
                seen.folders += 1;
                seen.entries.push((rel_os, rel_shown_name.clone(), true));
                stack.push((path, rel_name, rel_shown_name));
            } else {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(crate::text::nanos)
                    .unwrap_or(0);
                seen.lines
                    .push(format!("F\0{rel_name}\0{}\0{mtime}", meta.len()));
                seen.files += 1;
                if ft.is_file() {
                    seen.bytes = seen.bytes.saturating_add(meta.len());
                }
                seen.entries.push((rel_os, rel_shown_name, false));
            }
        }
    }
    Ok(true)
}

/// A name as text that loses nothing: the name itself when it is valid
/// Unicode (so fingerprints of such folders are unchanged), and otherwise a
/// NUL, which no real name contains, followed by the shown form, which keeps
/// every unit that is not valid Unicode. Two different names never give the
/// same text.
pub(crate) fn exact_text(s: &std::ffi::OsStr) -> String {
    match s.to_str() {
        Some(t) => t.to_string(),
        None => format!("\0{}", crate::text::shown_os(s)),
    }
}

/// The order of relative paths in a sample: name by name from the top, each
/// name ordered exactly as in a listing ([`crate::paths::entry_order`]); a
/// folder comes right before what is inside it.
pub(crate) fn rel_order(a: &Path, b: &Path) -> Ordering {
    let mut x = a.components();
    let mut y = b.components();
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => match crate::paths::entry_order(p.as_os_str(), q.as_os_str()) {
                Ordering::Equal => {}
                o => return o,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_of_empty_input_is_the_known_value() {
        assert_eq!(
            hash_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hash_file_matches_hash_bytes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.bin");
        let data: Vec<u8> = (0..(CHUNK * 2 + 17)).map(|i| (i % 251) as u8).collect();
        fs::write(&p, &data).unwrap();
        assert_eq!(hash_file(&p).unwrap(), hash_bytes(&data));
    }

    #[test]
    fn bounded_manifest_gives_up_past_the_limit_instead_of_guessing() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        for i in 0..4 {
            fs::write(d.path().join(format!("sub/{i}.txt")), "x").unwrap();
        }
        // Five entries: the folder `sub` and four files.
        assert!(dir_manifest_bounded(d.path(), 5).unwrap().is_some());
        assert!(dir_manifest_bounded(d.path(), 4).unwrap().is_none());
        assert_eq!(
            dir_manifest_bounded(d.path(), 5).unwrap().unwrap(),
            dir_manifest(d.path()).unwrap()
        );
    }

    #[test]
    fn the_walk_that_stamps_a_folder_also_counts_it_and_says_when_it_stopped() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        for i in 0..4 {
            fs::write(d.path().join(format!("sub/{i}.txt")), "xy").unwrap();
        }
        let w = walk_folder(d.path(), 5);
        assert_eq!(w.manifest.unwrap(), Some(dir_manifest(d.path()).unwrap()));
        assert_eq!(
            (w.contents.files, w.contents.folders, w.contents.bytes),
            (4, 1, 8)
        );
        assert!(w.contents.complete);
        assert_eq!(w.contents.sample[0], "sub/");
        assert_eq!(w.contents.more, 0);
        // Over the limit: no stamp, and the counts are marked incomplete.
        let w = walk_folder(d.path(), 3);
        assert!(matches!(w.manifest, Ok(None)));
        assert!(!w.contents.complete);
        assert_eq!(w.contents.files + w.contents.folders, 3);
        assert_eq!(w.contents.more + w.contents.sample.len() as u64, 3);
    }

    #[test]
    fn sample_order_is_name_by_name_without_case_first() {
        let mut v = vec!["b", "A/z", "a", "A", "a b", "a/b", "B"];
        v.sort_by(|x, y| rel_order(Path::new(x), Path::new(y)));
        assert_eq!(v, ["A", "A/z", "a", "a/b", "a b", "B", "b"]);
    }

    #[test]
    fn manifest_changes_when_content_size_changes_and_not_when_folder_moves() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("sub/f.txt"), b"one").unwrap();
        let m1 = dir_manifest(&a).unwrap();
        let b = d.path().join("b");
        fs::rename(&a, &b).unwrap();
        assert_eq!(dir_manifest(&b).unwrap(), m1);
        fs::write(b.join("sub/f.txt"), b"one more").unwrap();
        assert_ne!(dir_manifest(&b).unwrap(), m1);
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    #[test]
    fn a_path_is_in_the_same_place_as_itself() {
        let p = Path::new("a/b");
        assert_eq!(rel_order(p, p), Ordering::Equal);
    }

    /// Windows reaches a name that ends in a dot only by a full path written
    /// as `\\?\`; without it the entry cannot be looked at.
    #[cfg(windows)]
    #[test]
    fn a_folder_with_an_entry_that_cannot_be_looked_at_gets_no_fingerprint() {
        let d = tempfile::tempdir().unwrap();
        let verbatim = fs::canonicalize(d.path()).unwrap();
        fs::write(verbatim.join("ends in a dot."), "x").unwrap();
        let plain = crate::git::plain(&verbatim);
        assert!(dir_manifest(&plain).is_err());
        fs::remove_file(verbatim.join("ends in a dot.")).unwrap();
        assert!(dir_manifest(&plain).is_ok());
    }

    /// A lock that another program holds on a file makes it opened but not
    /// read.
    #[cfg(windows)]
    #[test]
    fn a_file_locked_by_another_program_gets_no_fingerprint() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        fs::write(&p, "held").unwrap();
        let script = format!(
            "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock(0, 4); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
            p.to_string_lossy().replace('\'', "''")
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let file = hash_file(&p);
        let folder = dir_manifest(d.path());
        // Its input ends, so it ends by itself.
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(line.trim(), "held");
        assert!(file.is_err(), "{file:?}");
        // The folder's fingerprint needs no content, only sizes and times.
        assert!(folder.is_ok(), "{folder:?}");
    }
}

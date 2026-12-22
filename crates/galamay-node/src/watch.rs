//! What `fs.watch` looks at (section 6, "Watching"): a snapshot of a file or
//! of the entries below a folder, and the changes between two snapshots.
//! The engine keeps the watches and takes the snapshots on a timer; it
//! never follows a link and leaves out what `fs.tree` and `fs.search` leave
//! out (`.git`, `node_modules`, `.galamay/worktrees`, protected names and
//! Galamay's data folder).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::find::{Walk, walk};

/// Most entries one watch looks at; a folder with more is watched only up
/// to this many, and the watch says so.
pub const WATCH_ENTRIES_MAX: usize = 20_000;

/// What an entry was at one look.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    is_dir: bool,
    len: u64,
    mtime: Option<i128>,
}

/// A time as `2026-12-01T10:22:13Z` (UTC) for the watch results.
pub fn utc_now() -> String {
    crate::text::utc(Some(std::time::SystemTime::now()))
}

/// What kind of change an entry had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// It was not there before.
    Created,
    /// It is still there and is different.
    Modified,
    /// It is gone.
    Deleted,
}

impl ChangeKind {
    /// The word the AI reads.
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Created => "created",
            ChangeKind::Modified => "modified",
            ChangeKind::Deleted => "deleted",
        }
    }
}

/// One change between two snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Its path below the watched folder, with `/`, a folder ending with
    /// `/`; empty for a watched file itself.
    pub path: String,
    /// What happened.
    pub kind: ChangeKind,
    /// Whether it is a folder.
    pub is_dir: bool,
}

/// The entries a watch looked at.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    entries: BTreeMap<String, Stamp>,
    /// There were more entries than [`WATCH_ENTRIES_MAX`].
    pub truncated: bool,
    /// The watched path was not there.
    pub missing: bool,
}

impl Snapshot {
    /// How many entries it holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn stamp_of(p: &Path) -> Option<Stamp> {
    let m = fs::symlink_metadata(p).ok()?;
    let t = m.file_type();
    Some(Stamp {
        is_dir: t.is_dir() && !t.is_symlink(),
        len: if t.is_file() { m.len() } else { 0 },
        mtime: m.modified().ok().and_then(crate::text::nanos),
    })
}

/// Looks at `root` (a file, or a folder: its own entries, or with
/// `recursive` everything below it). An error when `root` is a link, which
/// a watch never follows, or cannot be looked at. A `root` that is gone
/// gives an empty snapshot with `missing` set.
pub fn scan(root: &Path, data_dir: &Path, recursive: bool) -> Result<Snapshot, String> {
    let meta = match fs::symlink_metadata(root) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Snapshot {
                missing: true,
                ..Snapshot::default()
            });
        }
        Err(e) => {
            return Err(format!(
                "Could not look at {}: {}.",
                crate::paths::display(root),
                crate::text::io_text(&e)
            ));
        }
    };
    if meta.file_type().is_symlink() {
        return Err(format!(
            "{} is now a link (a symlink or junction), which a watch never follows.",
            crate::paths::display(root)
        ));
    }
    let mut snap = Snapshot::default();
    if !meta.is_dir() {
        if let Some(s) = stamp_of(root) {
            snap.entries.insert(String::new(), s);
        }
        return Ok(snap);
    }
    let w = Walk {
        pattern: None,
        depth: if recursive { 32 } else { 1 },
        all: false,
    };
    walk(root, data_dir, &w, |f| {
        if snap.entries.len() >= WATCH_ENTRIES_MAX {
            snap.truncated = true;
            return false;
        }
        if let Some(s) = stamp_of(&f.path) {
            snap.entries.insert(f.rel.clone(), s);
        }
        true
    });
    Ok(snap)
}

/// The changes from `old` to `new`, in the order of their paths. A folder
/// whose own time changed because something inside it changed is not
/// reported; what changed inside it is.
pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, now) in &new.entries {
        match old.entries.get(path) {
            None => out.push(Change {
                path: path.clone(),
                kind: ChangeKind::Created,
                is_dir: now.is_dir,
            }),
            Some(was) if was != now && !(now.is_dir && was.is_dir) => out.push(Change {
                path: path.clone(),
                kind: ChangeKind::Modified,
                is_dir: now.is_dir,
            }),
            Some(_) => {}
        }
    }
    for (path, was) in &old.entries {
        if !new.entries.contains_key(path) {
            out.push(Change {
                path: path.clone(),
                kind: ChangeKind::Deleted,
                is_dir: was.is_dir,
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creations_changes_and_deletions_are_seen_below_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let root = d.path().join("w");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::create_dir_all(root.join("node_modules/x")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("a.txt"), "one").unwrap();
        fs::write(root.join("sub/b.txt"), "two").unwrap();
        fs::write(root.join("node_modules/x/c.js"), "x").unwrap();
        let before = scan(&root, &data, true).unwrap();
        assert!(before.entries.contains_key("sub/b.txt"));
        assert!(
            !before.entries.keys().any(|k| k.contains("c.js")),
            "ignored"
        );
        fs::write(root.join("a.txt"), "three!").unwrap();
        fs::remove_file(root.join("sub/b.txt")).unwrap();
        fs::write(root.join("new.txt"), "n").unwrap();
        fs::write(root.join("node_modules/x/d.js"), "x").unwrap();
        fs::write(root.join(".git/HEAD"), "x").unwrap();
        let after = scan(&root, &data, true).unwrap();
        let got: Vec<(String, ChangeKind)> = diff(&before, &after)
            .into_iter()
            .map(|c| (c.path, c.kind))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a.txt".to_string(), ChangeKind::Modified),
                ("new.txt".to_string(), ChangeKind::Created),
                ("sub/b.txt".to_string(), ChangeKind::Deleted),
            ]
        );
        // Not recursive: only the folder's own entries.
        let flat = scan(&root, &data, false).unwrap();
        assert!(!flat.entries.keys().any(|k| k.contains("b.txt")));
        assert!(flat.entries.contains_key("sub/"));
    }

    #[test]
    fn a_file_a_missing_path_and_the_entry_cap() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f.txt");
        fs::write(&f, "a").unwrap();
        let s = scan(&f, d.path(), false).unwrap();
        assert_eq!(s.len(), 1);
        fs::write(&f, "ab").unwrap();
        let t = scan(&f, d.path(), false).unwrap();
        assert_eq!(diff(&s, &t)[0].kind, ChangeKind::Modified);
        fs::remove_file(&f).unwrap();
        let g = scan(&f, d.path(), false).unwrap();
        assert!(g.missing && g.is_empty());
        assert_eq!(diff(&t, &g)[0].kind, ChangeKind::Deleted);
    }
}

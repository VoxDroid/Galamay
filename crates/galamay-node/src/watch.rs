//! What `fs.watch` looks at (section 6, "Watching"): a snapshot of a file or
//! of the entries below a folder, and the changes between two snapshots.
//! The engine keeps the watches and takes the snapshots on a timer; it
//! never follows a link and leaves out what `fs.tree` and `fs.search` leave
//! out (`.git`, `node_modules`, `.galamay/worktrees`, protected names and
//! Galamay's data folder).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::find::{Walk, walk};
use crate::paths::entry_order;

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
    /// The last entry looked at in a folder with more.
    end: Option<String>,
}

impl Snapshot {
    /// How many entries it holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the look went as far as `path`: what comes later in a folder
    /// too large to be looked at whole may be there or not.
    fn reached(&self, path: &str) -> bool {
        self.end
            .as_deref()
            .is_none_or(|end| walk_order(path, end).is_le())
    }

    /// Whether it holds none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The order in which a walk comes to two entries: a folder before what is in
/// it, names in listing order.
fn walk_order(a: &str, b: &str) -> Ordering {
    let parts = |p: &str| -> Vec<String> {
        p.trim_end_matches('/')
            .split('/')
            .map(str::to_owned)
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    a.iter()
        .zip(&b)
        .map(|(x, y)| entry_order(x.as_ref(), y.as_ref()))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

fn stamp(m: &fs::Metadata) -> Stamp {
    let t = m.file_type();
    Stamp {
        is_dir: t.is_dir() && !t.is_symlink(),
        len: if t.is_file() { m.len() } else { 0 },
        mtime: m.modified().ok().and_then(crate::text::nanos),
    }
}

/// `None` when the entry is gone since it was listed.
fn stamp_of(p: &Path) -> Option<Stamp> {
    crate::fault::at("watch.stat", p)
        .and_then(|()| fs::symlink_metadata(p))
        .ok()
        .map(|m| stamp(&m))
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
        snap.entries.insert(String::new(), stamp(&meta));
        return Ok(snap);
    }
    let w = Walk {
        pattern: None,
        depth: if recursive { 32 } else { 1 },
        all: false,
    };
    let mut last = String::new();
    walk(root, data_dir, &w, |f| {
        if snap.entries.len() >= WATCH_ENTRIES_MAX {
            snap.truncated = true;
            snap.end = Some(std::mem::take(&mut last));
            return false;
        }
        last.clone_from(&f.rel);
        if let Some(s) = stamp_of(&f.path) {
            snap.entries.insert(f.rel.clone(), s);
        }
        true
    });
    Ok(snap)
}

/// The changes from `old` to `new`, in the order of their paths. A folder
/// whose own time changed because something inside it changed is not
/// reported; what changed inside it is. In a folder too large to be looked at
/// whole, an entry that only came into view, or went out of it, did not change.
pub fn diff(old: &Snapshot, new: &Snapshot) -> Vec<Change> {
    let mut out = Vec::new();
    for (path, now) in &new.entries {
        match old.entries.get(path) {
            None if !old.reached(path) => {}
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
        if !new.entries.contains_key(path) && new.reached(path) {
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

#[cfg(test)]
mod last_tests {
    use super::*;

    #[test]
    fn a_walk_comes_to_a_folder_before_what_is_in_it_and_to_names_in_order() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        for dir in ["a", "A2", "b.d", "b"] {
            fs::create_dir(d.path().join(dir)).unwrap();
            fs::write(d.path().join(dir).join("x"), "").unwrap();
        }
        for file in ["a b", "a.txt", "Z", "z10", "z9"] {
            fs::write(d.path().join(file), "").unwrap();
        }
        let mut seen: Vec<String> = Vec::new();
        let all = Walk {
            pattern: None,
            depth: 9,
            all: true,
        };
        walk(d.path(), data.path(), &all, |f| {
            seen.push(f.rel.clone());
            true
        });
        assert_eq!(seen.len(), 13);
        for (i, a) in seen.iter().enumerate() {
            for (j, b) in seen.iter().enumerate() {
                assert_eq!(walk_order(a, b), i.cmp(&j), "{a} and {b}");
            }
        }
    }

    #[test]
    fn what_only_came_into_view_or_went_out_of_it_did_not_change() {
        let stamp = |len| Stamp {
            is_dir: false,
            len,
            mtime: None,
        };
        let look = |names: &[&str], end: Option<&str>| Snapshot {
            entries: names.iter().map(|n| ((*n).to_owned(), stamp(1))).collect(),
            truncated: end.is_some(),
            missing: false,
            end: end.map(str::to_owned),
        };
        let told = |old: &Snapshot, new: &Snapshot| -> Vec<String> {
            diff(old, new)
                .iter()
                .map(|c| format!("{} {}", c.kind.as_str(), c.path))
                .collect()
        };
        let before = look(&["b", "c", "d"], Some("d"));
        // A new one pushes the last out of view.
        let more = look(&["a", "b", "c"], Some("c"));
        assert_eq!(told(&before, &more), ["created a"]);
        // It goes, and the last comes back into view.
        assert_eq!(told(&more, &before), ["deleted a"]);
        // The folder is small enough again.
        let whole = look(&["b", "d", "e"], None);
        assert_eq!(told(&before, &whole), ["deleted c"]);
        assert_eq!(told(&whole, &before), ["created c"]);
    }

    #[test]
    fn a_folder_in_the_place_of_a_file_is_a_change() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let x = d.path().join("x");
        fs::write(&x, "a file").unwrap();
        let before = scan(d.path(), data.path(), false).unwrap();
        fs::remove_file(&x).unwrap();
        fs::create_dir(&x).unwrap();
        let after = scan(d.path(), data.path(), false).unwrap();
        let told: Vec<(String, ChangeKind)> = diff(&before, &after)
            .into_iter()
            .map(|c| (c.path, c.kind))
            .collect();
        assert_eq!(
            told,
            [
                ("x".to_owned(), ChangeKind::Deleted),
                ("x/".to_owned(), ChangeKind::Created),
            ]
        );
    }

    #[test]
    fn a_folder_that_changed_only_because_something_inside_did_is_not_told() {
        let d = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        let before = scan(d.path(), data.path(), true).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        fs::write(d.path().join("sub").join("new"), "x").unwrap();
        let after = scan(d.path(), data.path(), true).unwrap();
        let told: Vec<String> = diff(&before, &after).into_iter().map(|c| c.path).collect();
        assert_eq!(told, ["sub/new"]);
    }

    #[test]
    fn an_entry_that_goes_away_while_the_folder_is_looked_at_is_left_out() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a"), "a").unwrap();
        fs::write(d.path().join("b"), "b").unwrap();
        let data = tempfile::tempdir().unwrap();
        let whole = scan(d.path(), data.path(), false).unwrap();
        let cut = {
            let gone = d.path().join("a");
            let _gone = crate::fault::arm("watch.stat", &gone, 0, std::io::ErrorKind::NotFound);
            scan(d.path(), data.path(), false).unwrap()
        };
        let seen: Vec<&String> = cut.entries.keys().collect();
        assert_eq!(seen, ["b"]);
        let changes = diff(&whole, &cut);
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].path.as_str(), changes[0].kind),
            ("a", ChangeKind::Deleted)
        );
    }

    #[test]
    fn a_file_that_became_a_folder_of_the_same_key_is_a_change() {
        // A walk names a folder with a `/`, so only an entry that was one
        // thing when listed and another when looked at gets here.
        let one = |is_dir: bool| Snapshot {
            entries: BTreeMap::from([(
                "a".to_owned(),
                Stamp {
                    is_dir,
                    len: 0,
                    mtime: None,
                },
            )]),
            ..Snapshot::default()
        };
        let changes = diff(&one(false), &one(true));
        assert_eq!(changes.len(), 1);
        assert_eq!(
            (changes[0].path.as_str(), changes[0].kind, changes[0].is_dir),
            ("a", ChangeKind::Modified, true)
        );
        // A folder that stayed one is not reported for its own time.
        assert!(diff(&one(true), &one(true)).is_empty());
    }
}

//! A list the user keeps in one JSON file of the data folder: read once, held
//! in memory, checked and replaced whole. Used by the prompt library and the
//! user's own commands.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Larger than any list the rules allow.
const FILE_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// What tells one kind of list from another.
pub(crate) struct Kind<T> {
    /// What the user calls it ("saved prompts").
    pub what: &'static str,
    /// The file in the data folder.
    pub file: &'static str,
    /// What a file that cannot be read is kept as when a new list is saved.
    pub damaged: &'static str,
    /// The rules of a list.
    pub check: fn(&[T]) -> Result<(), String>,
    /// What a new install starts with.
    pub starters: fn() -> Vec<T>,
}

/// One list, shared by the engine's API and its core.
pub(crate) struct ListStore<T: 'static> {
    kind: &'static Kind<T>,
    dir: Option<PathBuf>,
    list: Arc<Mutex<Vec<T>>>,
    /// The file could not be read at the start, so what it holds is not in
    /// `list`: it is put aside before anything is written, even when it can
    /// be read again by then.
    unread: Arc<AtomicBool>,
}

impl<T> Clone for ListStore<T> {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            dir: self.dir.clone(),
            list: self.list.clone(),
            unread: self.unread.clone(),
        }
    }
}

impl<T: Clone + Serialize + DeserializeOwned> ListStore<T> {
    /// An empty list and no file.
    pub(crate) fn none(kind: &'static Kind<T>) -> Self {
        Self {
            kind,
            dir: None,
            list: Arc::new(Mutex::new(Vec::new())),
            unread: Arc::default(),
        }
    }

    /// Reads the file. Without one, the starters; a file that cannot be read
    /// gives an empty list and a warning.
    pub(crate) fn open(kind: &'static Kind<T>, dir: &Path) -> (Self, Option<String>) {
        let (list, warning) = match read(kind, &dir.join(kind.file)) {
            Ok(Some(l)) => (l, None),
            Ok(None) => ((kind.starters)(), None),
            Err(e) => (
                Vec::new(),
                Some(format!(
                    "Your {} could not be read ({e}). The file is kept as {} when you save new ones.",
                    kind.what, kind.damaged
                )),
            ),
        };
        (
            Self {
                kind,
                dir: Some(dir.to_path_buf()),
                list: Arc::new(Mutex::new(list)),
                unread: Arc::new(AtomicBool::new(warning.is_some())),
            },
            warning,
        )
    }

    /// The list, in the user's order.
    pub(crate) fn list(&self) -> Vec<T> {
        self.list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Checks and saves a new list in place of the old one.
    pub(crate) fn set(&self, new: Vec<T>) -> Result<(), String> {
        (self.kind.check)(&new)?;
        let mut list = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(dir) = &self.dir {
            let what = self.kind.what;
            let file = dir.join(self.kind.file);
            let unread = self.unread.load(Ordering::Relaxed) && file.exists();
            if unread || read(self.kind, &file).is_err() {
                // Kept for the user; a failure here must not lose it.
                put_aside(dir, self.kind.file, self.kind.damaged).map_err(|e| {
                    format!("the damaged file of your {what} could not be put aside ({e})")
                })?;
            }
            let tmp = dir.join(format!("{}.tmp", self.kind.file));
            serde_json::to_vec_pretty(&new)
                .map_err(std::io::Error::from)
                .and_then(|bytes| std::fs::write(&tmp, bytes))
                .and_then(|()| std::fs::rename(&tmp, &file))
                .map_err(|e| format!("your {what} could not be saved ({e})"))?;
        }
        self.unread.store(false, Ordering::Relaxed);
        *list = new;
        Ok(())
    }
}

/// Renames `file` in `dir`, which could not be read, so that saving a new one
/// does not lose what the user had in it. No file is no error.
pub(crate) fn put_aside(dir: &Path, file: &str, damaged: &str) -> std::io::Result<()> {
    match std::fs::rename(dir.join(file), free_name(dir, damaged)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// `name` in `dir`, or the first of `name-2`, `name-3`, ... that is free, so
/// a file put aside earlier stays.
pub(crate) fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, "json"));
    (2..)
        .map(|n| dir.join(format!("{stem}-{n}.{ending}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// The list in `file`; `None` when there is no file.
fn read<T: DeserializeOwned>(kind: &Kind<T>, file: &Path) -> Result<Option<Vec<T>>, String> {
    match std::fs::metadata(file) {
        Ok(m) if m.len() > FILE_MAX_BYTES => return Err("the file is too large".into()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let list: Vec<T> = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    (kind.check)(&list)?;
    Ok(Some(list))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    static NUMBERS: Kind<u8> = Kind {
        what: "numbers",
        file: "n.json",
        damaged: "n.damaged.json",
        check: |_| Ok(()),
        starters: Vec::new,
    };

    #[test]
    fn a_file_that_could_not_be_read_is_put_aside_even_when_it_can_be_read_later() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("n.json");
        let text = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        std::fs::write(&file, "damaged").unwrap();
        let (store, warning) = ListStore::open(&NUMBERS, dir.path());
        assert!(warning.is_some());
        // What made it unreadable has passed.
        std::fs::write(&file, "[1,2]").unwrap();
        store.set(vec![3]).unwrap();
        assert_eq!(text("n.damaged.json"), "[1,2]");
        store.set(vec![4]).unwrap();
        assert_eq!(text("n.damaged.json"), "[1,2]");
        // A second damaged file does not take the place of the first.
        std::fs::write(&file, "again").unwrap();
        store.set(vec![5]).unwrap();
        assert_eq!(text("n.damaged.json"), "[1,2]");
        assert_eq!(text("n.damaged-2.json"), "again");
        assert_eq!(ListStore::open(&NUMBERS, dir.path()).0.list(), [5]);
    }
}

#[cfg(test)]
mod rest_tests;

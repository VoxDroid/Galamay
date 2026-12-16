//! A list the user keeps in one JSON file of the data folder: read once, held
//! in memory, checked and replaced whole. Used by the prompt library and the
//! user's own commands.

use std::path::{Path, PathBuf};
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
}

impl<T> Clone for ListStore<T> {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind,
            dir: self.dir.clone(),
            list: self.list.clone(),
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
            if read(self.kind, &file).is_err() {
                // Kept for the user; a failure here must not lose it.
                std::fs::rename(&file, dir.join(self.kind.damaged)).map_err(|e| {
                    format!("the damaged file of your {what} could not be put aside ({e})")
                })?;
            }
            let tmp = dir.join(format!("{}.tmp", self.kind.file));
            let bytes = serde_json::to_vec_pretty(&new).map_err(|e| e.to_string())?;
            std::fs::write(&tmp, bytes)
                .and_then(|()| std::fs::rename(&tmp, &file))
                .map_err(|e| format!("your {what} could not be saved ({e})"))?;
        }
        *list = new;
        Ok(())
    }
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

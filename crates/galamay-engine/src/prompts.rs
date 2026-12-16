//! The prompt library (section 6, "Prompt library"): texts the user keeps to
//! send to an AI again, each under a short name. The extension puts one into
//! the message box, or takes `/name` at the start of the user's message for
//! it. Only the user changes them, in the desktop app; the AI never sees the
//! list, only a text the user sends.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub use galamay_protocol::wire::SavedPrompt;
use galamay_protocol::wire::{MAX_PROMPTS, MAX_PROMPTS_CHARS, check_prompts};

/// The file in the data folder.
pub const PROMPTS_FILE: &str = "prompts.json";
/// What a file that cannot be read is kept as when a new list is saved.
const DAMAGED_FILE: &str = "prompts.damaged.json";
/// Larger than any list the rules allow.
const FILE_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// What a new install starts with.
fn starters() -> Vec<SavedPrompt> {
    [
        (
            "explain",
            "Read the project in the granted folder and explain it to me: what it does, how it is built, and which files matter most. Change nothing.\n\n{input}",
        ),
        (
            "review",
            "Review the changes that are not committed yet (git.status and git.diff). Look for mistakes, missing cases and anything that could break. List what you find, the most serious first, with the file and line. Change nothing.\n\n{input}",
        ),
        (
            "tests",
            "Run the tests of this project. If one fails, find out why, fix the cause and run them again. Tell me what was wrong.\n\n{input}",
        ),
        (
            "handoff",
            "This chat is getting long, so I will go on in a new one. Save what the next chat needs with notes.write for the project's folder: the goal, what is done, what is left, the decisions we made and why, and the files that matter. Keep it under 5,000 bytes. Then tell me in one line that it is saved.\n\n{input}",
        ),
        (
            "resume",
            "Go on with the work of an earlier chat. Read its notes with notes.read for the project's folder, look at the files they name, tell me in a few lines where things stand, and then do the next step.\n\n{input}",
        ),
    ]
    .into_iter()
    .map(|(name, text)| SavedPrompt {
        name: name.into(),
        text: text.into(),
    })
    .collect()
}

/// The user's prompts, shared by the engine's API and its core.
#[derive(Clone)]
pub(crate) struct Prompts {
    dir: Option<PathBuf>,
    list: Arc<Mutex<Vec<SavedPrompt>>>,
}

impl Prompts {
    /// No prompts and no file.
    pub(crate) fn none() -> Self {
        Self {
            dir: None,
            list: Arc::default(),
        }
    }

    /// Reads the file. Without one, the starters; a file that cannot be read
    /// gives an empty list and a warning.
    pub(crate) fn open(dir: &Path) -> (Self, Option<String>) {
        let (list, warning) = match read(&dir.join(PROMPTS_FILE)) {
            Ok(Some(l)) => (l, None),
            Ok(None) => (starters(), None),
            Err(e) => (
                Vec::new(),
                Some(format!(
                    "Your saved prompts could not be read ({e}). The file is kept as {DAMAGED_FILE} when you save new ones."
                )),
            ),
        };
        (
            Self {
                dir: Some(dir.to_path_buf()),
                list: Arc::new(Mutex::new(list)),
            },
            warning,
        )
    }

    /// The prompts, in the user's order.
    pub(crate) fn list(&self) -> Vec<SavedPrompt> {
        self.list
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Checks and saves a new list in place of the old one.
    pub(crate) fn set(&self, new: Vec<SavedPrompt>) -> Result<(), String> {
        check_prompts(&new)?;
        let mut list = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(dir) = &self.dir {
            let file = dir.join(PROMPTS_FILE);
            if read(&file).is_err() {
                // Kept for the user; a failure here must not lose it.
                std::fs::rename(&file, dir.join(DAMAGED_FILE)).map_err(|e| {
                    format!("the damaged file of prompts could not be put aside ({e})")
                })?;
            }
            let tmp = dir.join(format!("{PROMPTS_FILE}.tmp"));
            let bytes = serde_json::to_vec_pretty(&new).map_err(|e| e.to_string())?;
            std::fs::write(&tmp, bytes)
                .and_then(|()| std::fs::rename(&tmp, &file))
                .map_err(|e| format!("the prompts could not be saved ({e})"))?;
        }
        *list = new;
        Ok(())
    }
}

/// The list in `file`; `None` when there is no file.
fn read(file: &Path) -> Result<Option<Vec<SavedPrompt>>, String> {
    match std::fs::metadata(file) {
        Ok(m) if m.len() > FILE_MAX_BYTES => return Err("the file is too large".into()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let list: Vec<SavedPrompt> = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    check_prompts(&list)?;
    Ok(Some(list))
}

// The limits keep one `settings` message well inside a frame.
const _: () = assert!(MAX_PROMPTS_CHARS * 6 + MAX_PROMPTS * 100 < 1024 * 1024);

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn one(name: &str, text: &str) -> SavedPrompt {
        SavedPrompt {
            name: name.into(),
            text: text.into(),
        }
    }

    #[test]
    fn starters_are_there_until_the_user_saves_a_list() {
        let dir = tempfile::tempdir().unwrap();
        let (p, w) = Prompts::open(dir.path());
        assert!(w.is_none());
        check_prompts(&p.list()).unwrap();
        assert!(p.list().iter().any(|x| x.name == "handoff"));
        p.set(Vec::new()).unwrap();
        // An empty list is the user's choice and stays empty.
        assert!(Prompts::open(dir.path()).0.list().is_empty());
        p.set(vec![one("a", "line 1\nline 2")]).unwrap();
        assert_eq!(
            Prompts::open(dir.path()).0.list(),
            vec![one("a", "line 1\nline 2")]
        );
    }

    #[test]
    fn a_bad_list_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = Prompts::open(dir.path());
        p.set(vec![one("a", "x")]).unwrap();
        for bad in [
            vec![one("A b", "x")],
            vec![one("", "x")],
            vec![one("a", " \n")],
            vec![one("a", "x\u{0}y")],
            vec![one("a", "x"), one("a", "y")],
            vec![one("a", &"x".repeat(8_001))],
        ] {
            assert!(p.set(bad.clone()).is_err(), "{bad:?}");
        }
        assert_eq!(p.list(), vec![one("a", "x")]);
    }

    #[test]
    fn a_damaged_file_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(PROMPTS_FILE), "[{").unwrap();
        let (p, w) = Prompts::open(dir.path());
        assert!(p.list().is_empty() && w.is_some());
        p.set(vec![one("a", "x")]).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(DAMAGED_FILE)).unwrap(),
            "[{"
        );
    }
}

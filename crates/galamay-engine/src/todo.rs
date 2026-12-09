//! The AI's task list of each chat (section 6, `todo.write` and
//! `todo.read`), kept in `todos.json` in the data folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

/// The file the lists are kept in.
pub(crate) const TODOS_FILE: &str = "todos.json";
/// Most chats whose list is kept; the one written longest ago goes first.
const CHATS_MAX: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// Each chat with its items (text, status), the latest written last.
    chats: Vec<(String, Vec<(String, String)>)>,
}

/// The lists, shared by the engine's jobs.
#[derive(Debug, Clone)]
pub(crate) struct Todos {
    file: Option<PathBuf>,
    saved: Arc<Mutex<Saved>>,
}

impl Default for Todos {
    fn default() -> Self {
        Todos {
            file: None,
            saved: Arc::new(Mutex::new(Saved::default())),
        }
    }
}

impl Todos {
    /// Opens the lists kept in `dir`; a missing or unreadable file starts
    /// empty.
    pub(crate) fn open(dir: &Path) -> Todos {
        let file = dir.join(TODOS_FILE);
        let saved = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok())
            .unwrap_or_default();
        Todos {
            file: Some(file),
            saved: Arc::new(Mutex::new(saved)),
        }
    }

    /// Replaces the list of `chat` and returns it as text.
    pub(crate) fn write(&self, chat: &str, items: Vec<(String, String)>) -> String {
        let mut g = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.chats.retain(|(c, _)| c != chat);
        g.chats.push((chat.to_string(), items.clone()));
        let extra = g.chats.len().saturating_sub(CHATS_MAX);
        g.chats.drain(..extra);
        if let Some(f) = &self.file {
            if let Ok(data) = serde_json::to_vec(&*g) {
                let tmp = f.with_extension("json.tmp");
                if std::fs::write(&tmp, data).is_ok() {
                    let _ = std::fs::rename(&tmp, f);
                }
            }
        }
        format!("The task list now reads:\n{}", shown(&items))
    }

    /// The list of `chat` as text.
    pub(crate) fn read(&self, chat: &str) -> String {
        let g = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match g.chats.iter().find(|(c, _)| c == chat) {
            Some((_, items)) => format!("Your task list:\n{}", shown(items)),
            None => "You have no task list in this chat yet; todo.write makes one.".into(),
        }
    }
}

fn shown(items: &[(String, String)]) -> String {
    let done = items.iter().filter(|(_, s)| s == "done").count();
    let mut out: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, (t, s))| {
            let mark = match s.as_str() {
                "done" => "[x]",
                "doing" => "[>]",
                _ => "[ ]",
            };
            format!("{}. {mark} {t}", i + 1)
        })
        .collect();
    out.push(format!("{done} of {} done.", items.len()));
    out.join("\n")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_kept_per_chat_and_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let t = Todos::open(dir.path());
        let text = t.write(
            "a",
            vec![
                ("Read the code".into(), "done".into()),
                ("Fix the bug".into(), "doing".into()),
                ("Run the tests".into(), "todo".into()),
            ],
        );
        assert!(text.contains("1. [x] Read the code"), "{text}");
        assert!(text.contains("2. [>] Fix the bug"), "{text}");
        assert!(text.ends_with("1 of 3 done."), "{text}");
        assert!(t.read("b").contains("no task list"));
        let t = Todos::open(dir.path());
        assert!(t.read("a").contains("3. [ ] Run the tests"));
    }
}

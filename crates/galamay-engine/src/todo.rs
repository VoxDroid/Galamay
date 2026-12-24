//! The AI's task list of each chat (section 6, `todo.write` and
//! `todo.read`), kept in `todos.json` in the data folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use galamay_protocol::wire::ChatLabel;
use serde::{Deserialize, Serialize};

/// The file the lists are kept in.
pub(crate) const TODOS_FILE: &str = "todos.json";
/// Most chats whose list is kept; the one written longest ago goes first.
const CHATS_MAX: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// Each chat with its items (text, status), the latest written last.
    chats: Vec<(String, Vec<(String, String)>)>,
    /// Each chat as people read it (site and title), when last written.
    #[serde(default)]
    labels: std::collections::HashMap<String, ChatLabel>,
}

/// One chat's task list, as the desktop app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoList {
    /// The chat, with its site and title when the list was last written.
    pub chat: ChatLabel,
    /// The items: text and status (`todo`, `doing` or `done`).
    pub items: Vec<TodoItem>,
}

/// One item of a task list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoItem {
    /// What to do.
    pub text: String,
    /// `todo`, `doing` or `done`.
    pub status: String,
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
    /// Opens the lists kept in `dir`; a missing file starts empty, and so
    /// does one that cannot be read, which is put aside.
    pub(crate) fn open(dir: &Path) -> Todos {
        let file = dir.join(TODOS_FILE);
        let read = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Saved>(&b).ok());
        if read.is_none() {
            // Best effort: without it the next list replaces the file.
            let _ = crate::liststore::put_aside(dir, TODOS_FILE, "todos.damaged.json");
        }
        let saved = read.unwrap_or_default();
        Todos {
            file: Some(file),
            saved: Arc::new(Mutex::new(saved)),
        }
    }

    /// Replaces the list of `chat` and returns it as text.
    pub(crate) fn write(
        &self,
        chat: &str,
        label: &ChatLabel,
        items: Vec<(String, String)>,
    ) -> String {
        let mut g = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.chats.retain(|(c, _)| c != chat);
        g.chats.push((chat.to_string(), items.clone()));
        g.labels.insert(chat.to_string(), label.clone());
        let extra = g.chats.len().saturating_sub(CHATS_MAX);
        g.chats.drain(..extra);
        let kept: std::collections::HashSet<String> =
            g.chats.iter().map(|(c, _)| c.clone()).collect();
        g.labels.retain(|c, _| kept.contains(c));
        if let Some(f) = &self.file {
            let tmp = f.with_extension("json.tmp");
            // A list that cannot be kept is still shown and held.
            let _ = serde_json::to_vec(&*g)
                .map_err(std::io::Error::from)
                .and_then(|data| std::fs::write(&tmp, data))
                .and_then(|()| std::fs::rename(&tmp, f));
        }
        format!("The task list now reads:\n{}", shown(&items))
    }

    /// Every chat's list, the one written most recently first.
    pub(crate) fn lists(&self) -> Vec<TodoList> {
        let g = self
            .saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.chats
            .iter()
            .rev()
            .map(|(c, items)| TodoList {
                chat: g.labels.get(c).cloned().unwrap_or_else(|| ChatLabel {
                    chat: c.clone(),
                    ..ChatLabel::default()
                }),
                items: items
                    .iter()
                    .map(|(text, status)| TodoItem {
                        text: text.clone(),
                        status: status.clone(),
                    })
                    .collect(),
            })
            .collect()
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
        let label = ChatLabel {
            chat: "a".into(),
            site_name: Some("ChatGPT".into()),
            ..ChatLabel::default()
        };
        let text = t.write(
            "a",
            &label,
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

    #[test]
    fn a_damaged_file_is_kept_when_a_new_list_is_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(TODOS_FILE), "{\"chats\": [").unwrap();
        let t = Todos::open(dir.path());
        assert!(t.read("a").contains("no task list"));
        t.write(
            "a",
            &ChatLabel::default(),
            vec![("New".into(), "todo".into())],
        );
        let old = std::fs::read_to_string(dir.path().join("todos.damaged.json")).unwrap();
        assert_eq!(old, "{\"chats\": [");
        assert!(Todos::open(dir.path()).read("a").contains("New"));
    }
}

#[cfg(test)]
mod rest_tests;

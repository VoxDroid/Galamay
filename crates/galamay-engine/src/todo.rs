//! The AI's task list of each chat (section 6, `todo.write` and
//! `todo.read`) and of each task that wrote one, kept in `todos.json` in the
//! data folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use galamay_protocol::wire::{ChatLabel, TaskTodo, TaskTodoItem, TodoStatus};
use serde::{Deserialize, Serialize};

use crate::mapping::clip;
use galamay_protocol::wire::{MAX_TODO_ITEMS, MAX_TODO_TEXT_CHARS};

/// The file the lists are kept in.
pub(crate) const TODOS_FILE: &str = "todos.json";
/// Most chats whose list is kept; the one written longest ago goes first.
const CHATS_MAX: usize = 200;
/// Most tasks whose list is kept; the one written longest ago goes first.
const TASKS_MAX: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    /// Each chat with its items (text, status), the latest written last.
    chats: Vec<(String, Vec<(String, String)>)>,
    /// Each chat as people read it (site and title), when last written.
    #[serde(default)]
    labels: std::collections::HashMap<String, ChatLabel>,
    /// The task that wrote each chat's list last.
    #[serde(default)]
    writers: std::collections::HashMap<String, String>,
    /// Each task with its chat and the list as it last wrote it, the latest
    /// written last.
    #[serde(default)]
    tasks: Vec<TaskList>,
}

/// A task, its chat, and the items (text, status) it last wrote.
type TaskList = (String, String, Vec<(String, String)>);

/// One chat's task list, as the desktop app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TodoList {
    /// The chat, with its site and title when the list was last written.
    pub chat: ChatLabel,
    /// The task that wrote it last, when that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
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

/// How far a task's list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TodoCount {
    /// Items marked done.
    pub done: u32,
    /// Items in all.
    pub total: u32,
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

    /// Replaces the list of `chat`, which `task` wrote, and returns it as
    /// text.
    pub(crate) fn write(
        &self,
        chat: &str,
        task: &str,
        label: &ChatLabel,
        items: Vec<(String, String)>,
    ) -> String {
        let mut g = self.lock();
        g.chats.retain(|(c, _)| c != chat);
        g.chats.push((chat.to_string(), items.clone()));
        g.writers.insert(chat.to_string(), task.to_string());
        g.tasks.retain(|(t, _, _)| t != task);
        g.tasks
            .push((task.to_string(), chat.to_string(), items.clone()));
        g.labels.insert(chat.to_string(), label.clone());
        let extra = g.chats.len().saturating_sub(CHATS_MAX);
        g.chats.drain(..extra);
        let extra = g.tasks.len().saturating_sub(TASKS_MAX);
        g.tasks.drain(..extra);
        let kept: std::collections::HashSet<String> =
            g.chats.iter().map(|(c, _)| c.clone()).collect();
        g.writers.retain(|c, _| kept.contains(c));
        let of_tasks: std::collections::HashSet<String> =
            g.tasks.iter().map(|(_, c, _)| c.clone()).collect();
        g.labels
            .retain(|c, _| kept.contains(c) || of_tasks.contains(c));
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
        let g = self.lock();
        g.chats
            .iter()
            .rev()
            .map(|(c, items)| listed(&g, c, g.writers.get(c), items))
            .collect()
    }

    /// The list as `task` last wrote it.
    pub(crate) fn of_task(&self, task: &str) -> Option<TodoList> {
        let g = self.lock();
        g.tasks
            .iter()
            .find(|(t, _, _)| t == task)
            .map(|(t, c, items)| listed(&g, c, Some(t), items))
    }

    /// How far the list of every task that wrote one is, by task.
    pub(crate) fn counts(&self) -> std::collections::HashMap<String, TodoCount> {
        let number = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        self.lock()
            .tasks
            .iter()
            .map(|(t, _, items)| {
                let done = items.iter().filter(|(_, s)| s == "done").count();
                let count = TodoCount {
                    done: number(done),
                    total: number(items.len()),
                };
                (t.clone(), count)
            })
            .collect()
    }

    /// The list of `task` as `task_state` carries it, within the wire's
    /// limits; secrets are masked when `mask` is set. `None` for a task
    /// without a list.
    pub(crate) fn for_wire(&self, task: &str, mask: bool) -> Option<TaskTodo> {
        let list = self.of_task(task)?;
        let items: Vec<TaskTodoItem> = list
            .items
            .into_iter()
            .take(MAX_TODO_ITEMS)
            .map(|i| {
                let text = if mask {
                    crate::mask::mask(&i.text).0
                } else {
                    i.text
                };
                TaskTodoItem {
                    text: clip(&text, MAX_TODO_TEXT_CHARS),
                    status: match i.status.as_str() {
                        "done" => TodoStatus::Done,
                        "doing" => TodoStatus::Doing,
                        _ => TodoStatus::Todo,
                    },
                }
            })
            .filter(|i| !i.text.is_empty())
            .collect();
        (!items.is_empty()).then_some(TaskTodo { items })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Saved> {
        self.saved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The list of `chat` as text.
    pub(crate) fn read(&self, chat: &str) -> String {
        let g = self.lock();
        match g.chats.iter().find(|(c, _)| c == chat) {
            Some((_, items)) => format!("Your task list:\n{}", shown(items)),
            None => "You have no task list in this chat yet; todo.write makes one.".into(),
        }
    }
}

fn listed(
    saved: &Saved,
    chat: &str,
    task: Option<&String>,
    items: &[(String, String)],
) -> TodoList {
    TodoList {
        chat: saved
            .labels
            .get(chat)
            .cloned()
            .unwrap_or_else(|| ChatLabel {
                chat: chat.to_string(),
                ..ChatLabel::default()
            }),
        task: task.cloned(),
        items: items
            .iter()
            .map(|(text, status)| TodoItem {
                text: text.clone(),
                status: status.clone(),
            })
            .collect(),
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
            "t1",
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

    fn label(chat: &str) -> ChatLabel {
        ChatLabel {
            chat: chat.into(),
            title: Some(format!("Title of {chat}")),
            ..ChatLabel::default()
        }
    }

    fn one() -> Vec<(String, String)> {
        vec![("Step".into(), "todo".into())]
    }

    #[test]
    fn only_the_lists_of_the_200_tasks_written_last_are_kept() {
        let t = Todos::default();
        for i in 0..=TASKS_MAX {
            let chat = format!("c{i}");
            t.write(&chat, &format!("t{i}"), &label(&chat), one());
        }
        assert_eq!(t.of_task("t0"), None);
        assert_eq!(t.counts().len(), TASKS_MAX);
        assert_eq!(t.lists().len(), CHATS_MAX);
        assert_eq!(t.of_task("t1").map(|l| l.chat), Some(label("c1")));
        // The name of a chat whose lists are all gone is not kept.
        assert_eq!(t.lock().labels.len(), CHATS_MAX);
        assert!(!t.lock().labels.contains_key("c0"));
    }

    #[test]
    fn a_tasks_list_keeps_its_chats_name_after_the_chats_own_list_is_gone() {
        let t = Todos::default();
        t.write("first", "early", &label("first"), one());
        // One task whose chat changes its address, as a new conversation does.
        for i in 0..CHATS_MAX {
            let chat = format!("c{i}");
            t.write(&chat, "moving", &label(&chat), one());
        }
        assert!(t.read("first").contains("no task list"));
        assert_eq!(t.of_task("early").map(|l| l.chat), Some(label("first")));
    }

    #[test]
    fn a_damaged_file_is_kept_when_a_new_list_is_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(TODOS_FILE), "{\"chats\": [").unwrap();
        let t = Todos::open(dir.path());
        assert!(t.read("a").contains("no task list"));
        t.write(
            "a",
            "t1",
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

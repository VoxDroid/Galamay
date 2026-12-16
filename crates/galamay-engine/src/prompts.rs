//! The prompt library (section 6, "Prompt library"): texts the user keeps to
//! send to an AI again, each under a short name. The extension puts one into
//! the message box, or takes `/name` at the start of the user's message for
//! it. Only the user changes them, in the desktop app; the AI never sees the
//! list, only a text the user sends.

use crate::liststore::{Kind, ListStore};
pub use galamay_protocol::wire::SavedPrompt;
use galamay_protocol::wire::{MAX_PROMPTS, MAX_PROMPTS_CHARS, check_prompts};

/// The file in the data folder.
pub const PROMPTS_FILE: &str = "prompts.json";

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
pub(crate) type Prompts = ListStore<SavedPrompt>;

/// The kind of list they are.
pub(crate) static PROMPTS: Kind<SavedPrompt> = Kind {
    what: "saved prompts",
    file: PROMPTS_FILE,
    damaged: "prompts.damaged.json",
    check: check_prompts,
    starters,
};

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
        let (p, w) = Prompts::open(&PROMPTS, dir.path());
        assert!(w.is_none());
        check_prompts(&p.list()).unwrap();
        assert!(p.list().iter().any(|x| x.name == "handoff"));
        p.set(Vec::new()).unwrap();
        // An empty list is the user's choice and stays empty.
        assert!(Prompts::open(&PROMPTS, dir.path()).0.list().is_empty());
        p.set(vec![one("a", "line 1\nline 2")]).unwrap();
        assert_eq!(
            Prompts::open(&PROMPTS, dir.path()).0.list(),
            vec![one("a", "line 1\nline 2")]
        );
    }

    #[test]
    fn a_bad_list_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (p, _) = Prompts::open(&PROMPTS, dir.path());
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
        let (p, w) = Prompts::open(&PROMPTS, dir.path());
        assert!(p.list().is_empty() && w.is_some());
        p.set(vec![one("a", "x")]).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(PROMPTS.damaged)).unwrap(),
            "[{"
        );
    }
}

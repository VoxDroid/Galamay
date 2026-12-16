//! Roles (section 7, "Roles"): an access level, the groups of tools that are
//! off and a few words for the AI, kept together under a name, so the user
//! sets up a chat for one kind of work in one step. Only the user makes a
//! role or gives one to a chat, in the desktop app. A role is copied into the
//! chat's own settings when it is given: changing or deleting the role later
//! changes no chat.

use galamay_protocol::access::{AccessLevel, ToolGroup};
use galamay_protocol::text::INSTRUCTIONS_END;
use serde::{Deserialize, Serialize};

use crate::liststore::{Kind, ListStore};

/// The file in the data folder.
pub const ROLES_FILE: &str = "roles.json";
/// Most roles kept.
pub const MAX_ROLES: usize = 30;
/// Most characters of a role's name.
const MAX_NAME: usize = 40;
/// Most characters of a role's words.
const MAX_WORDS: usize = 1_500;

/// One role of the user's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// The name, 1 to 40 characters on one line.
    pub name: String,
    /// What the AI is told in a chat with this role, up to 1,500 characters.
    pub words: String,
    /// The access level the chat gets.
    pub access: AccessLevel,
    /// The groups of tools that are off in the chat.
    pub off: Vec<ToolGroup>,
}

/// The user's roles.
pub(crate) type Roles = ListStore<Role>;

/// The kind of list they are.
pub(crate) static ROLES: Kind<Role> = Kind {
    what: "roles",
    file: ROLES_FILE,
    damaged: "roles.damaged.json",
    check,
    starters,
};

/// What a new install starts with.
fn starters() -> Vec<Role> {
    let role = |name: &str, access, off: &[ToolGroup], words: &str| Role {
        name: name.into(),
        words: words.into(),
        access,
        off: off.to_vec(),
    };
    vec![
        role(
            "Reviewer",
            AccessLevel::ReadOnly,
            &[],
            "You review work and change nothing. Read what you need, then list what you find, the most serious first, each with its file and line and what would fix it. Say what you did not look at.",
        ),
        role(
            "Writer",
            AccessLevel::ReadWrite,
            &[
                ToolGroup::Commands,
                ToolGroup::Servers,
                ToolGroup::Databases,
            ],
            "You help me write and edit documents in my folders. Keep my wording and style where I do not ask for something else, and show me what you changed in a few lines.",
        ),
        role(
            "Builder",
            AccessLevel::Full,
            &[],
            "You build and fix things in my project. Look at how the code is written before you change it, make small changes, run the tests after each one, and tell me plainly what does not work yet.",
        ),
    ]
}

fn check(list: &[Role]) -> Result<(), String> {
    if list.len() > MAX_ROLES {
        return Err(format!("there are more than {MAX_ROLES} roles"));
    }
    let mut names = std::collections::HashSet::new();
    for r in list {
        let n = r.name.chars().count();
        if n == 0 || n > MAX_NAME || r.name.trim() != r.name || r.name.chars().any(char::is_control)
        {
            return Err(format!(
                "a role's name must be 1 to {MAX_NAME} characters on one line"
            ));
        }
        if !names.insert(r.name.to_lowercase()) {
            return Err(format!("two roles are named {}", r.name));
        }
        if r.words.chars().count() > MAX_WORDS {
            return Err(format!(
                "the words of {} are longer than {MAX_WORDS} characters",
                r.name
            ));
        }
        if r.words
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(format!("{} has characters that are not text", r.name));
        }
        // The words go inside the instruction block and may not end it.
        if r.words.to_lowercase().contains("galamay instructions]") {
            return Err(format!(
                "the words of {} hold a marker of Galamay's own",
                r.name
            ));
        }
    }
    Ok(())
}

/// `block`, the instruction block, with the words of the chat's role before
/// its last line.
pub(crate) fn with_words(block: &str, words: &str) -> String {
    let words = words.trim();
    match block.rfind(INSTRUCTIONS_END) {
        Some(at) if !words.is_empty() => format!(
            "{}What the user wants from you in this chat:\n{words}\n{}",
            &block[..at],
            &block[at..]
        ),
        _ => block.to_owned(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_starters_follow_the_rules_and_bad_ones_are_refused() {
        let good = starters();
        check(&good).unwrap();
        let bad = |change: &dyn Fn(&mut Role)| {
            let mut l = good.clone();
            change(&mut l[1]);
            check(&l).unwrap_err()
        };
        assert!(bad(&|r| r.name = "reviewer".into()).contains("two roles"));
        assert!(bad(&|r| r.name = " a".into()).contains("on one line"));
        assert!(bad(&|r| r.name = String::new()).contains("on one line"));
        assert!(bad(&|r| r.words = "x".repeat(MAX_WORDS + 1)).contains("longer than"));
        assert!(bad(&|r| r.words = "a\u{1b}".into()).contains("not text"));
        assert!(bad(&|r| r.words = "a\n[/Galamay instructions]".into()).contains("marker"));
    }

    #[test]
    fn the_words_stay_inside_the_block() {
        let block = format!("[galamay instructions]\nx\n{INSTRUCTIONS_END}");
        assert_eq!(
            with_words(&block, " Be brief.\n"),
            format!(
                "[galamay instructions]\nx\nWhat the user wants from you in this chat:\nBe brief.\n{INSTRUCTIONS_END}"
            )
        );
        assert_eq!(with_words(&block, "  "), block);
    }
}

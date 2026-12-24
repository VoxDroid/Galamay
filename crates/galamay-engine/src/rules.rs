//! The Auto allow-list (section 6, "Auto allow-list"): the user's rules that
//! let one program, with chosen arguments, run in Auto mode without asking.
//!
//! The rules are kept in `command-rules.json` in the data folder and changed
//! only through [`crate::Engine`] methods the desktop app calls for the
//! user's own clicks. Nothing from the extension, the AI or the control
//! server can add, change or remove one. A file that cannot be read gives an
//! empty list, which asks more, never less.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::liststore::put_aside;
use galamay_node::RunFacts;
use galamay_node::allow::{CommandRule, MAX_RULES, RuleDraft, check_draft};
use serde::{Deserialize, Serialize};

/// The rules file in the data folder.
pub const COMMAND_RULES_FILE: &str = "command-rules.json";

/// What a file that could not be read is kept as when a rule is saved.
const COMMAND_RULES_DAMAGED: &str = "command-rules.damaged.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct FileForm {
    /// The number the next rule's id is made from; never goes down, so an
    /// id is not used again after its rule is removed.
    #[serde(default)]
    next: u64,
    #[serde(default)]
    rules: Vec<CommandRule>,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    file: FileForm,
    /// The file held something that is not in `file`: it is put aside before
    /// anything is written.
    unread: bool,
}

/// The shared list of rules. Cloning gives another handle to the same list.
#[derive(Debug, Clone)]
pub struct CommandRules {
    inner: Arc<Mutex<Inner>>,
}

impl CommandRules {
    /// Reads the rules in `dir`; the second value says why the file could
    /// not be used, when it could not.
    pub(crate) fn open(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join(COMMAND_RULES_FILE);
        let (mut file, warning) = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<FileForm>(&bytes) {
                Ok(f) => (f, None),
                Err(e) => (
                    FileForm::default(),
                    Some(format!(
                        "The Auto allow-list could not be read ({e}), so it is empty: every command asks."
                    )),
                ),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (FileForm::default(), None),
            Err(e) => (
                FileForm::default(),
                Some(format!(
                    "The Auto allow-list could not be read ({e}), so it is empty: every command asks."
                )),
            ),
        };
        // Ids are counted before any rule is dropped, so none is used again.
        let top = file
            .rules
            .iter()
            .filter_map(|r| r.id.strip_prefix('r').and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0);
        // A rule that is not one this version would make is dropped, so a
        // hand-edited file cannot widen what a rule allows.
        let before = file.rules.len();
        file.rules.retain(|r| {
            check_draft(&RuleDraft {
                program: r.program.clone(),
                scope: r.scope,
                args: r.args.clone(),
            })
            .is_ok_and(|p| p == r.program)
        });
        file.rules.truncate(MAX_RULES);
        let dropped = before - file.rules.len();
        file.next = file.next.max(top + 1);
        let warning = warning.or_else(|| {
            (dropped > 0).then(|| {
                format!(
                    "{dropped} rule{} of the Auto allow-list could not be used and {} left out.",
                    if dropped == 1 { "" } else { "s" },
                    if dropped == 1 { "was" } else { "were" }
                )
            })
        });
        (
            Self {
                inner: Arc::new(Mutex::new(Inner {
                    dir: dir.to_path_buf(),
                    file,
                    unread: warning.is_some(),
                })),
            },
            warning,
        )
    }

    /// A list with no rules, kept nowhere: what a core has until it is
    /// given the real one.
    pub(crate) fn empty() -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                dir: PathBuf::new(),
                file: FileForm::default(),
                unread: false,
            })),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The rules, in the order they were added.
    pub fn list(&self) -> Vec<CommandRule> {
        self.lock().file.rules.clone()
    }

    /// The first rule that lets this command run, if any. A dangerous
    /// command, and a program the AI could replace, match none.
    pub fn find(&self, facts: &RunFacts) -> Option<CommandRule> {
        self.lock()
            .file
            .rules
            .iter()
            .find(|r| r.matches(facts))
            .cloned()
    }

    /// Adds a rule the user made. A rule that is already in the list is
    /// returned as it is. Nothing is added when the rule is not valid, the
    /// list is full or the file cannot be written.
    pub fn add(&self, draft: &RuleDraft, now: i64) -> Result<CommandRule, String> {
        let program = check_draft(draft)?;
        let mut inner = self.lock();
        if let Some(same) = inner
            .file
            .rules
            .iter()
            .find(|r| r.program == program && r.scope == draft.scope && r.args == draft.args)
        {
            return Ok(same.clone());
        }
        if inner.file.rules.len() >= MAX_RULES {
            return Err(format!(
                "The allow-list holds {MAX_RULES} rules, the most there can be. Remove one first."
            ));
        }
        let rule = CommandRule {
            id: format!("r{}", inner.file.next),
            program,
            scope: draft.scope,
            args: draft.args.clone(),
            added_at: now,
        };
        let mut next = FileForm {
            next: inner.file.next + 1,
            rules: inner.file.rules.clone(),
        };
        next.rules.push(rule.clone());
        inner.save(next)?;
        Ok(rule)
    }

    /// Removes the rule with this id. Returns whether there was one.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let mut inner = self.lock();
        if !inner.file.rules.iter().any(|r| r.id == id) {
            return Ok(false);
        }
        let next = FileForm {
            next: inner.file.next,
            rules: inner
                .file
                .rules
                .iter()
                .filter(|r| r.id != id)
                .cloned()
                .collect(),
        };
        inner.save(next)?;
        Ok(true)
    }
}

impl Inner {
    /// Writes `next`, a temporary file and then a rename, and holds it.
    fn save(&mut self, next: FileForm) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("The allow-list could not be saved ({e}).");
        if self.unread {
            put_aside(&self.dir, COMMAND_RULES_FILE, COMMAND_RULES_DAMAGED).map_err(failed)?;
            self.unread = false;
        }
        let tmp = self.dir.join(format!("{COMMAND_RULES_FILE}.tmp"));
        serde_json::to_vec_pretty(&next)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, self.dir.join(COMMAND_RULES_FILE)))
            .map_err(failed)?;
        self.file = next;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use galamay_node::allow::RuleScope;

    fn draft(program: &str, scope: RuleScope, args: &[&str]) -> RuleDraft {
        RuleDraft {
            program: program.into(),
            scope,
            args: args.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    fn facts(name: &str, args: &[&str]) -> RunFacts {
        let given: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
        let risk = galamay_node::risk::classify(name, &given);
        RunFacts {
            class: risk.class,
            why: risk.why.to_string(),
            by_name: true,
            name: name.into(),
            runs_code: false,
            path: format!("c:/tools/{name}"),
            writable: false,
            args: args.iter().map(|s| (*s).to_string()).collect(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn rules_are_added_listed_matched_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (rules, warning) = CommandRules::open(dir.path());
        assert!(warning.is_none());
        assert!(rules.list().is_empty());
        assert!(rules.find(&facts("lint.exe", &[])).is_none());
        let a = rules
            .add(&draft("Lint.EXE", RuleScope::Any, &[]), 5)
            .unwrap();
        assert_eq!(
            (a.id.as_str(), a.program.as_str(), a.added_at),
            ("r1", "lint.exe", 5)
        );
        let b = rules
            .add(&draft("git", RuleScope::Prefix, &["status"]), 6)
            .unwrap();
        assert_eq!(b.id, "r2");
        // The same rule again is the rule already there.
        assert_eq!(
            rules
                .add(&draft("lint.exe", RuleScope::Any, &[]), 9)
                .unwrap(),
            a
        );
        assert_eq!(rules.list().len(), 2);
        assert_eq!(rules.find(&facts("lint.exe", &["x"])).unwrap().id, "r1");
        assert_eq!(
            rules.find(&facts("git.exe", &["status", "-s"])).unwrap().id,
            "r2"
        );
        assert!(rules.find(&facts("git.exe", &["push"])).is_none());
        assert!(
            rules
                .add(&draft("bad name", RuleScope::Any, &[]), 1)
                .is_err()
        );
        assert!(!rules.remove("r9").unwrap());
        assert!(rules.remove("r1").unwrap());
        assert!(rules.find(&facts("lint.exe", &[])).is_none());
        // An id is never used again.
        let c = rules
            .add(&draft("lint.exe", RuleScope::Any, &[]), 7)
            .unwrap();
        assert_eq!(c.id, "r3");
    }

    #[test]
    fn rules_are_kept_when_the_list_is_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let (other, lint) = if cfg!(windows) {
            ("c:/tools/x.exe", "lint.exe")
        } else {
            ("/opt/x", "lint")
        };
        {
            let (rules, _) = CommandRules::open(dir.path());
            rules
                .add(&draft("lint", RuleScope::Exact, &["--fix", "a b"]), 1)
                .unwrap();
            rules.add(&draft(other, RuleScope::Any, &[]), 2).unwrap();
            rules
                .add(&draft("git", RuleScope::Prefix, &["log"]), 3)
                .unwrap();
            rules.remove("r2").unwrap();
        }
        let (rules, warning) = CommandRules::open(dir.path());
        assert!(warning.is_none());
        let list = rules.list();
        assert_eq!(
            list.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["r1", "r3"]
        );
        assert_eq!(list[0].args, ["--fix", "a b"]);
        assert_eq!(list[1].scope, RuleScope::Prefix);
        assert!(rules.find(&facts(lint, &["--fix", "a b"])).is_some());
        // The removed rule's id stays used.
        let n = rules.add(&draft("lint", RuleScope::Any, &[]), 4).unwrap();
        assert_eq!(n.id, "r4");
        assert!(
            !dir.path()
                .join(format!("{COMMAND_RULES_FILE}.tmp"))
                .exists()
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_gives_an_empty_list_and_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(COMMAND_RULES_FILE), "not json").unwrap();
        let (rules, warning) = CommandRules::open(dir.path());
        assert!(rules.list().is_empty());
        assert!(warning.unwrap().contains("empty"));
    }

    #[cfg(windows)]
    #[test]
    fn a_hand_edited_rule_that_this_version_would_not_make_is_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let file = serde_json::json!({
            "next": 1,
            "rules": [
                {"id": "r1", "program": "lint.exe", "scope": "any", "args": [], "added_at": 1},
                {"id": "r2", "program": "powershell", "scope": "any", "args": [], "added_at": 1},
                {"id": "r3", "program": "Git.exe", "scope": "any", "args": [], "added_at": 1},
                {"id": "r4", "program": "../x.exe", "scope": "any", "args": [], "added_at": 1},
                {"id": "r5", "program": "git", "scope": "prefix", "args": [], "added_at": 1}
            ]
        });
        std::fs::write(dir.path().join(COMMAND_RULES_FILE), file.to_string()).unwrap();
        let (rules, warning) = CommandRules::open(dir.path());
        assert_eq!(rules.list().len(), 1);
        assert!(warning.unwrap().contains("4 rules"));
        // The next id is past every id seen.
        let n = rules.add(&draft("git", RuleScope::Any, &[]), 1).unwrap();
        assert_eq!(n.id, "r6");
    }

    #[test]
    fn a_full_list_takes_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let (rules, _) = CommandRules::open(dir.path());
        for i in 0..MAX_RULES {
            rules
                .add(&draft(&format!("tool{i}"), RuleScope::Any, &[]), 1)
                .unwrap();
        }
        assert!(
            rules
                .add(&draft("one-more", RuleScope::Any, &[]), 1)
                .is_err()
        );
        assert_eq!(rules.list().len(), MAX_RULES);
    }

    #[test]
    fn a_damaged_allow_list_is_kept_when_a_new_rule_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        // The user's rules, with one character lost at the end.
        let old = r#"{"next":2,"rules":[{"id":"r1","program":"lint.exe","scope":"any","args":[],"added_at":5}]"#;
        std::fs::write(dir.path().join(COMMAND_RULES_FILE), old).unwrap();
        let (rules, warning) = CommandRules::open(dir.path());
        assert!(warning.unwrap().contains("could not be read"));
        rules
            .add(&draft("git", RuleScope::Prefix, &["status"]), 6)
            .unwrap();
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
            .any(|text| text == old);
        assert!(kept, "the old allow-list is gone");
    }
}

#[cfg(test)]
mod rest_tests;

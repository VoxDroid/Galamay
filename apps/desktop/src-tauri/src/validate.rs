//! Checks on everything the window sends. The window is trusted to show what
//! the user chose, not to send well-formed requests, so every command checks
//! its input here before it reaches the engine.

use std::collections::HashSet;
use std::path::Path;

use crate::error::AppError;

/// Longest folder location accepted, in characters (the Windows limit for
/// extended paths).
pub const MAX_PATH_CHARS: usize = 32_767;
/// Longest task id, in characters (protocol section 3 ids are at most 64).
pub const MAX_TASK_CHARS: usize = 64;
/// Longest call id, in characters (protocol section 4).
pub const MAX_CALL_CHARS: usize = 32;
/// Most calls in one batch (protocol section 4).
pub const MAX_CALLS: usize = 50;

/// A language tag: 2 to 16 letters, digits and dashes. Which languages there
/// are is the window's business.
pub fn language(s: &str) -> Result<(), AppError> {
    if (2..=16).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        Ok(())
    } else {
        Err(AppError::Invalid("That is not a language.".into()))
    }
}

fn id_chars(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A task id: 1 to 64 characters from `A-Z a-z 0-9 _ -`.
pub fn task_id(s: &str) -> Result<&str, AppError> {
    let n = s.chars().count();
    if n == 0 || n > MAX_TASK_CHARS || !id_chars(s) {
        return Err(AppError::Invalid(
            "That is not a task Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// A chat's id, as the extension names it: 1 to 256 characters, no control
/// characters.
pub fn chat_id(s: &str) -> Result<&str, AppError> {
    let n = s.chars().count();
    if n == 0 || n > 256 || s.chars().any(char::is_control) {
        return Err(AppError::Invalid(
            "That is not a chat Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// A note sent back with a plan the user did not approve: at most 1,000
/// characters, spaces at the ends dropped; line breaks and tabs are kept,
/// other control characters are refused. `None` or a blank note is none.
pub fn plan_note(note: Option<&str>) -> Result<Option<&str>, AppError> {
    let Some(note) = note.map(str::trim).filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    if note.chars().count() > galamay_engine::PLAN_NOTE_MAX {
        return Err(AppError::Invalid(format!(
            "A note can have at most {} characters.",
            galamay_engine::PLAN_NOTE_MAX
        )));
    }
    if note
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(AppError::Invalid(
            "A note cannot hold control characters.".into(),
        ));
    }
    Ok(Some(note))
}

/// A process id such as `p3`: 1 to 16 characters from `A-Z a-z 0-9 _ -`.
pub fn process_id(s: &str) -> Result<&str, AppError> {
    let n = s.chars().count();
    if n == 0 || n > 16 || !id_chars(s) {
        return Err(AppError::Invalid(
            "That is not a process Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// A site id as the extension lists it: 1 to 32 characters from `a-z 0-9 -`
/// (protocol section 3, `sites`).
pub fn site_id(s: &str) -> Result<&str, AppError> {
    let ok = !s.is_empty()
        && s.len() <= 32
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        return Err(AppError::Invalid(
            "That is not a site Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// A rule id of the Auto allow-list such as `r3`: `r` and 1 to 15 digits.
pub fn rule_id(s: &str) -> Result<&str, AppError> {
    let ok = s.len() >= 2
        && s.len() <= 16
        && s.starts_with('r')
        && s[1..].chars().all(|c| c.is_ascii_digit());
    if !ok {
        return Err(AppError::Invalid(
            "That is not a rule Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// A call id: 1 to 32 characters from `A-Z a-z 0-9 _ -`.
pub fn call_id(s: &str) -> Result<&str, AppError> {
    let n = s.chars().count();
    if n == 0 || n > MAX_CALL_CHARS || !id_chars(s) {
        return Err(AppError::Invalid(
            "That is not a request Galamay knows.".into(),
        ));
    }
    Ok(s)
}

/// The name the user gives a pairing: at most 40 characters, no control
/// characters, spaces at the ends dropped. `None` or a blank name means no
/// name.
pub fn pairing_name(name: Option<&str>) -> Result<Option<&str>, AppError> {
    let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) else {
        return Ok(None);
    };
    if name.chars().count() > galamay_engine::PAIRING_NAME_MAX_CHARS {
        return Err(AppError::Invalid(format!(
            "A name for the pairing can have at most {} characters.",
            galamay_engine::PAIRING_NAME_MAX_CHARS
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(AppError::Invalid(
            "A name for the pairing cannot hold line breaks or other control characters.".into(),
        ));
    }
    Ok(Some(name))
}

/// A program named without a folder, such as `node`: 1 to 255 characters,
/// spaces at the ends dropped, no `/`, `\\` or `:` and no control characters.
pub fn program_name(name: &str) -> Result<&str, AppError> {
    let name = name.trim();
    let n = name.chars().count();
    if n == 0
        || n > 255
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
    {
        return Err(AppError::Invalid(
            "Only a program's name alone, such as node, can be looked up.".into(),
        ));
    }
    Ok(name)
}

/// A list of call ids for one decision: 1 to 50, no repeats.
pub fn call_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> Result<Vec<String>, AppError> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        call_id(id)?;
        if !seen.insert(id) {
            return Err(AppError::Invalid(
                "The same request was named twice.".into(),
            ));
        }
        out.push(id.to_owned());
    }
    if out.is_empty() {
        return Err(AppError::Invalid("No request was chosen.".into()));
    }
    if out.len() > MAX_CALLS {
        return Err(AppError::Invalid("Too many requests at once.".into()));
    }
    Ok(out)
}

/// A journal step: from 1.
pub fn step(n: u32) -> Result<u32, AppError> {
    if n == 0 {
        return Err(AppError::Invalid(
            "There is no step with that number.".into(),
        ));
    }
    Ok(n)
}

/// A folder location typed or picked by the user: absolute (or starting with
/// `~`), no control characters, not too long. Returns it trimmed.
pub fn folder_path(s: &str) -> Result<String, AppError> {
    let t = s.trim();
    if t.is_empty() {
        return Err(AppError::Invalid("Type or choose a folder first.".into()));
    }
    if t.chars().count() > MAX_PATH_CHARS {
        return Err(AppError::Invalid(
            "That folder location is too long.".into(),
        ));
    }
    if t.chars().any(char::is_control) {
        return Err(AppError::Invalid(
            "That folder location contains characters that cannot be part of a folder name, such as a line break.".into(),
        ));
    }
    let home = t == "~" || t.starts_with("~/") || t.starts_with("~\\");
    if !home && !Path::new(t).is_absolute() {
        return Err(AppError::Invalid(
            "Give the folder's full location, starting with a drive letter, such as C:/Users/you/Documents.".into(),
        ));
    }
    Ok(t.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_ids() {
        assert!(task_id("t0123456789abcdef").is_ok());
        assert!(task_id("").is_err());
        assert!(task_id(&"a".repeat(65)).is_err());
        assert!(task_id("t1; DROP").is_err());
        assert!(task_id("t\u{202e}1").is_err());
        assert!(task_id("../t1").is_err());
    }

    #[test]
    fn call_id_lists() {
        assert_eq!(
            call_ids(["c1", "c2"]).ok(),
            Some(vec!["c1".into(), "c2".into()])
        );
        assert!(call_ids(["c1", "c1"]).is_err());
        assert!(call_ids([]).is_err());
        assert!(call_ids(["<b>"]).is_err());
        let many: Vec<String> = (0..51).map(|i| format!("c{i}")).collect();
        assert!(call_ids(many.iter().map(String::as_str)).is_err());
    }

    #[test]
    fn pairing_names() {
        assert_eq!(pairing_name(None).ok(), Some(None));
        assert_eq!(pairing_name(Some("   ")).ok(), Some(None));
        assert_eq!(
            pairing_name(Some("  Work laptop  ")).ok(),
            Some(Some("Work laptop"))
        );
        assert!(pairing_name(Some(&"a".repeat(40))).is_ok());
        assert!(pairing_name(Some(&"a".repeat(41))).is_err());
        assert!(
            pairing_name(Some(
                "two
lines"
            ))
            .is_err()
        );
    }

    #[test]
    fn program_names() {
        assert_eq!(program_name("  node ").ok(), Some("node"));
        assert_eq!(program_name("npm.cmd").ok(), Some("npm.cmd"));
        for bad in [
            "",
            "  ",
            "tools/node",
            "..\\node",
            "C:node",
            "no\nde",
            &"a".repeat(256),
        ] {
            assert!(program_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn chats_sites_and_notes() {
        assert!(chat_id("").is_err());
        assert!(chat_id("a\nb").is_err());
        assert!(chat_id(&"a".repeat(257)).is_err());
        assert_eq!(chat_id("abc-123").ok(), Some("abc-123"));
        assert_eq!(plan_note(None).ok(), Some(None));
        assert_eq!(plan_note(Some("  ")).ok(), Some(None));
        assert_eq!(plan_note(Some(" keep New ")).ok(), Some(Some("keep New")));
        assert!(plan_note(Some("a\u{0}b")).is_err());
        assert!(plan_note(Some(&"a".repeat(1_001))).is_err());
    }

    #[test]
    fn site_ids() {
        assert_eq!(site_id("chatgpt").ok(), Some("chatgpt"));
        assert_eq!(site_id("t3-chat").ok(), Some("t3-chat"));
        for bad in [
            "",
            "ChatGPT",
            "a b",
            "a/b",
            "https://chatgpt.com/",
            "a\nb",
            &"a".repeat(33),
        ] {
            assert!(site_id(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn steps() {
        assert!(step(0).is_err());
        assert_eq!(step(3).ok(), Some(3));
    }

    #[test]
    fn folder_paths() {
        assert!(folder_path("").is_err());
        assert!(folder_path("   ").is_err());
        assert!(folder_path("relative/folder").is_err());
        assert!(folder_path("C:/Users/me\nC:/Windows").is_err());
        assert!(folder_path("C:/a\u{0}b").is_err());
        assert!(folder_path(&format!("C:/{}", "a".repeat(MAX_PATH_CHARS))).is_err());
        assert_eq!(folder_path("~/Documents").ok(), Some("~/Documents".into()));
        #[cfg(windows)]
        assert_eq!(
            folder_path("  C:/Users/me  ").ok(),
            Some("C:/Users/me".into())
        );
    }

    #[test]
    fn the_edges_of_ids_and_home_folders() {
        assert!(call_id("c_1-a").is_ok());
        assert!(call_id(&"c".repeat(MAX_CALL_CHARS)).is_ok());
        assert!(call_id(&"c".repeat(MAX_CALL_CHARS + 1)).is_err());
        assert!(call_id("").is_err());
        assert!(rule_id("r").is_err());
        assert!(rule_id("r1").is_ok());
        assert!(rule_id(&format!("r{}", "1".repeat(16))).is_err());
        assert_eq!(folder_path("~").ok(), Some("~".into()));
        assert_eq!(
            folder_path("~\\Documents").ok(),
            Some("~\\Documents".into())
        );
    }
}

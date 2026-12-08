//! Errors the app's commands return to the window. Every message is written
//! for a person who is not a developer.

use galamay_engine::EngineError;
use serde::Serialize;

/// Something a command could not do. Serialized as `{ "code": ..., "message": ... }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[serde(tag = "code", content = "message", rename_all = "snake_case")]
pub enum AppError {
    /// The request itself was malformed (bad id, empty path and so on).
    #[error("{0}")]
    Invalid(String),
    /// The engine is not running (it failed to start, or the app is quitting).
    #[error("{0}")]
    EngineDown(String),
    /// The approval the user looked at is no longer the one waiting: it was
    /// answered elsewhere, withdrawn, or replaced.
    #[error("{0}")]
    Changed(String),
    /// The same action is already in progress.
    #[error("{0}")]
    Busy(String),
    /// The engine refused, with its own plain-language reason.
    #[error("{0}")]
    Refused(String),
    /// Something failed that the user cannot fix from here.
    #[error("{0}")]
    Failed(String),
}

impl AppError {
    /// The engine is not running.
    pub fn engine_down() -> Self {
        AppError::EngineDown(
            "Galamay's engine is not running, so this cannot be done right now.".into(),
        )
    }

    /// The approval that was shown is no longer waiting.
    pub fn approval_changed() -> Self {
        AppError::Changed(
            "This request is no longer waiting for your answer. It may have been answered in the browser, withdrawn by a new message in the chat, or replaced. Nothing was decided. Look at the requests again.".into(),
        )
    }

    /// The request on screen is not the one waiting now: it changed after
    /// it was shown.
    pub fn request_changed() -> Self {
        AppError::Changed(
            "This request changed; nothing was decided. The new request is shown now. Read it, then answer again.".into(),
        )
    }
}

impl From<EngineError> for AppError {
    fn from(e: EngineError) -> Self {
        match e {
            EngineError::Stopped => AppError::engine_down(),
            EngineError::Refused(m) => AppError::Refused(sentence(&m)),
            EngineError::UnknownTask(_) => {
                AppError::Invalid("Galamay does not know this task any more.".into())
            }
            EngineError::Node(n) => AppError::Refused(sentence(&n.to_string())),
            other => AppError::Failed(sentence(&other.to_string())),
        }
    }
}

/// Starts a message with a capital letter and ends it with a full stop.
pub fn sentence(s: &str) -> String {
    let t = s.trim();
    let mut chars = t.chars();
    let mut out = match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => return String::new(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_are_capitalized_and_closed() {
        assert_eq!(sentence("no free port"), "No free port.");
        assert_eq!(sentence("Done."), "Done.");
        assert_eq!(sentence("  "), "");
    }

    #[test]
    fn errors_serialize_with_code_and_message() {
        let v = serde_json::to_value(AppError::Busy("Wait.".into())).ok();
        assert_eq!(
            v,
            Some(serde_json::json!({"code": "busy", "message": "Wait."}))
        );
    }
}

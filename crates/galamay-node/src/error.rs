//! Errors returned by the node's own API (not by tool calls).
//!
//! Tool calls never fail with these: a tool call always produces an
//! [`Outcome`](crate::Outcome) whose body is plain language for the AI. These
//! errors are for the engine and the desktop app, and their text is written for
//! a person too.

use thiserror::Error;

/// Something the node could not do.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum NodeError {
    /// The data folder could not be created or opened.
    #[error("Galamay's data folder {path} could not be used: {message}")]
    DataDir {
        /// The folder, as given.
        path: String,
        /// What went wrong, in plain language.
        message: String,
    },
    /// Another running copy of Galamay holds the data folder.
    #[error("Galamay's data folder {0} is already in use by another running copy of Galamay.")]
    InUse(String),
    /// The journal database failed.
    #[error("Galamay's journal could not be read or written: {0}")]
    Database(String),
    /// A scope request was refused.
    #[error("{0}")]
    Scope(String),
    /// The task id is not known.
    #[error("There is no task named `{0}`.")]
    UnknownTask(String),
    /// A request to the node itself was invalid (not a tool call).
    #[error("{0}")]
    Invalid(String),
    /// A bug or an impossible state. The text says what was being done.
    #[error("Galamay hit an internal problem: {0}")]
    Internal(String),
}

impl From<rusqlite::Error> for NodeError {
    fn from(e: rusqlite::Error) -> Self {
        NodeError::Database(e.to_string())
    }
}

impl From<serde_json::Error> for NodeError {
    fn from(e: serde_json::Error) -> Self {
        NodeError::Database(format!("a journal entry could not be read ({e})"))
    }
}

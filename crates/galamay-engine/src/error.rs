//! Errors of the engine's own API.

use galamay_node::NodeError;

/// Something the engine could not do. The text is written for a person.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// Every port the engine may use is taken.
    #[error(
        "no free port between 47615 and 47624; close the program that uses them and start Galamay again"
    )]
    NoPort,
    /// The requested port could not be used.
    #[error("port {port} could not be used: {message}")]
    Bind {
        /// The port.
        port: u16,
        /// What the operating system said.
        message: String,
    },
    /// The node (scopes, tools, journal) refused or failed.
    #[error(transparent)]
    Node(#[from] NodeError),
    /// A file of the engine (its pairing record) could not be read or
    /// written.
    #[error("{0}")]
    Io(String),
    /// No task with this id is known.
    #[error("there is no task named `{0}`")]
    UnknownTask(String),
    /// The request does not fit the current state, such as a decision for a
    /// call that was not offered for approval.
    #[error("{0}")]
    Refused(String),
    /// A decided call's preview token is not the one the call was offered
    /// with: what the user decided on is not what would run. Nothing was
    /// decided (wire code `preview_mismatch`).
    #[error(
        "the approval for call `{call_id}` is not the one shown; nothing was decided. Show the newest approval and ask again"
    )]
    PreviewMismatch {
        /// The call whose preview differs.
        call_id: String,
    },
    /// The operating system's random generator failed.
    #[error("the operating system's random generator failed: {0}")]
    Random(String),
    /// No tab with this number has reported itself (`chat_ready`) in this
    /// engine's run.
    #[error("there is no chat tab {0}")]
    UnknownTab(i64),
    /// The extension did not answer in time, or the session ended first.
    #[error("{0}")]
    NoAnswer(String),
    /// The engine has stopped.
    #[error("the engine has stopped")]
    Stopped,
}

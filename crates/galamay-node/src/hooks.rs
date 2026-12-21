//! Where the user's own hooks meet a call.
//!
//! The node does not know what a hook is. The engine gives it one
//! [`CallHooks`], and the node asks it once for each call that has passed
//! the checks and the user's answer, right before the call runs, with the
//! node's lock given up. The answer can only refuse the call: a hook cannot
//! allow, skip an approval, change the call or grant anything.

use crate::types::Request;

/// What the hooks said of one call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BeforeAnswer {
    /// `Some` is why the call is not run: the text the AI is told.
    pub refusal: Option<String>,
    /// One line for each hook that ran, for the journal.
    pub notes: Vec<String>,
    /// The refusal quotes what a hook wrote, which counts as content from
    /// outside for the calls after it (section 7 item 8).
    pub tainted: bool,
}

/// The user's hooks, as the node sees them.
pub trait CallHooks: Send + Sync {
    /// Whether a hook might look at a call of `request`'s tool. Cheap; asked
    /// for every call that may run.
    fn wants(&self, task: &str, request: &Request) -> bool;

    /// Runs the hooks that come before the call. Called with no lock held of
    /// the node, so it may take long (a hook has a time limit).
    fn before(&self, task: &str, request: &Request) -> BeforeAnswer;

    /// Says that `request` passed every check and is being run, so what is
    /// done after a call is done for calls that ran only.
    fn ran(&self, task: &str, request: &Request);
}

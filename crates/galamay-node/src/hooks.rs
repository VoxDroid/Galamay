//! Where the user's own hooks meet a call.
//!
//! The node does not know what a hook is. The engine gives it one
//! [`CallHooks`], and the node asks it once for each call that has passed
//! the checks and the user's answer, right before the call runs, with the
//! node's lock given up. The answer can only refuse the call: a hook cannot
//! allow, skip an approval, change the call or grant anything.

use std::path::PathBuf;

use crate::types::Request;

/// Where a call is about to act, as the node resolved it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CallPlace {
    /// The real paths the call names, a command's working folder included.
    pub paths: Vec<PathBuf>,
    /// What a command runs, or the program a `proc.write` types into.
    pub run: Option<CommandPlace>,
}

/// A program as it runs, or runs already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandPlace {
    /// The program, resolved.
    pub program: PathBuf,
    /// Its arguments, as given.
    pub args: Vec<String>,
    /// Its working folder, resolved.
    pub cwd: PathBuf,
}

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
    fn before(&self, task: &str, request: &Request, place: &CallPlace) -> BeforeAnswer;

    /// The last question before the call runs, whether or not a hook looked
    /// at it: `Some` is why it may not run any more (the user stopped it, or
    /// lowered what the chat may do, while hooks were running).
    fn halted(&self, task: &str, request: &Request) -> Option<String>;

    /// Says that `request` passed every check and is being run, so what is
    /// done after a call is done for calls that ran only.
    fn ran(&self, task: &str, request: &Request, place: &CallPlace);
}

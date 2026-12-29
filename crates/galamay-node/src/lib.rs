//! galamay-node: the part of Galamay that stands between an AI's tool calls
//! and the user's files.
//!
//! It implements sections 6 (tools), 7 (scopes and permissions) and 8
//! (journal and undo) of `docs/protocol.md`:
//!
//! - [`Node::open`] opens the data folder (SQLite journal, blob store, trash)
//!   and recovers interrupted steps.
//! - [`Node::add_scope`], [`Node::remove_scope`], [`Node::scopes`] manage the
//!   granted folders; [`Node::scope_removal_notice`] says, before the user
//!   confirms a removal, whether it would make a read-only folder writable.
//! - [`Node::plan`] decides, per call, allowed / needs approval / blocked, and
//!   describes the effects for the approval preview. It changes nothing.
//! - [`Node::execute`] re-plans and runs calls in order, journaling how to
//!   reverse each change before making it.
//! - [`Node::undo`] reverses a task, or one step, after checking that nothing
//!   changed since.
//! - [`Node::tasks`] and [`Node::journal`] are the history views.
//!
//! Every path is resolved to its real location (links and junctions followed)
//! and checked there; the node acts on that resolved location only.
//!
//! Every result body the node returns has at most [`RESULT_BODY_CHARS`]
//! characters (Unicode scalar values), the length at which section 5 cuts a
//! body, so nothing the node returns is ever cut. The engine checks at
//! compile time that the two numbers agree.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod allow;
mod chat;
pub mod childenv;
mod command;
mod content;
mod critical;
mod db;
mod durable;
mod error;
mod extras;
#[doc(hidden)]
pub mod fault;
mod find;
mod git;
mod hash;
mod hooks;
mod media;
mod node;
mod notebook;
mod ops;
mod outline;
mod patch;
mod paths;
mod pdf;
pub use git::plain as without_verbatim;
pub use paths::{home_as_tilde, result_body_for_ai, shown_path};
mod policy;
pub use policy::auto_run_place;
mod recovery;
pub mod risk;
mod seen;
mod sqlite;
/// The links the unit tests make, with the integration tests' helper.
#[cfg(test)]
#[path = "../tests/common/link.rs"]
mod test_link;
mod text;
mod tools;
mod types;
mod undo;
pub mod watch;
pub mod web;
mod worktree;

pub use error::NodeError;
pub use extras::{ScreenTarget, parse_screen_target, shown_text};
pub use galamay_protocol::extras::ExtraTools;
pub use git::{GitOutput, GitRun, GitRunner};
pub use hooks::{BeforeAnswer, CallHooks, CallPlace, CommandPlace};
pub use node::{CheckpointHook, MAX_CALLS, Node, NodeOptions, skipped_outcome};
pub use seen::{
    CHANGED_SINCE_READ, CODE_CHANGED_SINCE_READ, CODE_MASKED_TEXT, MASK_TEXT, MASKED_TEXT, code_of,
};
pub use tools::{
    CONTENTS_SAMPLE, LIST_PAGE_SIZE, PLAN_TEXT_MAX, PLANNED_TEXT_MAX, PREVIEW_PATH_CHARS,
    PREVIEW_TEXT_CHARS, PROC_READ_LINES_MAX, ProcCall, READ_DEFAULT, READ_MAX, RESULT_BODY_CHARS,
    RESULT_BODY_MIN_CHARS, ReadForm, SHELLS, ShellCall, TOOLS, WAIT_MAX, WRITE_MAX, WatchCall,
    parse_proc_call, parse_watch_call, reads_only, result_body_limit, with_result_limit,
};
pub use types::{
    Access, AccessAfter, AllowedBy, Approval, CallContext, Checkpoint, Effect, ExternalStart,
    ExternalTool, FolderContents, JournalEntry, Kind, OpenRun, OutFile, Outcome, Planned,
    RecoveredStep, RecoveryReport, Remember, RemovalChange, Request, RunEnd, RunFacts, RunStart,
    Scope, ScopeRemoval, Status, StepStatus, TaskInfo, UndoFailure, UndoReport, Verdict,
};

/// Prefix of the temporary names Galamay creates next to user files while it
/// writes. Exposed so tests and tools can recognize them.
pub const TEMP_PREFIX: &str = durable::TEMP_PREFIX;

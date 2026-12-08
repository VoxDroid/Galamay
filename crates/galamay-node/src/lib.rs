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

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod db;
mod durable;
mod error;
mod hash;
mod node;
mod ops;
mod paths;
mod policy;
mod recovery;
mod text;
mod tools;
mod types;
mod undo;

pub use error::NodeError;
pub use node::{CheckpointHook, MAX_CALLS, Node, NodeOptions};
pub use tools::{LIST_PAGE_SIZE, READ_DEFAULT, READ_MAX, TOOLS, WRITE_MAX};
pub use types::{
    Access, Approval, Checkpoint, Effect, JournalEntry, Kind, Outcome, Planned, RecoveredStep,
    RecoveryReport, Remember, Request, Scope, Status, StepStatus, TaskInfo, UndoFailure,
    UndoReport, Verdict,
};

/// Prefix of the temporary names Galamay creates next to user files while it
/// writes. Exposed so tests and tools can recognize them.
pub const TEMP_PREFIX: &str = durable::TEMP_PREFIX;

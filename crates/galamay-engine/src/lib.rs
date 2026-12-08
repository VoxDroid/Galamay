//! galamay-engine: the desktop side of Galamay that connects the browser
//! extension to the file tools.
//!
//! It implements sections 2, 5 and 9 of `docs/protocol.md` on top of
//! `galamay-protocol` (wire types, parser, chat text) and `galamay-node`
//! (scopes, tools, journal, undo):
//!
//! - The **link server** ([`link`]): a WebSocket server on `127.0.0.1`,
//!   ports 47615 to 47624, with the upgrade checks, frame rules, the
//!   pre-`hello` rule, the JSON keepalive, the 60-second idle drop and
//!   pairing.
//! - The **harness** (the private `core` module): per-tab chat state and the task
//!   lifecycle: steps, approvals, cards, format errors, the step limit,
//!   delivery retry, held messages, connection loss, stop and undo.
//! - The **API** ([`Engine`]): start and stop, pairing, scopes, tasks and
//!   journal, undo, approvals and a stream of [`EngineEvent`]s for the
//!   desktop app. The `galamayd` binary exposes the same API as
//!   newline-delimited JSON on stdin and stdout.
//!
//! Every time rule reads an injectable [`Clock`], so tests can move time
//! forward instead of waiting.

mod clock;
mod config;
mod core;
mod engine;
mod error;
mod events;
pub mod link;
mod mapping;
mod pairing;
mod secure;
mod shared;

pub use clock::{Clock, ManualClock, SystemClock};
pub use config::{
    DELIVERY_TIMEOUT, EngineConfig, FIRST_PORT, IDLE_TIMEOUT, LAST_PORT, Limits, MAX_FORMAT_ERRORS,
    MAX_GOAL_CHARS, MAX_STEPS, TAB_RETURN_TIMEOUT,
};
pub use core::{EngineStatus, LiveTask, PAGE_LEFT_DURING_SEND, PendingApproval};
pub use engine::{Engine, PairingCode};
pub use error::EngineError;
pub use events::EngineEvent;
pub use pairing::{PAIRING_CODE_TTL, PAIRING_FILE, PAIRING_MAX_WRONG};

/// Re-exports of the node types the API uses.
pub use galamay_node::{
    Access, JournalEntry, NodeOptions, RecoveryReport, Scope, StepStatus, TaskInfo, UndoFailure,
    UndoReport,
};
/// Re-export of the wire's approval memory type, used by [`Engine::decide`].
pub use galamay_protocol::wire::Remember;

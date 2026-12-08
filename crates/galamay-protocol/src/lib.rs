//! galamay-protocol: the shared contract of Galamay, version 1.
//!
//! This crate implements sections 3, 4 and 5 of `docs/protocol.md`:
//!
//! - [`wire`]: the JSON messages exchanged between the browser extension and
//!   the desktop engine over the local link (section 3).
//! - [`parse`]: the parser that finds tool calls in the AI's reply
//!   (section 4).
//! - [`text`]: the text Galamay types into the chat: the instruction block,
//!   the results message and the format-error message (section 5).
//!
//! The crate does no I/O: no files, no network, no clock. Every function is
//! a pure function of its input.

#![warn(missing_docs)]

pub mod parse;
pub mod text;
pub mod wire;

pub use parse::{Call, CallBatch, CallId, Malformed, ParseOutcome, parse_reply};
pub use wire::{DecodeError, EncodeError, Envelope, ErrorCode, MessageId, decode, encode};

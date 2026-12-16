//! galamay-protocol: the shared contract of Galamay, link version 2.
//!
//! This crate implements the pure parts of `docs/protocol.md` sections 2 to 5:
//!
//! - [`auth`]: the keys and proofs of the local link's pairing and session
//!   exchanges (section 2).
//! - [`wire`]: the JSON messages exchanged between the browser extension and
//!   the desktop engine over the local link (section 3).
//! - [`parse`]: the parser that finds tool calls in the AI's reply
//!   (section 4).
//! - [`text`]: the text Galamay types into the chat: the instruction block,
//!   the results message and the format-error messages (section 5).
//!
//! The crate does no I/O: no files, no network, no clock, no randomness.
//! Every function is a pure function of its input.

#![warn(missing_docs)]

pub mod access;
pub mod auth;
pub mod extras;
pub mod help;
pub mod parse;
pub mod text;
pub mod tools;
pub mod wire;

pub use parse::{Call, CallBatch, CallId, Malformed, ParseOutcome, parse_reply};
pub use wire::{DecodeError, EncodeError, Envelope, ErrorCode, MessageId, decode, encode};

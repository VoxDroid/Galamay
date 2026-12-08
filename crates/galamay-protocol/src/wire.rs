//! Wire messages of the local link (`docs/protocol.md`, section 3).
//!
//! Every frame is one JSON object with the common fields `v`, `type`, `id`
//! and, for answers, `re`. [`ExtensionMessage`] holds the messages the
//! extension sends to the engine, [`EngineMessage`] the ones the engine sends
//! to the extension. Both are tagged by `type`.
//!
//! [`decode`] applies the section 3 rules in this order, so each kind of fault
//! maps to exactly one error:
//!
//! 1. The frame is larger than [`MAX_FRAME_BYTES`]: [`DecodeError::TooLarge`]
//!    (section 2: close with 1008).
//! 2. The frame is not JSON: [`DecodeError::InvalidJson`] (section 2: close
//!    with 1008).
//! 3. The frame is JSON but not an object, `v` is missing or not a number,
//!    `type` is missing or not a string: [`DecodeError::BadMessage`].
//! 4. `v` is a number other than 1: [`DecodeError::BadVersion`].
//! 5. `type` is not a type of this direction: [`DecodeError::UnknownType`].
//! 6. `id` or `re` is missing where required, wrongly typed or not 1 to 64
//!    characters long, or any field of the type is missing or wrongly typed:
//!    [`DecodeError::BadMessage`].
//!
//! Unknown extra fields are ignored.

use std::fmt;
use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol version this crate speaks (section 3, field `v`).
pub const PROTOCOL_VERSION: u64 = 1;

/// Largest frame the link accepts, in bytes (section 2: "at most 1 MiB").
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// Smallest length of a message id, in characters (section 3, field `id`).
pub const MIN_ID_CHARS: usize = 1;

/// Largest length of a message id, in characters (section 3, field `id`).
pub const MAX_ID_CHARS: usize = 64;

/// The browser tab id (section 3: "`tab` is the browser tab id as a number").
pub type TabId = i64;

/// A message id: 1 to 64 characters (section 3, fields `id` and `re`).
///
/// Length is counted in Unicode characters, not bytes, as section 3 says
/// (Rust `char`s; JavaScript code must not use `String.length`, which counts
/// UTF-16 code units). Senders use ASCII letters, digits, `-` and `_`;
/// receivers check only the length.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct MessageId(String);

impl MessageId {
    /// Checks the section 3 length rule and wraps the id.
    pub fn new(id: impl Into<String>) -> Result<Self, InvalidMessageId> {
        let id = id.into();
        let chars = id.chars().count();
        if (MIN_ID_CHARS..=MAX_ID_CHARS).contains(&chars) {
            Ok(Self(id))
        } else {
            Err(InvalidMessageId { chars })
        }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for MessageId {
    type Error = InvalidMessageId;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<MessageId> for String {
    fn from(value: MessageId) -> Self {
        value.0
    }
}

/// A message id that breaks the section 3 length rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("an id must be 1 to 64 characters long, this one has {chars}")]
pub struct InvalidMessageId {
    /// Length of the rejected id, in characters.
    pub chars: usize,
}

/// Error codes of the `error` message (section 3, "Error codes").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// `v` is not 1.
    BadVersion,
    /// `type` is not known.
    UnknownType,
    /// A required field is missing or wrongly typed.
    BadMessage,
    /// The `hello` token is not valid.
    Unauthorized,
    /// No pairing code is active, or it is void.
    PairingClosed,
    /// The pairing code is wrong.
    BadCode,
    /// The `tab` is not known.
    UnknownTab,
    /// The `task` is not known.
    UnknownTask,
    /// The engine is busy.
    Busy,
    /// An internal error.
    Internal,
}

impl ErrorCode {
    /// The code as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BadVersion => "bad_version",
            Self::UnknownType => "unknown_type",
            Self::BadMessage => "bad_message",
            Self::Unauthorized => "unauthorized",
            Self::PairingClosed => "pairing_closed",
            Self::BadCode => "bad_code",
            Self::UnknownTab => "unknown_tab",
            Self::UnknownTask => "unknown_task",
            Self::Busy => "busy",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// State of the chat page adapter (section 3, `AdapterState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterState {
    /// The chat is ready for input.
    Ready,
    /// The AI is answering.
    Busy,
    /// The user is not signed in.
    SignedOut,
    /// The provider's message cap is reached.
    MessageCap,
    /// The provider shows a captcha.
    Captcha,
    /// The page needs the user.
    NeedsUser,
    /// The adapter failed.
    Error,
}

/// How long an approval holds (section 3, `decision.remember`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Remember {
    /// For these calls only.
    Once,
    /// For this tool for the rest of the task.
    Task,
}

/// State of a task (section 3, `TaskState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskState {
    /// Calls are running.
    Running,
    /// Waiting for the user to approve calls.
    WaitingApproval,
    /// Paused; the user is asked.
    Paused,
    /// Finished.
    Done,
    /// Stopped by the user.
    Stopped,
    /// Failed.
    Failed,
}

/// Status of a card (section 3, `Card.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    /// Not started.
    Waiting,
    /// Waiting for the user's approval.
    NeedsApproval,
    /// Running.
    Running,
    /// Finished.
    Done,
    /// Failed.
    Failed,
    /// A rule said no.
    Blocked,
    /// The user said no.
    Denied,
    /// Not run because an earlier call in the same batch did not succeed.
    Skipped,
    /// Undone.
    Undone,
}

/// Kind of a card's detail (section 3, `Card.detail.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetailKind {
    /// Plain text in `text`.
    Text,
    /// A list in `items`.
    List,
    /// A diff in `text`.
    Diff,
    /// An error in `text`.
    Error,
}

/// A card's detail (section 3, `Card.detail`).
///
/// The spec shows `text` and `items` together in one example; which one a
/// kind uses is not fixed, so both are optional and omitted when absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDetail {
    /// What the detail shows.
    pub kind: DetailKind,
    /// Text of the detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Items of the detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<String>>,
}

/// A card in the side panel (section 3, `Card`).
///
/// `detail` and `raw` are optional; every other field is required. An
/// unknown `status` rejects the whole message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// Card id; cards are matched by it.
    pub id: String,
    /// The call this card shows.
    pub call_id: String,
    /// Tool name.
    pub tool: String,
    /// One-line summary.
    pub summary: String,
    /// Status.
    pub status: CardStatus,
    /// Whether the call can be undone.
    pub reversible: bool,
    /// Detail, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<CardDetail>,
    /// The exact text exchanged with the AI for this call, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// Risk of a call that needs approval (section 3, `CallPreview.risk`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Creates something.
    Write,
    /// Deletes something.
    Delete,
    /// Replaces a file.
    Overwrite,
}

/// Operation of an effect (section 3, `CallPreview.effects[].op`). A closed
/// list: any other value rejects the whole message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectOp {
    /// List a folder.
    List,
    /// Read the metadata of one entry.
    Stat,
    /// Read a file.
    Read,
    /// Create a folder.
    Mkdir,
    /// Write a new file.
    Write,
    /// Replace a file.
    Overwrite,
    /// Copy a file.
    Copy,
    /// Move or rename.
    Move,
    /// Move into Galamay's trash.
    Delete,
}

/// One effect of a call (section 3, `CallPreview.effects[]`).
///
/// `copy` and `move` carry `from` and `to`; every other operation carries
/// `path`. Decoding rejects an effect whose fields do not fit its operation:
/// a missing field, or a field that belongs to the other shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "EffectFields")]
pub struct Effect {
    /// The operation.
    pub op: EffectOp,
    /// The path, for single-path operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The source, for `move` and `copy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The target, for `move` and `copy`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The fields of an effect as they arrive, before the shape check.
#[derive(Deserialize)]
struct EffectFields {
    op: EffectOp,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

impl TryFrom<EffectFields> for Effect {
    type Error = String;

    fn try_from(e: EffectFields) -> Result<Self, Self::Error> {
        let two_paths = matches!(e.op, EffectOp::Copy | EffectOp::Move);
        let fits = if two_paths {
            e.from.is_some() && e.to.is_some() && e.path.is_none()
        } else {
            e.path.is_some() && e.from.is_none() && e.to.is_none()
        };
        if !fits {
            let op = serde_json::to_value(e.op)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let want = if two_paths {
                "`from` and `to` and no `path`"
            } else {
                "`path` and no `from` or `to`"
            };
            return Err(format!("an effect with op `{op}` must carry {want}"));
        }
        Ok(Effect {
            op: e.op,
            path: e.path,
            from: e.from,
            to: e.to,
        })
    }
}

/// A call shown for approval (section 3, `CallPreview`).
///
/// Every field is required. An unknown `risk` rejects the whole message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallPreview {
    /// The call id.
    pub call_id: String,
    /// Tool name.
    pub tool: String,
    /// One-line summary.
    pub summary: String,
    /// Risk.
    pub risk: Risk,
    /// Whether the call can be undone.
    pub reversible: bool,
    /// Why approval is needed, in plain language.
    pub reason: String,
    /// What the call will change.
    pub effects: Vec<Effect>,
}

/// One step that undo could not reverse (section 3, `UndoFailure`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoFailure {
    /// The step.
    pub step: u64,
    /// The path.
    pub path: String,
    /// Why, in plain language.
    pub reason: String,
}

/// Largest length of a `chat` value, in characters (section 3, `chat_ready`).
const MAX_CHAT_CHARS: usize = 64;

/// Reads a `chat` value and checks the section 3 rule: 1 to 64 characters
/// from `A-Z a-z 0-9 _ -`.
fn chat_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let chat = String::deserialize(deserializer)?;
    let valid = !chat.is_empty()
        && chat.len() <= MAX_CHAT_CHARS
        && chat
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if valid {
        Ok(chat)
    } else {
        Err(serde::de::Error::custom(
            "field `chat` must be 1 to 64 characters from A-Z a-z 0-9 _ -",
        ))
    }
}

/// Messages from the extension to the engine (section 3, "Extension to
/// engine"). Tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExtensionMessage {
    /// Pairing attempt.
    Pair {
        /// The six-digit code.
        code: String,
    },
    /// Open a session.
    Hello {
        /// The pairing token.
        token: String,
        /// The extension's version.
        ext_version: String,
    },
    /// A supported chat page is open, or its adapter state changed. A new
    /// `chat` value in a tab means a new conversation.
    ChatReady {
        /// Tab id.
        tab: TabId,
        /// Provider name.
        provider: String,
        /// Names the conversation: 1 to 64 characters from
        /// `A-Z a-z 0-9 _ -`; anything else is `bad_message`.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// Adapter state.
        state: AdapterState,
    },
    /// The tab closed or left the provider.
    ChatClosed {
        /// Tab id.
        tab: TabId,
    },
    /// The user sent a message in the chat. Sent before the AI starts
    /// answering.
    UserMessage {
        /// Tab id.
        tab: TabId,
        /// What the user typed, without the instruction block.
        text: String,
    },
    /// The AI finished a reply that the extension watched arrive.
    AssistantDone {
        /// Tab id.
        tab: TabId,
        /// The conversation, as in `chat_ready`. Section 4 runs each
        /// `(tab, chat, turn, call id)` at most once.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// Counts assistant replies in this chat from 1.
        turn: NonZeroU64,
        /// The reply as markdown.
        text: String,
        /// False when the reply was cut off or stopped.
        complete: bool,
    },
    /// Answers `send_text`: the text was typed and sent, or why not.
    Delivery {
        /// The `send_text` this answers.
        re: MessageId,
        /// Whether the text was typed and sent.
        ok: bool,
        /// Why not. `page_left_during_send` means the page reloaded or closed
        /// while the text was being typed, so it may or may not have been
        /// sent; `missing_marker` means the text did not start with a
        /// `[galamay` marker and was refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The user approved or denied calls.
    Decision {
        /// Task id.
        task: String,
        /// The calls decided.
        call_ids: Vec<String>,
        /// Approved or denied.
        allow: bool,
        /// How long the approval holds.
        remember: Remember,
    },
    /// The user pressed stop.
    Stop {
        /// Task id.
        task: String,
    },
    /// Undo a task, or one step of it.
    Undo {
        /// Task id.
        task: String,
        /// The step, or the whole task when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
    },
    /// Keepalive.
    Ping {},
}

/// Messages from the engine to the extension (section 3, "Engine to
/// extension"). Tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineMessage {
    /// Pairing worked.
    Paired {
        /// The `pair` this answers.
        re: MessageId,
        /// The new token.
        token: String,
    },
    /// Session open.
    Welcome {
        /// The `hello` this answers.
        re: MessageId,
        /// The engine's version.
        app_version: String,
    },
    /// The instruction block (section 5). The extension puts it in front of
    /// the user's next message in that tab, once per chat; a later block with
    /// different text goes in front of the next message once more, the same
    /// text never twice. Sent after each `chat_ready` with state `ready` and
    /// whenever the tool list or the scopes change.
    Instructions {
        /// Tab id.
        tab: TabId,
        /// The block. The extension ignores a text that does not start with
        /// `[galamay instructions]`.
        text: String,
    },
    /// Type this into the composer and send it. Answer: `delivery`. The
    /// extension types each `(task, seq)` at most once, even across
    /// reconnects; a repeat is answered with the earlier `delivery` result.
    SendText {
        /// Tab id.
        tab: TabId,
        /// Task id.
        task: String,
        /// Starts at 1 and goes up by one for each new text in a task; a
        /// repeat of the same text carries the same `seq`.
        seq: u64,
        /// The text. Must start with a `[galamay` marker, or the extension
        /// refuses it.
        text: String,
    },
    /// Create or update cards.
    Cards {
        /// Tab id.
        tab: TabId,
        /// Task id.
        task: String,
        /// The cards.
        cards: Vec<Card>,
    },
    /// Ask the user to approve calls.
    Approval {
        /// Tab id.
        tab: TabId,
        /// Task id.
        task: String,
        /// The calls.
        calls: Vec<CallPreview>,
    },
    /// The task changed state.
    TaskState {
        /// Tab id.
        tab: TabId,
        /// Task id.
        task: String,
        /// The new state.
        state: TaskState,
        /// Why.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Result of `undo`.
    UndoReport {
        /// The `undo` this answers.
        re: MessageId,
        /// Task id.
        task: String,
        /// Number of steps restored.
        restored: u64,
        /// Steps that could not be restored.
        failed: Vec<UndoFailure>,
    },
    /// Answers `ping`.
    Pong {
        /// The `ping` this answers.
        re: MessageId,
    },
    /// Something was refused.
    Error {
        /// The message this answers, when known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        re: Option<MessageId>,
        /// The error code.
        code: ErrorCode,
        /// Plain-language message.
        message: String,
    },
}

/// A message type of one direction of the link (section 3).
pub trait WireMessage: Serialize + DeserializeOwned {
    /// Every `type` value of this direction.
    const TYPES: &'static [&'static str];

    /// The `type` value of this message.
    fn type_name(&self) -> &'static str;
}

impl WireMessage for ExtensionMessage {
    const TYPES: &'static [&'static str] = &[
        "pair",
        "hello",
        "chat_ready",
        "chat_closed",
        "user_message",
        "assistant_done",
        "delivery",
        "decision",
        "stop",
        "undo",
        "ping",
    ];

    fn type_name(&self) -> &'static str {
        match self {
            Self::Pair { .. } => "pair",
            Self::Hello { .. } => "hello",
            Self::ChatReady { .. } => "chat_ready",
            Self::ChatClosed { .. } => "chat_closed",
            Self::UserMessage { .. } => "user_message",
            Self::AssistantDone { .. } => "assistant_done",
            Self::Delivery { .. } => "delivery",
            Self::Decision { .. } => "decision",
            Self::Stop { .. } => "stop",
            Self::Undo { .. } => "undo",
            Self::Ping {} => "ping",
        }
    }
}

impl WireMessage for EngineMessage {
    const TYPES: &'static [&'static str] = &[
        "paired",
        "welcome",
        "instructions",
        "send_text",
        "cards",
        "approval",
        "task_state",
        "undo_report",
        "pong",
        "error",
    ];

    fn type_name(&self) -> &'static str {
        match self {
            Self::Paired { .. } => "paired",
            Self::Welcome { .. } => "welcome",
            Self::Instructions { .. } => "instructions",
            Self::SendText { .. } => "send_text",
            Self::Cards { .. } => "cards",
            Self::Approval { .. } => "approval",
            Self::TaskState { .. } => "task_state",
            Self::UndoReport { .. } => "undo_report",
            Self::Pong { .. } => "pong",
            Self::Error { .. } => "error",
        }
    }
}

/// A message with its common fields (section 3): the sender's `id` and the
/// message itself. `v` is implied, and `re` lives in the messages that are
/// answers, where the spec requires it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope<M> {
    /// Unique per sender per connection.
    pub id: MessageId,
    /// The message.
    pub message: M,
}

impl<M> Envelope<M> {
    /// Wraps a message with its id.
    pub fn new(id: MessageId, message: M) -> Self {
        Self { id, message }
    }
}

/// Why a frame could not be decoded (section 2 and section 3).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// The frame is larger than [`MAX_FRAME_BYTES`]. Section 2: close the
    /// connection with code 1008.
    #[error("frame is {len} bytes, more than the limit of 1 MiB")]
    TooLarge {
        /// Size of the frame in bytes.
        len: usize,
    },
    /// The frame is not JSON. Section 2: close the connection with code 1008.
    #[error("frame is not valid JSON: {reason}")]
    InvalidJson {
        /// What the JSON reader reported.
        reason: String,
    },
    /// `v` is a number other than 1. Answer with error code `bad_version`.
    #[error("protocol version {found} is not supported; this side speaks version 1")]
    BadVersion {
        /// The message's `id`, when it could be read.
        id: Option<MessageId>,
        /// The `v` found, as JSON.
        found: String,
    },
    /// `type` is not a type of this direction. Answer with error code
    /// `unknown_type`.
    #[error("message type {found:?} is not known")]
    UnknownType {
        /// The message's `id`, when it could be read.
        id: Option<MessageId>,
        /// The `type` found.
        found: String,
    },
    /// A required field is missing or wrongly typed. Answer with error code
    /// `bad_message`.
    #[error("message is not valid: {reason}")]
    BadMessage {
        /// The message's `id`, when it could be read.
        id: Option<MessageId>,
        /// What is wrong, in plain language.
        reason: String,
    },
}

impl DecodeError {
    /// The error code to answer with, or `None` when section 2 says to close
    /// the connection with code 1008 instead.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::TooLarge { .. } | Self::InvalidJson { .. } => None,
            Self::BadVersion { .. } => Some(ErrorCode::BadVersion),
            Self::UnknownType { .. } => Some(ErrorCode::UnknownType),
            Self::BadMessage { .. } => Some(ErrorCode::BadMessage),
        }
    }

    /// The `id` of the refused message, to put in the `re` of the `error`
    /// answer. `None` when the id could not be read.
    pub fn reply_to(&self) -> Option<&MessageId> {
        match self {
            Self::TooLarge { .. } | Self::InvalidJson { .. } => None,
            Self::BadVersion { id, .. }
            | Self::UnknownType { id, .. }
            | Self::BadMessage { id, .. } => id.as_ref(),
        }
    }

    /// Whether section 2 says to close the connection with code 1008.
    pub fn closes_connection(&self) -> bool {
        self.code().is_none()
    }
}

/// A section 3 message could not be encoded. This does not happen for values made of
/// this module's types; the error exists because the JSON writer's API is
/// fallible.
#[derive(Debug, thiserror::Error)]
#[error("message could not be encoded: {0}")]
pub struct EncodeError(#[from] serde_json::Error);

fn bad_message(id: &Option<MessageId>, reason: impl Into<String>) -> DecodeError {
    DecodeError::BadMessage {
        id: id.clone(),
        reason: reason.into(),
    }
}

fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// Decodes one frame into a message of direction `M` (section 3).
///
/// Use `decode::<ExtensionMessage>` on the engine and
/// `decode::<EngineMessage>` on the extension side. See the module
/// documentation for the order of checks.
pub fn decode<M: WireMessage>(frame: &str) -> Result<Envelope<M>, DecodeError> {
    if frame.len() > MAX_FRAME_BYTES {
        return Err(DecodeError::TooLarge { len: frame.len() });
    }
    let value: Value = serde_json::from_str(frame).map_err(|e| DecodeError::InvalidJson {
        reason: e.to_string(),
    })?;
    let Value::Object(map) = value else {
        return Err(bad_message(
            &None,
            format!("a message must be a JSON object, not {}", json_kind(&value)),
        ));
    };

    // Read the id first, best effort, so every later error can name it.
    let id_field = map.get("id");
    let readable_id = match id_field {
        Some(Value::String(s)) => MessageId::new(s.clone()).ok(),
        _ => None,
    };

    match map.get("v") {
        None => return Err(bad_message(&readable_id, "missing field `v`")),
        Some(Value::Number(n)) => {
            if n.as_f64() != Some(1.0) {
                return Err(DecodeError::BadVersion {
                    id: readable_id,
                    found: n.to_string(),
                });
            }
        }
        Some(other) => {
            return Err(bad_message(
                &readable_id,
                format!("field `v` must be a number, not {}", json_kind(other)),
            ));
        }
    }

    let type_name = match map.get("type") {
        None => return Err(bad_message(&readable_id, "missing field `type`")),
        Some(Value::String(s)) => s.as_str(),
        Some(other) => {
            return Err(bad_message(
                &readable_id,
                format!("field `type` must be a string, not {}", json_kind(other)),
            ));
        }
    };
    if !M::TYPES.contains(&type_name) {
        return Err(DecodeError::UnknownType {
            id: readable_id,
            found: type_name.to_owned(),
        });
    }

    let id = match id_field {
        None => return Err(bad_message(&None, "missing field `id`")),
        Some(Value::String(s)) => {
            MessageId::new(s.clone()).map_err(|e| bad_message(&None, format!("field `id`: {e}")))?
        }
        Some(other) => {
            return Err(bad_message(
                &None,
                format!("field `id` must be a string, not {}", json_kind(other)),
            ));
        }
    };
    let known_id = Some(id.clone());

    // `re` is optional on every message; when present it must be a valid id.
    // Messages that are answers require it; serde checks that below.
    match map.get("re") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => {
            if let Err(e) = MessageId::new(s.clone()) {
                return Err(bad_message(&known_id, format!("field `re`: {e}")));
            }
        }
        Some(other) => {
            return Err(bad_message(
                &known_id,
                format!("field `re` must be a string, not {}", json_kind(other)),
            ));
        }
    }

    let message =
        M::deserialize(Value::Object(map)).map_err(|e| bad_message(&known_id, e.to_string()))?;
    Ok(Envelope { id, message })
}

#[derive(Serialize)]
struct Outgoing<'a, M> {
    v: u64,
    id: &'a MessageId,
    #[serde(flatten)]
    message: &'a M,
}

/// Encodes a message as one JSON frame with `v`, `id`, `type` and its fields
/// (section 3). Optional fields that are absent are left out.
pub fn encode<M: WireMessage>(envelope: &Envelope<M>) -> Result<String, EncodeError> {
    Ok(serde_json::to_string(&Outgoing {
        v: PROTOCOL_VERSION,
        id: &envelope.id,
        message: &envelope.message,
    })?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ext(frame: &str) -> Result<Envelope<ExtensionMessage>, DecodeError> {
        decode::<ExtensionMessage>(frame)
    }

    fn eng(frame: &str) -> Result<Envelope<EngineMessage>, DecodeError> {
        decode::<EngineMessage>(frame)
    }

    fn code_of<M: std::fmt::Debug>(r: Result<M, DecodeError>) -> Option<ErrorCode> {
        r.expect_err("expected an error").code()
    }

    #[test]
    fn valid_ping_decodes() {
        let env = ext(r#"{"v":1,"type":"ping","id":"m1"}"#).unwrap();
        assert_eq!(env.id.as_str(), "m1");
        assert_eq!(env.message, ExtensionMessage::Ping {});
    }

    #[test]
    fn version_other_than_one_is_bad_version() {
        for v in ["2", "0", "-1", "1.5", "100000000000000000000"] {
            let frame = format!(r#"{{"v":{v},"type":"ping","id":"m1"}}"#);
            let err = ext(&frame).unwrap_err();
            assert_eq!(err.code(), Some(ErrorCode::BadVersion), "v={v}");
            assert_eq!(err.reply_to().map(MessageId::as_str), Some("m1"));
        }
    }

    #[test]
    fn version_one_written_as_float_is_accepted() {
        assert!(ext(r#"{"v":1.0,"type":"ping","id":"m1"}"#).is_ok());
    }

    #[test]
    fn version_checked_before_type() {
        let err = ext(r#"{"v":2,"type":"nope","id":"m1"}"#).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadVersion));
    }

    #[test]
    fn missing_version_is_bad_message() {
        assert_eq!(
            code_of(ext(r#"{"type":"ping","id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn wrongly_typed_version_is_bad_message() {
        for v in [r#""1""#, "true", "null", "[1]"] {
            let frame = format!(r#"{{"v":{v},"type":"ping","id":"m1"}}"#);
            assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "v={v}");
        }
    }

    #[test]
    fn unknown_type_is_unknown_type() {
        let err = ext(r#"{"v":1,"type":"launch_missiles","id":"m1"}"#).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::UnknownType));
        assert_eq!(err.reply_to().map(MessageId::as_str), Some("m1"));
    }

    #[test]
    fn type_of_the_other_direction_is_unknown_type() {
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"pong","id":"m1","re":"x"}"#)),
            Some(ErrorCode::UnknownType)
        );
        assert_eq!(
            code_of(eng(r#"{"v":1,"type":"ping","id":"m1"}"#)),
            Some(ErrorCode::UnknownType)
        );
    }

    #[test]
    fn type_is_case_sensitive() {
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"PING","id":"m1"}"#)),
            Some(ErrorCode::UnknownType)
        );
    }

    #[test]
    fn missing_or_wrongly_typed_type_is_bad_message() {
        assert_eq!(
            code_of(ext(r#"{"v":1,"id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":7,"id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn id_must_be_1_to_64_characters() {
        let ok64 = "é".repeat(64);
        assert!(ext(&format!(r#"{{"v":1,"type":"ping","id":"{ok64}"}}"#)).is_ok());
        let too_long = "a".repeat(65);
        let err = ext(&format!(r#"{{"v":1,"type":"ping","id":"{too_long}"}}"#)).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadMessage));
        assert_eq!(err.reply_to(), None);
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"ping","id":""}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn id_length_counts_characters_not_bytes() {
        // 64 two-byte characters = 128 bytes: still valid.
        assert!(MessageId::new("ж".repeat(64)).is_ok());
        assert!(MessageId::new("ж".repeat(65)).is_err());
    }

    #[test]
    fn missing_or_wrongly_typed_id_is_bad_message() {
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"ping"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"ping","id":5}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn re_when_present_must_be_a_valid_id() {
        assert!(ext(r#"{"v":1,"type":"ping","id":"m1","re":"m0"}"#).is_ok());
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"ping","id":"m1","re":5}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"ping","id":"m1","re":""}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn answers_require_re() {
        assert_eq!(
            code_of(ext(r#"{"v":1,"type":"delivery","id":"m1","ok":true}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(eng(r#"{"v":1,"type":"pong","id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(eng(
                r#"{"v":1,"type":"welcome","id":"m1","app_version":"1"}"#
            )),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn error_re_is_optional() {
        let env =
            eng(r#"{"v":1,"type":"error","id":"e1","code":"busy","message":"later"}"#).unwrap();
        assert_eq!(
            env.message,
            EngineMessage::Error {
                re: None,
                code: ErrorCode::Busy,
                message: "later".into()
            }
        );
    }

    #[test]
    fn unknown_extra_fields_are_ignored() {
        let env =
            ext(r#"{"v":1,"type":"stop","id":"m1","task":"t1","future":{"x":[1,2]},"z":null}"#)
                .unwrap();
        assert_eq!(env.message, ExtensionMessage::Stop { task: "t1".into() });
        let env = ext(r#"{"v":1,"type":"ping","id":"m1","extra":1}"#).unwrap();
        assert_eq!(env.message, ExtensionMessage::Ping {});
    }

    #[test]
    fn unknown_fields_in_nested_objects_are_ignored() {
        let frame = json!({"v":1,"type":"undo_report","id":"m","re":"u","task":"t","restored":1,
            "failed":[{"step":2,"path":"C:/a","reason":"changed","extra":true}]})
        .to_string();
        assert!(eng(&frame).is_ok());
    }

    #[test]
    fn missing_required_field_is_bad_message() {
        let cases = [
            r#"{"v":1,"type":"pair","id":"m"}"#,
            r#"{"v":1,"type":"hello","id":"m","token":"t"}"#,
            r#"{"v":1,"type":"chat_ready","id":"m","tab":1,"chat":"k1","provider":"p"}"#,
            r#"{"v":1,"type":"chat_closed","id":"m"}"#,
            r#"{"v":1,"type":"user_message","id":"m","tab":1}"#,
            r#"{"v":1,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":1,"text":"x"}"#,
            r#"{"v":1,"type":"decision","id":"m","task":"t","call_ids":[],"allow":true}"#,
            r#"{"v":1,"type":"stop","id":"m"}"#,
            r#"{"v":1,"type":"undo","id":"m"}"#,
        ];
        for frame in cases {
            assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn wrongly_typed_field_is_bad_message() {
        let cases = [
            r#"{"v":1,"type":"chat_closed","id":"m","tab":"1"}"#,
            r#"{"v":1,"type":"chat_closed","id":"m","tab":1.5}"#,
            r#"{"v":1,"type":"chat_ready","id":"m","tab":1,"chat":"k1","provider":"p","state":"sleepy"}"#,
            r#"{"v":1,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":1,"text":"x","complete":"yes"}"#,
            r#"{"v":1,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":-1,"text":"x","complete":true}"#,
            r#"{"v":1,"type":"decision","id":"m","task":"t","call_ids":[1],"allow":true,"remember":"once"}"#,
            r#"{"v":1,"type":"decision","id":"m","task":"t","call_ids":[],"allow":true,"remember":"forever"}"#,
            r#"{"v":1,"type":"delivery","id":"m","re":"x","ok":true,"error":5}"#,
            r#"{"v":1,"type":"undo","id":"m","task":"t","step":"2"}"#,
            r#"{"v":1,"type":"stop","id":"m","task":null}"#,
        ];
        for frame in cases {
            assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn send_text_carries_seq() {
        let env = eng(r#"{"v":1,"type":"send_text","id":"e1","tab":2,"task":"t1","seq":3,"text":"[galamay results]"}"#)
            .unwrap();
        assert_eq!(
            env.message,
            EngineMessage::SendText {
                tab: 2,
                task: "t1".into(),
                seq: 3,
                text: "[galamay results]".into(),
            }
        );
        let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert_eq!(again["seq"], json!(3));
    }

    #[test]
    fn send_text_without_integer_seq_is_bad_message() {
        for seq in [
            "",
            r#","seq":null"#,
            r#","seq":"1""#,
            r#","seq":1.5"#,
            r#","seq":-1"#,
            r#","seq":true"#,
        ] {
            let frame = format!(
                r#"{{"v":1,"type":"send_text","id":"e1","tab":2,"task":"t1","text":"x"{seq}}}"#
            );
            assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    fn cards_frame(card: &str) -> String {
        format!(r#"{{"v":1,"type":"cards","id":"e1","tab":2,"task":"t1","cards":[{card}]}}"#)
    }

    #[test]
    fn card_detail_and_raw_are_optional() {
        let env = eng(&cards_frame(
            r#"{"id":"t1:3:c1","call_id":"c1","tool":"fs.stat","summary":"s","status":"waiting","reversible":false}"#,
        ))
        .unwrap();
        let EngineMessage::Cards { cards, .. } = &env.message else {
            panic!("not cards");
        };
        assert_eq!(cards[0].detail, None);
        assert_eq!(cards[0].raw, None);
        let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert!(again["cards"][0].get("detail").is_none());
        assert!(again["cards"][0].get("raw").is_none());
    }

    #[test]
    fn card_other_fields_are_required() {
        let full = json!({"id":"t1:3:c1","call_id":"c1","tool":"fs.stat","summary":"s","status":"waiting","reversible":false});
        for field in ["id", "call_id", "tool", "summary", "status", "reversible"] {
            let mut card = full.clone();
            card.as_object_mut().unwrap().remove(field);
            assert_eq!(
                code_of(eng(&cards_frame(&card.to_string()))),
                Some(ErrorCode::BadMessage),
                "{field}"
            );
        }
    }

    #[test]
    fn unknown_card_status_rejects_the_message() {
        let frame = cards_frame(
            r#"{"id":"t1:3:c1","call_id":"c1","tool":"fs.stat","summary":"s","status":"paused","reversible":false}"#,
        );
        assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage));
    }

    #[test]
    fn call_preview_fields_are_required_and_unknown_risk_rejects_the_message() {
        let full = json!({"call_id":"c1","tool":"fs.delete","summary":"s","risk":"delete","reversible":true,
            "reason":"r","effects":[{"op":"delete","path":"C:/a"}]});
        let frame = |preview: &Value| {
            json!({"v":1,"type":"approval","id":"e1","tab":2,"task":"t1","calls":[preview]})
                .to_string()
        };
        assert!(eng(&frame(&full)).is_ok());
        for field in [
            "call_id",
            "tool",
            "summary",
            "risk",
            "reversible",
            "reason",
            "effects",
        ] {
            let mut preview = full.clone();
            preview.as_object_mut().unwrap().remove(field);
            assert_eq!(
                code_of(eng(&frame(&preview))),
                Some(ErrorCode::BadMessage),
                "{field}"
            );
        }
        let mut risky = full.clone();
        risky["risk"] = json!("chaos");
        assert_eq!(code_of(eng(&frame(&risky))), Some(ErrorCode::BadMessage));
    }

    fn with_chat(chat: Option<&str>) -> [String; 2] {
        let field = chat.map(|c| format!(r#""chat":{c},"#)).unwrap_or_default();
        [
            format!(
                r#"{{"v":1,"type":"chat_ready","id":"m","tab":1,{field}"provider":"p","state":"ready"}}"#
            ),
            format!(
                r#"{{"v":1,"type":"assistant_done","id":"m","tab":1,{field}"turn":1,"text":"x","complete":true}}"#
            ),
        ]
    }

    #[test]
    fn chat_is_required_on_chat_ready_and_assistant_done() {
        for frame in with_chat(Some(r#""k-1_Z9""#)) {
            assert!(ext(&frame).is_ok(), "{frame}");
        }
        let max = format!("\"{}\"", "a".repeat(64));
        for frame in with_chat(Some(&max)) {
            assert!(ext(&frame).is_ok(), "{frame}");
        }
        for frame in with_chat(None) {
            assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn chat_must_be_1_to_64_safe_characters() {
        let too_long = format!("\"{}\"", "a".repeat(65));
        for bad in [
            r#""""#,
            too_long.as_str(),
            r#""a b""#,
            r#""a.b""#,
            r#""a/b""#,
            r#""chät""#,
            "7",
            "null",
            "[]",
        ] {
            for frame in with_chat(Some(bad)) {
                assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "{frame}");
            }
        }
    }

    #[test]
    fn chat_round_trips() {
        let env = ext(&with_chat(Some(r#""conv_42""#))[1]).unwrap();
        let ExtensionMessage::AssistantDone { chat, .. } = &env.message else {
            panic!("not assistant_done");
        };
        assert_eq!(chat, "conv_42");
        assert_eq!(
            decode::<ExtensionMessage>(&encode(&env).unwrap()).unwrap(),
            env
        );
    }

    #[test]
    fn skipped_is_a_card_status() {
        let env = eng(&cards_frame(
            r#"{"id":"t1:3:c2","call_id":"c2","tool":"fs.stat","summary":"s","status":"skipped","reversible":false}"#,
        ))
        .unwrap();
        let EngineMessage::Cards { cards, .. } = &env.message else {
            panic!("not cards");
        };
        assert_eq!(cards[0].status, CardStatus::Skipped);
    }

    fn approval_with(effect: Value) -> String {
        json!({"v":1,"type":"approval","id":"e1","tab":2,"task":"t1","calls":[{"call_id":"c1",
            "tool":"fs.move","summary":"s","risk":"write","reversible":true,"reason":"r",
            "effects":[effect]}]})
        .to_string()
    }

    #[test]
    fn every_effect_op_of_the_spec_is_accepted_with_its_fields() {
        for op in [
            "list",
            "stat",
            "read",
            "mkdir",
            "write",
            "overwrite",
            "delete",
        ] {
            let frame = approval_with(json!({"op": op, "path": "C:/a"}));
            let env = eng(&frame).unwrap_or_else(|e| panic!("{op}: {e}"));
            let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
            assert_eq!(
                again["calls"][0]["effects"][0],
                json!({"op": op, "path": "C:/a"})
            );
        }
        for op in ["copy", "move"] {
            let frame = approval_with(json!({"op": op, "from": "C:/a", "to": "C:/b"}));
            assert!(eng(&frame).is_ok(), "{op}");
        }
    }

    #[test]
    fn effect_whose_fields_do_not_fit_its_op_is_bad_message() {
        let cases = [
            json!({"op": "list"}),
            json!({"op": "list", "from": "C:/a"}),
            json!({"op": "delete", "path": "C:/a", "to": "C:/b"}),
            json!({"op": "write", "from": "C:/a", "to": "C:/b"}),
            json!({"op": "move", "path": "C:/a"}),
            json!({"op": "move", "from": "C:/a"}),
            json!({"op": "copy", "to": "C:/b"}),
            json!({"op": "copy", "from": "C:/a", "to": "C:/b", "path": "C:/c"}),
            json!({"op": "read", "path": 5}),
        ];
        for effect in cases {
            assert_eq!(
                code_of(eng(&approval_with(effect.clone()))),
                Some(ErrorCode::BadMessage),
                "{effect}"
            );
        }
    }

    #[test]
    fn unknown_effect_op_is_bad_message() {
        for op in ["rename", "MOVE", "exec", ""] {
            let frame = approval_with(json!({"op": op, "path": "C:/a"}));
            assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage), "{op}");
        }
    }

    #[test]
    fn turn_counts_from_one() {
        let frame = r#"{"v":1,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":0,"text":"x","complete":true}"#;
        assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage));
    }

    #[test]
    fn optional_fields_may_be_absent_or_null() {
        assert!(ext(r#"{"v":1,"type":"undo","id":"m","task":"t"}"#).is_ok());
        assert!(ext(r#"{"v":1,"type":"undo","id":"m","task":"t","step":null}"#).is_ok());
        assert!(ext(r#"{"v":1,"type":"delivery","id":"m","re":"s","ok":false}"#).is_ok());
    }

    #[test]
    fn non_object_frame_is_bad_message() {
        for frame in ["[]", "1", r#""ping""#, "null"] {
            assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn invalid_json_closes_the_connection() {
        let err = ext("{nope").unwrap_err();
        assert!(matches!(err, DecodeError::InvalidJson { .. }));
        assert!(err.closes_connection());
        assert_eq!(err.code(), None);
    }

    #[test]
    fn oversized_frame_closes_the_connection() {
        let frame = format!(
            r#"{{"v":1,"type":"user_message","id":"m","tab":1,"text":"{}"}}"#,
            "a".repeat(MAX_FRAME_BYTES)
        );
        let err = ext(&frame).unwrap_err();
        assert!(matches!(err, DecodeError::TooLarge { .. }));
        assert!(err.closes_connection());
    }

    #[test]
    fn deeply_nested_frame_is_rejected_without_overflow() {
        let frame = format!(
            r#"{{"v":1,"type":"ping","id":"m","x":{}{}}}"#,
            "[".repeat(10_000),
            "]".repeat(10_000)
        );
        let err = ext(&frame).unwrap_err();
        assert!(err.closes_connection());
    }

    #[test]
    fn encode_writes_version_type_id_and_fields() {
        let env = Envelope::new(
            MessageId::new("e1").unwrap(),
            EngineMessage::TaskState {
                tab: 3,
                task: "t1".into(),
                state: TaskState::WaitingApproval,
                reason: None,
            },
        );
        let value: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert_eq!(
            value,
            json!({"v":1,"id":"e1","type":"task_state","tab":3,"task":"t1","state":"waiting_approval"})
        );
    }

    #[test]
    fn encode_then_decode_is_identity() {
        let env = Envelope::new(
            MessageId::new("x").unwrap(),
            ExtensionMessage::Delivery {
                re: MessageId::new("s1").unwrap(),
                ok: false,
                error: Some("composer not found".into()),
            },
        );
        let back = decode::<ExtensionMessage>(&encode(&env).unwrap()).unwrap();
        assert_eq!(back, env);
        let ping = Envelope::new(MessageId::new("p").unwrap(), ExtensionMessage::Ping {});
        assert_eq!(encode(&ping).unwrap(), r#"{"v":1,"id":"p","type":"ping"}"#);
    }

    #[test]
    fn type_names_match_the_type_tables() {
        let samples: Vec<ExtensionMessage> = vec![
            ExtensionMessage::Pair { code: "1".into() },
            ExtensionMessage::Ping {},
        ];
        for m in samples {
            let tag = serde_json::to_value(&m).unwrap()["type"].clone();
            assert_eq!(tag, json!(m.type_name()));
            assert!(ExtensionMessage::TYPES.contains(&m.type_name()));
        }
        let e = EngineMessage::Pong {
            re: MessageId::new("p").unwrap(),
        };
        assert_eq!(
            serde_json::to_value(&e).unwrap()["type"],
            json!(e.type_name())
        );
    }

    #[test]
    fn error_codes_are_the_spec_strings() {
        let all = [
            ErrorCode::BadVersion,
            ErrorCode::UnknownType,
            ErrorCode::BadMessage,
            ErrorCode::Unauthorized,
            ErrorCode::PairingClosed,
            ErrorCode::BadCode,
            ErrorCode::UnknownTab,
            ErrorCode::UnknownTask,
            ErrorCode::Busy,
            ErrorCode::Internal,
        ];
        let names: Vec<String> = all
            .iter()
            .map(|c| {
                serde_json::to_value(c)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(
            names,
            [
                "bad_version",
                "unknown_type",
                "bad_message",
                "unauthorized",
                "pairing_closed",
                "bad_code",
                "unknown_tab",
                "unknown_task",
                "busy",
                "internal"
            ]
        );
        for c in all {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        }
    }

    #[test]
    fn enum_strings_are_the_spec_strings() {
        let states: Vec<Value> = [
            AdapterState::Ready,
            AdapterState::Busy,
            AdapterState::SignedOut,
            AdapterState::MessageCap,
            AdapterState::Captcha,
            AdapterState::NeedsUser,
            AdapterState::Error,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            Value::Array(states),
            json!([
                "ready",
                "busy",
                "signed_out",
                "message_cap",
                "captcha",
                "needs_user",
                "error"
            ])
        );
        let task: Vec<Value> = [
            TaskState::Running,
            TaskState::WaitingApproval,
            TaskState::Paused,
            TaskState::Done,
            TaskState::Stopped,
            TaskState::Failed,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            Value::Array(task),
            json!([
                "running",
                "waiting_approval",
                "paused",
                "done",
                "stopped",
                "failed"
            ])
        );
        let card: Vec<Value> = [
            CardStatus::Waiting,
            CardStatus::NeedsApproval,
            CardStatus::Running,
            CardStatus::Done,
            CardStatus::Failed,
            CardStatus::Blocked,
            CardStatus::Denied,
            CardStatus::Skipped,
            CardStatus::Undone,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            Value::Array(card),
            json!([
                "waiting",
                "needs_approval",
                "running",
                "done",
                "failed",
                "blocked",
                "denied",
                "skipped",
                "undone"
            ])
        );
        let ops: Vec<Value> = [
            EffectOp::List,
            EffectOp::Stat,
            EffectOp::Read,
            EffectOp::Mkdir,
            EffectOp::Write,
            EffectOp::Overwrite,
            EffectOp::Copy,
            EffectOp::Move,
            EffectOp::Delete,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(
            Value::Array(ops),
            json!([
                "list",
                "stat",
                "read",
                "mkdir",
                "write",
                "overwrite",
                "copy",
                "move",
                "delete"
            ])
        );
        assert_eq!(serde_json::to_value(Remember::Once).unwrap(), json!("once"));
        assert_eq!(serde_json::to_value(Remember::Task).unwrap(), json!("task"));
        assert_eq!(
            serde_json::to_value([Risk::Write, Risk::Delete, Risk::Overwrite]).unwrap(),
            json!(["write", "delete", "overwrite"])
        );
        assert_eq!(
            serde_json::to_value([
                DetailKind::Text,
                DetailKind::List,
                DetailKind::Diff,
                DetailKind::Error
            ])
            .unwrap(),
            json!(["text", "list", "diff", "error"])
        );
    }
}

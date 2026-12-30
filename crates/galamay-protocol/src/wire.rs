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
//! 4. `v` is a number other than 3: [`DecodeError::BadVersion`].
//! 5. `type` is not a type of this direction: [`DecodeError::UnknownType`].
//! 6. `id` or `re` is missing where required, wrongly typed or not 1 to 64
//!    characters long, any field of the type is missing or wrongly typed, or
//!    the message breaks a limit a receiver checks (section 3, "Limits are
//!    strict on receipt"): [`DecodeError::BadMessage`].
//!
//! Unknown extra fields are ignored, except in an effect, where they make
//! the message invalid. A `cause` on an `error` whose code is not
//! `pairing_closed` is ignored, whatever it holds.

use std::fmt;
use std::num::NonZeroU64;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol version this crate speaks (section 3, field `v`).
pub const PROTOCOL_VERSION: u64 = 3;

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

/// 32 bytes written as base64url without padding, exactly 43 characters: a
/// nonce, a share, a proof or a preview token (section 3). Any other
/// spelling is `bad_message`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Bytes32([u8; crate::auth::RAW_LEN]);

impl Bytes32 {
    /// Wraps raw bytes.
    pub fn new(bytes: [u8; crate::auth::RAW_LEN]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn bytes(&self) -> &[u8; crate::auth::RAW_LEN] {
        &self.0
    }

    /// Reads the 43-character text form.
    pub fn parse(text: &str) -> Option<Self> {
        crate::auth::decode_b64(text).map(Self)
    }

    /// The 43-character text form.
    pub fn to_text(&self) -> String {
        crate::auth::encode_b64(&self.0)
    }
}

impl fmt::Debug for Bytes32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes32({})", self.to_text())
    }
}

impl fmt::Display for Bytes32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl TryFrom<String> for Bytes32 {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| {
            "nonces, shares, proofs and previews must be 43 base64url characters".to_owned()
        })
    }
}

impl From<Bytes32> for String {
    fn from(value: Bytes32) -> Self {
        value.to_text()
    }
}

/// 64 bytes written as base64url without padding, exactly 86 characters: a
/// pairing tag (section 3). Any other spelling is `bad_message`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Bytes64([u8; crate::auth::TAG_LEN]);

impl Bytes64 {
    /// Wraps raw bytes.
    pub fn new(bytes: [u8; crate::auth::TAG_LEN]) -> Self {
        Self(bytes)
    }

    /// The raw bytes.
    pub fn bytes(&self) -> &[u8; crate::auth::TAG_LEN] {
        &self.0
    }

    /// Reads the 86-character text form.
    pub fn parse(text: &str) -> Option<Self> {
        crate::auth::decode_b64_exact::<{ crate::auth::TAG_LEN }>(text).map(Self)
    }

    /// The 86-character text form.
    pub fn to_text(&self) -> String {
        crate::auth::encode_b64(&self.0)
    }
}

impl fmt::Debug for Bytes64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bytes64({})", self.to_text())
    }
}

impl fmt::Display for Bytes64 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_text())
    }
}

impl TryFrom<String> for Bytes64 {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| "pairing tags must be 86 base64url characters".to_owned())
    }
}

impl From<Bytes64> for String {
    fn from(value: Bytes64) -> Self {
        value.to_text()
    }
}

/// Longest reply the extension sends as `text`, in UTF-16 code units
/// (section 3, "Reply size"). At most 6 bytes per unit after JSON escaping,
/// so one `assistant_done` always fits [`MAX_FRAME_BYTES`].
pub const MAX_REPLY_CHARS: u64 = 170_000;

/// Length of a text in UTF-16 code units, as the extension counts it
/// (JavaScript's `string.length`).
pub fn utf16_len(text: &str) -> u64 {
    text.chars().map(|c| c.len_utf16() as u64).sum()
}

/// Most failed steps one `undo_report` lists (section 3, "Frame size");
/// `more_failed` counts the rest.
pub const MAX_UNDO_FAILURES_LISTED: usize = 100;

/// Longest `path` of a listed undo failure, in characters (section 3,
/// "Frame size").
pub const MAX_UNDO_PATH_CHARS: usize = 512;

/// Longest `reason` of a listed undo failure, in characters.
pub const MAX_UNDO_REASON_CHARS: usize = 500;

/// Longest `reason` of a `task_state` and `message` of an `error`, in
/// characters.
pub const MAX_NOTE_CHARS: usize = 2_000;

/// Longest `text` of a `send_text`, in characters: a results message of
/// section 5.
pub const MAX_SEND_TEXT_CHARS: usize = crate::text::MAX_MESSAGE_CHARS;

/// Longest `text` of a `say`, in characters.
pub const MAX_SAY_CHARS: usize = 8_000;

/// Longest `text` of an `instructions`, in characters.
pub const MAX_INSTRUCTIONS_CHARS: usize = 100_000;
/// Most prompts in the user's library (section 6, "Prompt library").
pub const MAX_PROMPTS: usize = 100;
/// Longest name of a prompt.
pub const MAX_PROMPT_NAME_CHARS: usize = 32;
/// Longest text of one prompt, in characters.
pub const MAX_PROMPT_CHARS: usize = 8_000;
/// Longest text of all prompts together, in characters.
pub const MAX_PROMPTS_CHARS: usize = 100_000;

/// Longest `notes` of an `instructions`, in characters.
pub const MAX_NOTES_CHARS: usize = 8_000;

/// Longest `cause` of an `error`, in characters (section 2, "Why pairing is
/// closed").
pub const MAX_CAUSE_CHARS: usize = 32;

/// Longest `summary` of a card or a call preview, and longest `reason` of a
/// call preview, in characters (section 7 item 14).
pub const MAX_SUMMARY_CHARS: usize = 2_048;

/// Longest card `id`, in characters: `<task>:<step>:<call id>` with a task
/// id of at most 64 characters, a step of at most 10 digits and a call id of
/// at most 32.
pub const MAX_CARD_ID_CHARS: usize = 64 + 1 + 10 + 1 + crate::parse::MAX_CALL_ID_CHARS;

/// Longest card `raw`, in characters.
pub const MAX_RAW_CHARS: usize = 4_000;

/// Longest path of an effect (`path`, `from`, `to`), in characters.
pub const MAX_EFFECT_PATH_CHARS: usize = 512;

/// Most entries of a call preview's `contents.sample`.
pub const MAX_SAMPLE_ENTRIES: usize = 20;

/// Longest entry of a call preview's `contents.sample`, in characters.
pub const MAX_SAMPLE_ENTRY_CHARS: usize = 512;

/// Longest `command.program` of a call preview, in characters.
pub const MAX_COMMAND_PROGRAM_CHARS: usize = 1_024;

/// Most `command.args` of a call preview.
pub const MAX_COMMAND_ARGS: usize = 100;

/// Longest `command.line` of a call preview, in characters; the `args`
/// together are at most this long too.
pub const MAX_COMMAND_LINE_CHARS: usize = 8_191;

/// Longest `command.class_why` of a call preview, in characters.
pub const MAX_COMMAND_CLASS_WHY_CHARS: usize = 100;

/// Longest `command.input` (a process id) and `command.terminal` (the name
/// of a terminal) of a call preview, in characters.
pub const MAX_COMMAND_NAME_CHARS: usize = 32;

/// Longest server name (section 6, "Connected servers").
pub const MAX_SERVER_NAME_CHARS: usize = 24;
/// Longest server tool name in an `external` preview.
pub const MAX_EXTERNAL_TOOL_CHARS: usize = 128;
/// Longest `arguments` text of an `external` preview.
pub const MAX_EXTERNAL_ARGUMENTS_CHARS: usize = 12_000;

/// Most attachments of one `send_text`.
pub const MAX_ATTACHMENTS: usize = 8;
/// Largest attachment, in bytes.
pub const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// Bytes in one `attachment_part`, before base64.
pub const ATTACHMENT_PART_BYTES: usize = 384 * 1024;
/// Longest attachment id.
pub const MAX_ATTACHMENT_ID_CHARS: usize = 16;
/// Longest attachment file name.
pub const MAX_ATTACHMENT_NAME_CHARS: usize = 128;
/// Longest attachment media type.
pub const MAX_ATTACHMENT_MIME_CHARS: usize = 100;

/// A file sent with a `send_text` (section 3, "Attachments").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// Its id within the task: 1 to 16 of `a-z 0-9 -`.
    pub id: String,
    /// The file name to give it, without folders.
    pub name: String,
    /// Its media type, such as `image/png`.
    pub mime: String,
    /// Its size in bytes, at most [`MAX_ATTACHMENT_BYTES`].
    pub bytes: u64,
    /// SHA-256 of its bytes, 64 lowercase hex digits. The extension checks
    /// it before attaching.
    pub sha256: String,
}

impl Attachment {
    /// The limits of section 3, "Attachments".
    pub fn check(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= MAX_ATTACHMENT_ID_CHARS
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !id_ok {
            return Err("an attachment id must be 1 to 16 of a-z 0-9 -".into());
        }
        within("an attachment name", &self.name, MAX_ATTACHMENT_NAME_CHARS)?;
        let name_ok = !self.name.trim().is_empty()
            && !self.name.chars().any(|c| {
                c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            });
        if !name_ok {
            return Err("an attachment name must be a plain file name".into());
        }
        within(
            "an attachment media type",
            &self.mime,
            MAX_ATTACHMENT_MIME_CHARS,
        )?;
        if self.bytes > MAX_ATTACHMENT_BYTES {
            return Err("an attachment is larger than the limit".into());
        }
        let hash_ok = self.sha256.len() == 64
            && self
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !hash_ok {
            return Err("an attachment `sha256` must be 64 lowercase hex digits".into());
        }
        Ok(())
    }
}

/// Most entries in a `processes` message.
pub const MAX_PROCESS_ENTRIES: usize = 16;

/// Longest process `id`, in characters.
pub const MAX_PROCESS_ID_CHARS: usize = 16;

/// Longest `command` of a `processes` entry, in characters.
pub const MAX_PROCESS_COMMAND_CHARS: usize = 256;

/// Longest `state` of a `processes` entry, in characters.
pub const MAX_PROCESS_STATE_CHARS: usize = 200;

/// Most items of a task's list in `task_state`.
pub const MAX_TODO_ITEMS: usize = 50;

/// Longest `text` of one item of that list, in characters.
pub const MAX_TODO_TEXT_CHARS: usize = 300;

/// Most lines in a call preview's `content` (section 3, `CallPreview`).
pub const MAX_CONTENT_LINES: usize = 200;

/// Longest `text` of one `content` line, in characters.
pub const MAX_CONTENT_LINE_CHARS: usize = 300;

/// Most characters of all `content` line texts together.
pub const MAX_CONTENT_CHARS: usize = 12_000;

/// Fails with `what` when `text` has more than `max` characters (Unicode
/// scalar values, as section 3 counts them).
fn within(what: &str, text: &str, max: usize) -> Result<(), String> {
    if text.chars().count() > max {
        Err(format!("{what} is longer than {max} characters"))
    } else {
        Ok(())
    }
}

/// A reply too large to send (section 3, `assistant_done.oversize`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Oversize {
    /// The reply's length in UTF-16 code units.
    pub chars: u64,
    /// The limit, [`MAX_REPLY_CHARS`].
    pub limit: u64,
}

/// One call decided in a `decision` (section 3, `DecidedCall`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DecidedCall {
    /// The call id.
    pub call_id: String,
    /// The `preview` of the `CallPreview` the user was shown.
    pub preview: Bytes32,
}

/// What a folder holds, for a call that deletes or moves it (section 3,
/// `CallPreview.contents`; section 7 item 13). Carried unchanged from the
/// node's preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderContents {
    /// Files below the folder, at any depth.
    pub files: u64,
    /// Folders below the folder, at any depth, not counting the folder.
    pub folders: u64,
    /// Total size of the files, in bytes.
    pub bytes: u64,
    /// Up to 20 entries as paths relative to the folder, folders ending with
    /// `/`, control and direction-changing characters already escaped.
    pub sample: Vec<String>,
    /// Entries counted but not in `sample`.
    pub more: u64,
    /// False when the count stopped early; the numbers are then lower
    /// bounds.
    pub complete: bool,
}

/// What a command does when its wait is over (section 6, `proc.run`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AtLimit {
    /// It goes on in the background.
    Background,
    /// It is stopped.
    Stop,
}

/// How risky a command is, by what it runs (section 6, "Commands"). The
/// order is the order of risk: a command line that chains several commands
/// takes the highest class among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandClass {
    /// Only reads, lists, prints or says its version or status.
    Safe,
    /// Changes something, or Galamay does not know the program. Also what
    /// a command line is that Galamay could not read with confidence.
    Caution,
    /// Can destroy data, change the system or give away secrets, or runs
    /// text it cannot show.
    Dangerous,
}

impl CommandClass {
    /// The class as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Caution => "caution",
            Self::Dangerous => "dangerous",
        }
    }

    /// The class for people: "Safe", "Caution", "Dangerous".
    pub fn label(self) -> &'static str {
        match self {
            Self::Safe => "Safe",
            Self::Caution => "Caution",
            Self::Dangerous => "Dangerous",
        }
    }
}

/// The command a `run` call preview runs (section 3, `CallPreview`,
/// `command`). Texts are escaped as section 7 item 11 says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandPreview {
    /// The program, resolved to its real location.
    pub program: String,
    /// The arguments, as the AI gave them.
    pub args: Vec<String>,
    /// The exact command line Windows passes to the program.
    pub line: String,
    /// Whether it starts in the background.
    pub background: bool,
    /// How long Galamay waits for it, in seconds.
    pub wait_secs: u64,
    /// What happens when the wait is over and it still runs.
    pub at_limit: AtLimit,
    /// When it is stopped at the latest, in seconds after it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_secs: Option<u64>,
    /// How risky the command is, by the program and its arguments. Absent
    /// from an engine that does not classify commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<CommandClass>,
    /// What made it that class, in a few plain words; only with `class`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class_why: Option<String>,
    /// For `proc.write`: the id of the running process the text goes to.
    /// `program` is then that process's program and `line` the text, with
    /// its line breaks kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// For `proc.shell`: the name of the terminal the line runs in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
}

/// The call an `external` call preview makes (section 3, `CallPreview`,
/// `external`). Texts are escaped as section 7 item 11 says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalPreview {
    /// The server's name, as the user set it in the desktop app.
    pub server: String,
    /// The tool's name, as the server gives it.
    pub tool: String,
    /// The arguments as pretty JSON, cut with a note when longer than the
    /// limit.
    pub arguments: String,
    /// Whether `arguments` holds every argument.
    pub complete: bool,
    /// What the server says of the tool (its hints; a server can be wrong).
    pub read_only: bool,
    /// The server says the tool may destroy something.
    pub destructive: bool,
}

/// What a call preview of one of Galamay's own extra tools shows the user
/// beyond text (section 3, `CallPreview`, `extra`). It is for the desktop
/// app only: the engine never sends it to the extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtraPreview {
    /// Which tool it is for.
    pub kind: ExtraKind,
    /// The clipboard text a `clipboard.read` would hand to the AI, cut for
    /// display. `None` for the other kinds, and for a read while the
    /// clipboard holds no text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The size of that text in characters, as it is on the clipboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_chars: Option<u64>,
    /// Whether `text` holds all of it.
    #[serde(default)]
    pub text_complete: bool,
    /// A small picture of exactly what a `screen.capture` would send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ImagePreview>,
    /// The AI asked for a window and none is chosen yet: the user picks one
    /// in the app, and the preview is offered again with its picture.
    #[serde(default)]
    pub choose_window: bool,
}

/// Which extra tool an [`ExtraPreview`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKind {
    /// `clipboard.read`.
    ClipboardRead,
    /// `clipboard.write`.
    ClipboardWrite,
    /// `screen.capture`.
    Screen,
}

/// A small picture of what `screen.capture` would send (section 3,
/// `ExtraPreview`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePreview {
    /// The picture's type: always `image/png`.
    pub mime: String,
    /// The picture, PNG, as standard base64, at most
    /// [`MAX_IMAGE_PREVIEW_BASE64`] characters.
    pub data: String,
    /// The width of the picture that would be sent, in pixels.
    pub width: u32,
    /// The height of the picture that would be sent, in pixels.
    pub height: u32,
    /// The size of the picture that would be sent, in bytes.
    pub bytes: u64,
    /// What it is a picture of, such as `Screen 1` or a window's title.
    pub what: String,
}

/// Most characters of the base64 picture of an [`ImagePreview`].
pub const MAX_IMAGE_PREVIEW_BASE64: usize = 120_000;
/// Most characters of the text of an [`ExtraPreview`].
pub const MAX_EXTRA_TEXT_CHARS: usize = 4_000;
/// Most characters of [`ImagePreview::what`].
pub const MAX_IMAGE_WHAT_CHARS: usize = 200;

/// One process in a `processes` message (section 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessEntry {
    /// The process id, such as `p3`.
    pub id: String,
    /// The command, short, escaped and cut with `…`.
    pub command: String,
    /// Whether it still runs.
    pub running: bool,
    /// Its state in plain words, such as "exited with code 1".
    pub state: String,
    /// When it started, in milliseconds since 1970 (for display only).
    pub started_at: i64,
    /// How long it has run or ran, in milliseconds, when this was sent.
    pub running_ms: u64,
    /// How it ended; absent while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<ProcessEnd>,
}

/// How a process ended, for what a UI paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessEnd {
    /// It exited with code 0.
    Ok,
    /// It exited with another code, was ended by a signal, could not start,
    /// or wrote more than it may.
    Failed,
    /// Somebody stopped it: the user, the AI, a time limit, the end of its
    /// task or Galamay.
    Stopped,
}

/// The AI's task list of one task, as `task_state` carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTodo {
    /// The items, in the AI's order.
    pub items: Vec<TaskTodoItem>,
}

/// One item of a [`TaskTodo`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskTodoItem {
    /// What to do: the AI's words.
    pub text: String,
    /// Where it stands.
    pub status: TodoStatus,
}

/// Where an item of the task list stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    /// Not started.
    Todo,
    /// Being done.
    Doing,
    /// Done.
    Done,
}

/// What a call preview shows of the text a call writes (section 3,
/// `CallPreview`, `content`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    /// The start of a new file.
    New,
    /// The changed lines of a file, with context.
    Diff,
    /// No lines: the change is described in the summary only.
    Summary,
}

/// What one `content` line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineOp {
    /// Unchanged, shown as context.
    Same,
    /// Added.
    Add,
    /// Removed.
    Del,
    /// Unchanged lines left out; `text` says how many.
    Gap,
}

/// One line of a call preview's `content`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentLine {
    /// What the line is.
    pub op: LineOp,
    /// Its number in the file as it is now; absent for an added line and a
    /// gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<u64>,
    /// Its number in the file as it will be; absent for a removed line and
    /// a gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<u64>,
    /// The line, escaped and cut as section 3 says.
    pub text: String,
}

/// What a call preview shows of the text a call writes: the start of a new
/// file, or the changed lines of a file (section 3, `CallPreview`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentPreview {
    /// What `lines` holds.
    pub kind: ContentKind,
    /// The lines, in order.
    pub lines: Vec<ContentLine>,
    /// Lines added, in the whole change.
    pub added: u64,
    /// Lines removed, in the whole change.
    pub removed: u64,
    /// False when lines were left out of `lines` or cut.
    pub complete: bool,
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
    /// `v` is not 3.
    BadVersion,
    /// `type` is not known.
    UnknownType,
    /// A required field is missing, wrongly typed or malformed, or the
    /// message is not allowed at this point.
    BadMessage,
    /// Answers `hello`: this engine has no pairing.
    NotPaired,
    /// Answers `prove`: the proof is wrong.
    Unauthorized,
    /// No pairing code is active, or it is void.
    PairingClosed,
    /// The extension's pairing tag `Ta` is wrong.
    BadCode,
    /// The `tab` is not known.
    UnknownTab,
    /// The `task` is not known.
    UnknownTask,
    /// Answers `get_attachment`: the engine no longer holds that file, or
    /// never did, or the offset is past its end.
    UnknownAttachment,
    /// A decided call's `preview` differs from the one it was offered with.
    PreviewMismatch,
    /// Answers `decision`: a named call is no longer waiting for a decision
    /// (decided already, on either surface), or the task has no approval
    /// open. Nothing was decided.
    NotWaiting,
    /// Answers `assistant_done`: a different reply under a turn whose calls
    /// were already accepted (regenerated or edited) names one of those call
    /// ids. Nothing of it was acted on.
    TurnUsed,
    /// Answers `set_mode`: the extension asked for a mode above the current
    /// one. Only the desktop app can raise the approval mode; the mode was
    /// not changed.
    ModeRefused,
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
            Self::NotPaired => "not_paired",
            Self::Unauthorized => "unauthorized",
            Self::PairingClosed => "pairing_closed",
            Self::BadCode => "bad_code",
            Self::UnknownTab => "unknown_tab",
            Self::UnknownTask => "unknown_task",
            Self::UnknownAttachment => "unknown_attachment",
            Self::PreviewMismatch => "preview_mismatch",
            Self::NotWaiting => "not_waiting",
            Self::TurnUsed => "turn_used",
            Self::ModeRefused => "mode_refused",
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

/// Why pairing is closed: the `cause` of an `error` with code
/// `pairing_closed` (section 2, "Why pairing is closed"). The engine sends
/// it with every `pairing_closed` and with no other error.
///
/// Read as section 3 says a receiver reads it: a value of at most
/// [`MAX_CAUSE_CHARS`] characters that this crate does not know is
/// [`ClosedCause::NotKnown`], and the message is accepted; a longer one
/// breaks a limit and the message is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", try_from = "String")]
#[non_exhaustive]
pub enum ClosedCause {
    /// No code is open on this engine.
    NoneOpen,
    /// The code's 120 seconds ran out.
    Expired,
    /// The code was replaced by a newer one in the app.
    Replaced,
    /// Pairing was cancelled in the app.
    Cancelled,
    /// An exchange paired with the code.
    Used,
    /// The code's five attempts all failed: it is void.
    Attempts,
    /// The code's five attempts have all been started; it takes no more.
    AllStarted,
    /// Another exchange's pairing with this code is finishing.
    Finishing,
    /// A pairing with this code got its right tag but was dropped before
    /// its session exchange confirmed the new key: the code is used up.
    Unfinished,
    /// Several wrong codes locked pairing for a while; no code works until
    /// it ends.
    Locked,
    /// A value this side does not know, received from a newer peer. Worded
    /// as a code that no longer works. The engine never sends it.
    NotKnown,
}

impl TryFrom<String> for ClosedCause {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        within("`cause`", &value, MAX_CAUSE_CHARS)?;
        Ok(match value.as_str() {
            "none_open" => Self::NoneOpen,
            "expired" => Self::Expired,
            "replaced" => Self::Replaced,
            "cancelled" => Self::Cancelled,
            "used" => Self::Used,
            "attempts" => Self::Attempts,
            "all_started" => Self::AllStarted,
            "finishing" => Self::Finishing,
            "unfinished" => Self::Unfinished,
            "locked" => Self::Locked,
            _ => Self::NotKnown,
        })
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

/// How the engine's system writes paths (section 3, `welcome.path_style`).
/// For display only: no path on the wire changes because of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathStyle {
    /// Drive letters and `\` between names.
    Windows,
    /// `/` between names.
    Posix,
}

impl PathStyle {
    /// The style of the system this program was built for.
    #[must_use]
    pub const fn native() -> PathStyle {
        PathStyle::of(cfg!(windows))
    }

    /// The style of a system that is Windows or is not.
    const fn of(windows: bool) -> PathStyle {
        if windows {
            PathStyle::Windows
        } else {
            PathStyle::Posix
        }
    }

    /// The name used on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            PathStyle::Windows => "windows",
            PathStyle::Posix => "posix",
        }
    }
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

/// The engine's approval mode (section 7, "Approval modes"): which calls
/// that need approval run without asking. The modes are ordered from the
/// strictest to the most permissive, and each allows everything the one
/// before it allows.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Every call that needs approval asks. The default.
    #[default]
    Manual,
    /// Calls that create something run without asking; a file is replaced
    /// without asking only while the task has not read file content;
    /// deleting asks.
    AcceptEdits,
    /// Creating and replacing run without asking; deleting runs without
    /// asking only while the task has not read file content.
    Auto,
    /// Nothing asks. Never kept across a restart of the engine.
    Bypass,
}

impl ApprovalMode {
    /// Every mode, strictest first.
    pub const ALL: [ApprovalMode; 4] = [
        ApprovalMode::Manual,
        ApprovalMode::AcceptEdits,
        ApprovalMode::Auto,
        ApprovalMode::Bypass,
    ];

    /// The mode as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AcceptEdits => "accept_edits",
            Self::Auto => "auto",
            Self::Bypass => "bypass",
        }
    }

    /// The mode's name for people: "Manual", "Accept edits", "Auto",
    /// "Bypass".
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "Manual",
            Self::AcceptEdits => "Accept edits",
            Self::Auto => "Auto",
            Self::Bypass => "Bypass",
        }
    }

    /// Whether a call that needs approval, of this `risk`, runs without
    /// asking in this mode (section 7, "Approval modes"). `tainted` is
    /// whether the task has read file content (section 7 item 8). Only
    /// calls that need approval are asked about; a blocked call stays
    /// blocked in every mode.
    pub fn allows(self, risk: Risk, tainted: bool) -> bool {
        match (self, risk) {
            (Self::Manual, _) => false,
            (Self::AcceptEdits, Risk::Write) => true,
            (Self::AcceptEdits, Risk::Overwrite) => !tainted,
            (Self::AcceptEdits, Risk::Delete) => false,
            (Self::Auto, Risk::Write | Risk::Overwrite) => true,
            (Self::Auto, Risk::Delete) => !tainted,
            // Commands ask in every mode but Bypass (section 7, "Approval
            // modes").
            (Self::AcceptEdits | Self::Auto, Risk::Run | Risk::External) => false,
            (Self::Bypass, _) => true,
        }
    }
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

/// Most entries of [`Card::paths`]: a plan has at most
/// [`MAX_PREVIEW_EFFECTS`] effects of one path each, or one effect of two.
pub const MAX_CARD_PATHS: usize = 8;

/// Most characters of all the texts of one [`CallPreview`] together:
/// `summary`, `reason`, each effect's `op` and paths, and every
/// `contents.sample` entry. The node's `PLANNED_TEXT_MAX` is this number (the
/// engine checks that when it is compiled), and the extension holds
/// `PREVIEW_TEXT_CHARS` in `shared/protocol.ts` to it; the fixture
/// `fixtures/limits/engine_messages.json` has its edge for both.
///
/// Each effect's `op` is counted at up to 16 characters.
pub const MAX_PREVIEW_TEXT_CHARS: usize = 2 * MAX_SUMMARY_CHARS
    + MAX_PREVIEW_EFFECTS * (16 + MAX_EFFECT_PATH_CHARS)
    + MAX_SAMPLE_ENTRIES * MAX_SAMPLE_ENTRY_CHARS;

/// Most effects of one [`CallPreview`]: one per call (section 7 item 14),
/// or one `overwrite` per file for a call that changes several files
/// (`fs.replace`, `fs.edit` with `files`).
pub const MAX_PREVIEW_EFFECTS: usize = 5;

/// Most entries of [`CardDetail::items`].
pub const MAX_DETAIL_ITEMS: usize = 20;

/// Longest entry of [`CardDetail::items`], in characters.
pub const MAX_DETAIL_ITEM_CHARS: usize = 512;

/// Most characters of a card detail's `text` and `items` together.
pub const MAX_DETAIL_TEXT_CHARS: usize = 4_000;

/// Most parts of one `approval`: one call each at the very least, and a
/// step has at most [`crate::parse::MAX_CALLS`] calls.
pub const MAX_APPROVAL_PARTS: u64 = crate::parse::MAX_CALLS as u64;

/// Longest entry of [`Card::paths`], in characters.
pub const MAX_CARD_PATH_CHARS: usize = 512;

/// A card in the side panel (section 3, `Card`).
///
/// `paths`, `detail` and `raw` are optional; every other field is required.
/// An unknown `status` rejects the whole message.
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
    /// The paths of the call's effects exactly as its approval preview shows
    /// them, `from` before `to`: at most [`MAX_CARD_PATHS`] entries, once the
    /// call is planned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<String>>,
    /// Detail, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<CardDetail>,
    /// The exact text exchanged with the AI for this call, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    /// The approval mode that let this call run without asking, when it
    /// did (section 7, "Approval modes"). Never `manual`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_by_mode: Option<ApprovalMode>,
    /// For a `skipped` card: the `call_id` of the earlier call of the same
    /// batch that did not succeed, which is why this one did not run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_after: Option<String>,
    /// When the call started running, in milliseconds since 1970; set once
    /// it is `running`, so a UI can show how long it has run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// When Galamay stops waiting for it at the latest, in milliseconds
    /// since 1970, when the call has such a limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<i64>,
    /// The latest progress a connected server reported for the call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<CardProgress>,
}

/// Most characters of [`CardProgress::message`].
pub const MAX_PROGRESS_MESSAGE_CHARS: usize = 200;

/// Progress a server reported for a running call (MCP
/// `notifications/progress`), rounded to whole numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardProgress {
    /// How far it is.
    pub done: u64,
    /// Out of how much, when the server says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// The server's words, at most 200 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// What Galamay is doing for a task now (section 3, `task_state.activity`),
/// so a UI never looks stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    /// Reading and checking the AI's calls.
    Planning,
    /// Waiting for the user to approve calls.
    WaitingApproval,
    /// Running calls.
    Running,
    /// Typing the results into the chat.
    TypingResults,
    /// The results wait until the chat is free (the AI is still writing,
    /// or the tab is away).
    WaitingForChat,
    /// Waiting for the AI's next reply.
    WaitingForAi,
    /// Paused; `text` says why and what the user can do.
    Paused,
    /// The task ended.
    Ended,
}

/// Why a task waits as it does, when something outside Galamay's control
/// is the cause (section 3, `task_state.activity.why`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityWhy {
    /// The chat's tab is in the background: sites stop drawing in such a
    /// tab, so what Galamay waits for does not show up until the user opens
    /// the tab.
    TabHidden,
}

/// Most characters of [`Activity::text`].
pub const MAX_ACTIVITY_CHARS: usize = 300;

/// What Galamay is doing for a task now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activity {
    /// The kind.
    pub kind: ActivityKind,
    /// In plain words, such as "Running call 2 of 3: Render the scene",
    /// at most 300 characters.
    pub text: String,
    /// Why it waits, when a cause outside Galamay is known. Absent for
    /// everything else; a receiver that does not know it ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<ActivityWhy>,
}

impl Activity {
    /// Marks the activity as waiting because the chat's tab is in the
    /// background (`why` of `tab_hidden`), when `hidden` and the activity is
    /// one where Galamay waits for the page: for the AI's reply, for the chat
    /// to be free, or while typing the results. Any other activity is
    /// returned as it is.
    #[must_use]
    pub fn with_tab_hidden(mut self, hidden: bool) -> Self {
        let waits_for_page = matches!(
            self.kind,
            ActivityKind::WaitingForAi | ActivityKind::WaitingForChat | ActivityKind::TypingResults
        );
        if hidden && waits_for_page {
            self.why = Some(ActivityWhy::TabHidden);
        }
        self
    }
}

impl Card {
    /// The limits of section 3 that a receiver checks for a card. A card
    /// that breaks one makes the whole message invalid (section 3, "Limits
    /// are strict on receipt").
    pub fn check(&self) -> Result<(), String> {
        within("a card `id`", &self.id, MAX_CARD_ID_CHARS)?;
        within(
            "a card `call_id`",
            &self.call_id,
            crate::parse::MAX_CALL_ID_CHARS,
        )?;
        within("a card `tool`", &self.tool, crate::parse::MAX_TOOL_CHARS)?;
        within("a card `summary`", &self.summary, MAX_SUMMARY_CHARS)?;
        if let Some(raw) = &self.raw {
            within("a card `raw`", raw, MAX_RAW_CHARS)?;
        }
        if let Some(id) = &self.skipped_after {
            within(
                "a card `skipped_after`",
                id,
                crate::parse::MAX_CALL_ID_CHARS,
            )?;
        }
        if self.allowed_by_mode == Some(ApprovalMode::Manual) {
            return Err("a card's `allowed_by_mode` is `manual`, which allows nothing".into());
        }
        if let Some(m) = self.progress.as_ref().and_then(|p| p.message.as_ref()) {
            within("a card's progress `message`", m, MAX_PROGRESS_MESSAGE_CHARS)?;
        }
        if let Some(paths) = &self.paths {
            if paths.len() > MAX_CARD_PATHS {
                return Err(format!("a card lists more than {MAX_CARD_PATHS} paths"));
            }
            if paths
                .iter()
                .any(|p| p.chars().count() > MAX_CARD_PATH_CHARS)
            {
                return Err(format!(
                    "a card path is longer than {MAX_CARD_PATH_CHARS} characters"
                ));
            }
        }
        if let Some(d) = &self.detail {
            let items = d.items.as_deref().unwrap_or_default();
            if items.len() > MAX_DETAIL_ITEMS {
                return Err(format!(
                    "a card detail has more than {MAX_DETAIL_ITEMS} items"
                ));
            }
            if items
                .iter()
                .any(|i| i.chars().count() > MAX_DETAIL_ITEM_CHARS)
            {
                return Err(format!(
                    "a card detail item is longer than {MAX_DETAIL_ITEM_CHARS} characters"
                ));
            }
            let total = d.text.as_deref().map_or(0, |t| t.chars().count())
                + items.iter().map(|i| i.chars().count()).sum::<usize>();
            if total > MAX_DETAIL_TEXT_CHARS {
                return Err(format!(
                    "a card detail holds more than {MAX_DETAIL_TEXT_CHARS} characters"
                ));
            }
        }
        Ok(())
    }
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
    /// Runs a command, which Galamay cannot undo and which is not limited
    /// to the granted folders.
    Run,
    /// Calls a tool of a server the user connected (MCP), which can act
    /// outside the granted folders and which Galamay cannot undo.
    External,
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
    /// Run a command; `path` is its working folder.
    Run,
    /// Call a tool of a connected server; `path` is `<server>/<tool>`.
    Call,
}

/// One effect of a call (section 3, `CallPreview.effects[]`).
///
/// `copy` and `move` carry exactly `from` and `to`; every other operation
/// carries exactly `path`. Decoding rejects an effect whose fields do not fit
/// its operation: a missing field, a field that belongs to the other shape,
/// or any field not named here.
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

/// The fields of an effect as they arrive, before the shape check. An effect
/// is the one object on the wire whose unknown fields are refused rather than
/// ignored (section 3): it is what the user approves, so nothing may ride in
/// it that the side panel would not show.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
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
/// `contents` is optional; every other field is required. An unknown `risk`
/// rejects the whole message.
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
    /// Names exactly what this preview shows; a `decision` must send it back
    /// unchanged.
    pub preview: Bytes32,
    /// What the folder holds, for a call that deletes, moves or copies one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<FolderContents>,
    /// What the call writes, for a call that writes or edits a text file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentPreview>,
    /// The command, for a call whose risk is `run`, and only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandPreview>,
    /// The server call, for a call whose risk is `external`, and only then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<ExternalPreview>,
    /// What the user sees of a clipboard or screen tool's call beyond text.
    /// Only the desktop app gets it; it is left out of what the extension
    /// receives, and old peers ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<ExtraPreview>,
}

impl CallPreview {
    /// The limits of section 3 that a receiver checks for a call preview
    /// ("Frame size", `approval`). A preview that breaks one makes the whole
    /// message invalid. The texts together are at most
    /// [`MAX_PREVIEW_TEXT_CHARS`].
    pub fn check(&self) -> Result<(), String> {
        within(
            "a preview `call_id`",
            &self.call_id,
            crate::parse::MAX_CALL_ID_CHARS,
        )?;
        within("a preview `tool`", &self.tool, crate::parse::MAX_TOOL_CHARS)?;
        within("a preview `summary`", &self.summary, MAX_SUMMARY_CHARS)?;
        within("a preview `reason`", &self.reason, MAX_SUMMARY_CHARS)?;
        if self.effects.len() > MAX_PREVIEW_EFFECTS {
            return Err(format!(
                "a call preview has more than {MAX_PREVIEW_EFFECTS} effect"
            ));
        }
        for e in &self.effects {
            for path in [&e.path, &e.from, &e.to].into_iter().flatten() {
                within("an effect path", path, MAX_EFFECT_PATH_CHARS)?;
            }
        }
        if let Some(c) = &self.contents {
            if c.sample.len() > MAX_SAMPLE_ENTRIES {
                return Err(format!(
                    "a folder sample lists more than {MAX_SAMPLE_ENTRIES} entries"
                ));
            }
            for s in &c.sample {
                within("a folder sample entry", s, MAX_SAMPLE_ENTRY_CHARS)?;
            }
        }
        let mut text = self.summary.chars().count() + self.reason.chars().count();
        for e in &self.effects {
            text += serde_json::to_value(e.op)
                .ok()
                .and_then(|v| v.as_str().map(|s| s.chars().count()))
                .unwrap_or(MAX_PREVIEW_TEXT_CHARS);
            for path in [&e.path, &e.from, &e.to].into_iter().flatten() {
                text += path.chars().count();
            }
        }
        if let Some(c) = &self.contents {
            text += c.sample.iter().map(|s| s.chars().count()).sum::<usize>();
        }
        if text > MAX_PREVIEW_TEXT_CHARS {
            return Err(format!(
                "the texts of a call preview have more than {MAX_PREVIEW_TEXT_CHARS} characters together"
            ));
        }
        if self.command.is_some() != (self.risk == Risk::Run) {
            return Err("a call preview has `command` exactly when its risk is `run`".into());
        }
        if self.command.is_some() && self.content.is_some() {
            return Err("a call preview never has both `command` and `content`".into());
        }
        if self.external.is_some() != (self.risk == Risk::External) {
            return Err("a call preview has `external` exactly when its risk is `external`".into());
        }
        if self.external.is_some() && (self.content.is_some() || self.contents.is_some()) {
            return Err("a call preview with `external` has no `content` or `contents`".into());
        }
        if let Some(x) = &self.external {
            within("an external `server`", &x.server, MAX_SERVER_NAME_CHARS)?;
            within("an external `tool`", &x.tool, MAX_EXTERNAL_TOOL_CHARS)?;
            within(
                "an external `arguments`",
                &x.arguments,
                MAX_EXTERNAL_ARGUMENTS_CHARS,
            )?;
        }
        if let Some(x) = &self.extra {
            if let Some(t) = &x.text {
                within("an extra `text`", t, MAX_EXTRA_TEXT_CHARS)?;
            }
            if let Some(i) = &x.image {
                within("an extra image `what`", &i.what, MAX_IMAGE_WHAT_CHARS)?;
                if i.data.len() > MAX_IMAGE_PREVIEW_BASE64 {
                    return Err(format!(
                        "an extra image has more than {MAX_IMAGE_PREVIEW_BASE64} characters"
                    ));
                }
            }
        }
        if let Some(c) = &self.command {
            within("a command `program`", &c.program, MAX_COMMAND_PROGRAM_CHARS)?;
            within("a command `line`", &c.line, MAX_COMMAND_LINE_CHARS)?;
            if c.args.len() > MAX_COMMAND_ARGS {
                return Err(format!(
                    "a command has more than {MAX_COMMAND_ARGS} arguments"
                ));
            }
            let total: usize = c.args.iter().map(|a| a.chars().count()).sum();
            if total > MAX_COMMAND_LINE_CHARS {
                return Err(format!(
                    "the arguments of a command have more than {MAX_COMMAND_LINE_CHARS} characters together"
                ));
            }
            for name in [&c.input, &c.terminal].into_iter().flatten() {
                within(
                    "a command `input` or `terminal`",
                    name,
                    MAX_COMMAND_NAME_CHARS,
                )?;
                if !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                {
                    return Err(
                        "a command `input` or `terminal` holds only letters, digits, _ and -"
                            .into(),
                    );
                }
            }
            if c.input.is_some() && c.terminal.is_some() {
                return Err("a command never has both `input` and `terminal`".into());
            }
            if c.class_why.is_some() && c.class.is_none() {
                return Err("a command has `class_why` only together with `class`".into());
            }
            if let Some(why) = &c.class_why {
                within("a command `class_why`", why, MAX_COMMAND_CLASS_WHY_CHARS)?;
            }
        }
        if let Some(c) = &self.content {
            if c.lines.len() > MAX_CONTENT_LINES {
                return Err(format!(
                    "a content preview has more than {MAX_CONTENT_LINES} lines"
                ));
            }
            let mut total = 0usize;
            for l in &c.lines {
                within("a content line", &l.text, MAX_CONTENT_LINE_CHARS)?;
                total += l.text.chars().count();
            }
            if total > MAX_CONTENT_CHARS {
                return Err(format!(
                    "the lines of a content preview have more than {MAX_CONTENT_CHARS} characters together"
                ));
            }
        }
        Ok(())
    }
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
    /// What a command or another program did: it stays, and is no failure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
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

/// Most characters of `chat_ready.provider`: 1 to 32 of `a-z 0-9 -`.
pub const MAX_PROVIDER_CHARS: usize = 32;
/// Most characters of `chat_ready.provider_name`.
pub const MAX_PROVIDER_NAME_CHARS: usize = 64;
/// Most characters of a chat's title (`chat_ready.title`, `chat_title`).
pub const MAX_CHAT_TITLE_CHARS: usize = 120;
/// The most characters of a model's name (`chat_page.model`).
pub const MAX_CHAT_MODEL_CHARS: usize = 64;
/// Most characters of `client_info.browser`.
pub const MAX_CLIENT_BROWSER_CHARS: usize = 32;
/// Most characters of `client_info.browser_version` and
/// `client_info.platform`.
pub const MAX_CLIENT_FIELD_CHARS: usize = 16;

/// The browser the extension runs in (section 3, `client_info`). Shown to
/// the user with the pairing; never used to decide anything. The
/// extension sends it only after the session is proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientInfo {
    /// The browser's name, such as `Chrome`, `Edge` or `Brave`.
    pub browser: String,
    /// The browser's major version, such as `131`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browser_version: Option<String>,
    /// The system, such as `Windows`, `macOS` or `Linux`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
}

/// Which chat something belongs to, as people read it: the chat's id, the
/// site it is on, its title and the chosen model, from `chat_ready`,
/// `chat_title` and `chat_page`. Kept
/// with tasks, approvals, journal rows, processes and task lists so the
/// desktop app can say "ChatGPT, <title>" rather than a tab number.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLabel {
    /// The chat's id (`chat_ready.chat`).
    pub chat: String,
    /// The provider's id (`chat_ready.provider`), such as `chatgpt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// The provider's name (`chat_ready.provider_name`), such as `ChatGPT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_name: Option<String>,
    /// The chat's title when this was recorded, if the page showed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The chosen model's name as the page showed it (`chat_page.model`),
    /// where the site's adapter reads one. Page text: shown as text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// A mode a site's page can be in: Gemini's Chat or Task (section 3,
/// `chat_page`). Only sites that have more than one say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteMode {
    /// The usual chat.
    Chat,
    /// The site's task design.
    Task,
}

impl SiteMode {
    /// The mode as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Task => "task",
        }
    }
}

/// One prompt of the user's library (section 6, "Prompt library").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SavedPrompt {
    /// 1 to [`MAX_PROMPT_NAME_CHARS`] of `a-z 0-9 - _`, unique in the list.
    pub name: String,
    /// The text, with line breaks; `{input}` stands for what the user wrote
    /// behind the name.
    pub text: String,
}

/// Checks a list of prompts against the limits above.
pub fn check_prompts(list: &[SavedPrompt]) -> Result<(), String> {
    if list.len() > MAX_PROMPTS {
        return Err(format!("there are more than {MAX_PROMPTS} prompts"));
    }
    let mut names = std::collections::HashSet::new();
    let mut total = 0usize;
    for p in list {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_';
        if p.name.is_empty() || p.name.len() > MAX_PROMPT_NAME_CHARS || !p.name.bytes().all(plain) {
            return Err(format!(
                "a prompt's name must be 1 to {MAX_PROMPT_NAME_CHARS} of a-z, 0-9, - and _"
            ));
        }
        if !names.insert(p.name.as_str()) {
            return Err(format!("two prompts are named {}", p.name));
        }
        if p.text.trim().is_empty() {
            return Err(format!("the prompt {} has no text", p.name));
        }
        if p.text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
        {
            return Err(format!(
                "the prompt {} has characters that are not text",
                p.name
            ));
        }
        let chars = p.text.chars().count();
        if chars > MAX_PROMPT_CHARS {
            return Err(format!(
                "the prompt {} is longer than {MAX_PROMPT_CHARS} characters",
                p.name
            ));
        }
        total += chars;
    }
    if total > MAX_PROMPTS_CHARS {
        return Err(format!(
            "the prompts together are longer than {MAX_PROMPTS_CHARS} characters"
        ));
    }
    Ok(())
}

/// What the user lets a chat do (section 7, "Access level per chat", "Plan
/// mode" and "Tools per chat"): shown in the side panel, changed only in the
/// desktop app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLimits {
    /// The chat's level when plan mode is off.
    pub access: crate::access::AccessLevel,
    /// Whether plan mode is on: then only tools that read run.
    pub plan: bool,
    /// The groups of tools that are off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<crate::access::ToolGroup>,
}

/// Most characters of `page_mode_result.error`.
pub const MAX_PAGE_MODE_ERROR_CHARS: usize = 200;
/// Most entries of `sites.sites`.
pub const MAX_SITES: usize = 32;
/// Most origins of one `sites` entry.
pub const MAX_SITE_ORIGINS: usize = 4;
/// Most characters of an origin or a new-chat address of a `sites` entry.
pub const MAX_SITE_URL_CHARS: usize = 200;

/// A chat site the extension supports (section 3, `sites`): what the app
/// lists on its Sites screen and what it may open in the browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteEntry {
    /// The provider's id, as in `chat_ready.provider`.
    pub id: String,
    /// The site's name as people know it, 1 to 64 characters.
    pub name: String,
    /// The site's origins, `https://host`, 1 to [`MAX_SITE_ORIGINS`].
    pub origins: Vec<String>,
    /// The address of a new chat: one of the origins, then an optional path
    /// and query, at most [`MAX_SITE_URL_CHARS`] characters.
    pub new_chat_url: String,
}

/// An origin of a site: `https://`, a lower-case host name and an optional
/// port, nothing else.
fn site_origin(origin: &str) -> Result<(), String> {
    let bad =
        || format!("a site origin must be https://host, at most {MAX_SITE_URL_CHARS} characters");
    let rest = origin.strip_prefix("https://").ok_or_else(bad)?;
    let (host, port) = match rest.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (rest, None),
    };
    let host_ok = !host.is_empty()
        && origin.len() <= MAX_SITE_URL_CHARS
        && host.contains('.')
        && host.split('.').all(|label| {
            !label.is_empty()
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    let port_ok =
        port.is_none_or(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()));
    if host_ok && port_ok {
        Ok(())
    } else {
        Err(bad())
    }
}

impl SiteEntry {
    /// The section 3 limits, and the rule that makes the address safe to
    /// open: it is https, on one of the site's own origins (the origin is
    /// followed by `/` or nothing, so no other host can hide behind it), and
    /// holds only the characters of a plain path and query.
    pub fn check(&self) -> Result<(), String> {
        provider_id(&self.id)?;
        label_text("a site `name`", &self.name, MAX_PROVIDER_NAME_CHARS)?;
        if self.origins.is_empty() || self.origins.len() > MAX_SITE_ORIGINS {
            return Err(format!("a site lists 1 to {MAX_SITE_ORIGINS} origins"));
        }
        self.origins.iter().try_for_each(|o| site_origin(o))?;
        self.check_address()
    }

    /// Whether `new_chat_url` is safe to open (see [`SiteEntry::check`]).
    pub fn check_address(&self) -> Result<(), String> {
        let url = &self.new_chat_url;
        let bad = || {
            "a site `new_chat_url` must be an address on one of the site's own https origins"
                .to_owned()
        };
        if url.len() > MAX_SITE_URL_CHARS {
            return Err(bad());
        }
        let tail_ok = |tail: &str| {
            tail.is_empty()
                || (tail.starts_with('/')
                    && tail
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._~/?=&%".contains(&b)))
        };
        let on_origin = self
            .origins
            .iter()
            .any(|o| site_origin(o).is_ok() && url.strip_prefix(o.as_str()).is_some_and(tail_ok));
        if on_origin { Ok(()) } else { Err(bad()) }
    }
}

/// A provider's id: 1 to 32 characters of `a-z 0-9 -`.
fn provider_id(provider: &str) -> Result<(), String> {
    let id_ok = !provider.is_empty()
        && provider.len() <= MAX_PROVIDER_CHARS
        && provider
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if id_ok {
        Ok(())
    } else {
        Err(format!(
            "`provider` must be 1 to {MAX_PROVIDER_CHARS} of a-z 0-9 -"
        ))
    }
}

/// Most entries of `probe_result.checks`.
pub const MAX_PROBE_CHECKS: usize = 12;
/// Most a `probe_result` check reports as found.
pub const MAX_PROBE_FOUND: u32 = 999;
/// Most `probe_result.composer_chars`.
pub const MAX_PROBE_COMPOSER_CHARS: u32 = 100_000;
/// Most entries of `probe_result.trace`.
pub const PROBE_TRACE_MAX: usize = 200;
/// Longest `text` of a `probe_result.trace` entry, in characters (and at
/// least 1).
pub const PROBE_TRACE_TEXT_MAX: usize = 160;
/// Largest `at` of a `probe_result.trace` entry: the largest whole number a
/// JavaScript number holds exactly.
pub const PROBE_TRACE_AT_MAX: u64 = 9_007_199_254_740_991;
/// The characters a trace `text` may hold besides `a-z`, `0-9` and the
/// space.
const PROBE_TRACE_PUNCTUATION: &str = "_:+-=><.,()/#";

/// What a probe looks for on a chat page (section 3, `probe_result`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeName {
    /// The message box.
    Composer,
    /// The button that sends the message.
    SendButton,
    /// The button that stops an answer.
    StopButton,
    /// A message of the user.
    UserMessage,
    /// A message of the AI.
    AssistantMessage,
    /// 1 when the page address matches the adapter's chat pattern, else 0.
    ChatId,
}

impl ProbeName {
    /// The name as it appears on the wire.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Composer => "composer",
            Self::SendButton => "send_button",
            Self::StopButton => "stop_button",
            Self::UserMessage => "user_message",
            Self::AssistantMessage => "assistant_message",
            Self::ChatId => "chat_id",
        }
    }
}

/// One thing a probe looked for and how many of it it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeCheck {
    /// What was looked for.
    pub name: ProbeName,
    /// How many were found, at most [`MAX_PROBE_FOUND`].
    pub found: u32,
}

/// One step the page adapter took, in a `probe_result` that was asked for
/// with a trace (section 3). It never holds page text: only counts, states
/// and short ids, spelled with the characters [`ProbeTraceEntry::check`]
/// allows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeTraceEntry {
    /// When it happened, in milliseconds since 1970, at most
    /// [`PROBE_TRACE_AT_MAX`].
    pub at: u64,
    /// What happened: 1 to [`PROBE_TRACE_TEXT_MAX`] characters of
    /// `a-z 0-9`, the space and `_ : + - = > < . , ( ) / #`.
    pub text: String,
}

impl ProbeTraceEntry {
    /// The section 3 limits of a trace entry.
    pub fn check(&self) -> Result<(), String> {
        if self.at > PROBE_TRACE_AT_MAX {
            return Err(format!("a trace `at` is more than {PROBE_TRACE_AT_MAX}"));
        }
        let chars = self.text.chars().count();
        if chars == 0 || chars > PROBE_TRACE_TEXT_MAX {
            return Err(format!(
                "a trace `text` must be 1 to {PROBE_TRACE_TEXT_MAX} characters"
            ));
        }
        let allowed = |c: char| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || c == ' '
                || PROBE_TRACE_PUNCTUATION.contains(c)
        };
        if !self.text.chars().all(allowed) {
            return Err(format!(
                "a trace `text` may hold only a-z, 0-9, a space and these: {PROBE_TRACE_PUNCTUATION}"
            ));
        }
        Ok(())
    }
}

/// A short text for people: 1 to `max` characters, not blank, no control
/// characters.
fn label_text(what: &str, text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        Err(format!(
            "{what} must be 1 to {max} characters without control characters"
        ))
    } else {
        Ok(())
    }
}

/// A chat's title: at most 120 characters, no control characters (empty
/// means none).
fn title_text(text: &str) -> Result<(), String> {
    if text.chars().count() > MAX_CHAT_TITLE_CHARS || text.chars().any(char::is_control) {
        Err(format!(
            "a chat title must be at most {MAX_CHAT_TITLE_CHARS} characters without control characters"
        ))
    } else {
        Ok(())
    }
}

impl ClientInfo {
    /// The section 3 limits.
    pub fn check(&self) -> Result<(), String> {
        label_text("`browser`", &self.browser, MAX_CLIENT_BROWSER_CHARS)?;
        if let Some(v) = &self.browser_version {
            label_text("`browser_version`", v, MAX_CLIENT_FIELD_CHARS)?;
        }
        if let Some(p) = &self.platform {
            label_text("`platform`", p, MAX_CLIENT_FIELD_CHARS)?;
        }
        Ok(())
    }
}

/// Messages from the extension to the engine (section 3, "Extension to
/// engine"). Tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExtensionMessage {
    /// Starts a pairing exchange: asks whether pairing is open. Carries
    /// nothing derived from the code.
    Pair {
        /// The extension's nonce `Ne`.
        nonce: Bytes32,
    },
    /// The extension's CPace share, right after a `pair_challenge`.
    PairShare {
        /// `Ya`, the encoding of a ristretto255 point.
        share: Bytes32,
    },
    /// The extension's key confirmation, right after a `pair_reply`.
    PairConfirm {
        /// `Ta`, HMAC-SHA-512 under CPace's `mac_key`.
        confirm: Bytes64,
    },
    /// Starts the session exchange.
    Hello {
        /// The extension's nonce `Ne`.
        nonce: Bytes32,
        /// The extension's version.
        ext_version: String,
        /// Sent by extension builds that predate `client_info`. Read and
        /// ignored: its content is never checked, used or stored. The
        /// browser's details come in `client_info`, after the session is
        /// proven.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<Value>,
        /// The extension knows `now` on a `say`. Written only when true.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        say_now: bool,
    },
    /// The extension's proof of the link key, right after a `challenge` whose
    /// proof it has checked.
    Prove {
        /// HMAC under `K`, label `galamay link extension v2`.
        proof: Bytes32,
    },
    /// The browser the extension runs in. Accepted once per session and
    /// only after `welcome`; a second one is ignored.
    ClientInfo {
        /// The browser's name, such as `Chrome`: 1 to 32 characters.
        browser: String,
        /// The browser's major version, at most 16 characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser_version: Option<String>,
        /// The system, such as `Windows`, at most 16 characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        platform: Option<String>,
    },
    /// Answers `probe`: whether the chat page still looks the way the
    /// site's adapter expects. No page text is in it.
    ProbeResult {
        /// The `probe` this answers.
        re: MessageId,
        /// Tab id.
        tab: TabId,
        /// The site's id, as in `chat_ready`.
        provider: String,
        /// The extension's own verdict.
        ok: bool,
        /// What was looked for and how many were found.
        checks: Vec<ProbeCheck>,
        /// Whether the page shows the AI answering.
        busy: bool,
        /// How many characters the composer holds, at most
        /// [`MAX_PROBE_COMPOSER_CHARS`].
        composer_chars: u32,
        /// The adapter's recent steps, oldest first, at most
        /// [`PROBE_TRACE_MAX`]; sent only when the `probe` asked for a
        /// trace. Never holds page text. Absent means none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        trace: Vec<ProbeTraceEntry>,
    },
    /// A supported chat page is open, or its adapter state changed. A new
    /// `chat` value in a tab means a new conversation.
    ChatReady {
        /// Tab id.
        tab: TabId,
        /// The provider's id, such as `chatgpt`: 1 to 32 of `a-z 0-9 -`.
        provider: String,
        /// Names the conversation: 1 to 64 characters from
        /// `A-Z a-z 0-9 _ -`; anything else is `bad_message`.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// Adapter state.
        state: AdapterState,
        /// The provider's name as people know it, such as `ChatGPT`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        provider_name: Option<String>,
        /// The conversation's title as the page shows it; may change
        /// (`chat_title`). Empty or absent means none yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Whether Galamay has a way to attach files to a message on this
        /// site: `false` when the site's spec has none. Absent: not said,
        /// taken as yes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        can_attach: Option<bool>,
        /// Whether the page shows a conversation the site has given no id
        /// yet, such as the page of a new chat. Absent: not said (an older
        /// extension).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_id: Option<bool>,
    },
    /// The title of a chat changed (section 3, `chat_title`).
    ChatTitle {
        /// Tab id.
        tab: TabId,
        /// The conversation, as in `chat_ready`.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// The new title; empty means none.
        title: String,
    },
    /// Facts about a chat's page that no other message carries: whether its
    /// tab is in the background, the site's mode and the chosen model. Sent
    /// after `chat_ready`, and again when one changes (section 3,
    /// `chat_page`).
    ChatPage {
        /// Tab id.
        tab: TabId,
        /// The conversation, as in `chat_ready`.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// Whether the tab is not the one in front.
        hidden: bool,
        /// The site's mode (Gemini: `chat` or `task`); absent for a site
        /// without modes, or when it is not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<SiteMode>,
        /// The chosen model's name as the page shows it; absent when the
        /// adapter reads none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// The sites the extension supports, sent once per session right after
    /// `client_info` (section 3, `sites`). The app lists them and opens a
    /// new chat of one when the user asks.
    Sites {
        /// At most [`MAX_SITES`] entries.
        sites: Vec<SiteEntry>,
    },
    /// Answers `set_page_mode`: the mode the page shows after the switch
    /// was pressed, or why it was not changed.
    PageModeResult {
        /// The `set_page_mode` this answers.
        re: MessageId,
        /// Whether the page is in the asked mode now.
        ok: bool,
        /// The mode the page showed when it checked, if it knew it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<SiteMode>,
        /// Why not, in plain words, at most 200 characters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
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
        /// The extension typed it for a `say` with `now`: a message the app
        /// sent by itself, so not the user's act. Written only when true.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        own: bool,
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
        /// The reply as markdown. Exactly one of `text` and `oversize` is
        /// present.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Present instead of `text` when the reply is longer than
        /// [`MAX_REPLY_CHARS`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        oversize: Option<Oversize>,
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
        /// `[galamay` marker and was refused; `not_recorded` (the send record
        /// could not be written) and `not_inserted` (the text could not be
        /// put into the composer as text) mean nothing was typed;
        /// `pasted_as_attachment` means the site turned the text into an
        /// attachment, which was removed, and nothing was sent (section 9,
        /// "Delivery").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    /// The user approved or denied calls.
    Decision {
        /// Task id.
        task: String,
        /// The calls decided, each with the preview it was offered with.
        calls: Vec<DecidedCall>,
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
    /// The user pressed Continue on a paused task: it goes on as if the
    /// user had sent a message, and results that could not be typed are
    /// typed again (section 3, `resume`).
    Resume {
        /// Task id.
        task: String,
    },
    /// The user stopped one running call (a long server-tool call); the
    /// task goes on and the AI is told (section 3, `stop_call`).
    StopCall {
        /// Task id.
        task: String,
        /// The call, as on its card.
        call_id: String,
    },
    /// The user stopped one process of the chat in `tab` (section 3,
    /// `stop_process`).
    StopProcess {
        /// Tab id.
        tab: TabId,
        /// The process id, as in `processes`.
        process: String,
    },
    /// Undo a task, or one step of it.
    Undo {
        /// Task id.
        task: String,
        /// The step, or the whole task when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<u64>,
    },
    /// Asks for one part of a file named in a `send_text` (section 3,
    /// "Attachments"). Answer: `attachment_part`, or `error` with
    /// `unknown_attachment`.
    GetAttachment {
        /// Task id.
        task: String,
        /// The attachment's id.
        attachment: String,
        /// The first byte wanted; a multiple of [`ATTACHMENT_PART_BYTES`].
        offset: u64,
    },
    /// Change the approval mode. The extension may only lower it toward
    /// `manual` (or ask for the mode it is in); a higher mode is refused
    /// with `mode_refused`. Answer: `mode`.
    SetMode {
        /// The mode asked for.
        mode: ApprovalMode,
    },
    /// Keepalive.
    Ping {},
}

/// Messages from the engine to the extension (section 3, "Engine to
/// extension"). Tagged by `type`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EngineMessage {
    /// Answers `pair`: a code is open here.
    PairChallenge {
        /// The `pair` this answers.
        re: MessageId,
        /// The engine's nonce `Ng`.
        nonce: Bytes32,
    },
    /// Answers `pair_share`: the engine's CPace share.
    PairReply {
        /// The `pair_share` this answers.
        re: MessageId,
        /// `Yb`, the encoding of a ristretto255 point.
        share: Bytes32,
    },
    /// Answers `pair_confirm`: the engine checked `Ta` and stored `K`.
    Paired {
        /// The `pair_confirm` this answers.
        re: MessageId,
        /// `Tb`, HMAC-SHA-512 under CPace's `mac_key`. The extension treats
        /// pairing as done only if it is right.
        confirm: Bytes64,
    },
    /// Answers `hello`: the engine's nonce and its proof of `K`.
    Challenge {
        /// The `hello` this answers.
        re: MessageId,
        /// The engine's nonce `Ng`.
        nonce: Bytes32,
        /// HMAC under `K`, label `galamay link engine v2`.
        proof: Bytes32,
    },
    /// Answers `prove`: the session is open.
    Welcome {
        /// The `prove` this answers.
        re: MessageId,
        /// The engine's version.
        app_version: String,
        /// How the engine's system writes paths, for display only.
        path_style: PathStyle,
        /// The version of the browser extension in the app's own folder, when
        /// it has one, so that a copy loaded from there can tell that loading
        /// itself again brings it up to date.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        extension_version: Option<String>,
    },
    /// Ends what the engine sends right after `welcome` (section 3, "After
    /// welcome"): a `task_state` for every task it mentions, with the cards
    /// of those it holds and any approval still waiting. A task the
    /// extension holds that was not mentioned is gone.
    Synced {
        /// How many tasks were mentioned before it.
        tasks: u64,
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
        /// The user's notes for the granted folders, to go once with the
        /// first block of a new chat (section 6, "Folder notes"). The
        /// extension ignores a `notes` that does not start with
        /// `[galamay notes]`. Absent: none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        /// What the user lets the tab's chat do now, for the side panel to
        /// show (section 7, "Access level per chat"). Absent from a Galamay
        /// that does not send it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limits: Option<ChatLimits>,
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
        /// Files to attach to the same message (section 3, "Attachments"),
        /// fetched with `get_attachment`. The extension attaches every one
        /// or sends nothing.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
        /// The conversation it belongs to, as `chat_ready` named it: nothing
        /// is typed when the tab shows another one by then. Left out by
        /// engines from before it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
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
        /// Which part this is, from 1, when the waiting calls of one step
        /// are sent as several messages (section 3, "Frame size"). Present
        /// exactly when `parts` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<u64>,
        /// How many parts there are (2 or more), when sent in parts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<u64>,
        /// The access level of the task's chat, which the user set in the
        /// desktop app (section 7, "Access level per chat"): shown with the
        /// approval. Absent from an engine that does not send it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<crate::access::AccessLevel>,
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
        /// The user just ended it, with Stop or Undo: the extension stops
        /// what the AI is still writing. Written only when true, and never
        /// for a state told again after `welcome`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        by_user: bool,
        /// What Galamay is doing for the task now. Sent again whenever it
        /// changes, with the same `state`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activity: Option<Activity>,
        /// The task's list, sent after each write of it and when the task is
        /// told again after `welcome`. Absent: what was last sent holds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        todo: Option<TaskTodo>,
    },
    /// Result of `undo`.
    UndoReport {
        /// The `undo` this answers.
        re: MessageId,
        /// Task id.
        task: String,
        /// Number of steps restored.
        restored: u64,
        /// Steps that could not be restored: at most
        /// [`MAX_UNDO_FAILURES_LISTED`] of them.
        failed: Vec<UndoFailure>,
        /// How many more steps could not be restored and are not listed;
        /// absent when none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        more_failed: Option<u64>,
    },
    /// The approval mode (section 7, "Approval modes"): sent right after
    /// `welcome` before `synced`, on every change, and as the answer to
    /// `set_mode`.
    Mode {
        /// The `set_mode` this answers, when it answers one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        re: Option<MessageId>,
        /// The mode now in force.
        mode: ApprovalMode,
    },
    /// Answers `get_attachment`: at most [`ATTACHMENT_PART_BYTES`] bytes
    /// of the file from `offset`, in standard base64 with padding.
    AttachmentPart {
        /// The `get_attachment` this answers.
        re: MessageId,
        /// Task id.
        task: String,
        /// The attachment's id.
        attachment: String,
        /// Where these bytes start.
        offset: u64,
        /// The bytes, in base64.
        data: String,
        /// Whether these are the last bytes of the file.
        last: bool,
    },
    /// The user's attachment settings (section 3, "Attachments") and saved
    /// prompts (section 6, "Prompt library"): sent right after `welcome`
    /// before `synced`, and on every change.
    Settings {
        /// "Send long results as an attached text file". Off by default.
        long_results_as_file: bool,
        /// "Let the AI attach files to the chat". On by default.
        ai_attachments: bool,
        /// The user's saved prompts; absent when there are none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        prompts: Vec<SavedPrompt>,
        /// The language the app's window shows, as a BCP 47 tag, so the
        /// extension's pages show the same; absent when the app named none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    /// Type this into the composer of `tab` and send it, as a message the
    /// user wrote themselves: it carries no `[galamay` marker. Sent only
    /// when a control client of the engine asked for it and the user turned
    /// that on. Answer: `delivery` with `re` naming this message. The
    /// extension reports the message afterwards with `user_message`, like
    /// any message the user typed.
    Say {
        /// Tab id.
        tab: TabId,
        /// The text, 1 to [`MAX_SAY_CHARS`] characters.
        text: String,
        /// The conversation the tab must still show, as `chat_ready` named
        /// it; left out for any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chat: Option<String>,
        /// Type it at once or answer `chat_busy` at once, never later (set
        /// on the messages the app sends by itself). Written only when true.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        now: bool,
    },
    /// Asks the extension to press the mode switch of a site's page (Gemini:
    /// Chat or Task), and nothing else on the page. Sent only when a control
    /// client asked for it and the user's setting allows it. Answer:
    /// `page_mode_result` with `re` naming this message.
    SetPageMode {
        /// Tab id.
        tab: TabId,
        /// The mode asked for.
        mode: SiteMode,
        /// True when the user's setting lets an agent switch in a chat that
        /// already holds messages; absent means false (an empty new chat
        /// only). Written only when true.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        any_chat: bool,
    },
    /// Asks the extension whether the chat page of `tab` still looks the
    /// way the site's adapter expects. Answer: `probe_result`.
    Probe {
        /// Tab id.
        tab: TabId,
        /// Also asks for the adapter's recent steps in `probe_result.trace`.
        /// Absent means false; written only when true.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        trace: bool,
    },
    /// Answers `ping`.
    Pong {
        /// The `ping` this answers.
        re: MessageId,
    },
    /// The processes of a chat, for the side panel (section 3): sent after
    /// `welcome` for each ready tab whose chat has processes, and on every
    /// change. Replaces the list shown for that tab.
    Processes {
        /// The tab.
        tab: TabId,
        /// The chat, as in `chat_ready`.
        #[serde(deserialize_with = "chat_id")]
        chat: String,
        /// At most [`MAX_PROCESS_ENTRIES`] processes, running ones first.
        list: Vec<ProcessEntry>,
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
        /// Why pairing is closed; only with code `pairing_closed`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cause: Option<ClosedCause>,
    },
}

/// A message type of one direction of the link (section 3).
pub trait WireMessage: Serialize + DeserializeOwned {
    /// Every `type` value of this direction.
    const TYPES: &'static [&'static str];

    /// The `type` value of this message.
    fn type_name(&self) -> &'static str;

    /// Drops what a receiver ignores before the fields are read, so that
    /// nothing in it can make the message invalid. Called by [`decode`].
    fn prepare(_map: &mut serde_json::Map<String, Value>) {}

    /// Rules that span fields, and the receiver's limits, checked by
    /// [`decode`] after the fields are read. An error is `bad_message` with
    /// this reason.
    fn check(&self) -> Result<(), String>;
}

impl WireMessage for ExtensionMessage {
    const TYPES: &'static [&'static str] = &[
        "pair",
        "pair_share",
        "pair_confirm",
        "hello",
        "prove",
        "client_info",
        "probe_result",
        "chat_ready",
        "chat_title",
        "chat_page",
        "sites",
        "page_mode_result",
        "chat_closed",
        "user_message",
        "assistant_done",
        "delivery",
        "decision",
        "stop",
        "stop_call",
        "stop_process",
        "resume",
        "undo",
        "get_attachment",
        "set_mode",
        "ping",
    ];

    fn type_name(&self) -> &'static str {
        match self {
            Self::Pair { .. } => "pair",
            Self::PairShare { .. } => "pair_share",
            Self::PairConfirm { .. } => "pair_confirm",
            Self::Hello { .. } => "hello",
            Self::Prove { .. } => "prove",
            Self::ClientInfo { .. } => "client_info",
            Self::ProbeResult { .. } => "probe_result",
            Self::ChatReady { .. } => "chat_ready",
            Self::ChatTitle { .. } => "chat_title",
            Self::ChatPage { .. } => "chat_page",
            Self::Sites { .. } => "sites",
            Self::PageModeResult { .. } => "page_mode_result",
            Self::ChatClosed { .. } => "chat_closed",
            Self::UserMessage { .. } => "user_message",
            Self::AssistantDone { .. } => "assistant_done",
            Self::Delivery { .. } => "delivery",
            Self::Decision { .. } => "decision",
            Self::Stop { .. } => "stop",
            Self::StopCall { .. } => "stop_call",
            Self::StopProcess { .. } => "stop_process",
            Self::Resume { .. } => "resume",
            Self::Undo { .. } => "undo",
            Self::GetAttachment { .. } => "get_attachment",
            Self::SetMode { .. } => "set_mode",
            Self::Ping {} => "ping",
        }
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::AssistantDone { text, oversize, .. } => match (text, oversize) {
                (Some(_), None) | (None, Some(_)) => Ok(()),
                _ => Err("`assistant_done` must carry exactly one of `text` and `oversize`".into()),
            },
            Self::ClientInfo {
                browser,
                browser_version,
                platform,
            } => ClientInfo {
                browser: browser.clone(),
                browser_version: browser_version.clone(),
                platform: platform.clone(),
            }
            .check(),
            Self::ProbeResult {
                provider,
                checks,
                composer_chars,
                trace,
                ..
            } => {
                provider_id(provider)?;
                if trace.len() > PROBE_TRACE_MAX {
                    return Err(format!(
                        "`probe_result` has more than {PROBE_TRACE_MAX} trace entries"
                    ));
                }
                trace.iter().try_for_each(ProbeTraceEntry::check)?;
                if checks.len() > MAX_PROBE_CHECKS {
                    return Err(format!(
                        "`probe_result` lists more than {MAX_PROBE_CHECKS} checks"
                    ));
                }
                if checks.iter().any(|c| c.found > MAX_PROBE_FOUND) {
                    return Err(format!(
                        "a `probe_result` check found more than {MAX_PROBE_FOUND}"
                    ));
                }
                if *composer_chars > MAX_PROBE_COMPOSER_CHARS {
                    return Err(format!(
                        "`composer_chars` is more than {MAX_PROBE_COMPOSER_CHARS}"
                    ));
                }
                Ok(())
            }
            Self::ChatReady {
                provider,
                provider_name,
                title,
                ..
            } => {
                provider_id(provider)?;
                if let Some(n) = provider_name {
                    label_text("`provider_name`", n, MAX_PROVIDER_NAME_CHARS)?;
                }
                match title {
                    Some(t) => title_text(t),
                    None => Ok(()),
                }
            }
            Self::ChatTitle { title, .. } => title_text(title),
            Self::StopProcess { process, .. } => {
                if process.is_empty() {
                    return Err("a process id is empty".into());
                }
                within("a process id", process, MAX_PROCESS_ID_CHARS)
            }
            Self::ChatPage { model: Some(m), .. } => label_text("`model`", m, MAX_CHAT_MODEL_CHARS),
            Self::Sites { sites } => {
                if sites.len() > MAX_SITES {
                    return Err(format!("`sites` lists more than {MAX_SITES} sites"));
                }
                sites.iter().try_for_each(SiteEntry::check)
            }
            Self::PageModeResult { error: Some(e), .. } => {
                within("a `page_mode_result` error", e, MAX_PAGE_MODE_ERROR_CHARS)
            }
            _ => Ok(()),
        }
    }
}

impl WireMessage for EngineMessage {
    const TYPES: &'static [&'static str] = &[
        "pair_challenge",
        "pair_reply",
        "paired",
        "challenge",
        "welcome",
        "synced",
        "instructions",
        "send_text",
        "cards",
        "approval",
        "task_state",
        "undo_report",
        "mode",
        "pong",
        "processes",
        "attachment_part",
        "settings",
        "probe",
        "say",
        "set_page_mode",
        "error",
    ];

    fn type_name(&self) -> &'static str {
        match self {
            Self::PairChallenge { .. } => "pair_challenge",
            Self::PairReply { .. } => "pair_reply",
            Self::Paired { .. } => "paired",
            Self::Challenge { .. } => "challenge",
            Self::Welcome { .. } => "welcome",
            Self::Synced { .. } => "synced",
            Self::Instructions { .. } => "instructions",
            Self::SendText { .. } => "send_text",
            Self::Cards { .. } => "cards",
            Self::Approval { .. } => "approval",
            Self::TaskState { .. } => "task_state",
            Self::UndoReport { .. } => "undo_report",
            Self::Mode { .. } => "mode",
            Self::Pong { .. } => "pong",
            Self::Processes { .. } => "processes",
            Self::AttachmentPart { .. } => "attachment_part",
            Self::Settings { .. } => "settings",
            Self::Probe { .. } => "probe",
            Self::Say { .. } => "say",
            Self::SetPageMode { .. } => "set_page_mode",
            Self::Error { .. } => "error",
        }
    }

    /// Section 3: "On an `error` with any code other than `pairing_closed`
    /// ... a receiver ignores [`cause`] if present", whatever it holds.
    fn prepare(map: &mut serde_json::Map<String, Value>) {
        let is_error = map.get("type").and_then(Value::as_str) == Some("error");
        let pairing_closed = map.get("code").and_then(Value::as_str) == Some("pairing_closed");
        if is_error && !pairing_closed {
            map.remove("cause");
        }
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::Settings { prompts, .. } => check_prompts(prompts),
            Self::Instructions { text, notes, .. } => {
                within("`instructions` text", text, MAX_INSTRUCTIONS_CHARS)?;
                match notes {
                    Some(n) => within("`instructions` notes", n, MAX_NOTES_CHARS),
                    None => Ok(()),
                }
            }
            Self::SendText {
                text, attachments, ..
            } => {
                within("`send_text` text", text, MAX_SEND_TEXT_CHARS)?;
                if attachments.len() > MAX_ATTACHMENTS {
                    return Err(format!(
                        "`send_text` names more than {MAX_ATTACHMENTS} attachments"
                    ));
                }
                attachments.iter().try_for_each(Attachment::check)
            }
            Self::Say { text, .. } => {
                if text.is_empty() {
                    return Err("a `say` text is empty".into());
                }
                within("a `say` text", text, MAX_SAY_CHARS)
            }
            Self::AttachmentPart {
                attachment, data, ..
            } => {
                within("an attachment id", attachment, MAX_ATTACHMENT_ID_CHARS)?;
                if data.len() > ATTACHMENT_PART_BYTES.div_ceil(3) * 4 {
                    return Err("an `attachment_part` holds more than one part".into());
                }
                Ok(())
            }
            Self::TaskState {
                reason,
                activity,
                todo,
                ..
            } => {
                if let Some(r) = reason {
                    within("a `task_state` reason", r, MAX_NOTE_CHARS)?;
                }
                if let Some(list) = todo {
                    if list.items.len() > MAX_TODO_ITEMS {
                        return Err(format!(
                            "`task_state` lists more than {MAX_TODO_ITEMS} items"
                        ));
                    }
                    for i in &list.items {
                        if i.text.is_empty() {
                            return Err("a task list item `text` is empty".into());
                        }
                        within("a task list item `text`", &i.text, MAX_TODO_TEXT_CHARS)?;
                    }
                }
                match activity {
                    Some(a) => within("a `task_state` activity", &a.text, MAX_ACTIVITY_CHARS),
                    None => Ok(()),
                }
            }
            Self::Error { message, .. } => within("an `error` message", message, MAX_NOTE_CHARS),
            Self::Approval {
                part, parts, calls, ..
            } => {
                if calls.len() > crate::parse::MAX_CALLS {
                    return Err(format!(
                        "`approval` lists more than {} calls",
                        crate::parse::MAX_CALLS
                    ));
                }
                calls.iter().try_for_each(CallPreview::check)?;
                match (part, parts) {
                    (None, None) => Ok(()),
                    (Some(part), Some(parts))
                        if (2..=MAX_APPROVAL_PARTS).contains(parts)
                            && (1..=*parts).contains(part) =>
                    {
                        Ok(())
                    }
                    _ => Err(format!(
                        "`approval` must carry both `part` and `parts`, with 1 <= part <= parts and 2 <= parts <= {MAX_APPROVAL_PARTS}, or neither"
                    )),
                }
            }
            Self::Cards { cards, .. } => cards.iter().try_for_each(Card::check),
            Self::Processes { list, .. } => {
                if list.len() > MAX_PROCESS_ENTRIES {
                    return Err(format!(
                        "`processes` lists more than {MAX_PROCESS_ENTRIES} processes"
                    ));
                }
                list.iter().try_for_each(|p| {
                    if p.id.is_empty() {
                        return Err("a process `id` is empty".into());
                    }
                    within("a process `id`", &p.id, MAX_PROCESS_ID_CHARS)?;
                    within("a process `command`", &p.command, MAX_PROCESS_COMMAND_CHARS)?;
                    within("a process `state`", &p.state, MAX_PROCESS_STATE_CHARS)
                })
            }
            Self::UndoReport {
                failed,
                more_failed,
                ..
            } => {
                if failed.len() > MAX_UNDO_FAILURES_LISTED {
                    return Err(format!(
                        "`undo_report` lists more than {MAX_UNDO_FAILURES_LISTED} failed steps"
                    ));
                }
                if *more_failed == Some(0) {
                    return Err("`more_failed` is absent when every failed step is listed".into());
                }
                failed.iter().try_for_each(|f| {
                    within("an undo failure `path`", &f.path, MAX_UNDO_PATH_CHARS)?;
                    within("an undo failure `reason`", &f.reason, MAX_UNDO_REASON_CHARS)
                })
            }
            _ => Ok(()),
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
    /// `v` is a number other than 2. Answer with error code `bad_version`.
    #[error("protocol version {found} is not supported; this side speaks version 3")]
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
            if n.as_f64() != Some(PROTOCOL_VERSION as f64) {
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

    let mut map = map;
    M::prepare(&mut map);
    let message =
        M::deserialize(Value::Object(map)).map_err(|e| bad_message(&known_id, e.to_string()))?;
    message.check().map_err(|e| bad_message(&known_id, e))?;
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
        let env = ext(r#"{"v":3,"type":"ping","id":"m1"}"#).unwrap();
        assert_eq!(env.id.as_str(), "m1");
        assert_eq!(env.message, ExtensionMessage::Ping {});
    }

    #[test]
    fn version_other_than_three_is_bad_version() {
        for v in ["1", "2", "4", "0", "-3", "3.5", "100000000000000000000"] {
            let frame = format!(r#"{{"v":{v},"type":"ping","id":"m1"}}"#);
            let err = ext(&frame).unwrap_err();
            assert_eq!(err.code(), Some(ErrorCode::BadVersion), "v={v}");
            assert_eq!(err.reply_to().map(MessageId::as_str), Some("m1"));
        }
    }

    #[test]
    fn version_three_written_as_float_is_accepted() {
        assert!(ext(r#"{"v":3.0,"type":"ping","id":"m1"}"#).is_ok());
    }

    #[test]
    fn version_checked_before_type() {
        let err = ext(r#"{"v":1,"type":"nope","id":"m1"}"#).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadVersion));
    }

    #[test]
    fn a_version_one_hello_gets_bad_version_not_silence() {
        // What a peer that still speaks the first link version sends.
        let err = ext(r#"{"v":1,"type":"hello","id":"h1","token":"t","ext_version":"0.1.0"}"#)
            .unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadVersion));
        assert_eq!(err.reply_to().map(MessageId::as_str), Some("h1"));
        let err = eng(r#"{"v":1,"type":"welcome","id":"w1","re":"h1","app_version":"0.1.0"}"#)
            .unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadVersion));
    }

    #[test]
    fn a_version_two_pairing_gets_bad_version() {
        // What a peer of the link before CPace sends.
        let n = "A".repeat(43);
        let err = ext(&format!(
            r#"{{"v":2,"type":"pair_proof","id":"p1","proof":"{n}"}}"#
        ))
        .unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadVersion));
        assert_eq!(err.reply_to().map(MessageId::as_str), Some("p1"));
        let err = ext(&format!(
            r#"{{"v":2,"type":"pair","id":"p1","nonce":"{n}"}}"#
        ))
        .unwrap_err();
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
        let err = ext(r#"{"v":3,"type":"launch_missiles","id":"m1"}"#).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::UnknownType));
        assert_eq!(err.reply_to().map(MessageId::as_str), Some("m1"));
    }

    #[test]
    fn type_of_the_other_direction_is_unknown_type() {
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"pong","id":"m1","re":"x"}"#)),
            Some(ErrorCode::UnknownType)
        );
        assert_eq!(
            code_of(eng(r#"{"v":3,"type":"ping","id":"m1"}"#)),
            Some(ErrorCode::UnknownType)
        );
    }

    #[test]
    fn type_is_case_sensitive() {
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"PING","id":"m1"}"#)),
            Some(ErrorCode::UnknownType)
        );
    }

    #[test]
    fn missing_or_wrongly_typed_type_is_bad_message() {
        assert_eq!(
            code_of(ext(r#"{"v":3,"id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":7,"id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn id_must_be_1_to_64_characters() {
        let ok64 = "é".repeat(64);
        assert!(ext(&format!(r#"{{"v":3,"type":"ping","id":"{ok64}"}}"#)).is_ok());
        let too_long = "a".repeat(65);
        let err = ext(&format!(r#"{{"v":3,"type":"ping","id":"{too_long}"}}"#)).unwrap_err();
        assert_eq!(err.code(), Some(ErrorCode::BadMessage));
        assert_eq!(err.reply_to(), None);
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"ping","id":""}"#)),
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
            code_of(ext(r#"{"v":3,"type":"ping"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"ping","id":5}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn re_when_present_must_be_a_valid_id() {
        assert!(ext(r#"{"v":3,"type":"ping","id":"m1","re":"m0"}"#).is_ok());
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"ping","id":"m1","re":5}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"ping","id":"m1","re":""}"#)),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn answers_require_re() {
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"delivery","id":"m1","ok":true}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(eng(r#"{"v":3,"type":"pong","id":"m1"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(eng(
                r#"{"v":3,"type":"welcome","id":"m1","app_version":"1","path_style":"posix"}"#
            )),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn approval_part_numbers_come_together_and_in_range() {
        let frame = |extra: &str| {
            format!(
                r#"{{"v":3,"type":"approval","id":"e1","tab":1,"task":"t1","calls":[]{extra}}}"#
            )
        };
        for ok in ["", r#","part":1,"parts":2"#, r#","part":5,"parts":5"#] {
            assert!(eng(&frame(ok)).is_ok(), "{ok}");
        }
        for bad in [
            r#","part":1"#,
            r#","parts":2"#,
            r#","part":0,"parts":2"#,
            r#","part":3,"parts":2"#,
            r#","part":1,"parts":1"#,
            r#","part":1,"parts":51"#,
        ] {
            assert_eq!(
                code_of(eng(&frame(bad))),
                Some(ErrorCode::BadMessage),
                "{bad}"
            );
        }
        assert!(eng(&frame(r#","part":50,"parts":50"#)).is_ok());
        // Sent whole, an approval has no part fields at all.
        let env = eng(&frame("")).unwrap();
        assert!(!encode(&env).unwrap().contains("part"));
    }

    #[test]
    fn a_card_over_a_list_limit_makes_the_whole_message_invalid() {
        let frame = |paths: &str, detail: &str| {
            format!(
                r#"{{"v":3,"type":"cards","id":"e1","tab":1,"task":"t1","cards":[{{"id":"t1:1:c1","call_id":"c1","tool":"fs.list","summary":"s","status":"done","reversible":false,"paths":{paths},"detail":{detail}}}]}}"#
            )
        };
        let list = |n: usize, len: usize| serde_json::to_string(&vec!["a".repeat(len); n]).unwrap();
        let items = |n: usize, len: usize| format!(r#"{{"kind":"list","items":{}}}"#, list(n, len));
        let text = |len: usize, extra: &str| {
            format!(r#"{{"kind":"text","text":"{}"{extra}}}"#, "a".repeat(len))
        };
        for ok in [
            frame(&list(8, 512), &items(20, 200)),
            frame(&list(0, 1), &text(4_000, "")),
            frame(
                &list(1, 1),
                &text(3_000, &format!(r#","items":{}"#, list(2, 500))),
            ),
        ] {
            assert!(eng(&ok).is_ok(), "{ok}");
        }
        for bad in [
            frame(&list(9, 1), &items(1, 1)),
            frame(&list(1, 513), &items(1, 1)),
            frame(&list(1, 1), &items(21, 1)),
            frame(&list(1, 1), &items(1, 513)),
            frame(&list(1, 1), &text(4_001, "")),
            frame(
                &list(1, 1),
                &text(3_500, &format!(r#","items":{}"#, list(2, 300))),
            ),
        ] {
            assert_eq!(code_of(eng(&bad)), Some(ErrorCode::BadMessage));
        }
    }

    #[test]
    fn undo_report_lists_at_most_a_hundred_failures() {
        let failure = r#"{"step":1,"path":"C:/a","reason":"r"}"#;
        let frame = |n: usize, extra: &str| {
            let list = vec![failure; n].join(",");
            format!(
                r#"{{"v":3,"type":"undo_report","id":"e1","re":"u1","task":"t1","restored":0,"failed":[{list}]{extra}}}"#
            )
        };
        assert!(eng(&frame(MAX_UNDO_FAILURES_LISTED, r#","more_failed":7"#)).is_ok());
        assert_eq!(
            code_of(eng(&frame(MAX_UNDO_FAILURES_LISTED + 1, ""))),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(eng(&frame(1, r#","more_failed":0"#))),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn welcome_states_the_path_style() {
        for (style, name) in [(PathStyle::Windows, "windows"), (PathStyle::Posix, "posix")] {
            let frame = format!(
                r#"{{"v":3,"type":"welcome","id":"w1","re":"p1","app_version":"1","path_style":"{name}"}}"#
            );
            let env = eng(&frame).unwrap();
            assert_eq!(
                env.message,
                EngineMessage::Welcome {
                    re: MessageId::new("p1").unwrap(),
                    app_version: "1".into(),
                    path_style: style,
                    extension_version: None,
                }
            );
            assert_eq!(style.as_str(), name);
            assert!(
                encode(&env)
                    .unwrap()
                    .contains(&format!("\"path_style\":\"{name}\""))
            );
        }
        // Missing or unknown is not a welcome.
        for bad in [
            r#"{"v":3,"type":"welcome","id":"w1","re":"p1","app_version":"1"}"#,
            r#"{"v":3,"type":"welcome","id":"w1","re":"p1","app_version":"1","path_style":"dos"}"#,
        ] {
            assert_eq!(code_of(eng(bad)), Some(ErrorCode::BadMessage), "{bad}");
        }
        assert_eq!(
            PathStyle::native(),
            if cfg!(windows) {
                PathStyle::Windows
            } else {
                PathStyle::Posix
            }
        );
    }

    #[test]
    fn error_re_is_optional() {
        let env =
            eng(r#"{"v":3,"type":"error","id":"e1","code":"busy","message":"later"}"#).unwrap();
        assert_eq!(
            env.message,
            EngineMessage::Error {
                re: None,
                code: ErrorCode::Busy,
                message: "later".into(),
                cause: None,
            }
        );
    }

    #[test]
    fn pairing_closed_carries_its_cause() {
        let env = eng(
            r#"{"v":3,"type":"error","id":"e1","re":"x1","code":"pairing_closed","message":"m","cause":"replaced"}"#,
        )
        .unwrap();
        let EngineMessage::Error { cause, .. } = env.message else {
            panic!("not an error");
        };
        assert_eq!(cause, Some(ClosedCause::Replaced));
        for (c, s) in [
            (ClosedCause::NoneOpen, "none_open"),
            (ClosedCause::Expired, "expired"),
            (ClosedCause::Replaced, "replaced"),
            (ClosedCause::Cancelled, "cancelled"),
            (ClosedCause::Used, "used"),
            (ClosedCause::Attempts, "attempts"),
            (ClosedCause::AllStarted, "all_started"),
            (ClosedCause::Finishing, "finishing"),
            (ClosedCause::Unfinished, "unfinished"),
            (ClosedCause::Locked, "locked"),
        ] {
            assert_eq!(serde_json::to_value(c).unwrap(), s);
        }
    }

    #[test]
    fn unknown_extra_fields_are_ignored() {
        let env =
            ext(r#"{"v":3,"type":"stop","id":"m1","task":"t1","future":{"x":[1,2]},"z":null}"#)
                .unwrap();
        assert_eq!(env.message, ExtensionMessage::Stop { task: "t1".into() });
        let env = ext(r#"{"v":3,"type":"ping","id":"m1","extra":1}"#).unwrap();
        assert_eq!(env.message, ExtensionMessage::Ping {});
    }

    #[test]
    fn unknown_fields_in_nested_objects_are_ignored() {
        let frame = json!({"v":3,"type":"undo_report","id":"m","re":"u","task":"t","restored":1,
            "failed":[{"step":2,"path":"C:/a","reason":"changed","extra":true}]})
        .to_string();
        assert!(eng(&frame).is_ok());
    }

    #[test]
    fn missing_required_field_is_bad_message() {
        let cases = [
            r#"{"v":3,"type":"pair","id":"m"}"#,
            r#"{"v":3,"type":"pair_share","id":"m"}"#,
            r#"{"v":3,"type":"pair_confirm","id":"m"}"#,
            r#"{"v":3,"type":"hello","id":"m","ext_version":"1"}"#,
            r#"{"v":3,"type":"prove","id":"m"}"#,
            r#"{"v":3,"type":"chat_ready","id":"m","tab":1,"chat":"k1","provider":"p"}"#,
            r#"{"v":3,"type":"chat_closed","id":"m"}"#,
            r#"{"v":3,"type":"user_message","id":"m","tab":1}"#,
            r#"{"v":3,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":1,"text":"x"}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","calls":[],"allow":true}"#,
            r#"{"v":3,"type":"stop","id":"m"}"#,
            r#"{"v":3,"type":"undo","id":"m"}"#,
        ];
        for frame in cases {
            assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn wrongly_typed_field_is_bad_message() {
        let cases = [
            r#"{"v":3,"type":"chat_closed","id":"m","tab":"1"}"#,
            r#"{"v":3,"type":"chat_closed","id":"m","tab":1.5}"#,
            r#"{"v":3,"type":"chat_ready","id":"m","tab":1,"chat":"k1","provider":"p","state":"sleepy"}"#,
            r#"{"v":3,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":1,"text":"x","complete":"yes"}"#,
            r#"{"v":3,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":-1,"text":"x","complete":true}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","calls":[1],"allow":true,"remember":"once"}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","calls":[],"allow":true,"remember":"forever"}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","calls":[{"call_id":"c1"}],"allow":true,"remember":"once"}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","calls":[{"call_id":"c1","preview":"short"}],"allow":true,"remember":"once"}"#,
            r#"{"v":3,"type":"decision","id":"m","task":"t","call_ids":["c1"],"allow":true,"remember":"once"}"#,
            r#"{"v":3,"type":"delivery","id":"m","re":"x","ok":true,"error":5}"#,
            r#"{"v":3,"type":"undo","id":"m","task":"t","step":"2"}"#,
            r#"{"v":3,"type":"stop","id":"m","task":null}"#,
        ];
        for frame in cases {
            assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn send_text_carries_seq() {
        let env = eng(r#"{"v":3,"type":"send_text","id":"e1","tab":2,"task":"t1","seq":3,"text":"[galamay results]"}"#)
            .unwrap();
        assert_eq!(
            env.message,
            EngineMessage::SendText {
                tab: 2,
                task: "t1".into(),
                seq: 3,
                text: "[galamay results]".into(),
                attachments: Vec::new(),
                chat: None,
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
                r#"{{"v":3,"type":"send_text","id":"e1","tab":2,"task":"t1","text":"x"{seq}}}"#
            );
            assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    fn cards_frame(card: &str) -> String {
        format!(r#"{{"v":3,"type":"cards","id":"e1","tab":2,"task":"t1","cards":[{card}]}}"#)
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
        assert_eq!(cards[0].paths, None);
        let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert!(again["cards"][0].get("detail").is_none());
        assert!(again["cards"][0].get("raw").is_none());
        assert!(again["cards"][0].get("paths").is_none());
    }

    #[test]
    fn card_paths_are_strings_when_present() {
        let env = eng(&cards_frame(
            r#"{"id":"t1:3:c1","call_id":"c1","tool":"fs.move","summary":"s","status":"waiting","reversible":true,"paths":["C:/a","C:/b"]}"#,
        ))
        .unwrap();
        let EngineMessage::Cards { cards, .. } = &env.message else {
            panic!("not cards");
        };
        assert_eq!(
            cards[0].paths.as_deref(),
            Some(&["C:/a".to_owned(), "C:/b".to_owned()][..])
        );
        for bad in [r#""C:/a""#, "[1]", r#"{"a":"b"}"#] {
            let frame = cards_frame(&format!(
                r#"{{"id":"t1:3:c1","call_id":"c1","tool":"fs.move","summary":"s","status":"waiting","reversible":true,"paths":{bad}}}"#
            ));
            assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage), "{bad}");
        }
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
            "reason":"r","effects":[{"op":"delete","path":"C:/a"}],"preview":PREVIEW});
        let frame = |preview: &Value| {
            json!({"v":3,"type":"approval","id":"e1","tab":2,"task":"t1","calls":[preview]})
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
            "preview",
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
        let mut bad_preview = full.clone();
        bad_preview["preview"] = json!(format!("{PREVIEW}A"));
        assert_eq!(
            code_of(eng(&frame(&bad_preview))),
            Some(ErrorCode::BadMessage)
        );
    }

    const PREVIEW: &str = "q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA";

    #[test]
    fn folder_contents_are_optional_and_complete_when_present() {
        let contents = json!({"files":214,"folders":3,"bytes":52428800,
            "sample":["C:/a/b.png"],"more":216,"complete":true});
        let frame = |c: Option<&Value>| {
            let mut call = json!({"call_id":"c1","tool":"fs.delete","summary":"s","risk":"delete",
                "reversible":true,"reason":"r","effects":[{"op":"delete","path":"C:/a"}],
                "preview":PREVIEW});
            if let Some(c) = c {
                call["contents"] = c.clone();
            }
            json!({"v":3,"type":"approval","id":"e1","tab":2,"task":"t1","calls":[call]})
                .to_string()
        };
        let env = eng(&frame(Some(&contents))).unwrap();
        let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert_eq!(again["calls"][0]["contents"], contents);
        let env = eng(&frame(None)).unwrap();
        let again: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert!(again["calls"][0].get("contents").is_none());
        for field in ["files", "folders", "bytes", "sample", "more", "complete"] {
            let mut c = contents.clone();
            c.as_object_mut().unwrap().remove(field);
            assert_eq!(
                code_of(eng(&frame(Some(&c)))),
                Some(ErrorCode::BadMessage),
                "{field}"
            );
        }
    }

    #[test]
    fn link_exchange_messages_carry_43_character_values() {
        let n = PREVIEW;
        assert!(
            ext(&format!(
                r#"{{"v":3,"type":"pair","id":"m","nonce":"{n}"}}"#
            ))
            .is_ok()
        );
        assert!(
            ext(&format!(
                r#"{{"v":3,"type":"pair_share","id":"m","share":"{n}"}}"#
            ))
            .is_ok()
        );
        let t = format!("{n}{n}");
        let t = &t[..86];
        assert!(
            ext(&format!(
                r#"{{"v":3,"type":"pair_confirm","id":"m","confirm":"{t}"}}"#
            ))
            .is_ok()
        );
        assert!(
            eng(&format!(
                r#"{{"v":3,"type":"pair_reply","id":"e","re":"m","share":"{n}"}}"#
            ))
            .is_ok()
        );
        assert!(
            ext(&format!(
                r#"{{"v":3,"type":"hello","id":"m","nonce":"{n}","ext_version":"1"}}"#
            ))
            .is_ok()
        );
        assert!(
            ext(&format!(
                r#"{{"v":3,"type":"prove","id":"m","proof":"{n}"}}"#
            ))
            .is_ok()
        );
        assert!(
            eng(&format!(
                r#"{{"v":3,"type":"pair_challenge","id":"e","re":"m","nonce":"{n}"}}"#
            ))
            .is_ok()
        );
        assert!(
            eng(&format!(
                r#"{{"v":3,"type":"paired","id":"e","re":"m","confirm":"{t}"}}"#
            ))
            .is_ok()
        );
        // The version 2 `paired` shape is refused.
        assert_eq!(
            code_of(eng(&format!(
                r#"{{"v":3,"type":"paired","id":"e","re":"m","proof":"{n}","token":"{n}"}}"#
            ))),
            Some(ErrorCode::BadMessage)
        );
        // A tag must be exactly 86 characters, canonical.
        let mut spare = t[..85].to_owned();
        spare.push('B');
        for bad in [&t[..85], n, spare.as_str(), &format!("{t}A")] {
            let frame = format!(r#"{{"v":3,"type":"pair_confirm","id":"m","confirm":"{bad}"}}"#);
            assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
        assert!(
            eng(&format!(
                r#"{{"v":3,"type":"challenge","id":"e","re":"m","nonce":"{n}","proof":"{n}"}}"#
            ))
            .is_ok()
        );
        let short = &n[..42];
        let padded = format!("{n}=");
        let plus = format!("{}+", &n[..42]);
        for bad in [short, padded.as_str(), plus.as_str(), ""] {
            for frame in [
                format!(r#"{{"v":3,"type":"pair","id":"m","nonce":"{bad}"}}"#),
                format!(r#"{{"v":3,"type":"pair_share","id":"m","share":"{bad}"}}"#),
                format!(r#"{{"v":3,"type":"prove","id":"m","proof":"{bad}"}}"#),
                format!(r#"{{"v":3,"type":"hello","id":"m","nonce":"{bad}","ext_version":"1"}}"#),
            ] {
                assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "{frame}");
            }
        }
        // Earlier versions' fields are not accepted under version 3.
        assert_eq!(
            code_of(ext(r#"{"v":3,"type":"pair","id":"m","code":"123456"}"#)),
            Some(ErrorCode::BadMessage)
        );
        assert_eq!(
            code_of(ext(
                r#"{"v":3,"type":"hello","id":"m","token":"t","ext_version":"1"}"#
            )),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn assistant_done_carries_exactly_one_of_text_and_oversize() {
        let base = r#""v":3,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":1,"complete":true"#;
        assert!(ext(&format!(r#"{{{base},"text":"x"}}"#)).is_ok());
        let env = ext(&format!(
            r#"{{{base},"oversize":{{"chars":250000,"limit":170000}}}}"#
        ))
        .unwrap();
        let ExtensionMessage::AssistantDone { text, oversize, .. } = &env.message else {
            panic!("not assistant_done");
        };
        assert_eq!(text, &None);
        assert_eq!(
            oversize,
            &Some(Oversize {
                chars: 250_000,
                limit: MAX_REPLY_CHARS
            })
        );
        assert_eq!(
            decode::<ExtensionMessage>(&encode(&env).unwrap()).unwrap(),
            env
        );
        for frame in [
            format!("{{{base}}}"),
            format!(r#"{{{base},"text":"x","oversize":{{"chars":2,"limit":1}}}}"#),
            format!(r#"{{{base},"text":null}}"#),
            format!(r#"{{{base},"oversize":{{"chars":2}}}}"#),
        ] {
            assert_eq!(code_of(ext(&frame)), Some(ErrorCode::BadMessage), "{frame}");
        }
    }

    #[test]
    fn the_reply_limit_fits_one_frame_after_escaping() {
        // The worst case: every code unit escaped as \u001f.
        let text = "\u{1f}".repeat(MAX_REPLY_CHARS as usize);
        let env = Envelope::new(
            MessageId::new("m".repeat(64)).unwrap(),
            ExtensionMessage::AssistantDone {
                tab: i64::MIN,
                chat: "c".repeat(64),
                turn: NonZeroU64::MAX,
                text: Some(text),
                oversize: None,
                complete: false,
            },
        );
        let frame = encode(&env).unwrap();
        assert!(frame.len() <= MAX_FRAME_BYTES, "{}", frame.len());
        assert!(ext(&frame).is_ok());
        assert_eq!(utf16_len("a\u{1F600}"), 3);
    }

    #[test]
    fn decision_carries_calls_with_their_previews() {
        let frame = format!(
            r#"{{"v":3,"type":"decision","id":"m","task":"t","calls":[{{"call_id":"c1","preview":"{PREVIEW}"}}],"allow":true,"remember":"once"}}"#
        );
        let env = ext(&frame).unwrap();
        let ExtensionMessage::Decision { calls, .. } = &env.message else {
            panic!("not decision");
        };
        assert_eq!(calls[0].call_id, "c1");
        assert_eq!(calls[0].preview.to_text(), PREVIEW);
    }

    fn with_chat(chat: Option<&str>) -> [String; 2] {
        let field = chat.map(|c| format!(r#""chat":{c},"#)).unwrap_or_default();
        [
            format!(
                r#"{{"v":3,"type":"chat_ready","id":"m","tab":1,{field}"provider":"p","state":"ready"}}"#
            ),
            format!(
                r#"{{"v":3,"type":"assistant_done","id":"m","tab":1,{field}"turn":1,"text":"x","complete":true}}"#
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
        json!({"v":3,"type":"approval","id":"e1","tab":2,"task":"t1","calls":[{"call_id":"c1",
            "tool":"fs.move","summary":"s","risk":"write","reversible":true,"reason":"r",
            "effects":[effect],"preview":PREVIEW}]})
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
        let frame = r#"{"v":3,"type":"assistant_done","id":"m","tab":1,"chat":"k1","turn":0,"text":"x","complete":true}"#;
        assert_eq!(code_of(ext(frame)), Some(ErrorCode::BadMessage));
    }

    #[test]
    fn optional_fields_may_be_absent_or_null() {
        assert!(ext(r#"{"v":3,"type":"undo","id":"m","task":"t"}"#).is_ok());
        assert!(ext(r#"{"v":3,"type":"undo","id":"m","task":"t","step":null}"#).is_ok());
        assert!(ext(r#"{"v":3,"type":"delivery","id":"m","re":"s","ok":false}"#).is_ok());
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
            r#"{{"v":3,"type":"user_message","id":"m","tab":1,"text":"{}"}}"#,
            "a".repeat(MAX_FRAME_BYTES)
        );
        let err = ext(&frame).unwrap_err();
        assert!(matches!(err, DecodeError::TooLarge { .. }));
        assert!(err.closes_connection());
    }

    #[test]
    fn deeply_nested_frame_is_rejected_without_overflow() {
        let frame = format!(
            r#"{{"v":3,"type":"ping","id":"m","x":{}{}}}"#,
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
                by_user: false,
                activity: None,
                todo: None,
            },
        );
        let value: Value = serde_json::from_str(&encode(&env).unwrap()).unwrap();
        assert_eq!(
            value,
            json!({"v":3,"id":"e1","type":"task_state","tab":3,"task":"t1","state":"waiting_approval"})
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
        assert_eq!(encode(&ping).unwrap(), r#"{"v":3,"id":"p","type":"ping"}"#);
    }

    #[test]
    fn type_names_match_the_type_tables() {
        let samples: Vec<ExtensionMessage> = vec![
            ExtensionMessage::Pair {
                nonce: Bytes32::new([0; 32]),
            },
            ExtensionMessage::PairShare {
                share: Bytes32::new([1; 32]),
            },
            ExtensionMessage::PairConfirm {
                confirm: Bytes64::new([1; 64]),
            },
            ExtensionMessage::Prove {
                proof: Bytes32::new([1; 32]),
            },
            ExtensionMessage::Ping {},
        ];
        for m in samples {
            let tag = serde_json::to_value(&m).unwrap()["type"].clone();
            assert_eq!(tag, json!(m.type_name()));
            assert!(ExtensionMessage::TYPES.contains(&m.type_name()));
        }
        let re = || MessageId::new("p").unwrap();
        for e in [
            EngineMessage::Pong { re: re() },
            EngineMessage::PairReply {
                re: re(),
                share: Bytes32::new([2; 32]),
            },
            EngineMessage::Paired {
                re: re(),
                confirm: Bytes64::new([2; 64]),
            },
        ] {
            assert_eq!(
                serde_json::to_value(&e).unwrap()["type"],
                json!(e.type_name())
            );
            assert!(EngineMessage::TYPES.contains(&e.type_name()));
        }
    }

    #[test]
    fn error_codes_are_the_spec_strings() {
        let all = [
            ErrorCode::BadVersion,
            ErrorCode::UnknownType,
            ErrorCode::BadMessage,
            ErrorCode::NotPaired,
            ErrorCode::Unauthorized,
            ErrorCode::PairingClosed,
            ErrorCode::BadCode,
            ErrorCode::UnknownTab,
            ErrorCode::UnknownTask,
            ErrorCode::PreviewMismatch,
            ErrorCode::UnknownAttachment,
            ErrorCode::NotWaiting,
            ErrorCode::TurnUsed,
            ErrorCode::ModeRefused,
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
                "not_paired",
                "unauthorized",
                "pairing_closed",
                "bad_code",
                "unknown_tab",
                "unknown_task",
                "preview_mismatch",
                "unknown_attachment",
                "not_waiting",
                "turn_used",
                "mode_refused",
                "busy",
                "internal"
            ]
        );
        for c in all {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        }
    }

    /// Section 7, "Approval modes": every cell of mode x risk x tainted.
    #[test]
    fn the_approval_mode_table() {
        use ApprovalMode::{AcceptEdits, Auto, Bypass, Manual};
        use Risk::{Delete, Overwrite, Write};
        // (mode, risk, clean, tainted): whether it runs without asking.
        let table = [
            (Manual, Write, false, false),
            (Manual, Overwrite, false, false),
            (Manual, Delete, false, false),
            (AcceptEdits, Write, true, true),
            (AcceptEdits, Overwrite, true, false),
            (AcceptEdits, Delete, false, false),
            (Auto, Write, true, true),
            (Auto, Overwrite, true, true),
            (Auto, Delete, true, false),
            (Bypass, Write, true, true),
            (Bypass, Overwrite, true, true),
            (Bypass, Delete, true, true),
        ];
        for (mode, risk, clean, tainted) in table {
            assert_eq!(mode.allows(risk, false), clean, "{mode:?} {risk:?} clean");
            assert_eq!(
                mode.allows(risk, true),
                tainted,
                "{mode:?} {risk:?} tainted"
            );
        }
    }

    #[test]
    fn each_mode_allows_everything_the_stricter_ones_allow() {
        for pair in ApprovalMode::ALL.windows(2) {
            let (lower, higher) = (pair[0], pair[1]);
            assert!(lower < higher);
            for risk in [Risk::Write, Risk::Overwrite, Risk::Delete] {
                for tainted in [false, true] {
                    assert!(
                        !lower.allows(risk, tainted) || higher.allows(risk, tainted),
                        "{lower:?} allows {risk:?} (tainted {tainted}) but {higher:?} does not"
                    );
                }
            }
        }
        // A taint never allows more.
        for mode in ApprovalMode::ALL {
            for risk in [Risk::Write, Risk::Overwrite, Risk::Delete] {
                assert!(!mode.allows(risk, true) || mode.allows(risk, false));
            }
        }
    }

    #[test]
    fn approval_modes_are_the_spec_strings() {
        let names: Vec<Value> = ApprovalMode::ALL
            .iter()
            .map(|m| serde_json::to_value(m).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                json!("manual"),
                json!("accept_edits"),
                json!("auto"),
                json!("bypass")
            ]
        );
        for m in ApprovalMode::ALL {
            assert_eq!(serde_json::to_value(m).unwrap(), json!(m.as_str()));
        }
        assert_eq!(ApprovalMode::default(), ApprovalMode::Manual);
        assert!(serde_json::from_value::<ApprovalMode>(json!("everything")).is_err());
        assert!(serde_json::from_value::<ApprovalMode>(json!("Manual")).is_err());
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
    fn probe_result_with_trace(trace: Value) -> String {
        json!({"v":3,"type":"probe_result","id":"x1","re":"e1","tab":1,"provider":"chatgpt",
            "ok":true,"checks":[],"busy":false,"composer_chars":0,"trace":trace})
        .to_string()
    }

    fn trace_of(frame: &str) -> Vec<ProbeTraceEntry> {
        match ext(frame).unwrap().message {
            ExtensionMessage::ProbeResult { trace, .. } => trace,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn probe_asks_for_a_trace_only_when_told_to() {
        let plain = eng(r#"{"v":3,"type":"probe","id":"e1","tab":4}"#).unwrap();
        assert_eq!(
            plain.message,
            EngineMessage::Probe {
                tab: 4,
                trace: false
            }
        );
        assert!(!encode(&plain).unwrap().contains("trace"));
        let asked = eng(r#"{"v":3,"type":"probe","id":"e1","tab":4,"trace":true}"#).unwrap();
        assert_eq!(
            asked.message,
            EngineMessage::Probe {
                tab: 4,
                trace: true
            }
        );
        assert!(encode(&asked).unwrap().contains(r#""trace":true"#));
        let off = eng(r#"{"v":3,"type":"probe","id":"e1","tab":4,"trace":false}"#).unwrap();
        assert!(!encode(&off).unwrap().contains("trace"));
        for bad in [r#""yes""#, "1", "null", "[]"] {
            let frame = format!(r#"{{"v":3,"type":"probe","id":"e1","tab":4,"trace":{bad}}}"#);
            assert_eq!(code_of(eng(&frame)), Some(ErrorCode::BadMessage), "{bad}");
        }
    }

    #[test]
    fn probe_result_trace_is_optional_and_round_trips() {
        let none = r#"{"v":3,"type":"probe_result","id":"x1","re":"e1","tab":1,"provider":"chatgpt","ok":true,"checks":[],"busy":false,"composer_chars":0}"#;
        assert!(trace_of(none).is_empty());
        let env = ext(none).unwrap();
        assert!(!encode(&env).unwrap().contains("trace"));
        let frame = probe_result_with_trace(json!([
            {"at": 1_700_000_000_000u64, "text": "send: composer=1 state=ready"},
            {"at": 1_700_000_000_050u64, "text": "poll #3 (a_b-c/d.e,f)<+>=:"}
        ]));
        let got = trace_of(&frame);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].at, 1_700_000_000_000);
        assert_eq!(got[1].text, "poll #3 (a_b-c/d.e,f)<+>=:");
        let again: Value = serde_json::from_str(&encode(&ext(&frame).unwrap()).unwrap()).unwrap();
        let first: Value = serde_json::from_str(&frame).unwrap();
        assert_eq!(again, first);
        // An empty list is the same as none.
        assert!(trace_of(&probe_result_with_trace(json!([]))).is_empty());
    }

    #[test]
    fn probe_result_trace_count_limit() {
        let entries = |n: usize| json!(vec![json!({"at": 1, "text": "x"}); n]);
        assert_eq!(
            trace_of(&probe_result_with_trace(entries(PROBE_TRACE_MAX))).len(),
            200
        );
        assert_eq!(
            code_of(ext(&probe_result_with_trace(entries(PROBE_TRACE_MAX + 1)))),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn probe_result_trace_text_limits() {
        let one = |text: &str| probe_result_with_trace(json!([{"at": 1, "text": text}]));
        let every = format!("abcdefghijklmnopqrstuvwxyz 0123456789 {PROBE_TRACE_PUNCTUATION}");
        for ok in [
            "a".to_owned(),
            " ".to_owned(),
            "a".repeat(PROBE_TRACE_TEXT_MAX),
            every,
        ] {
            assert!(ext(&one(&ok)).is_ok(), "{ok:?}");
        }
        for bad in [
            String::new(),
            "a".repeat(PROBE_TRACE_TEXT_MAX + 1),
            "Composer=1".to_owned(),
            "found ok!".to_owned(),
            "a;b".to_owned(),
            "a'b".to_owned(),
            "a\"b".to_owned(),
            "a\nb".to_owned(),
            "a\tb".to_owned(),
            "caf\u{e9}".to_owned(),
            "a[1]".to_owned(),
            "a{b}".to_owned(),
            "a*b".to_owned(),
            "a&b".to_owned(),
            "a@b".to_owned(),
            "a%b".to_owned(),
            "a\\b".to_owned(),
            "\u{ff21}".to_owned(),
        ] {
            assert_eq!(
                code_of(ext(&one(&bad))),
                Some(ErrorCode::BadMessage),
                "{bad:?}"
            );
        }
        // 160 characters, not bytes: multi-byte text is refused for its
        // character, not its length.
        assert_eq!(
            code_of(ext(&one(&"\u{e9}".repeat(10)))),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn probe_result_trace_at_limits() {
        let one = |at: Value| probe_result_with_trace(json!([{"at": at, "text": "x"}]));
        for ok in [json!(0), json!(PROBE_TRACE_AT_MAX)] {
            assert!(ext(&one(ok.clone())).is_ok(), "{ok}");
        }
        for bad in [
            json!(PROBE_TRACE_AT_MAX + 1),
            json!(-1),
            json!(1.5),
            json!("5"),
            json!(null),
            json!(u64::MAX),
        ] {
            assert_eq!(
                code_of(ext(&one(bad.clone()))),
                Some(ErrorCode::BadMessage),
                "{bad}"
            );
        }
        // An entry needs both fields and holds no others.
        for bad in [
            json!([{"at": 1}]),
            json!([{"text": "x"}]),
            json!([{"at": 1, "text": "x", "page": "hello"}]),
            json!(["x"]),
        ] {
            assert_eq!(
                code_of(ext(&probe_result_with_trace(bad.clone()))),
                Some(ErrorCode::BadMessage),
                "{bad}"
            );
        }
        // The trace itself is a list.
        assert_eq!(
            code_of(ext(&probe_result_with_trace(json!("x")))),
            Some(ErrorCode::BadMessage)
        );
    }

    #[test]
    fn each_system_has_its_own_path_style() {
        assert_eq!(PathStyle::of(true), PathStyle::Windows);
        assert_eq!(PathStyle::of(false), PathStyle::Posix);
    }

    #[test]
    fn fixed_length_values_give_their_bytes_back() {
        let short = [7u8; crate::auth::RAW_LEN];
        assert_eq!(Bytes32::new(short).bytes(), &short);
        let long = [9u8; crate::auth::TAG_LEN];
        assert_eq!(Bytes64::new(long).bytes(), &long);
    }

    #[test]
    fn a_site_mode_is_written_as_it_is_on_the_wire() {
        for mode in [SiteMode::Chat, SiteMode::Task] {
            assert_eq!(json!(mode.as_str()), serde_json::to_value(mode).unwrap());
        }
    }

    #[test]
    fn extras_and_commands_within_their_limits_are_accepted() {
        let preview = |more: Value| {
            let mut all = json!({"call_id": "c1", "tool": "clipboard.read", "summary": "s",
                "risk": "write", "reversible": true, "reason": "r", "effects": [],
                "preview": Bytes32::new([0; crate::auth::RAW_LEN])});
            for (key, value) in more.as_object().unwrap() {
                all[key] = value.clone();
            }
            serde_json::from_value::<CallPreview>(all).unwrap().check()
        };
        let text = json!({"extra": {"kind": "clipboard_read", "text": "t", "text_chars": 1,
            "text_complete": true}});
        assert_eq!(preview(text), Ok(()));
        let image = json!({"extra": {"kind": "screen", "text_complete": false,
            "image": {"mime": "image/png", "data": "AAAA", "width": 1, "height": 1,
                "bytes": 3, "what": "the screen"}}});
        assert_eq!(preview(image), Ok(()));
        let command = json!({"risk": "run", "command": {"program": "p", "args": [], "line": "p",
            "background": false, "wait_secs": 1, "at_limit": "stop", "input": "build-1"}});
        assert_eq!(preview(command), Ok(()));
    }

    /// A message of one side that cannot be written as JSON.
    #[derive(Debug, Serialize, Deserialize)]
    struct Unwritable {
        #[serde(serialize_with = "refuse")]
        broken: u8,
    }

    fn refuse<S: serde::Serializer>(_: &u8, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("not to be written"))
    }

    impl WireMessage for Unwritable {
        const TYPES: &'static [&'static str] = &["unwritable"];
        fn type_name(&self) -> &'static str {
            "unwritable"
        }
        fn check(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn a_message_that_cannot_be_written_is_an_error_and_no_frame() {
        let env = Envelope::new(
            MessageId::new("m1".to_owned()).unwrap(),
            Unwritable { broken: 1 },
        );
        assert!(encode(&env).is_err());
    }
}

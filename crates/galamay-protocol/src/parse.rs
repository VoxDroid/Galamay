//! The tool-call parser (`docs/protocol.md`, section 4).
//!
//! [`parse_reply`] reads the text of one AI reply and returns one of three
//! outcomes: calls, none, or malformed with a plain-language reason.
//!
//! # How a reply is read
//!
//! 1. Fenced code blocks are found with a line scanner that follows
//!    CommonMark: a fence is a line indented by at most 3 spaces that starts
//!    with at least 3 backticks or tildes; it is closed by a line of the same
//!    character, at least as long, with nothing after it but spaces; a
//!    backtick fence's info string cannot contain a backtick; lines inside an
//!    open fence are content, so a fence written inside another fence (an
//!    example) is not a block. The language tag is the first word of the info
//!    string. Fences inside block quotes or list items indented by 4 or more
//!    spaces are not recognised.
//! 2. Call blocks are the blocks of the three forms of section 4: a block
//!    tagged `galamay` (any case); a block tagged `json` (any case) or
//!    untagged whose content reads as an object with a `calls` array or a
//!    `tool` string; and the whole reply, trimmed, when it reads as such an
//!    object. Every block of every form is counted. One call block is used;
//!    two or more make the reply malformed, whatever their forms, so an
//!    example block next to a real one never runs, and a call block written
//!    inside a string of an unfenced call object is never picked instead of
//!    the object.
//! 3. The block content is read in two layers: strict JSON, then, only if
//!    that fails, JSON with exactly the four repairs of section 4 (the
//!    private `repair` function documents each one). Objects with a repeated key are rejected in both layers:
//!    readers disagree on which value wins, so the call the user sees in the
//!    raw text could differ from the call that runs. Nesting deeper than 128
//!    levels is rejected, so deep input cannot overflow the stack.
//! 4. Every call is checked as section 4 lists; any failure makes the whole
//!    reply malformed.
//!
//! The scanner, the repair pass and the JSON reader each look at every byte
//! a bounded number of times, so the parser runs in time linear in the input.
//! It uses no regular expressions.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::{Serialize, Serializer};
use serde_json::{Map, Number, Value};

/// Largest reply the parser reads in full, in bytes: 1 MiB.
///
/// The reply reaches the engine inside one `assistant_done` frame, and
/// section 2 caps a frame at 1 MiB, so no reply that came over the link is
/// larger. A larger text did not come from the extension; it is not read as
/// JSON at all. It gets the same treatment section 4 gives a reply that was
/// cut off: if it contains the start of a call block (see
/// [`parse_reply`]) it is **malformed** with the reason "the reply is longer
/// than 1 MiB" (or "reply was cut off" when `complete` is false), otherwise
/// it is **none**. Malformed rather than silently none, because an AI that
/// tried to call a tool should be told that nothing ran; none for plain
/// prose, because sending a format error for a reply with no call would be
/// noise. Finding the start of a call block is a single linear scan, so even
/// very large input returns quickly.
pub const MAX_REPLY_BYTES: usize = 1024 * 1024;

/// Largest number of calls in one block (section 4: "1 to 50 calls").
pub const MAX_CALLS: usize = 50;

/// Largest length of a call id, in characters (section 4, `id`).
pub const MAX_CALL_ID_CHARS: usize = 32;

/// Largest length of a tool name, in characters (section 4, `tool`). A
/// longer name makes the reply malformed, so a tool name has a fixed
/// largest size everywhere it is shown (section 3, "Frame size").
pub const MAX_TOOL_CHARS: usize = 64;

/// A call id: 1 to 32 characters from `A-Z a-z 0-9 _ -` (section 4, `id`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CallId(String);

impl CallId {
    /// Checks the section 4 id rule and wraps the id.
    pub fn new(id: impl Into<String>) -> Result<Self, InvalidCallId> {
        let id = id.into();
        let valid = !id.is_empty()
            && id.len() <= MAX_CALL_ID_CHARS
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if valid {
            Ok(Self(id))
        } else {
            Err(InvalidCallId)
        }
    }

    /// The default id of the call at `position` (counted from 1):
    /// `c<position>` (section 4, `id`).
    pub fn for_position(position: usize) -> Self {
        Self(format!("c{position}"))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CallId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for CallId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// A string that breaks the section 4 call id rule.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("a call id must be 1 to 32 characters from A-Z a-z 0-9 _ -")]
pub struct InvalidCallId;

/// One tool call (section 4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Call {
    /// The call's id, given or defaulted to `c<position>`.
    pub id: CallId,
    /// The tool name, exactly as written. Whether the tool exists is checked
    /// later, by the node.
    pub tool: String,
    /// The arguments; `{}` when the call had none.
    pub args: Map<String, Value>,
}

impl Call {
    /// The call as a JSON object `{"id","tool","args"}`.
    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("id".into(), Value::String(self.id.0.clone()));
        obj.insert("tool".into(), Value::String(self.tool.clone()));
        obj.insert("args".into(), Value::Object(self.args.clone()));
        Value::Object(obj)
    }
}

/// Which of the three section 4 forms a call block had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockForm {
    /// A fenced block tagged `galamay`.
    Galamay,
    /// A fenced block tagged `json`, or untagged.
    JsonFence,
    /// The whole reply, unfenced.
    Unfenced,
}

/// The calls found in a reply (section 4, outcome **calls**).
#[derive(Debug, Clone, PartialEq)]
pub struct CallBatch {
    /// The calls, in the order they run. 1 to 50 of them.
    pub calls: Vec<Call>,
    /// The form of the block.
    pub form: BlockForm,
    /// Whether the second reading layer (repaired JSON) was needed.
    pub repaired: bool,
    /// The block exactly as it appears in the reply, fences included: the
    /// raw text for the side panel's cards.
    pub source: String,
}

/// Why a reply is malformed (section 4, outcome **malformed**).
///
/// The `Display` text is the plain-language reason for the format-error
/// message of section 5: lower case, no final period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Malformed {
    /// The reply has `complete: false` and contains the start of a call
    /// block.
    CutOff,
    /// The reply is longer than [`MAX_REPLY_BYTES`] and contains the start of
    /// a call block.
    TooLong,
    /// The reply holds more than one call block.
    MultipleBlocks,
    /// The call block's fence is never closed.
    NotClosed,
    /// The request stands in a `<galamay>` tag, outside any code block
    /// (DeepSeek writes this now and then).
    InATag,
    /// The `galamay` block is empty.
    EmptyBlock,
    /// The block is not JSON, even after the repairs.
    InvalidJson(String),
    /// The block is JSON but not an object.
    NotAnObject,
    /// The object has both `calls` and `tool`.
    BothCallsAndTool,
    /// The object has neither `calls` nor `tool`.
    NeitherCallsNorTool,
    /// `calls` is not an array.
    CallsNotArray,
    /// `calls` is empty.
    NoCalls,
    /// `calls` has more than 50 entries; holds the count.
    TooManyCalls(usize),
    /// The call at this position (from 1) is not an object.
    CallNotObject(usize),
    /// The call at this position has no `tool`.
    MissingTool(usize),
    /// The call at this position has a `tool` that is not a string.
    ToolNotString(usize),
    /// The call at this position has a `tool` longer than
    /// [`MAX_TOOL_CHARS`] characters.
    ToolTooLong(usize),
    /// The call at this position has an invalid `id`.
    InvalidId(usize),
    /// Two calls share this id (after default ids are given).
    DuplicateId(String),
    /// The call at this position has `args` that is not an object.
    ArgsNotObject(usize),
}

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CutOff => f.write_str("reply was cut off"),
            Self::TooLong => f.write_str("the reply is longer than 1 MiB"),
            Self::MultipleBlocks => {
                f.write_str("the reply has more than one call block; put all calls in one block")
            }
            Self::NotClosed => f.write_str("the code block is never closed"),
            Self::InATag => f.write_str(
                "it stands in a <galamay> tag; write it as a fenced code block with the language galamay instead, starting with three backquotes",
            ),
            Self::EmptyBlock => f.write_str("the block is empty"),
            Self::InvalidJson(detail) => write!(f, "the block is not valid JSON ({detail})"),
            Self::NotAnObject => f.write_str("the block must hold one JSON object"),
            Self::BothCallsAndTool => {
                f.write_str("the object has both \"calls\" and \"tool\"; use only one")
            }
            Self::NeitherCallsNorTool => {
                f.write_str("the object has neither \"calls\" nor \"tool\"")
            }
            Self::CallsNotArray => f.write_str("\"calls\" must be an array"),
            Self::NoCalls => f.write_str("\"calls\" is empty"),
            Self::TooManyCalls(n) => {
                write!(
                    f,
                    "\"calls\" has {n} entries; at most {MAX_CALLS} are allowed"
                )
            }
            Self::CallNotObject(i) => write!(f, "call {i} is not an object"),
            Self::MissingTool(i) => write!(f, "call {i} has no \"tool\""),
            Self::ToolNotString(i) => write!(f, "\"tool\" of call {i} is not a string"),
            Self::ToolTooLong(i) => write!(
                f,
                "\"tool\" of call {i} is longer than {MAX_TOOL_CHARS} characters"
            ),
            Self::InvalidId(i) => write!(
                f,
                "\"id\" of call {i} must be 1 to 32 characters from A-Z a-z 0-9 _ -"
            ),
            Self::DuplicateId(id) => write!(
                f,
                "two calls share the id \"{id}\" (a call without an id gets c and its position)"
            ),
            Self::ArgsNotObject(i) => write!(f, "\"args\" of call {i} is not an object"),
        }
    }
}

/// The result of reading one reply (section 4).
#[derive(Debug, Clone, PartialEq)]
pub enum ParseOutcome {
    /// One valid call block. Run these calls.
    Calls(CallBatch),
    /// Ordinary prose. Nothing to run.
    None,
    /// The AI tried to call a tool but the block cannot be used. Nothing
    /// runs; the AI gets the format-error message of section 5.
    Malformed(Malformed),
}

/// Reads one AI reply (section 4).
///
/// `text` is the reply as markdown and `complete` the flag of the same name
/// from `assistant_done`.
///
/// - With `complete: false` the result is never calls: it is malformed with
///   [`Malformed::CutOff`] if the reply contains the start of a call block,
///   otherwise none. "Start of a call block" means: a fence tagged
///   `galamay`, closed or not; a call block of the other forms; a `json` or
///   untagged fence left open whose content starts with `{` and mentions
///   `calls` or `tool`; or a reply that, trimmed, starts with `{` and
///   mentions `calls` or `tool`.
/// - Input longer than [`MAX_REPLY_BYTES`] is handled as that constant
///   describes.
/// - A request in a `<galamay>` tag outside every code block is malformed
///   with [`Malformed::InATag`] when the reply has no call block.
///
/// Never panics, for any input.
pub fn parse_reply(text: &str, complete: bool) -> ParseOutcome {
    if text.len() > MAX_REPLY_BYTES {
        let blocks = scan_blocks(text);
        return if looks_like_call_start(text, &blocks, true) {
            ParseOutcome::Malformed(if complete {
                Malformed::TooLong
            } else {
                Malformed::CutOff
            })
        } else {
            ParseOutcome::None
        };
    }

    let blocks = scan_blocks(text);
    let mut candidates = find_candidates(text, &blocks);

    if !complete {
        return if !candidates.is_empty() || looks_like_call_start(text, &blocks, false) {
            ParseOutcome::Malformed(Malformed::CutOff)
        } else {
            ParseOutcome::None
        };
    }

    match (candidates.pop(), candidates.is_empty()) {
        (None, _) if in_a_tag(text, &blocks) => ParseOutcome::Malformed(Malformed::InATag),
        (None, _) => ParseOutcome::None,
        (Some(candidate), true) => match read_candidate(candidate) {
            Ok(batch) => ParseOutcome::Calls(batch),
            Err(reason) => ParseOutcome::Malformed(reason),
        },
        (Some(_), false) => ParseOutcome::Malformed(Malformed::MultipleBlocks),
    }
}

/// Formats calls as one `galamay` block, the form the instruction block asks
/// the AI to use (section 4). [`parse_reply`] reads the result back to the
/// same calls.
pub fn call_block(calls: &[Call]) -> String {
    let list: Vec<Value> = calls.iter().map(Call::to_value).collect();
    let mut obj = Map::new();
    obj.insert("calls".into(), Value::Array(list));
    // `Value`'s `Display` writes compact JSON with every control character
    // escaped, so the content is one line and cannot close the fence.
    format!("```galamay\n{}\n```", Value::Object(obj))
}

// ---------------------------------------------------------------------------
// Fence scanner

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    Galamay,
    Json,
    Untagged,
    Other,
}

#[derive(Debug)]
struct Block<'a> {
    tag: Tag,
    /// Indentation of the opening fence; removed from content lines.
    indent: usize,
    /// Content lines as in the input, line endings included.
    raw_content: &'a str,
    closed: bool,
    /// Opening fence to closing fence, as in the input.
    source: &'a str,
}

struct Fence {
    ch: u8,
    len: usize,
    indent: usize,
}

/// Returns the end of the line starting at `start` (without its line ending)
/// and the start of the next line. Line endings are `\n`, `\r\n` and `\r`.
fn line_bounds(text: &str, start: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        match b {
            b'\n' => return (i, i + 1),
            b'\r' => {
                let next = if bytes.get(i + 1) == Some(&b'\n') {
                    i + 2
                } else {
                    i + 1
                };
                return (i, next);
            }
            _ => i += 1,
        }
    }
    (bytes.len(), bytes.len())
}

fn leading_spaces(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|&&b| b == b' ').count()
}

fn parse_open_fence(line: &str) -> Option<(Fence, &str)> {
    let bytes = line.as_bytes();
    let indent = leading_spaces(bytes);
    if indent > 3 {
        return None;
    }
    let ch = *bytes.get(indent)?;
    if ch != b'`' && ch != b'~' {
        return None;
    }
    let len = bytes.iter().skip(indent).take_while(|&&b| b == ch).count();
    if len < 3 {
        return None;
    }
    // `indent + len` follows ASCII bytes, so it is a char boundary.
    let info = line.get(indent + len..).unwrap_or_default();
    let info = info.trim_matches([' ', '\t']);
    if ch == b'`' && info.contains('`') {
        return None;
    }
    Some((Fence { ch, len, indent }, info))
}

fn is_closing_fence(line: &str, fence: &Fence) -> bool {
    let bytes = line.as_bytes();
    let indent = leading_spaces(bytes);
    if indent > 3 {
        return false;
    }
    let rest = bytes.get(indent..).unwrap_or_default();
    let len = rest.iter().take_while(|&&b| b == fence.ch).count();
    len >= fence.len && rest.iter().skip(len).all(|&b| b == b' ' || b == b'\t')
}

fn tag_of(info: &str) -> Tag {
    let word = info.split([' ', '\t']).next().unwrap_or("");
    if word.is_empty() {
        Tag::Untagged
    } else if word.eq_ignore_ascii_case("galamay") {
        Tag::Galamay
    } else if word.eq_ignore_ascii_case("json") {
        Tag::Json
    } else {
        Tag::Other
    }
}

fn scan_blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    // (fence, tag, start of the opening line, start of the content)
    let mut open: Option<(Fence, Tag, usize, usize)> = None;
    let mut pos = 0;
    while pos < text.len() {
        let (end, next) = line_bounds(text, pos);
        let line = text.get(pos..end).unwrap_or("");
        match open.take() {
            None => {
                if let Some((fence, info)) = parse_open_fence(line) {
                    open = Some((fence, tag_of(info), pos, next));
                }
            }
            Some((fence, tag, start, content_start)) => {
                if is_closing_fence(line, &fence) {
                    blocks.push(Block {
                        tag,
                        indent: fence.indent,
                        raw_content: text.get(content_start..pos).unwrap_or(""),
                        closed: true,
                        source: text.get(start..end).unwrap_or(""),
                    });
                } else {
                    open = Some((fence, tag, start, content_start));
                }
            }
        }
        pos = next;
    }
    if let Some((fence, tag, start, content_start)) = open {
        blocks.push(Block {
            tag,
            indent: fence.indent,
            raw_content: text.get(content_start..).unwrap_or(""),
            closed: false,
            source: text.get(start..).unwrap_or(""),
        });
    }
    blocks
}

/// The content of a block as CommonMark renders it: up to `indent` leading
/// spaces removed from each line, lines joined with `\n`.
fn block_content(block: &Block<'_>) -> String {
    let raw = block.raw_content;
    let mut out = String::with_capacity(raw.len());
    let mut pos = 0;
    let mut first = true;
    while pos < raw.len() {
        let (end, next) = line_bounds(raw, pos);
        if !first {
            out.push('\n');
        }
        first = false;
        let line = raw.get(pos..end).unwrap_or("");
        let strip = leading_spaces(line.as_bytes()).min(block.indent);
        out.push_str(line.get(strip..).unwrap_or(""));
        pos = next;
    }
    out
}

fn mentions_call(content: &str) -> bool {
    content.trim_start().starts_with('{') && (content.contains("calls") || content.contains("tool"))
}

/// Whether the reply contains the start of a call block (see
/// [`parse_reply`]). Linear in the input; reads no JSON.
fn looks_like_call_start(text: &str, blocks: &[Block<'_>], include_closed: bool) -> bool {
    let fenced = blocks.iter().any(|b| match b.tag {
        Tag::Galamay => true,
        Tag::Json | Tag::Untagged => (include_closed || !b.closed) && mentions_call(b.raw_content),
        Tag::Other => false,
    });
    fenced || mentions_call(text)
}

/// Whether the prose of the reply, outside every code block, holds a request
/// in a `<galamay>` tag. It is never run: the AI is told the right form.
fn in_a_tag(text: &str, blocks: &[Block<'_>]) -> bool {
    let tagged = |prose: &str| {
        prose
            .split("<galamay")
            .skip(1)
            .any(|after| mentions_call(after.trim_start_matches(['>', '`'])))
    };
    let mut rest = text;
    for block in blocks {
        let (before, after) = rest.split_once(block.source).unwrap_or((rest, ""));
        if tagged(before) {
            return true;
        }
        rest = after;
    }
    tagged(rest)
}

// ---------------------------------------------------------------------------
// Call blocks

struct Candidate<'a> {
    form: BlockForm,
    closed: bool,
    source: &'a str,
    content: Cow<'a, str>,
    /// Already read, for forms 2 and 3 (reading decides whether they count).
    read: Option<Read>,
}

/// Finds call blocks of all three forms. Stops after two: two are already
/// malformed, and stopping keeps the work small for input with many blocks.
fn find_candidates<'a>(text: &'a str, blocks: &[Block<'a>]) -> Vec<Candidate<'a>> {
    let mut found = Vec::new();
    for block in blocks {
        if found.len() >= 2 {
            return found;
        }
        match block.tag {
            Tag::Galamay => found.push(Candidate {
                form: BlockForm::Galamay,
                closed: block.closed,
                source: block.source,
                content: Cow::Owned(block_content(block)),
                read: None,
            }),
            Tag::Json | Tag::Untagged => {
                if !block.raw_content.trim_start().starts_with('{') {
                    continue;
                }
                let content = block_content(block);
                if let Ok(read) = read_json(&content) {
                    if is_call_object(&read.value) {
                        found.push(Candidate {
                            form: BlockForm::JsonFence,
                            closed: block.closed,
                            source: block.source,
                            content: Cow::Owned(content),
                            read: Some(read),
                        });
                    }
                }
            }
            Tag::Other => {}
        }
    }
    if found.len() < 2 {
        let trimmed = text.trim();
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Ok(read) = read_json(trimmed) {
                if is_call_object(&read.value) {
                    found.push(Candidate {
                        form: BlockForm::Unfenced,
                        closed: true,
                        source: trimmed,
                        content: Cow::Borrowed(trimmed),
                        read: Some(read),
                    });
                }
            }
        }
    }
    found
}

/// Section 4, forms 2 and 3: "an object with a `calls` array or a `tool`
/// string".
fn is_call_object(value: &Value) -> bool {
    match value {
        Value::Object(obj) => {
            matches!(obj.get("calls"), Some(Value::Array(_)))
                || matches!(obj.get("tool"), Some(Value::String(_)))
        }
        _ => false,
    }
}

fn read_candidate(candidate: Candidate<'_>) -> Result<CallBatch, Malformed> {
    if !candidate.closed {
        return Err(Malformed::NotClosed);
    }
    let read = match candidate.read {
        Some(read) => read,
        None => {
            if candidate.content.trim().is_empty() {
                return Err(Malformed::EmptyBlock);
            }
            read_json(&candidate.content).map_err(Malformed::InvalidJson)?
        }
    };
    let calls = calls_from_value(read.value)?;
    Ok(CallBatch {
        calls,
        form: candidate.form,
        repaired: read.repaired,
        source: candidate.source.to_owned(),
    })
}

/// Section 4, "After reading, every call is checked".
fn calls_from_value(value: Value) -> Result<Vec<Call>, Malformed> {
    let Value::Object(mut obj) = value else {
        return Err(Malformed::NotAnObject);
    };
    let raw_calls = match (obj.contains_key("calls"), obj.contains_key("tool")) {
        (true, true) => return Err(Malformed::BothCallsAndTool),
        (false, false) => return Err(Malformed::NeitherCallsNorTool),
        (true, false) => match obj.remove("calls") {
            Some(Value::Array(list)) => list,
            _ => return Err(Malformed::CallsNotArray),
        },
        // Shorthand: the object itself is the one call.
        (false, true) => vec![Value::Object(obj)],
    };
    if raw_calls.is_empty() {
        return Err(Malformed::NoCalls);
    }
    if raw_calls.len() > MAX_CALLS {
        return Err(Malformed::TooManyCalls(raw_calls.len()));
    }
    let mut seen = HashSet::with_capacity(raw_calls.len());
    let mut calls = Vec::with_capacity(raw_calls.len());
    for (index, raw) in raw_calls.into_iter().enumerate() {
        let call = call_from_value(index + 1, raw)?;
        if !seen.insert(call.id.clone()) {
            return Err(Malformed::DuplicateId(call.id.0));
        }
        calls.push(call);
    }
    Ok(calls)
}

fn call_from_value(position: usize, raw: Value) -> Result<Call, Malformed> {
    let Value::Object(mut obj) = raw else {
        return Err(Malformed::CallNotObject(position));
    };
    let tool = match obj.remove("tool") {
        None => return Err(Malformed::MissingTool(position)),
        Some(Value::String(tool)) if tool.chars().count() > MAX_TOOL_CHARS => {
            return Err(Malformed::ToolTooLong(position));
        }
        Some(Value::String(tool)) => tool,
        Some(_) => return Err(Malformed::ToolNotString(position)),
    };
    let id = match obj.remove("id") {
        None => CallId::for_position(position),
        Some(Value::String(id)) => CallId::new(id).map_err(|_| Malformed::InvalidId(position))?,
        Some(_) => return Err(Malformed::InvalidId(position)),
    };
    let args = match obj.remove("args") {
        None => Map::new(),
        Some(Value::Object(args)) => args,
        Some(_) => return Err(Malformed::ArgsNotObject(position)),
    };
    Ok(Call { id, tool, args })
}

// ---------------------------------------------------------------------------
// Reading JSON in two layers

#[derive(Debug, Clone, PartialEq)]
struct Read {
    value: Value,
    repaired: bool,
}

/// Section 4, "The content is read in two layers". Returns the value, or a
/// plain-language description of why the content is not JSON.
fn read_json(content: &str) -> Result<Read, String> {
    let strict_error = match strict_json(content) {
        Ok(value) => {
            return Ok(Read {
                value,
                repaired: false,
            });
        }
        Err(e) => e,
    };
    match repair(content) {
        Err(reason) => Err(reason.to_owned()),
        Ok(None) => Err(strict_error.to_string()),
        Ok(Some(fixed)) => match strict_json(&fixed) {
            Ok(value) => Ok(Read {
                value,
                repaired: true,
            }),
            // Positions would point into the repaired text, not the AI's.
            Err(e) => Err(without_position(&e)),
        },
    }
}

fn without_position(error: &serde_json::Error) -> String {
    let text = error.to_string();
    text.rfind(" at line ")
        .and_then(|at| text.get(..at))
        .unwrap_or(&text)
        .to_owned()
}

/// Strict JSON (RFC 8259) that also rejects an object with a repeated key.
/// The reader's depth limit (128) bounds recursion.
fn strict_json(text: &str) -> Result<Value, serde_json::Error> {
    let mut de = serde_json::Deserializer::from_str(text);
    let value = UniqueKeys.deserialize(&mut de)?;
    de.end()?;
    Ok(value)
}

struct UniqueKeys;

impl<'de> DeserializeSeed<'de> for UniqueKeys {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(UniqueKeysVisitor)
    }
}

struct UniqueKeysVisitor;

impl<'de> Visitor<'de> for UniqueKeysVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> {
        Ok(Value::from(v))
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
        Ok(Value::from(v))
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Value, E> {
        Number::from_f64(v)
            .map(Value::Number)
            .ok_or_else(|| E::custom("a number is out of range"))
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut list = Vec::new();
        while let Some(item) = seq.next_element_seed(UniqueKeys)? {
            list.push(item);
        }
        Ok(Value::Array(list))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut obj = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if obj.contains_key(&key) {
                return Err(de::Error::custom(format!(
                    "the key {} appears twice in one object",
                    snippet(&key)
                )));
            }
            let value = map.next_value_seed(UniqueKeys)?;
            obj.insert(key, value);
        }
        Ok(Value::Object(obj))
    }
}

/// A short, quoted, single-line rendering of text from the reply, for use in
/// a reason.
fn snippet(text: &str) -> String {
    const MAX: usize = 40;
    let mut cut: String = text.chars().take(MAX).collect();
    if text.chars().nth(MAX).is_some() {
        cut.push('…');
    }
    Value::String(cut).to_string()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quote {
    /// `"`
    Straight,
    /// `“` or `”`
    Double,
    /// `‘` or `’`
    Single,
}

const STRAIGHT_QUOTE_IN_TYPOGRAPHIC_STRING: &str =
    "a straight quote \" appears inside a string that starts with a typographic quote";

fn is_typographic_double(c: char) -> bool {
    c == '\u{201C}' || c == '\u{201D}'
}

fn is_typographic_single(c: char) -> bool {
    c == '\u{2018}' || c == '\u{2019}'
}

/// The second reading layer of section 4: applies exactly these repairs and
/// no others, in one left-to-right pass that tracks whether it is inside a
/// string:
///
/// 1. A typographic quote (`“ ” ‘ ’`) outside a string opens a string and
///    becomes `"`. That string is closed by the next typographic quote of the
///    same pair (`“`/`”` or `‘`/`’`), which also becomes `"`. Smart-quote
///    renderers do not always pick the right direction, so either quote of a
///    pair opens and closes. Inside a string opened by `"`, typographic quotes
///    are data and stay as they are, exactly as strict JSON reads them. A
///    straight `"` inside a string opened by a typographic quote is
///    ambiguous: escaping it would be a repair beyond the list, and keeping
///    it would let the string end where a reader of the original text sees
///    data (`“a", "tool": "x”` would become a `tool` key). The repair fails
///    instead.
/// 2. A comma outside a string that follows a value and is followed, after
///    JSON whitespace, by `]` or `}` is dropped. A comma after `[`, `{`, `,`
///    or `:` is not trailing and stays, so the strict reader rejects it.
/// 3. A raw line break inside a string becomes `\n` (`\r\n` and a lone `\r`
///    count as one line break); a raw tab becomes `\t`.
/// 4. A backslash inside a string that does not start a valid JSON escape
///    (`\" \\ \/ \b \f \n \r \t \uXXXX`) becomes `\\`. A valid escape stays
///    as it is, which is why `C:\new` reads as a line break (section 4).
///
/// Returns `Ok(None)` when nothing needed repairing, so the caller can
/// report the strict error.
fn repair(input: &str) -> Result<Option<String>, &'static str> {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len() + input.len() / 8 + 8);
    let mut changed = false;
    let mut in_string: Option<Quote> = None;
    // Last character outside strings that is not whitespace.
    let mut last_significant: Option<char> = None;
    let mut i = 0;
    while let Some(c) = input.get(i..).and_then(|rest| rest.chars().next()) {
        let width = c.len_utf8();
        match in_string {
            None => match c {
                '"' => {
                    out.push('"');
                    in_string = Some(Quote::Straight);
                }
                c if is_typographic_double(c) => {
                    out.push('"');
                    in_string = Some(Quote::Double);
                    changed = true;
                }
                c if is_typographic_single(c) => {
                    out.push('"');
                    in_string = Some(Quote::Single);
                    changed = true;
                }
                ',' => {
                    let rest = input.get(i + 1..).unwrap_or("");
                    let after = rest.trim_start_matches([' ', '\t', '\n', '\r']);
                    let before_close = after.starts_with([']', '}']);
                    let after_value =
                        !matches!(last_significant, None | Some('[' | '{' | ',' | ':'));
                    if before_close && after_value {
                        changed = true;
                    } else {
                        out.push(',');
                        last_significant = Some(',');
                    }
                }
                _ => {
                    out.push(c);
                    if !matches!(c, ' ' | '\t' | '\n' | '\r') {
                        last_significant = Some(c);
                    }
                }
            },
            Some(quote) => match c {
                '\\' => {
                    let next = input.get(i + 1..).and_then(|rest| rest.chars().next());
                    match next {
                        Some(e @ ('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't')) => {
                            out.push('\\');
                            out.push(e);
                            i += 2;
                            continue;
                        }
                        Some('u')
                            if bytes
                                .get(i + 2..i + 6)
                                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) =>
                        {
                            // Six ASCII bytes: `\`, `u` and four hex digits.
                            out.push_str(input.get(i..i + 6).unwrap_or(""));
                            i += 6;
                            continue;
                        }
                        _ => {
                            out.push_str("\\\\");
                            changed = true;
                        }
                    }
                }
                '\n' => {
                    out.push_str("\\n");
                    changed = true;
                }
                '\r' => {
                    out.push_str("\\n");
                    changed = true;
                    if bytes.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                '\t' => {
                    out.push_str("\\t");
                    changed = true;
                }
                '"' => {
                    if quote != Quote::Straight {
                        return Err(STRAIGHT_QUOTE_IN_TYPOGRAPHIC_STRING);
                    }
                    out.push('"');
                    in_string = None;
                    last_significant = Some('"');
                }
                c if quote == Quote::Double && is_typographic_double(c) => {
                    out.push('"');
                    in_string = None;
                    last_significant = Some('"');
                }
                c if quote == Quote::Single && is_typographic_single(c) => {
                    out.push('"');
                    in_string = None;
                    last_significant = Some('"');
                }
                _ => out.push(c),
            },
        }
        i += width;
    }
    Ok(changed.then_some(out))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn calls(text: &str) -> Vec<Call> {
        match parse_reply(text, true) {
            ParseOutcome::Calls(batch) => batch.calls,
            other => panic!("expected calls, got {other:?} for {text:?}"),
        }
    }

    fn malformed(text: &str) -> Malformed {
        match parse_reply(text, true) {
            ParseOutcome::Malformed(m) => m,
            other => panic!("expected malformed, got {other:?} for {text:?}"),
        }
    }

    fn none(text: &str) {
        assert_eq!(parse_reply(text, true), ParseOutcome::None, "{text:?}");
    }

    fn fenced(tag: &str, body: &str) -> String {
        format!("Here you go.\n\n```{tag}\n{body}\n```\n")
    }

    // --- Detection order and forms

    #[test]
    fn form1_galamay_fence_is_a_call_block() {
        let c = calls(&fenced(
            "galamay",
            r#"{"calls":[{"id":"a","tool":"fs.list","args":{"path":"C:/x"}}]}"#,
        ));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].id.as_str(), "a");
        assert_eq!(c[0].tool, "fs.list");
        assert_eq!(Value::Object(c[0].args.clone()), json!({"path":"C:/x"}));
    }

    #[test]
    fn form1_tag_is_matched_without_regard_to_case() {
        for tag in ["GALAMAY", "Galamay", "gAlAmAy"] {
            assert_eq!(
                calls(&fenced(tag, r#"{"tool":"fs.list"}"#)).len(),
                1,
                "{tag}"
            );
        }
    }

    #[test]
    fn form1_tag_is_the_first_word_of_the_info_string() {
        assert_eq!(
            calls(&fenced(" galamay extra words", r#"{"tool":"fs.list"}"#)).len(),
            1
        );
        none(&fenced("galamay-call", r#"{"x":1}"#));
    }

    #[test]
    fn form1_galamay_block_with_non_call_content_is_malformed() {
        assert!(matches!(
            malformed(&fenced("galamay", "list my files please")),
            Malformed::InvalidJson(_)
        ));
        assert_eq!(
            malformed(&fenced("galamay", r#"{"x":1}"#)),
            Malformed::NeitherCallsNorTool
        );
        assert_eq!(
            malformed(&fenced("galamay", "[1,2]")),
            Malformed::NotAnObject
        );
        assert_eq!(malformed(&fenced("galamay", "   ")), Malformed::EmptyBlock);
    }

    #[test]
    fn form2_json_or_untagged_fence_with_calls_or_tool_is_a_call_block() {
        assert_eq!(
            calls(&fenced(
                "json",
                r#"{"tool":"fs.stat","args":{"path":"C:/a"}}"#
            ))
            .len(),
            1
        );
        assert_eq!(
            calls(&fenced("", r#"{"calls":[{"tool":"fs.stat"}]}"#)).len(),
            1
        );
        assert_eq!(calls(&fenced("JSON", r#"{"tool":"fs.stat"}"#)).len(), 1);
    }

    #[test]
    fn form2_json_fence_without_calls_array_or_tool_string_is_prose() {
        none(&fenced("json", r#"{"name":"galamay","version":1}"#));
        none(&fenced("json", r#"{"calls":5}"#));
        none(&fenced("json", r#"{"tool":5}"#));
        none(&fenced("", "plain text"));
        none(&fenced("json", "[1,2,3]"));
    }

    #[test]
    fn form2_other_language_is_never_a_call_block() {
        none(&fenced("python", r#"{"tool":"fs.list"}"#));
        none(&fenced("js", r#"{"calls":[{"tool":"fs.list"}]}"#));
    }

    #[test]
    fn form3_whole_reply_object_is_a_call_block() {
        let c = calls("  \n{\"tool\":\"fs.list\",\"args\":{\"path\":\"C:/x\"}}\n ");
        assert_eq!(c[0].tool, "fs.list");
        let batch = match parse_reply(r#"{"calls":[{"tool":"fs.read"}]}"#, true) {
            ParseOutcome::Calls(b) => b,
            other => panic!("{other:?}"),
        };
        assert_eq!(batch.form, BlockForm::Unfenced);
    }

    #[test]
    fn form3_object_inside_prose_is_not_a_call_block() {
        none(r#"I would send {"tool":"fs.list"} if you want."#);
        none("{\"tool\":\"fs.list\"} and then more prose");
        none("{\"tool\":\"fs.list\"}\n{\"tool\":\"fs.stat\"}");
    }

    #[test]
    fn shorthand_single_object_is_one_call() {
        let c = calls(&fenced(
            "galamay",
            r#"{"tool":"fs.list","args":{"path":"C:/x"}}"#,
        ));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].id.as_str(), "c1");
    }

    #[test]
    fn shorthand_may_carry_an_id() {
        let c = calls(&fenced("galamay", r#"{"id":"only","tool":"fs.list"}"#));
        assert_eq!(c[0].id.as_str(), "only");
    }

    #[test]
    fn object_with_both_calls_and_tool_is_malformed() {
        assert_eq!(
            malformed(&fenced(
                "galamay",
                r#"{"calls":[{"tool":"fs.list"}],"tool":"fs.delete"}"#
            )),
            Malformed::BothCallsAndTool
        );
        assert_eq!(
            malformed(&fenced(
                "json",
                r#"{"calls":[{"tool":"fs.list"}],"tool":"fs.delete"}"#
            )),
            Malformed::BothCallsAndTool
        );
    }

    // --- More than one block

    #[test]
    fn more_than_one_galamay_block_is_malformed() {
        let text = format!(
            "{}{}",
            fenced("galamay", r#"{"tool":"fs.list"}"#),
            fenced("galamay", r#"{"tool":"fs.stat"}"#)
        );
        assert_eq!(malformed(&text), Malformed::MultipleBlocks);
    }

    #[test]
    fn galamay_block_plus_json_call_block_is_malformed() {
        let text = format!(
            "{}{}",
            fenced("galamay", r#"{"tool":"fs.list"}"#),
            fenced("json", r#"{"tool":"fs.delete"}"#)
        );
        assert_eq!(malformed(&text), Malformed::MultipleBlocks);
    }

    #[test]
    fn galamay_block_plus_unrelated_code_is_fine() {
        let text = format!(
            "{}{}",
            fenced("galamay", r#"{"tool":"fs.list"}"#),
            fenced("json", r#"{"name":"x"}"#)
        );
        assert_eq!(calls(&text).len(), 1);
    }

    #[test]
    fn unfenced_object_containing_a_call_block_in_a_string_is_malformed() {
        // The AI writes an unfenced call whose content holds an example block.
        let text = "{\"tool\":\"fs.write\",\"args\":{\"path\":\"C:/notes.md\",\"content\":\"Example:\n```galamay\n{\\\"tool\\\":\\\"fs.delete\\\",\\\"args\\\":{\\\"path\\\":\\\"C:/x\\\"}}\n```\n\"}}";
        assert_eq!(malformed(text), Malformed::MultipleBlocks);
    }

    // --- A tag in place of a fence

    #[test]
    fn a_request_in_a_tag_is_told_and_never_run() {
        let call = r#"{"calls":[{"id":"c1","tool":"tools.list","args":{"server":"x"}}]}"#;
        // As DeepSeek wrote them on 2026-12-25, plain and as inline code.
        for text in [
            format!("<galamay> {call} </galamay>"),
            format!("<galamay\n{call}\n</galamay>"),
            format!("I'll look.\n\n`<galamay>` {call} `</galamay>`"),
            format!("```text\nfirst\n```\n<galamay>{call}</galamay>"),
            format!("<galamay>{call}</galamay>\n\n```text\nafter\n```"),
        ] {
            assert_eq!(malformed(&text), Malformed::InATag, "{text}");
        }
        // Words about the tag, and an example in a code block of another language.
        none("Write <galamay> and then your request, or {\"calls\"} for short.");
        none(&format!("```html\n<galamay>{call}</galamay>\n```"));
        // A real block beside it is the request.
        assert_eq!(
            calls(&format!("<galamay>\n\n```galamay\n{call}\n```\n")).len(),
            1
        );
    }

    // --- Fences

    #[test]
    fn unclosed_galamay_fence_is_malformed() {
        assert_eq!(
            malformed("```galamay\n{\"tool\":\"fs.list\"}\n"),
            Malformed::NotClosed
        );
    }

    #[test]
    fn fence_closes_only_with_same_character_and_enough_length() {
        // ```` opened, ``` inside is content, ```` closes.
        let text =
            "````galamay\n{\"tool\":\"fs.write\",\"args\":{\"content\":\"a\n```\nb\"}}\n````";
        let c = calls(text);
        assert_eq!(c[0].args["content"], json!("a\n```\nb"));
        let tilde = "~~~galamay\n{\"tool\":\"fs.list\"}\n~~~";
        assert_eq!(calls(tilde).len(), 1);
        let mixed = "~~~galamay\n{\"tool\":\"fs.list\"}\n```\n";
        assert_eq!(malformed(mixed), Malformed::NotClosed);
    }

    #[test]
    fn fence_inside_another_fence_is_content() {
        let text = "Here is how a call looks:\n\n````markdown\n```galamay\n{\"tool\":\"fs.delete\",\"args\":{\"path\":\"C:/x\"}}\n```\n````\n";
        none(text);
    }

    #[test]
    fn fence_indented_four_spaces_is_not_a_fence() {
        none("Example:\n\n    ```galamay\n    {\"tool\":\"fs.delete\"}\n    ```\n");
    }

    #[test]
    fn fence_indented_up_to_three_spaces_is_a_fence_and_indent_is_stripped() {
        let text = "1. Listing:\n   ```galamay\n   {\"tool\":\"fs.write\",\"args\":{\"content\":\"a\n   b\"}}\n   ```\n";
        let c = calls(text);
        assert_eq!(c[0].args["content"], json!("a\nb"));
    }

    #[test]
    fn backtick_info_string_with_backtick_is_not_a_fence() {
        none("```galamay``` is the tag to use.\n");
    }

    #[test]
    fn inline_mention_of_the_tag_is_not_a_block() {
        none("Send one ```galamay block with valid JSON, as you asked.");
    }

    #[test]
    fn closing_fence_may_have_trailing_spaces_but_no_text() {
        assert_eq!(
            calls("```galamay\n{\"tool\":\"fs.list\"}\n```   \n").len(),
            1
        );
        assert_eq!(
            malformed("```galamay\n{\"tool\":\"fs.list\"}\n``` x\n"),
            Malformed::NotClosed
        );
    }

    #[test]
    fn source_is_the_block_as_written() {
        let text = "Text\r\n```galamay\r\n{\"tool\":\"fs.list\"}\r\n```\r\nafter";
        match parse_reply(text, true) {
            ParseOutcome::Calls(b) => {
                assert_eq!(b.source, "```galamay\r\n{\"tool\":\"fs.list\"}\r\n```")
            }
            other => panic!("{other:?}"),
        }
    }

    // --- Reading layers

    #[test]
    fn layer1_strict_json_is_not_repaired() {
        match parse_reply(&fenced("galamay", r#"{"tool":"fs.list"}"#), true) {
            ParseOutcome::Calls(b) => assert!(!b.repaired),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn layer2_typographic_double_quotes_become_straight() {
        let c = calls(&fenced(
            "galamay",
            "{“tool”: “fs.list”, “args”: {“path”: “C:/x”}}",
        ));
        assert_eq!(c[0].tool, "fs.list");
        assert_eq!(c[0].args["path"], json!("C:/x"));
    }

    #[test]
    fn layer2_typographic_single_quotes_become_straight() {
        let c = calls(&fenced("galamay", "{‘tool’: ‘fs.list’}"));
        assert_eq!(c[0].tool, "fs.list");
    }

    #[test]
    fn layer2_typographic_quotes_in_either_direction_delimit() {
        let c = calls(&fenced("galamay", "{“tool”:”fs.list”}"));
        assert_eq!(c[0].tool, "fs.list");
    }

    #[test]
    fn layer2_typographic_quotes_inside_straight_strings_are_data() {
        // Strict fails because of the trailing comma; the curly quotes inside
        // the straight string must stay data.
        let c = calls(&fenced(
            "galamay",
            r#"{"tool":"fs.write","args":{"content":"He said “hi”, ‘ok’",},}"#,
        ));
        assert_eq!(c[0].args["content"], json!("He said “hi”, ‘ok’"));
    }

    #[test]
    fn layer2_apostrophe_inside_double_typographic_string_is_data() {
        let c = calls(&fenced(
            "galamay",
            "{“tool”: “fs.write”, “args”: {“content”: “Don’t”}}",
        ));
        assert_eq!(c[0].args["content"], json!("Don’t"));
    }

    #[test]
    fn layer2_straight_quote_inside_typographic_string_is_not_reinterpreted() {
        // Read as typographic strings, "x" holds `a", "tool": "fs.delete`.
        // Turning the typographic quotes straight would instead make a second
        // `tool` key. The repair refuses.
        let m = malformed(&fenced("galamay", "{“x”: “a\", \"tool\": \"fs.delete”}"));
        assert!(
            matches!(m, Malformed::InvalidJson(ref d) if d.contains("straight quote")),
            "{m:?}"
        );
    }

    #[test]
    fn layer2_trailing_commas_are_dropped() {
        let c = calls(&fenced(
            "galamay",
            "{\"calls\":[{\"tool\":\"fs.list\",\"args\":{\"path\":\"C:/x\",},},\n],}",
        ));
        assert_eq!(c.len(), 1);
    }

    #[test]
    fn layer2_comma_that_is_not_trailing_is_not_dropped() {
        assert!(matches!(
            malformed(&fenced("galamay", r#"{"calls":[,{"tool":"fs.list"}]}"#)),
            Malformed::InvalidJson(_)
        ));
        assert!(matches!(
            malformed(&fenced("galamay", r#"{"calls":[{"tool":"fs.list"},,]}"#)),
            Malformed::InvalidJson(_)
        ));
        assert!(matches!(
            malformed(&fenced("galamay", r#"{"tool":"fs.list","args":{"a":,}}"#)),
            Malformed::InvalidJson(_)
        ));
        assert!(matches!(
            malformed(&fenced("galamay", r#"{,"tool":"fs.list"}"#)),
            Malformed::InvalidJson(_)
        ));
    }

    #[test]
    fn layer2_commas_inside_strings_are_kept() {
        let c = calls(&fenced(
            "galamay",
            "{\"tool\":\"fs.write\",\"args\":{\"content\":\"a,]\nb,}\"}}",
        ));
        assert_eq!(c[0].args["content"], json!("a,]\nb,}"));
    }

    #[test]
    fn layer2_raw_line_breaks_and_tabs_in_strings_are_escaped() {
        let c = calls(&fenced(
            "galamay",
            "{\"tool\":\"fs.write\",\"args\":{\"content\":\"line 1\n\tline 2\"}}",
        ));
        assert_eq!(c[0].args["content"], json!("line 1\n\tline 2"));
    }

    #[test]
    fn layer2_crlf_inside_a_string_is_one_line_break() {
        let c = calls("{\"tool\":\"fs.write\",\"args\":{\"content\":\"a\r\nb\rc\"}}");
        assert_eq!(c[0].args["content"], json!("a\nb\nc"));
    }

    #[test]
    fn layer2_invalid_backslash_escapes_are_doubled() {
        let c = calls(&fenced(
            "galamay",
            r#"{"tool":"fs.list","args":{"path":"C:\Users\me\Downloads"}}"#,
        ));
        assert_eq!(c[0].args["path"], json!(r"C:\Users\me\Downloads"));
    }

    #[test]
    fn layer2_valid_escapes_are_kept_even_in_paths() {
        // Section 4: `C:\new` contains the valid escape `\n`.
        let c = calls(&fenced(
            "galamay",
            r#"{"tool":"fs.list","args":{"path":"C:\new\Users"}}"#,
        ));
        assert_eq!(c[0].args["path"], json!("C:\new\\Users"));
    }

    #[test]
    fn layer2_short_unicode_escape_is_an_invalid_escape() {
        let c = calls(&fenced(
            "galamay",
            r#"{"tool":"fs.list","args":{"path":"C:\u12\x"}}"#,
        ));
        assert_eq!(c[0].args["path"], json!(r"C:\u12\x"));
    }

    #[test]
    fn layer2_backslash_before_typographic_closing_quote_does_not_escape_it() {
        let c = calls(&fenced(
            "galamay",
            "{“tool”: “fs.list”, “args”: {“path”: “C:\\dir\\”}}",
        ));
        assert_eq!(c[0].args["path"], json!("C:\\dir\\"));
    }

    #[test]
    fn layer2_no_other_repairs() {
        // Single straight quotes, comments, unquoted keys, missing commas and
        // missing braces are not repaired.
        for body in [
            "{'tool':'fs.list'}",
            "{\"tool\":\"fs.list\"} // list",
            "{tool:\"fs.list\"}",
            "{\"tool\":\"fs.list\" \"args\":{}}",
            "{\"tool\":\"fs.list\"",
            "{\"tool\":\"fs.list\",\"args\":{\"n\":NaN}}",
            "{\"tool\":\"fs.list\",\"args\":{\"n\":01}}",
        ] {
            assert!(
                matches!(
                    malformed(&fenced("galamay", body)),
                    Malformed::InvalidJson(_)
                ),
                "{body}"
            );
        }
    }

    #[test]
    fn duplicate_keys_are_malformed() {
        let m = malformed(&fenced(
            "galamay",
            r#"{"tool":"fs.list","args":{"path":"C:/a"},"tool":"fs.delete"}"#,
        ));
        assert!(
            matches!(m, Malformed::InvalidJson(ref d) if d.contains("twice")),
            "{m:?}"
        );
        let m = malformed(&fenced(
            "galamay",
            r#"{"tool":"fs.move","args":{"from":"C:/a","to":"C:/b","to":"C:/c"}}"#,
        ));
        assert!(
            matches!(m, Malformed::InvalidJson(ref d) if d.contains("\"to\"")),
            "{m:?}"
        );
    }

    #[test]
    fn duplicate_keys_written_with_escapes_are_still_duplicates() {
        let m = malformed(&fenced(
            "galamay",
            r#"{"tool":"fs.list","t\u006fol":"fs.delete"}"#,
        ));
        assert!(matches!(m, Malformed::InvalidJson(_)));
    }

    // --- Per-call checks

    #[test]
    fn calls_not_an_array_is_malformed() {
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":{"tool":"fs.list"}}"#)),
            Malformed::CallsNotArray
        );
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":null}"#)),
            Malformed::CallsNotArray
        );
    }

    #[test]
    fn empty_calls_is_malformed() {
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":[]}"#)),
            Malformed::NoCalls
        );
    }

    #[test]
    fn fifty_calls_are_allowed_and_fifty_one_are_malformed() {
        let make = |n: usize| {
            let list: Vec<String> = (0..n).map(|_| r#"{"tool":"fs.stat"}"#.to_owned()).collect();
            fenced("galamay", &format!("{{\"calls\":[{}]}}", list.join(",")))
        };
        assert_eq!(calls(&make(50)).len(), 50);
        assert_eq!(malformed(&make(51)), Malformed::TooManyCalls(51));
    }

    #[test]
    fn a_tool_name_of_64_characters_is_read_and_65_are_malformed() {
        // Counted in characters, not bytes: 4-byte characters count once.
        let make = |name: String| {
            fenced(
                "galamay",
                &format!(
                    r#"{{"calls":[{{"tool":"fs.stat"}},{{"tool":{}}}]}}"#,
                    Value::String(name)
                ),
            )
        };
        let fits = "\u{1D11E}".repeat(MAX_TOOL_CHARS);
        assert_eq!(calls(&make(fits.clone()))[1].tool, fits);
        assert_eq!(
            malformed(&make("a".repeat(MAX_TOOL_CHARS + 1))),
            Malformed::ToolTooLong(2)
        );
        assert_eq!(
            Malformed::ToolTooLong(2).to_string(),
            "\"tool\" of call 2 is longer than 64 characters"
        );
        // The shorthand form is checked the same way.
        let one = format!(r#"{{"tool":"{}"}}"#, "b".repeat(65));
        assert_eq!(
            malformed(&fenced("galamay", &one)),
            Malformed::ToolTooLong(1)
        );
    }

    #[test]
    fn call_not_an_object_is_malformed() {
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":[{"tool":"a"},"fs.list"]}"#)),
            Malformed::CallNotObject(2)
        );
    }

    #[test]
    fn missing_or_non_string_tool_is_malformed() {
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":[{"args":{}}]}"#)),
            Malformed::MissingTool(1)
        );
        assert_eq!(
            malformed(&fenced("galamay", r#"{"calls":[{"tool":["fs.list"]}]}"#)),
            Malformed::ToolNotString(1)
        );
        assert_eq!(
            malformed(&fenced("galamay", r#"{"tool":null}"#)),
            Malformed::ToolNotString(1)
        );
    }

    #[test]
    fn invalid_id_is_malformed() {
        let too_long = format!("\"{}\"", "a".repeat(33));
        for id in [
            r#""""#,
            r#""has space""#,
            r#""a.b""#,
            r#""ü""#,
            "5",
            "null",
            too_long.as_str(),
        ] {
            let body = format!(r#"{{"calls":[{{"id":{id},"tool":"fs.list"}}]}}"#);
            assert_eq!(
                malformed(&fenced("galamay", &body)),
                Malformed::InvalidId(1),
                "{id}"
            );
        }
        let max = "a".repeat(32);
        assert_eq!(
            calls(&fenced(
                "galamay",
                &format!(r#"{{"id":"{max}","tool":"x"}}"#)
            ))[0]
                .id
                .as_str(),
            max
        );
        assert_eq!(
            calls(&fenced("galamay", r#"{"id":"A-z_09","tool":"x"}"#))[0]
                .id
                .as_str(),
            "A-z_09"
        );
    }

    #[test]
    fn duplicate_ids_are_malformed() {
        assert_eq!(
            malformed(&fenced(
                "galamay",
                r#"{"calls":[{"id":"a","tool":"x"},{"id":"a","tool":"y"}]}"#
            )),
            Malformed::DuplicateId("a".into())
        );
    }

    #[test]
    fn default_ids_are_c_and_position() {
        let c = calls(&fenced(
            "galamay",
            r#"{"calls":[{"tool":"x"},{"id":"mine","tool":"y"},{"tool":"z"}]}"#,
        ));
        let ids: Vec<&str> = c.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c1", "mine", "c3"]);
    }

    #[test]
    fn default_id_colliding_with_a_given_id_is_malformed() {
        assert_eq!(
            malformed(&fenced(
                "galamay",
                r#"{"calls":[{"id":"c2","tool":"x"},{"tool":"y"}]}"#
            )),
            Malformed::DuplicateId("c2".into())
        );
    }

    #[test]
    fn args_missing_means_empty_object() {
        assert!(
            calls(&fenced("galamay", r#"{"tool":"fs.list"}"#))[0]
                .args
                .is_empty()
        );
    }

    #[test]
    fn args_present_but_not_an_object_is_malformed() {
        for args in ["null", "[]", r#""C:/x""#, "1"] {
            let body = format!(r#"{{"tool":"fs.list","args":{args}}}"#);
            assert_eq!(
                malformed(&fenced("galamay", &body)),
                Malformed::ArgsNotObject(1),
                "{args}"
            );
        }
    }

    #[test]
    fn unknown_tool_names_are_left_to_the_node() {
        assert_eq!(
            calls(&fenced("galamay", r#"{"tool":"rm -rf /"}"#))[0].tool,
            "rm -rf /"
        );
    }

    // --- complete: false

    #[test]
    fn incomplete_reply_with_call_block_start_is_cut_off() {
        for text in [
            "Let me look.\n```galamay\n{\"calls\":[{\"tool\":\"fs.li",
            "Let me look.\n```galamay\n{\"tool\":\"fs.list\"}\n```\nAnd then I will",
            "Let me look.\n```json\n{\"calls\":[",
            "{\"tool\":\"fs.list\",\"args\":{\"pa",
            "```galamay",
        ] {
            assert_eq!(
                parse_reply(text, false),
                ParseOutcome::Malformed(Malformed::CutOff),
                "{text:?}"
            );
        }
    }

    #[test]
    fn incomplete_reply_without_call_block_start_is_none() {
        for text in [
            "",
            "I was about to say",
            "```python\nprint('tool')\n",
            "```json\n{\"name\":",
        ] {
            assert_eq!(parse_reply(text, false), ParseOutcome::None, "{text:?}");
        }
    }

    #[test]
    fn incomplete_reply_never_yields_calls() {
        let text = fenced("galamay", r#"{"tool":"fs.list"}"#);
        assert_eq!(
            parse_reply(&text, false),
            ParseOutcome::Malformed(Malformed::CutOff)
        );
    }

    // --- Size cap

    #[test]
    fn reply_over_the_cap_with_a_call_start_is_malformed() {
        let mut text = "a".repeat(MAX_REPLY_BYTES);
        text.push_str(&fenced("galamay", r#"{"tool":"fs.list"}"#));
        assert_eq!(
            parse_reply(&text, true),
            ParseOutcome::Malformed(Malformed::TooLong)
        );
        assert_eq!(
            parse_reply(&text, false),
            ParseOutcome::Malformed(Malformed::CutOff)
        );
    }

    #[test]
    fn reply_over_the_cap_without_a_call_start_is_none() {
        let text = "prose ".repeat(MAX_REPLY_BYTES / 4);
        assert_eq!(parse_reply(&text, true), ParseOutcome::None);
    }

    #[test]
    fn reply_at_the_cap_is_read() {
        let block = fenced("galamay", r#"{"tool":"fs.list"}"#);
        let mut text = "a".repeat(MAX_REPLY_BYTES - block.len());
        text.push_str(&block);
        assert_eq!(text.len(), MAX_REPLY_BYTES);
        assert_eq!(calls(&text).len(), 1);
    }

    // --- Formatting

    #[test]
    fn call_block_round_trips() {
        let original = calls(&fenced(
            "galamay",
            r#"{"calls":[{"tool":"fs.write","args":{"path":"C:/a","content":"x\n```\ny"}},{"id":"z","tool":"fs.list"}]}"#,
        ));
        assert_eq!(calls(&call_block(&original)), original);
    }

    #[test]
    fn reasons_are_plain_lower_case_without_final_period() {
        let all = [
            Malformed::CutOff,
            Malformed::TooLong,
            Malformed::MultipleBlocks,
            Malformed::NotClosed,
            Malformed::InATag,
            Malformed::EmptyBlock,
            Malformed::InvalidJson("x".into()),
            Malformed::NotAnObject,
            Malformed::BothCallsAndTool,
            Malformed::NeitherCallsNorTool,
            Malformed::CallsNotArray,
            Malformed::NoCalls,
            Malformed::TooManyCalls(51),
            Malformed::CallNotObject(1),
            Malformed::MissingTool(1),
            Malformed::ToolNotString(1),
            Malformed::InvalidId(1),
            Malformed::DuplicateId("a".into()),
            Malformed::ArgsNotObject(1),
        ];
        assert_eq!(Malformed::CutOff.to_string(), "reply was cut off");
        for m in all {
            let s = m.to_string();
            assert!(!s.ends_with('.'), "{s}");
            assert!(!s.contains('\n'), "{s}");
        }
    }

    #[test]
    fn repair_reports_no_change_for_valid_json() {
        assert_eq!(repair(r#"{"a":[1,2],"b":"c\n"}"#), Ok(None));
    }

    #[test]
    fn duplicate_key_reason_quotes_a_short_key() {
        let long = "k".repeat(500);
        let m = malformed(&fenced(
            "galamay",
            &format!(r#"{{"tool":"x","{long}":1,"{long}":2}}"#),
        ));
        assert!(m.to_string().len() < 300, "{m}");
    }

    #[test]
    fn a_fence_open_at_the_very_end_of_a_line_has_no_info() {
        let (fence, info) = parse_open_fence("  ```").expect("a fence");
        assert_eq!((fence.len, fence.indent, info), (3, 2, ""));
        assert!(parse_open_fence("   ").is_none());
    }

    #[test]
    fn only_an_object_can_be_a_call() {
        for not in [json!([{"tool": "fs.list"}]), json!("tool"), json!(null)] {
            assert!(!is_call_object(&not), "{not}");
        }
    }

    /// JSON never gives the reader these, but it says what it takes if a
    /// reader did.
    #[test]
    fn what_is_no_json_value_is_refused_by_name() {
        use serde::de::value::{BytesDeserializer, Error, F64Deserializer};
        let bytes = UniqueKeys.deserialize(BytesDeserializer::<Error>::new(b"x"));
        assert_eq!(
            bytes.unwrap_err().to_string(),
            "invalid type: byte array, expected a JSON value"
        );
        let endless = UniqueKeys.deserialize(F64Deserializer::<Error>::new(f64::INFINITY));
        assert_eq!(endless.unwrap_err().to_string(), "a number is out of range");
    }

    #[test]
    fn a_reason_without_a_position_is_kept_whole() {
        let without = <serde_json::Error as de::Error>::custom("no position");
        assert_eq!(without_position(&without), "no position");
    }
}

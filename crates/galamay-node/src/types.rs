//! Public data types of the node API.

use serde::{Deserialize, Serialize};

/// One tool call from the AI, as the engine parsed it (protocol section 4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// The call id, unique within the reply.
    pub id: String,
    /// The tool name, such as `fs.move`.
    pub tool: String,
    /// The arguments. Missing (`null`) means `{}`.
    #[serde(default)]
    pub args: serde_json::Value,
    /// What the engine knows of the call that the AI cannot say itself: set
    /// by the engine only, never read from a reply.
    #[serde(skip)]
    pub context: Option<CallContext>,
}

/// What the engine adds to a `proc.shell` or `proc.write` call before the
/// node plans it.
#[derive(Debug, Clone, PartialEq)]
pub enum CallContext {
    /// The `proc.run` is a line of a terminal (section 6, "Terminals").
    Terminal {
        /// The terminal's name.
        name: String,
        /// Earlier lines left a changed environment, so what a word of the
        /// line runs may not be what it usually is.
        carried: bool,
    },
    /// The process a `proc.write` types into.
    Input {
        /// Which start of the process it is: a restarted process is not the
        /// one the user was shown.
        instance: u64,
        /// Its program, resolved.
        program: std::path::PathBuf,
        /// The arguments it was started with.
        args: Vec<String>,
        /// Its working folder.
        cwd: std::path::PathBuf,
        /// What was typed before and not ended with Enter: the program reads
        /// it as the start of the same line.
        pending: String,
    },
}

impl Request {
    /// Convenience constructor.
    pub fn new(id: impl Into<String>, tool: impl Into<String>, args: serde_json::Value) -> Self {
        Self {
            id: id.into(),
            tool: tool.into(),
            args,
            context: None,
        }
    }
}

/// The node's decision for one call (section 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// May run without asking.
    Allowed,
    /// Runs only after the user approves it.
    NeedsApproval,
    /// A rule forbids it.
    Blocked,
}

/// What a call does to the user's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Only reads.
    Read,
    /// Creates or moves things.
    Write,
    /// Replaces an existing file's content.
    Overwrite,
    /// Moves something into Galamay's trash.
    Delete,
    /// Runs a command: not fenced by the granted folders, never undone.
    Run,
    /// Calls a tool of a connected server: not fenced by the granted
    /// folders and never undone.
    External,
}

impl Kind {
    /// The protocol's name for this kind (also the `risk` of a preview).
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Read => "read",
            Kind::Write => "write",
            Kind::Overwrite => "overwrite",
            Kind::Delete => "delete",
            Kind::Run => "run",
            Kind::External => "external",
        }
    }

    /// Higher is riskier. Overwrite and delete rank the same.
    pub(crate) fn rank(self) -> u8 {
        match self {
            Kind::Read => 0,
            Kind::Write => 1,
            Kind::Overwrite | Kind::Delete => 2,
            Kind::Run | Kind::External => 3,
        }
    }
}

/// One change a call would make, for the approval preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    /// `list`, `stat`, `read`, `mkdir`, `write`, `overwrite`, `copy`, `move`
    /// or `delete`.
    pub op: String,
    /// The path read, moved or deleted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The path created or written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The plan for one call: what the node decided and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Planned {
    /// The call id.
    pub call_id: String,
    /// The tool name as requested.
    pub tool: String,
    /// Allowed, needs approval, or blocked.
    pub verdict: Verdict,
    /// Why, in plain language.
    pub reason: String,
    /// What the call does, when the tool and arguments were understood.
    pub kind: Option<Kind>,
    /// Whether undo can reverse it.
    pub reversible: bool,
    /// One line for the card and the approval preview. At most
    /// [`crate::PREVIEW_TEXT_CHARS`] characters, like `reason`; the whole
    /// plan's text is at most [`crate::PLANNED_TEXT_MAX`] characters.
    pub summary: String,
    /// The paths involved, resolved to their real locations. A path longer
    /// than [`crate::PREVIEW_PATH_CHARS`] is shown shortened in the middle,
    /// with a note giving its full length; the call acts on the real path.
    pub effects: Vec<Effect>,
    /// What is inside the folder a call would delete or move, as it was when
    /// the call was planned, so the approval shows it. `None` for every
    /// other call. It comes from the same walk as the preview's stamp
    /// (section 7 item 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<FolderContents>,
    /// Whether the task counts as tainted for this call (section 7 item 8):
    /// it had read file content before the batch, or an `fs.read` allowed
    /// earlier in the same batch will have. The verdict already takes it
    /// into account; it is given so that the engine's approval mode can
    /// tell a tainted call from a clean one.
    #[serde(default)]
    pub tainted: bool,
    /// Whether the call moves a whole folder (section 7 item 7). Such a call
    /// needs approval every time, like a delete, and is never allowed for
    /// the rest of the task; the engine's approval mode treats it as a
    /// delete.
    #[serde(default)]
    pub moves_folder: bool,
    /// Whether the call needs the user's answer every time, in every
    /// approval mode but Bypass, and can never be allowed for the rest of
    /// the task (`git.commit`).
    #[serde(default)]
    pub always_asks: bool,
    /// Whether this is a command that erases a disk, destroys restore points
    /// or boot data, or deletes a drive, the home folder or a system folder
    /// (section 6, "Commands"). It asks in every approval mode, Bypass
    /// included.
    #[serde(default)]
    pub critical: bool,
    /// Whether Auto mode lets the call run without asking: a call of a tool
    /// of a server the user set to Allow, or a web call to a host the user
    /// allowed. Every stricter mode asks as usual; the node's verdict is
    /// still `needs_approval`.
    #[serde(default)]
    pub auto_allow: bool,
    /// When the call creates or replaces something in an auto-run place
    /// (section 7, "Approval modes"): the name that makes it one, such as
    /// `.git` or `conftest.py`. The approval modes ask for such a call in a
    /// task that has read file content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_run: Option<String>,
    /// What the call writes, for an approval of a call that writes or edits
    /// a text file: the start of a new file or the changed lines (section 3,
    /// `CallPreview`, `content`). `None` for every other call, and for a
    /// call that needs no approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<galamay_protocol::wire::ContentPreview>,
    /// The command a `proc.run` call runs, as its approval shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<galamay_protocol::wire::CommandPreview>,
    /// The server call, for a call of a connected server's tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external: Option<galamay_protocol::wire::ExternalPreview>,
    /// What a command is, for the engine's Auto allow-list (section 6,
    /// "Auto allow-list"): only for a `proc.run` call, and never sent on the
    /// wire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunFacts>,
}

/// What a planned command is, in the terms an allow-list rule is matched
/// in (section 6, "Auto allow-list"). All of it comes from the plan: the
/// resolved program and the arguments as the AI gave them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunFacts {
    /// How risky the command is.
    pub class: galamay_protocol::wire::CommandClass,
    /// Why it has that class.
    #[serde(default)]
    pub why: String,
    /// The AI named the program with a bare name (no `/` or `\`), which
    /// Galamay looks up only in the folders of `PATH`, never in the working
    /// folder and never in a folder inside a read and write grant.
    pub by_name: bool,
    /// The program's file name: on Windows the resolved one in lower case,
    /// such as `git.exe`; elsewhere the name it was found by, such as `ls`,
    /// even when that is a link.
    pub name: String,
    /// The program, or the file it leads to, runs whatever code it is given.
    #[serde(default)]
    pub runs_code: bool,
    /// The program's full path, with `/` between folders; on Windows the
    /// resolved one, in lower case and without the `\\?\` prefix.
    pub path: String,
    /// The program lies inside a read and write grant, where the AI could
    /// replace it.
    pub writable: bool,
    /// The arguments exactly as the AI gave them.
    pub args: Vec<String>,
}

/// What is inside a folder, for the approval preview. Entries are counted
/// all the way down. A symlink or junction inside counts as a file and is not
/// followed; what it leads to is not counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderContents {
    /// Files below the folder, at any depth, links included.
    pub files: u64,
    /// Folders below the folder, at any depth, not counting the folder itself.
    pub folders: u64,
    /// Total size of the files, in bytes. Links add nothing.
    pub bytes: u64,
    /// Up to 20 entries, as paths relative to the folder with `/` between
    /// names, in a fixed order: name by name, letters compared without case
    /// first, then exactly. Folders end with `/`. Control and
    /// direction-changing characters are shown as escapes such as
    /// `\u{202E}`, and a backslash followed by `u{` as `\u{5C}`. A path
    /// longer than [`crate::PREVIEW_PATH_CHARS`] is shortened in the middle
    /// and states its full length.
    pub sample: Vec<String>,
    /// How many entries were counted but are not in `sample`.
    pub more: u64,
    /// `false` when the count stopped early: the folder holds more than
    /// 100,000 entries, or part of it could not be read. The numbers are
    /// then a lower bound.
    pub complete: bool,
}

/// Whether an approval is for this call only or for the tool for the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Remember {
    /// This call only.
    Once,
    /// This tool for the rest of the task (writes only; section 7 item 7).
    Task,
}

/// The user's decision on one call (the `decision` message, section 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    /// The call decided on.
    pub call_id: String,
    /// Yes or no.
    pub allow: bool,
    /// Once or for the task.
    pub remember: Remember,
    /// The approval mode that made this decision, when the user did not
    /// (such as `accept_edits`); recorded in the journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// For a command the approval mode let go ahead because a rule of the
    /// user's Auto allow-list matched: the rule's id and its words. Only
    /// with `mode`; the node refuses it for a command classed dangerous.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<(String, String)>,
}

impl Approval {
    /// Approves one call once.
    pub fn allow_once(call_id: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            allow: true,
            remember: Remember::Once,
            mode: None,
            rule: None,
        }
    }

    /// Approves one call once on behalf of the approval mode `mode`.
    pub fn by_mode(call_id: impl Into<String>, mode: impl Into<String>) -> Self {
        Self {
            mode: Some(mode.into()),
            ..Self::allow_once(call_id)
        }
    }

    /// Approves one call and remembers the tool for the task.
    pub fn allow_for_task(call_id: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            allow: true,
            remember: Remember::Task,
            mode: None,
            rule: None,
        }
    }

    /// Denies one call.
    pub fn deny(call_id: impl Into<String>) -> Self {
        Self {
            call_id: call_id.into(),
            allow: false,
            remember: Remember::Once,
            mode: None,
            rule: None,
        }
    }

    /// Approves one command once on behalf of the Auto approval mode,
    /// because the rule `id`, in words `text`, of the user's allow-list
    /// matched it.
    pub fn by_rule(
        call_id: impl Into<String>,
        mode: impl Into<String>,
        id: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            rule: Some((id.into(), text.into())),
            ..Self::by_mode(call_id, mode)
        }
    }
}

/// Result status of a call (section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// It ran and worked.
    Ok,
    /// It ran, or tried to, and did not work.
    Error,
    /// The user said no, or did not approve a call that needed it.
    Denied,
    /// A rule said no.
    Blocked,
    /// Not run because an earlier change in the batch did not succeed;
    /// [`Outcome::skipped_after`] names it.
    Skipped,
    /// A command that went on in the background before it ended: not a
    /// success, so the changes after it are skipped.
    Running,
}

impl Status {
    /// The protocol string.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Error => "error",
            Status::Denied => "denied",
            Status::Blocked => "blocked",
            Status::Skipped => "skipped",
            Status::Running => "running",
        }
    }
}

/// The result of one call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// The call id.
    pub call_id: String,
    /// The tool name as requested.
    pub tool: String,
    /// The status string of section 5.
    pub status: Status,
    /// Text for the AI, in plain language.
    pub body: String,
    /// The journal step, when the call changed something.
    pub step: Option<u32>,
    /// For a `skipped` call: the id of the earlier call of the batch that
    /// did not succeed and caused it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_after: Option<String>,
}

/// Access granted to a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    /// Read only.
    Read,
    /// Read and write.
    ReadWrite,
}

/// What removing a folder grant changes (section 7 item 2): what it would
/// change, before ([`crate::Node::scope_removal`]), or what is true now,
/// after ([`crate::Node::remove_scope_report`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeRemoval {
    /// One entry per grant the path names; empty when it names none.
    pub changes: Vec<RemovalChange>,
    /// The same in plain words, for the user: one sentence or a few. Paths
    /// in it are shortened like every message's (section 7 item 14); the
    /// fields above keep them whole.
    pub message: String,
}

/// One grant's part of a [`ScopeRemoval`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemovalChange {
    /// The grant is removed (or was).
    Removed {
        /// The path the grant was listed under.
        listed: String,
        /// The grant's access.
        access: Access,
        /// Where its folder is, when it was found.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        /// What Galamay may do in that folder without this grant.
        after: AccessAfter,
    },
    /// The listed name was out of date: only the list is corrected (or
    /// was), and the folder keeps its grant where it is now.
    Relisted {
        /// The out-of-date path the grant was listed under.
        listed: String,
        /// Where its folder is now, as it will be listed.
        now: String,
        /// The grant's access, unchanged.
        access: Access,
    },
}

/// What Galamay may do in a folder once a grant on it is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "access", rename_all = "snake_case")]
pub enum AccessAfter {
    /// No other grant covers it: Galamay can no longer read or change it.
    None,
    /// It is inside `through`, granted read only: Galamay can still read it.
    Read {
        /// The outer granted folder that decides.
        through: String,
    },
    /// It is inside `through`, granted read and write: Galamay can still
    /// read and change it.
    ReadWrite {
        /// The outer granted folder that decides.
        through: String,
    },
    /// Galamay could not tell, and says why.
    Unknown {
        /// Why, in plain words.
        why: String,
    },
}

impl Access {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::ReadWrite => "read_write",
        }
    }

    pub(crate) fn from_db(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Access::Read),
            "read_write" => Some(Access::ReadWrite),
            _ => None,
        }
    }
}

/// A folder granted to Galamay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// The folder's real location, with `/` separators.
    pub path: String,
    /// Read or read-write.
    pub access: Access,
    /// When it was granted, in seconds since 1970.
    pub added_at: i64,
    /// Whether the AI may run commands in it (section 7 item 15); only a
    /// read and write grant can have it.
    #[serde(default)]
    pub commands: bool,
}

/// One step undo could not reverse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoFailure {
    /// The journal step.
    pub step: u32,
    /// The path concerned.
    pub path: String,
    /// Why, in plain language.
    pub reason: String,
    /// What a command or another program did: it stays, and is no failure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

/// Result of undo (the `undo_report` message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoReport {
    /// The task.
    pub task: String,
    /// How many steps were reversed.
    pub restored: u32,
    /// Steps that were not reversed, and why.
    pub failed: Vec<UndoFailure>,
}

/// State of a journal row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    /// Written before the change; the change may or may not have happened.
    Pending,
    /// The change happened.
    Done,
    /// The change did not happen.
    Failed,
    /// Being undone right now.
    Undoing,
    /// Reversed by undo.
    Undone,
}

impl StepStatus {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            StepStatus::Pending => "pending",
            StepStatus::Done => "done",
            StepStatus::Failed => "failed",
            StepStatus::Undoing => "undoing",
            StepStatus::Undone => "undone",
        }
    }

    pub(crate) fn from_db(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => StepStatus::Pending,
            "done" => StepStatus::Done,
            "failed" => StepStatus::Failed,
            "undoing" => StepStatus::Undoing,
            "undone" => StepStatus::Undone,
            _ => return None,
        })
    }
}

/// One journal row, for history views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    /// Step number within the task, from 1.
    pub step: u32,
    /// The call id the AI used.
    pub call_id: String,
    /// The tool.
    pub tool: String,
    /// Current state.
    pub status: StepStatus,
    /// One line describing the change.
    pub summary: String,
    /// The paths involved, with `/` separators.
    pub paths: Vec<String>,
    /// Why it failed, or a note from recovery or undo.
    pub note: Option<String>,
    /// Who let the change run; `None` for a row written before this was
    /// recorded.
    #[serde(default)]
    pub allowed_by: Option<AllowedBy>,
    /// For a command: how risky it was judged to be (`safe`, `caution` or
    /// `dangerous`); `None` for every other row and for a command row
    /// written before commands were classed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The chat the change came from, with its title at the time; `None`
    /// for a row written before this was recorded.
    #[serde(default)]
    pub chat: Option<galamay_protocol::wire::ChatLabel>,
    /// Seconds since 1970.
    pub created_at: i64,
    /// Seconds since 1970.
    pub updated_at: i64,
}

/// Who let a change run, as the journal records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum AllowedBy {
    /// The user allowed this call, once.
    User,
    /// The user allowed this call and its tool for the rest of the task.
    UserForTask,
    /// No one was asked: the user had allowed the tool for the task earlier.
    Remembered,
    /// No one was asked: the approval mode allowed it.
    Mode {
        /// The mode, such as `accept_edits`.
        mode: String,
    },
    /// No one was asked: a rule of the user's Auto allow-list matched the
    /// command (section 6, "Auto allow-list").
    Rule {
        /// The rule's id, such as `r3`.
        rule: String,
        /// The rule in words, as it was when it matched.
        text: String,
    },
}

impl AllowedBy {
    /// The text kept in the journal.
    pub(crate) fn to_db(&self) -> String {
        match self {
            AllowedBy::User => "user".into(),
            AllowedBy::UserForTask => "user_for_task".into(),
            AllowedBy::Remembered => "remembered".into(),
            AllowedBy::Mode { mode } => format!("mode:{mode}"),
            AllowedBy::Rule { rule, text } => format!("rule:{rule}:{text}"),
        }
    }

    /// Reads the journal's text; anything unknown is `None`, so a row
    /// written by a newer Galamay still reads.
    pub(crate) fn from_db(s: &str) -> Option<AllowedBy> {
        match s {
            "user" => Some(AllowedBy::User),
            "user_for_task" => Some(AllowedBy::UserForTask),
            "remembered" => Some(AllowedBy::Remembered),
            _ => {
                if let Some(m) = s.strip_prefix("mode:") {
                    return Some(AllowedBy::Mode { mode: m.into() });
                }
                let rest = s.strip_prefix("rule:")?;
                let (rule, text) = rest.split_once(':')?;
                Some(AllowedBy::Rule {
                    rule: rule.into(),
                    text: text.into(),
                })
            }
        }
    }
}

/// A task as the journal knows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskInfo {
    /// The task id.
    pub id: String,
    /// Seconds since 1970.
    pub created_at: i64,
    /// Whether file content was returned to the AI in this task.
    pub tainted: bool,
    /// Tools the user approved for the whole task.
    pub remembered: Vec<String>,
    /// Journal rows in total.
    pub steps: u32,
    /// Rows that are done (can be undone).
    pub done: u32,
    /// Rows that were undone.
    pub undone: u32,
    /// Rows that are done and that undo can reverse: not a command, a call
    /// to a connected server, a note, a commit or a worktree.
    pub undoable: u32,
}

/// What recovery found for one interrupted step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveredStep {
    /// The task.
    pub task: String,
    /// The step.
    pub step: u32,
    /// The tool.
    pub tool: String,
    /// The step's summary.
    pub summary: String,
    /// What the step is now: done, failed, or (for an interrupted undo) done
    /// or undone.
    pub status: StepStatus,
    /// What recovery found, in plain language.
    pub note: String,
}

/// What [`Node::open`](crate::Node::open) found and repaired.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// One entry per interrupted step.
    pub steps: Vec<RecoveredStep>,
}

impl RecoveryReport {
    /// Whether nothing was interrupted.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Tasks with interrupted steps, so the user can choose to undo them.
    pub fn tasks(&self) -> Vec<String> {
        let mut t: Vec<String> = self.steps.iter().map(|s| s.task.clone()).collect();
        t.sort();
        t.dedup();
        t
    }
}

/// Points inside an operation, reported to [`NodeOptions::checkpoint`]
/// (crate::NodeOptions). Used for tracing and by the crash tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checkpoint {
    /// The `pending` row is committed; nothing has changed yet.
    Pending,
    /// A chunk of a copy was written.
    CopyChunk,
    /// A copy to another volume is complete and recorded; the source is about
    /// to be removed.
    Copied,
    /// A move is being taken back: the source is whole again; the copy is
    /// about to be removed.
    TakingBack,
    /// The change is made; the row is about to be set to `done`.
    Applied,
    /// An undo is recorded as started; nothing has changed yet.
    UndoPending,
    /// An undo's change is made; the row is about to be set to `undone`.
    UndoApplied,
    /// A batch is planned; its plans are about to be returned.
    Planned,
}

/// A tool of a connected server (section 6, "Connected servers"), as the
/// engine registers it with [`crate::Node::set_external_tools`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalTool {
    /// The name the AI calls: `mcp.<server>.<tool>`.
    pub name: String,
    /// The server's name.
    pub server: String,
    /// The tool's name, as the server gives it.
    pub tool: String,
    /// Its compact signature, as `tools.list` shows it.
    pub signature: String,
    /// Its description, as the server wrote it.
    pub description: String,
    /// The user lets it run without asking.
    pub allow: bool,
    /// The user set its server to Allow: Auto mode lets its calls run
    /// without asking, and no stricter mode does.
    pub server_allow: bool,
    /// The server says it only reads.
    pub read_only: bool,
    /// The server says it may destroy something.
    pub destructive: bool,
}

/// A call to a server's tool that the node approved and journaled, for the
/// engine to make. The row stays `pending` until
/// [`crate::Node::external_ended`].
#[derive(Debug, Clone, PartialEq)]
pub struct ExternalStart {
    /// The task.
    pub task: String,
    /// The call id.
    pub call_id: String,
    /// The journal step.
    pub step: u32,
    /// The server's name.
    pub server: String,
    /// The tool's name, as the server gives it.
    pub tool: String,
    /// The arguments, a JSON object.
    pub arguments: serde_json::Value,
}

/// A file a call brought for the chat: the image `fs.read` read, or the file
/// `fs.attach` named. The engine attaches it to the next message, if the user
/// lets the AI attach files and the site can take it. See
/// [`crate::Node::take_files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutFile {
    /// A name without extension, such as `photo`.
    pub stem: String,
    /// The extension to give the attached file, without the dot, when it
    /// differs from the one the media type has.
    pub ext: Option<String>,
    /// The media type, such as `image/png`.
    pub mime: String,
    /// The bytes.
    pub bytes: Vec<u8>,
}

/// A command the node approved and journaled, for the engine to start
/// (section 6, "Commands"). Paths are real locations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunStart {
    /// The task.
    pub task: String,
    /// The call id.
    pub call_id: String,
    /// The journal step.
    pub step: u32,
    /// The program, resolved.
    pub program: std::path::PathBuf,
    /// The arguments, as given.
    pub args: Vec<String>,
    /// The command line as people read it.
    pub line: String,
    /// The working folder, resolved.
    pub cwd: std::path::PathBuf,
    /// Whether it starts in the background.
    pub background: bool,
    /// How long to wait, in seconds, when the call gave it.
    pub wait_secs: Option<u64>,
    /// A text that ends the wait when a line contains it.
    pub until: Option<String>,
    /// Whether it is stopped (rather than moved to the background) when
    /// its wait ends.
    pub stop_at_limit: bool,
    /// When it is stopped at the latest, in seconds after it started.
    pub limit_secs: Option<u64>,
    /// Whether its standard input stays open for `proc.write`.
    pub input: bool,
    /// Who let it run.
    pub allowed_by: AllowedBy,
}

/// How a command ended, or that it was left running, for its journal row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEnd {
    /// In plain words, such as "exited with code 1".
    pub state: String,
    /// The exit code, when it exited by itself.
    #[serde(default)]
    pub exit_code: Option<i64>,
    /// How long it ran, in milliseconds.
    pub ran_ms: u64,
    /// Who stopped it: `ai`, `user`, `limit` or `galamay`.
    #[serde(default)]
    pub stopped_by: Option<String>,
    /// True when Galamay quit while it ran and left it running.
    #[serde(default)]
    pub left_running: bool,
}

/// A command of an earlier run of Galamay that the journal shows as never
/// ended: it was left running when Galamay quit, or Galamay stopped while
/// it ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRun {
    /// The task.
    pub task: String,
    /// The journal step.
    pub step: u32,
    /// The command line.
    pub line: String,
    /// The working folder.
    pub cwd: String,
    /// Its process id on this computer, when it started.
    pub pid: Option<u32>,
    /// Its log file, when it had one.
    pub log: Option<String>,
    /// Whether it may still run: it was left running, or it outlives a
    /// Galamay that stopped while it ran.
    pub may_run: bool,
    /// In plain words, what is known of it.
    pub state: String,
    /// When it started, in seconds since 1970.
    pub started_at: i64,
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn every_kind_and_status_keeps_its_protocol_name() {
        let kinds = [
            (Kind::Read, "read", 0),
            (Kind::Write, "write", 1),
            (Kind::Overwrite, "overwrite", 2),
            (Kind::Delete, "delete", 2),
            (Kind::Run, "run", 3),
            (Kind::External, "external", 3),
        ];
        for (kind, name, rank) in kinds {
            assert_eq!((kind.as_str(), kind.rank()), (name, rank));
        }
        for (status, name) in [
            (Status::Ok, "ok"),
            (Status::Error, "error"),
            (Status::Denied, "denied"),
            (Status::Blocked, "blocked"),
            (Status::Skipped, "skipped"),
            (Status::Running, "running"),
        ] {
            assert_eq!(status.as_str(), name);
        }
    }

    #[test]
    fn who_allowed_a_step_is_read_back_and_a_rule_without_text_is_not_guessed() {
        for by in [
            AllowedBy::User,
            AllowedBy::UserForTask,
            AllowedBy::Remembered,
            AllowedBy::Mode { mode: "ask".into() },
            AllowedBy::Rule {
                rule: "r1".into(),
                text: "a: b".into(),
            },
        ] {
            assert_eq!(AllowedBy::from_db(&by.to_db()), Some(by));
        }
        assert_eq!(AllowedBy::from_db("rule:r1"), None);
        assert_eq!(AllowedBy::from_db("someone else"), None);
    }

    #[test]
    fn a_report_names_each_interrupted_task_once_in_order() {
        let step = |task: &str| RecoveredStep {
            task: task.into(),
            step: 1,
            tool: "fs.write".into(),
            summary: String::new(),
            status: StepStatus::Done,
            note: String::new(),
        };
        let report = RecoveryReport {
            steps: vec![step("b"), step("a"), step("b")],
        };
        assert_eq!(report.tasks(), ["a", "b"]);
        assert!(!report.is_empty());
    }
}

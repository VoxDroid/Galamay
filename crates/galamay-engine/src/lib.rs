//! galamay-engine: the desktop side of Galamay that connects the browser
//! extension to the file tools.
//!
//! It implements sections 2, 5 and 9 of `docs/protocol.md` on top of
//! `galamay-protocol` (wire types, keys and proofs, parser, chat text) and
//! `galamay-node` (scopes, tools, journal, undo):
//!
//! - The **link server** ([`link`]): a WebSocket server on `127.0.0.1`,
//!   ports 47615 to 47624, with the upgrade checks, frame rules, the
//!   pairing and session exchanges (two-way proofs; nothing else before
//!   `welcome`), the JSON keepalive and the 60-second idle drop.
//! - The **harness** (the private `core` module): per-tab chat state and the task
//!   lifecycle: steps, approvals bound to their previews, cards, format
//!   errors (including replies too large), the step limit, delivery retry,
//!   held messages, connection loss, stop and undo, the task record that
//!   keeps goals and states across a restart, and the record of accepted
//!   calls that keeps a call from running twice across a restart.
//! - The **API** ([`Engine`]): start and stop, pairing, scopes, tasks and
//!   journal, undo, approvals, the approval mode and a stream of [`EngineEvent`]s for the
//!   desktop app. The `galamayd` binary exposes the same API as
//!   newline-delimited JSON on stdin and stdout.
//!
//! Every time rule reads an injectable [`Clock`], so tests can move time
//! forward instead of waiting.

mod attach;
mod callstore;
mod chatctl;
mod clock;
mod config;
mod control;
mod core;
mod engine;
mod error;
mod events;
mod extras;
mod frames;
mod gitrun;
mod hooks;
mod httpgate;
mod instrfiles;
pub mod link;
mod liststore;
mod mapping;
mod mask;
pub mod mcp;
mod modestore;
mod mycommands;
mod notes;
mod pairing;
mod pairlock;
mod ports;
mod probe;
mod procs;
mod prompts;
mod roles;
mod rules;
mod safety;
mod schedule;
mod secure;
mod settings_log;
mod shared;
mod sites;
mod skills;
mod taskstore;
mod terminal;
mod todo;
mod toolserver;
mod unattended;
mod watch;
mod web;
mod workstyle;

pub use attach::{ATTACHMENT_SETTINGS_FILE, AttachmentSettings};
pub use callstore::{CALLS_FILE, MAX_KEPT_CALLS};
pub use chatctl::{CHAT_ACCESS_FILE, ChatAccess, ChatControls, PLAN_NOTE_MAX, PendingPlan};
pub use clock::{Clock, ManualClock, SystemClock};
pub use config::{
    DELIVERY_TIMEOUT, EngineConfig, FIRST_PORT, IDLE_TIMEOUT, LAST_PORT, Limits, MAX_FORMAT_ERRORS,
    MAX_GOAL_CHARS, MAX_STEPS, TAB_RETURN_TIMEOUT,
};
pub use control::{
    CONTROL_FILE, CONTROL_SETTINGS_FILE, ControlEndpoint, ControlSettings, LOCKOUT_FAILURES,
    LOCKOUT_FOR, LOCKOUT_WINDOW, LOG_SIZE, LogEvent, MAX_BODY_BYTES, MAX_IN_FLIGHT, SEND_EVERY,
    SEND_WINDOW, SENDS_PER_HOUR,
};
pub use core::{
    AwayChat, ChatView, EngineStatus, HelpChat, LiveTask, NOT_INSERTED, NOT_RECORDED,
    PAGE_LEFT_DURING_SEND, PASTED_AS_ATTACHMENT, PendingApproval, TAKEN_TAB_HIDDEN, Unattended,
};
pub use engine::{Engine, PairingCode};
pub use error::EngineError;
pub use events::{BrowserFamily, EngineEvent, ModeSource, PairingClosedCause};
pub use extras::{
    Clipboard, DiskFact, EXTRA_TOOLS_FILE, ExtraBackends, RawImage, ScreenSource, SystemFacts,
    SystemSource, WindowChoice,
};
pub use galamay_protocol::extras::ExtraTools;
pub use hooks::{
    DEFAULT_TIMEOUT_SECS as HOOK_DEFAULT_TIMEOUT_SECS, HOOKS_FILE, HookWhen, MAX_HOOKS,
    MAX_TIMEOUT_SECS as HOOK_MAX_TIMEOUT_SECS, SavedHook,
};
pub use instrfiles::{
    InstructionFile, PROJECT_FILES, START_CAP as INSTRUCTIONS_START_CAP, USER_FILE,
    USER_FILE_MAX_CHARS,
};
pub use mcp::config::{
    MCP_SERVERS_FILE, McpConfig, ServerConfig, ServerRule, ToolSetting, Transport,
};
pub use mcp::oauth::{MCP_SIGNIN_FILE, PlanHost, SignInPlan, SignInView};
pub use mcp::{ServerStatus, ServerTool};
pub use modestore::MODE_FILE;
pub use mycommands::{COMMANDS_FILE, MAX_COMMANDS, SavedCommand};
#[allow(deprecated)]
pub use pairing::PAIRING_MAX_WRONG;
pub use pairing::{
    PAIRING_CODE_TTL, PAIRING_FILE, PAIRING_MAX_ATTEMPTS, PAIRING_NAME_MAX_CHARS,
    PAIRING_PENDING_TTL, PairingDetails,
};
pub use pairlock::{
    PAIRING_LOCK_FAILURES, PAIRING_LOCK_FILE, PAIRING_LOCK_FORGET, PAIRING_LOCK_STEPS,
    PAIRING_LOCK_WINDOW, PairingLockStatus,
};
pub use probe::{PROBE_TIMEOUT, ProbeAnswer, ProbeReport};
pub use procs::{
    DEFAULT_MAX_WAIT_SECS, LocalTime, LogRetention, MAX_BACKGROUND_PER_CHAT, MAX_RUNNING, OnQuit,
    OutputPage, PROCESS_LOG_FOLDER, PROCESS_SETTINGS_FILE, ProcessInfo, ProcessSettings,
};
pub use prompts::{PROMPTS_FILE, SavedPrompt};
pub use roles::{MAX_ROLES, ROLES_FILE, Role};
pub use rules::COMMAND_RULES_FILE;
pub use safety::{SAFETY_SETTINGS_FILE, SafetySettings};
pub use schedule::{
    LastRun, MAX_SCHEDULE_NAME_CHARS, MAX_SCHEDULE_TEXT_CHARS, MAX_SCHEDULES, RunResult,
    ScheduleDraft, ScheduleInfo, When,
};
pub use settings_log::SETTINGS_LOG_FILE;
pub use sites::{
    MAX_RESULT_CHARS, MIN_RESULT_CHARS, SITE_SETTINGS_FILE, SITES, SiteSettings, SiteSize,
};
pub use skills::{
    DESCRIPTION_MAX as SKILL_DESCRIPTION_MAX, SKILL_FILE, SKILL_FILE_MAX_BYTES, SkillInfo,
    SkillSource,
};
pub use taskstore::{MAX_KEPT_TASKS, TASKS_FILE, TaskSummary};
pub use todo::{TodoCount, TodoItem, TodoList};
pub use toolserver::{
    ProgramInfo, TOOL_SERVER_CALLS, TOOL_SERVER_IDLE, TOOL_SERVER_REQUESTS, TOOL_SERVER_SESSIONS,
    TOOL_SERVER_SETTINGS_FILE, TOOL_SERVER_TOKEN_FILE, TOOL_SERVER_WAIT, ToolServerStatus,
};
pub use unattended::UNATTENDED_FILE;
pub use watch::{
    WATCH_IDLE_STOP, WATCH_LIFETIME, WATCH_PENDING_MAX, WATCH_POLL_EVERY, WATCH_READ_MAX,
    WATCHES_PER_CHAT, WATCHES_TOTAL, WatchInfo,
};
pub use web::{SearchChoice, WEB_SETTINGS_FILE, WebSettings};
pub use workstyle::{ChatInstructions, WORKSTYLE_SETTINGS_FILE, WorkStyleSettings};

/// Re-exports of the node types that appear in the API: in [`Engine`]'s
/// methods, in [`EngineConfig`], in [`EngineEvent`] and in [`EngineError`].
pub use galamay_node::allow::{CommandRule, Offers as RuleOffers, RuleDraft, RuleScope};
pub use galamay_node::{
    Access, AccessAfter, Checkpoint, CheckpointHook, FolderContents as NodeFolderContents,
    JournalEntry, NodeError, NodeOptions, RecoveredStep, RecoveryReport, RemovalChange, Scope,
    ScopeRemoval, StepStatus, TaskInfo, UndoFailure, UndoReport,
};
/// Re-exports of the wire types that appear in the API: approvals and their
/// decisions, the approval mode, cards and task states.
pub use galamay_protocol::access::{AccessLevel, ToolGroup};
pub use galamay_protocol::wire::{
    Activity, ActivityKind, ActivityWhy, AdapterState, ApprovalMode, Bytes32, CallPreview, Card,
    CardDetail, CardProgress, CardStatus, ChatLabel, ClientInfo, DecidedCall, DetailKind, Effect,
    EffectOp, FolderContents, PathStyle, Remember, Risk, SiteEntry, SiteMode, TabId, TaskState,
};

// The node sizes every result body to the length at which section 5 cuts a
// body, so nothing it returns is ever cut. The two limits must not drift.
const _: () = assert!(galamay_node::RESULT_BODY_CHARS == galamay_protocol::text::MAX_BODY_CHARS);

/// Gives a program Galamay starts the variables it would have had without
/// Galamay (see `galamay_node::childenv`).
pub fn clean_env(cmd: &mut std::process::Command) {
    apply_env(cmd, galamay_node::childenv::changes());
}

/// Sets (`Some`) or removes (`None`) each variable of `changes` for `cmd`.
fn apply_env(
    cmd: &mut std::process::Command,
    changes: Vec<(std::ffi::OsString, Option<std::ffi::OsString>)>,
) {
    for (k, v) in changes {
        match v {
            Some(v) => cmd.env(k, v),
            None => cmd.env_remove(k),
        };
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    #[test]
    fn a_child_gets_the_changed_variables_and_loses_the_removed_ones() {
        // Never started; it asks for no window all the same, as every
        // command built here does.
        let mut cmd = std::process::Command::new("program");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        super::apply_env(
            &mut cmd,
            vec![("KEPT".into(), Some("value".into())), ("GONE".into(), None)],
        );
        let mut envs: Vec<_> = cmd.get_envs().collect();
        envs.sort();
        assert_eq!(
            envs,
            [
                (OsStr::new("GONE"), None),
                (OsStr::new("KEPT"), Some(OsStr::new("value"))),
            ]
        );
    }
}

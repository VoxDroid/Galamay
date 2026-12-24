//! The access level and plan mode of each chat (section 7, "Access level
//! per chat" and "Plan mode").
//!
//! The levels and the plan switch are kept in `chat-access.json` in the data
//! folder. Only the user changes them upward, in the desktop app, through
//! [`ChatControls`] (held by [`crate::Engine`]). The AI's calls reach only a
//! [`ChatGuard`], which can read a chat's limit, turn plan mode on, send a plan
//! and wait for the user's answer: it has no way to lower a limit, end plan
//! mode or change a level, so no call, no tool result and no message from the
//! extension or the control server can widen what a chat may do.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use galamay_protocol::access::{AccessLevel, GroupsOff, ToolGroup, group_refusal};
use galamay_protocol::wire::{ChatLabel, ChatLimits};
use serde::{Deserialize, Serialize};

use crate::events::EngineEvent;
use crate::shared::Shared;

/// The start of the chat id of a connected program. The extension's chat ids
/// cannot hold a `:`, so no page can name itself one.
pub(crate) const PROGRAM_CHAT: &str = "program:";
/// The file the levels are kept in.
pub const CHAT_ACCESS_FILE: &str = "chat-access.json";
/// Most chats that keep a level or a plan switch of their own.
const CHATS_MAX: usize = 1_000;
/// Most characters of a note the user sends back with a rejected plan.
pub const PLAN_NOTE_MAX: usize = 1_000;
/// How often a waiting plan looks at its stop flag.
const POLL: Duration = Duration::from_millis(200);

fn full() -> AccessLevel {
    AccessLevel::Full
}

/// What is kept for one chat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    /// The level the user chose for this chat, if they did; else the default
    /// level of new chats applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<AccessLevel>,
    /// Whether plan mode is on.
    #[serde(default)]
    plan: bool,
    /// The groups of tools the user switched off in this chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    off: Vec<ToolGroup>,
    /// The role the user gave this chat: its name, and its words for the AI.
    /// Its level and groups are in `level` and `off`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<RoleOf>,
    /// The chat as people read it, when it was last set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<ChatLabel>,
    /// Set from a question of another chat until the user writes in this one
    /// (section 13). Not a setting of the user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lent: Option<Lent>,
}

/// The most a chat may do once it was asked by another one (section 13): no
/// more than the asking chat could when it asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lent {
    access: AccessLevel,
    #[serde(default)]
    plan: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    off: Vec<ToolGroup>,
    /// The short name of the chat that asked.
    pub(crate) from: String,
}

impl Record {
    /// Whether nothing is set for the chat any more.
    fn is_empty(&self) -> bool {
        self.unset() && self.lent.is_none()
    }

    /// Whether the user set nothing for the chat.
    fn unset(&self) -> bool {
        self.level.is_none() && !self.plan && self.off.is_empty() && self.role.is_none()
    }
}

/// What a chat keeps of its role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RoleOf {
    name: String,
    words: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Saved {
    /// The level of a chat that has none of its own.
    #[serde(default = "full")]
    default: AccessLevel,
    #[serde(default)]
    chats: BTreeMap<String, Record>,
}

impl Default for Saved {
    fn default() -> Self {
        Saved {
            default: AccessLevel::Full,
            chats: BTreeMap::new(),
        }
    }
}

/// How a plan was answered.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Approved,
    Rejected(String),
    /// The user turned plan mode off without answering.
    Ended,
    /// A newer plan of the chat took its place.
    Replaced,
    /// The task was stopped or the engine ended.
    Stopped,
}

#[derive(Debug, Clone)]
struct Submission {
    seq: u64,
    label: ChatLabel,
    text: String,
    at: i64,
    /// The first answer it gets, which stays. The call that waits for it
    /// holds this too, so a newer plan cannot take the answer away.
    answer: Arc<OnceLock<Answer>>,
}

impl Submission {
    /// Whether this is the plan `seq`, and it still waits for an answer.
    fn waits_as(&self, seq: u64) -> bool {
        self.seq == seq && self.answer.get().is_none()
    }
}

/// Puts `new` where the plan of `chat` is kept. A plan that was still
/// waiting there is answered as replaced.
fn take_place(s: &mut State, chat: &str, new: Submission) {
    if let Some(old) = s.plans.insert(chat.to_owned(), new) {
        let _ = old.answer.set(Answer::Replaced);
    }
}

/// What the user is told who answers a plan that does not wait any more.
const PLAN_GONE: &str = "This plan was already answered or taken back.";

#[derive(Debug)]
struct State {
    saved: Saved,
    /// The file could not be read: until the user sets the default level
    /// again, a chat with no level of its own is read only.
    damaged: bool,
    /// The plan each chat has sent and not yet seen answered, by chat.
    plans: BTreeMap<String, Submission>,
    next_seq: u64,
    closed: bool,
}

struct Inner {
    dir: Option<PathBuf>,
    state: Mutex<State>,
    changed: Condvar,
    shared: Option<Arc<Shared>>,
}

/// A plan the user has not answered, as the desktop app shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PendingPlan {
    /// The chat, with its site and title.
    pub chat: ChatLabel,
    /// Which plan of the chat: a newer one takes the place of an older.
    pub seq: u64,
    /// The plan the AI sent.
    pub text: String,
    /// When it was sent, in milliseconds since 1970.
    pub at: i64,
}

/// What the user set for one chat, as the desktop app lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatAccess {
    /// The chat, with its site and title when known.
    pub chat: ChatLabel,
    /// The level that holds for the chat when plan mode is off.
    pub access: AccessLevel,
    /// Whether the user chose this level for the chat (else it is the
    /// default of new chats).
    pub own: bool,
    /// Whether plan mode is on: then only tools that read run.
    pub plan: bool,
    /// The groups of tools that are off in this chat.
    pub off: Vec<ToolGroup>,
    /// The name of the role the user gave this chat.
    pub role: Option<String>,
    /// Whether a chat tab shows this chat now.
    pub open: bool,
    /// Set from a question of another chat until the user writes in this one
    /// (section 13): the level that holds meanwhile.
    pub asked: Option<AccessLevel>,
}

/// The level of the chat that is in force and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ceiling {
    /// What tools may run now: the chat's level, or read only in plan mode.
    pub access: AccessLevel,
    /// Whether plan mode is on in the chat.
    pub plan: bool,
    /// The groups of tools that are off in the chat.
    #[serde(skip)]
    pub off: GroupsOff,
    /// Whether a question of another chat lowered it (section 13).
    #[serde(skip)]
    pub lent: bool,
}

impl Ceiling {
    /// Whether the call of `tool` with `args` may run under this limit.
    pub fn allows(self, tool: &str, args: &serde_json::Value) -> bool {
        // A question sends text to another service, so plan mode, in which
        // only reads run, does not let it go (section 13).
        !(self.plan && tool == "chat.ask")
            && !self.off.covers(tool)
            && galamay_protocol::access::allows(self.access, tool, args)
    }

    /// What the AI is told when `tool` is refused.
    pub fn refusal(self, tool: &str) -> String {
        let mut why = match ToolGroup::of(tool).filter(|g| self.off.has(*g)) {
            Some(g) => group_refusal(tool, g),
            None if self.plan && tool == "chat.ask" => {
                "Nothing was sent: plan mode is on in this chat, so no question goes to another chat."
                    .to_owned()
            }
            None => galamay_protocol::access::refusal(tool, self.access, self.plan),
        };
        if self.lent {
            why.push_str(" This chat was asked by another chat, so it may do no more than that chat could, until the user writes here.");
        }
        why
    }
}

/// The levels and plans of every chat, with the right to change them.
/// Held by the engine and used by the desktop app's calls only.
#[derive(Clone)]
pub struct ChatControls(Arc<Inner>);

impl std::fmt::Debug for ChatControls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatControls").finish_non_exhaustive()
    }
}

/// What the calls of the AI may do with the levels: read one, turn plan mode
/// on, send a plan and wait for the answer. Nothing that widens a limit.
#[derive(Clone)]
pub(crate) struct ChatGuard(Arc<Inner>);

impl std::fmt::Debug for ChatGuard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChatGuard").finish_non_exhaustive()
    }
}

fn lock(inner: &Inner) -> MutexGuard<'_, State> {
    inner
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn level_in(s: &State, chat: &str) -> AccessLevel {
    let own = s.saved.chats.get(chat).and_then(|r| r.level);
    // A connected program starts read only, whatever the default is.
    own.unwrap_or_else(|| {
        if chat.starts_with(PROGRAM_CHAT) {
            AccessLevel::ReadOnly
        } else {
            default_in(s)
        }
    })
}

/// Writes into the record that `chat` may do no more than `by`, for a
/// question of `from`; never more than an earlier one left. Returns what was
/// there.
fn lower(
    next: &mut Saved,
    chat: &str,
    label: Option<ChatLabel>,
    by: Ceiling,
    from: &str,
) -> Option<Lent> {
    let rec = next.chats.entry(chat.to_owned()).or_default();
    let was = rec.lent.clone();
    let mut off = by.off;
    for g in was.iter().flat_map(|l| &l.off) {
        off.set(*g, false);
    }
    rec.lent = Some(Lent {
        access: was
            .as_ref()
            .map_or(by.access, |l| l.access.stricter(by.access)),
        plan: by.plan || was.as_ref().is_some_and(|l| l.plan),
        off: off.list(),
        from: from.to_owned(),
    });
    if rec.label.is_none() {
        rec.label = label;
    }
    was
}

fn default_in(s: &State) -> AccessLevel {
    if s.damaged {
        AccessLevel::ReadOnly
    } else {
        s.saved.default
    }
}

fn off_in(s: &State, chat: &str) -> GroupsOff {
    let mut off = GroupsOff::default();
    if s.damaged {
        // Which groups the user switched off is lost: none is on until the
        // user sets the default level again.
        for g in ToolGroup::ALL {
            off.set(g, false);
        }
        return off;
    }
    for g in s.saved.chats.get(chat).map_or(&[][..], |r| &r.off) {
        off.set(*g, false);
    }
    off
}

fn ceiling_in(s: &State, chat: &str) -> Ceiling {
    let plan = s.saved.chats.get(chat).is_some_and(|r| r.plan);
    let level = level_in(s, chat);
    let own = Ceiling {
        access: if plan { AccessLevel::ReadOnly } else { level },
        plan,
        off: off_in(s, chat),
        lent: false,
    };
    let Some(lent) = s.saved.chats.get(chat).and_then(|r| r.lent.as_ref()) else {
        return own;
    };
    let mut c = own;
    c.plan |= lent.plan;
    c.access = if c.plan {
        AccessLevel::ReadOnly
    } else {
        c.access.stricter(lent.access)
    };
    for g in &lent.off {
        c.off.set(*g, false);
    }
    c.lent = c != own;
    c
}

/// The level of a chat that another chat asked, while that holds.
fn asked_in(s: &State, chat: &str) -> Option<AccessLevel> {
    s.saved.chats.get(chat)?.lent.as_ref()?;
    Some(ceiling_in(s, chat).access)
}

impl Inner {
    fn emit(&self, event: EngineEvent) {
        if let Some(s) = &self.shared {
            s.emit(event);
        }
    }

    /// Writes the record: a temporary file, then a rename. Without a data
    /// folder (a test) nothing is written.
    fn save(&self, saved: &Saved) -> Result<(), String> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let tmp = dir.join(format!("{CHAT_ACCESS_FILE}.tmp"));
        // What is set for a connected program holds while it is connected
        // and is not kept.
        let mut kept = saved.clone();
        kept.chats.retain(|c, _| !c.starts_with(PROGRAM_CHAT));
        serde_json::to_vec_pretty(&kept)
            .map_err(std::io::Error::from)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| std::fs::rename(&tmp, dir.join(CHAT_ACCESS_FILE)))
            .map_err(|e| format!("the chat access levels could not be saved ({e})"))
    }

    fn announce(&self, chat: &str, c: Ceiling) {
        self.emit(EngineEvent::AccessChanged {
            chat: chat.to_owned(),
            access: c.access,
            plan: c.plan,
        });
    }
}

impl ChatControls {
    /// Opens the record kept in `dir`. A missing file gives the defaults
    /// (new chats start with full access). A file that cannot be read makes
    /// every chat without a level of its own read only, and switches every
    /// group of tools off, until the user sets the default again; and the second value says so.
    pub(crate) fn open(dir: &Path, shared: Option<Arc<Shared>>) -> (ChatControls, Option<String>) {
        let path = dir.join(CHAT_ACCESS_FILE);
        let (saved, damaged, warning) = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Saved::default(), false, None),
            Err(e) => (
                Saved::default(),
                true,
                Some(format!(
                    "The chat access levels could not be read ({e}). Until you set the default level in Settings, chats without a level of their own are read only and the tools you can switch per chat are off. Check after that what each chat may use."
                )),
            ),
            Ok(bytes) => match serde_json::from_slice::<Saved>(&bytes) {
                Ok(s) => (s, false, None),
                Err(_) => (
                    Saved::default(),
                    true,
                    Some(
                        "The file of chat access levels is damaged. Until you set the default level in Settings, chats without a level of their own are read only and the tools you can switch per chat are off. Check after that what each chat may use."
                            .to_owned(),
                    ),
                ),
            },
        };
        (
            ChatControls(Arc::new(Inner {
                dir: Some(dir.to_path_buf()),
                state: Mutex::new(State {
                    saved,
                    damaged,
                    plans: BTreeMap::new(),
                    next_seq: 1,
                    closed: false,
                }),
                changed: Condvar::new(),
                shared,
            })),
            warning,
        )
    }

    /// A record that is kept nowhere (tests, the control server's own
    /// engine): every chat starts with full access.
    pub(crate) fn in_memory() -> ChatControls {
        ChatControls(Arc::new(Inner {
            dir: None,
            state: Mutex::new(State {
                saved: Saved::default(),
                damaged: false,
                plans: BTreeMap::new(),
                next_seq: 1,
                closed: false,
            }),
            changed: Condvar::new(),
            shared: None,
        }))
    }

    /// Whether the user set something for `chat`, so it stays in the app's
    /// list without a tab.
    pub(crate) fn has_record(&self, chat: &str) -> bool {
        lock(&self.0)
            .saved
            .chats
            .get(chat)
            .is_some_and(|r| !r.unset())
    }

    /// What a question of another chat left on `chat` (section 13).
    pub(crate) fn lent_to(&self, chat: &str) -> Option<Lent> {
        lock(&self.0).saved.chats.get(chat)?.lent.clone()
    }

    /// Lowers `chat` to no more than `by`, what the asking chat `from` may do,
    /// until the user writes there. Never raises what an earlier question
    /// left. It takes hold only when it is on disk; else nothing changes.
    /// Returns what was there before.
    pub(crate) fn lend(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        by: Ceiling,
        from: &str,
    ) -> Result<Option<Lent>, String> {
        check_chat(chat)?;
        let mut s = lock(&self.0);
        // Saving now would put a healthy record, with full access for new
        // chats, in place of the damaged one.
        if s.damaged {
            return Err("the file of chat access levels is damaged; set the default level in Settings first".into());
        }
        let mut next = s.saved.clone();
        if !next.chats.contains_key(chat) && next.chats.len() >= CHATS_MAX {
            return Err(format!("{CHATS_MAX} chats have settings of their own"));
        }
        let was = lower(&mut next, chat, label, by, from);
        self.0.save(&next)?;
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        Ok(was)
    }

    /// Holds `chat` to what `left` is held to: a tab that gives its
    /// conversation another name. It holds even when it cannot be written,
    /// and the error then says so.
    pub(crate) fn carry(
        &self,
        left: &str,
        chat: &str,
        label: Option<ChatLabel>,
    ) -> Result<(), String> {
        check_chat(chat)?;
        let mut s = lock(&self.0);
        let Some(lent) = s.saved.chats.get(left).and_then(|r| r.lent.clone()) else {
            return Ok(());
        };
        let by = ceiling_in(&s, left);
        let mut next = s.saved.clone();
        lower(&mut next, chat, label, by, &lent.from);
        let saved = if s.damaged {
            Ok(())
        } else {
            self.0.save(&next)
        };
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        saved
    }

    /// Puts back what was there before a question that was never typed.
    pub(crate) fn take_back(&self, chat: &str, was: Option<Lent>) {
        self.set_lent(chat, was);
    }

    /// The user wrote in `chat`: it is theirs again. Says whether it was not.
    pub(crate) fn give_back(&self, chat: &str) -> bool {
        self.lent_to(chat).is_some() && {
            self.set_lent(chat, None);
            true
        }
    }

    /// Changes what a question left. A record that cannot be written keeps
    /// the old one, which a restart brings back: the stricter way.
    fn set_lent(&self, chat: &str, lent: Option<Lent>) {
        let mut s = lock(&self.0);
        let mut next = s.saved.clone();
        let Some(rec) = next.chats.get_mut(chat) else {
            return;
        };
        rec.lent = lent;
        if rec.is_empty() {
            next.chats.remove(chat);
        }
        // No choice of a level: it does not write over a damaged record.
        if !s.damaged {
            let _ = self.0.save(&next);
        }
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        self.0.changed.notify_all();
    }

    /// How `chat` read when something was last set for it.
    pub(crate) fn kept_label(&self, chat: &str) -> Option<ChatLabel> {
        lock(&self.0)
            .saved
            .chats
            .get(chat)
            .and_then(|r| r.label.clone())
    }

    /// The part the AI's calls get.
    pub(crate) fn view(&self) -> ChatGuard {
        ChatGuard(self.0.clone())
    }

    /// What the user chose as the level of a chat that has none of its own.
    pub fn default_level(&self) -> AccessLevel {
        default_in(&lock(&self.0))
    }

    /// The level of `chat` when plan mode is off.
    pub fn level_of(&self, chat: &str) -> AccessLevel {
        level_in(&lock(&self.0), chat)
    }

    /// What may run in `chat` now.
    pub fn ceiling_of(&self, chat: &str) -> Ceiling {
        ceiling_in(&lock(&self.0), chat)
    }

    /// What the user lets `chat` do, for the side panel.
    pub(crate) fn limits_of(&self, chat: &str) -> ChatLimits {
        let s = lock(&self.0);
        let c = ceiling_in(&s, chat);
        ChatLimits {
            access: if c.lent { c.access } else { level_in(&s, chat) },
            plan: c.plan,
            off: c.off.list(),
        }
    }

    /// Sets the default level of chats that have none of their own. This is
    /// the user's choice, made in the desktop app. Returns a note when the
    /// change could not be kept.
    ///
    /// A change that loosens is refused when it cannot be saved; one that
    /// tightens takes effect for this run anyway.
    pub fn set_default(&self, level: AccessLevel) -> Result<Option<String>, String> {
        let mut s = lock(&self.0);
        let was = default_in(&s);
        let mut next = s.saved.clone();
        next.default = level;
        let saved = self.0.save(&next);
        if let Err(why) = &saved {
            if level > was {
                return Err(format!("{why}, so the level was not changed."));
            }
        }
        s.saved = next;
        s.damaged = false;
        drop(s);
        self.0
            .emit(EngineEvent::DefaultAccessChanged { access: level });
        Ok(saved
            .err()
            .map(|why| format!("{why}. The level holds until Galamay is closed.")))
    }

    /// Drops what was set for a connected program that is gone.
    pub(crate) fn forget(&self, chat: &str) {
        if chat.starts_with(PROGRAM_CHAT) {
            lock(&self.0).saved.chats.remove(chat);
        }
    }

    /// Sets the level of `chat`. The user's choice, made in the desktop app;
    /// `label` says how the chat reads there. Returns a note when the change
    /// could not be kept.
    pub fn set_level(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        level: AccessLevel,
    ) -> Result<Option<String>, String> {
        check_chat(chat)?;
        let mut s = lock(&self.0);
        // Saved now, the record would be sound again with full access for
        // every other chat.
        if s.damaged {
            return Err("The file of chat access levels could not be read. Set the default level in Settings first.".into());
        }
        let was = level_in(&s, chat);
        let mut next = s.saved.clone();
        if !next.chats.contains_key(chat) && next.chats.len() >= CHATS_MAX {
            return Err(format!(
                "{CHATS_MAX} chats already have their own level. Change the default level instead."
            ));
        }
        let rec = next.chats.entry(chat.to_owned()).or_default();
        rec.level = Some(level);
        if label.is_some() {
            rec.label = label;
        }
        let saved = self.0.save(&next);
        if let Err(why) = &saved {
            if level > was {
                return Err(format!("{why}, so the level was not changed."));
            }
        }
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        self.0.changed.notify_all();
        Ok(saved
            .err()
            .map(|why| format!("{why}. The level holds until Galamay is closed.")))
    }

    /// Switches a group of tools on or off in `chat`. The user's switch, in
    /// the desktop app: off tightens, on is refused when it cannot be saved.
    pub fn set_group(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        group: ToolGroup,
        on: bool,
    ) -> Result<Option<String>, String> {
        check_chat(chat)?;
        let mut s = lock(&self.0);
        if s.damaged {
            return Err("The file of chat access levels could not be read, so the tools stay off. Set the default level in Settings first.".into());
        }
        let mut off = off_in(&s, chat);
        if off.has(group) != on {
            return Ok(None);
        }
        off.set(group, on);
        let mut next = s.saved.clone();
        if !next.chats.contains_key(chat) && next.chats.len() >= CHATS_MAX {
            return Err(format!(
                "{CHATS_MAX} chats already have their own settings. Change the default level instead."
            ));
        }
        let rec = next.chats.entry(chat.to_owned()).or_default();
        rec.off = off.list();
        if label.is_some() {
            rec.label = label;
        }
        if rec.is_empty() {
            next.chats.remove(chat);
        }
        let saved = self.0.save(&next);
        if let Err(why) = &saved {
            if on {
                return Err(format!("{why}, so the tools stay off."));
            }
        }
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        self.0.changed.notify_all();
        Ok(saved
            .err()
            .map(|why| format!("{why}. The switch holds until Galamay is closed.")))
    }

    /// The words for the AI of the role `chat` has; empty without one.
    pub(crate) fn words_of(&self, chat: &str) -> String {
        lock(&self.0)
            .saved
            .chats
            .get(chat)
            .and_then(|r| r.role.as_ref())
            .map(|r| r.words.clone())
            .unwrap_or_default()
    }

    /// Gives `chat` a role: its level, its groups of tools and its words, in
    /// one step. `None` takes the role away, and the chat is back at the
    /// level of new chats with every group on. Plan mode stays as it is. The
    /// user's choice, made in the desktop app. Refused when it cannot be
    /// saved and lets the chat do more than before.
    pub fn set_role(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        role: Option<&crate::Role>,
    ) -> Result<Option<String>, String> {
        check_chat(chat)?;
        let mut s = lock(&self.0);
        if s.damaged {
            return Err("The file of chat access levels could not be read. Set the default level in Settings first.".into());
        }
        let was = (level_in(&s, chat), off_in(&s, chat));
        let mut next = s.saved.clone();
        if !next.chats.contains_key(chat) && next.chats.len() >= CHATS_MAX {
            return Err(format!(
                "{CHATS_MAX} chats already have their own settings. Change the default level instead."
            ));
        }
        let rec = next.chats.entry(chat.to_owned()).or_default();
        let mut off = GroupsOff::default();
        for g in role.map_or(&[][..], |r| &r.off) {
            off.set(*g, false);
        }
        rec.off = off.list();
        rec.level = role.map(|r| r.access);
        rec.role = role.map(|r| RoleOf {
            name: r.name.clone(),
            words: r.words.clone(),
        });
        if label.is_some() {
            rec.label = label;
        }
        if rec.is_empty() {
            next.chats.remove(chat);
        }
        let level = role.map_or(next.default, |r| r.access);
        let loosens = level > was.0 || was.1.list().into_iter().any(|g| !off.has(g));
        let saved = self.0.save(&next);
        if let Err(why) = &saved {
            if loosens {
                return Err(format!("{why}, so nothing was changed."));
            }
        }
        s.saved = next;
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        self.0.changed.notify_all();
        Ok(saved
            .err()
            .map(|why| format!("{why}. The role holds until Galamay is closed.")))
    }

    /// Turns plan mode on or off in `chat`. The user's switch, in the
    /// desktop app: on tightens, off is refused when it cannot be saved.
    pub fn set_plan(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        on: bool,
    ) -> Result<Option<String>, String> {
        check_chat(chat)?;
        // The switch approves nothing: a plan that waits when it goes off is
        // answered as ended.
        self.change_plan(chat, label, on, Answer::Ended, true, None)
    }

    fn change_plan(
        &self,
        chat: &str,
        label: Option<ChatLabel>,
        on: bool,
        answer: Answer,
        by_user: bool,
        // The plan the answer is for. It is looked for under the lock that
        // answers it, so a newer plan is never answered in its place.
        expect: Option<u64>,
    ) -> Result<Option<String>, String> {
        let mut s = lock(&self.0);
        if expect.is_some_and(|seq| !s.plans.get(chat).is_some_and(|p| p.waits_as(seq))) {
            return Err(PLAN_GONE.to_owned());
        }
        let was = s.saved.chats.get(chat).is_some_and(|r| r.plan);
        let mut next = s.saved.clone();
        if on {
            if !next.chats.contains_key(chat) && next.chats.len() >= CHATS_MAX {
                return Err(format!(
                    "{CHATS_MAX} chats already have their own level. Change the default level instead."
                ));
            }
            let rec = next.chats.entry(chat.to_owned()).or_default();
            rec.plan = true;
            if label.is_some() {
                rec.label = label;
            }
        } else if let Some(rec) = next.chats.get_mut(chat) {
            rec.plan = false;
            if rec.is_empty() {
                next.chats.remove(chat);
            }
        }
        // Plan mode never writes over a damaged record, which would give
        // every other chat full access: it holds until Galamay is closed.
        let damaged = s.damaged;
        let saved = if !damaged {
            self.0.save(&next)
        } else if by_user {
            Err("The file of chat access levels could not be read".into())
        } else {
            Ok(())
        };
        if let Err(why) = &saved {
            if !on && was && !damaged {
                return Err(format!("{why}, so plan mode was not ended."));
            }
        }
        s.saved = next;
        if !on {
            if let Some(sub) = s.plans.get(chat) {
                let _ = sub.answer.set(answer);
            }
        }
        let c = ceiling_in(&s, chat);
        drop(s);
        self.0.announce(chat, c);
        self.0.changed.notify_all();
        Ok(saved
            .err()
            .map(|why| format!("{why}. The switch holds until Galamay is closed.")))
    }

    /// How many chats are in plan mode.
    pub fn plans_on(&self) -> usize {
        lock(&self.0)
            .saved
            .chats
            .values()
            .filter(|r| r.plan)
            .count()
    }

    /// The plans the user has not answered, the oldest first.
    pub fn pending_plans(&self) -> Vec<PendingPlan> {
        let s = lock(&self.0);
        let mut v: Vec<PendingPlan> = s
            .plans
            .values()
            .filter(|p| p.answer.get().is_none())
            .map(|p| PendingPlan {
                chat: p.label.clone(),
                seq: p.seq,
                text: p.text.clone(),
                at: p.at,
            })
            .collect();
        v.sort_by_key(|p| p.seq);
        v
    }

    /// The user's answer to the plan `seq` of `chat`: Approve ends plan mode
    /// (the chat is back at its level), Reject keeps it on and sends `note`
    /// back to the AI. Refused when that plan is not waiting any more.
    pub fn answer_plan(
        &self,
        chat: &str,
        seq: u64,
        approve: bool,
        note: Option<&str>,
    ) -> Result<Option<String>, String> {
        let note: String = note
            .map(|n| n.trim().chars().take(PLAN_NOTE_MAX).collect())
            .unwrap_or_default();
        let result = if approve {
            // Ends plan mode, which also answers the plan: when that cannot
            // be kept, the plan stays waiting.
            self.change_plan(chat, None, false, Answer::Approved, true, Some(seq))?
        } else {
            let s = lock(&self.0);
            let Some(sub) = s.plans.get(chat).filter(|p| p.waits_as(seq)) else {
                return Err(PLAN_GONE.to_owned());
            };
            let _ = sub.answer.set(Answer::Rejected(note));
            None
        };
        self.0.emit(EngineEvent::PlanClosed {
            chat: chat.to_owned(),
            seq,
            approved: approve,
        });
        self.0.changed.notify_all();
        Ok(result)
    }

    /// Every chat that has a level or a plan switch of its own, with what
    /// the desktop app needs to show it. `open` says which chats a tab
    /// shows now, with their labels; those are listed too, at the level
    /// they have.
    pub fn list(&self, open: &[ChatLabel]) -> Vec<ChatAccess> {
        let s = lock(&self.0);
        let mut rows: BTreeMap<String, ChatAccess> = BTreeMap::new();
        for (chat, rec) in &s.saved.chats {
            rows.insert(
                chat.clone(),
                ChatAccess {
                    chat: rec.label.clone().unwrap_or_else(|| ChatLabel {
                        chat: chat.clone(),
                        ..ChatLabel::default()
                    }),
                    access: level_in(&s, chat),
                    own: rec.level.is_some(),
                    plan: rec.plan,
                    off: off_in(&s, chat).list(),
                    role: rec.role.as_ref().map(|r| r.name.clone()),
                    open: false,
                    asked: asked_in(&s, chat),
                },
            );
        }
        for label in open {
            if label.chat.is_empty() {
                continue;
            }
            let rec = s.saved.chats.get(&label.chat);
            rows.insert(
                label.chat.clone(),
                ChatAccess {
                    chat: label.clone(),
                    access: level_in(&s, &label.chat),
                    own: rec.is_some_and(|r| r.level.is_some()),
                    plan: rec.is_some_and(|r| r.plan),
                    off: off_in(&s, &label.chat).list(),
                    role: rec.and_then(|r| r.role.as_ref()).map(|r| r.name.clone()),
                    open: true,
                    asked: asked_in(&s, &label.chat),
                },
            );
        }
        rows.into_values().collect()
    }

    /// Ends every wait for a plan: the engine is closing.
    pub fn close(&self) {
        let mut s = lock(&self.0);
        s.closed = true;
        drop(s);
        self.0.changed.notify_all();
    }
}

/// A chat id the record accepts: the extension's ids are short and plain; a
/// longer or odd one is not stored.
fn check_chat(chat: &str) -> Result<(), String> {
    if chat.is_empty() || chat.chars().count() > 256 || chat.chars().any(char::is_control) {
        return Err("This chat has no id to keep a level for.".to_owned());
    }
    Ok(())
}

/// What a plan call gives back to the AI.
pub(crate) enum PlanReply {
    /// Show this text as the result; the call went well.
    Text(String),
    /// Show this text as an error.
    Fail(String),
}

impl ChatGuard {
    /// What may run in `chat` now.
    pub(crate) fn ceiling_of(&self, chat: &str) -> Ceiling {
        ceiling_in(&lock(&self.0), chat)
    }

    /// `plan.enter`: plan mode on. Allowed to the AI because it only
    /// tightens; only the user can end it.
    pub(crate) fn enter_plan(&self, chat: &str, label: &ChatLabel) -> PlanReply {
        if check_chat(chat).is_err() {
            return PlanReply::Fail(
                "This chat has no id, so plan mode cannot be turned on.".into(),
            );
        }
        if self.ceiling_of(chat).plan {
            return PlanReply::Text(
                "Plan mode is already on in this chat. Send your plan with plan.submit.".into(),
            );
        }
        let controls = ChatControls(self.0.clone());
        match controls.change_plan(chat, Some(label.clone()), true, Answer::Ended, false, None) {
            Ok(_) => PlanReply::Text(
                "Plan mode is on in this chat: only tools that read run. Look at what you need, then send your plan with plan.submit."
                    .into(),
            ),
            Err(why) => PlanReply::Fail(why),
        }
    }

    /// `plan.submit`: sends the plan to the user and waits for the answer.
    /// Stops waiting when one of `stops` is set or the engine closes.
    pub(crate) fn submit_plan(
        &self,
        chat: &str,
        label: &ChatLabel,
        text: &str,
        stops: &[&AtomicBool],
    ) -> PlanReply {
        let waited = Arc::new(OnceLock::new());
        let seq = {
            let mut s = lock(&self.0);
            if !ceiling_in(&s, chat).plan {
                return PlanReply::Fail(
                    "Plan mode is not on in this chat, so there is no plan to send. Go on with the work the user asked for."
                        .into(),
                );
            }
            let seq = s.next_seq;
            s.next_seq += 1;
            let new = Submission {
                seq,
                label: label.clone(),
                text: text.to_owned(),
                at: crate::taskstore::now_ms(),
                answer: waited.clone(),
            };
            take_place(&mut s, chat, new);
            seq
        };
        self.0.changed.notify_all();
        self.0.emit(EngineEvent::PlanSubmitted {
            chat: label.clone(),
            seq,
            text: text.to_owned(),
        });
        let mut s = lock(&self.0);
        let answer = loop {
            if s.closed || stops.iter().any(|f| f.load(Ordering::SeqCst)) {
                let _ = waited.set(Answer::Stopped);
            }
            if let Some(a) = waited.get() {
                break a.clone();
            }
            let (guard, _) = self
                .0
                .changed
                .wait_timeout(s, POLL)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            s = guard;
        };
        // A plan is forgotten once its answer was given to the AI.
        if s.plans.get(chat).is_some_and(|p| p.seq == seq) {
            s.plans.remove(chat);
        }
        drop(s);
        if matches!(answer, Answer::Stopped | Answer::Ended | Answer::Replaced) {
            self.0.emit(EngineEvent::PlanClosed {
                chat: chat.to_owned(),
                seq,
                approved: false,
            });
        }
        match answer {
            Answer::Approved => PlanReply::Text(
                "The user approved your plan. Plan mode is over in this chat: go ahead with the work."
                    .into(),
            ),
            Answer::Rejected(note) if note.is_empty() => PlanReply::Text(
                "The user did not approve your plan. Plan mode is still on: change the plan and send it again with plan.submit."
                    .into(),
            ),
            Answer::Rejected(note) => PlanReply::Text(format!(
                "The user did not approve your plan, and wrote: {note}\nPlan mode is still on: change the plan and send it again with plan.submit."
            )),
            Answer::Ended => PlanReply::Text(
                "The user turned plan mode off without answering your plan. Wait for what they say next."
                    .into(),
            ),
            Answer::Replaced => PlanReply::Fail("A newer plan took the place of this one.".into()),
            Answer::Stopped => PlanReply::Fail("The task was stopped while the plan waited.".into()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::thread;

    fn label(chat: &str) -> ChatLabel {
        ChatLabel {
            chat: chat.into(),
            site: Some("chatgpt".into()),
            site_name: Some("ChatGPT".into()),
            title: None,
            model: None,
        }
    }

    fn text(r: PlanReply) -> String {
        match r {
            PlanReply::Text(t) | PlanReply::Fail(t) => t,
        }
    }

    #[test]
    fn a_new_chat_has_full_access_until_the_user_says_otherwise() {
        let c = ChatControls::in_memory();
        assert_eq!(c.level_of("a"), AccessLevel::Full);
        assert_eq!(c.ceiling_of("a").access, AccessLevel::Full);
        assert!(!c.ceiling_of("a").plan);
        c.set_default(AccessLevel::ReadOnly).unwrap();
        assert_eq!(c.level_of("a"), AccessLevel::ReadOnly);
        c.set_level("b", None, AccessLevel::ReadWrite).unwrap();
        assert_eq!(c.level_of("b"), AccessLevel::ReadWrite);
        assert_eq!(
            c.level_of("a"),
            AccessLevel::ReadOnly,
            "others keep the default"
        );
    }

    #[test]
    fn the_record_is_kept_and_a_damaged_one_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let (c, w) = ChatControls::open(dir.path(), None);
        assert!(w.is_none());
        c.set_level("chat-1", Some(label("chat-1")), AccessLevel::ReadOnly)
            .unwrap();
        c.set_plan("chat-2", None, true).unwrap();
        c.set_default(AccessLevel::ReadWrite).unwrap();
        let (c, w) = ChatControls::open(dir.path(), None);
        assert!(w.is_none());
        assert_eq!(c.level_of("chat-1"), AccessLevel::ReadOnly);
        assert_eq!(c.level_of("other"), AccessLevel::ReadWrite);
        assert!(c.ceiling_of("chat-2").plan);
        assert_eq!(c.ceiling_of("chat-2").access, AccessLevel::ReadOnly);
        // A file that cannot be read: every chat without a level of its own
        // is read only until the user sets the default again.
        std::fs::write(dir.path().join(CHAT_ACCESS_FILE), "{ not json").unwrap();
        let (c, w) = ChatControls::open(dir.path(), None);
        assert!(w.is_some());
        assert_eq!(c.level_of("anything"), AccessLevel::ReadOnly);
        assert_eq!(c.default_level(), AccessLevel::ReadOnly);
        // Which tools were off is lost too, so none is on.
        let k = c.ceiling_of("anything");
        for tool in ["web.fetch", "git.status", "proc.read", "sqlite.query"] {
            assert!(!k.allows(tool, &serde_json::Value::Null), "{tool}");
        }
        assert!(k.allows("fs.read", &serde_json::Value::Null));
        assert!(c.set_group("anything", None, ToolGroup::Web, true).is_err());
        // Nothing the AI does writes over the damaged file: no question
        // lowers a chat, and plan mode it turns on is held in memory only.
        let by = c.ceiling_of("asker");
        assert!(c.lend("chat-3", None, by, "chat-1").is_err());
        assert!(matches!(
            c.view().enter_plan("chat-3", &label("chat-3")),
            PlanReply::Text(_)
        ));
        assert!(c.ceiling_of("chat-3").plan);
        // Nor does what the user sets for one chat: only the default does.
        assert!(c.set_level("chat-4", None, AccessLevel::Full).is_err());
        assert_eq!(c.level_of("chat-4"), AccessLevel::ReadOnly);
        for on in [false, true] {
            let note = c.set_plan("chat-3", None, on).unwrap();
            assert!(note.is_some_and(|n| n.contains("until Galamay is closed")));
            assert_eq!(c.ceiling_of("chat-3").plan, on);
        }
        let file = std::fs::read_to_string(dir.path().join(CHAT_ACCESS_FILE)).unwrap();
        assert_eq!(file, "{ not json");
        c.set_default(AccessLevel::Full).unwrap();
        assert!(c.ceiling_of("anything").off.is_empty());
        assert_eq!(c.level_of("anything"), AccessLevel::Full);
    }

    #[test]
    fn plan_mode_limits_a_chat_to_reads_whatever_its_level() {
        let c = ChatControls::in_memory();
        assert!(
            c.ceiling_of("a")
                .allows("proc.run", &serde_json::Value::Null)
        );
        c.set_plan("a", None, true).unwrap();
        let k = c.ceiling_of("a");
        assert!(k.plan);
        assert!(
            k.allows("fs.read", &serde_json::Value::Null)
                && k.allows("plan.submit", &serde_json::Value::Null)
        );
        assert!(
            !k.allows("fs.write", &serde_json::Value::Null)
                && !k.allows("proc.run", &serde_json::Value::Null)
                && !k.allows("mcp.x.y", &serde_json::Value::Null)
        );
        assert!(k.refusal("fs.write").contains("plan mode"));
        // The level is kept underneath and comes back.
        assert_eq!(c.level_of("a"), AccessLevel::Full);
        c.set_plan("a", None, false).unwrap();
        assert!(
            c.ceiling_of("a")
                .allows("proc.run", &serde_json::Value::Null)
        );
    }

    #[test]
    fn the_ai_can_turn_plan_mode_on_and_has_no_call_to_end_it() {
        let c = ChatControls::in_memory();
        let v = c.view();
        assert!(text(v.enter_plan("a", &label("a"))).contains("Plan mode is on"));
        assert!(c.ceiling_of("a").plan);
        assert!(text(v.enter_plan("a", &label("a"))).contains("already on"));
        // The view reads the limit; the only other things it does are
        // entering plan mode and sending a plan (checked below).
        assert!(v.ceiling_of("a").plan);
        assert!(
            !v.ceiling_of("a")
                .allows("fs.write", &serde_json::Value::Null)
        );
    }

    #[test]
    fn a_plan_waits_for_the_user_and_approval_ends_plan_mode() {
        let c = ChatControls::in_memory();
        c.set_level("a", None, AccessLevel::ReadWrite).unwrap();
        c.set_plan("a", None, true).unwrap();
        let v = c.view();
        let stop = Arc::new(AtomicBool::new(false));
        let (v2, s2) = (v.clone(), stop.clone());
        let t =
            thread::spawn(move || v2.submit_plan("a", &label("a"), "1. read\n2. write", &[&s2]));
        let seq = loop {
            if let Some(p) = c.pending_plans().first() {
                assert_eq!(p.text, "1. read\n2. write");
                assert_eq!(p.chat.chat, "a");
                break p.seq;
            }
            thread::sleep(Duration::from_millis(5));
        };
        // Still plan mode while it waits.
        assert!(c.ceiling_of("a").plan);
        c.answer_plan("a", seq, true, None).unwrap();
        assert!(text(t.join().unwrap()).contains("approved"));
        let k = c.ceiling_of("a");
        assert!(!k.plan);
        assert_eq!(
            k.access,
            AccessLevel::ReadWrite,
            "back at the previous level"
        );
        assert!(c.pending_plans().is_empty());
        assert!(
            c.answer_plan("a", seq, true, None).is_err(),
            "answered once"
        );
    }

    #[test]
    fn a_rejected_plan_keeps_plan_mode_and_brings_the_note_back() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        let v = c.view();
        let stop = Arc::new(AtomicBool::new(false));
        let (v2, s2) = (v.clone(), stop.clone());
        let t = thread::spawn(move || v2.submit_plan("a", &label("a"), "plan", &[&s2]));
        let seq = loop {
            if let Some(p) = c.pending_plans().first() {
                break p.seq;
            }
            thread::sleep(Duration::from_millis(5));
        };
        c.answer_plan("a", seq, false, Some("  leave the config alone  "))
            .unwrap();
        let said = text(t.join().unwrap());
        assert!(said.contains("did not approve"), "{said}");
        assert!(said.contains("leave the config alone"), "{said}");
        assert!(c.ceiling_of("a").plan, "plan mode stays on");
    }

    /// A plan whose answer the AI has not read yet, as it lies between the
    /// user's answer and the waiting call picking it up.
    fn waiting_plan(c: &ChatControls, chat: &str, seq: u64) {
        lock(&c.0).plans.insert(
            chat.into(),
            Submission {
                seq,
                label: label(chat),
                text: "a plan".into(),
                at: 0,
                answer: Arc::default(),
            },
        );
    }

    fn answer_in(c: &ChatControls, chat: &str) -> Option<Answer> {
        lock(&c.0).plans[chat].answer.get().cloned()
    }

    #[test]
    fn an_answer_to_another_plan_leaves_the_waiting_one() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        waiting_plan(&c, "a", 7);
        for approve in [true, false] {
            let why = c.answer_plan("a", 6, approve, Some("no")).unwrap_err();
            assert!(why.contains("already answered or taken back"), "{why}");
        }
        assert_eq!(answer_in(&c, "a"), None);
        assert!(c.ceiling_of("a").plan);
    }

    /// The window showed plan 7, and plan 8 took its place before the answer
    /// was written.
    #[test]
    fn an_approval_is_never_given_to_a_newer_plan() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        waiting_plan(&c, "a", 8);
        let why = c
            .change_plan("a", None, false, Answer::Approved, true, Some(7))
            .unwrap_err();
        assert!(why.contains("already answered or taken back"), "{why}");
        assert_eq!(answer_in(&c, "a"), None);
        assert!(c.ceiling_of("a").plan, "plan mode stays on");
        assert_eq!(c.pending_plans().len(), 1);
    }

    /// The switch in the app turns plan mode off without any plan being
    /// shown: the waiting one is not approved by that.
    #[test]
    fn switching_plan_mode_off_approves_no_plan() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        waiting_plan(&c, "a", 7);
        c.set_plan("a", None, false).unwrap();
        assert_eq!(answer_in(&c, "a"), Some(Answer::Ended));
        assert!(c.answer_plan("a", 7, true, None).is_err());
    }

    /// A plan that replaced another is closed by its own number.
    #[test]
    fn the_newer_plan_is_closed_when_it_is_answered() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, mut events) = tokio::sync::broadcast::channel(64);
        let shared = Shared::new(
            Arc::new(crate::clock::ManualClock::new()),
            crate::config::Limits::default(),
            // No socket is opened: the port is only a name here.
            1,
            "9.9.9-test".into(),
            crate::pairing::Pairing::load(dir.path()).0,
            crate::taskstore::TaskStore::open(dir.path()).0,
            tx,
        );
        let (c, _) = ChatControls::open(dir.path(), Some(Arc::new(shared)));
        c.set_plan("a", None, true).unwrap();
        let submit = |text: &'static str| {
            let v = c.view();
            thread::spawn(move || self::text(v.submit_plan("a", &label("a"), text, &[])))
        };
        let shown = |text: &str| loop {
            if let Some(p) = c.pending_plans().first().filter(|p| p.text == text) {
                break p.seq;
            }
            thread::sleep(Duration::from_millis(5));
        };
        let first = submit("one");
        let old = shown("one");
        let second = submit("two");
        let new = shown("two");
        assert!(first.join().unwrap().contains("newer plan"));
        assert!(c.answer_plan("a", old, true, None).is_err());
        assert!(c.ceiling_of("a").plan);
        c.answer_plan("a", new, true, None).unwrap();
        assert!(second.join().unwrap().contains("approved"));
        let mut closed = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let EngineEvent::PlanClosed { seq, approved, .. } = event {
                closed.push((seq, approved));
            }
        }
        closed.sort_unstable();
        assert_eq!(closed, [(old, false), (new, true)]);
    }

    /// The user rejects a plan with a note, and a newer plan of the chat
    /// takes its place before the call that waits for it has looked.
    #[test]
    fn a_rejection_is_not_lost_when_a_newer_plan_follows_at_once() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        let v = c.view();
        let first = thread::spawn(move || text(v.submit_plan("a", &label("a"), "one", &[])));
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while c.pending_plans().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "the plan never waited"
            );
            thread::sleep(Duration::from_millis(5));
        }
        {
            // Under one lock, so the first call cannot look in between.
            let mut s = lock(&c.0);
            let answer = s.plans["a"].answer.clone();
            answer
                .set(Answer::Rejected("smaller steps".into()))
                .unwrap();
            let newer = Submission {
                seq: s.next_seq,
                label: label("a"),
                text: "two".into(),
                at: 0,
                answer: Arc::default(),
            };
            take_place(&mut s, "a", newer);
        }
        c.0.changed.notify_all();
        let said = first.join().unwrap();
        assert!(said.contains("wrote: smaller steps"), "{said}");
        assert_eq!(c.pending_plans().len(), 1, "the newer plan still waits");
    }

    #[test]
    fn an_answer_that_was_given_is_not_changed_by_what_comes_after_it() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        waiting_plan(&c, "a", 7);
        c.answer_plan("a", 7, false, Some("no")).unwrap();
        let rejected = Some(Answer::Rejected("no".into()));
        assert_eq!(answer_in(&c, "a"), rejected);
        assert!(c.answer_plan("a", 7, true, None).is_err());
        assert!(c.ceiling_of("a").plan, "plan mode stays on");
        c.set_plan("a", None, false).unwrap();
        assert_eq!(answer_in(&c, "a"), rejected);
        // A newer plan takes its place; the old answer was not undone.
        c.set_plan("a", None, true).unwrap();
        let stop = AtomicBool::new(true);
        let said = text(c.view().submit_plan("a", &label("a"), "two", &[&stop]));
        assert!(said.contains("stopped"), "{said}");
        assert!(c.pending_plans().is_empty());
    }

    #[test]
    fn a_damaged_record_is_not_written_over_when_a_lent_chat_changes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CHAT_ACCESS_FILE);
        let (c, _) = ChatControls::open(dir.path(), None);
        c.set_level("a", None, AccessLevel::ReadWrite).unwrap();
        let by = Ceiling {
            access: AccessLevel::ReadOnly,
            plan: false,
            off: GroupsOff::default(),
            lent: false,
        };
        c.lend("a", None, by, "chat-1").unwrap();
        std::fs::write(&file, "damaged").unwrap();
        let (damaged, warning) = ChatControls::open(dir.path(), None);
        assert!(warning.is_some());
        // What a question left is put into the damaged run by hand, as the
        // damaged record itself holds nothing.
        lock(&damaged.0).saved = lock(&c.0).saved.clone();
        damaged.carry("a", "b", None).unwrap();
        assert!(damaged.lent_to("b").is_some(), "the new name is held too");
        assert!(damaged.give_back("b"));
        assert!(damaged.lent_to("b").is_none());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "damaged");
    }

    #[test]
    fn a_plan_outside_plan_mode_is_refused_and_a_stop_ends_the_wait() {
        let c = ChatControls::in_memory();
        let v = c.view();
        let stop = AtomicBool::new(false);
        assert!(matches!(
            v.submit_plan("a", &label("a"), "x", &[&stop]),
            PlanReply::Fail(_)
        ));
        c.set_plan("a", None, true).unwrap();
        stop.store(true, Ordering::SeqCst);
        let r = v.submit_plan("a", &label("a"), "x", &[&stop]);
        assert!(text(r).contains("stopped"));
        assert!(c.pending_plans().is_empty());
        assert!(c.ceiling_of("a").plan, "a stop does not end plan mode");
    }

    #[test]
    fn the_user_turning_plan_mode_off_ends_the_wait_and_a_newer_plan_replaces() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        let v = c.view();
        let stop = Arc::new(AtomicBool::new(false));
        let (v2, s2) = (v.clone(), stop.clone());
        let first = thread::spawn(move || v2.submit_plan("a", &label("a"), "one", &[&s2]));
        while c.pending_plans().is_empty() {
            thread::sleep(Duration::from_millis(5));
        }
        let (v3, s3) = (v.clone(), stop.clone());
        let second = thread::spawn(move || v3.submit_plan("a", &label("a"), "two", &[&s3]));
        let first_said = text(first.join().unwrap());
        assert!(first_said.contains("newer plan"), "{first_said}");
        while c.pending_plans().first().is_none_or(|p| p.text != "two") {
            thread::sleep(Duration::from_millis(5));
        }
        c.set_plan("a", None, false).unwrap();
        let said = text(second.join().unwrap());
        assert!(said.contains("turned plan mode off"), "{said}");
    }

    #[test]
    fn a_change_that_cannot_be_saved_never_loosens() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = ChatControls::open(dir.path(), None);
        c.set_level("a", None, AccessLevel::ReadOnly).unwrap();
        // The data folder goes away: nothing can be written.
        drop(dir);
        let r = c.set_level("a", None, AccessLevel::Full);
        assert!(r.is_err(), "a raise that is not kept is refused");
        assert_eq!(c.level_of("a"), AccessLevel::ReadOnly);
        // A tightening holds for this run and says it was not kept.
        c.set_default(AccessLevel::Full).ok();
        let note = c.set_level("b", None, AccessLevel::ReadOnly).unwrap();
        assert!(note.is_some());
        assert_eq!(c.level_of("b"), AccessLevel::ReadOnly);
        c.set_plan("a", None, true).unwrap();
        assert!(c.ceiling_of("a").plan);
        assert!(c.set_plan("a", None, false).is_err());
        assert!(c.ceiling_of("a").plan);
        // A question cannot lower a chat that would not be kept; what one
        // already left goes with the conversation, kept or not.
        let by = c.ceiling_of("b");
        assert!(c.lend("d", None, by, "chat-1").is_err());
        assert!(c.lent_to("d").is_none());
        lock(&c.0).saved.chats.entry("e".into()).or_default().lent = Some(Lent {
            access: AccessLevel::ReadOnly,
            plan: false,
            off: Vec::new(),
            from: "chat-1".into(),
        });
        assert!(c.carry("e", "f", None).is_err());
        assert_eq!(
            c.lent_to("f").map(|l| l.access),
            Some(AccessLevel::ReadOnly)
        );
    }

    #[test]
    fn the_list_names_open_chats_and_those_with_a_record() {
        let c = ChatControls::in_memory();
        c.set_level("kept", Some(label("kept")), AccessLevel::ReadOnly)
            .unwrap();
        let rows = c.list(&[label("live")]);
        assert_eq!(rows.len(), 2);
        let live = rows.iter().find(|r| r.chat.chat == "live").unwrap();
        assert!(live.open && !live.own && live.access == AccessLevel::Full);
        let kept = rows.iter().find(|r| r.chat.chat == "kept").unwrap();
        assert!(!kept.open && kept.own && kept.access == AccessLevel::ReadOnly);
    }

    #[test]
    fn a_chat_without_an_id_keeps_nothing() {
        let c = ChatControls::in_memory();
        assert!(c.set_level("", None, AccessLevel::ReadOnly).is_err());
        assert!(c.set_plan("a\nb", None, true).is_err());
        assert!(matches!(
            c.view().enter_plan("", &label("")),
            PlanReply::Fail(_)
        ));
    }

    /// A file that names no default level means full access, and one that
    /// cannot be read at all counts as damaged.
    #[test]
    fn a_record_without_a_default_is_full_and_one_that_cannot_be_read_fails_closed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CHAT_ACCESS_FILE);
        std::fs::write(&file, "{\"chats\":{}}").unwrap();
        let (c, w) = ChatControls::open(dir.path(), None);
        assert!(w.is_none());
        assert_eq!(c.default_level(), AccessLevel::Full);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let (c, w) = ChatControls::open(dir.path(), None);
        assert!(w.unwrap().contains("could not be read"));
        assert_eq!(c.default_level(), AccessLevel::ReadOnly);
        // What the app logs shows nothing of the chats.
        assert_eq!(format!("{c:?}"), "ChatControls { .. }");
        assert_eq!(format!("{:?}", c.view()), "ChatGuard { .. }");
    }

    #[test]
    fn a_question_in_plan_mode_is_refused_with_its_reason() {
        let c = ChatControls::in_memory();
        c.set_plan("a", None, true).unwrap();
        let k = c.ceiling_of("a");
        assert!(!k.allows("chat.ask", &serde_json::Value::Null));
        assert!(k.allows("chat.list", &serde_json::Value::Null));
        assert!(
            k.refusal("chat.ask")
                .contains("no question goes to another chat")
        );
    }

    /// A second question never gives the asked chat more than the first left.
    #[test]
    fn a_later_question_never_raises_what_an_earlier_one_left() {
        let c = ChatControls::in_memory();
        c.set_level("asker", None, AccessLevel::ReadWrite).unwrap();
        c.set_plan("asker", None, true).unwrap();
        c.set_group("asker", None, ToolGroup::Web, false).unwrap();
        let strict = c.ceiling_of("asker");
        assert!(c.lend("b", None, strict, "chat-1").unwrap().is_none());
        let loose = c.ceiling_of("free");
        let was = c.lend("b", Some(label("b")), loose, "chat-2").unwrap();
        assert!(was.is_some_and(|l| l.from == "chat-1"));
        let k = c.ceiling_of("b");
        assert!(k.plan && k.lent);
        assert_eq!(k.access, AccessLevel::ReadOnly);
        assert!(k.off.has(ToolGroup::Web));
        assert!(k.refusal("proc.run").contains("asked by another chat"));
        assert_eq!(c.lent_to("b").unwrap().from, "chat-2");
        // A chat that was asked and never set up is not in the user's list
        // of chats with settings, and is gone once given back.
        assert!(!c.has_record("b"));
        assert!(c.give_back("b"));
        assert!(!c.give_back("b"));
        assert!(!lock(&c.0).saved.chats.contains_key("b"));
        c.take_back("nobody", None);
        assert!(c.carry("nobody", "c", None).is_ok());
        assert!(!lock(&c.0).saved.chats.contains_key("c"));
        assert!(c.lend("", None, loose, "chat-1").is_err());
        // Settings of the user's own stay when the chat is given back.
        c.set_level("d", Some(label("d")), AccessLevel::Full)
            .unwrap();
        c.lend("d", None, strict, "chat-1").unwrap();
        assert!(c.give_back("d"));
        assert_eq!(c.level_of("d"), AccessLevel::Full);
        assert_eq!(c.kept_label("d"), Some(label("d")));
    }

    /// The record holds a limited number of chats: a chat that is in it can
    /// still be changed, a new one is refused.
    #[test]
    fn no_more_chats_than_the_record_holds_get_settings_of_their_own() {
        let c = ChatControls::in_memory();
        for n in 0..CHATS_MAX {
            c.set_level(&format!("chat{n}"), None, AccessLevel::ReadWrite)
                .unwrap();
        }
        let role = crate::Role {
            name: "Reader".into(),
            words: "Only read.".into(),
            access: AccessLevel::ReadOnly,
            off: Vec::new(),
        };
        let by = c.ceiling_of("chat0");
        for refused in [
            c.lend("new", None, by, "chat-1").map(|_| None),
            c.set_level("new", None, AccessLevel::ReadOnly),
            c.set_group("new", None, ToolGroup::Web, false),
            c.set_role("new", None, Some(&role)),
            c.set_plan("new", None, true),
        ] {
            let why = refused.unwrap_err();
            assert!(
                why.contains("already have") || why.contains("have settings"),
                "{why}"
            );
        }
        assert!(matches!(
            c.view().enter_plan("new", &label("new")),
            PlanReply::Fail(_)
        ));
        assert!(c.set_level("chat0", None, AccessLevel::ReadOnly).is_ok());
        assert!(c.set_group("chat0", None, ToolGroup::Web, false).is_ok());
        assert!(c.set_role("chat1", None, Some(&role)).is_ok());
        assert!(c.set_plan("chat2", None, true).is_ok());
        assert!(!c.has_record("new"));
    }

    /// The record cannot be written: what tightens holds for this run with a
    /// note, what loosens is refused.
    #[test]
    fn a_record_that_cannot_be_written_takes_only_what_tightens() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = ChatControls::open(dir.path(), None);
        c.set_default(AccessLevel::ReadWrite).unwrap();
        c.set_group("a", None, ToolGroup::Web, false).unwrap();
        c.set_group("a", None, ToolGroup::Git, false).unwrap();
        std::fs::remove_file(dir.path().join(CHAT_ACCESS_FILE)).unwrap();
        std::fs::create_dir_all(dir.path().join(CHAT_ACCESS_FILE).join("x")).unwrap();
        assert!(
            c.set_default(AccessLevel::Full)
                .unwrap_err()
                .contains("not changed")
        );
        // Switched back on: refused. Off: it holds, and the user is told.
        let why = c.set_group("a", None, ToolGroup::Web, true).unwrap_err();
        assert!(why.contains("tools stay off"), "{why}");
        let note = c.set_group("a", None, ToolGroup::Computer, false).unwrap();
        assert!(note.unwrap().contains("until Galamay is closed"));
        assert_eq!(c.set_group("a", None, ToolGroup::Computer, false), Ok(None));
        let loose = crate::Role {
            name: "All".into(),
            words: String::new(),
            access: AccessLevel::Full,
            off: Vec::new(),
        };
        let why = c.set_role("a", None, Some(&loose)).unwrap_err();
        assert!(why.contains("nothing was changed"), "{why}");
        let strict = crate::Role {
            name: "Read".into(),
            words: "Read.".into(),
            access: AccessLevel::ReadOnly,
            off: vec![ToolGroup::Web, ToolGroup::Git, ToolGroup::Computer],
        };
        let note = c.set_role("a", None, Some(&strict)).unwrap();
        assert!(note.unwrap().contains("The role holds"));
        assert_eq!(c.level_of("a"), AccessLevel::ReadOnly);
        // Plan mode that is not on: switching it off changes nothing loose.
        let note = c.set_plan("b", None, false).unwrap();
        assert!(note.unwrap().contains("until Galamay is closed"));
    }

    #[test]
    fn a_role_taken_away_from_a_chat_with_nothing_else_leaves_no_record() {
        let c = ChatControls::in_memory();
        let role = crate::Role {
            name: "Reader".into(),
            words: "Only read.".into(),
            access: AccessLevel::ReadOnly,
            off: vec![ToolGroup::Web],
        };
        assert!(c.set_role("", None, Some(&role)).is_err());
        assert!(c.set_group("", None, ToolGroup::Web, false).is_err());
        c.set_role("a", Some(label("a")), Some(&role)).unwrap();
        assert_eq!(c.words_of("a"), "Only read.");
        let rows = c.list(&[label("a"), label("")]);
        assert_eq!(rows.len(), 1, "a tab without a chat id is not listed");
        assert_eq!(rows[0].role.as_deref(), Some("Reader"));
        c.set_role("a", None, None).unwrap();
        assert!(!c.has_record("a"));
        assert_eq!(c.words_of("a"), "");
        // A connected program's settings go with it; a chat's stay.
        c.set_level("a", None, AccessLevel::ReadOnly).unwrap();
        c.forget("a");
        assert!(c.has_record("a"));
        // A chat without a name is listed by its id.
        assert_eq!(c.list(&[])[0].chat.chat, "a");
    }

    #[test]
    fn a_damaged_record_takes_no_role() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(CHAT_ACCESS_FILE), "no").unwrap();
        let (c, _) = ChatControls::open(dir.path(), None);
        assert!(c.set_role("a", None, None).is_err());
        assert!(c.set_group("a", None, ToolGroup::Web, false).is_err());
    }

    /// Plans of two chats wait in the order they came; a plan that was
    /// answered is not answered again, a rejection without a note says so,
    /// and closing the engine ends the wait.
    #[test]
    fn plans_are_answered_once_and_end_with_the_engine() {
        let c = ChatControls::in_memory();
        let v = c.view();
        let submit = |chat: &'static str| {
            c.set_plan(chat, None, true).unwrap();
            let v = v.clone();
            thread::spawn(move || text(v.submit_plan(chat, &label(chat), "1. Read.", &[])))
        };
        let waiting = |n: usize| {
            for _ in 0..500 {
                if c.pending_plans().len() == n {
                    return c.pending_plans();
                }
                thread::sleep(Duration::from_millis(10));
            }
            panic!("no plan");
        };
        let first = submit("a");
        waiting(1);
        let second = submit("b");
        let plans = waiting(2);
        assert_eq!(plans[0].chat.chat, "a");
        c.answer_plan("a", plans[0].seq, false, None).unwrap();
        assert!(
            first
                .join()
                .unwrap()
                .contains("did not approve your plan. Plan mode")
        );
        let late = c.answer_plan("a", plans[0].seq, true, None).unwrap_err();
        assert!(late.contains("already answered"), "{late}");
        c.close();
        assert!(second.join().unwrap().contains("stopped"));
    }

    /// Approval ends plan mode first: when that cannot be written, the plan
    /// goes on waiting.
    #[test]
    fn a_plan_stays_waiting_when_plan_mode_cannot_be_ended() {
        let dir = tempfile::tempdir().unwrap();
        let (c, _) = ChatControls::open(dir.path(), None);
        c.set_plan("a", None, true).unwrap();
        let v = c.view();
        let waits = thread::spawn(move || text(v.submit_plan("a", &label("a"), "1.", &[])));
        let mut seq = None;
        for _ in 0..500 {
            seq = c.pending_plans().first().map(|p| p.seq);
            if seq.is_some() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let file = dir.path().join(CHAT_ACCESS_FILE);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("x")).unwrap();
        let why = c.answer_plan("a", seq.unwrap(), true, None).unwrap_err();
        assert!(why.contains("plan mode was not ended"), "{why}");
        assert_eq!(c.pending_plans().len(), 1);
        assert!(c.ceiling_of("a").plan);
        c.close();
        waits.join().unwrap();
    }
}

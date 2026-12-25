//! What Galamay keeps for the messages it sends by itself (section 12):
//! the schedules, the chats whose ended processes the AI is told of, and the
//! messages sent in the last day, which the limits count. All of it is one
//! file of the data folder, written before a message goes out, so a restart
//! neither sends one twice nor starts the limits again.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use galamay_protocol::wire::ChatLabel;
use serde::{Deserialize, Serialize};

use crate::liststore::free_name;
use crate::schedule::{LastRun, MAX_SCHEDULES, Progress, When, check_words};

/// The file in the data folder.
pub const UNATTENDED_FILE: &str = "unattended.json";
const DAMAGED_FILE: &str = "unattended.damaged.json";
/// Larger than any record the rules allow.
const FILE_MAX_BYTES: u64 = 4 * 1024 * 1024;

/// The least time between two such messages in one chat.
pub(crate) const MIN_GAP_MS: i64 = 60 * 1000;
/// The most in one chat in 24 hours.
pub(crate) const MAX_PER_CHAT_DAY: usize = 24;
/// The most in all chats in 24 hours.
pub(crate) const MAX_PER_DAY: usize = 60;
/// The most process updates one chat gets before the user writes in it or
/// answers an approval of it.
pub(crate) const MAX_IN_A_ROW: u8 = 5;
const DAY_MS: i64 = 24 * 3600 * 1000;
/// The times a clock can give: from 1970 to the end of the year 9999.
const TIMES: std::ops::RangeInclusive<i64> = 0..=253_402_300_799_999;

/// One schedule as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Schedule {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    pub chat: ChatLabel,
    pub when: When,
    #[serde(default)]
    pub progress: Progress,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub failures: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<LastRun>,
}

impl Schedule {
    /// The rules one is held to when the user saves it, apart from those on
    /// what is there at that moment.
    fn valid(&self) -> bool {
        !self.id.is_empty()
            && !self.chat.chat.is_empty()
            // A connected program's chat has no page to type into.
            && !self.chat.chat.starts_with(crate::chatctl::PROGRAM_CHAT)
            && self.text.is_some() != self.prompt.is_some()
            && check_words(&self.name, self.text.as_deref()).is_ok()
            && self.when.check().is_ok()
            && TIMES.contains(&self.progress.since)
            && self.progress.next.is_none_or(|n| TIMES.contains(&n))
    }
}

/// A chat whose ended processes the AI is told of.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Away {
    /// Updates sent since the user last wrote there or answered an approval.
    #[serde(default)]
    pub in_a_row: u8,
}

/// A message sent, for the limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Sent {
    pub chat: String,
    pub at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Saved {
    #[serde(default)]
    pub schedules: Vec<Schedule>,
    #[serde(default)]
    pub away: BTreeMap<String, Away>,
    #[serde(default)]
    pub sent: Vec<Sent>,
    /// The user has saved a schedule before, so has read what the chat
    /// sites make of such messages.
    #[serde(default)]
    pub told: bool,
    /// The number of the last schedule made.
    #[serde(default)]
    pub last_id: u64,
    /// The chats where a message of Galamay's own is the last thing said for
    /// the user, each with the name of a task the reply to it begins. What
    /// the AI asks for there is treated as after a page's words until the
    /// user writes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub alone: BTreeMap<String, String>,
    /// The chats with a message of Galamay's own that the page has not said
    /// it typed: it may still go in after what the user writes next, so that
    /// message does not give the chat back (sections 12 and 13).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unconfirmed: BTreeSet<String>,
    /// The chats where the user stopped the work and asked for nothing since:
    /// no reply there starts a task (section 9, "Stop").
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub stopped: BTreeSet<String>,
    /// The chats the user let ask other chats (section 13).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub may_ask: BTreeSet<String>,
    /// The chats the user let take work from other chats.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub takes: BTreeSet<String>,
    /// The short name of each chat of `may_ask` and `takes`, as its number.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub names: BTreeMap<String, u64>,
    /// The number of the last name made: none is used again.
    #[serde(default)]
    pub last_name: u64,
    /// The user has let a chat take work before, so has read where its text
    /// goes.
    #[serde(default)]
    pub takes_told: bool,
}

/// The record in `bytes`, and how many of its schedules are not valid.
fn read_saved(bytes: &[u8]) -> Result<(Saved, usize), String> {
    let mut all: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    // One by one, so that a single bad entry does not take the others along.
    let entries = match all.get_mut("schedules").map(serde_json::Value::take) {
        None => Vec::new(),
        Some(serde_json::Value::Array(entries)) => {
            all["schedules"] = serde_json::Value::Array(Vec::new());
            entries
        }
        Some(_) => return Err("the schedules are not a list".into()),
    };
    let mut saved: Saved = serde_json::from_value(all).map_err(|e| e.to_string())?;
    let count = entries.len();
    let mut ids = HashSet::new();
    saved.schedules = entries
        .into_iter()
        .filter_map(|v| serde_json::from_value::<Schedule>(v).ok())
        .filter(|s| s.valid() && ids.insert(s.id.clone()))
        .take(MAX_SCHEDULES)
        .collect();
    let out = count - saved.schedules.len();
    Ok((saved, out))
}

/// The record and its file.
#[derive(Debug, Default)]
pub(crate) struct Store {
    dir: Option<PathBuf>,
    pub data: Saved,
    /// The file could not be read: it is put aside before anything is
    /// written.
    damaged: bool,
}

impl Store {
    /// Reads the record in `dir`. A file that cannot be read gives an empty
    /// one, so nothing is sent by itself, and a warning. A schedule that
    /// breaks a rule a saved one is held to is left out, with a warning.
    pub(crate) fn open(dir: &Path) -> (Store, Option<String>) {
        let file = dir.join(UNATTENDED_FILE);
        let read = match std::fs::metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((Saved::default(), 0)),
            Err(e) => Err(e.to_string()),
            Ok(m) if m.len() > FILE_MAX_BYTES => Err("the file is too large".into()),
            Ok(_) => std::fs::read(&file)
                .map_err(|e| e.to_string())
                .and_then(|b| read_saved(&b)),
        };
        let (data, warning) = match read {
            Ok((data, 0)) => (data, None),
            Ok((data, out)) => (
                data,
                Some(format!(
                    "{out} of your scheduled messages in the file are not valid and are left out. The file is kept as {DAMAGED_FILE} at the next change."
                )),
            ),
            Err(e) => (
                Saved::default(),
                Some(format!(
                    "Your scheduled messages could not be read ({e}), so none is sent. The file is kept as {DAMAGED_FILE} when you save new ones."
                )),
            ),
        };
        (
            Store {
                dir: Some(dir.to_path_buf()),
                data,
                damaged: warning.is_some(),
            },
            warning,
        )
    }

    /// Writes the record: a temporary file, then a rename.
    pub(crate) fn save(&mut self) -> Result<(), String> {
        let Some(dir) = &self.dir else {
            return Ok(());
        };
        let failed = |e: std::io::Error| format!("the scheduled messages could not be saved ({e})");
        let file = dir.join(UNATTENDED_FILE);
        let aside = if self.damaged && file.exists() {
            std::fs::rename(&file, free_name(dir, DAMAGED_FILE))
        } else {
            Ok(())
        };
        let tmp = dir.join(format!("{UNATTENDED_FILE}.tmp"));
        aside
            .and_then(|()| serde_json::to_vec_pretty(&self.data).map_err(std::io::Error::from))
            // The bytes are on the disk before the name points at them.
            .and_then(|bytes| {
                std::fs::File::create(&tmp)
                    .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
            })
            .and_then(|()| std::fs::rename(&tmp, &file))
            .map_err(failed)?;
        self.damaged = false;
        Ok(())
    }

    /// Why no message may go into `chat` at `now`, if a limit says so.
    pub(crate) fn limit(&self, chat: &str, now: i64) -> Option<&'static str> {
        let recent = || {
            self.data
                .sent
                .iter()
                .filter(move |s| s.at > now - DAY_MS && s.at < now + DAY_MS)
        };
        if recent().any(|s| s.chat == chat && (now - s.at).abs() < MIN_GAP_MS) {
            return Some("Galamay sent this chat a message less than a minute ago");
        }
        if recent().filter(|s| s.chat == chat).count() >= MAX_PER_CHAT_DAY {
            return Some("this chat has had its 24 automatic messages of the last day");
        }
        if recent().count() >= MAX_PER_DAY {
            return Some("Galamay has sent its 60 automatic messages of the last day");
        }
        None
    }

    /// Counts a message sent into `chat` at `now`.
    pub(crate) fn count(&mut self, chat: &str, now: i64) {
        // What can no longer count goes; times far ahead are a clock that
        // was wrong.
        self.data
            .sent
            .retain(|s| s.at > now - DAY_MS && s.at < now + DAY_MS);
        self.data.sent.push(Sent {
            chat: chat.to_owned(),
            at: now,
        });
    }

    /// Takes back the count of a message that was certainly not sent.
    pub(crate) fn uncount(&mut self, chat: &str, at: i64) {
        if let Some(i) = self
            .data
            .sent
            .iter()
            .rposition(|s| s.chat == chat && s.at == at)
        {
            self.data.sent.remove(i);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn one_a_minute_24_a_chat_and_60_in_all() {
        let mut s = Store::default();
        let t = 1_800_000_000_000;
        assert_eq!(s.limit("a", t), None);
        s.count("a", t);
        assert!(s.limit("a", t + MIN_GAP_MS - 1).unwrap().contains("minute"));
        // A clock set back a few seconds does not open the gap.
        assert!(s.limit("a", t - 5_000).unwrap().contains("minute"));
        assert_eq!(s.limit("a", t + MIN_GAP_MS), None);
        assert_eq!(s.limit("b", t), None);
        for i in 1..24 {
            s.count("a", t + i * MIN_GAP_MS);
        }
        let later = t + 30 * MIN_GAP_MS;
        assert!(s.limit("a", later).unwrap().contains("24"));
        assert_eq!(s.limit("b", later), None);
        for i in 0..24 {
            s.count("b", t + i * MIN_GAP_MS);
        }
        for i in 0..12 {
            s.count("c", t + i * MIN_GAP_MS);
        }
        assert!(s.limit("d", later).unwrap().contains("60"));
        // A day on, there is room again, one message at a time.
        assert_eq!(s.limit("a", t + DAY_MS), None);
        s.uncount("c", t);
        assert_eq!(s.limit("d", later), None);
    }

    #[test]
    fn a_file_cannot_bring_in_a_program_chat() {
        let dir = tempfile::tempdir().unwrap();
        let entry = |id: &str, chat: &str| {
            serde_json::json!({
                "id": id, "name": "n", "text": "t",
                "chat": {"chat": chat},
                "when": {"kind": "hours", "hours": 1},
            })
        };
        let file = serde_json::json!({
            "schedules": [entry("s1", "c1"), entry("s2", "program:0123")],
        });
        std::fs::write(dir.path().join(UNATTENDED_FILE), file.to_string()).unwrap();
        let (s, warning) = Store::open(dir.path());
        assert!(warning.unwrap().contains("not valid"));
        assert_eq!(s.data.schedules.len(), 1);
        assert_eq!(s.data.schedules[0].id, "s1");
    }

    #[test]
    fn a_damaged_file_sends_nothing_and_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(UNATTENDED_FILE), "{\"schedules\":").unwrap();
        let (mut s, warning) = Store::open(dir.path());
        assert!(warning.unwrap().contains("none is sent"));
        assert!(s.data.schedules.is_empty() && s.data.away.is_empty());
        s.data.told = true;
        s.save().unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join(DAMAGED_FILE)).unwrap(),
            "{\"schedules\":"
        );
        let (s, warning) = Store::open(dir.path());
        assert!(warning.is_none() && s.data.told);
    }
}

#[cfg(test)]
mod rest_tests;

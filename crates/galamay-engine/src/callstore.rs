//! The replies handled and the calls accepted (section 4, "Running a call at
//! most once"), kept in `engine-calls.jsonl` in the data folder so that an
//! engine restart cannot make a reply act twice.
//!
//! - A reply is keyed by its chat, its turn, the SHA-256 of its text and
//!   `complete`; a call by its chat, the turn of its reply and its call id.
//!   The keys of a reply are written, flushed and synced to disk before the
//!   engine acts on it in any way (plans or runs a call, counts a format
//!   error, types a note). When they cannot be written, it does not act.
//! - On start the file is read and the newest [`MAX_KEPT_CALLS`] keys kept;
//!   the file is written back compacted through a temporary file and a
//!   rename. A line that cannot be read is skipped with one warning.
//! - When the file cannot be read or rewritten at start, the engine still
//!   starts and keeps the keys in memory; every reply then fails to be
//!   recorded and is not acted on, so the fault cannot lead to a second run.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Name of the record of handled replies and accepted calls in the data
/// folder.
pub const CALLS_FILE: &str = "engine-calls.jsonl";

/// Most keys kept, replies and calls together, the newest; older ones are
/// forgotten.
pub const MAX_KEPT_CALLS: usize = 100_000;

/// One handled reply or accepted call, as one line of the record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Key {
    /// A call: it never runs again.
    Call {
        /// The conversation (`chat` of `chat_ready` and `assistant_done`).
        chat: String,
        /// The turn of the reply that held the call.
        turn: u64,
        /// The call's id.
        call: String,
    },
    /// A reply: the same reply is never acted on again.
    Reply {
        /// The conversation.
        chat: String,
        /// The reply's turn.
        turn: u64,
        /// SHA-256 of the reply's text (or of its `oversize` values), as
        /// lowercase hex.
        reply: String,
        /// The reply's `complete`.
        complete: bool,
    },
}

impl Key {
    pub(crate) fn call(chat: &str, turn: u64, call: &str) -> Self {
        Self::Call {
            chat: chat.to_owned(),
            turn,
            call: call.to_owned(),
        }
    }

    pub(crate) fn reply(chat: &str, turn: u64, digest: &[u8; 32], complete: bool) -> Self {
        Self::Reply {
            chat: chat.to_owned(),
            turn,
            reply: galamay_protocol::auth::encode_hex(digest),
            complete,
        }
    }
}

#[derive(Debug)]
pub(crate) struct CallStore {
    path: PathBuf,
    /// Open for appending; `None` when the file could not be opened.
    file: Option<File>,
    keys: HashSet<Key>,
    order: VecDeque<Key>,
    /// Lines appended since the file was last compacted.
    appended: usize,
}

impl CallStore {
    /// Opens the record in `data_dir`. Returns the store and any warnings.
    pub(crate) fn open(data_dir: &Path) -> (Self, Vec<String>) {
        let path = data_dir.join(CALLS_FILE);
        let mut warnings = Vec::new();
        let mut store = Self {
            path,
            file: None,
            keys: HashSet::new(),
            order: VecDeque::new(),
            appended: 0,
        };
        // Rewriting a record that could not be read would lose its keys.
        let mut readable = true;
        match fs::read_to_string(&store.path) {
            Ok(text) => {
                let mut bad = 0usize;
                for line in text.lines().filter(|l| !l.trim().is_empty()) {
                    match serde_json::from_str::<Key>(line) {
                        Ok(k) => store.remember(k),
                        Err(_) => bad += 1,
                    }
                }
                if bad > 0 {
                    warnings.push(format!(
                        "{bad} line(s) of the record of handled replies {} could not be read and were left out.",
                        store.path.display()
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                readable = false;
                warnings.push(format!(
                    "The record of handled replies {} could not be read ({e}). No reply from the AI will be acted on, and no tool call will run, until it can be read and Galamay is restarted.",
                    store.path.display()
                ));
            }
        }
        if readable {
            if let Err(e) = store.compact() {
                warnings.push(format!(
                    "The record of handled replies {} could not be written ({e}). No reply from the AI will be acted on, and no tool call will run, until it can be written and Galamay is restarted.",
                    store.path.display()
                ));
                store.file = None;
            }
        }
        (store, warnings)
    }

    fn remember(&mut self, key: Key) {
        if self.keys.insert(key.clone()) {
            self.order.push_back(key);
            while self.order.len() > MAX_KEPT_CALLS {
                if let Some(old) = self.order.pop_front() {
                    self.keys.remove(&old);
                }
            }
        }
    }

    fn compact(&mut self) -> std::io::Result<()> {
        let mut body = Vec::new();
        for k in &self.order {
            if let Ok(line) = serde_json::to_vec(k) {
                body.extend_from_slice(&line);
                body.push(b'\n');
            }
        }
        let tmp = self.path.with_extension("jsonl.tmp");
        {
            let mut f = File::create(&tmp)?;
            f.write_all(&body)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.path)?;
        self.file = Some(OpenOptions::new().append(true).open(&self.path)?);
        self.appended = 0;
        Ok(())
    }

    /// Whether any of `keys` was recorded already, in this run or an
    /// earlier one.
    pub(crate) fn any_seen(&self, keys: &[Key]) -> bool {
        keys.iter().any(|k| self.keys.contains(k))
    }

    /// Records `keys`, on disk first. `Err` with a plain reason when they
    /// could not be written to disk; the reply must not be acted on then.
    /// The keys are remembered in memory either way, so they never act.
    pub(crate) fn record(&mut self, keys: &[Key]) -> Result<(), String> {
        let mut body = Vec::new();
        for k in keys {
            let line = serde_json::to_vec(k).map_err(|e| e.to_string())?;
            body.extend_from_slice(&line);
            body.push(b'\n');
        }
        for k in keys {
            self.remember(k.clone());
        }
        let file = self.file.as_mut().ok_or_else(|| {
            format!(
                "the record of handled replies {} is not open",
                self.path.display()
            )
        })?;
        file.write_all(&body)
            .and_then(|()| file.flush())
            .and_then(|()| file.sync_data())
            .map_err(|e| {
                format!(
                    "the record of handled replies {} could not be written: {e}",
                    self.path.display()
                )
            })?;
        self.appended += keys.len();
        if self.appended > MAX_KEPT_CALLS {
            // Keep the file from growing without end during a long run. The
            // keys are on disk already, so a failure here loses nothing.
            if let Err(e) = self.compact() {
                self.file = None;
                return Err(format!(
                    "the record of handled replies {} could not be compacted: {e}",
                    self.path.display()
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn key(chat: &str, turn: u64, call: &str) -> Key {
        Key::call(chat, turn, call)
    }

    #[test]
    fn recorded_keys_survive_a_reopen() {
        let d = tempfile::tempdir().unwrap();
        let (mut s, w) = CallStore::open(d.path());
        assert!(w.is_empty());
        let reply = Key::reply("chat1", 2, &[7; 32], true);
        let batch = [reply.clone(), key("chat1", 2, "c1"), key("chat1", 2, "c2")];
        assert!(!s.any_seen(&batch));
        s.record(&batch).unwrap();
        assert!(s.any_seen(&batch[2..]));
        drop(s);
        let (s, w) = CallStore::open(d.path());
        assert!(w.is_empty());
        assert!(s.any_seen(&[key("chat1", 2, "c2")]));
        assert!(s.any_seen(&[reply]));
        assert!(!s.any_seen(&[Key::reply("chat1", 2, &[7; 32], false)]));
        assert!(!s.any_seen(&[Key::reply("chat1", 2, &[8; 32], true)]));
        assert!(!s.any_seen(&[key("chat1", 3, "c2")]));
        assert!(!s.any_seen(&[key("chat2", 2, "c2")]));
    }

    #[test]
    fn both_kinds_of_line_read_back_as_written() {
        let call = serde_json::to_string(&key("a", 1, "c1")).unwrap();
        assert_eq!(call, r#"{"chat":"a","turn":1,"call":"c1"}"#);
        let reply = Key::reply("a", 1, &[0xab; 32], false);
        let line = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<Key>(&line).unwrap(), reply);
        assert_eq!(
            serde_json::from_str::<Key>(&call).unwrap(),
            key("a", 1, "c1")
        );
    }

    #[test]
    fn damaged_lines_are_skipped_with_a_warning() {
        let d = tempfile::tempdir().unwrap();
        let good = serde_json::to_string(&key("a", 1, "c1")).unwrap();
        fs::write(
            d.path().join(CALLS_FILE),
            format!("{{broken\n{good}\n[1]\n{{\"chat\":\"a\",\"turn\":1}}\n"),
        )
        .unwrap();
        let (s, w) = CallStore::open(d.path());
        assert_eq!(w.len(), 1);
        assert!(s.any_seen(&[key("a", 1, "c1")]));
        // Compacted: only the good line is left.
        let text = fs::read_to_string(d.path().join(CALLS_FILE)).unwrap();
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn the_newest_keys_are_kept() {
        let d = tempfile::tempdir().unwrap();
        let mut body = String::new();
        for i in 0..(MAX_KEPT_CALLS + 5) {
            body.push_str(&serde_json::to_string(&key("a", i as u64, "c1")).unwrap());
            body.push('\n');
        }
        fs::write(d.path().join(CALLS_FILE), body).unwrap();
        let (s, _) = CallStore::open(d.path());
        assert!(!s.any_seen(&[key("a", 4, "c1")]));
        assert!(s.any_seen(&[key("a", 5, "c1")]));
        assert!(s.any_seen(&[key("a", MAX_KEPT_CALLS as u64 + 4, "c1")]));
    }

    #[test]
    fn a_record_that_cannot_be_written_refuses_the_reply_but_remembers_it() {
        let d = tempfile::tempdir().unwrap();
        // A folder where the file should be: it can be neither read nor
        // written.
        fs::create_dir(d.path().join(CALLS_FILE)).unwrap();
        let (mut s, w) = CallStore::open(d.path());
        assert_eq!(w.len(), 1, "{w:?}");
        let batch = [key("a", 1, "c1")];
        assert!(s.record(&batch).is_err());
        assert!(s.any_seen(&batch));
    }
}

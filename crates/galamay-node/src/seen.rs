//! What each chat last saw of each file, so that a change a chat makes is
//! refused when the file changed since that chat read it (section 6,
//! "Files that changed since the AI read them").
//!
//! The record is per chat: the chat's id from the engine, and for each file
//! (by its real path) the SHA-256 of its bytes as that chat last saw them,
//! or, for a file larger than [`HASH_MAX`], its size and modified time. It
//! lives in memory only, holds at most [`PATHS_PER_CHAT`] files for each
//! chat (the oldest go first), and is cleared when the chat's state is
//! dropped ([`Seen::forget_chat`]).

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use crate::node::Inner;
use crate::policy::Action;
use crate::types::{Outcome, Status};

/// The text that stands in for a value Galamay masked in a result. A change
/// that contains it is refused ([`MASKED_TEXT`]).
pub const MASK_TEXT: &str = "[masked by Galamay]";

/// Code of the failure "the file changed since the chat last read it".
pub const CODE_CHANGED_SINCE_READ: &str = "changed_since_read";
/// The sentence of that failure, as the AI reads it.
pub const CHANGED_SINCE_READ: &str =
    "This file changed after you last read it. Read it again, then make the change.";

/// Code of the failure "the change holds a masked value".
pub const CODE_MASKED_TEXT: &str = "masked_text";
/// The sentence of that failure, as the AI reads it.
pub const MASKED_TEXT: &str = "This text contains a value Galamay masked. Galamay cannot write a masked value into a file. Leave that line out of the change.";

/// Largest file hashed (the most `fs.read` reads by lines); a larger file is
/// compared by size and modified time.
pub(crate) const HASH_MAX: u64 = 64 * 1024 * 1024;
/// Most files remembered for one chat.
pub(crate) const PATHS_PER_CHAT: usize = 2_000;
/// Most chats remembered; the one used longest ago goes first.
const CHATS_MAX: usize = 256;

impl Outcome {
    /// The code of a failure that has one: `changed_since_read` or
    /// `masked_text`. The failure is the sentence itself, so the code is
    /// read from it; every other outcome has none.
    pub fn code(&self) -> Option<&'static str> {
        if self.status == Status::Ok {
            return None;
        }
        code_of(&self.body)
    }
}

/// The code of a failure body, if it is one of the sentences above.
pub fn code_of(body: &str) -> Option<&'static str> {
    match body {
        CHANGED_SINCE_READ => Some(CODE_CHANGED_SINCE_READ),
        MASKED_TEXT => Some(CODE_MASKED_TEXT),
        _ => None,
    }
}

/// What a chat knows of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Mark {
    /// SHA-256 of the file's bytes.
    Hash([u8; 32]),
    /// A file over the hashing limit: its size and modified time.
    Stamp { len: u64, mtime: Option<i128> },
}

fn hash_stream(mut f: impl Read) -> io::Result<[u8; 32]> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

/// The mark of the file at `path` now. A folder or a missing file is an
/// error.
pub(crate) fn mark_of(path: &Path, hash_max: u64) -> io::Result<Mark> {
    let f = File::open(path)?;
    let meta = f.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a file"));
    }
    if meta.len() <= hash_max {
        Ok(Mark::Hash(hash_stream(f)?))
    } else {
        Ok(Mark::Stamp {
            len: meta.len(),
            mtime: meta.modified().ok().and_then(crate::text::nanos),
        })
    }
}

/// The mark of a file whose text was just read: hashed from that text, so
/// the mark is of what the caller holds even if the file changes meanwhile.
pub(crate) fn mark_of_text(path: &Path, text: &str, hash_max: u64) -> io::Result<Mark> {
    if (text.len() as u64) <= hash_max {
        Ok(Mark::Hash(Sha256::digest(text.as_bytes()).into()))
    } else {
        mark_of(path, hash_max)
    }
}

#[derive(Default)]
struct Files {
    marks: HashMap<PathBuf, Mark>,
    /// Oldest first.
    order: VecDeque<PathBuf>,
}

#[derive(Default)]
struct Record {
    chats: HashMap<String, Files>,
    /// Oldest used first.
    used: VecDeque<String>,
}

/// The record of every chat.
pub(crate) struct Seen {
    hash_max: u64,
    inner: Mutex<Record>,
}

impl Default for Seen {
    fn default() -> Self {
        Self::with_hash_max(HASH_MAX)
    }
}

impl Seen {
    pub(crate) fn with_hash_max(hash_max: u64) -> Self {
        Seen {
            hash_max,
            inner: Mutex::new(Record::default()),
        }
    }

    /// The largest file hashed.
    pub(crate) fn hash_max(&self) -> u64 {
        self.hash_max
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Record> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes what `chat` saw of `path`, replacing what it saw before.
    pub(crate) fn record(&self, chat: &str, path: &Path, mark: Mark) {
        let mut g = self.lock();
        if let Some(i) = g.used.iter().position(|c| c == chat) {
            g.used.remove(i);
        }
        g.used.push_back(chat.to_owned());
        while g.used.len() > CHATS_MAX {
            if let Some(old) = g.used.pop_front() {
                g.chats.remove(&old);
            }
        }
        let files = g.chats.entry(chat.to_owned()).or_default();
        if files.marks.insert(path.to_path_buf(), mark).is_some() {
            if let Some(i) = files.order.iter().position(|p| p == path) {
                files.order.remove(i);
            }
        }
        files.order.push_back(path.to_path_buf());
        while files.order.len() > PATHS_PER_CHAT {
            if let Some(old) = files.order.pop_front() {
                files.marks.remove(&old);
            }
        }
    }

    /// What `chat` last saw of `path`, if anything.
    pub(crate) fn get(&self, chat: &str, path: &Path) -> Option<Mark> {
        self.lock()
            .chats
            .get(chat)
            .and_then(|f| f.marks.get(path))
            .cloned()
    }

    /// Forgets `path` and everything below it for `chat`: it was moved or
    /// deleted by that chat.
    pub(crate) fn forget_under(&self, chat: &str, root: &Path) {
        let mut g = self.lock();
        if let Some(files) = g.chats.get_mut(chat) {
            files.marks.retain(|p, _| !p.starts_with(root));
            files.order.retain(|p| !p.starts_with(root));
        }
    }

    /// Drops everything remembered for `chat`.
    pub(crate) fn forget_chat(&self, chat: &str) {
        let mut g = self.lock();
        g.chats.remove(chat);
        g.used.retain(|c| c != chat);
    }

    /// How many files are remembered for `chat`.
    #[cfg(test)]
    pub(crate) fn count(&self, chat: &str) -> usize {
        self.lock().chats.get(chat).map_or(0, |f| f.marks.len())
    }
}

/// What a call that ran leaves in a chat's record, worked out before the
/// call runs (a read is marked as the file was before it, so a file that
/// changes meanwhile counts as changed) and applied only if it succeeded.
pub(crate) struct SeenPlan {
    chat: String,
    /// Files the call showed the chat, with their marks from before.
    reads: Vec<(PathBuf, Mark)>,
    /// Files the call wrote: the chat knows what they are now.
    wrote: Vec<PathBuf>,
    /// A file moved: the chat no longer knows `from`, and knows `to`.
    moved: Option<(PathBuf, PathBuf)>,
    /// A file or folder deleted.
    deleted: Option<PathBuf>,
}

impl Inner {
    /// The chat a task belongs to, as the engine told the node; `None` when
    /// it did not, in which case nothing is remembered or checked.
    pub(crate) fn chat_of(&self, task: &str) -> Option<String> {
        let g = self
            .chats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        g.get(task)
            .map(|label| label.chat.clone())
            .filter(|c| !c.is_empty())
    }

    /// Whether the chat of `task` last saw `path` as it is not now. `text`
    /// is the file's text when the caller just read it, so the comparison
    /// is of what the caller holds. A file the chat never saw, or that can
    /// no longer be read (the caller's own not-found path says so), passes.
    pub(crate) fn stale(&self, task: &str, path: &Path, text: Option<&str>) -> Result<(), String> {
        let Some(chat) = self.chat_of(task) else {
            return Ok(());
        };
        let Some(was) = self.seen.get(&chat, path) else {
            return Ok(());
        };
        let max = self.seen.hash_max();
        let now = match text {
            Some(t) => mark_of_text(path, t, max),
            None => mark_of(path, max),
        };
        match now {
            Ok(now) if now != was => Err(CHANGED_SINCE_READ.to_owned()),
            _ => Ok(()),
        }
    }

    /// What `action` leaves in its chat's record; `None` when it leaves
    /// nothing or the chat is not known.
    pub(crate) fn seen_before(&self, task: &str, action: &Action) -> Option<SeenPlan> {
        let chat = self.chat_of(task)?;
        let max = self.seen.hash_max();
        let read = |p: &Path| mark_of(p, max).ok().map(|m| (p.to_path_buf(), m));
        let mut plan = SeenPlan {
            chat,
            reads: Vec::new(),
            wrote: Vec::new(),
            moved: None,
            deleted: None,
        };
        match action {
            Action::Read { path, .. }
            | Action::ReadLines { path, .. }
            | Action::ReadTail { path, .. }
            | Action::ReadHex { path, .. }
            | Action::Hash { path, .. } => plan.reads.extend(read(path)),
            Action::ReadMany { paths, .. } => {
                plan.reads.extend(paths.iter().filter_map(|p| read(p)));
            }
            Action::Diff { path, other, .. } => {
                plan.reads.extend(read(path));
                plan.reads.extend(other.as_deref().and_then(read));
            }
            Action::Write { path, .. } => plan.wrote.push(path.clone()),
            Action::Rewrite { files } => plan.wrote.extend(files.iter().map(|(p, _)| p.clone())),
            Action::NotebookRead { path, .. } => plan.reads.extend(read(path)),
            // A removed file is forgotten: it no longer has a mark.
            Action::Changes { ops, .. } => {
                plan.wrote
                    .extend(ops.iter().map(|o| o.path().to_path_buf()));
            }
            Action::Copy { to, .. } => plan.wrote.push(to.clone()),
            Action::Move { from, to, .. } => plan.moved = Some((from.clone(), to.clone())),
            Action::Delete { path } => plan.deleted = Some(path.clone()),
            _ => return None,
        }
        Some(plan)
    }

    /// Applies [`Inner::seen_before`]'s plan after the call succeeded.
    pub(crate) fn seen_after(&self, plan: SeenPlan) {
        let max = self.seen.hash_max();
        let SeenPlan {
            chat,
            reads,
            wrote,
            moved,
            deleted,
        } = plan;
        for (path, mark) in reads {
            self.seen.record(&chat, &path, mark);
        }
        let now = |chat: &str, path: &Path| match mark_of(path, max) {
            Ok(mark) => self.seen.record(chat, path, mark),
            Err(_) => self.seen.forget_under(chat, path),
        };
        for path in &wrote {
            now(&chat, path);
        }
        if let Some((from, to)) = moved {
            self.seen.forget_under(&chat, &from);
            // A moved file is still the file the chat knew; a moved folder
            // is not tracked below its new place.
            if mark_of(&to, max).is_ok() {
                now(&chat, &to);
            }
        }
        if let Some(path) = deleted {
            self.seen.forget_under(&chat, &path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mark_is_the_hash_of_the_bytes_and_changes_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "one").unwrap();
        let first = mark_of(&p, HASH_MAX).unwrap();
        assert_eq!(first, mark_of(&p, HASH_MAX).unwrap());
        assert_eq!(first, mark_of_text(&p, "one", HASH_MAX).unwrap());
        std::fs::write(&p, "two").unwrap();
        assert_ne!(first, mark_of(&p, HASH_MAX).unwrap());
        // The same length, the same time or not, the bytes decide.
        std::fs::write(&p, "one").unwrap();
        assert_eq!(first, mark_of(&p, HASH_MAX).unwrap());
    }

    #[test]
    fn a_file_over_the_limit_is_marked_by_size_and_time() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.bin");
        std::fs::write(&p, vec![b'x'; 100]).unwrap();
        let m = mark_of(&p, 50).unwrap();
        assert!(matches!(m, Mark::Stamp { len: 100, .. }), "{m:?}");
        // The same size at the same time is the same mark.
        assert_eq!(m, mark_of(&p, 50).unwrap());
        // Another size is another mark.
        std::fs::write(&p, vec![b'y'; 101]).unwrap();
        assert_ne!(m, mark_of(&p, 50).unwrap());
        // A hash is never equal to a stamp: a file that grew past the
        // limit has changed.
        assert_ne!(mark_of(&p, 1000).unwrap(), mark_of(&p, 50).unwrap());
    }

    #[test]
    fn a_folder_and_a_missing_file_have_no_mark() {
        let dir = tempfile::tempdir().unwrap();
        assert!(mark_of(dir.path(), HASH_MAX).is_err());
        assert!(mark_of(&dir.path().join("none"), HASH_MAX).is_err());
    }

    #[test]
    fn each_chat_has_its_own_record_and_the_newest_mark_wins() {
        let s = Seen::default();
        let p = Path::new("/a/b.txt");
        let (m1, m2) = (Mark::Hash([1; 32]), Mark::Hash([2; 32]));
        s.record("chat-a", p, m1.clone());
        s.record("chat-b", p, m2.clone());
        assert_eq!(s.get("chat-a", p), Some(m1));
        assert_eq!(s.get("chat-b", p), Some(m2.clone()));
        s.record("chat-a", p, m2.clone());
        assert_eq!(s.get("chat-a", p), Some(m2));
        assert_eq!(s.get("chat-c", p), None);
        assert_eq!(s.count("chat-a"), 1);
    }

    #[test]
    fn only_the_newest_two_thousand_files_of_a_chat_are_kept() {
        let s = Seen::default();
        for i in 0..PATHS_PER_CHAT + 25 {
            s.record("c", Path::new(&format!("/f/{i}")), Mark::Hash([0; 32]));
        }
        assert_eq!(s.count("c"), PATHS_PER_CHAT);
        assert_eq!(s.get("c", Path::new("/f/0")), None);
        assert_eq!(s.get("c", Path::new("/f/24")), None);
        assert!(s.get("c", Path::new("/f/25")).is_some());
        // Reading a file again makes it the newest, not a second entry.
        s.record("c", Path::new("/f/25"), Mark::Hash([9; 32]));
        s.record("c", Path::new("/f/new"), Mark::Hash([0; 32]));
        assert_eq!(s.count("c"), PATHS_PER_CHAT);
        assert!(s.get("c", Path::new("/f/25")).is_some());
        assert_eq!(s.get("c", Path::new("/f/26")), None);
    }

    #[test]
    fn only_the_newest_chats_are_kept_and_a_chat_can_be_dropped() {
        let s = Seen::default();
        for i in 0..CHATS_MAX + 5 {
            s.record(&format!("c{i}"), Path::new("/x"), Mark::Hash([0; 32]));
        }
        assert!(s.get("c0", Path::new("/x")).is_none());
        assert!(s.get("c5", Path::new("/x")).is_some());
        s.forget_chat("c5");
        assert!(s.get("c5", Path::new("/x")).is_none());
    }

    #[test]
    fn forgetting_a_folder_forgets_what_is_below_it_for_that_chat_only() {
        let s = Seen::default();
        for c in ["a", "b"] {
            s.record(c, Path::new("/d/x.txt"), Mark::Hash([0; 32]));
            s.record(c, Path::new("/d/sub/y.txt"), Mark::Hash([0; 32]));
            s.record(c, Path::new("/dd/z.txt"), Mark::Hash([0; 32]));
        }
        s.forget_under("a", Path::new("/d"));
        assert!(s.get("a", Path::new("/d/x.txt")).is_none());
        assert!(s.get("a", Path::new("/d/sub/y.txt")).is_none());
        assert!(s.get("a", Path::new("/dd/z.txt")).is_some());
        assert!(s.get("b", Path::new("/d/x.txt")).is_some());
    }

    #[test]
    fn the_codes_come_from_the_two_sentences_only() {
        assert_eq!(code_of(CHANGED_SINCE_READ), Some("changed_since_read"));
        assert_eq!(code_of(MASKED_TEXT), Some("masked_text"));
        assert_eq!(code_of("Could not read it."), None);
        assert_eq!(code_of(&format!("{CHANGED_SINCE_READ} ")), None);
        let o = |status, body: &str| Outcome {
            call_id: "c1".into(),
            tool: "fs.edit".into(),
            status,
            body: body.into(),
            step: None,
            skipped_after: None,
        };
        assert_eq!(
            o(Status::Blocked, CHANGED_SINCE_READ).code(),
            Some("changed_since_read")
        );
        assert_eq!(o(Status::Ok, CHANGED_SINCE_READ).code(), None);
        assert_eq!(o(Status::Error, "x").code(), None);
    }

    #[test]
    fn the_mask_text_is_what_the_engine_writes() {
        assert_eq!(MASK_TEXT, "[masked by Galamay]");
    }
}

#[cfg(test)]
mod last_tests {
    use super::*;

    struct Broken;

    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("the disk went away"))
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_to_its_end_has_no_mark() {
        assert!(hash_stream(Broken).is_err());
    }

    /// A lock that another program holds on a file makes it opened but not
    /// read.
    #[cfg(windows)]
    #[test]
    fn a_file_with_bytes_locked_by_another_program_has_no_mark() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "held").unwrap();
        let script = format!(
            "$f = [IO.File]::Open('{}', 'Open', 'Read', 'ReadWrite'); $f.Lock(0, 4); [Console]::Out.WriteLine('held'); [Console]::Out.Flush(); $null = [Console]::In.ReadLine()",
            p.to_string_lossy().replace('\'', "''")
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        io::BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let mark = mark_of(&p, HASH_MAX);
        // Its input ends, so it ends by itself.
        drop(child.stdin.take());
        child.wait().unwrap();
        assert_eq!(line.trim(), "held");
        assert!(mark.is_err(), "{mark:?}");
        assert!(mark_of(&p, HASH_MAX).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn a_device_has_no_mark() {
        assert!(mark_of(Path::new("NUL"), HASH_MAX).is_err());
    }

    #[test]
    fn text_over_the_hashing_limit_is_marked_as_its_file_is() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.txt");
        std::fs::write(&p, "longer than four").unwrap();
        let mark = mark_of_text(&p, "longer than four", 4).unwrap();
        assert!(matches!(mark, Mark::Stamp { len: 16, .. }), "{mark:?}");
        assert_eq!(mark, mark_of(&p, 4).unwrap());
    }

    #[test]
    fn forgetting_for_a_chat_that_read_nothing_changes_nothing() {
        let s = Seen::default();
        s.record("a", Path::new("/d/x"), Mark::Hash([0; 32]));
        s.forget_under("b", Path::new("/d"));
        assert!(s.get("a", Path::new("/d/x")).is_some());
    }
}

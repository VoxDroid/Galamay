//! The AI's watches on files and folders (section 6, "Watching": `fs.watch`,
//! `fs.watch.read`, `fs.watch.stop`).
//!
//! A watch is a snapshot of a file or folder that the engine takes again
//! every few seconds; the differences are kept, joined per path, until the
//! AI reads them. Nothing here follows a link or looks outside the granted
//! folders: every look starts by asking the node again whether the folder
//! may still be read, so a grant that was taken away ends the watch.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use galamay_node::Node;
use galamay_node::watch::{ChangeKind, Snapshot, WATCH_ENTRIES_MAX, diff, scan, utc_now};
use galamay_protocol::wire::ChatLabel;
use serde::Serialize;

/// Most watches one chat has at once.
pub const WATCHES_PER_CHAT: usize = 4;
/// Most watches at once, over all chats.
pub const WATCHES_TOTAL: usize = 8;
/// How often a watch looks again.
pub const WATCH_POLL_EVERY: Duration = Duration::from_secs(2);
/// A watch ends when the AI has not read it for this long.
pub const WATCH_IDLE_STOP: Duration = Duration::from_secs(600);
/// A watch ends after this long, however often it is read.
pub const WATCH_LIFETIME: Duration = Duration::from_secs(2 * 3600);
/// Most changes kept waiting for a read; later ones are counted only.
pub const WATCH_PENDING_MAX: usize = 5_000;
/// Most changes one read returns.
pub const WATCH_READ_MAX: usize = 50;
/// An ended watch is forgotten after this long if nobody reads it.
const ENDED_KEPT: Duration = Duration::from_secs(3600);

/// One watch, as the desktop app lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WatchInfo {
    /// The watch id, such as w3.
    pub id: String,
    /// The chat, with its site and title.
    pub chat: ChatLabel,
    /// What is watched, with `/` separators.
    pub path: String,
    /// Whether everything below a folder is watched.
    pub recursive: bool,
    /// How many entries it looks at.
    pub entries: usize,
    /// How many changes wait for the AI to read them.
    pub waiting: usize,
    /// Seconds since it started.
    pub age_secs: u64,
    /// Seconds until it ends for lack of reads.
    pub ends_in_secs: u64,
}

#[derive(Debug, Clone)]
struct Pend {
    kind: ChangeKind,
    time: String,
    /// Order of arrival, to read the oldest first.
    seq: u64,
}

struct Watch {
    id: String,
    chat: String,
    label: ChatLabel,
    task: String,
    /// The real path, with `/` separators.
    path: String,
    recursive: bool,
    started: Duration,
    last_read: Duration,
    snap: Snapshot,
    pending: BTreeMap<String, Pend>,
    /// Changes that arrived while `pending` was full.
    dropped: u64,
    /// A look is in progress; the snapshot is out.
    busy: bool,
    ended: Option<(String, Duration)>,
    truncated: bool,
}

#[derive(Default)]
struct State {
    next: u64,
    seq: u64,
    watches: Vec<Watch>,
}

/// The watches of every chat.
#[derive(Clone)]
pub(crate) struct Watches {
    node: Arc<Node>,
    data_dir: PathBuf,
    st: Arc<Mutex<State>>,
}

fn join(
    pending: &mut BTreeMap<String, Pend>,
    dropped: &mut u64,
    seq: &mut u64,
    path: String,
    kind: ChangeKind,
    time: &str,
) {
    *seq += 1;
    let was = pending.get(&path).map(|p| p.kind);
    let now = match (was, kind) {
        (None, k) => k,
        (Some(ChangeKind::Created), ChangeKind::Deleted) => {
            pending.remove(&path);
            return;
        }
        (Some(ChangeKind::Created), _) => ChangeKind::Created,
        (Some(ChangeKind::Deleted), ChangeKind::Created) => ChangeKind::Modified,
        (Some(_), ChangeKind::Deleted) => ChangeKind::Deleted,
        (Some(_), k) => k,
    };
    if was.is_none() && pending.len() >= WATCH_PENDING_MAX {
        *dropped += 1;
        return;
    }
    pending.insert(
        path,
        Pend {
            kind: now,
            time: time.to_string(),
            seq: *seq,
        },
    );
}

impl Watches {
    pub(crate) fn new(node: Arc<Node>) -> Watches {
        let data_dir = PathBuf::from(node.data_dir().unwrap_or_default());
        Watches {
            node,
            data_dir,
            st: Arc::new(Mutex::new(State::default())),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.st
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `fs.watch`: starts a watch of `chat` and returns the text for the AI.
    pub(crate) fn start(
        &self,
        now: Duration,
        chat: &str,
        label: &ChatLabel,
        task: &str,
        path: &str,
        recursive: bool,
    ) -> Result<String, String> {
        let real = self.node.watch_root(path)?;
        {
            let st = self.lock();
            let live = |w: &&Watch| w.ended.is_none();
            if st
                .watches
                .iter()
                .filter(live)
                .filter(|w| w.chat == chat)
                .count()
                >= WATCHES_PER_CHAT
            {
                return Err(format!(
                    "This chat already has {WATCHES_PER_CHAT} watches, the most it may have. Stop one with fs.watch.stop first."
                ));
            }
            if st.watches.iter().filter(live).count() >= WATCHES_TOTAL {
                return Err(format!(
                    "{WATCHES_TOTAL} watches are running in all chats, the most Galamay keeps. Stop one with fs.watch.stop, or try again later."
                ));
            }
        }
        let snap = galamay_node::fault::at("watch.look", &real)
            .map_err(|e| e.to_string())
            .and_then(|()| scan(&real, &self.data_dir, recursive))?;
        let shown = real.to_string_lossy().replace('\\', "/");
        let mut st = self.lock();
        st.next += 1;
        let id = format!("w{}", st.next);
        let truncated = snap.truncated;
        let entries = snap.len();
        st.watches.push(Watch {
            id: id.clone(),
            chat: chat.to_string(),
            label: label.clone(),
            task: task.to_string(),
            path: shown.clone(),
            recursive,
            started: now,
            last_read: now,
            snap,
            pending: BTreeMap::new(),
            dropped: 0,
            busy: false,
            ended: None,
            truncated,
        });
        let mut text = format!(
            "Watching {shown}{} as {id}: {entries} {} so far. It looks every {} seconds. Call fs.watch.read with \"id\": \"{id}\" for the changes. It ends by itself after {} minutes without a read.",
            if recursive {
                " and everything below it"
            } else {
                ""
            },
            if entries == 1 { "entry" } else { "entries" },
            WATCH_POLL_EVERY.as_secs(),
            WATCH_IDLE_STOP.as_secs() / 60
        );
        if truncated {
            text.push_str(&format!(
                " It holds more than {WATCH_ENTRIES_MAX} entries, so only the first {WATCH_ENTRIES_MAX} are watched."
            ));
        }
        Ok(text)
    }

    /// `fs.watch.read`: the changes since the last read.
    pub(crate) fn read(&self, now: Duration, chat: &str, id: &str) -> Result<String, String> {
        let mut st = self.lock();
        let at = st
            .watches
            .iter()
            .position(|w| w.id == id && w.chat == chat)
            .ok_or_else(|| {
                format!(
                    "There is no watch {id} in this chat. fs.watch starts one; it may have ended."
                )
            })?;
        let w = &mut st.watches[at];
        w.last_read = now;
        let mut items: Vec<(String, Pend)> = w
            .pending
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        items.sort_by_key(|(_, p)| p.seq);
        let total = items.len();
        let shown: Vec<(String, Pend)> = items.into_iter().take(WATCH_READ_MAX).collect();
        for (k, _) in &shown {
            w.pending.remove(k);
        }
        let mut lines: Vec<String> = Vec::new();
        for (k, p) in &shown {
            let name = if k.is_empty() {
                "(the watched file itself)".to_string()
            } else {
                k.clone()
            };
            lines.push(format!("{} {name} ({})", p.kind.as_str(), p.time));
        }
        let mut body = if shown.is_empty() {
            format!("No changes in watch {id} since your last read.")
        } else {
            format!(
                "Changes in watch {id} on {}, oldest first (a folder's own change is not listed, its entries are):\n{}",
                w.path,
                lines.join("\n")
            )
        };
        let more = total - shown.len();
        if more > 0 {
            body.push_str(&format!(
                "\nThere are {more} more waiting: call fs.watch.read again."
            ));
        }
        if w.dropped > 0 {
            body.push_str(&format!(
                "\n{} changes were not kept because more than {WATCH_PENDING_MAX} were waiting; look at the folder itself.",
                w.dropped
            ));
            w.dropped = 0;
        }
        if w.truncated {
            body.push_str(&format!(
                "\nThis watch looks at the first {WATCH_ENTRIES_MAX} entries only."
            ));
        }
        if let Some((why, _)) = w.ended.clone() {
            if w.pending.is_empty() {
                body.push_str(&format!("\nThis watch has ended: {why}"));
                st.watches.remove(at);
            } else {
                body.push_str(&format!(
                    "\nThis watch has ended: {why} Read again for the rest."
                ));
            }
        }
        Ok(body)
    }

    /// `fs.watch.stop`.
    pub(crate) fn stop(&self, chat: &str, id: &str) -> Result<String, String> {
        let mut st = self.lock();
        let at = st
            .watches
            .iter()
            .position(|w| w.id == id && w.chat == chat)
            .ok_or_else(|| format!("There is no watch {id} in this chat."))?;
        let w = st.watches.remove(at);
        Ok(match w.ended {
            Some((why, _)) => format!("Watch {id} had already ended: {why}"),
            None => format!("Stopped watch {id} on {}.", w.path),
        })
    }

    /// The user's Stop for one watch in the desktop app.
    pub(crate) fn user_stop(&self, id: &str) -> Result<(), String> {
        let mut st = self.lock();
        let before = st.watches.len();
        st.watches.retain(|w| w.id != id);
        if st.watches.len() == before {
            return Err(format!("No watch {id}."));
        }
        Ok(())
    }

    /// Ends the watches a task started (its end, the user's Stop, or undo).
    pub(crate) fn stop_task(&self, task: &str) {
        self.lock().watches.retain(|w| w.task != task);
    }

    /// Ends every watch (the engine stops).
    pub(crate) fn stop_all(&self) {
        self.lock().watches.clear();
    }

    /// The running watches, the newest first.
    pub(crate) fn list(&self, now: Duration) -> Vec<WatchInfo> {
        let st = self.lock();
        st.watches
            .iter()
            .rev()
            .filter(|w| w.ended.is_none())
            .map(|w| WatchInfo {
                id: w.id.clone(),
                chat: w.label.clone(),
                path: w.path.clone(),
                recursive: w.recursive,
                entries: w.snap.len(),
                waiting: w.pending.len(),
                age_secs: now.saturating_sub(w.started).as_secs(),
                ends_in_secs: (w.last_read + WATCH_IDLE_STOP)
                    .min(w.started + WATCH_LIFETIME)
                    .saturating_sub(now)
                    .as_secs(),
            })
            .collect()
    }

    /// Looks at every running watch once: ends the ones that ran out of
    /// time or whose folder may no longer be read, and keeps what changed in
    /// the others. Slow (it reads folders): call it off the engine's thread.
    pub(crate) fn poll(&self, now: Duration) {
        let todo: Vec<(String, String, bool, Snapshot)> = {
            let mut st = self.lock();
            let mut v = Vec::new();
            st.watches.retain(|w| {
                !w.ended
                    .as_ref()
                    .is_some_and(|(_, at)| now.saturating_sub(*at) >= ENDED_KEPT)
            });
            for w in st
                .watches
                .iter_mut()
                .filter(|w| w.ended.is_none() && !w.busy)
            {
                if now.saturating_sub(w.last_read) >= WATCH_IDLE_STOP {
                    w.ended = Some((
                        format!(
                            "you did not read it for {} minutes.",
                            WATCH_IDLE_STOP.as_secs() / 60
                        ),
                        now,
                    ));
                    continue;
                }
                if now.saturating_sub(w.started) >= WATCH_LIFETIME {
                    w.ended = Some((
                        format!(
                            "it ran for {} hours, the most one watch runs.",
                            WATCH_LIFETIME.as_secs() / 3600
                        ),
                        now,
                    ));
                    continue;
                }
                w.busy = true;
                v.push((
                    w.id.clone(),
                    w.path.clone(),
                    w.recursive,
                    std::mem::take(&mut w.snap),
                ));
            }
            v
        };
        for (id, path, recursive, old) in todo {
            let looked = match self.node.watch_root(&path) {
                Ok(real) => scan(&real, &self.data_dir, recursive),
                Err(why) => {
                    if std::fs::symlink_metadata(&path)
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                    {
                        scan(std::path::Path::new(&path), &self.data_dir, recursive)
                    } else {
                        Err(why)
                    }
                }
            };
            let time = utc_now();
            let mut st = self.lock();
            let State { seq, watches, .. } = &mut *st;
            let Some(w) = watches.iter_mut().find(|w| w.id == id) else {
                continue;
            };
            w.busy = false;
            match looked {
                Ok(new) => {
                    for c in diff(&old, &new) {
                        join(&mut w.pending, &mut w.dropped, seq, c.path, c.kind, &time);
                    }
                    if new.missing {
                        w.ended = Some((format!("{path} is gone."), now));
                    }
                    w.truncated = new.truncated;
                    w.snap = new;
                }
                Err(why) => {
                    w.snap = old;
                    w.ended = Some((why.to_string(), now));
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn pend(map: &mut BTreeMap<String, Pend>, path: &str, kind: ChangeKind) {
        let (mut d, mut s) = (0, 0);
        join(map, &mut d, &mut s, path.to_string(), kind, "t");
    }

    #[test]
    fn changes_to_one_path_are_joined() {
        let mut m = BTreeMap::new();
        pend(&mut m, "a", ChangeKind::Created);
        pend(&mut m, "a", ChangeKind::Modified);
        assert_eq!(m["a"].kind, ChangeKind::Created);
        pend(&mut m, "a", ChangeKind::Deleted);
        assert!(m.is_empty(), "created then deleted is nothing");
        pend(&mut m, "b", ChangeKind::Modified);
        pend(&mut m, "b", ChangeKind::Deleted);
        assert_eq!(m["b"].kind, ChangeKind::Deleted);
        pend(&mut m, "b", ChangeKind::Created);
        assert_eq!(m["b"].kind, ChangeKind::Modified, "deleted then created");
    }

    #[test]
    fn the_waiting_list_is_capped_and_counted() {
        let mut m = BTreeMap::new();
        let (mut d, mut s) = (0, 0);
        for i in 0..WATCH_PENDING_MAX + 7 {
            join(
                &mut m,
                &mut d,
                &mut s,
                format!("f{i}"),
                ChangeKind::Created,
                "t",
            );
        }
        assert_eq!(m.len(), WATCH_PENDING_MAX);
        assert_eq!(d, 7);
        // A path already waiting is still joined at the cap.
        join(
            &mut m,
            &mut d,
            &mut s,
            "f0".into(),
            ChangeKind::Modified,
            "t",
        );
        assert_eq!(d, 7);
    }

    /// A node whose one granted folder is `root`, and the watches on it.
    fn watches() -> (tempfile::TempDir, tempfile::TempDir, Watches) {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let node = Node::open(data.path()).unwrap().0;
        node.add_scope(&root.path().to_string_lossy(), galamay_node::Access::Read)
            .unwrap();
        (data, root, Watches::new(Arc::new(node)))
    }

    fn start(w: &Watches, chat: &str, path: &std::path::Path) -> Result<String, String> {
        let label = ChatLabel {
            chat: chat.to_owned(),
            site: None,
            site_name: None,
            title: None,
            model: None,
        };
        w.start(
            Duration::ZERO,
            chat,
            &label,
            "t",
            &path.to_string_lossy(),
            false,
        )
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_watched_file_is_named_as_such_and_an_ended_watch_is_forgotten_in_time() {
        let (_data, root, w) = watches();
        let file = root.path().join("notes.txt");
        std::fs::write(&file, "one").unwrap();
        assert!(
            start(&w, "chat1", &file)
                .unwrap()
                .contains("as w1: 1 entry")
        );
        std::fs::write(&file, "one and more").unwrap();
        w.poll(secs(2));
        let read = w.read(secs(3), "chat1", "w1").unwrap();
        assert!(read.contains("(the watched file itself)"), "{read}");

        // It runs out of lifetime however often it is read.
        let late = WATCH_LIFETIME + secs(1);
        w.read(late - secs(5), "chat1", "w1").unwrap();
        w.poll(late);
        assert!(w.list(late).is_empty());
        let stopped = w.stop("chat1", "w1").unwrap();
        assert!(stopped.contains("had already ended"), "{stopped}");
        assert!(stopped.contains("2 hours"), "{stopped}");

        // One nobody reads is gone an hour after it ended.
        assert!(start(&w, "chat1", &file).unwrap().contains("as w2"));
        w.poll(WATCH_IDLE_STOP);
        w.poll(WATCH_IDLE_STOP + ENDED_KEPT);
        assert!(w.read(secs(4_300), "chat1", "w2").is_err());
    }

    #[test]
    fn all_chats_together_get_only_so_many_watches() {
        let (_data, root, w) = watches();
        for i in 0..WATCHES_TOTAL {
            start(&w, &format!("chat{i}"), root.path()).unwrap();
        }
        let why = start(&w, "another", root.path()).unwrap_err();
        assert!(why.contains("in all chats"), "{why}");
        w.stop_all();
        start(&w, "another", root.path()).unwrap();
    }

    /// More changes than a read returns, then the folder is gone: the rest
    /// is kept until it is read.
    #[test]
    fn a_watch_that_ended_hands_over_what_waits_in_parts() {
        let (_data, root, w) = watches();
        let folder = root.path().join("out");
        std::fs::create_dir(&folder).unwrap();
        for i in 0..WATCH_READ_MAX + 3 {
            std::fs::write(folder.join(format!("f{i:03}")), "x").unwrap();
        }
        start(&w, "chat1", &folder).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        w.poll(secs(2));
        let first = w.read(secs(5), "chat1", "w1").unwrap();
        assert!(first.contains("more waiting"), "{first}");
        assert!(
            first.contains("is gone. Read again for the rest."),
            "{first}"
        );
        let mut rest = w.read(secs(6), "chat1", "w1").unwrap();
        while rest.contains("Read again") {
            rest = w.read(secs(7), "chat1", "w1").unwrap();
        }
        assert!(rest.contains("This watch has ended:"), "{rest}");
        assert!(w.read(secs(8), "chat1", "w1").is_err(), "forgotten");
    }

    /// A folder too large to be watched whole says so, at the start and with
    /// every read, and changes beyond the list's size are counted.
    #[test]
    fn a_very_large_folder_is_watched_in_part_and_says_what_it_left_out() {
        let (_data, root, w) = watches();
        let folder = root.path().join("many");
        std::fs::create_dir(&folder).unwrap();
        for i in 0..WATCH_ENTRIES_MAX + 1 {
            std::fs::File::create(folder.join(format!("f{i:05}"))).unwrap();
        }
        let text = start(&w, "chat1", &folder).unwrap();
        assert!(text.contains("only the first 20000 are watched"), "{text}");
        for i in 0..WATCH_PENDING_MAX + 10 {
            std::fs::write(folder.join(format!("f{i:05}")), "x").unwrap();
        }
        w.poll(secs(2));
        let read = w.read(secs(3), "chat1", "w1").unwrap();
        assert!(read.contains("changes were not kept"), "{read}");
        assert!(read.contains("first 20000 entries only"), "{read}");
        // What was dropped is told once.
        let again = w.read(secs(4), "chat1", "w1").unwrap();
        assert!(!again.contains("changes were not kept"), "{again}");
    }

    /// Only what changed is told, also when a folder is watched in part.
    #[test]
    fn a_very_large_folder_tells_no_deletion_that_did_not_happen() {
        let (_data, root, w) = watches();
        let folder = root.path().join("many");
        std::fs::create_dir(&folder).unwrap();
        for i in 0..WATCH_ENTRIES_MAX {
            std::fs::File::create(folder.join(format!("f{i:05}"))).unwrap();
        }
        start(&w, "chat1", &folder).unwrap();
        std::fs::File::create(folder.join("a_new_one")).unwrap();
        w.poll(secs(2));
        let read = w.read(secs(3), "chat1", "w1").unwrap();
        assert!(!read.contains("deleted "), "{read}");
    }
}

#[cfg(test)]
mod rest_tests;

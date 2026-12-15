//! The control server's record of notable events: a ring of the last 500,
//! in memory only, so a developer's agent can read what Galamay did without
//! the desktop app's event stream.

use std::collections::VecDeque;

use serde::Serialize;

/// How many events are kept.
pub const LOG_SIZE: usize = 500;

/// Longest text of one event, in characters.
const MAX_TEXT_CHARS: usize = 300;

/// One notable event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogEvent {
    /// Counts from 1 over the whole run of the engine; never reused.
    pub seq: u64,
    /// When it happened, in milliseconds since 1970.
    pub at: i64,
    /// What kind: `task`, `activity`, `delivery`, `pause`, `link`, `probe`,
    /// `refused`, `approval` or `control`.
    pub kind: &'static str,
    /// The task, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The tab, when it is about one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tab: Option<i64>,
    /// What happened, in a sentence.
    pub text: String,
}

/// The ring.
#[derive(Debug, Default)]
pub(crate) struct EventLog {
    next: u64,
    ring: VecDeque<LogEvent>,
}

impl EventLog {
    /// Adds an event, dropping the oldest beyond [`LOG_SIZE`].
    pub(crate) fn push(
        &mut self,
        at: i64,
        kind: &'static str,
        task: Option<&str>,
        tab: Option<i64>,
        text: &str,
    ) {
        self.next += 1;
        let text: String = if text.chars().count() > MAX_TEXT_CHARS {
            let mut t: String = text.chars().take(MAX_TEXT_CHARS - 1).collect();
            t.push('…');
            t
        } else {
            text.to_owned()
        };
        self.ring.push_back(LogEvent {
            seq: self.next,
            at,
            kind,
            task: task.map(str::to_owned),
            tab,
            text,
        });
        while self.ring.len() > LOG_SIZE {
            self.ring.pop_front();
        }
    }

    /// Up to `limit` events with `seq` above `after`, oldest first. The
    /// newest `limit` ones when `after` is `None`.
    pub(crate) fn read(&self, after: Option<u64>, limit: usize) -> Vec<LogEvent> {
        match after {
            Some(a) => self
                .ring
                .iter()
                .filter(|e| e.seq > a)
                .take(limit)
                .cloned()
                .collect(),
            None => {
                let skip = self.ring.len().saturating_sub(limit);
                self.ring.iter().skip(skip).cloned().collect()
            }
        }
    }

    /// The newest sequence number, or 0 before the first event.
    pub(crate) fn newest(&self) -> u64 {
        self.next
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_ring_keeps_the_newest_500_and_numbers_never_repeat() {
        let mut log = EventLog::default();
        for i in 0..650 {
            log.push(i, "task", None, None, &format!("event {i}"));
        }
        let all = log.read(Some(0), 1000);
        assert_eq!(all.len(), LOG_SIZE);
        assert_eq!(all[0].seq, 151);
        assert_eq!(all.last().unwrap().seq, 650);
        assert_eq!(log.newest(), 650);
        let page = log.read(Some(640), 5);
        assert_eq!(
            page.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![641, 642, 643, 644, 645]
        );
        let newest = log.read(None, 3);
        assert_eq!(
            newest.iter().map(|e| e.seq).collect::<Vec<_>>(),
            vec![648, 649, 650]
        );
    }

    #[test]
    fn a_long_text_is_cut() {
        let mut log = EventLog::default();
        log.push(0, "task", None, None, &"x".repeat(1000));
        let e = &log.read(None, 1)[0];
        assert_eq!(e.text.chars().count(), 300);
        assert!(e.text.ends_with('…'));
    }
}

//! The pairing lock: pairing is refused for a growing time after several
//! wrong codes (section 2, "Lockout").
//!
//! - Every failed attempt counts, against any code, from any origin and
//!   connection: the count is for the whole engine, so changing the origin
//!   or the connection does not help. When [`PAIRING_LOCK_FAILURES`] attempts
//!   have failed within [`PAIRING_LOCK_WINDOW`], pairing is locked for the next step
//!   of [`PAIRING_LOCK_STEPS`] (1 minute, then 5, then 30 minutes for every later
//!   lock). The count of failures starts again with each lock.
//! - A locked engine answers `pair` and `pair_share` with `pairing_closed`
//!   (cause `locked`) before it does any work for the exchange, and the app
//!   cannot start a code.
//! - The state is kept in the data folder, so stopping and starting the
//!   engine does not end a lock or empty the count. Times are written as
//!   milliseconds since 1970. A time on the file that is further ahead than
//!   the longest lock is cut back to it, so a wrong clock cannot make a lock
//!   last for days. A file that cannot be read locks pairing for the first
//!   step (fail closed).
//! - Only two things clear it: a pairing that completes, and the user in the
//!   app ([`PairLock::unlock`], which ends a running lock early; starting a
//!   new code after a lock ended also empties the count of failures). The
//!   steps are forgotten after a successful pairing or after
//!   [`PAIRING_LOCK_FORGET`] without a failed attempt. Nothing on the link or the
//!   control server reaches this module.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Failed attempts within [`PAIRING_LOCK_WINDOW`] that lock pairing.
pub const PAIRING_LOCK_FAILURES: usize = 5;

/// The time in which [`PAIRING_LOCK_FAILURES`] failures lock pairing.
pub const PAIRING_LOCK_WINDOW: Duration = Duration::from_secs(10 * 60);

/// How long each lock lasts: the first, the second, and every later one.
pub const PAIRING_LOCK_STEPS: [Duration; 3] = [
    Duration::from_secs(60),
    Duration::from_secs(5 * 60),
    Duration::from_secs(30 * 60),
];

/// Without a failed attempt for this long, the next lock is the first step
/// again.
pub const PAIRING_LOCK_FORGET: Duration = Duration::from_secs(24 * 60 * 60);

/// Name of the lock record in the data folder.
pub const PAIRING_LOCK_FILE: &str = "pairing-lock.json";

const LOCK_VERSION: u32 = 1;

/// What the record on disk holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct LockFile {
    version: u32,
    /// Locks so far since the steps were last forgotten.
    #[serde(default)]
    strikes: u32,
    /// When the recent failed attempts happened, in milliseconds since 1970.
    #[serde(default)]
    failures: Vec<i64>,
    /// When the running lock ends; 0 when there is none.
    #[serde(default)]
    locked_until: i64,
    /// When the last failed attempt happened; 0 when none.
    #[serde(default)]
    last_failure: i64,
}

/// The lock, as the app shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PairingLockStatus {
    /// Seconds until the lock ends, rounded up.
    pub remaining_secs: u64,
}

/// What a failed attempt did to the lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Counted {
    /// Counted; pairing is not locked.
    Counted,
    /// This failure locked pairing, for this long.
    Locked(Duration),
}

#[derive(Debug)]
pub(crate) struct PairLock {
    path: PathBuf,
    /// Wall-clock milliseconds minus the engine clock's milliseconds, fixed
    /// at first use: the engine's clock never jumps, the system's can.
    base: Option<i64>,
    state: LockFile,
    /// A lock began and nobody has been told yet.
    announce: Option<Duration>,
    /// The record could not be read: the first lock step starts at the
    /// first use.
    damaged: bool,
}

fn ms(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl PairLock {
    /// Reads the record in `data_dir`. A missing record means no lock. A
    /// record that cannot be read locks pairing for the first step, and the
    /// returned warning says so.
    pub(crate) fn load(data_dir: &Path) -> (Self, Option<String>) {
        let path = data_dir.join(PAIRING_LOCK_FILE);
        let mut damaged = false;
        let mut warning = None;
        let state = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<LockFile>(&bytes) {
                Ok(f) if f.version == LOCK_VERSION => f,
                _ => {
                    damaged = true;
                    warning = Some(format!(
                        "The pairing lock record {} could not be read, so pairing is locked for a minute.",
                        path.display()
                    ));
                    LockFile::default()
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => LockFile::default(),
            Err(e) => {
                damaged = true;
                warning = Some(format!(
                    "The pairing lock record {} could not be read ({e}), so pairing is locked for a minute.",
                    path.display()
                ));
                LockFile::default()
            }
        };
        (
            Self {
                path,
                base: None,
                state,
                announce: None,
                damaged,
            },
            warning,
        )
    }

    /// The system's time, in milliseconds since 1970, for the engine clock
    /// at `now`.
    fn wall(&mut self, now: Duration) -> i64 {
        let base = *self
            .base
            .get_or_insert_with(|| crate::taskstore::now_ms().saturating_sub(ms(now)));
        base.saturating_add(ms(now))
    }

    /// Cuts values the record holds back to what this engine could have
    /// written, and starts the first lock after an unreadable record. Run
    /// at the start of every call.
    fn settle(&mut self, now: Duration) -> i64 {
        let wall = self.wall(now);
        let longest = ms(PAIRING_LOCK_STEPS[PAIRING_LOCK_STEPS.len() - 1]);
        if self.damaged {
            self.damaged = false;
            self.state.locked_until = wall.saturating_add(ms(PAIRING_LOCK_STEPS[0]));
            self.save();
        }
        if self.state.locked_until > wall.saturating_add(longest) {
            self.state.locked_until = wall.saturating_add(longest);
        }
        let window = ms(PAIRING_LOCK_WINDOW);
        self.state
            .failures
            .retain(|t| wall.saturating_sub(*t) < window);
        for t in &mut self.state.failures {
            *t = (*t).min(wall);
        }
        self.state.last_failure = self.state.last_failure.min(wall);
        if self.state.strikes > 0
            && self.state.locked_until <= wall
            && self.state.last_failure > 0
            && wall.saturating_sub(self.state.last_failure) >= ms(PAIRING_LOCK_FORGET)
        {
            self.state.strikes = 0;
            self.save();
        }
        wall
    }

    /// How long the lock still runs at `now`, or `None` when pairing is not
    /// locked.
    pub(crate) fn remaining(&mut self, now: Duration) -> Option<Duration> {
        let wall = self.settle(now);
        let left = self.state.locked_until.saturating_sub(wall);
        (left > 0).then(|| Duration::from_millis(u64::try_from(left).unwrap_or(0)))
    }

    /// The lock, as the app shows it.
    pub(crate) fn status(&mut self, now: Duration) -> Option<PairingLockStatus> {
        self.remaining(now).map(|d| PairingLockStatus {
            remaining_secs: d.as_secs() + u64::from(d.subsec_nanos() > 0),
        })
    }

    /// An attempt failed (a refused share, a wrong tag, or an exchange that
    /// ended before a right tag). Locks pairing when this is the
    /// [`PAIRING_LOCK_FAILURES`]th within [`PAIRING_LOCK_WINDOW`].
    pub(crate) fn record_failure(&mut self, now: Duration) -> Counted {
        let wall = self.settle(now);
        self.state.failures.push(wall);
        self.state.last_failure = wall;
        let counted = if self.state.failures.len() >= PAIRING_LOCK_FAILURES {
            let step = usize::try_from(self.state.strikes)
                .unwrap_or(usize::MAX)
                .min(PAIRING_LOCK_STEPS.len() - 1);
            let d = PAIRING_LOCK_STEPS[step];
            self.state.strikes = self.state.strikes.saturating_add(1);
            self.state.failures.clear();
            self.state.locked_until = wall.saturating_add(ms(d));
            self.announce = Some(d);
            Counted::Locked(d)
        } else {
            Counted::Counted
        };
        self.save();
        counted
    }

    /// The user starts a new code. After a lock that has ended, the
    /// failures counted since are forgotten and the lock's record goes;
    /// without a lock before it, the count is the engine's and stays. Call
    /// only when [`Self::remaining`] is `None`.
    pub(crate) fn new_code(&mut self, now: Duration) {
        let _ = self.settle(now);
        if self.state.locked_until != 0 {
            self.state.failures.clear();
            self.state.locked_until = 0;
            self.save();
        }
    }

    /// The user ends a running lock early. The count of failures starts
    /// again; the steps are kept, so the next lock is not shorter.
    pub(crate) fn unlock(&mut self, now: Duration) -> bool {
        if self.remaining(now).is_none() {
            return false;
        }
        self.state.failures.clear();
        self.state.locked_until = 0;
        self.save();
        true
    }

    /// A pairing completed: everything is forgotten.
    pub(crate) fn clear(&mut self) {
        if self.state != LockFile::default() {
            self.state = LockFile::default();
            self.save();
        }
    }

    /// A lock that began since the last call, and for how long.
    pub(crate) fn take_announce(&mut self) -> Option<Duration> {
        self.announce.take()
    }

    /// Writes the record (temporary file, flush, rename), or removes it when
    /// it holds nothing. A write that fails changes nothing in memory: the
    /// lock still holds until the engine stops.
    fn save(&self) {
        let empty = self.state.failures.is_empty()
            && self.state.strikes == 0
            && self.state.locked_until == 0;
        if empty {
            let _ = fs::remove_file(&self.path);
            return;
        }
        let mut f = self.state.clone();
        f.version = LOCK_VERSION;
        let Ok(body) = serde_json::to_vec_pretty(&f) else {
            return;
        };
        let tmp = self.path.with_extension("json.tmp");
        let write = || -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&body)?;
            file.sync_all()?;
            fs::rename(&tmp, &self.path)
        };
        let _ = write();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn fresh() -> (tempfile::TempDir, PairLock) {
        let dir = tempfile::tempdir().unwrap();
        let (l, w) = PairLock::load(dir.path());
        assert!(w.is_none());
        (dir, l)
    }

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn fail_n(l: &mut PairLock, n: usize, at: Duration) -> Counted {
        let mut last = Counted::Counted;
        for _ in 0..n {
            last = l.record_failure(at);
        }
        last
    }

    #[test]
    fn four_failures_do_not_lock_and_the_fifth_does() {
        let (_d, mut l) = fresh();
        assert_eq!(fail_n(&mut l, 4, S(0)), Counted::Counted);
        assert_eq!(l.remaining(S(0)), None);
        assert_eq!(l.record_failure(S(1)), Counted::Locked(S(60)));
        assert_eq!(l.remaining(S(1)), Some(S(60)));
        assert_eq!(l.status(S(1)).unwrap().remaining_secs, 60);
        assert_eq!(l.take_announce(), Some(S(60)));
        assert_eq!(l.take_announce(), None);
    }

    #[test]
    fn failures_older_than_the_window_do_not_count() {
        let (_d, mut l) = fresh();
        assert_eq!(fail_n(&mut l, 4, S(0)), Counted::Counted);
        // The fifth, just after the window: only it counts.
        assert_eq!(
            l.record_failure(PAIRING_LOCK_WINDOW + S(1)),
            Counted::Counted
        );
        assert_eq!(l.remaining(PAIRING_LOCK_WINDOW + S(1)), None);
        // Four more within the window of that one lock.
        assert_eq!(
            fail_n(&mut l, 3, PAIRING_LOCK_WINDOW + S(2)),
            Counted::Counted
        );
        assert!(matches!(
            l.record_failure(PAIRING_LOCK_WINDOW + S(3)),
            Counted::Locked(_)
        ));
    }

    #[test]
    fn the_lock_ends_by_itself_and_grows_to_a_cap() {
        let (_d, mut l) = fresh();
        let mut t = S(0);
        for want in [60, 300, 1800, 1800, 1800] {
            assert_eq!(fail_n(&mut l, 5, t), Counted::Locked(S(want)));
            assert_eq!(l.remaining(t + S(want) - S(1)), Some(S(1)));
            assert_eq!(l.remaining(t + S(want)), None);
            t += S(want);
        }
    }

    #[test]
    fn strikes_are_forgotten_after_a_quiet_day_and_after_a_pairing() {
        let (_d, mut l) = fresh();
        assert_eq!(fail_n(&mut l, 5, S(0)), Counted::Locked(S(60)));
        // A quiet day: the next lock is the first step again.
        let later = PAIRING_LOCK_FORGET + S(120);
        assert_eq!(fail_n(&mut l, 5, later), Counted::Locked(S(60)));
        // A pairing clears everything.
        assert_eq!(fail_n(&mut l, 5, later + S(61)), Counted::Locked(S(300)));
        l.clear();
        assert_eq!(l.remaining(later + S(62)), None);
        assert_eq!(fail_n(&mut l, 5, later + S(62)), Counted::Locked(S(60)));
    }

    #[test]
    fn the_user_can_end_a_lock_early_and_the_steps_stay() {
        let (_d, mut l) = fresh();
        fail_n(&mut l, 5, S(0));
        assert!(l.unlock(S(5)));
        assert_eq!(l.remaining(S(5)), None);
        assert!(!l.unlock(S(5)));
        // The count started again, the next lock is the second step.
        assert_eq!(fail_n(&mut l, 4, S(6)), Counted::Counted);
        assert_eq!(l.record_failure(S(6)), Counted::Locked(S(300)));
    }

    #[test]
    fn a_new_code_after_a_lock_forgets_the_failures() {
        let (_d, mut l) = fresh();
        fail_n(&mut l, 5, S(0));
        assert_eq!(fail_n(&mut l, 3, S(61)), Counted::Counted);
        l.new_code(S(62));
        // Three failures were forgotten: four more do not lock.
        assert_eq!(fail_n(&mut l, 4, S(63)), Counted::Counted);
    }

    #[test]
    fn a_restart_keeps_the_lock_and_the_count() {
        let (d, mut l) = fresh();
        assert_eq!(fail_n(&mut l, 2, S(0)), Counted::Counted);
        drop(l);
        let (mut l, w) = PairLock::load(d.path());
        assert!(w.is_none());
        // The two earlier failures still count: three more lock.
        assert_eq!(fail_n(&mut l, 2, S(0)), Counted::Counted);
        assert_eq!(l.record_failure(S(0)), Counted::Locked(S(60)));
        drop(l);
        // A restart does not end the lock; time does.
        let (mut l, _) = PairLock::load(d.path());
        assert!(l.remaining(S(0)).is_some());
        assert!(l.remaining(S(0)).unwrap() > S(55));
        assert_eq!(l.remaining(S(61)), None);
    }

    #[test]
    fn a_clock_that_ran_ahead_cannot_make_a_lock_last_longer_than_the_longest() {
        let d = tempfile::tempdir().unwrap();
        let far = crate::taskstore::now_ms() + 10 * 24 * 3600 * 1000;
        fs::write(
            d.path().join(PAIRING_LOCK_FILE),
            format!(r#"{{"version":1,"strikes":3,"locked_until":{far}}}"#),
        )
        .unwrap();
        let (mut l, _) = PairLock::load(d.path());
        let left = l.remaining(S(0)).unwrap();
        assert!(left <= PAIRING_LOCK_STEPS[2]);
        assert!(left > PAIRING_LOCK_STEPS[2] - S(5));
    }

    #[test]
    fn an_unreadable_record_locks_for_the_first_step() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PAIRING_LOCK_FILE), b"not json").unwrap();
        let (mut l, w) = PairLock::load(d.path());
        assert!(w.unwrap().contains("locked for a minute"));
        let left = l.remaining(S(0)).unwrap();
        assert!(left > S(55) && left <= S(60));
        assert_eq!(l.remaining(S(61)), None);
        // Mended: the next start reads it.
        let (mut l, w) = PairLock::load(d.path());
        assert!(w.is_none());
        assert!(l.remaining(S(0)).unwrap() <= S(60));
    }

    #[test]
    fn nothing_is_kept_when_nothing_is_counted() {
        let (d, mut l) = fresh();
        l.record_failure(S(0));
        assert!(d.path().join(PAIRING_LOCK_FILE).exists());
        l.clear();
        assert!(!d.path().join(PAIRING_LOCK_FILE).exists());
    }
}

#[cfg(test)]
mod rest_tests;

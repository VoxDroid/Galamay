//! Pairing and the stored link key (section 2, "Pairing" and "What the
//! engine stores").
//!
//! - The desktop app starts pairing; the engine makes a six-digit code from
//!   the OS random generator. The code is valid for 120 seconds, for one
//!   successful pairing and for at most five attempts.
//! - Neither side ever sends the code or anything a code can be tested
//!   against offline. The two sides run CPace (`galamay_protocol::auth`):
//!   one share each, then a tag each, the extension's first. The connection
//!   runs the exchange; this module keeps the code and its attempts.
//! - An attempt is counted when the engine reads `pair_share`, before it
//!   computes anything ([`Pairing::begin_attempt`]), so exchanges on several
//!   connections at once cannot add up to more than five. An attempt fails
//!   when its share is refused, its tag `Ta` is wrong, or its connection
//!   ends before a right tag ([`Pairing::fail_attempt`]); the code is void
//!   the moment five attempts have failed.
//! - A right tag makes the new `K` *pending* ([`Pairing::complete`]): the
//!   stored pairing, if any, stays in force, and the code takes no further
//!   attempt. The pending `K` replaces it only when the session exchange on
//!   the same connection succeeds with it ([`Pairing::promote`]): the
//!   engine then writes the record (temporary file, flush, rename). If the
//!   connection ends first, or [`PAIRING_PENDING_TTL`] passes, the pending `K` is
//!   dropped ([`Pairing::drop_pending`]) and the code ends as `unfinished`.
//!   A pending `K` lives in memory only and never survives a restart.
//! - Every way a code ends goes through one function, which records why;
//!   the engine reports each ended code once as the `pairing_closed` event
//!   ([`Pairing::take_ended`]).
//! - Every attempt carries the serial number of the code it was counted
//!   against, so an exchange begun under a code that was replaced, used or
//!   voided since can neither pair nor count against the new code, and is
//!   told which of these happened.
//!
//! - Failed attempts also count for the whole engine ([`crate::pairlock`]):
//!   five within ten minutes, against any code, lock pairing for a growing
//!   time. A locked engine refuses `pair`, `pair_share` and a new code
//!   before it does any work for them.
//!
//! There is one pairing record. Pairing again replaces it. A record written
//! by link version 1 or 2 is treated as no pairing, with a start warning.

use std::collections::VecDeque;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use galamay_protocol::auth::{self, Label};
use galamay_protocol::wire::ClosedCause;
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::events::PairingClosedCause;
use crate::pairlock::{Counted, PairLock, PairingLockStatus};
use crate::secure::{ct_eq, hex, pairing_code, unhex32};

/// How long a pairing code is valid (section 2).
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);

/// How long a pending pairing waits for its session exchange after the
/// right `pair_confirm` (section 2).
pub const PAIRING_PENDING_TTL: Duration = Duration::from_secs(10);

/// Attempts a code allows (section 2): at most this many are counted, and
/// the code is void once this many have failed.
pub const PAIRING_MAX_ATTEMPTS: u32 = 5;

/// The earlier name of [`PAIRING_MAX_ATTEMPTS`].
#[deprecated(note = "use PAIRING_MAX_ATTEMPTS: unfinished attempts count too")]
pub const PAIRING_MAX_WRONG: u32 = PAIRING_MAX_ATTEMPTS;

/// Name of the pairing record in the data folder.
pub const PAIRING_FILE: &str = "pairing.json";

/// The version of the pairing record this engine writes.
const RECORD_VERSION: u32 = 3;

/// Ended codes remembered, so that a late message of an exchange can be
/// told how its code ended.
const HISTORY: usize = 16;

/// The reason given when a pending pairing is dropped.
const UNFINISHED_REASON: &str = "The extension did not finish pairing: its connection ended, or it did not confirm the new key within 10 seconds. The earlier pairing, if any, stays in force.";

/// The start warning for a record of an earlier link version.
pub(crate) const OLD_RECORD_WARNING: &str = "The extension was paired with an earlier version of Galamay, whose pairing cannot be carried over. Pair the extension again: start pairing in the Galamay app and type the code into the extension.";

#[derive(Clone, PartialEq, Eq)]
struct Record {
    origin: String,
    link_key: [u8; 32],
    details: Details,
}

/// Most characters of the name the user gives a pairing.
pub const PAIRING_NAME_MAX_CHARS: usize = 40;

/// What is shown about the paired extension, kept with the pairing record
/// in the data folder. Never used to decide anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingDetails {
    /// The paired extension's origin.
    #[serde(default)]
    pub origin: String,
    /// The name the user gave this pairing, at most 40 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The browser, as the extension last said in `client_info`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<galamay_protocol::wire::ClientInfo>,
    /// The extension's version at its last session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ext_version: Option<String>,
    /// When it paired, in milliseconds since 1970; 0 for a pairing made
    /// before this was recorded.
    #[serde(default)]
    pub paired_at: i64,
    /// When its last session opened, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<i64>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Details {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client: Option<galamay_protocol::wire::ClientInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ext_version: Option<String>,
    #[serde(default)]
    paired_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_connected_at: Option<i64>,
}

impl std::fmt::Debug for Record {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Record")
            .field("origin", &self.origin)
            .field("link_key", &"<hidden>")
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct RecordFile {
    version: u32,
    origin: String,
    link_key: String,
    /// Added to version 3; a record without it reads with none.
    #[serde(default)]
    details: Details,
}

#[derive(Deserialize)]
struct VersionOnly {
    version: u32,
}

/// A right tag's `K`, waiting for the session exchange on connection
/// `conn` to confirm it.
struct Pending {
    conn: u64,
    record: Record,
    until: Duration,
}

struct ActiveCode {
    code: String,
    serial: u64,
    opened_at: Duration,
    /// Attempts counted against the code: shares read. Never more than
    /// [`PAIRING_MAX_ATTEMPTS`].
    started: u32,
    /// Counted attempts that ended without a right tag: a refused share, a
    /// wrong tag, or an exchange that ended before a right tag.
    failed: u32,
    /// The pairing a right tag made, until its session exchange confirms
    /// it.
    pending: Option<Pending>,
}

impl std::fmt::Debug for ActiveCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveCode")
            .field("serial", &self.serial)
            .field("opened_at", &self.opened_at)
            .field("started", &self.started)
            .field("failed", &self.failed)
            .field("pending", &self.pending.as_ref().map(|p| p.conn))
            .finish_non_exhaustive()
    }
}

/// Why a `pair`, `pair_share` or `pair_confirm` gets `pairing_closed`; each
/// is sent as the error's `cause` (section 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClosedWhy {
    /// No code is open here.
    NoneActive,
    /// The code is older than 120 seconds.
    Expired,
    /// The code was replaced by a new one.
    Replaced,
    /// Pairing was cancelled in the app.
    Cancelled,
    /// Another exchange paired with the code (or tried to and did not
    /// finish): it is used up.
    Used,
    /// The code's fifth attempt failed: the code is void.
    Void,
    /// All five attempts of the code have been started; some are still
    /// running, so the code is not void yet, but it takes no new attempt.
    AllStarted,
    /// A pairing with this code is waiting for its session exchange.
    Finishing,
    /// A pairing with this code got its right tag but did not finish.
    Unfinished,
    /// Several wrong codes in a row locked pairing for a while.
    Locked,
}

impl ClosedWhy {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::NoneActive => {
                "No pairing is open. Start pairing in the Galamay app to get a new code."
            }
            Self::Expired => {
                "The pairing code has expired. Start pairing in the Galamay app to get a new code."
            }
            Self::Replaced => {
                "This code was replaced by a newer one. Type the code the Galamay app shows now."
            }
            Self::Cancelled => "Pairing was cancelled in the Galamay app.",
            Self::Used => {
                "This code has been used already. Start pairing in the Galamay app to get a new code."
            }
            Self::Void => {
                "All five attempts with this code failed or were not finished, so the code is void. Start pairing in the Galamay app to get a new one."
            }
            Self::AllStarted => {
                "All five attempts with this code have been started. Start pairing in the Galamay app to get a new code."
            }
            Self::Finishing => {
                "A pairing with this code is finishing. If it does not, start pairing in the Galamay app to get a new code."
            }
            Self::Unfinished => {
                "A pairing with this code did not finish, so the code is used up. Start pairing in the Galamay app to get a new code."
            }
            Self::Locked => {
                "Pairing is locked after several wrong codes. Wait for the lock to end, then start pairing in the Galamay app to get a new code."
            }
        }
    }

    /// The `cause` of the `pairing_closed` error.
    pub(crate) fn cause(self) -> ClosedCause {
        match self {
            Self::NoneActive => ClosedCause::NoneOpen,
            Self::Expired => ClosedCause::Expired,
            Self::Replaced => ClosedCause::Replaced,
            Self::Cancelled => ClosedCause::Cancelled,
            Self::Used => ClosedCause::Used,
            Self::Void => ClosedCause::Attempts,
            Self::AllStarted => ClosedCause::AllStarted,
            Self::Finishing => ClosedCause::Finishing,
            Self::Unfinished => ClosedCause::Unfinished,
            Self::Locked => ClosedCause::Locked,
        }
    }

    fn of(cause: PairingClosedCause) -> Self {
        match cause {
            PairingClosedCause::Paired => Self::Used,
            PairingClosedCause::Unfinished => Self::Unfinished,
            PairingClosedCause::Attempts => Self::Void,
            PairingClosedCause::Expired => Self::Expired,
            PairingClosedCause::Replaced => Self::Replaced,
            PairingClosedCause::Cancelled => Self::Cancelled,
            PairingClosedCause::Locked => Self::Locked,
            _ => Self::NoneActive,
        }
    }
}

/// A code that ended: what the `pairing_closed` event reports. Each code
/// ends exactly once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeEnded {
    pub cause: PairingClosedCause,
    pub reason: String,
}

/// A pending pairing that its session exchange confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Promoted {
    /// The origin now paired.
    pub origin: String,
}

/// The nonces and port of one exchange.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Exchange {
    /// The port the engine listens on.
    pub port: u16,
    /// The extension's nonce.
    pub ne: [u8; 32],
    /// The engine's nonce.
    pub ng: [u8; 32],
}

/// One counted attempt: the code to run CPace with, and the serial of the
/// code it counts against.
pub(crate) struct Attempt {
    pub code: String,
    pub serial: u64,
}

impl std::fmt::Debug for Attempt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attempt")
            .field("serial", &self.serial)
            .finish_non_exhaustive()
    }
}

/// What a failed attempt leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failed {
    /// The code stays open: answer `bad_code`.
    BadCode,
    /// The code is void or gone: answer `pairing_closed`.
    Closed(ClosedWhy),
}

/// Pairing state: the active code, if any, the stored record, and the codes
/// that ended since the engine last reported them.
#[derive(Debug)]
pub(crate) struct Pairing {
    path: PathBuf,
    active: Option<ActiveCode>,
    next_serial: u64,
    record: Option<Record>,
    ended: Vec<CodeEnded>,
    history: VecDeque<(u64, PairingClosedCause)>,
    /// The lock after several wrong codes, kept across restarts.
    lock: PairLock,
}

enum Loaded {
    Record(Record),
    OldVersion,
    Damaged,
}

impl Pairing {
    /// Loads the record from `data_dir`. A missing record means not paired.
    /// A record that cannot be read, or one of an earlier link version, also
    /// means not paired (fail closed: the extension must pair again); the
    /// returned warning says why.
    pub(crate) fn load(data_dir: &Path) -> (Self, Option<String>) {
        let path = data_dir.join(PAIRING_FILE);
        let mut warning = None;
        let record = match fs::read(&path) {
            Ok(bytes) => match parse_record(&bytes) {
                Loaded::Record(r) => Some(r),
                Loaded::OldVersion => {
                    warning = Some(OLD_RECORD_WARNING.to_owned());
                    None
                }
                Loaded::Damaged => {
                    warning = Some(format!(
                        "The pairing record {} could not be read, so the extension has to pair again.",
                        path.display()
                    ));
                    None
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                warning = Some(format!(
                    "The pairing record {} could not be read ({e}), so the extension has to pair again.",
                    path.display()
                ));
                None
            }
        };
        let (lock, lock_warning) = PairLock::load(data_dir);
        let warning = match (warning, lock_warning) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        };
        (
            Self {
                path,
                active: None,
                next_serial: 1,
                record,
                ended: Vec::new(),
                history: VecDeque::new(),
                lock,
            },
            warning,
        )
    }

    /// The record's file, in the engine's data folder.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Ends the active code, if any, for `cause`. The one place a code
    /// ends, so each code is reported exactly once.
    fn end(&mut self, cause: PairingClosedCause, reason: String) {
        if let Some(a) = self.active.take() {
            if self.history.len() >= HISTORY {
                self.history.pop_front();
            }
            self.history.push_back((a.serial, cause));
            self.ended.push(CodeEnded { cause, reason });
        }
    }

    /// How the code `serial` ended, as the answer to a late message of one
    /// of its exchanges.
    fn why_gone(&self, serial: u64) -> ClosedWhy {
        if self.active.as_ref().is_some_and(|a| a.serial > serial) {
            // Replaced, even if the history no longer holds it.
            if let Some((_, c)) = self.history.iter().find(|(s, _)| *s == serial) {
                return ClosedWhy::of(*c);
            }
            return ClosedWhy::Replaced;
        }
        self.history
            .iter()
            .find(|(s, _)| *s == serial)
            .map_or(ClosedWhy::NoneActive, |(_, c)| ClosedWhy::of(*c))
    }

    /// The codes that ended since the last call, oldest first. The engine
    /// reports each as a `pairing_closed` event right after the operation
    /// that ended it.
    pub(crate) fn take_ended(&mut self) -> Vec<CodeEnded> {
        std::mem::take(&mut self.ended)
    }

    /// Whether the active code is past its 120 seconds at `now`. A code
    /// whose pairing is pending is not: its right tag came in time, and the
    /// pending pairing has its own deadline.
    fn expired(&self, now: Duration) -> bool {
        self.active.as_ref().is_some_and(|a| {
            a.pending.is_none() && now.saturating_sub(a.opened_at) >= PAIRING_CODE_TTL
        })
    }

    /// Starts pairing: a new code, valid from `now`. An earlier code ends
    /// (`replaced`, or `expired` if its time was already up), and exchanges
    /// begun under it can no longer pair; a pairing pending under it is
    /// dropped.
    pub(crate) fn start(&mut self, now: Duration) -> Result<String, EngineError> {
        if let Some(left) = self.lock.remaining(now) {
            return Err(EngineError::Refused(format!(
                "Pairing is locked after several wrong codes. It can be tried again in {}, or you can end the lock in the Galamay app.",
                wait_text(left)
            )));
        }
        let code = pairing_code(&self.path)?;
        self.lock.new_code(now);
        self.expire(now);
        self.end(
            PairingClosedCause::Replaced,
            "A new pairing code replaced this one.".into(),
        );
        let serial = self.next_serial;
        self.next_serial += 1;
        self.active = Some(ActiveCode {
            code: code.clone(),
            serial,
            opened_at: now,
            started: 0,
            failed: 0,
            pending: None,
        });
        Ok(code)
    }

    /// Ends the active code (`cancelled`), dropping a pairing pending under
    /// it. Returns whether one was active.
    pub(crate) fn cancel(&mut self, now: Duration) -> bool {
        self.expire(now);
        let was = self.active.is_some();
        self.end(
            PairingClosedCause::Cancelled,
            "Pairing was cancelled.".into(),
        );
        was
    }

    /// Whether a code is open at `now`: started and not yet ended. A code
    /// whose five attempts have all been started but are not all over, or
    /// whose pairing is pending, still counts as open: it may still pair.
    /// Each of those states lasts at most 10 seconds (section 2).
    pub(crate) fn is_open(&self, now: Duration) -> bool {
        self.active.as_ref().is_some_and(|a| {
            a.pending
                .as_ref()
                .map_or(now.saturating_sub(a.opened_at) < PAIRING_CODE_TTL, |p| {
                    now < p.until
                })
        })
    }

    /// Ends the code if its time is up (`expired`), or if its pending
    /// pairing was not confirmed in time (`unfinished`).
    pub(crate) fn expire(&mut self, now: Duration) {
        if self.expired(now) {
            self.end(
                PairingClosedCause::Expired,
                "The pairing code expired.".into(),
            );
        }
        let late = self
            .active
            .as_ref()
            .and_then(|a| a.pending.as_ref())
            .is_some_and(|p| now >= p.until);
        if late {
            self.end(PairingClosedCause::Unfinished, UNFINISHED_REASON.into());
        }
    }

    /// The active code if it is still usable at `now` for a new attempt.
    fn usable(&mut self, now: Duration) -> Result<&mut ActiveCode, ClosedWhy> {
        if self.expired(now) {
            self.expire(now);
            return Err(ClosedWhy::Expired);
        }
        self.active.as_mut().ok_or(ClosedWhy::NoneActive)
    }

    /// Answers the `pair` query: the serial of the open code when it can
    /// still take an attempt, or why not. Never counts an attempt. The
    /// exchange is bound to that code: its share counts only against it.
    pub(crate) fn query(&mut self, now: Duration) -> Result<u64, ClosedWhy> {
        if self.lock.remaining(now).is_some() {
            return Err(ClosedWhy::Locked);
        }
        let a = self.usable(now)?;
        if a.pending.is_some() {
            return Err(ClosedWhy::Finishing);
        }
        if a.started >= PAIRING_MAX_ATTEMPTS {
            return Err(ClosedWhy::AllStarted);
        }
        Ok(a.serial)
    }

    /// A `pair_share` arrived for the exchange that `pair` bound to code
    /// `serial`: counts one attempt against that code and returns it to run
    /// CPace with, or why no attempt is possible. A code that ended since
    /// (replaced, cancelled, used, void, expired) answers with how it ended,
    /// and a newer code is never touched. Called before anything is
    /// computed from the share. Every attempt counted here must end in
    /// [`Self::fail_attempt`] or [`Self::complete`].
    pub(crate) fn begin_attempt(
        &mut self,
        serial: u64,
        now: Duration,
    ) -> Result<Attempt, ClosedWhy> {
        if self.lock.remaining(now).is_some() {
            return Err(ClosedWhy::Locked);
        }
        let a = self.of_serial(serial, now)?;
        if a.pending.is_some() {
            return Err(ClosedWhy::Finishing);
        }
        if a.started >= PAIRING_MAX_ATTEMPTS {
            return Err(ClosedWhy::AllStarted);
        }
        a.started += 1;
        Ok(Attempt {
            code: a.code.clone(),
            serial: a.serial,
        })
    }

    /// The active code if attempt `serial` still counts against it, or how
    /// its code ended.
    fn of_serial(&mut self, serial: u64, now: Duration) -> Result<&mut ActiveCode, ClosedWhy> {
        self.expire(now);
        let live = self.active.as_ref().is_some_and(|a| a.serial == serial);
        if !live {
            return Err(self.why_gone(serial));
        }
        self.active.as_mut().ok_or(ClosedWhy::NoneActive)
    }

    /// The attempt `serial` failed: its share was refused, its tag was
    /// wrong, or its exchange ended before a right tag (the connection
    /// closed, or ran past the 10 seconds of an exchange). The code is void
    /// (`attempts`) once five attempts have failed. An attempt of a code
    /// that is gone changes nothing; the answer says how it ended.
    pub(crate) fn fail_attempt(&mut self, serial: u64, now: Duration) -> Failed {
        let a = match self.of_serial(serial, now) {
            Ok(a) => a,
            Err(why) => return Failed::Closed(why),
        };
        a.failed += 1;
        let void = a.failed >= PAIRING_MAX_ATTEMPTS;
        let locked = matches!(self.lock.record_failure(now), Counted::Locked(_));
        if void {
            self.end(
                PairingClosedCause::Attempts,
                "All five attempts with this code failed or were not finished, so the code is void."
                    .into(),
            );
            return Failed::Closed(ClosedWhy::Void);
        }
        if locked {
            // A pairing that is already pending finishes or times out on
            // its own; any other code ends now.
            if self.active.as_ref().is_some_and(|a| a.pending.is_none()) {
                self.end(
                    PairingClosedCause::Locked,
                    "Pairing was locked after several wrong codes.".into(),
                );
            }
            return Failed::Closed(ClosedWhy::Locked);
        }
        Failed::BadCode
    }

    /// The attempt `serial` confirmed on connection `conn`: the
    /// extension's tag was right. The new `K` becomes pending for `conn`
    /// until [`PAIRING_PENDING_TTL`] after `now`; the stored pairing is untouched.
    /// `Err(why)` when the code was replaced, used, cancelled, voided or
    /// expired since the attempt began, or another right tag is pending.
    pub(crate) fn complete(
        &mut self,
        serial: u64,
        conn: u64,
        origin: &str,
        link_key: [u8; 32],
        now: Duration,
    ) -> Result<(), ClosedWhy> {
        let a = self.of_serial(serial, now)?;
        if a.pending.is_some() {
            return Err(ClosedWhy::Finishing);
        }
        a.pending = Some(Pending {
            conn,
            record: Record {
                origin: origin.to_owned(),
                link_key,
                details: Details {
                    paired_at: crate::taskstore::now_ms(),
                    ..Details::default()
                },
            },
            until: now.saturating_add(PAIRING_PENDING_TTL),
        });
        Ok(())
    }

    /// The pending `K` of connection `conn`, if it has one in time.
    fn pending_of(&self, conn: u64, now: Duration) -> Option<&Record> {
        self.active
            .as_ref()
            .and_then(|a| a.pending.as_ref())
            .filter(|p| p.conn == conn && now < p.until)
            .map(|p| &p.record)
    }

    /// `None` while connection `conn` still holds the pending pairing that
    /// attempt `serial` made; otherwise how its code ended (its 10 seconds
    /// ran out, which ends it now, or it was replaced or cancelled in the
    /// app). Report the ends after calling this.
    pub(crate) fn pending_gone(
        &mut self,
        serial: u64,
        conn: u64,
        now: Duration,
    ) -> Option<ClosedWhy> {
        self.expire(now);
        if self.pending_of(conn, now).is_some() {
            return None;
        }
        Some(self.why_gone(serial))
    }

    /// Whether connection `conn` holds a pending pairing at `now`.
    #[cfg(test)]
    pub(crate) fn has_pending(&self, conn: u64, now: Duration) -> bool {
        self.pending_of(conn, now).is_some()
    }

    /// The engine's session proof under connection `conn`'s pending `K`.
    pub(crate) fn pending_engine_proof(
        &self,
        conn: u64,
        ex: &Exchange,
        now: Duration,
    ) -> Option<[u8; 32]> {
        let r = self.pending_of(conn, now)?;
        Some(auth::proof(
            &r.link_key,
            Label::LinkEngine,
            ex.port,
            &ex.ne,
            &ex.ng,
        ))
    }

    /// Whether `proof` is the extension's session proof under connection
    /// `conn`'s pending `K`, from `origin`.
    pub(crate) fn check_pending_proof(
        &self,
        conn: u64,
        proof: &[u8; 32],
        ex: &Exchange,
        origin: &str,
        now: Duration,
    ) -> bool {
        let Some(r) = self.pending_of(conn, now) else {
            return false;
        };
        let proof_ok = auth::verify(
            &r.link_key,
            Label::LinkExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
            proof,
        );
        proof_ok & ct_eq(origin.as_bytes(), r.origin.as_bytes())
    }

    /// The session exchange on connection `conn` succeeded under its
    /// pending `K`: stores it with its origin (replacing any earlier
    /// pairing) and ends the code (`paired`). `Ok(None)` when `conn` has no
    /// pending pairing (any more). If the record cannot be written, the
    /// earlier pairing stays and the code ends (`error`).
    pub(crate) fn promote(
        &mut self,
        conn: u64,
        now: Duration,
    ) -> Result<Option<Promoted>, EngineError> {
        let Some(record) = self.pending_of(conn, now).cloned() else {
            return Ok(None);
        };
        if let Err(e) = write_record(&self.path, &record) {
            self.end(
                PairingClosedCause::Error,
                format!("The pairing could not be saved: {e}"),
            );
            return Err(e);
        }
        let origin = record.origin.clone();
        self.record = Some(record);
        self.lock.clear();
        self.end(PairingClosedCause::Paired, "An extension paired.".into());
        Ok(Some(Promoted { origin }))
    }

    /// [`Self::promote`] when `proof` is the extension's session proof under
    /// the pending `K`. `None` when it is not, or nothing is pending.
    pub(crate) fn confirm(
        &mut self,
        conn: u64,
        proof: &[u8; 32],
        ex: &Exchange,
        origin: &str,
        now: Duration,
    ) -> Option<Result<Promoted, EngineError>> {
        if !self.check_pending_proof(conn, proof, ex, origin, now) {
            return None;
        }
        self.promote(conn, now).transpose()
    }

    /// Connection `conn` ended, or its session exchange failed, while it
    /// held a pending pairing: the pending `K` is dropped, the stored
    /// pairing stays, and the code ends (`unfinished`).
    pub(crate) fn drop_pending(&mut self, conn: u64) {
        let held = self
            .active
            .as_ref()
            .and_then(|a| a.pending.as_ref())
            .is_some_and(|p| p.conn == conn);
        if held {
            self.end(PairingClosedCause::Unfinished, UNFINISHED_REASON.into());
        }
    }

    /// The lock after several wrong codes, while there is one.
    pub(crate) fn lock_status(&mut self, now: Duration) -> Option<PairingLockStatus> {
        self.lock.status(now)
    }

    /// The user ends a running lock early. Returns whether there was one.
    /// Only the app calls this: no message of the link or the control
    /// server reaches it.
    pub(crate) fn unlock(&mut self, now: Duration) -> bool {
        self.lock.unlock(now)
    }

    /// A lock that began since the last call, and for how long. The engine
    /// reports it once as the `pairing_locked` event.
    pub(crate) fn take_lock_notice(&mut self) -> Option<Duration> {
        self.lock.take_announce()
    }

    /// Whether a connection from `origin` may start the session exchange:
    /// there is a pairing, and it is with that origin.
    pub(crate) fn is_paired_with(&self, origin: &str) -> bool {
        self.record
            .as_ref()
            .is_some_and(|r| ct_eq(origin.as_bytes(), r.origin.as_bytes()))
    }

    /// The engine's proof for the session exchange `ex` (in `challenge`), or
    /// `None` when not paired.
    pub(crate) fn engine_proof(&self, ex: &Exchange) -> Option<[u8; 32]> {
        let r = self.record.as_ref()?;
        Some(auth::proof(
            &r.link_key,
            Label::LinkEngine,
            ex.port,
            &ex.ne,
            &ex.ng,
        ))
    }

    /// Whether `proof` (in `prove`) is the extension's proof for the session
    /// exchange `ex`, on a connection from `origin`.
    pub(crate) fn check_extension_proof(
        &self,
        proof: &[u8; 32],
        ex: &Exchange,
        origin: &str,
    ) -> bool {
        let Some(r) = &self.record else {
            return false;
        };
        let proof_ok = auth::verify(
            &r.link_key,
            Label::LinkExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
            proof,
        );
        let origin_ok = ct_eq(origin.as_bytes(), r.origin.as_bytes());
        proof_ok & origin_ok
    }

    /// The paired origin, if any.
    pub(crate) fn paired_origin(&self) -> Option<&str> {
        self.record.as_ref().map(|r| r.origin.as_str())
    }

    /// What is shown about the pairing, if there is one.
    pub(crate) fn details(&self) -> Option<PairingDetails> {
        self.record.as_ref().map(|r| PairingDetails {
            origin: r.origin.clone(),
            name: r.details.name.clone(),
            client: r.details.client.clone(),
            ext_version: r.details.ext_version.clone(),
            paired_at: r.details.paired_at,
            last_connected_at: r.details.last_connected_at,
        })
    }

    /// A session opened: records the browser it named and the time.
    pub(crate) fn note_session(
        &mut self,
        ext_version: &str,
        at_ms: i64,
    ) -> Result<(), EngineError> {
        let Some(r) = self.record.as_mut() else {
            return Ok(());
        };
        r.details.ext_version = Some(ext_version.chars().take(64).collect());
        r.details.last_connected_at = Some(at_ms);
        let r = r.clone();
        write_record(&self.path, &r)
    }

    /// The browser's details, from `client_info` of a proven session.
    pub(crate) fn note_client(
        &mut self,
        client: galamay_protocol::wire::ClientInfo,
    ) -> Result<(), EngineError> {
        let Some(r) = self.record.as_mut() else {
            return Ok(());
        };
        r.details.client = Some(client);
        let r = r.clone();
        write_record(&self.path, &r)
    }

    /// Gives the pairing a name, or takes it away with `None` or blank
    /// text. Returns whether there is a pairing.
    pub(crate) fn rename(&mut self, name: Option<&str>) -> Result<bool, EngineError> {
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        if let Some(n) = name {
            if n.chars().count() > PAIRING_NAME_MAX_CHARS || n.chars().any(char::is_control) {
                return Err(EngineError::Refused(format!(
                    "a pairing's name is at most {PAIRING_NAME_MAX_CHARS} characters without control characters"
                )));
            }
        }
        let Some(r) = self.record.as_mut() else {
            return Ok(false);
        };
        r.details.name = name.map(str::to_owned);
        let r = r.clone();
        write_record(&self.path, &r)?;
        Ok(true)
    }

    /// Forgets the pairing. Returns whether there was one.
    pub(crate) fn unpair(&mut self) -> Result<bool, EngineError> {
        let was = self.record.take().is_some();
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(EngineError::Io(format!(
                    "the pairing record {} could not be removed: {e}",
                    self.path.display()
                )));
            }
        }
        Ok(was)
    }
}

/// How long a lock still runs, in words: "40 seconds" or "5 minutes".
pub(crate) fn wait_text(left: Duration) -> String {
    let secs = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    if secs < 60 {
        return format!("{secs} second{}", if secs == 1 { "" } else { "s" });
    }
    let mins = secs.div_ceil(60);
    format!("{mins} minute{}", if mins == 1 { "" } else { "s" })
}

fn parse_record(bytes: &[u8]) -> Loaded {
    let Ok(v) = serde_json::from_slice::<VersionOnly>(bytes) else {
        return Loaded::Damaged;
    };
    if v.version == 1 || v.version == 2 {
        return Loaded::OldVersion;
    }
    let Ok(f) = serde_json::from_slice::<RecordFile>(bytes) else {
        return Loaded::Damaged;
    };
    if f.version != RECORD_VERSION || !crate::link::origin_is_extension(&f.origin) {
        return Loaded::Damaged;
    }
    match unhex32(&f.link_key) {
        Some(link_key) => Loaded::Record(Record {
            origin: f.origin,
            link_key,
            details: f.details,
        }),
        None => Loaded::Damaged,
    }
}

fn write_record(path: &Path, record: &Record) -> Result<(), EngineError> {
    let failed = |what: &'static str| {
        move |e: std::io::Error| {
            EngineError::Io(format!(
                "the pairing record {} could not be {what}: {e}",
                path.display()
            ))
        }
    };
    let tmp = path.with_extension("json.tmp");
    serde_json::to_vec_pretty(&RecordFile {
        version: RECORD_VERSION,
        origin: record.origin.clone(),
        link_key: hex(&record.link_key),
        details: record.details.clone(),
    })
    .map_err(std::io::Error::from)
    .and_then(|body| fs::File::create(&tmp).and_then(|mut f| f.write_all(&body).map(|()| f)))
    .map_err(failed("written"))
    // The file is closed at the end of this step, before the rename.
    .and_then(|f| f.sync_all().map_err(failed("flushed")))
    .and_then(|()| fs::rename(&tmp, path).map_err(failed("saved")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
    const PORT: u16 = 47615;

    fn fresh() -> (tempfile::TempDir, Pairing) {
        let dir = tempfile::tempdir().unwrap();
        let (p, w) = Pairing::load(dir.path());
        assert!(w.is_none());
        (dir, p)
    }

    fn ex(n: u8) -> Exchange {
        Exchange {
            port: PORT,
            ne: [n; 32],
            ng: [n.wrapping_add(100); 32],
        }
    }

    const T0: Duration = Duration::ZERO;
    const CONN: u64 = 1;

    /// An exchange as the link runs it: `pair` binds it to the open code,
    /// then its share counts against that code.
    fn begin(p: &mut Pairing, now: Duration) -> Result<Attempt, ClosedWhy> {
        let serial = p.query(now)?;
        p.begin_attempt(serial, now)
    }

    /// Pairs fully: a right tag, then the session exchange's promotion.
    fn pair(p: &mut Pairing, key: [u8; 32]) {
        p.start(T0).unwrap();
        let a = begin(p, T0).unwrap();
        p.complete(a.serial, CONN, ORIGIN, key, T0).unwrap();
        assert!(p.promote(CONN, T0).unwrap().is_some());
    }

    fn session_proof(key: &[u8; 32], ex: &Exchange) -> [u8; 32] {
        auth::proof(key, Label::LinkExtension, ex.port, &ex.ne, &ex.ng)
    }

    fn causes(p: &mut Pairing) -> Vec<PairingClosedCause> {
        p.take_ended().into_iter().map(|e| e.cause).collect()
    }

    #[test]
    fn no_attempt_without_an_active_code() {
        let (_d, mut p) = fresh();
        assert_eq!(p.query(T0), Err(ClosedWhy::NoneActive));
        assert_eq!(begin(&mut p, T0).unwrap_err(), ClosedWhy::NoneActive);
        assert!(causes(&mut p).is_empty());
    }

    #[test]
    fn a_share_counts_only_against_the_code_its_pair_saw() {
        // Replaced in between: told so, and the new code is untouched.
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let old = p.query(T0).unwrap();
        p.start(T0).unwrap();
        assert_eq!(p.begin_attempt(old, T0).unwrap_err(), ClosedWhy::Replaced);
        assert_eq!(p.active.as_ref().unwrap().started, 0);
        // Cancelled in between.
        let s = p.query(T0).unwrap();
        assert!(p.cancel(T0));
        assert_eq!(p.begin_attempt(s, T0).unwrap_err(), ClosedWhy::Cancelled);
        // Used in between.
        p.start(T0).unwrap();
        let s = p.query(T0).unwrap();
        let a = begin(&mut p, T0).unwrap();
        p.complete(a.serial, CONN, ORIGIN, [1; 32], T0).unwrap();
        p.promote(CONN, T0).unwrap();
        assert_eq!(p.begin_attempt(s, T0).unwrap_err(), ClosedWhy::Used);
        // Void in between.
        p.start(T0).unwrap();
        let s = p.query(T0).unwrap();
        for _ in 0..PAIRING_MAX_ATTEMPTS {
            let a = begin(&mut p, T0).unwrap();
            let _ = p.fail_attempt(a.serial, T0);
        }
        // The five failures also locked pairing: a late share is told so.
        assert_eq!(p.begin_attempt(s, T0).unwrap_err(), ClosedWhy::Locked);
        assert!(p.unlock(T0));
        assert_eq!(p.begin_attempt(s, T0).unwrap_err(), ClosedWhy::Void);
        // A code started after a void one takes nothing from the old share.
        p.start(T0).unwrap();
        assert_eq!(p.begin_attempt(s, T0).unwrap_err(), ClosedWhy::Void);
        assert_eq!(p.active.as_ref().unwrap().started, 0);
    }

    #[test]
    fn the_query_never_counts_an_attempt() {
        let (_d, mut p) = fresh();
        let code = p.start(T0).unwrap();
        for _ in 0..100 {
            assert!(p.query(T0).is_ok());
        }
        let a = begin(&mut p, T0).unwrap();
        assert_eq!(a.code, code);
        assert_eq!(p.active.as_ref().unwrap().started, 1);
    }

    #[test]
    fn a_code_takes_at_most_five_attempts_even_in_parallel() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let serials: Vec<u64> = (0..5).map(|_| begin(&mut p, T0).unwrap().serial).collect();
        // All five started: no sixth, but the code is not void yet and
        // nothing is reported.
        assert_eq!(begin(&mut p, T0).unwrap_err(), ClosedWhy::AllStarted);
        assert_eq!(p.query(T0), Err(ClosedWhy::AllStarted));
        assert!(p.is_open(T0));
        assert!(causes(&mut p).is_empty());
        // Four fail; the code stays until the fifth has failed too.
        for s in &serials[..4] {
            assert_eq!(p.fail_attempt(*s, T0), Failed::BadCode);
        }
        assert!(p.is_open(T0));
        assert_eq!(
            p.fail_attempt(serials[4], T0),
            Failed::Closed(ClosedWhy::Void)
        );
        assert!(!p.is_open(T0));
        assert_eq!(causes(&mut p), [PairingClosedCause::Attempts]);
        // Reported once; a late message is told how the code ended.
        assert_eq!(
            p.fail_attempt(serials[4], T0),
            Failed::Closed(ClosedWhy::Void)
        );
        assert!(causes(&mut p).is_empty());
    }

    #[test]
    fn a_right_tag_in_flight_always_pairs_whatever_the_others_do() {
        // The honest exchange is one of the five counted, so at most four
        // others can fail: the code cannot be void under it.
        for honest in 0..5 {
            let (_d, mut p) = fresh();
            p.start(T0).unwrap();
            let serials: Vec<u64> = (0..5).map(|_| begin(&mut p, T0).unwrap().serial).collect();
            for (i, s) in serials.iter().enumerate() {
                if i != honest {
                    assert_eq!(p.fail_attempt(*s, T0), Failed::BadCode);
                }
            }
            assert_eq!(
                p.complete(serials[honest], CONN, ORIGIN, [7; 32], T0),
                Ok(())
            );
            assert!(p.promote(CONN, T0).unwrap().is_some());
            assert_eq!(causes(&mut p), [PairingClosedCause::Paired]);
        }
    }

    #[test]
    fn a_right_tag_is_pending_until_its_session_exchange_confirms_it() {
        let (_d, mut p) = fresh();
        pair(&mut p, [1; 32]);
        causes(&mut p);
        p.start(T0).unwrap();
        let a = begin(&mut p, T0).unwrap();
        p.complete(a.serial, CONN, ORIGIN, [2; 32], T0).unwrap();
        // Pending: the old key is still the stored one, the code takes no
        // new attempt, and nothing is reported yet.
        let e = ex(1);
        assert!(p.check_extension_proof(&session_proof(&[1; 32], &e), &e, ORIGIN));
        assert!(!p.check_extension_proof(&session_proof(&[2; 32], &e), &e, ORIGIN));
        assert!(p.has_pending(CONN, T0));
        assert!(!p.has_pending(CONN + 1, T0));
        assert_eq!(p.query(T0), Err(ClosedWhy::Finishing));
        assert_eq!(begin(&mut p, T0).unwrap_err(), ClosedWhy::Finishing);
        assert!(p.is_open(T0));
        assert!(causes(&mut p).is_empty());
        // Only this connection proves under the pending key.
        assert_eq!(
            p.pending_engine_proof(CONN, &e, T0),
            Some(auth::proof(&[2; 32], Label::LinkEngine, PORT, &e.ne, &e.ng))
        );
        assert_eq!(p.pending_engine_proof(CONN + 1, &e, T0), None);
        assert!(p.check_pending_proof(CONN, &session_proof(&[2; 32], &e), &e, ORIGIN, T0));
        assert!(!p.check_pending_proof(CONN + 1, &session_proof(&[2; 32], &e), &e, ORIGIN, T0));
        assert!(!p.check_pending_proof(CONN, &session_proof(&[1; 32], &e), &e, ORIGIN, T0));
        // Confirmed: the new key replaces the old one.
        assert_eq!(
            p.promote(CONN, T0).unwrap(),
            Some(Promoted {
                origin: ORIGIN.into()
            })
        );
        assert!(p.check_extension_proof(&session_proof(&[2; 32], &e), &e, ORIGIN));
        assert!(!p.check_extension_proof(&session_proof(&[1; 32], &e), &e, ORIGIN));
        assert_eq!(causes(&mut p), [PairingClosedCause::Paired]);
        assert!(!p.is_open(T0));
    }

    #[test]
    fn a_pending_pairing_that_is_not_confirmed_leaves_the_old_one() {
        let e = ex(2);
        // Dropped because its connection ended, or because its 10 seconds
        // ran out.
        for by_time in [false, true] {
            let (d, mut p) = fresh();
            pair(&mut p, [1; 32]);
            causes(&mut p);
            p.start(T0).unwrap();
            let a = begin(&mut p, T0).unwrap();
            p.complete(a.serial, CONN, ORIGIN, [2; 32], T0).unwrap();
            if by_time {
                p.expire(PAIRING_PENDING_TTL - Duration::from_millis(1));
                assert!(causes(&mut p).is_empty());
                p.expire(PAIRING_PENDING_TTL);
            } else {
                p.drop_pending(CONN + 1);
                assert!(causes(&mut p).is_empty());
                p.drop_pending(CONN);
            }
            assert_eq!(causes(&mut p), [PairingClosedCause::Unfinished]);
            assert!(!p.is_open(T0));
            assert_eq!(p.promote(CONN, T0).unwrap(), None);
            assert!(p.check_extension_proof(&session_proof(&[1; 32], &e), &e, ORIGIN));
            // A late message of that exchange is told it did not finish.
            assert_eq!(
                p.fail_attempt(a.serial, T0),
                Failed::Closed(ClosedWhy::Unfinished)
            );
            // And the record on disk is the old one.
            let (again, _) = Pairing::load(d.path());
            assert!(again.check_extension_proof(&session_proof(&[1; 32], &e), &e, ORIGIN));
        }
    }

    #[test]
    fn a_pending_pairing_outlives_the_code_s_120_seconds_but_not_its_own_10() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let a = begin(&mut p, Duration::from_secs(115)).unwrap();
        let at = Duration::from_secs(118);
        p.complete(a.serial, CONN, ORIGIN, [3; 32], at).unwrap();
        p.expire(Duration::from_secs(125));
        assert!(causes(&mut p).is_empty());
        assert!(p.promote(CONN, Duration::from_secs(127)).unwrap().is_some());
        assert_eq!(causes(&mut p), [PairingClosedCause::Paired]);
    }

    #[test]
    fn a_second_right_tag_while_one_is_pending_is_refused() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let a = begin(&mut p, T0).unwrap();
        let b = begin(&mut p, T0).unwrap();
        p.complete(a.serial, CONN, ORIGIN, [1; 32], T0).unwrap();
        assert_eq!(
            p.complete(b.serial, CONN + 1, ORIGIN, [2; 32], T0),
            Err(ClosedWhy::Finishing)
        );
    }

    #[test]
    fn an_attempt_in_flight_can_still_pair_after_the_fifth_was_counted() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let serials: Vec<u64> = (0..5).map(|_| begin(&mut p, T0).unwrap().serial).collect();
        p.fail_attempt(serials[0], T0);
        assert_eq!(p.complete(serials[1], CONN, ORIGIN, [7; 32], T0), Ok(()));
        assert!(p.promote(CONN, T0).unwrap().is_some());
        assert!(p.is_paired_with(ORIGIN));
        assert!(!p.is_open(T0));
        // The code is used: the others can neither pair nor count, are told
        // so, and the code is reported once, as paired.
        assert_eq!(
            p.complete(serials[2], CONN + 1, ORIGIN, [8; 32], T0),
            Err(ClosedWhy::Used)
        );
        assert_eq!(
            p.fail_attempt(serials[3], T0),
            Failed::Closed(ClosedWhy::Used)
        );
        assert_eq!(causes(&mut p), [PairingClosedCause::Paired]);
    }

    #[test]
    fn an_attempt_under_a_replaced_or_cancelled_code_cannot_pair_and_is_told_why() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let old = begin(&mut p, T0).unwrap();
        p.start(T0).unwrap();
        assert_eq!(causes(&mut p), [PairingClosedCause::Replaced]);
        assert_eq!(
            p.complete(old.serial, CONN, ORIGIN, [1; 32], T0),
            Err(ClosedWhy::Replaced)
        );
        // Nor does its failure count against the new code.
        assert_eq!(
            p.fail_attempt(old.serial, T0),
            Failed::Closed(ClosedWhy::Replaced)
        );
        assert_eq!(p.active.as_ref().unwrap().failed, 0);
        assert_eq!(p.paired_origin(), None);
        assert!(causes(&mut p).is_empty());
        let now = begin(&mut p, T0).unwrap();
        p.cancel(T0);
        assert_eq!(
            p.complete(now.serial, CONN, ORIGIN, [1; 32], T0),
            Err(ClosedWhy::Cancelled)
        );
    }

    #[test]
    fn code_expires_after_120_seconds_and_is_reported_once() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        assert!(p.is_open(Duration::from_secs(119)));
        assert!(!p.is_open(Duration::from_secs(120)));
        let a = begin(&mut p, Duration::from_millis(119_999)).unwrap();
        assert_eq!(
            p.complete(a.serial, CONN, ORIGIN, [1; 32], Duration::from_secs(120)),
            Err(ClosedWhy::Expired)
        );
        assert_eq!(p.paired_origin(), None);
        p.expire(Duration::from_secs(121));
        assert_eq!(causes(&mut p), [PairingClosedCause::Expired]);
        // Whatever notices the expiry first reports it; nothing else does.
        p.start(T0).unwrap();
        assert_eq!(p.query(Duration::from_secs(120)), Err(ClosedWhy::Expired));
        p.expire(Duration::from_secs(130));
        assert_eq!(causes(&mut p), [PairingClosedCause::Expired]);
        // A code that expired before the next start is reported as expired,
        // not replaced.
        p.start(T0).unwrap();
        p.start(Duration::from_secs(200)).unwrap();
        assert_eq!(causes(&mut p), [PairingClosedCause::Expired]);
    }

    #[test]
    fn cancelling_is_reported_once_and_only_for_a_live_code() {
        let (_d, mut p) = fresh();
        assert!(!p.cancel(T0));
        assert!(causes(&mut p).is_empty());
        p.start(T0).unwrap();
        assert!(p.cancel(T0));
        assert!(!p.cancel(T0));
        assert_eq!(causes(&mut p), [PairingClosedCause::Cancelled]);
        assert!(!p.is_open(T0));
    }

    #[test]
    fn starting_again_resets_attempts() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        for _ in 0..5 {
            let a = begin(&mut p, T0).unwrap();
            p.fail_attempt(a.serial, T0);
        }
        assert_eq!(p.query(T0), Err(ClosedWhy::Locked));
        assert!(p.unlock(T0));
        assert_eq!(p.query(T0), Err(ClosedWhy::NoneActive));
        p.start(T0).unwrap();
        assert!(p.query(T0).is_ok());
        assert_eq!(causes(&mut p), [PairingClosedCause::Attempts]);
    }

    #[test]
    fn only_the_link_key_and_origin_are_stored() {
        let (d, mut p) = fresh();
        let key = [0x5a; 32];
        pair(&mut p, key);
        let stored = fs::read_to_string(d.path().join(PAIRING_FILE)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(value["version"], 3);
        assert_eq!(value["origin"], ORIGIN);
        assert_eq!(value["link_key"], hex(&key));
        // Besides those, only what is shown about the pairing.
        assert_eq!(value.as_object().unwrap().len(), 4);
        assert!(value["details"]["paired_at"].as_i64().unwrap() > 0);
        assert!(value["details"].get("name").is_none());
        // The record survives a reload.
        let (again, w) = Pairing::load(d.path());
        assert!(w.is_none());
        let e = ex(7);
        assert!(again.check_extension_proof(&session_proof(&key, &e), &e, ORIGIN));
        assert_eq!(
            again.engine_proof(&e),
            Some(auth::proof(&key, Label::LinkEngine, PORT, &e.ne, &e.ng))
        );
    }

    #[test]
    fn session_proofs_are_bound_to_origin_label_nonces_and_port() {
        let (_d, mut p) = fresh();
        let key = [3; 32];
        pair(&mut p, key);
        let e = ex(3);
        let good = session_proof(&key, &e);
        assert!(p.check_extension_proof(&good, &e, ORIGIN));
        assert!(!p.check_extension_proof(
            &good,
            &e,
            "chrome-extension://otherotherotherotherotherotherot"
        ));
        assert!(!p.check_extension_proof(&good, &ex(4), ORIGIN));
        assert!(!p.check_extension_proof(
            &good,
            &Exchange {
                port: PORT + 1,
                ..e
            },
            ORIGIN
        ));
        // The engine's own proof, reflected, is refused.
        let reflected = p.engine_proof(&e).unwrap();
        assert!(!p.check_extension_proof(&reflected, &e, ORIGIN));
        assert!(!p.check_extension_proof(&[0; 32], &e, ORIGIN));
    }

    #[test]
    fn pairing_again_replaces_the_old_key() {
        let (_d, mut p) = fresh();
        pair(&mut p, [1; 32]);
        pair(&mut p, [2; 32]);
        let e = ex(5);
        assert!(!p.check_extension_proof(&session_proof(&[1; 32], &e), &e, ORIGIN));
        assert!(p.check_extension_proof(&session_proof(&[2; 32], &e), &e, ORIGIN));
    }

    #[test]
    fn unpair_forgets_the_key_on_disk_too() {
        let (d, mut p) = fresh();
        pair(&mut p, [9; 32]);
        assert!(p.unpair().unwrap());
        let e = ex(6);
        assert!(!p.check_extension_proof(&session_proof(&[9; 32], &e), &e, ORIGIN));
        assert_eq!(p.engine_proof(&e), None);
        let (again, _) = Pairing::load(d.path());
        assert!(!again.is_paired_with(ORIGIN));
        assert!(!p.unpair().unwrap());
    }

    #[test]
    fn a_damaged_record_means_not_paired() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join(PAIRING_FILE), b"{not json").unwrap();
        let (p, w) = Pairing::load(d.path());
        assert!(w.is_some());
        assert_eq!(p.paired_origin(), None);
        fs::write(
            d.path().join(PAIRING_FILE),
            br#"{"version":3,"origin":"https://evil.example","link_key":"00"}"#,
        )
        .unwrap();
        let (p, w) = Pairing::load(d.path());
        assert!(w.is_some());
        assert_eq!(p.paired_origin(), None);
    }

    #[test]
    fn records_of_versions_one_and_two_mean_pair_again() {
        let d = tempfile::tempdir().unwrap();
        for body in [
            format!(
                r#"{{"version":1,"origin":"{ORIGIN}","token_sha256":"{}"}}"#,
                "ab".repeat(32)
            ),
            format!(
                r#"{{"version":2,"origin":"{ORIGIN}","link_key":"{}"}}"#,
                "ab".repeat(32)
            ),
        ] {
            fs::write(d.path().join(PAIRING_FILE), body).unwrap();
            let (p, w) = Pairing::load(d.path());
            assert_eq!(w.as_deref(), Some(OLD_RECORD_WARNING));
            assert!(!p.is_paired_with(ORIGIN));
            assert_eq!(p.engine_proof(&ex(1)), None);
        }
    }

    // ---- the lock after several wrong codes ----

    /// `n` failed attempts, each on the code that is open (a new one when
    /// the last was voided).
    fn fail_times(p: &mut Pairing, n: usize, now: Duration) -> Option<Failed> {
        let mut last = None;
        for _ in 0..n {
            if p.query(now).is_err() {
                p.start(now).unwrap();
            }
            let a = begin(p, now).unwrap();
            last = Some(p.fail_attempt(a.serial, now));
        }
        last
    }

    #[test]
    fn five_failures_across_codes_lock_pairing() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        assert_eq!(fail_times(&mut p, 3, T0), Some(Failed::BadCode));
        // The user starts again; the count is not the code's.
        p.start(T0).unwrap();
        assert_eq!(fail_times(&mut p, 1, T0), Some(Failed::BadCode));
        assert!(p.lock_status(T0).is_none());
        assert_eq!(
            fail_times(&mut p, 1, T0),
            Some(Failed::Closed(ClosedWhy::Locked))
        );
        assert_eq!(p.lock_status(T0).unwrap().remaining_secs, 60);
        // The open code ended, as locked, once.
        assert_eq!(causes(&mut p).last(), Some(&PairingClosedCause::Locked));
        assert!(!p.is_open(T0));
        assert_eq!(p.take_lock_notice(), Some(Duration::from_secs(60)));
        assert_eq!(p.take_lock_notice(), None);
        // Nothing starts: no query, no share, no code.
        assert_eq!(p.query(T0), Err(ClosedWhy::Locked));
        assert_eq!(p.begin_attempt(1, T0).unwrap_err(), ClosedWhy::Locked);
        assert!(matches!(p.start(T0), Err(EngineError::Refused(m)) if m.contains("locked")));
        assert_eq!(p.active.as_ref().map(|a| a.started), None);
    }

    #[test]
    fn a_lock_ends_with_time_and_a_new_code_then_works() {
        let (_d, mut p) = fresh();
        fail_times(&mut p, 5, T0);
        assert!(p.lock_status(T0).is_some());
        let later = Duration::from_secs(61);
        assert!(p.lock_status(later).is_none());
        p.start(later).unwrap();
        assert!(p.query(later).is_ok());
    }

    #[test]
    fn the_user_can_end_the_lock_and_a_pairing_clears_it() {
        let (d, mut p) = fresh();
        fail_times(&mut p, 5, T0);
        assert!(p.unlock(T0));
        assert!(!p.unlock(T0));
        // Ending it is not forgetting it: the next lock is the longer one.
        fail_times(&mut p, 5, T0);
        assert_eq!(p.lock_status(T0).unwrap().remaining_secs, 300);
        assert!(p.unlock(T0));
        pair(&mut p, [4; 32]);
        assert!(!d.path().join(crate::pairlock::PAIRING_LOCK_FILE).exists());
        fail_times(&mut p, 5, T0);
        assert_eq!(p.lock_status(T0).unwrap().remaining_secs, 60);
    }

    #[test]
    fn a_lock_while_a_pairing_is_pending_leaves_that_pairing_alone() {
        let (_d, mut p) = fresh();
        p.start(T0).unwrap();
        let honest = begin(&mut p, T0).unwrap();
        p.complete(honest.serial, CONN, ORIGIN, [3; 32], T0)
            .unwrap();
        // Failures of other exchanges (older ones, still running) lock, but
        // the pending pairing finishes and clears the lock.
        for _ in 0..5 {
            let _ = p.lock.record_failure(T0);
        }
        assert!(p.lock_status(T0).is_some());
        assert!(p.promote(CONN, T0).unwrap().is_some());
        assert!(p.lock_status(T0).is_none());
    }

    #[test]
    fn what_is_printed_of_a_code_or_a_pairing_holds_no_secret() {
        let (_d, mut p) = fresh();
        let code = p.start(T0).unwrap();
        let a = begin(&mut p, T0).unwrap();
        for said in [format!("{a:?}"), format!("{:?}", p.active)] {
            assert!(!said.contains(&code), "{said}");
        }
        p.complete(a.serial, CONN, ORIGIN, [0xab; 32], T0).unwrap();
        let said = format!("{:?}", p.active);
        assert!(!said.contains(&code) && !said.contains("abab"), "{said}");
        p.promote(CONN, T0).unwrap();
        let said = format!("{:?}", p.record);
        assert!(said.contains("<hidden>"), "{said}");
        assert!(!said.contains("171") && !said.contains("abab"), "{said}");
    }

    #[test]
    fn a_wait_is_said_in_whole_seconds_or_minutes_rounded_up() {
        for (wait, said) in [
            (Duration::from_millis(1), "1 second"),
            (Duration::from_secs(1), "1 second"),
            (Duration::from_millis(1_001), "2 seconds"),
            (Duration::from_secs(59), "59 seconds"),
            (Duration::from_secs(60), "1 minute"),
            (Duration::from_secs(61), "2 minutes"),
        ] {
            assert_eq!(wait_text(wait), said);
        }
    }

    #[test]
    fn a_name_that_cannot_be_shown_is_refused_and_a_record_that_cannot_be_saved_is_said() {
        let (dir, mut p) = fresh();
        assert!(!p.rename(Some("Laptop")).unwrap());
        p.note_session("1.0", 5).unwrap();
        pair(&mut p, [3; 32]);
        for bad in ["a\nb".to_owned(), "x".repeat(PAIRING_NAME_MAX_CHARS + 1)] {
            assert!(p.rename(Some(&bad)).is_err(), "{bad:?}");
        }
        assert!(p.rename(Some("  Laptop  ")).unwrap());
        p.note_session(&"9".repeat(100), 7).unwrap();
        let d = p.details().unwrap();
        assert_eq!(d.name.as_deref(), Some("Laptop"));
        assert!(p.rename(Some("   ")).unwrap());
        assert_eq!(p.details().unwrap().name, None);
        // The record's place is taken by a folder: the change is reported as
        // not saved.
        let file = p.path.clone();
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let e = p.rename(Some("Desk")).unwrap_err().to_string();
        assert!(e.contains("could not be"), "{e}");
        let (again, warning) = Pairing::load(dir.path());
        assert!(again.paired_origin().is_none());
        assert!(warning.unwrap().contains("could not be read"));
    }

    #[test]
    fn a_record_that_is_not_whole_is_never_taken_as_a_pairing() {
        let good = serde_json::json!({
            "version": RECORD_VERSION, "origin": ORIGIN, "link_key": hex(&[1; 32]),
        });
        assert!(matches!(
            parse_record(good.to_string().as_bytes()),
            Loaded::Record(_)
        ));
        for (field, value) in [
            ("version", serde_json::json!(99)),
            ("origin", serde_json::json!("https://example.com")),
            ("origin", serde_json::json!(7)),
            ("link_key", serde_json::json!("abc")),
            ("link_key", serde_json::json!("z".repeat(64))),
        ] {
            let mut bad = good.clone();
            bad[field] = value.clone();
            assert!(
                matches!(parse_record(bad.to_string().as_bytes()), Loaded::Damaged),
                "{field} {value}"
            );
        }
        assert!(matches!(parse_record(b"{"), Loaded::Damaged));
    }
}

#[cfg(test)]
mod rest_tests;

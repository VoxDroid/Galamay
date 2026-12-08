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
//!   when its share is refused or its tag `Ta` is wrong
//!   ([`Pairing::fail_attempt`]); the code is void once five attempts have
//!   failed. An attempt whose tag is right pairs ([`Pairing::complete`]):
//!   the engine stores `K` and the connection's `Origin`, writes the record
//!   (temporary file, flush, rename) and voids the code.
//! - Every attempt carries the serial number of the code it was counted
//!   against, so an exchange begun under a code that was replaced, used or
//!   voided since can neither pair nor count against the new code.
//!
//! There is one pairing record. Pairing again replaces it. A record written
//! by link version 1 or 2 is treated as no pairing, with a start warning.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use galamay_protocol::auth::{self, Label};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::secure::{ct_eq, hex, pairing_code, unhex32};

/// How long a pairing code is valid (section 2).
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);

/// Attempts a code allows (section 2).
pub const PAIRING_MAX_WRONG: u32 = 5;

/// Name of the pairing record in the data folder.
pub const PAIRING_FILE: &str = "pairing.json";

/// The version of the pairing record this engine writes.
const RECORD_VERSION: u32 = 3;

/// The start warning for a record of an earlier link version.
pub(crate) const OLD_RECORD_WARNING: &str = "The extension was paired with an earlier version of Galamay, whose pairing cannot be carried over. Pair the extension again: start pairing in the Galamay app and type the code into the extension.";

#[derive(Clone, PartialEq, Eq)]
struct Record {
    origin: String,
    link_key: [u8; 32],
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
}

#[derive(Deserialize)]
struct VersionOnly {
    version: u32,
}

struct ActiveCode {
    code: String,
    serial: u64,
    started: Duration,
    /// Attempts counted: shares read.
    attempts: u32,
    /// Attempts that failed: a refused share or a wrong tag.
    failed: u32,
}

impl std::fmt::Debug for ActiveCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveCode")
            .field("serial", &self.serial)
            .field("started", &self.started)
            .field("attempts", &self.attempts)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

/// Why pairing got `pairing_closed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClosedWhy {
    /// No code is active (none was started, or it was used, cancelled or
    /// replaced).
    NoneActive,
    /// The code is older than 120 seconds.
    Expired,
    /// The code's five attempts are used up.
    TooManyAttempts,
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
            Self::TooManyAttempts => {
                "Too many wrong codes. The code is void; start pairing in the Galamay app to get a new one."
            }
        }
    }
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

/// Pairing state: the active code, if any, and the stored record.
#[derive(Debug)]
pub(crate) struct Pairing {
    path: PathBuf,
    active: Option<ActiveCode>,
    next_serial: u64,
    record: Option<Record>,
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
        (
            Self {
                path,
                active: None,
                next_serial: 1,
                record,
            },
            warning,
        )
    }

    /// Starts pairing: a new code, valid from `now`. Any earlier code is
    /// void, and exchanges begun under it can no longer pair.
    pub(crate) fn start(&mut self, now: Duration) -> Result<String, EngineError> {
        let code = pairing_code()?;
        let serial = self.next_serial;
        self.next_serial += 1;
        self.active = Some(ActiveCode {
            code: code.clone(),
            serial,
            started: now,
            attempts: 0,
            failed: 0,
        });
        Ok(code)
    }

    /// Voids the active code. Returns whether one was active.
    pub(crate) fn cancel(&mut self) -> bool {
        self.active.take().is_some()
    }

    /// Whether a code is active at `now`.
    pub(crate) fn is_open(&self, now: Duration) -> bool {
        self.active
            .as_ref()
            .is_some_and(|a| now.saturating_sub(a.started) < PAIRING_CODE_TTL)
    }

    /// The active code if it is still usable at `now`; an expired code is
    /// voided here.
    fn usable(&mut self, now: Duration) -> Result<&mut ActiveCode, ClosedWhy> {
        match &self.active {
            None => return Err(ClosedWhy::NoneActive),
            Some(a) if now.saturating_sub(a.started) >= PAIRING_CODE_TTL => {
                self.active = None;
                return Err(ClosedWhy::Expired);
            }
            Some(_) => {}
        }
        self.active.as_mut().ok_or(ClosedWhy::NoneActive)
    }

    /// Answers the `pair` query: `Ok(())` when a code is open and can still
    /// take an attempt, or why not. Never counts an attempt.
    pub(crate) fn query(&mut self, now: Duration) -> Result<(), ClosedWhy> {
        let a = self.usable(now)?;
        if a.attempts >= PAIRING_MAX_WRONG {
            return Err(ClosedWhy::TooManyAttempts);
        }
        Ok(())
    }

    /// Voids the code if it expired. Returns whether it did.
    pub(crate) fn expire(&mut self, now: Duration) -> bool {
        if self.active.is_some() && !self.is_open(now) {
            self.active = None;
            return true;
        }
        false
    }

    /// A `pair_share` arrived: counts one attempt against the open code and
    /// returns the code to run CPace with, or why no attempt is possible.
    /// Called before anything is computed from the share.
    pub(crate) fn begin_attempt(&mut self, now: Duration) -> Result<Attempt, ClosedWhy> {
        let a = self.usable(now)?;
        if a.attempts >= PAIRING_MAX_WRONG {
            return Err(ClosedWhy::TooManyAttempts);
        }
        a.attempts += 1;
        Ok(Attempt {
            code: a.code.clone(),
            serial: a.serial,
        })
    }

    /// The attempt `serial` failed: its share was refused or its tag was
    /// wrong. The code is void once all five of its attempts have failed.
    pub(crate) fn fail_attempt(&mut self, serial: u64, now: Duration) -> Failed {
        let a = match self.usable(now) {
            Ok(a) => a,
            Err(why) => return Failed::Closed(why),
        };
        if a.serial != serial {
            return Failed::Closed(ClosedWhy::NoneActive);
        }
        a.failed += 1;
        if a.failed >= PAIRING_MAX_WRONG {
            self.active = None;
            return Failed::Closed(ClosedWhy::TooManyAttempts);
        }
        Failed::BadCode
    }

    /// The attempt `serial` confirmed: the extension's tag was right. Stores
    /// `link_key` with `origin` (replacing any earlier pairing) and voids
    /// the code. `Ok(Err(why))` when the code was replaced, used, cancelled
    /// or expired since the attempt began: nothing is stored.
    pub(crate) fn complete(
        &mut self,
        serial: u64,
        origin: &str,
        link_key: [u8; 32],
        now: Duration,
    ) -> Result<Result<(), ClosedWhy>, EngineError> {
        match self.usable(now) {
            Ok(a) if a.serial == serial => {}
            Ok(_) => return Ok(Err(ClosedWhy::NoneActive)),
            Err(why) => return Ok(Err(why)),
        }
        // One use: the code is gone whatever happens next.
        self.active = None;
        let record = Record {
            origin: origin.to_owned(),
            link_key,
        };
        write_record(&self.path, &record)?;
        self.record = Some(record);
        Ok(Ok(()))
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
        }),
        None => Loaded::Damaged,
    }
}

fn write_record(path: &Path, record: &Record) -> Result<(), EngineError> {
    let io = |what: &str, e: std::io::Error| {
        EngineError::Io(format!(
            "the pairing record {} could not be {what}: {e}",
            path.display()
        ))
    };
    let body = serde_json::to_vec_pretty(&RecordFile {
        version: RECORD_VERSION,
        origin: record.origin.clone(),
        link_key: hex(&record.link_key),
    })
    .map_err(|e| EngineError::Io(format!("the pairing record could not be encoded: {e}")))?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp).map_err(|e| io("written", e))?;
        f.write_all(&body).map_err(|e| io("written", e))?;
        f.sync_all().map_err(|e| io("flushed", e))?;
    }
    fs::rename(&tmp, path).map_err(|e| io("saved", e))?;
    Ok(())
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

    fn pair(p: &mut Pairing, key: [u8; 32]) {
        p.start(Duration::ZERO).unwrap();
        let a = p.begin_attempt(Duration::ZERO).unwrap();
        p.complete(a.serial, ORIGIN, key, Duration::ZERO)
            .unwrap()
            .unwrap();
    }

    fn session_proof(key: &[u8; 32], ex: &Exchange) -> [u8; 32] {
        auth::proof(key, Label::LinkExtension, ex.port, &ex.ne, &ex.ng)
    }

    #[test]
    fn no_attempt_without_an_active_code() {
        let (_d, mut p) = fresh();
        assert_eq!(p.query(Duration::ZERO), Err(ClosedWhy::NoneActive));
        assert_eq!(
            p.begin_attempt(Duration::ZERO).unwrap_err(),
            ClosedWhy::NoneActive
        );
    }

    #[test]
    fn the_query_never_counts_an_attempt() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        for _ in 0..100 {
            assert_eq!(p.query(Duration::ZERO), Ok(()));
        }
        let a = p.begin_attempt(Duration::ZERO).unwrap();
        assert_eq!(a.code, code);
        assert_eq!(p.active.as_ref().unwrap().attempts, 1);
    }

    #[test]
    fn a_code_takes_at_most_five_attempts_even_in_parallel() {
        let (_d, mut p) = fresh();
        p.start(Duration::ZERO).unwrap();
        let serials: Vec<u64> = (0..5)
            .map(|_| p.begin_attempt(Duration::ZERO).unwrap().serial)
            .collect();
        assert_eq!(
            p.begin_attempt(Duration::ZERO).unwrap_err(),
            ClosedWhy::TooManyAttempts
        );
        assert_eq!(p.query(Duration::ZERO), Err(ClosedWhy::TooManyAttempts));
        // The attempts in flight still finish: four fail, the code stays
        // until the fifth has failed too.
        for s in &serials[..4] {
            assert_eq!(p.fail_attempt(*s, Duration::ZERO), Failed::BadCode);
        }
        assert_eq!(
            p.fail_attempt(serials[4], Duration::ZERO),
            Failed::Closed(ClosedWhy::TooManyAttempts)
        );
        assert!(p.active.is_none());
    }

    #[test]
    fn an_attempt_in_flight_can_still_pair_after_the_fifth_was_counted() {
        let (_d, mut p) = fresh();
        p.start(Duration::ZERO).unwrap();
        let serials: Vec<u64> = (0..5)
            .map(|_| p.begin_attempt(Duration::ZERO).unwrap().serial)
            .collect();
        p.fail_attempt(serials[0], Duration::ZERO);
        assert_eq!(
            p.complete(serials[1], ORIGIN, [7; 32], Duration::ZERO)
                .unwrap(),
            Ok(())
        );
        assert!(p.is_paired_with(ORIGIN));
        // The code is used: the others can neither pair nor count.
        assert_eq!(
            p.complete(serials[2], ORIGIN, [8; 32], Duration::ZERO)
                .unwrap(),
            Err(ClosedWhy::NoneActive)
        );
        assert_eq!(
            p.fail_attempt(serials[3], Duration::ZERO),
            Failed::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn an_attempt_under_a_replaced_code_cannot_pair() {
        let (_d, mut p) = fresh();
        p.start(Duration::ZERO).unwrap();
        let old = p.begin_attempt(Duration::ZERO).unwrap();
        p.start(Duration::ZERO).unwrap();
        assert_eq!(
            p.complete(old.serial, ORIGIN, [1; 32], Duration::ZERO)
                .unwrap(),
            Err(ClosedWhy::NoneActive)
        );
        // Nor does its failure count against the new code.
        assert_eq!(
            p.fail_attempt(old.serial, Duration::ZERO),
            Failed::Closed(ClosedWhy::NoneActive)
        );
        assert_eq!(p.active.as_ref().unwrap().failed, 0);
        assert_eq!(p.paired_origin(), None);
    }

    #[test]
    fn code_expires_after_120_seconds() {
        let (_d, mut p) = fresh();
        p.start(Duration::ZERO).unwrap();
        assert!(p.is_open(Duration::from_secs(119)));
        let a = p.begin_attempt(Duration::from_millis(119_999)).unwrap();
        assert_eq!(
            p.complete(a.serial, ORIGIN, [1; 32], Duration::from_secs(120))
                .unwrap(),
            Err(ClosedWhy::Expired)
        );
        assert_eq!(p.paired_origin(), None);
        p.start(Duration::ZERO).unwrap();
        assert_eq!(p.query(Duration::from_secs(120)), Err(ClosedWhy::Expired));
    }

    #[test]
    fn starting_again_resets_attempts() {
        let (_d, mut p) = fresh();
        p.start(Duration::ZERO).unwrap();
        for _ in 0..5 {
            let a = p.begin_attempt(Duration::ZERO).unwrap();
            p.fail_attempt(a.serial, Duration::ZERO);
        }
        assert_eq!(p.query(Duration::ZERO), Err(ClosedWhy::NoneActive));
        p.start(Duration::ZERO).unwrap();
        assert_eq!(p.query(Duration::ZERO), Ok(()));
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
        assert_eq!(value.as_object().unwrap().len(), 3);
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
}

//! Pairing and the stored link key (section 2, "Pairing" and "What the
//! engine stores").
//!
//! - The desktop app starts pairing; the engine makes a six-digit code from
//!   the OS random generator. The code is valid for 120 seconds and for one
//!   use.
//! - The extension never sends the code. It proves knowledge of it with an
//!   HMAC under the code key over both nonces; the engine checks the proof
//!   against the open code. A wrong proof counts as an attempt. Attempts are
//!   counted per code, not per connection, so opening more connections does
//!   not buy more guesses. The fifth wrong attempt voids the code and is
//!   answered `pairing_closed`; so is any attempt while no code is open.
//! - On a match the engine makes a token of 32 random bytes, stores only the
//!   link key `K` derived from it together with the connection's `Origin`,
//!   and returns the token once, with its own proof of the code. The record
//!   is written to the data folder (temporary file, flush, rename) before the
//!   token is handed out.
//! - Proofs are compared in constant time.
//!
//! There is one pairing record. Pairing again replaces it, so the previous
//! token stops working. A record written by the first link version holds a
//! hash of the token, from which `K` cannot be computed; it is treated as no
//! pairing, with a start warning.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use galamay_protocol::auth::{self, Label};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::secure::{ct_eq, hex, new_token, pairing_code, unhex32};

/// How long a pairing code is valid (section 2).
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);

/// Wrong attempts after which a code is void (section 2).
pub const PAIRING_MAX_WRONG: u32 = 5;

/// Name of the pairing record in the data folder.
pub const PAIRING_FILE: &str = "pairing.json";

/// The version of the pairing record this engine writes.
const RECORD_VERSION: u32 = 2;

/// The start warning for a record of the first link version.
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
    key: [u8; 32],
    started: Duration,
    wrong: u32,
}

impl std::fmt::Debug for ActiveCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ActiveCode")
            .field("started", &self.started)
            .field("wrong", &self.wrong)
            .finish_non_exhaustive()
    }
}

/// Why pairing got `pairing_closed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClosedWhy {
    /// No code is active.
    NoneActive,
    /// The code is older than 120 seconds.
    Expired,
    /// This was the fifth wrong attempt.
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

/// The answer to one `pair_proof`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairResult {
    /// The proof matched. The token is returned this once, with the engine's
    /// proof of the code.
    Paired { token: String, proof: [u8; 32] },
    /// Wrong proof; the code stays open.
    BadCode,
    /// No usable code.
    Closed(ClosedWhy),
}

/// Pairing state: the active code, if any, and the stored record.
#[derive(Debug)]
pub(crate) struct Pairing {
    path: PathBuf,
    active: Option<ActiveCode>,
    record: Option<Record>,
}

enum Loaded {
    Record(Record),
    OldVersion,
    Damaged,
}

impl Pairing {
    /// Loads the record from `data_dir`. A missing record means not paired.
    /// A record that cannot be read, or one of the first link version, also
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
                record,
            },
            warning,
        )
    }

    /// Starts pairing: a new code, valid from `now`. Any earlier code is
    /// void.
    pub(crate) fn start(&mut self, now: Duration) -> Result<String, EngineError> {
        let code = pairing_code()?;
        self.active = Some(ActiveCode {
            key: auth::code_key(&code),
            started: now,
            wrong: 0,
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

    /// Answers the `pair` query: `Ok(())` when a code is open, so a challenge
    /// may be issued, or why not. An expired code is voided here.
    pub(crate) fn query(&mut self, now: Duration) -> Result<(), ClosedWhy> {
        match &self.active {
            None => Err(ClosedWhy::NoneActive),
            Some(a) if now.saturating_sub(a.started) >= PAIRING_CODE_TTL => {
                self.active = None;
                Err(ClosedWhy::Expired)
            }
            Some(_) => Ok(()),
        }
    }

    /// Voids the code if it expired. Returns whether it did.
    pub(crate) fn expire(&mut self, now: Duration) -> bool {
        if self.active.is_some() && !self.is_open(now) {
            self.active = None;
            return true;
        }
        false
    }

    /// One `pair_proof` from a connection whose `Origin` is `origin`, for the
    /// exchange `ex`.
    pub(crate) fn attempt(
        &mut self,
        proof: &[u8; 32],
        ex: &Exchange,
        origin: &str,
        now: Duration,
    ) -> Result<PairResult, EngineError> {
        let Some(active) = self.active.as_mut() else {
            return Ok(PairResult::Closed(ClosedWhy::NoneActive));
        };
        if now.saturating_sub(active.started) >= PAIRING_CODE_TTL {
            self.active = None;
            return Ok(PairResult::Closed(ClosedWhy::Expired));
        }
        if !auth::verify(
            &active.key,
            Label::PairExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
            proof,
        ) {
            active.wrong += 1;
            if active.wrong >= PAIRING_MAX_WRONG {
                self.active = None;
                return Ok(PairResult::Closed(ClosedWhy::TooManyAttempts));
            }
            return Ok(PairResult::BadCode);
        }
        let code_key = active.key;
        // One use: the code is gone whatever happens next.
        self.active = None;
        let token = new_token()?;
        let record = Record {
            origin: origin.to_owned(),
            link_key: auth::link_key(&token),
        };
        write_record(&self.path, &record)?;
        self.record = Some(record);
        let proof = auth::proof(&code_key, Label::PairEngine, ex.port, &ex.ne, &ex.ng);
        Ok(PairResult::Paired { token, proof })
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
    if v.version == 1 {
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

    /// What an extension that knows `code` sends.
    fn ext_proof(code: &str, ex: &Exchange) -> [u8; 32] {
        auth::proof(
            &auth::code_key(code),
            Label::PairExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
        )
    }

    fn try_code(p: &mut Pairing, code: &str, now: Duration) -> PairResult {
        let e = ex(1);
        p.attempt(&ext_proof(code, &e), &e, ORIGIN, now).unwrap()
    }

    fn wrong_code(code: &str) -> String {
        let n: u32 = code.parse().unwrap();
        format!("{:06}", (n + 1) % 1_000_000)
    }

    fn pair(p: &mut Pairing) -> String {
        let code = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token, .. } = try_code(p, &code, Duration::ZERO) else {
            panic!("not paired");
        };
        token
    }

    /// What an extension holding `token` sends in `prove`.
    fn session_proof(token: &str, ex: &Exchange) -> [u8; 32] {
        auth::proof(
            &auth::link_key(token),
            Label::LinkExtension,
            ex.port,
            &ex.ne,
            &ex.ng,
        )
    }

    #[test]
    fn pair_without_an_active_code_is_closed() {
        let (_d, mut p) = fresh();
        assert_eq!(p.query(Duration::ZERO), Err(ClosedWhy::NoneActive));
        assert_eq!(
            try_code(&mut p, "123456", Duration::ZERO),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn the_query_answers_without_counting_an_attempt() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        for _ in 0..100 {
            assert_eq!(p.query(Duration::ZERO), Ok(()));
        }
        assert!(matches!(
            try_code(&mut p, &code, Duration::ZERO),
            PairResult::Paired { .. }
        ));
    }

    #[test]
    fn right_code_pairs_once_and_only_once_and_the_engine_proves_the_code() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let e = ex(1);
        let PairResult::Paired { token, proof } = p
            .attempt(&ext_proof(&code, &e), &e, ORIGIN, Duration::ZERO)
            .unwrap()
        else {
            panic!("not paired");
        };
        assert!(auth::verify(
            &auth::code_key(&code),
            Label::PairEngine,
            PORT,
            &e.ne,
            &e.ng,
            &proof
        ));
        // The engine's proof is not the extension's, so it cannot be sent back.
        assert_ne!(proof, ext_proof(&code, &e));
        assert!(p.check_extension_proof(&session_proof(&token, &e), &e, ORIGIN));
        assert_eq!(
            try_code(&mut p, &code, Duration::ZERO),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn a_proof_for_other_nonces_or_another_port_is_a_wrong_attempt() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let replayed = ext_proof(&code, &ex(1));
        assert_eq!(
            p.attempt(&replayed, &ex(2), ORIGIN, Duration::ZERO)
                .unwrap(),
            PairResult::BadCode
        );
        let other_port = Exchange {
            port: PORT + 1,
            ..ex(1)
        };
        assert_eq!(
            p.attempt(&replayed, &other_port, ORIGIN, Duration::ZERO)
                .unwrap(),
            PairResult::BadCode
        );
    }

    #[test]
    fn code_expires_after_120_seconds() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        assert!(p.is_open(Duration::from_secs(119)));
        assert_eq!(
            try_code(&mut p, &code, Duration::from_secs(120)),
            PairResult::Closed(ClosedWhy::Expired)
        );
        assert_eq!(p.paired_origin(), None);
        p.start(Duration::ZERO).unwrap();
        assert_eq!(p.query(Duration::from_secs(120)), Err(ClosedWhy::Expired));
    }

    #[test]
    fn code_is_valid_just_before_120_seconds() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let r = try_code(&mut p, &code, Duration::from_millis(119_999));
        assert!(matches!(r, PairResult::Paired { .. }));
    }

    #[test]
    fn fifth_wrong_attempt_voids_the_code_and_is_closed() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let wrong = wrong_code(&code);
        for _ in 0..4 {
            assert_eq!(
                try_code(&mut p, &wrong, Duration::ZERO),
                PairResult::BadCode
            );
        }
        assert_eq!(
            try_code(&mut p, &wrong, Duration::ZERO),
            PairResult::Closed(ClosedWhy::TooManyAttempts)
        );
        // Even the right code is refused now.
        assert_eq!(
            try_code(&mut p, &code, Duration::ZERO),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    /// Guessing every one of the million codes online, as fast as possible,
    /// cannot pair: after five wrong proofs the code is void, and every later
    /// proof, including the right one, is refused.
    #[test]
    fn guessing_all_million_codes_cannot_pair() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let real: u32 = code.parse().unwrap();
        let mut evaluated_wrong = 0;
        let mut successes = 0;
        let first: Vec<u32> = (0..1_000_000).filter(|g| *g != real).take(5).collect();
        let mut guesses = first.clone();
        // Proofs are costly to make; after the code is void every guess gets
        // the same answer, so a sample of the rest, including the right code,
        // shows it.
        guesses.extend((0..1_000_000u32).step_by(997));
        guesses.push(real);
        for g in guesses {
            match try_code(&mut p, &format!("{g:06}"), Duration::ZERO) {
                PairResult::Paired { .. } => successes += 1,
                PairResult::BadCode => evaluated_wrong += 1,
                PairResult::Closed(_) => {}
            }
        }
        assert_eq!(successes, 0);
        assert_eq!(evaluated_wrong, 4);
        assert_eq!(p.paired_origin(), None);
    }

    #[test]
    fn starting_again_resets_attempts_and_voids_the_old_code() {
        let (_d, mut p) = fresh();
        let old = p.start(Duration::ZERO).unwrap();
        let new = loop {
            let c = p.start(Duration::ZERO).unwrap();
            if c != old {
                break c;
            }
        };
        assert_eq!(try_code(&mut p, &old, Duration::ZERO), PairResult::BadCode);
        assert!(matches!(
            try_code(&mut p, &new, Duration::ZERO),
            PairResult::Paired { .. }
        ));
    }

    #[test]
    fn only_the_link_key_and_origin_are_stored() {
        let (d, mut p) = fresh();
        let token = pair(&mut p);
        let stored = fs::read_to_string(d.path().join(PAIRING_FILE)).unwrap();
        assert!(!stored.contains(&token));
        let value: serde_json::Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(value["version"], 2);
        assert_eq!(value["origin"], ORIGIN);
        assert_eq!(value["link_key"], hex(&auth::link_key(&token)));
        // The record survives a reload.
        let (again, w) = Pairing::load(d.path());
        assert!(w.is_none());
        let e = ex(7);
        assert!(again.check_extension_proof(&session_proof(&token, &e), &e, ORIGIN));
        assert_eq!(
            again.engine_proof(&e),
            Some(auth::proof(
                &auth::link_key(&token),
                Label::LinkEngine,
                PORT,
                &e.ne,
                &e.ng
            ))
        );
    }

    #[test]
    fn session_proofs_are_bound_to_origin_label_nonces_and_port() {
        let (_d, mut p) = fresh();
        let token = pair(&mut p);
        let e = ex(3);
        let good = session_proof(&token, &e);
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
        let t1 = pair(&mut p);
        let t2 = pair(&mut p);
        let e = ex(5);
        assert!(!p.check_extension_proof(&session_proof(&t1, &e), &e, ORIGIN));
        assert!(p.check_extension_proof(&session_proof(&t2, &e), &e, ORIGIN));
    }

    #[test]
    fn unpair_forgets_the_key_on_disk_too() {
        let (d, mut p) = fresh();
        let token = pair(&mut p);
        assert!(p.unpair().unwrap());
        let e = ex(6);
        assert!(!p.check_extension_proof(&session_proof(&token, &e), &e, ORIGIN));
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
            br#"{"version":2,"origin":"https://evil.example","link_key":"00"}"#,
        )
        .unwrap();
        let (p, w) = Pairing::load(d.path());
        assert!(w.is_some());
        assert_eq!(p.paired_origin(), None);
    }

    #[test]
    fn a_record_of_the_first_version_cannot_be_upgraded() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(PAIRING_FILE),
            format!(
                r#"{{"version":1,"origin":"{ORIGIN}","token_sha256":"{}"}}"#,
                "ab".repeat(32)
            ),
        )
        .unwrap();
        let (p, w) = Pairing::load(d.path());
        assert_eq!(w.as_deref(), Some(OLD_RECORD_WARNING));
        assert!(!p.is_paired_with(ORIGIN));
        assert_eq!(p.engine_proof(&ex(1)), None);
    }
}

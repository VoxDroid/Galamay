//! Pairing (section 2, "Pairing").
//!
//! - The desktop app starts pairing; the engine makes a six-digit code from
//!   the OS random generator. The code is valid for 120 seconds and for one
//!   use.
//! - A wrong code counts as an attempt. Attempts are counted per code, not
//!   per connection, so opening more connections does not buy more guesses.
//!   The fifth wrong attempt voids the code and is answered
//!   `pairing_closed`; so is any attempt while no code is active.
//! - On a match the engine makes a token of 32 random bytes, stores only its
//!   SHA-256 hash together with the connection's `Origin`, and returns the
//!   token once. The record is written to the data folder (temporary file,
//!   flush, rename) before the token is handed out.
//! - Codes and token hashes are compared in constant time.
//!
//! There is one pairing record. Pairing again replaces it, so the previous
//! token stops working.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::secure::{ct_eq, hex, new_token, pairing_code, sha256, unhex32};

/// How long a pairing code is valid (section 2).
pub const PAIRING_CODE_TTL: Duration = Duration::from_secs(120);

/// Wrong attempts after which a code is void (section 2).
pub const PAIRING_MAX_WRONG: u32 = 5;

/// Name of the pairing record in the data folder.
pub const PAIRING_FILE: &str = "pairing.json";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    origin: String,
    token_hash: [u8; 32],
}

#[derive(Serialize, Deserialize)]
struct RecordFile {
    version: u32,
    origin: String,
    token_sha256: String,
}

#[derive(Debug)]
struct ActiveCode {
    code: [u8; 6],
    started: Duration,
    wrong: u32,
}

/// Why a `pair` attempt got `pairing_closed`.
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

/// The answer to one `pair` attempt.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PairResult {
    /// The code matched. The token is returned this once.
    Paired { token: String },
    /// Wrong code; the code stays active.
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

impl Pairing {
    /// Loads the record from `data_dir`. A missing record means not paired.
    /// A record that cannot be read also means not paired (fail closed: the
    /// extension must pair again); the returned warning says why.
    pub(crate) fn load(data_dir: &Path) -> (Self, Option<String>) {
        let path = data_dir.join(PAIRING_FILE);
        let mut warning = None;
        let record = match fs::read(&path) {
            Ok(bytes) => match parse_record(&bytes) {
                Some(r) => Some(r),
                None => {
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
        let mut bytes = [0u8; 6];
        bytes.copy_from_slice(code.as_bytes());
        self.active = Some(ActiveCode {
            code: bytes,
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

    /// Voids the code if it expired. Returns whether it did.
    pub(crate) fn expire(&mut self, now: Duration) -> bool {
        if self.active.is_some() && !self.is_open(now) {
            self.active = None;
            return true;
        }
        false
    }

    /// One `pair` attempt from a connection whose `Origin` is `origin`.
    pub(crate) fn attempt(
        &mut self,
        guess: &str,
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
        if !ct_eq(guess.as_bytes(), &active.code) {
            active.wrong += 1;
            if active.wrong >= PAIRING_MAX_WRONG {
                self.active = None;
                return Ok(PairResult::Closed(ClosedWhy::TooManyAttempts));
            }
            return Ok(PairResult::BadCode);
        }
        // One use: the code is gone whatever happens next.
        self.active = None;
        let token = new_token()?;
        let record = Record {
            origin: origin.to_owned(),
            token_hash: sha256(token.as_bytes()),
        };
        write_record(&self.path, &record)?;
        self.record = Some(record);
        Ok(PairResult::Paired { token })
    }

    /// Whether `token`, presented on a connection from `origin`, is the
    /// paired token of the paired origin.
    pub(crate) fn check_token(&self, token: &str, origin: &str) -> bool {
        let Some(record) = &self.record else {
            // Hash anyway, so an unpaired engine answers as fast as a paired one.
            let _ = std::hint::black_box(sha256(token.as_bytes()));
            return false;
        };
        let hash_ok = ct_eq(&sha256(token.as_bytes()), &record.token_hash);
        let origin_ok = ct_eq(origin.as_bytes(), record.origin.as_bytes());
        hash_ok & origin_ok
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

fn parse_record(bytes: &[u8]) -> Option<Record> {
    let f: RecordFile = serde_json::from_slice(bytes).ok()?;
    if f.version != 1 || !crate::link::origin_is_extension(&f.origin) {
        return None;
    }
    Some(Record {
        origin: f.origin,
        token_hash: unhex32(&f.token_sha256)?,
    })
}

fn write_record(path: &Path, record: &Record) -> Result<(), EngineError> {
    let io = |what: &str, e: std::io::Error| {
        EngineError::Io(format!(
            "the pairing record {} could not be {what}: {e}",
            path.display()
        ))
    };
    let body = serde_json::to_vec_pretty(&RecordFile {
        version: 1,
        origin: record.origin.clone(),
        token_sha256: hex(&record.token_hash),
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

    fn fresh() -> (tempfile::TempDir, Pairing) {
        let dir = tempfile::tempdir().unwrap();
        let (p, w) = Pairing::load(dir.path());
        assert!(w.is_none());
        (dir, p)
    }

    fn wrong_code(code: &str) -> String {
        let n: u32 = code.parse().unwrap();
        format!("{:06}", (n + 1) % 1_000_000)
    }

    #[test]
    fn pair_without_an_active_code_is_closed() {
        let (_d, mut p) = fresh();
        assert_eq!(
            p.attempt("123456", ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn right_code_pairs_once_and_only_once() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token } = p.attempt(&code, ORIGIN, Duration::ZERO).unwrap() else {
            panic!("not paired");
        };
        assert!(p.check_token(&token, ORIGIN));
        assert_eq!(
            p.attempt(&code, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn code_expires_after_120_seconds() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        assert!(p.is_open(Duration::from_secs(119)));
        assert_eq!(
            p.attempt(&code, ORIGIN, Duration::from_secs(120)).unwrap(),
            PairResult::Closed(ClosedWhy::Expired)
        );
        assert_eq!(p.paired_origin(), None);
    }

    #[test]
    fn code_is_valid_just_before_120_seconds() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let r = p
            .attempt(&code, ORIGIN, Duration::from_millis(119_999))
            .unwrap();
        assert!(matches!(r, PairResult::Paired { .. }));
    }

    #[test]
    fn fifth_wrong_attempt_voids_the_code_and_is_closed() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let wrong = wrong_code(&code);
        for _ in 0..4 {
            assert_eq!(
                p.attempt(&wrong, ORIGIN, Duration::ZERO).unwrap(),
                PairResult::BadCode
            );
        }
        assert_eq!(
            p.attempt(&wrong, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Closed(ClosedWhy::TooManyAttempts)
        );
        // Even the right code is refused now.
        assert_eq!(
            p.attempt(&code, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    #[test]
    fn malformed_guesses_count_as_wrong_attempts() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        for g in ["", "12345", "1234567", "abcdef", " 12345"] {
            let r = p.attempt(g, ORIGIN, Duration::ZERO).unwrap();
            assert_ne!(
                r,
                PairResult::Paired {
                    token: String::new()
                }
            );
        }
        assert_eq!(
            p.attempt(&code, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Closed(ClosedWhy::NoneActive)
        );
    }

    /// Guessing every one of the million codes, as fast as possible, cannot
    /// pair: after five wrong guesses the code is void, and every later
    /// guess, including the right one, is refused. The order of guesses
    /// starts with five codes that are known to be wrong, so the test does
    /// not depend on luck.
    #[test]
    fn guessing_all_million_codes_cannot_pair() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let real: u32 = code.parse().unwrap();
        let mut evaluated_wrong = 0;
        let mut successes = 0;
        let first: Vec<u32> = (0..1_000_000).filter(|g| *g != real).take(5).collect();
        let mut guesses = first.clone();
        guesses.extend((0..1_000_000u32).filter(|g| !first.contains(g)));
        assert_eq!(guesses.len(), 1_000_000);
        for g in guesses {
            match p
                .attempt(&format!("{g:06}"), ORIGIN, Duration::ZERO)
                .unwrap()
            {
                PairResult::Paired { .. } => successes += 1,
                PairResult::BadCode => evaluated_wrong += 1,
                PairResult::Closed(_) => {}
            }
        }
        assert_eq!(successes, 0);
        assert_eq!(evaluated_wrong, 4);
        assert_eq!(p.paired_origin(), None);
    }

    /// The best an attacker can do per code the user starts is 5 guesses out
    /// of 1,000,000, within 120 seconds.
    #[test]
    fn chance_per_pairing_window_is_at_most_five_in_a_million() {
        let tries = f64::from(PAIRING_MAX_WRONG);
        let chance = tries / 1_000_000.0;
        assert!(chance <= 0.000_005);
        assert_eq!(PAIRING_CODE_TTL, Duration::from_secs(120));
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
        assert_eq!(
            p.attempt(&old, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::BadCode
        );
        assert!(matches!(
            p.attempt(&new, ORIGIN, Duration::ZERO).unwrap(),
            PairResult::Paired { .. }
        ));
    }

    #[test]
    fn only_the_hash_and_origin_are_stored() {
        let (d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token } = p.attempt(&code, ORIGIN, Duration::ZERO).unwrap() else {
            panic!()
        };
        let stored = fs::read_to_string(d.path().join(PAIRING_FILE)).unwrap();
        assert!(!stored.contains(&token));
        assert!(stored.contains(&hex(&sha256(token.as_bytes()))));
        assert!(stored.contains(ORIGIN));
        // The record survives a reload.
        let (again, w) = Pairing::load(d.path());
        assert!(w.is_none());
        assert!(again.check_token(&token, ORIGIN));
    }

    #[test]
    fn token_is_bound_to_the_paired_origin() {
        let (_d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token } = p.attempt(&code, ORIGIN, Duration::ZERO).unwrap() else {
            panic!()
        };
        assert!(!p.check_token(
            &token,
            "chrome-extension://otherotherotherotherotherotherot"
        ));
        assert!(!p.check_token("wrong", ORIGIN));
        assert!(!p.check_token("", ORIGIN));
    }

    #[test]
    fn pairing_again_replaces_the_old_token() {
        let (_d, mut p) = fresh();
        let c1 = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token: t1 } = p.attempt(&c1, ORIGIN, Duration::ZERO).unwrap()
        else {
            panic!()
        };
        let c2 = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token: t2 } = p.attempt(&c2, ORIGIN, Duration::ZERO).unwrap()
        else {
            panic!()
        };
        assert!(!p.check_token(&t1, ORIGIN));
        assert!(p.check_token(&t2, ORIGIN));
    }

    #[test]
    fn unpair_forgets_the_token_on_disk_too() {
        let (d, mut p) = fresh();
        let code = p.start(Duration::ZERO).unwrap();
        let PairResult::Paired { token } = p.attempt(&code, ORIGIN, Duration::ZERO).unwrap() else {
            panic!()
        };
        assert!(p.unpair().unwrap());
        assert!(!p.check_token(&token, ORIGIN));
        let (again, _) = Pairing::load(d.path());
        assert!(!again.check_token(&token, ORIGIN));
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
            br#"{"version":1,"origin":"https://evil.example","token_sha256":"00"}"#,
        )
        .unwrap();
        let (p, w) = Pairing::load(d.path());
        assert!(w.is_some());
        assert_eq!(p.paired_origin(), None);
    }
}

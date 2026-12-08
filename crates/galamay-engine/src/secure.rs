//! Randomness, hashing and comparison helpers for pairing and ids.
//!
//! All randomness comes from the operating system's generator
//! (`getrandom`). Nothing here falls back to a weaker source: if the OS
//! generator fails, the caller gets an error and nothing is paired.

use sha2::{Digest, Sha256};

use crate::error::EngineError;

/// Fills `buf` from the operating system's random generator.
pub(crate) fn fill_random(buf: &mut [u8]) -> Result<(), EngineError> {
    getrandom::fill(buf).map_err(|e| EngineError::Random(e.to_string()))
}

/// A six-digit pairing code, uniform over `000000` to `999999`
/// (section 2, "Pairing"). Rejection sampling keeps every code equally
/// likely.
pub(crate) fn pairing_code() -> Result<String, EngineError> {
    // 4_294_000_000 is the largest multiple of 1_000_000 that fits in u32.
    const LIMIT: u32 = 4_294_000_000;
    loop {
        let mut b = [0u8; 4];
        fill_random(&mut b)?;
        let n = u32::from_le_bytes(b);
        if n < LIMIT {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
}

/// A pairing token: 32 random bytes, base64url without padding
/// (section 2, "Pairing", step 3).
pub(crate) fn new_token() -> Result<String, EngineError> {
    let mut b = [0u8; 32];
    fill_random(&mut b)?;
    Ok(base64url(&b))
}

/// A fresh nonce for one pairing or session exchange (section 2, "Keys and
/// proofs").
pub(crate) fn new_nonce() -> Result<[u8; 32], EngineError> {
    let mut b = [0u8; 32];
    fill_random(&mut b)?;
    Ok(b)
}

/// A task id that is unique across restarts of the engine: the node's
/// journal outlives the engine, so a reused id would inherit an old task's
/// taint, remembered approvals and undo history.
pub(crate) fn new_task_id() -> Result<String, EngineError> {
    let mut b = [0u8; 8];
    fill_random(&mut b)?;
    Ok(format!("t{}", hex(&b)))
}

/// SHA-256 of `data`.
pub(crate) fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = Sha256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Lower-case hex.
pub(crate) fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(DIGITS[usize::from(b >> 4)]));
        s.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    s
}

/// Parses exactly 64 hex digits into 32 bytes.
pub(crate) fn unhex32(s: &str) -> Option<[u8; 32]> {
    let bytes = s.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let digit = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    for (i, pair) in bytes.chunks_exact(2).enumerate() {
        let hi = digit(pair[0])?;
        let lo = digit(pair[1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

/// base64url without padding (RFC 4648, section 5).
pub(crate) fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map_or(0, |b| u32::from(*b));
        let b2 = chunk.get(2).map_or(0, |b| u32::from(*b));
        let n = (b0 << 16) | (b1 << 8) | b2;
        let sextet = |shift: u32| char::from(ALPHABET[((n >> shift) & 63) as usize]);
        out.push(sextet(18));
        out.push(sextet(12));
        if chunk.len() > 1 {
            out.push(sextet(6));
        }
        if chunk.len() > 2 {
            out.push(sextet(0));
        }
    }
    out
}

/// Compares two byte strings in time that depends only on their lengths,
/// never on where they differ (section 2, "Pairing", step 5).
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        // Still touch every byte of `a`, so a wrong length costs as much as
        // a wrong value of the right length.
        let mut sink = 0u8;
        for x in a {
            sink |= std::hint::black_box(*x);
        }
        std::hint::black_box(sink);
        return false;
    }
    let mut acc = 0u8;
    for (x, y) in a.iter().zip(b) {
        acc |= std::hint::black_box(x ^ y);
    }
    std::hint::black_box(acc) == 0
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn pairing_code_is_six_ascii_digits() {
        for _ in 0..1000 {
            let c = pairing_code().unwrap();
            assert_eq!(c.len(), 6);
            assert!(c.bytes().all(|b| b.is_ascii_digit()), "{c}");
        }
    }

    #[test]
    fn pairing_codes_vary() {
        let codes: std::collections::HashSet<String> =
            (0..200).map(|_| pairing_code().unwrap()).collect();
        assert!(codes.len() > 190, "codes repeat too often: {}", codes.len());
    }

    #[test]
    fn token_is_32_bytes_base64url_without_padding() {
        let t = new_token().unwrap();
        assert_eq!(t.len(), 43);
        assert!(
            t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_ne!(t, new_token().unwrap());
    }

    #[test]
    fn base64url_matches_rfc_4648_vectors() {
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(b"fooba"), "Zm9vYmE");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    }

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hex_round_trips() {
        let h = sha256(b"x");
        assert_eq!(unhex32(&hex(&h)), Some(h));
        assert_eq!(unhex32("zz"), None);
        assert_eq!(unhex32(&"g".repeat(64)), None);
    }

    #[test]
    fn constant_time_compare_is_correct() {
        assert!(ct_eq(b"123456", b"123456"));
        assert!(!ct_eq(b"123456", b"123457"));
        assert!(!ct_eq(b"123456", b"12345"));
        assert!(!ct_eq(b"", b"1"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn task_ids_are_unique_and_valid_for_the_node() {
        let a = new_task_id().unwrap();
        let b = new_task_id().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.len(), 17);
        assert!(a.starts_with('t'));
    }
}

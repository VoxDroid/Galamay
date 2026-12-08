//! Keys and proofs of the local link (`docs/protocol.md`, section 2, "Keys
//! and proofs").
//!
//! Both sides prove that they share a secret before anything else moves:
//! the pairing exchange proves knowledge of the six-digit code, the session
//! exchange proves knowledge of the link key `K` derived from the token. Each
//! proof is an HMAC-SHA-256 over a label, the port and both nonces, so it is
//! fresh for every exchange, bound to one port, and valid for one direction
//! only.
//!
//! Everything here is a pure function. Random values (tokens, nonces) come
//! from the caller.

use hmac::digest::Key;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

/// Length of every raw key, nonce, proof and preview token, in bytes.
pub const RAW_LEN: usize = 32;

/// Length of every key, nonce, proof and preview token written as base64url
/// without padding, in characters.
pub const B64_LEN: usize = 43;

/// Number of digits in a pairing code.
pub const CODE_DIGITS: usize = 6;

/// Label of the link key derivation.
pub const LINK_KEY_LABEL: &str = "galamay link key v2";

/// Label of the code key derivation.
pub const CODE_KEY_LABEL: &str = "galamay pairing code v2";

/// Label of the preview token (section 3, `CallPreview.preview`).
pub const PREVIEW_LABEL: &str = "galamay preview v2";

/// Which proof: one label per direction and exchange (section 2), so a proof
/// made for one place is never valid in another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Label {
    /// The engine's proof of the code, in `paired`.
    PairEngine,
    /// The extension's proof of the code, in `pair_proof`.
    PairExtension,
    /// The engine's proof of `K`, in `challenge`.
    LinkEngine,
    /// The extension's proof of `K`, in `prove`.
    LinkExtension,
}

impl Label {
    /// The label as its ASCII bytes are hashed.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PairEngine => "galamay pair engine v2",
            Self::PairExtension => "galamay pair extension v2",
            Self::LinkEngine => "galamay link engine v2",
            Self::LinkExtension => "galamay link extension v2",
        }
    }

    /// Every label.
    pub const ALL: [Label; 4] = [
        Label::PairEngine,
        Label::PairExtension,
        Label::LinkEngine,
        Label::LinkExtension,
    ];
}

fn labelled_hash(label: &str, parts: &[&[u8]]) -> [u8; RAW_LEN] {
    let mut h = Sha256::new();
    h.update(label.as_bytes());
    h.update([0u8]);
    for part in parts {
        h.update(part);
    }
    h.finalize().into()
}

/// The link key `K`: SHA-256 of `galamay link key v2`, a zero byte and the 43
/// ASCII characters of the token. The engine stores `K`, never the token.
pub fn link_key(token: &str) -> [u8; RAW_LEN] {
    labelled_hash(LINK_KEY_LABEL, &[token.as_bytes()])
}

/// The code key `C`: SHA-256 of `galamay pairing code v2`, a zero byte and
/// the 6 ASCII digits of the code.
pub fn code_key(code: &str) -> [u8; RAW_LEN] {
    labelled_hash(CODE_KEY_LABEL, &[code.as_bytes()])
}

/// Whether `code` is exactly six ASCII digits.
pub fn is_code(code: &str) -> bool {
    code.len() == CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit())
}

fn mac(
    key: &[u8; RAW_LEN],
    label: Label,
    port: u16,
    ne: &[u8; RAW_LEN],
    ng: &[u8; RAW_LEN],
) -> HmacSha256 {
    // A key shorter than the 64-byte block is zero-padded by HMAC itself, so
    // padding it here gives the same MAC and lets the key size be checked by
    // the type system instead of at run time.
    let mut block = [0u8; 64];
    block[..RAW_LEN].copy_from_slice(key);
    let mut m = HmacSha256::new(&Key::<HmacSha256>::from(block));
    m.update(label.as_str().as_bytes());
    m.update(&[0u8]);
    m.update(&port.to_be_bytes());
    m.update(ne);
    m.update(ng);
    m
}

/// A proof: HMAC-SHA-256 with `key` over the label, a zero byte, the port as
/// 2 bytes big-endian, then the 32 bytes of `Ne` and of `Ng` (section 2).
pub fn proof(
    key: &[u8; RAW_LEN],
    label: Label,
    port: u16,
    ne: &[u8; RAW_LEN],
    ng: &[u8; RAW_LEN],
) -> [u8; RAW_LEN] {
    mac(key, label, port, ne, ng).finalize().into_bytes().into()
}

/// Checks a proof in constant time.
pub fn verify(
    key: &[u8; RAW_LEN],
    label: Label,
    port: u16,
    ne: &[u8; RAW_LEN],
    ng: &[u8; RAW_LEN],
    proof: &[u8; RAW_LEN],
) -> bool {
    mac(key, label, port, ne, ng).verify_slice(proof).is_ok()
}

/// The preview token of a call preview (section 3, `CallPreview.preview`):
/// SHA-256 of `galamay preview v2`, a zero byte, the card id, a zero byte and
/// `fields`, the preview's other fields as the engine serializes them.
pub fn preview_digest(card_id: &str, fields: &[u8]) -> [u8; RAW_LEN] {
    labelled_hash(PREVIEW_LABEL, &[card_id.as_bytes(), &[0u8], fields])
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn sextet(c: u8) -> Option<u32> {
    let v = match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'-' => 62,
        b'_' => 63,
        _ => return None,
    };
    Some(u32::from(v))
}

/// Writes 32 bytes as base64url without padding (43 characters).
pub fn encode_b64(bytes: &[u8; RAW_LEN]) -> String {
    let mut out = String::with_capacity(B64_LEN);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).copied().map_or(0, u32::from);
        let b2 = chunk.get(2).copied().map_or(0, u32::from);
        let n = (b0 << 16) | (b1 << 8) | b2;
        let chars = chunk.len() + 1;
        for i in 0..chars {
            let idx = ((n >> (18 - 6 * i)) & 63) as usize;
            out.push(char::from(ALPHABET[idx]));
        }
    }
    out
}

/// Reads exactly 43 base64url characters without padding into 32 bytes.
/// Anything else, including a last character with bits that 32 bytes cannot
/// hold, is `None`, so every value has exactly one spelling.
pub fn decode_b64(text: &str) -> Option<[u8; RAW_LEN]> {
    let raw = text.as_bytes();
    if raw.len() != B64_LEN {
        return None;
    }
    let mut out = [0u8; RAW_LEN];
    let mut at = 0;
    for chunk in raw.chunks(4) {
        let mut n: u32 = 0;
        for &c in chunk {
            n = (n << 6) | sextet(c)?;
        }
        // 4 chars carry 3 bytes; the final 3 chars carry 2 bytes and 2 spare
        // bits, which must be zero.
        let bytes = match chunk.len() {
            4 => 3,
            3 => {
                if n & 0b11 != 0 {
                    return None;
                }
                n >>= 2;
                2
            }
            _ => return None,
        };
        for i in (0..bytes).rev() {
            let byte = (n >> (8 * i)) & 0xff;
            *out.get_mut(at)? = byte as u8;
            at += 1;
        }
    }
    (at == RAW_LEN).then_some(out)
}

/// Writes 32 bytes as 64 lowercase hex digits (the link key in
/// `pairing.json`).
pub fn encode_hex(bytes: &[u8; RAW_LEN]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(RAW_LEN * 2);
    for b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 15)]));
    }
    out
}

/// Reads 64 hex digits (either case) into 32 bytes.
pub fn decode_hex(text: &str) -> Option<[u8; RAW_LEN]> {
    let raw = text.as_bytes();
    if raw.len() != RAW_LEN * 2 {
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
    let mut out = [0u8; RAW_LEN];
    for (i, pair) in raw.chunks(2).enumerate() {
        out[i] = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        // Key "Jefe" padded by HMAC itself; our padding must agree.
        let mut key = [0u8; RAW_LEN];
        key[..4].copy_from_slice(b"Jefe");
        let mut block = [0u8; 64];
        block[..RAW_LEN].copy_from_slice(&key);
        let mut m = HmacSha256::new(&Key::<HmacSha256>::from(block));
        m.update(b"what do ya want for nothing?");
        let out: [u8; 32] = m.finalize().into_bytes().into();
        assert_eq!(
            encode_hex(&out),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn base64url_round_trips_and_is_canonical() {
        for seed in 0u8..=255 {
            let bytes: [u8; 32] =
                std::array::from_fn(|i| seed.wrapping_mul(31).wrapping_add(i as u8 * 7));
            let text = encode_b64(&bytes);
            assert_eq!(text.len(), B64_LEN);
            assert_eq!(decode_b64(&text), Some(bytes));
        }
        let zero = encode_b64(&[0u8; 32]);
        assert_eq!(zero, "A".repeat(43));
        // A last character with spare bits set is another spelling: refused.
        let mut alt = zero.clone();
        alt.pop();
        alt.push('B');
        assert_eq!(decode_b64(&alt), None);
        for bad in [
            "",
            "A",
            &"A".repeat(42),
            &"A".repeat(44),
            &format!("{}=", "A".repeat(42)),
            &format!("{}+", "A".repeat(42)),
            &format!("{}/", "A".repeat(42)),
        ] {
            assert_eq!(decode_b64(bad), None, "{bad}");
        }
    }

    #[test]
    fn hex_round_trips() {
        let bytes: [u8; 32] = std::array::from_fn(|i| (i * 9) as u8);
        assert_eq!(decode_hex(&encode_hex(&bytes)), Some(bytes));
        assert_eq!(decode_hex(&encode_hex(&bytes).to_uppercase()), Some(bytes));
        assert_eq!(decode_hex("zz"), None);
        assert_eq!(decode_hex(&"g".repeat(64)), None);
    }

    #[test]
    fn proofs_differ_by_label_port_and_nonce_order() {
        let k = link_key("token");
        let a = [1u8; 32];
        let b = [2u8; 32];
        let mut seen = std::collections::BTreeSet::new();
        for label in Label::ALL {
            for port in [47615u16, 47616] {
                assert!(seen.insert(proof(&k, label, port, &a, &b)));
                assert!(seen.insert(proof(&k, label, port, &b, &a)));
            }
        }
        let p = proof(&k, Label::LinkEngine, 47615, &a, &b);
        assert!(verify(&k, Label::LinkEngine, 47615, &a, &b, &p));
        assert!(!verify(&k, Label::LinkExtension, 47615, &a, &b, &p));
        assert!(!verify(
            &link_key("other"),
            Label::LinkEngine,
            47615,
            &a,
            &b,
            &p
        ));
    }

    #[test]
    fn codes_are_six_ascii_digits() {
        assert!(is_code("012345"));
        for bad in ["", "12345", "1234567", "12345a", "١٢٣٤٥٦"] {
            assert!(!is_code(bad), "{bad}");
        }
    }
}

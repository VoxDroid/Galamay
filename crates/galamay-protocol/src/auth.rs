//! Pairing, keys and proofs of the local link (`docs/protocol.md`,
//! section 2, "Encodings", "Pairing" and "Session proofs").
//!
//! Pairing runs CPace (draft-irtf-cfrg-cpace-21) over ristretto255 with
//! SHA-512: both sides turn the six-digit code into a generator bound to the
//! port, the extension's origin and both nonces, exchange one share each,
//! and confirm the resulting key with a tag in each direction. The link key
//! `K` is derived from the CPace session key and the transcript.
//!
//! The session exchange proves knowledge of `K` with HMAC-SHA-256 over a
//! label, the port and both nonces, so a proof is fresh for every exchange,
//! bound to one port and valid for one direction only.
//!
//! Every group operation is done by `curve25519-dalek`; nothing here does
//! field or group arithmetic of its own. Everything is a pure function:
//! random values (nonces, scalar seeds) come from the caller.

use core::fmt;

use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::IsIdentity;
use hmac::digest::Key;
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256, Sha512};

type HmacSha256 = Hmac<Sha256>;
type HmacSha512 = Hmac<Sha512>;

/// Length of every raw key, nonce, share, proof and preview token, in bytes.
pub const RAW_LEN: usize = 32;

/// Length of every key, nonce, share, proof and preview token written as
/// base64url without padding, in characters.
pub const B64_LEN: usize = 43;

/// Length of a pairing tag (`Ta`, `Tb`), in bytes.
pub const TAG_LEN: usize = 64;

/// Length of a pairing tag written as base64url without padding, in
/// characters.
pub const TAG_B64_LEN: usize = 86;

/// Length of the random bytes a scalar is made from.
pub const SCALAR_SEED_LEN: usize = 64;

/// Number of digits in a pairing code.
pub const CODE_DIGITS: usize = 6;

/// CPace's domain separation identifier for ristretto255 with SHA-512.
pub const DSI: &[u8] = b"CPaceRistretto255";

/// First field of the channel identifier `CI`.
pub const PAIRING_LABEL: &str = "galamay pairing v3";

/// Label of the link key derivation.
pub const LINK_KEY_LABEL: &str = "galamay link key v3";

/// The extension's role name: its associated data `ADa` and its place in
/// `CI`.
pub const ROLE_EXTENSION: &[u8] = b"extension";

/// The engine's role name: its associated data `ADb` and its place in `CI`.
pub const ROLE_ENGINE: &[u8] = b"engine";

/// Label of the preview token (section 3, `CallPreview.preview`).
pub const PREVIEW_LABEL: &str = "galamay preview v2";

/// SHA-512 input block size, CPace's `s_in_bytes`.
const HASH_BLOCK: usize = 128;

/// Which session proof: one label per direction (section 2), so a proof
/// made for one direction is never valid in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Label {
    /// The engine's proof of `K`, in `challenge`.
    LinkEngine,
    /// The extension's proof of `K`, in `prove`.
    LinkExtension,
}

impl Label {
    /// The label as its ASCII bytes are hashed.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LinkEngine => "galamay link engine v2",
            Self::LinkExtension => "galamay link extension v2",
        }
    }

    /// Every label.
    pub const ALL: [Label; 2] = [Label::LinkEngine, Label::LinkExtension];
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

/// Whether `code` is exactly six ASCII digits.
pub fn is_code(code: &str) -> bool {
    code.len() == CODE_DIGITS && code.bytes().all(|b| b.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Encodings

/// Appends `lv(x)`: the length of `x` as unsigned LEB128, then `x`.
pub fn lv_into(out: &mut Vec<u8>, x: &[u8]) {
    let mut n = x.len();
    loop {
        let low = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(low);
            break;
        }
        out.push(low | 0x80);
    }
    out.extend_from_slice(x);
}

/// `lv_cat(a, b, …)` = `lv(a) ‖ lv(b) ‖ …`.
pub fn lv_cat(parts: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for part in parts {
        lv_into(&mut out, part);
    }
    out
}

/// Length of `lv(x)` for an `x` of `len` bytes.
fn lv_len(len: usize) -> usize {
    let mut prefix = 1;
    let mut n = len >> 7;
    while n > 0 {
        prefix += 1;
        n >>= 7;
    }
    prefix + len
}

// ---------------------------------------------------------------------------
// CPace

/// The channel identifier `CI` = `lv_cat("galamay pairing v3", "extension",
/// O, "engine", P)`, with `P` the port as 2 bytes big-endian.
pub fn channel_id(origin: &str, port: u16) -> Vec<u8> {
    lv_cat(&[
        PAIRING_LABEL.as_bytes(),
        ROLE_EXTENSION,
        origin.as_bytes(),
        ROLE_ENGINE,
        &port.to_be_bytes(),
    ])
}

/// The session identifier `sid` = `Ne ‖ Ng`.
pub fn session_id(ne: &[u8; RAW_LEN], ng: &[u8; RAW_LEN]) -> [u8; 2 * RAW_LEN] {
    let mut sid = [0u8; 2 * RAW_LEN];
    sid[..RAW_LEN].copy_from_slice(ne);
    sid[RAW_LEN..].copy_from_slice(ng);
    sid
}

/// CPace's `generator_string(DSI, PRS, CI, sid, 128)`:
/// `lv_cat(DSI, PRS, zero_bytes(len_zpad), CI, sid)` with
/// `len_zpad = max(0, 128 - len(lv(PRS)) - len(lv(DSI)) - 1)`.
pub fn generator_string(prs: &[u8], ci: &[u8], sid: &[u8]) -> Vec<u8> {
    let zpad = HASH_BLOCK.saturating_sub(lv_len(prs.len()) + lv_len(DSI.len()) + 1);
    lv_cat(&[DSI, prs, &vec![0u8; zpad], ci, sid])
}

/// The generator `g`: the ristretto255 element derivation (RFC 9496
/// section 4.3.4) of SHA-512 of the generator string.
fn generator(prs: &[u8], ci: &[u8], sid: &[u8]) -> RistrettoPoint {
    let h: [u8; 64] = Sha512::digest(generator_string(prs, ci, sid)).into();
    RistrettoPoint::from_uniform_bytes(&h)
}

/// The 32-byte encoding of the generator, for test vectors.
pub fn generator_bytes(prs: &[u8], ci: &[u8], sid: &[u8]) -> [u8; RAW_LEN] {
    generator(prs, ci, sid).compress().to_bytes()
}

/// The scalar made from 64 random bytes: read little-endian and reduced
/// modulo the group order. `None` for zero, which must be drawn again.
fn scalar(seed: &[u8; SCALAR_SEED_LEN]) -> Option<Scalar> {
    let y = Scalar::from_bytes_mod_order_wide(seed);
    (y != Scalar::ZERO).then_some(y)
}

/// CPace's `scalar_mult_vfy`: `y·X` encoded, or `None` when `X` is invalid
/// or the result is the identity.
fn scalar_mult_vfy(y: &Scalar, x: &[u8; RAW_LEN]) -> Option<[u8; RAW_LEN]> {
    let p = CompressedRistretto(*x).decompress()?;
    let k = y * p;
    (!k.is_identity()).then(|| k.compress().to_bytes())
}

fn hmac_sha512(key: &[u8; TAG_LEN], data: &[u8]) -> HmacSha512 {
    // A key shorter than the 128-byte block is zero-padded by HMAC itself.
    let mut block = [0u8; HASH_BLOCK];
    block[..TAG_LEN].copy_from_slice(key);
    let mut m = HmacSha512::new(&Key::<HmacSha512>::from(block));
    m.update(data);
    m
}

/// A side of the pairing exchange (section 2): extension or engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The initiator, party A.
    Extension,
    /// The responder, party B.
    Engine,
}

/// One side's state in one pairing exchange: its secret scalar and its
/// share. Used for one exchange only.
pub struct Party {
    role: Role,
    y: Scalar,
    own: [u8; RAW_LEN],
    sid: Vec<u8>,
    ad_a: Vec<u8>,
    ad_b: Vec<u8>,
}

impl fmt::Debug for Party {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Party")
            .field("role", &self.role)
            .field("share", &encode_b64(&self.own))
            .finish_non_exhaustive()
    }
}

/// What one exchange yields once the peer's share was accepted. The tags
/// are checked with [`Keys::check_peer_tag`]; `K` is used only after that.
pub struct Keys {
    role: Role,
    /// The encoding of `K'`, CPace's shared secret.
    pub shared: [u8; RAW_LEN],
    /// CPace's intermediate session key `ISK`.
    pub isk: [u8; TAG_LEN],
    /// The extension's tag `Ta`.
    pub ta: [u8; TAG_LEN],
    /// The engine's tag `Tb`.
    pub tb: [u8; TAG_LEN],
    /// The link key `K`.
    pub link_key: [u8; RAW_LEN],
    /// CPace's `mac_key`, the key of both tags.
    pub mac_key: [u8; TAG_LEN],
    peer_input: Vec<u8>,
}

impl fmt::Debug for Keys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keys")
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

impl Keys {
    /// This side's own tag, to send.
    pub fn own_tag(&self) -> [u8; TAG_LEN] {
        match self.role {
            Role::Extension => self.ta,
            Role::Engine => self.tb,
        }
    }

    /// Checks the other side's tag in constant time.
    pub fn check_peer_tag(&self, tag: &[u8; TAG_LEN]) -> bool {
        hmac_sha512(&self.mac_key, &self.peer_input)
            .verify_slice(tag)
            .is_ok()
    }
}

impl Party {
    /// A side of a Galamay pairing exchange: `PRS` is the code, `CI` is made
    /// from the origin and the port, `sid` from both nonces, and the roles
    /// are fixed. `None` when the code is not six digits or the seed reduces
    /// to zero (draw another).
    pub fn new(
        role: Role,
        code: &str,
        origin: &str,
        port: u16,
        ne: &[u8; RAW_LEN],
        ng: &[u8; RAW_LEN],
        seed: &[u8; SCALAR_SEED_LEN],
    ) -> Option<Party> {
        if !is_code(code) {
            return None;
        }
        Self::from_parts(
            role,
            code.as_bytes(),
            &channel_id(origin, port),
            &session_id(ne, ng),
            ROLE_EXTENSION,
            ROLE_ENGINE,
            seed,
        )
    }

    /// A side of a CPace exchange with every input given, as in the
    /// draft's test vectors.
    pub fn from_parts(
        role: Role,
        prs: &[u8],
        ci: &[u8],
        sid: &[u8],
        ad_a: &[u8],
        ad_b: &[u8],
        seed: &[u8; SCALAR_SEED_LEN],
    ) -> Option<Party> {
        let y = scalar(seed)?;
        let g = generator(prs, ci, sid);
        let own = (y * g).compress().to_bytes();
        Some(Party {
            role,
            y,
            own,
            sid: sid.to_vec(),
            ad_a: ad_a.to_vec(),
            ad_b: ad_b.to_vec(),
        })
    }

    /// This side's share.
    pub fn share(&self) -> [u8; RAW_LEN] {
        self.own
    }

    /// Takes the other side's share and computes the keys and tags. `None`
    /// when the share must be refused (not a canonical valid point, the
    /// identity, or equal to this side's own share) or the shared point is
    /// the identity; the exchange is then aborted.
    pub fn finish(&self, peer: &[u8; RAW_LEN]) -> Option<Keys> {
        if *peer == self.own {
            return None;
        }
        let shared = scalar_mult_vfy(&self.y, peer)?;
        let (ya, yb) = match self.role {
            Role::Extension => (self.own, *peer),
            Role::Engine => (*peer, self.own),
        };
        let a_input = lv_cat(&[&ya, &self.ad_a]);
        let b_input = lv_cat(&[&yb, &self.ad_b]);
        let mut transcript = a_input.clone();
        transcript.extend_from_slice(&b_input);

        let mut isk_label = DSI.to_vec();
        isk_label.extend_from_slice(b"_ISK");
        let mut h = Sha512::new();
        h.update(lv_cat(&[&isk_label, &self.sid, &shared]));
        h.update(&transcript);
        let isk: [u8; TAG_LEN] = h.finalize().into();

        let mut h = Sha512::new();
        h.update(b"CPaceMac");
        h.update(&self.sid);
        h.update(isk);
        let mac_key: [u8; TAG_LEN] = h.finalize().into();
        let ta: [u8; TAG_LEN] = hmac_sha512(&mac_key, &a_input)
            .finalize()
            .into_bytes()
            .into();
        let tb: [u8; TAG_LEN] = hmac_sha512(&mac_key, &b_input)
            .finalize()
            .into_bytes()
            .into();

        let wide: [u8; 64] =
            Sha512::digest(lv_cat(&[LINK_KEY_LABEL.as_bytes(), &isk, &transcript])).into();
        let mut link_key = [0u8; RAW_LEN];
        link_key.copy_from_slice(&wide[..RAW_LEN]);

        let peer_input = match self.role {
            Role::Extension => b_input,
            Role::Engine => a_input,
        };
        Some(Keys {
            role: self.role,
            shared,
            isk,
            ta,
            tb,
            link_key,
            mac_key,
            peer_input,
        })
    }
}

// ---------------------------------------------------------------------------
// Session proofs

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

/// A session proof: HMAC-SHA-256 with `key` over the label, a zero byte, the
/// port as 2 bytes big-endian, then the 32 bytes of `Ne` and of `Ng`
/// (section 2).
pub fn proof(
    key: &[u8; RAW_LEN],
    label: Label,
    port: u16,
    ne: &[u8; RAW_LEN],
    ng: &[u8; RAW_LEN],
) -> [u8; RAW_LEN] {
    mac(key, label, port, ne, ng).finalize().into_bytes().into()
}

/// Checks a session proof in constant time.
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

// ---------------------------------------------------------------------------
// Base64url and hex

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

/// Writes bytes as base64url without padding.
pub fn encode_b64<const N: usize>(bytes: &[u8; N]) -> String {
    let mut out = String::with_capacity((N * 8).div_ceil(6));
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

/// Reads base64url without padding into exactly `N` bytes. Anything else,
/// including a last character with bits that `N` bytes cannot hold, is
/// `None`, so every value has exactly one spelling.
pub fn decode_b64_exact<const N: usize>(text: &str) -> Option<[u8; N]> {
    let raw = text.as_bytes();
    if raw.len() != (N * 8).div_ceil(6) {
        return None;
    }
    let mut out = [0u8; N];
    let mut slots = out.iter_mut();
    // The bits read and not yet written: fewer than eight between characters.
    let (mut held, mut bits) = (0u32, 0u32);
    for &c in raw {
        held = ((held << 6) | sextet(c)?) & 0xfff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            // The length above gives a place to every whole byte.
            let _ = slots
                .next()
                .map(|slot| *slot = ((held >> bits) & 0xff) as u8);
        }
    }
    // What is left over are spare bits, and they must be zero.
    (held & ((1 << bits) - 1) == 0).then_some(out)
}

/// Reads exactly 43 base64url characters without padding into 32 bytes.
pub fn decode_b64(text: &str) -> Option<[u8; RAW_LEN]> {
    decode_b64_exact::<RAW_LEN>(text)
}

/// Writes bytes as lowercase hex digits.
pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(HEX[usize::from(b >> 4)]));
        out.push(char::from(HEX[usize::from(b & 15)]));
    }
    out
}

/// Reads hex digits (either case) into exactly `N` bytes.
pub fn decode_hex_exact<const N: usize>(text: &str) -> Option<[u8; N]> {
    let raw = text.as_bytes();
    if raw.len() != N * 2 {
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
    let mut out = [0u8; N];
    for (slot, pair) in out.iter_mut().zip(raw.chunks(2)) {
        *slot = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(out)
}

/// Reads 64 hex digits (either case) into 32 bytes (the link key in
/// `pairing.json`).
pub fn decode_hex(text: &str) -> Option<[u8; RAW_LEN]> {
    decode_hex_exact::<RAW_LEN>(text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn h<const N: usize>(s: &str) -> [u8; N] {
        decode_hex_exact::<N>(s).unwrap()
    }

    fn hv(s: &str) -> Vec<u8> {
        assert_eq!(s.len() % 2, 0);
        (0..s.len() / 2)
            .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    /// A 32-byte little-endian scalar of the draft as a 64-byte seed: the
    /// high half zero, so the reduction gives the same scalar.
    fn seed32(s: &str) -> [u8; 64] {
        let mut seed = [0u8; 64];
        seed[..32].copy_from_slice(&h::<32>(s));
        seed
    }

    // draft-irtf-cfrg-cpace-21, appendix B.3 (ristretto255, SHA-512).
    const B3_PRS: &[u8] = b"Password";
    const B3_CI: &str = "0b415f696e69746961746f720b425f726573706f6e646572";
    const B3_SID: &str = "7e4b4791d6a8ef019b936c79fb7f2c57";
    const B3_G: &str = "222b6b195fe84b1652badb6f6a3ae3d24341e7306967f0b8115b40d5698c7e56";
    const B3_YA_SCALAR: &str = "da3d23700a9e5699258aef94dc060dfda5ebb61f02a5ea77fad53f4ff0976d08";
    const B3_YA: &str = "d6bac480f2c386c394efc7c47adb9925dcd2630b64f240c50f8d0eec482b9157";
    const B3_YB_SCALAR: &str = "d2316b454718c35362d83d69df6320f38578ed5984651435e2949762d900b80d";
    const B3_YB: &str = "3ea7e0b19560d7c0b0f5734f63b955286dfa8232b5ebe63324e2d9e7433f7258";
    const B3_K: &str = "80b69a8a76457ab6a4d7f887a4bf6b55a2f80ac19c333f917a05fc9887c8b40f";
    const B3_ISK_IR: &str = "b69effbf61b51d56401c0f65601abe428de8206feaaf0e32198896dcae7b35cd2b38950a39dfd5d4a79164614c2984f7daa460b588c1e80c3fa2068af7900447";

    fn b3_party(role: Role, scalar: &str) -> Party {
        Party::from_parts(
            role,
            B3_PRS,
            &hv(B3_CI),
            &hv(B3_SID),
            b"ADa",
            b"ADb",
            &seed32(scalar),
        )
        .unwrap()
    }

    #[test]
    fn the_generator_string_matches_draft_21() {
        let s = generator_string(B3_PRS, &hv(B3_CI), &hv(B3_SID));
        assert_eq!(s.len(), 170);
        let mut want = hv("11435061636552697374726574746f3235350850617373776f726464");
        want.extend(std::iter::repeat_n(0u8, 100));
        want.extend(hv(
            "180b415f696e69746961746f720b425f726573706f6e646572107e4b4791d6a8ef019b936c79fb7f2c57",
        ));
        assert_eq!(s, want);
        let hash: [u8; 64] = Sha512::digest(&s).into();
        assert_eq!(
            encode_hex(&hash),
            "da6d3ddc8802fca9058755ffd3ebde08a9c2c74945901a258482a288b6663af06bf645c93cd1c51512307199c80e84908916d983b34af77205f90851a657ee27"
        );
        assert_eq!(
            encode_hex(&generator_bytes(B3_PRS, &hv(B3_CI), &hv(B3_SID))),
            B3_G
        );
    }

    #[test]
    fn a_whole_exchange_matches_draft_21() {
        let a = b3_party(Role::Extension, B3_YA_SCALAR);
        let b = b3_party(Role::Engine, B3_YB_SCALAR);
        assert_eq!(encode_hex(&a.share()), B3_YA);
        assert_eq!(encode_hex(&b.share()), B3_YB);
        let ka = a.finish(&b.share()).unwrap();
        let kb = b.finish(&a.share()).unwrap();
        assert_eq!(encode_hex(&ka.shared), B3_K);
        assert_eq!(encode_hex(&kb.shared), B3_K);
        assert_eq!(encode_hex(&ka.isk), B3_ISK_IR);
        assert_eq!(encode_hex(&kb.isk), B3_ISK_IR);
        assert_eq!(ka.ta, kb.ta);
        assert_eq!(ka.tb, kb.tb);
        assert_ne!(ka.ta, ka.tb);
        assert_eq!(ka.link_key, kb.link_key);
        assert!(kb.check_peer_tag(&ka.own_tag()));
        assert!(ka.check_peer_tag(&kb.own_tag()));
        // A tag sent back to its maker is not accepted.
        assert!(!ka.check_peer_tag(&ka.own_tag()));
        assert!(!kb.check_peer_tag(&kb.own_tag()));
    }

    #[test]
    fn scalar_mult_vfy_matches_draft_21() {
        let s = Scalar::from_bytes_mod_order(h::<32>(
            "7cd0e075fa7955ba52c02759a6c90dbbfc10e6d40aea8d283e407d88cf538a05",
        ));
        let x = h::<32>("2c3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c");
        assert_eq!(
            encode_hex(&scalar_mult_vfy(&s, &x).unwrap()),
            "7c13645fe790a468f62c39beb7388e541d8405d1ade69d1778c5fe3e7f6b600e"
        );
        // B.3.11: an invalid encoding and the identity are refused.
        let invalid = h::<32>("2b3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c");
        assert_eq!(scalar_mult_vfy(&s, &invalid), None);
        assert_eq!(scalar_mult_vfy(&s, &[0u8; 32]), None);
    }

    #[test]
    fn invalid_identity_and_reflected_shares_are_refused() {
        let a = b3_party(Role::Extension, B3_YA_SCALAR);
        let invalid = h::<32>("2b3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c");
        assert!(a.finish(&invalid).is_none());
        assert!(a.finish(&[0u8; 32]).is_none());
        assert!(a.finish(&a.share()).is_none(), "own share sent back");
        // A non-canonical encoding (a field element at or above p) is refused.
        let mut big = [0xffu8; 32];
        big[31] = 0x7f;
        assert!(a.finish(&big).is_none());
        // An encoding with the sign bit set is not canonical.
        let mut neg = h::<32>(B3_YB);
        neg[31] |= 0x80;
        assert!(a.finish(&neg).is_none());
    }

    #[test]
    fn a_zero_scalar_is_drawn_again() {
        assert!(scalar(&[0u8; 64]).is_none());
        // The group order itself reduces to zero.
        let mut l = [0u8; 64];
        l[..32].copy_from_slice(&h::<32>(
            "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010",
        ));
        assert!(scalar(&l).is_none());
        assert!(scalar(&[1u8; 64]).is_some());
    }

    fn galamay(role: Role, code: &str, origin: &str, port: u16, seed: u8) -> Party {
        Party::new(role, code, origin, port, &[1; 32], &[2; 32], &[seed; 64]).unwrap()
    }

    #[test]
    fn galamay_parties_agree_only_on_the_same_code_origin_and_port() {
        let o = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
        let a = galamay(Role::Extension, "123456", o, 47615, 3);
        let b = galamay(Role::Engine, "123456", o, 47615, 4);
        let ka = a.finish(&b.share()).unwrap();
        let kb = b.finish(&a.share()).unwrap();
        assert!(kb.check_peer_tag(&ka.ta));
        assert!(ka.check_peer_tag(&kb.tb));
        assert_eq!(ka.link_key, kb.link_key);
        for (code, origin, port) in [
            ("123457", o, 47615),
            ("123456", "chrome-extension://other", 47615),
            ("123456", o, 47616),
        ] {
            let b = galamay(Role::Engine, code, origin, port, 4);
            let kb = b.finish(&a.share()).unwrap();
            let ka = a.finish(&b.share()).unwrap();
            assert!(!kb.check_peer_tag(&ka.ta), "{code} {origin} {port}");
            assert!(!ka.check_peer_tag(&kb.tb));
            assert_ne!(ka.link_key, kb.link_key);
        }
        // The same code, origin, port and scalars under other nonces: a tag
        // recorded from one exchange is wrong in the next.
        let b2 = Party::new(
            Role::Engine,
            "123456",
            o,
            47615,
            &[1; 32],
            &[9; 32],
            &[4; 64],
        )
        .unwrap();
        let a2 = Party::new(
            Role::Extension,
            "123456",
            o,
            47615,
            &[1; 32],
            &[9; 32],
            &[3; 64],
        )
        .unwrap();
        let kb2 = b2.finish(&a2.share()).unwrap();
        assert!(!kb2.check_peer_tag(&ka.ta));
        assert_ne!(kb2.link_key, ka.link_key);
        assert!(Party::new(Role::Engine, "12345", o, 1, &[1; 32], &[2; 32], &[3; 64]).is_none());
    }

    #[test]
    fn lv_uses_leb128_lengths() {
        assert_eq!(lv_cat(&[b"ab"]), vec![2, b'a', b'b']);
        let long = vec![7u8; 200];
        let out = lv_cat(&[&long]);
        assert_eq!(&out[..2], &[0xc8, 0x01]);
        assert_eq!(out.len(), 202);
        assert_eq!(lv_len(200), 202);
        assert_eq!(lv_len(127), 128);
        assert_eq!(lv_len(128), 130);
        assert_eq!(lv_cat(&[b""]), vec![0]);
        // The six-digit code leaves 102 zero bytes of padding.
        let s = generator_string(b"123456", b"", b"");
        assert_eq!(s.len(), 18 + 7 + 1 + 102 + 1 + 1);
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        // Key "Jefe" padded by HMAC itself; our padding must agree.
        let mut block = [0u8; 64];
        block[..4].copy_from_slice(b"Jefe");
        let mut m = HmacSha256::new(&Key::<HmacSha256>::from(block));
        m.update(b"what do ya want for nothing?");
        let out: [u8; 32] = m.finalize().into_bytes().into();
        assert_eq!(
            encode_hex(&out),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let mut key = [0u8; 64];
        key[..4].copy_from_slice(b"Jefe");
        let out: [u8; 64] = hmac_sha512(&key, b"what do ya want for nothing?")
            .finalize()
            .into_bytes()
            .into();
        assert_eq!(
            encode_hex(&out),
            "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea2505549758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737"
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
            let wide: [u8; 64] =
                std::array::from_fn(|i| seed.wrapping_mul(13).wrapping_add(i as u8 * 3));
            let text = encode_b64(&wide);
            assert_eq!(text.len(), TAG_B64_LEN);
            assert_eq!(decode_b64_exact::<64>(&text), Some(wide));
        }
        let zero = encode_b64(&[0u8; 32]);
        assert_eq!(zero, "A".repeat(43));
        // A last character with spare bits set is another spelling: refused.
        let mut alt = zero.clone();
        alt.pop();
        alt.push('B');
        assert_eq!(decode_b64(&alt), None);
        let mut alt = "A".repeat(86);
        alt.pop();
        alt.push('B');
        assert_eq!(decode_b64_exact::<64>(&alt), None);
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
        let k = [9u8; 32];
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
        assert!(!verify(&[8u8; 32], Label::LinkEngine, 47615, &a, &b, &p));
    }

    #[test]
    fn codes_are_six_ascii_digits() {
        assert!(is_code("012345"));
        for bad in ["", "12345", "1234567", "12345a", "١٢٣٤٥٦"] {
            assert!(!is_code(bad), "{bad}");
        }
    }

    #[test]
    fn a_seed_that_gives_no_scalar_starts_no_exchange() {
        let seed = [0u8; SCALAR_SEED_LEN];
        assert!(Party::from_parts(Role::Engine, b"p", b"c", b"s", b"a", b"b", &seed).is_none());
    }

    /// Every number of bytes left over at the end, with every spare bit.
    #[test]
    fn each_length_has_one_spelling_for_each_value() {
        assert_eq!(decode_b64_exact::<1>("_w"), Some([0xff]));
        assert_eq!(decode_b64_exact::<2>("__8"), Some([0xff, 0xff]));
        assert_eq!(decode_b64_exact::<3>("____"), Some([0xff, 0xff, 0xff]));
        assert_eq!(decode_b64_exact::<4>("AQIDBA"), Some([1, 2, 3, 4]));
        assert_eq!(decode_b64_exact::<1>("_x"), None);
        assert_eq!(decode_b64_exact::<2>("__9"), None);
        assert_eq!(decode_b64_exact::<4>("AQIDBB"), None);
        assert_eq!(decode_b64_exact::<3>("__!_"), None);
        assert_eq!(decode_b64_exact::<3>("___"), None);
    }
}

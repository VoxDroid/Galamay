/**
 * Encodings and session proofs of the local link (docs/protocol.md section 2,
 * "Encodings" and "Session proofs"), the same values as
 * crates/galamay-protocol/src/auth.rs and
 * crates/galamay-protocol/fixtures/link/vectors.json. Pairing itself is in
 * `./cpace.ts`.
 *
 * Both sides prove that they share the link key before anything else moves.
 * A proof is HMAC-SHA-256 over a label, the port and both nonces, so it is
 * fresh for every exchange, bound to one port and valid in one direction
 * only. Hashing and HMAC come from WebCrypto; random values from
 * `crypto.getRandomValues`.
 */

/** Length of every key, nonce, share, proof and preview token, in bytes. */
export const RAW_LEN = 32;
/** The same, written as base64url without padding, in characters. */
export const B64_LEN = 43;

/** One label per direction, so a session proof made for one direction is never valid in the other. */
export const LABELS = Object.freeze({
  /** The engine's proof of `K`, in `challenge`. */
  linkEngine: 'galamay link engine v2',
  /** The extension's proof of `K`, in `prove`. */
  linkExtension: 'galamay link extension v2',
});
export type Label = (typeof LABELS)[keyof typeof LABELS];

export type Bytes = Uint8Array<ArrayBuffer>;

const ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_';

function sextet(c: number): number {
  if (c >= 65 && c <= 90) return c - 65;
  if (c >= 97 && c <= 122) return c - 97 + 26;
  if (c >= 48 && c <= 57) return c - 48 + 52;
  if (c === 45) return 62;
  if (c === 95) return 63;
  return -1;
}

/** Writes bytes as base64url without padding. */
export function encodeB64(bytes: Uint8Array): string {
  let out = '';
  for (let i = 0; i < bytes.length; i += 3) {
    // Three bytes make four characters; at the end, what is missing counts as zero.
    let n = 0;
    for (let j = i; j < i + 3; j++) n = (n << 8) | (bytes[j] ?? 0);
    const chars = Math.min(3, bytes.length - i) + 1;
    for (let k = 0; k < chars; k++) out += ALPHABET.charAt((n >> (18 - 6 * k)) & 63);
  }
  return out;
}

/** Length of a pairing tag (`Ta`, `Tb`), in bytes. */
export const TAG_LEN = 64;
/** The same, written as base64url without padding, in characters. */
export const TAG_B64_LEN = 86;

/**
 * Reads base64url without padding into exactly `n` bytes. Anything else,
 * including a last character with bits that `n` bytes cannot hold, is null,
 * so every value has exactly one spelling.
 */
export function decodeB64Exact(text: string, n: number): Bytes | null {
  if (text.length !== Math.ceil((n * 8) / 6)) return null;
  // With that length the last chunk has two, three or four characters and the bytes come out at exactly `n`.
  const out = new Uint8Array(n);
  let at = 0;
  for (let i = 0; i < text.length; i += 4) {
    const chunk = text.slice(i, i + 4);
    let v = 0;
    for (let k = 0; k < chunk.length; k++) {
      const s = sextet(chunk.charCodeAt(k));
      if (s < 0) return null;
      v = (v << 6) | s;
    }
    // Four characters carry 3 bytes; the final 3 carry 2 bytes and 2 spare bits, the
    // final 2 carry 1 byte and 4 spare bits. Spare bits must be zero.
    const bytes = chunk.length - 1;
    const spare = chunk.length * 6 - bytes * 8;
    if ((v & ((1 << spare) - 1)) !== 0) return null;
    v >>= spare;
    for (let k = bytes - 1; k >= 0; k--) out[at++] = (v >> (8 * k)) & 0xff;
  }
  return out;
}

/** Reads exactly 43 base64url characters without padding into 32 bytes, or null. */
export function decodeB64(text: string): Bytes | null {
  return decodeB64Exact(text, RAW_LEN);
}

/** Reads a pairing tag: exactly 86 base64url characters without padding into 64 bytes, or null. */
export function decodeTag(text: string): Bytes | null {
  return decodeB64Exact(text, TAG_LEN);
}

/** True for a pairing tag in its wire form. */
export function isTagValue(text: string): boolean {
  return decodeTag(text) !== null;
}
/** True for a value in the wire form of a nonce, share, proof or preview. */
export function isB64Value(text: string): boolean {
  return decodeB64(text) !== null;
}

/** 32 bytes as 64 lowercase hex digits. */
export function toHex(bytes: Uint8Array): string {
  let s = '';
  for (const b of bytes) s += b.toString(16).padStart(2, '0');
  return s;
}

/** 64 hex digits (either case) as 32 bytes, or null. */
export function fromHex(text: string): Bytes | null {
  if (!/^[0-9a-fA-F]{64}$/.test(text)) return null;
  const out = new Uint8Array(RAW_LEN);
  for (let i = 0; i < RAW_LEN; i++) out[i] = Number.parseInt(text.slice(2 * i, 2 * i + 2), 16);
  return out;
}

export const ascii = (s: string): Bytes => new TextEncoder().encode(s);

export function concat(parts: readonly Uint8Array[]): Bytes {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}
/**
 * A proof: HMAC-SHA-256 with `key` over the label, a zero byte, the port as
 * 2 bytes big-endian, then the 32 bytes of `Ne` and of `Ng`.
 */
export async function proof(key: Bytes, label: Label, port: number, ne: Uint8Array, ng: Uint8Array): Promise<Bytes> {
  if (!Number.isInteger(port) || port < 0 || port > 0xffff) throw new RangeError('port out of range');
  const k = await crypto.subtle.importKey('raw', key, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  const data = concat([ascii(label), new Uint8Array([0, port >> 8, port & 0xff]), ne, ng]);
  return new Uint8Array(await crypto.subtle.sign('HMAC', k, data));
}

/** Compares two byte strings without stopping at the first difference. */
export function sameBytes(a: Uint8Array, b: Uint8Array): boolean {
  const n = Math.max(a.length, b.length);
  let diff = a.length ^ b.length;
  for (let i = 0; i < n; i++) diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return diff === 0;
}

/** Checks a proof in its wire form. A value that is not 43 base64url characters is wrong. */
export async function verifyProof(
  key: Bytes,
  label: Label,
  port: number,
  ne: Uint8Array,
  ng: Uint8Array,
  given: string,
): Promise<boolean> {
  const expected = await proof(key, label, port, ne, ng);
  const got = decodeB64(given) ?? new Uint8Array(RAW_LEN);
  // The comparison runs in full even when the value did not decode.
  return sameBytes(expected, got) && decodeB64(given) !== null;
}

/** A fresh nonce: 32 bytes from the system's random generator. */
export function randomNonce(): Bytes {
  return crypto.getRandomValues(new Uint8Array(RAW_LEN));
}

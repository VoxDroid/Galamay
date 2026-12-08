/**
 * Pairing by CPace (draft-irtf-cfrg-cpace-21) over ristretto255 with
 * SHA-512, as docs/protocol.md section 2 ("Pairing") and
 * crates/galamay-protocol/src/auth.rs define it. The values match
 * crates/galamay-protocol/fixtures/link/vectors.json.
 *
 * Both sides turn the six-digit code into a generator bound to the port, the
 * extension's origin and both nonces, exchange one share each, and confirm
 * the resulting key with a tag in each direction. The link key `K` comes
 * from the CPace session key and the transcript; nothing secret is sent.
 *
 * Every group operation is done by `@noble/curves` (ristretto255) and every
 * hash by `@noble/hashes`; nothing here does field or group arithmetic of its
 * own. A party is used for one exchange only.
 */
import { ristretto255, ristretto255_hasher } from '@noble/curves/ed25519.js';
import { bytesToNumberLE } from '@noble/curves/utils.js';
import { hmac } from '@noble/hashes/hmac.js';
import { sha512 } from '@noble/hashes/sha2.js';
import { RAW_LEN, TAG_LEN, ascii, concat, decodeB64, decodeTag, encodeB64, sameBytes, type Bytes } from './auth.ts';

/** CPace's domain separation identifier for ristretto255 with SHA-512. */
export const DSI = 'CPaceRistretto255';
/** First field of the channel identifier `CI`. */
export const PAIRING_LABEL = 'galamay pairing v3';
/** Label of the link key derivation. */
export const LINK_KEY_LABEL = 'galamay link key v3';
/** The extension's role name: its associated data `ADa` and its place in `CI`. */
export const ROLE_EXTENSION = 'extension';
/** The engine's role name: its associated data `ADb` and its place in `CI`. */
export const ROLE_ENGINE = 'engine';
/** Length of the random bytes a scalar is made from. */
export const SCALAR_SEED_LEN = 64;

/** SHA-512 input block size, CPace's `s_in_bytes`. */
const HASH_BLOCK = 128;

const Point = ristretto255.Point;
type RistrettoPoint = ReturnType<typeof Point.fromBytes>;

/** Length of `lv(x)` for an `x` of `len` bytes. */
function lvLen(len: number): number {
  let prefix = 1;
  for (let n = Math.floor(len / 128); n > 0; n = Math.floor(n / 128)) prefix++;
  return prefix + len;
}

/** `lv(x)`: the length of `x` as unsigned LEB128, then `x`. */
function lv(x: Uint8Array): Bytes {
  const head: number[] = [];
  let n = x.length;
  for (;;) {
    const low = n % 128;
    n = Math.floor(n / 128);
    if (n === 0) {
      head.push(low);
      break;
    }
    head.push(low | 0x80);
  }
  return concat([new Uint8Array(head), x]);
}

/** `lv_cat(a, b, …)` = `lv(a) ‖ lv(b) ‖ …`. */
export function lvCat(parts: readonly Uint8Array[]): Bytes {
  return concat(parts.map(lv));
}

/** The port as 2 bytes, big-endian. */
function portBytes(port: number): Bytes {
  if (!Number.isInteger(port) || port < 0 || port > 0xffff) throw new RangeError('port out of range');
  return new Uint8Array([port >> 8, port & 0xff]);
}

/** The channel identifier `CI` = `lv_cat("galamay pairing v3", "extension", O, "engine", P)`. */
export function channelId(origin: string, port: number): Bytes {
  return lvCat([ascii(PAIRING_LABEL), ascii(ROLE_EXTENSION), ascii(origin), ascii(ROLE_ENGINE), portBytes(port)]);
}

/**
 * CPace's `generator_string(DSI, PRS, CI, sid, 128)`:
 * `lv_cat(DSI, PRS, zero_bytes(len_zpad), CI, sid)` with
 * `len_zpad = max(0, 128 - len(lv(PRS)) - len(lv(DSI)) - 1)`.
 */
export function generatorString(prs: Uint8Array, ci: Uint8Array, sid: Uint8Array): Bytes {
  const dsi = ascii(DSI);
  const zpad = Math.max(0, HASH_BLOCK - lvLen(prs.length) - lvLen(dsi.length) - 1);
  return lvCat([dsi, prs, new Uint8Array(zpad), ci, sid]);
}

/** The generator `g`: the ristretto255 element derivation (RFC 9496 section 4.3.4) of SHA-512 of the generator string. */
function generator(prs: Uint8Array, ci: Uint8Array, sid: Uint8Array): RistrettoPoint {
  if (!ristretto255_hasher.deriveToCurve) throw new Error('ristretto255 element derivation is missing');
  return ristretto255_hasher.deriveToCurve(sha512(generatorString(prs, ci, sid)));
}

/** The 32-byte encoding of the generator, for test vectors. */
export function generatorBytes(prs: Uint8Array, ci: Uint8Array, sid: Uint8Array): Bytes {
  return generator(prs, ci, sid).toBytes();
}

/** The scalar made from 64 random bytes: read little-endian and reduced modulo the group order. Null for zero. */
function scalarFrom(seed: Uint8Array): bigint | null {
  if (seed.length !== SCALAR_SEED_LEN) throw new RangeError('a scalar seed has 64 bytes');
  const y = Point.Fn.create(bytesToNumberLE(seed));
  return y === 0n ? null : y;
}

/** 64 bytes from the system's random generator. */
function randomSeed(): Bytes {
  return crypto.getRandomValues(new Uint8Array(SCALAR_SEED_LEN));
}

/**
 * Decodes a peer's share: null unless it is the canonical encoding of a
 * valid point other than the identity.
 */
function decodeShare(share: Uint8Array): RistrettoPoint | null {
  let p: RistrettoPoint;
  try {
    p = Point.fromBytes(share);
  } catch {
    return null;
  }
  return p.is0() ? null : p;
}

export type Role = 'extension' | 'engine';

/** What the inputs of one Galamay pairing exchange are (section 2). */
export interface PairingInputs {
  /** The six digits of the code. */
  code: string;
  /** `chrome-extension://<id>` of the extension; the extension uses its own, never one a peer sent. */
  origin: string;
  port: number;
  /** The extension's nonce `Ne`, 32 bytes. */
  ne: Uint8Array;
  /** The engine's nonce `Ng`, 32 bytes. */
  ng: Uint8Array;
}

/**
 * What one exchange yields once the peer's share was accepted. The peer's
 * tag is checked with `checkPeerTag`; `linkKey` is used only after that.
 */
export interface PairingKeys {
  /** The encoding of `K'`, CPace's shared secret (for test vectors). */
  readonly shared: Bytes;
  /** CPace's intermediate session key `ISK` (for test vectors). */
  readonly isk: Bytes;
  /** CPace's `mac_key`, the key of both tags (for test vectors). */
  readonly macKey: Bytes;
  /** The extension's tag `Ta`. */
  readonly ta: Bytes;
  /** The engine's tag `Tb`. */
  readonly tb: Bytes;
  /** The link key `K`. */
  readonly linkKey: Bytes;
  /** This side's own tag in its wire form, to send. */
  readonly ownTag: string;
  /**
   * Checks the other side's tag in its wire form. The comparison runs over
   * every byte whatever the value; a value that is not 86 base64url
   * characters is wrong.
   */
  checkPeerTag(tag: string): boolean;
}

/** One side's state in one pairing exchange: its secret scalar and its share. */
export class CPaceParty {
  /** This side's share in its wire form (43 base64url characters). */
  readonly share: string;
  private readonly own: Bytes;

  private constructor(
    readonly role: Role,
    private readonly y: bigint,
    g: RistrettoPoint,
    private readonly sid: Bytes,
    private readonly adA: Bytes,
    private readonly adB: Bytes,
  ) {
    this.own = g.multiply(y).toBytes();
    this.share = encodeB64(this.own);
  }

  /**
   * A side of a Galamay pairing exchange with a fresh random scalar. Throws
   * when the code is not six digits or a nonce is not 32 bytes.
   */
  static start(role: Role, inputs: PairingInputs): CPaceParty {
    for (;;) {
      const party = CPaceParty.withSeed(role, inputs, randomSeed());
      if (party) return party;
    }
  }

  /**
   * The same with a given scalar seed. Only for test vectors and tests: real
   * exchanges use `start`. Null when the seed reduces to zero.
   */
  static withSeed(role: Role, inputs: PairingInputs, seed: Uint8Array): CPaceParty | null {
    if (!/^\d{6}$/.test(inputs.code)) throw new RangeError('a code has six digits');
    if (inputs.ne.length !== RAW_LEN || inputs.ng.length !== RAW_LEN) throw new RangeError('a nonce has 32 bytes');
    return CPaceParty.fromParts(
      role,
      ascii(inputs.code),
      channelId(inputs.origin, inputs.port),
      concat([inputs.ne, inputs.ng]),
      ascii(ROLE_EXTENSION),
      ascii(ROLE_ENGINE),
      seed,
    );
  }

  /** A side of a CPace exchange with every input given, as in the draft's test vectors. */
  static fromParts(
    role: Role,
    prs: Uint8Array,
    ci: Uint8Array,
    sid: Uint8Array,
    adA: Uint8Array,
    adB: Uint8Array,
    seed: Uint8Array,
  ): CPaceParty | null {
    const y = scalarFrom(seed);
    if (y === null) return null;
    return new CPaceParty(role, y, generator(prs, ci, sid), Uint8Array.from(sid), Uint8Array.from(adA), Uint8Array.from(adB));
  }

  /**
   * Takes the other side's share in its wire form and computes the keys and
   * tags. Null when the share must be refused (not 43 canonical base64url
   * characters, not a canonical encoding of a valid point, the identity, or
   * equal to this side's own share) or the shared point is the identity; the
   * exchange is then over.
   */
  finish(peerShare: string): PairingKeys | null {
    const peer = decodeB64(peerShare);
    if (peer === null || sameBytes(peer, this.own)) return null;
    const point = decodeShare(peer);
    if (point === null) return null;
    const k = point.multiply(this.y);
    if (k.is0()) return null;
    const shared = k.toBytes();

    const [ya, yb] = this.role === 'extension' ? [this.own, peer] : [peer, this.own];
    const aInput = lvCat([ya, this.adA]);
    const bInput = lvCat([yb, this.adB]);
    const transcript = concat([aInput, bInput]);
    const isk = sha512(concat([lvCat([ascii(`${DSI}_ISK`), this.sid, shared]), transcript]));
    const macKey = sha512(concat([ascii('CPaceMac'), this.sid, isk]));
    const ta = hmac(sha512, macKey, aInput);
    const tb = hmac(sha512, macKey, bInput);
    const linkKey = sha512(lvCat([ascii(LINK_KEY_LABEL), isk, transcript])).slice(0, RAW_LEN);
    const expected = this.role === 'extension' ? tb : ta;
    return {
      shared,
      isk,
      macKey,
      ta,
      tb,
      linkKey,
      ownTag: encodeB64(this.role === 'extension' ? ta : tb),
      checkPeerTag(tag: string): boolean {
        const got = decodeTag(tag);
        // The comparison runs in full even when the value did not decode.
        return sameBytes(expected, got ?? new Uint8Array(TAG_LEN)) && got !== null;
      },
    };
  }
}

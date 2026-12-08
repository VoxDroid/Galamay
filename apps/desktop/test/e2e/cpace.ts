// The extension's side of the pairing exchange (protocol section 2): CPace
// (draft-irtf-cfrg-cpace-21) over ristretto255 with SHA-512, for the test
// extension of the real-window suite. Checked against the worked values in
// crates/galamay-protocol/fixtures/link/vectors.json by a unit test.
//
// Group operations come from @noble/curves and hashes from @noble/hashes;
// nothing here does arithmetic of its own.

import { ristretto255, ristretto255_hasher } from '@noble/curves/ed25519.js';
import { bytesToNumberLE } from '@noble/curves/utils.js';
import { hmac } from '@noble/hashes/hmac.js';
import { sha256, sha512 } from '@noble/hashes/sha2.js';

const DSI = 'CPaceRistretto255';
/** SHA-512's input block, CPace's `s_in_bytes`. */
const BLOCK = 128;

const ascii = (s: string): Uint8Array => new TextEncoder().encode(s);

function concat(parts: readonly Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const p of parts) {
    out.set(p, at);
    at += p.length;
  }
  return out;
}

/** `lv(x)`: the length of `x` as unsigned LEB128, then `x`. */
function lv(x: Uint8Array): Uint8Array {
  const head: number[] = [];
  let n = x.length;
  do {
    const low = n % 128;
    n = Math.floor(n / 128);
    head.push(n > 0 ? low | 0x80 : low);
  } while (n > 0);
  return concat([Uint8Array.from(head), x]);
}

const lvCat = (parts: readonly Uint8Array[]): Uint8Array => concat(parts.map(lv));

export const b64 = (b: Uint8Array): string => Buffer.from(b).toString('base64url');
export const unb64 = (s: unknown): Uint8Array => new Uint8Array(Buffer.from(String(s), 'base64url'));

/** The generator string `lv_cat(DSI, PRS, zero padding, CI, sid)`. */
export function generatorString(code: string, origin: string, port: number, ne: Uint8Array, ng: Uint8Array): Uint8Array {
  const ci = lvCat([ascii('galamay pairing v3'), ascii('extension'), ascii(origin), ascii('engine'), Uint8Array.from([port >> 8, port & 0xff])]);
  const prs = ascii(code);
  const dsi = ascii(DSI);
  const zpad = Math.max(0, BLOCK - lv(prs).length - lv(dsi).length - 1);
  return lvCat([dsi, prs, new Uint8Array(zpad), ci, concat([ne, ng])]);
}

/**
 * A session proof: HMAC-SHA-256 with the link key over the label, a zero
 * byte, the port (2 bytes, big-endian) and both nonces.
 */
export function sessionProof(key: Uint8Array, label: 'galamay link engine v2' | 'galamay link extension v2', port: number, ne: Uint8Array, ng: Uint8Array): Uint8Array {
  return hmac(sha256, key, concat([ascii(label), Uint8Array.from([0, port >> 8, port & 0xff]), ne, ng]));
}

/** What the extension keeps after the engine's share: its tag, the engine's expected tag and the link key. */
export interface PairKeys {
  ta: Uint8Array;
  tb: Uint8Array;
  linkKey: Uint8Array;
}

/** The extension's side of one exchange. */
export class ExtensionParty {
  readonly share: Uint8Array;
  private readonly y: bigint;
  private readonly sid: Uint8Array;

  /** `seed` is 64 random bytes; given only for the worked values. */
  constructor(code: string, origin: string, port: number, ne: Uint8Array, ng: Uint8Array, seed?: Uint8Array) {
    const g = ristretto255_hasher.deriveToCurve?.(sha512(generatorString(code, origin, port, ne, ng)));
    if (!g) throw new Error('ristretto255 element derivation is missing');
    const y = ristretto255.Point.Fn.create(bytesToNumberLE(seed ?? crypto.getRandomValues(new Uint8Array(64))));
    if (y === 0n) throw new Error('a zero scalar');
    this.y = y;
    this.sid = concat([ne, ng]);
    this.share = g.multiply(y).toBytes();
  }

  /** The keys from the engine's share; throws on a share that must be refused. */
  finish(peer: Uint8Array): PairKeys {
    if (Buffer.from(peer).equals(Buffer.from(this.share))) throw new Error('the engine sent our own share back');
    const point = ristretto255.Point.fromBytes(peer);
    if (point.is0()) throw new Error('the engine sent the identity');
    const k = point.multiply(this.y);
    if (k.is0()) throw new Error('the shared point is the identity');
    const a = lvCat([this.share, ascii('extension')]);
    const b = lvCat([peer, ascii('engine')]);
    const transcript = concat([a, b]);
    const isk = sha512(concat([lvCat([ascii(`${DSI}_ISK`), this.sid, k.toBytes()]), transcript]));
    const macKey = sha512(concat([ascii('CPaceMac'), this.sid, isk]));
    return {
      ta: hmac(sha512, macKey, a),
      tb: hmac(sha512, macKey, b),
      linkKey: sha512(lvCat([ascii('galamay link key v3'), isk, transcript])).slice(0, 32),
    };
  }
}

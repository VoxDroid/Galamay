/**
 * Keys and proofs against the worked values the protocol crate publishes in
 * crates/galamay-protocol/fixtures/link/vectors.json: every key, every proof
 * and the two wrong proofs.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  LABELS,
  codeKey,
  decodeB64,
  encodeB64,
  fromHex,
  linkKey,
  proof,
  randomNonce,
  sameBytes,
  toHex,
  verifyProof,
  type Bytes,
} from '../../src/shared/auth.ts';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..');

interface Vectors {
  port: number;
  token: string;
  code: string;
  link_key_hex: string;
  code_key_hex: string;
  pairing: { extension_nonce: string; engine_nonce: string; extension_proof: string; engine_proof: string };
  session: { extension_nonce: string; engine_nonce: string; engine_proof: string; extension_proof: string };
  wrong: { session_engine_proof_on_port_47616: string; session_extension_proof_with_code_key: string };
}

const V = JSON.parse(readFileSync(path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'link', 'vectors.json'), 'utf8')) as Vectors;

const b = (s: string): Bytes => {
  const out = decodeB64(s);
  if (!out) throw new Error(`not a 32-byte value: ${s}`);
  return out;
};

describe('link vectors (crates/galamay-protocol/fixtures/link/vectors.json)', () => {
  it('derives the link key from the token and the code key from the code', async () => {
    expect(toHex(await linkKey(V.token))).toBe(V.link_key_hex);
    expect(toHex(await codeKey(V.code))).toBe(V.code_key_hex);
  });

  it('reproduces both pairing proofs', async () => {
    const c = await codeKey(V.code);
    const ne = b(V.pairing.extension_nonce);
    const ng = b(V.pairing.engine_nonce);
    expect(encodeB64(await proof(c, LABELS.pairExtension, V.port, ne, ng))).toBe(V.pairing.extension_proof);
    expect(encodeB64(await proof(c, LABELS.pairEngine, V.port, ne, ng))).toBe(V.pairing.engine_proof);
    expect(await verifyProof(c, LABELS.pairEngine, V.port, ne, ng, V.pairing.engine_proof)).toBe(true);
    // A proof for one direction is not valid in the other.
    expect(await verifyProof(c, LABELS.pairEngine, V.port, ne, ng, V.pairing.extension_proof)).toBe(false);
  });

  it('reproduces both session proofs', async () => {
    const k = await linkKey(V.token);
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    expect(encodeB64(await proof(k, LABELS.linkEngine, V.port, ne, ng))).toBe(V.session.engine_proof);
    expect(encodeB64(await proof(k, LABELS.linkExtension, V.port, ne, ng))).toBe(V.session.extension_proof);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.session.engine_proof)).toBe(true);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.session.extension_proof)).toBe(false);
    // The nonces in their places: swapped, the proof is wrong.
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ng, ne, V.session.engine_proof)).toBe(false);
  });

  it('reproduces the wrong proofs and refuses them', async () => {
    const k = await linkKey(V.token);
    const c = await codeKey(V.code);
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    const otherPort = await proof(k, LABELS.linkEngine, 47616, ne, ng);
    expect(encodeB64(otherPort)).toBe(V.wrong.session_engine_proof_on_port_47616);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.wrong.session_engine_proof_on_port_47616)).toBe(false);
    const withCode = await proof(c, LABELS.linkExtension, V.port, ne, ng);
    expect(encodeB64(withCode)).toBe(V.wrong.session_extension_proof_with_code_key);
    expect(await verifyProof(k, LABELS.linkExtension, V.port, ne, ng, V.wrong.session_extension_proof_with_code_key)).toBe(false);
  });

  it('agrees with the wire fixtures that carry the same values', () => {
    const wire = (name: string): Record<string, unknown> =>
      JSON.parse(readFileSync(path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'wire', `${name}.json`), 'utf8')) as Record<string, unknown>;
    expect(wire('hello')['nonce']).toBe(V.session.extension_nonce);
    expect(wire('challenge')['proof']).toBe(V.session.engine_proof);
    expect(wire('prove')['proof']).toBe(V.session.extension_proof);
    expect(wire('pair_proof')['proof']).toBe(V.pairing.extension_proof);
    expect(wire('paired')['proof']).toBe(V.pairing.engine_proof);
  });
});

describe('base64url and hex', () => {
  it('round-trips 32 bytes and has one spelling for each value', () => {
    for (let seed = 0; seed < 256; seed++) {
      const bytes = new Uint8Array(32).map((_, i) => (seed * 31 + i * 7) & 0xff);
      const text = encodeB64(bytes);
      expect(text).toHaveLength(43);
      expect(decodeB64(text)).toEqual(bytes);
      expect(fromHex(toHex(bytes))).toEqual(bytes);
      expect(fromHex(toHex(bytes).toUpperCase())).toEqual(bytes);
    }
    const zero = 'A'.repeat(43);
    expect(decodeB64(zero)).toEqual(new Uint8Array(32));
    // A last character with spare bits set is another spelling: refused.
    expect(decodeB64(`${'A'.repeat(42)}B`)).toBeNull();
    for (const bad of ['', 'A', 'A'.repeat(42), 'A'.repeat(44), `${'A'.repeat(42)}=`, `${'A'.repeat(42)}+`, `${'A'.repeat(42)}/`]) {
      expect(decodeB64(bad)).toBeNull();
    }
    expect(fromHex('zz')).toBeNull();
    expect(fromHex('g'.repeat(64))).toBeNull();
  });

  it('compares the whole value', () => {
    const a = randomNonce();
    const c = Uint8Array.from(a);
    expect(sameBytes(a, c)).toBe(true);
    c[31] = (c[31] ?? 0) ^ 1;
    expect(sameBytes(a, c)).toBe(false);
    expect(sameBytes(a, a.subarray(0, 31))).toBe(false);
  });

  it('makes fresh nonces', () => {
    const seen = new Set<string>();
    for (let i = 0; i < 100; i++) seen.add(encodeB64(randomNonce()));
    expect(seen.size).toBe(100);
  });

  it('refuses a proof that is not in the wire form', async () => {
    const k = await linkKey(V.token);
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    for (const bad of ['', 'x', `${V.session.engine_proof}A`, V.session.engine_proof.slice(1)]) {
      expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, bad)).toBe(false);
    }
  });
});

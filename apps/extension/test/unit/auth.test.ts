/**
 * Pairing, keys and proofs against the worked values the protocol crate
 * publishes in crates/galamay-protocol/fixtures/link/vectors.json: the
 * channel identifier, generator, both shares from the fixed scalars, the
 * shared point, ISK, mac_key, both tags, K, the session proofs made with
 * that K, the wrong runs and the shares that must be refused. Also the
 * CPace test vectors of draft-irtf-cfrg-cpace-21 appendix B.3.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  LABELS,
  decodeB64,
  decodeB64Exact,
  decodeTag,
  encodeB64,
  fromHex,
  proof,
  randomNonce,
  sameBytes,
  toHex,
  verifyProof,
  type Bytes,
} from '../../src/shared/auth.ts';
import { CPaceParty, channelId, generatorBytes, generatorString, lvCat, type PairingInputs, type Role } from '../../src/shared/cpace.ts';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..');

interface WrongRun {
  engine_share: string;
  engine_confirm: string;
  extension_confirm_it_expects: string;
}

interface Vectors {
  port: number;
  code: string;
  origin: string;
  pairing: {
    ci_hex: string;
    extension_nonce: string;
    engine_nonce: string;
    extension_scalar_seed_hex: string;
    engine_scalar_seed_hex: string;
    generator_string_hex: string;
    generator_hex: string;
    extension_share: string;
    engine_share: string;
    shared_point_hex: string;
    sid_hex: string;
    isk_hex: string;
    mac_key_hex: string;
    extension_confirm: string;
    engine_confirm: string;
    link_key_hex: string;
  };
  refused_shares: { share: string; why: string }[];
  session: { extension_nonce: string; engine_nonce: string; engine_proof: string; extension_proof: string };
  wrong: {
    engine_on_port_47616: WrongRun;
    engine_with_code_482914: WrongRun;
    session_engine_proof_on_port_47616: string;
  };
}

const V = JSON.parse(readFileSync(path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'link', 'vectors.json'), 'utf8')) as Vectors;

const b = (s: string): Bytes => {
  const out = decodeB64(s);
  if (!out) throw new Error(`not a 32-byte value: ${s}`);
  return out;
};

/** Any number of hex digits as bytes. */
const hex = (s: string): Bytes => {
  if (s.length % 2 !== 0 || !/^[0-9a-f]*$/.test(s)) throw new Error(`not hex: ${s}`);
  const out = new Uint8Array(s.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = Number.parseInt(s.slice(2 * i, 2 * i + 2), 16);
  return out;
};

const P = V.pairing;
const inputs = (over: Partial<PairingInputs> = {}): PairingInputs => ({
  code: V.code,
  origin: V.origin,
  port: V.port,
  ne: b(P.extension_nonce),
  ng: b(P.engine_nonce),
  ...over,
});

function party(role: Role, over: Partial<PairingInputs> = {}): CPaceParty {
  const seed = hex(role === 'extension' ? P.extension_scalar_seed_hex : P.engine_scalar_seed_hex);
  const p = CPaceParty.withSeed(role, inputs(over), seed);
  if (!p) throw new Error('the seed reduced to zero');
  return p;
}

function keys(p: CPaceParty, peer: string): NonNullable<ReturnType<CPaceParty['finish']>> {
  const k = p.finish(peer);
  if (!k) throw new Error('share refused');
  return k;
}

describe('pairing vectors (crates/galamay-protocol/fixtures/link/vectors.json)', () => {
  it('builds the channel identifier, session identifier and generator', () => {
    expect(toHex(channelId(V.origin, V.port))).toBe(P.ci_hex);
    const sid = new Uint8Array([...b(P.extension_nonce), ...b(P.engine_nonce)]);
    expect(toHex(sid)).toBe(P.sid_hex);
    const s = generatorString(new TextEncoder().encode(V.code), hex(P.ci_hex), sid);
    expect(toHex(s)).toBe(P.generator_string_hex);
    expect(toHex(generatorBytes(new TextEncoder().encode(V.code), hex(P.ci_hex), sid))).toBe(P.generator_hex);
  });

  it('makes both shares from the fixed scalars', () => {
    expect(party('extension').share).toBe(P.extension_share);
    expect(party('engine').share).toBe(P.engine_share);
  });

  it('agrees on the shared point, ISK, mac_key, both tags and K from either side', () => {
    const a = keys(party('extension'), P.engine_share);
    const g = keys(party('engine'), P.extension_share);
    for (const k of [a, g]) {
      expect(toHex(k.shared)).toBe(P.shared_point_hex);
      expect(toHex(k.isk)).toBe(P.isk_hex);
      expect(toHex(k.macKey)).toBe(P.mac_key_hex);
      expect(encodeB64(k.ta)).toBe(P.extension_confirm);
      expect(encodeB64(k.tb)).toBe(P.engine_confirm);
      expect(toHex(k.linkKey)).toBe(P.link_key_hex);
    }
    expect(a.ownTag).toBe(P.extension_confirm);
    expect(g.ownTag).toBe(P.engine_confirm);
    expect(a.checkPeerTag(P.engine_confirm)).toBe(true);
    expect(g.checkPeerTag(P.extension_confirm)).toBe(true);
    // A tag sent back to its maker is not accepted.
    expect(a.checkPeerTag(P.extension_confirm)).toBe(false);
    expect(g.checkPeerTag(P.engine_confirm)).toBe(false);
  });

  it('refuses tags that are not in the wire form, or differ in one bit', () => {
    const a = keys(party('extension'), P.engine_share);
    const flipped = decodeTag(P.engine_confirm);
    if (!flipped) throw new Error('vector tag does not decode');
    flipped[63] = (flipped[63] ?? 0) ^ 1;
    for (const bad of ['', 'x', P.engine_confirm.slice(1), `${P.engine_confirm}A`, `${P.engine_confirm.slice(0, 85)}B`, encodeB64(flipped)]) {
      expect(a.checkPeerTag(bad)).toBe(false);
    }
  });

  it('reproduces the wrong runs: another port and another code', () => {
    const runs: [WrongRun, Partial<PairingInputs>][] = [
      [V.wrong.engine_on_port_47616, { port: 47616 }],
      [V.wrong.engine_with_code_482914, { code: '482914' }],
    ];
    for (const [w, over] of runs) {
      // The engine side of that run, from the same fixed scalar.
      const wrongEngine = party('engine', over);
      expect(wrongEngine.share).toBe(w.engine_share);
      const g = keys(wrongEngine, P.extension_share);
      expect(encodeB64(g.tb)).toBe(w.engine_confirm);
      expect(encodeB64(g.ta)).toBe(w.extension_confirm_it_expects);
      // The extension refuses that engine's tag, and its own tag is not the one that engine expects.
      const a = keys(party('extension'), w.engine_share);
      expect(a.checkPeerTag(w.engine_confirm)).toBe(false);
      expect(a.ownTag).not.toBe(w.extension_confirm_it_expects);
      expect(g.checkPeerTag(a.ownTag)).toBe(false);
    }
  });

  it('refuses the five shares that must be refused', () => {
    expect(V.refused_shares).toHaveLength(5);
    const engine = party('engine');
    for (const r of V.refused_shares) {
      expect(engine.finish(r.share), r.why).toBeNull();
    }
    // The same shares, the engine's own excepted, sent to the extension.
    const ext = party('extension');
    for (const r of V.refused_shares.slice(0, 4)) expect(ext.finish(r.share), r.why).toBeNull();
    // And the extension's own share sent back to it.
    expect(ext.finish(P.extension_share)).toBeNull();
    // Not in the wire form at all.
    for (const bad of ['', P.engine_share.slice(1), `${P.engine_share}A`, `${P.engine_share.slice(0, 42)}=`]) {
      expect(ext.finish(bad)).toBeNull();
    }
  });

  it('draws a fresh scalar for every exchange, never zero', () => {
    const shares = new Set<string>();
    for (let i = 0; i < 20; i++) shares.add(CPaceParty.start('extension', inputs()).share);
    expect(shares.size).toBe(20);
    expect(CPaceParty.withSeed('extension', inputs(), new Uint8Array(64))).toBeNull();
    // The group order itself reduces to zero.
    const order = hex(`edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010${'00'.repeat(32)}`);
    expect(CPaceParty.withSeed('extension', inputs(), order)).toBeNull();
    expect(() => CPaceParty.withSeed('extension', inputs({ code: '12345' }), new Uint8Array(64).fill(1))).toThrow();
  });

  it('gives different keys for another origin, and fresh ones under other nonces', () => {
    const a = keys(party('extension'), P.engine_share);
    const other = party('engine', { origin: 'chrome-extension://other' });
    const g = keys(other, P.extension_share);
    expect(g.checkPeerTag(a.ownTag)).toBe(false);
    const a2 = party('extension', { ng: randomNonce() });
    const g2 = party('engine', { ng: inputs().ng });
    expect(a2.share).not.toBe(P.extension_share);
    expect(keys(g2, a2.share).checkPeerTag(a.ownTag)).toBe(false);
  });
});

describe('CPace draft-irtf-cfrg-cpace-21, appendix B.3 (ristretto255, SHA-512)', () => {
  const PRS = new TextEncoder().encode('Password');
  const CI = hex('0b415f696e69746961746f720b425f726573706f6e646572');
  const SID = hex('7e4b4791d6a8ef019b936c79fb7f2c57');
  /** A 32-byte little-endian scalar of the draft as a 64-byte seed: the high half zero. */
  const seed32 = (s: string): Bytes => new Uint8Array([...hex(s), ...new Uint8Array(32)]);
  const make = (role: Role, scalar: string): CPaceParty => {
    const p = CPaceParty.fromParts(role, PRS, CI, SID, new TextEncoder().encode('ADa'), new TextEncoder().encode('ADb'), seed32(scalar));
    if (!p) throw new Error('zero scalar');
    return p;
  };

  it('has the generator string, generator, shares, K and ISK of the draft', () => {
    const s = generatorString(PRS, CI, SID);
    expect(s).toHaveLength(170);
    expect(toHex(generatorBytes(PRS, CI, SID))).toBe('222b6b195fe84b1652badb6f6a3ae3d24341e7306967f0b8115b40d5698c7e56');
    const a = make('extension', 'da3d23700a9e5699258aef94dc060dfda5ebb61f02a5ea77fad53f4ff0976d08');
    const g = make('engine', 'd2316b454718c35362d83d69df6320f38578ed5984651435e2949762d900b80d');
    expect(toHex(b(a.share))).toBe('d6bac480f2c386c394efc7c47adb9925dcd2630b64f240c50f8d0eec482b9157');
    expect(toHex(b(g.share))).toBe('3ea7e0b19560d7c0b0f5734f63b955286dfa8232b5ebe63324e2d9e7433f7258');
    const ka = keys(a, g.share);
    const kg = keys(g, a.share);
    expect(toHex(ka.shared)).toBe('80b69a8a76457ab6a4d7f887a4bf6b55a2f80ac19c333f917a05fc9887c8b40f');
    expect(toHex(kg.shared)).toBe(toHex(ka.shared));
    expect(toHex(ka.isk)).toBe(
      'b69effbf61b51d56401c0f65601abe428de8206feaaf0e32198896dcae7b35cd2b38950a39dfd5d4a79164614c2984f7daa460b588c1e80c3fa2068af7900447',
    );
  });

  it('refuses the invalid point and the identity of B.3.11', () => {
    const a = make('extension', 'da3d23700a9e5699258aef94dc060dfda5ebb61f02a5ea77fad53f4ff0976d08');
    expect(a.finish(encodeB64(hex('2b3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c')))).toBeNull();
    expect(a.finish(encodeB64(new Uint8Array(32)))).toBeNull();
  });

  it('uses LEB128 lengths', () => {
    expect([...lvCat([new Uint8Array([97, 98])])]).toEqual([2, 97, 98]);
    const out = lvCat([new Uint8Array(200).fill(7)]);
    expect([...out.subarray(0, 2)]).toEqual([0xc8, 0x01]);
    expect(out).toHaveLength(202);
    expect([...lvCat([new Uint8Array(0)])]).toEqual([0]);
    // The six-digit code leaves 102 zero bytes of padding.
    expect(generatorString(new TextEncoder().encode('123456'), new Uint8Array(0), new Uint8Array(0))).toHaveLength(18 + 7 + 1 + 102 + 1 + 1);
  });
});

describe('session vectors', () => {
  it('reproduces both session proofs with the K from pairing', async () => {
    const k = fromHex(P.link_key_hex);
    if (!k) throw new Error('bad key');
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    expect(encodeB64(await proof(k, LABELS.linkEngine, V.port, ne, ng))).toBe(V.session.engine_proof);
    expect(encodeB64(await proof(k, LABELS.linkExtension, V.port, ne, ng))).toBe(V.session.extension_proof);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.session.engine_proof)).toBe(true);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.session.extension_proof)).toBe(false);
    // The nonces in their places: swapped, the proof is wrong.
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ng, ne, V.session.engine_proof)).toBe(false);
  });

  it('reproduces the proof made for another port and refuses it', async () => {
    const k = fromHex(P.link_key_hex);
    if (!k) throw new Error('bad key');
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    expect(encodeB64(await proof(k, LABELS.linkEngine, 47616, ne, ng))).toBe(V.wrong.session_engine_proof_on_port_47616);
    expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, V.wrong.session_engine_proof_on_port_47616)).toBe(false);
  });

  it('agrees with the wire fixtures that carry the same values', () => {
    const wire = (name: string): Record<string, unknown> =>
      JSON.parse(readFileSync(path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'wire', `${name}.json`), 'utf8')) as Record<string, unknown>;
    expect(wire('hello')['nonce']).toBe(V.session.extension_nonce);
    expect(wire('challenge')['proof']).toBe(V.session.engine_proof);
    expect(wire('prove')['proof']).toBe(V.session.extension_proof);
    expect(wire('pair')['nonce']).toBe(P.extension_nonce);
    expect(wire('pair_challenge')['nonce']).toBe(P.engine_nonce);
    expect(wire('pair_share')['share']).toBe(P.extension_share);
    expect(wire('pair_reply')['share']).toBe(P.engine_share);
    expect(wire('pair_confirm')['confirm']).toBe(P.extension_confirm);
    expect(wire('paired')['confirm']).toBe(P.engine_confirm);
    expect(wire('paired')).not.toHaveProperty('token');
  });
});

describe('base64url and hex', () => {
  it('round-trips 32 and 64 bytes and has one spelling for each value', () => {
    for (let seed = 0; seed < 256; seed++) {
      const bytes = new Uint8Array(32).map((_, i) => (seed * 31 + i * 7) & 0xff);
      const text = encodeB64(bytes);
      expect(text).toHaveLength(43);
      expect(decodeB64(text)).toEqual(bytes);
      expect(fromHex(toHex(bytes))).toEqual(bytes);
      expect(fromHex(toHex(bytes).toUpperCase())).toEqual(bytes);
      const wide = new Uint8Array(64).map((_, i) => (seed * 13 + i * 3) & 0xff);
      const w = encodeB64(wide);
      expect(w).toHaveLength(86);
      expect(decodeTag(w)).toEqual(wide);
    }
    const zero = 'A'.repeat(43);
    expect(decodeB64(zero)).toEqual(new Uint8Array(32));
    // A last character with spare bits set is another spelling: refused.
    expect(decodeB64(`${'A'.repeat(42)}B`)).toBeNull();
    expect(decodeTag(`${'A'.repeat(85)}B`)).toBeNull();
    expect(decodeB64Exact('A', 0)).toBeNull();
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
    const k = fromHex(P.link_key_hex);
    if (!k) throw new Error('bad key');
    const ne = b(V.session.extension_nonce);
    const ng = b(V.session.engine_nonce);
    for (const bad of ['', 'x', `${V.session.engine_proof}A`, V.session.engine_proof.slice(1)]) {
      expect(await verifyProof(k, LABELS.linkEngine, V.port, ne, ng, bad)).toBe(false);
    }
  });
});

// The test extension's pairing exchange against the protocol's worked
// values, so the real-window suite pairs exactly as the extension does.

import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { ExtensionParty, b64, generatorString, sessionProof, unb64 } from '../e2e/cpace.ts';

interface Vectors {
  code: string;
  origin: string;
  port: number;
  pairing: Record<string, string>;
  session: Record<string, string>;
  wrong: { engine_with_code_482914: Record<string, string> };
}

const VECTORS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../../crates/galamay-protocol/fixtures/link/vectors.json');
const v = JSON.parse(readFileSync(VECTORS, 'utf8')) as Vectors;
const hex = (s: string | undefined): Uint8Array => new Uint8Array(Buffer.from(s ?? '', 'hex'));
const p = (k: string): string => v.pairing[k] ?? '';

describe('the test extension pairs as the protocol says', () => {
  const ne = unb64(p('extension_nonce'));
  const ng = unb64(p('engine_nonce'));
  const party = (code = v.code): ExtensionParty => new ExtensionParty(code, v.origin, v.port, ne, ng, hex(p('extension_scalar_seed_hex')));

  it('makes the same generator string and share', () => {
    expect(Buffer.from(generatorString(v.code, v.origin, v.port, ne, ng)).toString('hex')).toBe(p('generator_string_hex'));
    expect(b64(party().share)).toBe(p('extension_share'));
  });

  it('makes the same tags and link key', () => {
    const keys = party().finish(unb64(p('engine_share')));
    expect(b64(keys.ta)).toBe(p('extension_confirm'));
    expect(b64(keys.tb)).toBe(p('engine_confirm'));
    expect(Buffer.from(keys.linkKey).toString('hex')).toBe(p('link_key_hex'));
  });

  it('does not match an engine with another code', () => {
    const wrong = v.wrong.engine_with_code_482914;
    const keys = party().finish(unb64(wrong['engine_share']));
    expect(b64(keys.tb)).not.toBe(wrong['engine_confirm']);
  });

  it('refuses the identity and its own share', () => {
    expect(() => party().finish(new Uint8Array(32))).toThrow();
    expect(() => party().finish(unb64(p('extension_share')))).toThrow();
  });

  it('makes the same session proofs', () => {
    const key = hex(p('link_key_hex'));
    const sne = unb64(v.session['extension_nonce']);
    const sng = unb64(v.session['engine_nonce']);
    expect(b64(sessionProof(key, 'galamay link engine v2', v.port, sne, sng))).toBe(v.session['engine_proof']);
    expect(b64(sessionProof(key, 'galamay link extension v2', v.port, sne, sng))).toBe(v.session['extension_proof']);
  });
});

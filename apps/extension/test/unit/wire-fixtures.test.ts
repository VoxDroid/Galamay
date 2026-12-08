/**
 * Validates every example message the protocol crate publishes in
 * crates/galamay-protocol/fixtures/wire/*.json against the extension's
 * validator. A file holds one message or an array of messages.
 *
 * Until the folder exists and has files, the test is skipped with a notice.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { validateWireMessage } from '../../src/shared/validate.ts';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..');
const DIR = path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'wire');

const files = existsSync(DIR) ? readdirSync(DIR).filter((f) => f.endsWith('.json')).sort() : [];

if (files.length === 0) {
  console.warn(`[wire fixtures] skipped: no *.json files in ${path.relative(REPO, DIR)} yet`);
}

describe('wire fixtures from crates/galamay-protocol', () => {
  if (files.length === 0) it.skip('no fixture files yet (crates/galamay-protocol/fixtures/wire is empty or missing)', () => undefined);
  for (const file of files) {
    it(`${file} is valid`, () => {
      const value: unknown = JSON.parse(readFileSync(path.join(DIR, file), 'utf8'));
      const messages = Array.isArray(value) ? (value as unknown[]) : [value];
      expect(messages.length).toBeGreaterThan(0);
      messages.forEach((m, i) => {
        const r = validateWireMessage(m);
        expect(r.ok, `${file}[${i}]: ${r.ok ? '' : r.error}`).toBe(true);
      });
    });
  }
});

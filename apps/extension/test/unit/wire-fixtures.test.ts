/**
 * Validates every example message the protocol crate publishes in
 * crates/galamay-protocol/fixtures/wire/*.json against the extension's
 * validator. A file holds one message or an array of messages.
 *
 * The folder must exist and hold the fixtures; an empty one fails.
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { validateWireMessage } from '../../src/shared/validate.ts';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..', '..', '..');
const DIR = path.join(REPO, 'crates', 'galamay-protocol', 'fixtures', 'wire');

const files = existsSync(DIR) ? readdirSync(DIR).filter((f) => f.endsWith('.json')).sort() : [];

describe('wire fixtures from crates/galamay-protocol', () => {
  it('finds the fixtures, version 2 ones included', () => {
    expect(files).toContain('approval.parts.json');
    expect(files).toContain('undo_report.more_failed.json');
    expect(files).toContain('assistant_done.oversize.json');
    expect(files).toContain('challenge.json');
  });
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

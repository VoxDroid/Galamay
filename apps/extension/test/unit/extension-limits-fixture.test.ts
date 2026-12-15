/**
 * The receiver limits for what the extension sends, read from the protocol
 * crate's own copy (crates/galamay-protocol/fixtures/limits/extension_messages.json)
 * and never copied here: every edge, and one past it, is accepted or refused
 * by the extension's own validator for these messages as the fixture says, so
 * the two sides hold the same limits.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { validateExtensionMessage } from '../../src/shared/validate.ts';

type Key = string | number;
type Edit =
  | { at: Key[]; value: unknown }
  | { at: Key[]; remove: true }
  | { at: Key[]; fill: string; chars: number }
  | { at: Key[]; copies: number };

interface Case {
  name: string;
  base: string;
  edits: Edit[];
  valid: boolean;
  cause?: string | null;
}

const FIXTURES = path.resolve(import.meta.dirname, '..', '..', '..', '..', 'crates', 'galamay-protocol', 'fixtures');
const table = JSON.parse(readFileSync(path.join(FIXTURES, 'limits', 'extension_messages.json'), 'utf8')) as { cases: Case[] };

const base = (name: string): Record<string, unknown> =>
  JSON.parse(readFileSync(path.join(FIXTURES, 'wire', `${name}.json`), 'utf8')) as Record<string, unknown>;

/** Characters as section 3 counts them: Unicode scalar values. */
const count = (s: string): number => Array.from(s).length;

/** Applies one edit, as the fixture's "about" describes. */
function apply(root: Record<string, unknown>, edit: Edit): void {
  const keys = edit.at;
  let parent: Record<Key, unknown> = root;
  for (const k of keys.slice(0, -1)) {
    const next = parent[k];
    if (typeof next !== 'object' || next === null) throw new Error(`no ${String(k)} in ${JSON.stringify(keys)}`);
    parent = next as Record<Key, unknown>;
  }
  const last = keys.at(-1);
  if (last === undefined) throw new Error('an edit needs a place');
  if ('value' in edit) {
    parent[last] = structuredClone(edit.value);
  } else if ('remove' in edit) {
    if (Array.isArray(parent)) throw new Error('remove works on object keys');
    delete parent[last];
  } else if ('fill' in edit) {
    const now = parent[last];
    if (typeof now !== 'string') throw new Error(`fill needs a string at ${JSON.stringify(keys)}`);
    const missing = edit.chars - count(now);
    if (missing < 0) throw new Error(`the string at ${JSON.stringify(keys)} is already longer than ${edit.chars}`);
    parent[last] = now + edit.fill.repeat(missing);
  } else {
    const list = parent[last];
    if (!Array.isArray(list) || list.length === 0) throw new Error(`copies needs a non-empty array at ${JSON.stringify(keys)}`);
    parent[last] = Array.from({ length: edit.copies }, () => structuredClone(list[0] as unknown));
  }
}

function build(c: Case): Record<string, unknown> {
  const m = base(c.base);
  for (const e of c.edits) apply(m, e);
  return m;
}

describe('the shared limits for the extension\'s own messages', () => {
  it('has cases at each edge and past it', () => {
    expect(table.cases.length).toBeGreaterThan(20);
    expect(table.cases.some((c) => c.valid)).toBe(true);
    expect(table.cases.some((c) => !c.valid)).toBe(true);
  });

  it.each(table.cases.map((c) => [c.name, c] as const))('%s', (_name, c) => {
    const r = validateExtensionMessage(build(c));
    expect(r.ok, r.ok ? 'accepted' : r.error).toBe(c.valid);
  });
});

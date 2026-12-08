// Checks over the source itself: the strict content security policy forbids
// inline style attributes, and untrusted text must never reach an HTML sink.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const SRC = path.resolve(import.meta.dirname, '..', '..', 'src');

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((d) => {
    const p = path.join(dir, d.name);
    if (d.isDirectory()) return d.name === 'generated' ? [] : files(p);
    return /\.(svelte|ts)$/.test(d.name) ? [p] : [];
  });
}

describe('source', () => {
  const all = files(SRC).map((f) => ({ f: path.relative(SRC, f), text: readFileSync(f, 'utf8') }));

  it('finds the source', () => {
    expect(all.length).toBeGreaterThan(20);
  });

  it('has no inline style attributes, which the content security policy would block', () => {
    for (const { f, text } of all) {
      if (f.endsWith('.svelte')) expect(text, f).not.toMatch(/\sstyle\s*=\s*["{]/);
    }
  });

  it('never writes HTML from strings', () => {
    for (const { f, text } of all) {
      expect(text, f).not.toMatch(/\{@html|innerHTML|outerHTML|insertAdjacentHTML|document\.write/);
    }
  });
});

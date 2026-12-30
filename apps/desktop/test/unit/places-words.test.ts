// Every sentence for people that names a place in Settings names a row that
// is there: the texts of the window, and the engine's (i18n/engine.json).
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { collect, engineSentences, REPO } from '../../../../i18n/scripts/collect.ts';
import { SETTINGS_PLACES } from '../../src/lib/places.ts';

/** Menus of others that Galamay's texts speak of, and the list of the keys, which only counts places up. */
const THEIRS = ['System Settings, ', 'On github.com, open Settings, ', 'Tools, Settings, '];

/** The places a text names after "Settings, " that Settings has no row for. */
function wrong(text: string, rows: readonly string[]): string[] {
  const own = THEIRS.reduce((t, theirs) => t.replaceAll(theirs, ''), text);
  return [...own.matchAll(/\bSettings, (?:under |then )?(?=[A-Z])/g)]
    .map((m) => own.slice(m.index + m[0].length))
    .filter((rest) => !rows.some((r) => rest.startsWith(r) && !/^\w/.test(rest.slice(r.length))))
    .map((rest) => rest.slice(0, 30));
}

describe('A sentence that names a place in Settings', () => {
  const rows = SETTINGS_PLACES.map((p) => p.label);

  it('has six rows to name', () => {
    expect(rows).toEqual(['General', 'Browser', 'Permissions', 'Advanced', 'Help', 'About']);
  });

  it('is caught when the place is not a row', () => {
    expect(wrong('Change it under Settings, Commands.', rows)).toEqual(['Commands.']);
    expect(wrong('Open Settings, then Pairing, and start.', rows)).toEqual(['Pairing, and start.']);
    expect(wrong('In Settings, under Window and startup.', rows)).toEqual(['Window and startup.']);
    expect(wrong('Settings, Generals', rows)).toEqual(['Generals']);
    expect(wrong('Settings, General. Settings, under Advanced; System Settings, under Privacy.', rows)).toEqual([]);
  });

  // Reading every source file of both apps takes a while on a busy computer.
  it('names a row in every text of the window and of the engine', { timeout: 300_000 }, () => {
    const texts = [
      ...collect(path.resolve(REPO)).sources.filter((s) => s.apps.includes('desktop')).flatMap((s) => [s.key, s.one ?? '']),
      ...engineSentences().flatMap((e) => [e.key, e.one ?? '']),
    ];
    expect(texts.length).toBeGreaterThan(1000);
    expect(texts.flatMap((t) => wrong(t, rows))).toEqual([]);
  });
});

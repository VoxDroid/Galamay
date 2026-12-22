import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { engineSentences } from '../scripts/collect.ts';
import { literalsOf, missing, rustLiterals } from '../scripts/engine-check.ts';
import { say, setLanguage, type Catalog } from '../src/tr.ts';

const list = engineSentences();
const hasPlaces = (key: string): boolean => /\{\w+\}/.test(key);

/**
 * Sentences that another pattern may take, or leave in English, when filled
 * with sample values. Each needs a reason.
 */
const CLASHES: readonly string[] = [];

/** A plain value for each place: no words of any sentence in it. */
const filled = (text: string): string => text.replace(/\{(\w+)\}/g, (_, name: string) => (name === 'n' ? '7' : `zq_${name}`));

describe('engine.json', () => {
  it('holds only sentences the source still has', () => {
    expect(missing(list, rustLiterals())).toEqual([]);
  }, 60_000);

  it('would notice a sentence whose words changed', () => {
    const literals = literalsOf('fn f() { format!("Read {path} from line {line}"); concat!("Stop the ", "watch"); }\n#[cfg(test)]\nmod tests { const X: &str = "Only in a test"; }');
    expect(missing([{ key: 'Read {path} from line {line}' }, { key: 'Stop the watch' }], literals)).toEqual([]);
    expect(missing([{ key: 'Read {path} from byte {offset}' }, { key: 'Only in a test' }], literals).map((m) => m.part)).toEqual([' from byte ', 'Only in a test']);
  });

  it('is sorted by key, with no key twice', () => {
    const keys = list.map((e) => e.key);
    expect(keys).toEqual([...new Set(keys)].sort());
  });

  it('gives one and key the same places, and {n} to both', () => {
    const places = (text: string): string[] => [...new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? ''))].sort();
    for (const e of list) {
      if (e.one === undefined) continue;
      expect([e.key, places(e.one)]).toEqual([e.key, places(e.key)]);
      expect(places(e.key)).toContain('n');
    }
  });

  it('has no sentence with so little fixed text that it fits anything', () => {
    const thin = list.filter((e) => hasPlaces(e.key) && (e.key.replace(/\{\w+\}/g, '').match(/\p{L}/gu)?.length ?? 0) < 4);
    expect(thin.map((e) => e.key)).toEqual([]);
  });
});

describe('each sentence with places', () => {
  beforeAll(() => {
    const texts: Catalog = Object.fromEntries(list.map((e) => [e.key, e.one === undefined ? `DE ${e.key}` : [`DE ${e.one}`, `DE ${e.key}`]]));
    setLanguage('de', texts, list.map((e) => e.key).filter(hasPlaces));
  });
  afterAll(() => setLanguage('en', {}));

  it('gets its own translation, not that of another one', () => {
    const taken = list
      .filter((e) => hasPlaces(e.key) && !CLASHES.includes(e.key))
      .map((e) => ({ key: e.key, got: say(filled(e.key)), want: `DE ${filled(e.key)}` }))
      .filter((r) => r.got !== r.want);
    expect(taken).toEqual([]);
  }, 60_000);
});

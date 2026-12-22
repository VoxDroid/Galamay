import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { items } from '../scripts/catalogs.ts';
import { engineSentences } from '../scripts/collect.ts';
import { literalsOf, missing, rustLiterals } from '../scripts/engine-check.ts';
import { say, sayFirstLine, setLanguage, type Catalog } from '../src/tr.ts';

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

describe('a name an AI or a page chose', () => {
  // A file can be named like a part of a sentence. It may keep the whole sentence in English, never turn it into another one.
  const NAMES = ['C:/a/x to C:/b/y.txt', 'C:/a/x. It can be undone', 'C:/a/Nothing was run: safe', 'C:/a is outside the folders you granted Galamay', 'C:/a/x: 1 change', 'C:/a/x and 3 more', 'x (read only)', 'it is read only'];
  const NUMBERS = new Set(['n', 'count', 'limit', 'number', 'code', 'seconds', 'size', 'line', 'status']);

  it('never makes a sentence say something else', () => {
    const all = items().items;
    const marked = (text: string): string => `<<${text}>>`;
    setLanguage(
      'de',
      Object.fromEntries(all.map((i) => [i.key, i.one === undefined ? marked(i.text) : [marked(i.one), marked(i.text)]])),
      all.filter((i) => i.marked).flatMap((i) => [...(i.one === undefined ? [] : [[i.one, i.key]]), ...(/\{\w+\}/.test(i.key) ? [i.key] : [])]),
    );
    const other: string[] = [];
    let known = 0;
    for (const i of all) {
      if (!i.marked || !i.where.includes('engine')) continue;
      const places = [...new Set([...i.text.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? ''))].filter((p) => !p.startsWith('inner'));
      if (places.length === 0) continue;
      for (const name of NAMES) {
        const text = i.text.replace(/\{(\w+)\}/g, (_, p: string) => (p.startsWith('inner') ? 'zz' : NUMBERS.has(p) ? '7' : p === places[0] ? name : `qq${String(places.indexOf(p))}`));
        const said = say(text);
        if (said === marked(text)) known += 1;
        else if (said !== text) other.push(`${text} -> ${said}`);
      }
    }
    expect(other).toEqual([]);
    expect(known).toBeGreaterThan(5000);
  }, 60_000);

  it('never lets the end of a name turn a question into another sentence', () => {
    const all = items().items;
    const marked = (text: string): string => `<<${text}>>`;
    const plain = (text: string): string => text.replace(/\{(\w+)\}/g, (_, p: string) => (p === 'n' ? '7' : 'C:/p/x'));
    const tails = [...new Set(all.filter((i) => i.marked).flatMap((i) => /^\{\w+\}([^\n]+)$/.exec(i.text)?.[1] ?? []))].map(plain);
    const asked = all.filter((i) => i.marked && /^(Create|Delete|Move|Copy|Write|Edit|Read|Run|Replace|Restore|Search|Stop|Open|Fetch|Send)\b.*\{\w+\}$/.test(i.text) && i.text.length < 70);
    const other: string[] = [];
    for (const a of asked) {
      for (const tail of tails) {
        const text = plain(a.text) + tail;
        const said = say(text);
        // What the engine itself adds to a request ("... , without Enter") may be translated after it; the request stays whole.
        const added = !tail.endsWith('.') && said === marked(marked(plain(a.text)) + tail);
        if (said !== text && said !== marked(text) && !added) other.push(`${text} -> ${said}`);
      }
    }
    expect(asked.length * tails.length).toBeGreaterThan(5000);
    expect(other).toEqual([]);
  }, 60_000);

  it('is not slowed down by a long text made of the words of a sentence', () => {
    const texts = [' is a image, 1 x 1 pixels of 1 (1', ' to  in : . (1) 1, 1 and ', '1,111', '1', ' ', ': ', 'a: 1 change, ', 'Nothing was run: ', ' Nothing was changed.'];
    for (const head of ['', 'Exit code 1 after 0 s.\nThe last output:\n', 'Edit 3 files: ']) {
      for (const t of texts) {
        const start = performance.now();
        say((head + t.repeat(4000)).slice(0, 4000));
        expect([t, performance.now() - start < 500]).toEqual([t, true]);
      }
    }
  }, 60_000);

  it('leaves the lines a command wrote as they are', () => {
    setLanguage('de', { 'Exit code {code} after {time} s.': 'DE {code} {time}', 'Nothing was changed.': 'NICHTS' }, ['Exit code {code} after {time} s.']);
    expect(sayFirstLine('Exit code 1 after 0 s.\nNothing was changed.')).toBe('DE 1 0\nNothing was changed.');
    expect(sayFirstLine('Nothing was changed.')).toBe('NICHTS');
  });
});

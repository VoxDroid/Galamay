// What happens where a translation is missing or short of something, and
// where a sentence of the engine only looks like one it knows. In doubt the
// English stays: a wrong translation is worse than none.
import { afterEach, describe, expect, it } from 'vitest';
import { en, say, setLanguage, tr, trc, trKey, trMark, trn, trParts, type Catalog } from '../src/tr.ts';

afterEach(() => setLanguage('en', {}));

/** German texts, those with places also as sentences of the engine. */
function german(texts: Catalog, more: readonly string[] = []): void {
  setLanguage('de', texts, [...Object.keys(texts).filter((k) => k.includes('{')), ...more]);
}

describe('a text marked for later', () => {
  it('is translated where it is shown, or stays English', () => {
    const key = trMark('Open {name}');
    expect(trKey(key, { name: 'a' })).toBe('Open a');
    setLanguage('de', { 'Open {name}': '{name} öffnen' });
    expect(trKey(key, { name: 'a' })).toBe('a öffnen');
  });

  it('leaves a place it has no value for', () => {
    expect(en(trMark('{a} and {b}'), { a: 1 })).toBe('1 and {b}');
    expect(en(trMark('{a}'))).toBe('{a}');
    expect(tr('Open {name}', { name: undefined as unknown as string })).toBe('Open {name}');
  });
});

describe('a translation that is short of something', () => {
  it('shows English for a context that is not translated', () => {
    setLanguage('de', {});
    expect(trc('a verb', 'Open {n}', { n: 2 })).toBe('Open 2');
  });

  it('shows English for a plural form that is missing', () => {
    setLanguage('ru', { '{n} files': ['{n} файл'] });
    expect([trn(1, '{n} file', '{n} files'), trn(5, '{n} file', '{n} files')]).toEqual(['1 файл', '5 files']);
  });

  it('does the same for a sentence with something drawn in it', () => {
    const parts = (count: number) => trParts('<b>{n}</b> files', ['b'], undefined, { count, one: '<b>One</b> file' });
    expect(parts(1)).toEqual([
      { slot: 'b', text: 'One' },
      { slot: null, text: ' file' },
    ]);
    expect(parts(3)).toEqual([
      { slot: 'b', text: '3' },
      { slot: null, text: ' files' },
    ]);
    setLanguage('de', { '<b>{n}</b> files': ['<b>{n}</b> Datei', '<b>{n}</b> Dateien'] });
    expect(parts(3)).toEqual([
      { slot: 'b', text: '3' },
      { slot: null, text: ' Dateien' },
    ]);
  });

  it('draws nothing in a place nobody asked to draw', () => {
    expect(trParts('See {path} <i>now</i>', ['path'], { path: 'x' })).toEqual([
      { slot: null, text: 'See ' },
      { slot: 'path', text: '' },
      { slot: null, text: ' <i>now</i>' },
    ]);
    expect(trParts('See {path}', ['path'], { path: 'x' })).toHaveLength(2);
  });
});

describe('a sentence of the engine whose value holds a word of the sentence', () => {
  it('is cut where the count stands', () => {
    german({ 'Copied {from}, {n} files, to {to}': '{n} Dateien von {from} nach {to} kopiert' });
    expect(say('Copied a, b, 3 files, to c')).toBe('3 Dateien von a, b nach c kopiert');
  });
});

describe('a sentence of the engine that is not certain stays English', () => {
  it('when its middle words are missing or share letters with its end', () => {
    german({ 'Copy {a} to {b} in {c}': 'Kopiere {a} nach {b} in {c}', 'A{a} -- {b}- end': 'B{a} {b}' });
    expect(say('Copy x to y in z')).toBe('Kopiere x nach y in z');
    expect(say('Copy x in y')).toBe('Copy x in y');
    expect(say('Ax -- end')).toBe('Ax -- end');
  });

  it('when a count in the middle could also belong to a value', () => {
    german({ 'Keep {a} of {n} in {b}': 'Behalte {a} von {n} in {b}' });
    expect(say('Keep x of 3 in y')).toBe('Behalte x von 3 in y');
    // The last " of " has no count after it, so the one before it is meant.
    expect(say('Keep x of 3 in the middle of y')).toBe('Behalte x von 3 in the middle of y');
  });

  it('when it has no translation, or fewer plural forms than it needs', () => {
    german({ 'Read {n} files in {path}': ['{n} Datei in {path}'], 'Keep {path}': ['{path}', '{path}'] }, ['Drop {path}']);
    expect(say('Drop a.txt')).toBe('Drop a.txt');
    expect(say('Read 5 files in src')).toBe('Read 5 files in src');
    expect(say('Keep a.txt')).toBe('Keep a.txt');
  });

  it('when it is longer than any sentence the engine writes', () => {
    german({ 'Delete {path}': 'Lösche {path}' });
    const long = 'x'.repeat(4000);
    expect(say(`Delete ${long}`)).toBe(`Delete ${long}`);
  });
});

describe('sentences within sentences', () => {
  it('are followed only so deep', () => {
    german({ 'Refused: {inner}': 'Abgelehnt: {inner}' });
    expect(say(`${'Refused: '.repeat(6)}why`)).toBe(`${'Abgelehnt: '.repeat(4)}${'Refused: '.repeat(2)}why`);
  });

  it('are given up after a number of tries, and what is left stays English', () => {
    german({ 'Refused: {inner}': 'Abgelehnt: {inner}', '{inner} Nothing was changed.': '{inner} Nichts wurde geändert.', 'Stop: {inner}': 'Halt: {inner}' });
    const long = `${'Refused: Stop: '.repeat(40)}why${' Nothing was changed.'.repeat(40)}`;
    const got = say(long);
    expect(got).toContain('why');
    expect(got).toContain('Nothing was changed.');
  });
});

it('forgets what it has said once there is very much of it', () => {
  german({ 'Delete {path}': 'Lösche {path}' });
  for (let i = 0; i <= 1001; i += 1) say(`Delete ${String(i)}`);
  expect(say('Delete 0')).toBe('Lösche 0');
});

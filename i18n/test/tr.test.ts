import { afterEach, describe, expect, it } from 'vitest';
import { bestLanguage, LANGUAGES } from '../src/languages.ts';
import { en, language, num, pluralForms, say, setLanguage, tr, trc, trMark, trn, trParts } from '../src/tr.ts';
import { wrong } from '../scripts/rules.ts';

afterEach(() => setLanguage('en', {}));

describe('texts', () => {
  it('are the English ones where there is no translation', () => {
    expect(tr('Open {name}', { name: 'a' })).toBe('Open a');
    expect(trn(1, '{n} file', '{n} files')).toBe('1 file');
    expect(trn(1200, '{n} file', '{n} files')).toBe('1,200 files');
    setLanguage('de', {});
    expect(tr('Open {name}', { name: 'a' })).toBe('Open a');
    expect(language()).toBe('de');
  });

  it('put values in once: a value that looks like a place stays as it is', () => {
    expect(tr('Move {a} to {b}', { a: '{b}', b: 'x' })).toBe('Move {b} to x');
    expect(tr('Keep {unknown}', { a: 1 })).toBe('Keep {unknown}');
  });

  it('take the plural form of the language', () => {
    setLanguage('ru', { '{n} files': ['{n} файл', '{n} файла', '{n} файлов', '{n} файла'] });
    expect([1, 2, 5, 21, 1.5].map((n) => trn(n, '{n} file', '{n} files'))).toEqual(['1 файл', '2 файла', '5 файлов', '21 файл', '1,5 файла']);
    setLanguage('ja', { '{n} files': ['{n}個のファイル'] });
    expect(trn(1, '{n} file', '{n} files')).toBe('1個のファイル');
  });

  it('tell the same English word apart by its context', () => {
    setLanguage('de', { 'a verb|Open': 'Öffnen', Open: 'Offen' });
    expect([trc('a verb', 'Open'), tr('Open'), num(1234.5)]).toEqual(['Öffnen', 'Offen', '1.234,5']);
  });

  it('never read a name of an object as a text', () => {
    setLanguage('de', {});
    expect(tr('constructor')).toBe('constructor');
    expect(say('toString')).toBe('toString');
  });

  it('come in parts, with the places where the translation has them', () => {
    setLanguage('de', { 'Look at <b>{path}</b> for {time}.': 'Für {time}: <b>{path}</b> ansehen.' });
    expect(trParts('Look at <b>{path}</b> for {time}.', ['b', 'time'], { path: 'C:\\x' })).toEqual([
      { slot: null, text: 'Für ' },
      { slot: 'time', text: '' },
      { slot: null, text: ': ' },
      { slot: 'b', text: 'C:\\x' },
      { slot: null, text: ' ansehen.' },
    ]);
  });
});

describe('sentences of the engine', () => {
  const texts = {
    'Delete {path}': 'Lösche {path}',
    'Move {from} to {to}': '{from} nach {to} verschieben',
    'Read {n} files in {path}': ['{n} Datei in {path} lesen', '{n} Dateien in {path} lesen'],
    'Run {command} in the background': '{command} im Hintergrund ausführen',
    'It was refused: {inner}': 'Abgelehnt: {inner}',
    'The folder is gone.': 'Der Ordner ist weg.',
  };
  const use = (): void => setLanguage('de', texts, Object.keys(texts).filter((k) => k.includes('{')));

  it('are known by their fixed words, and values stay as they are', () => {
    use();
    expect(say('Delete C:\\a b\\{x}.txt')).toBe('Lösche C:\\a b\\{x}.txt');
    expect(say('Move a.txt to b.txt')).toBe('a.txt nach b.txt verschieben');
    expect(say('Read 1,200 files in src')).toBe('1.200 Dateien in src lesen');
    expect(say('It was refused: The folder is gone.')).toBe('Abgelehnt: Der Ordner ist weg.');
    expect(say('Something else')).toBe('Something else');
  });

  it('stay English when a value could end in two places', () => {
    use();
    expect(say('Move a to b.txt to c.txt')).toBe('Move a to b.txt to c.txt');
    expect(say('Run x in the background in the background')).toBe('x in the background im Hintergrund ausführen');
  });

  it('are known in the singular, and one inside another is found first', () => {
    const more = { ...texts, '{path} is outside the folders you granted.': '{path} liegt außerhalb der freigegebenen Ordner.', 'Nothing was run: {inner}': 'Nichts lief: {inner}' };
    setLanguage('de', more, [['Read {n} file in {path}', 'Read {n} files in {path}'], ...Object.keys(more).filter((k) => k.includes('{'))]);
    expect(say('Read 1 file in src')).toBe('1 Datei in src lesen');
    expect(say('Nothing was run: C:/x is outside the folders you granted.')).toBe('Nichts lief: C:/x liegt außerhalb der freigegebenen Ordner.');
    expect(say('Nothing was run: no idea why.')).toBe('Nichts lief: no idea why.');
    expect(say('Nothing was run: The folder is gone.')).toBe('Nichts lief: Der Ordner ist weg.');
  });

  it('are untouched in English', () => {
    expect(say('Delete x')).toBe('Delete x');
    expect(en(trMark('Delete {path}'), { path: '{path}' })).toBe('Delete {path}');
  });
});

describe('languages', () => {
  it('are found from what the system wants', () => {
    expect(bestLanguage(['tl-PH', 'en'])).toBe('fil');
    expect(bestLanguage(['pt-PT'])).toBe('pt-BR');
    expect(bestLanguage(['zh-TW', 'ja'])).toBe('ja');
    expect(bestLanguage(['zh-Hans-CN'])).toBe('zh-CN');
    expect(bestLanguage(['sw', 'de-AT'])).toBe('de');
    expect(bestLanguage(['sw'])).toBe(null);
    expect(bestLanguage(['en-GB', 'de'])).toBe('en');
  });

  it('are all known to the number formats', () => {
    for (const l of LANGUAGES) expect(Intl.PluralRules.supportedLocalesOf(l.code), l.code).toHaveLength(1);
  });
});

describe('the rules for a translation', () => {
  it('refuse what loses or adds something', () => {
    expect(wrong('de', 'Open {name}', undefined, 'Öffnen')).toMatch(/places/);
    expect(wrong('de', 'Open <b>it</b>', undefined, 'Öffnen')).toMatch(/marks/);
    expect(wrong('de', 'Open', undefined, 'Öffnen \u{1F600}')).toMatch(/picture/);
    expect(wrong('de', 'Open', undefined, 'Öffnen\u202e')).toMatch(/hidden/);
    expect(wrong('de', 'Open Galamay', undefined, 'Öffnen')).toMatch(/Galamay/);
    expect(wrong('de', '{n} files', '{n} file', '{n} Dateien')).toMatch(/2 plural/);
    expect(wrong('de', '{n} files', '{n} file', ['eine Datei', '{n} Dateien'])).toBe(null);
    expect(wrong('de', 'Open {name}', undefined, '{name} öffnen')).toBe(null);
    expect(pluralForms('ja')).toEqual(['other']);
  });
});

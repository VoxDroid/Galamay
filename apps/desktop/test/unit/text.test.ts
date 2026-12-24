import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import {
  allowAllLabel,
  allowLabel,
  charCount,
  codeGroups,
  countdown,
  cutEnd,
  displayPath,
  displayPathText,
  exactParts,
  folderContentsLine,
  graphemes,
  middleTruncate,
  nativePath,
  nativePathsIn,
  oneLine,
  originText,
  plural,
  proseParts,
  replyTooLargeText,
  serverAddress,
  setPathStyle,
  shownArguments,
  shownPath,
  size,
  splitShortened,
  tagWords,
  toolInfo,
  visiblePath,
  visibleProse,
  when,
} from '../../src/lib/text.ts';
import { HOSTILE, preview } from './helpers.ts';

describe('visiblePath', () => {
  it('shows direction controls as escapes so a name cannot read as another', () => {
    const v = visiblePath(HOSTILE.rtl);
    expect(v).toBe('C:/Users/me/Downloads/invoice\\u{202E}txt.exe');
    expect(v).not.toContain('\u{202E}');
  });

  it('shows every bidirectional control as an escape', () => {
    for (const cp of [0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x2066, 0x2067, 0x2068, 0x2069, 0x200e, 0x200f, 0x061c]) {
      const c = String.fromCodePoint(cp);
      expect(visiblePath(`a${c}b`)).toBe(`a\\u{${cp.toString(16).toUpperCase()}}b`);
    }
  });

  it('shows zero-width characters and the byte order mark', () => {
    expect(visiblePath(HOSTILE.zeroWidth)).toBe('C:/Users/me/l\\u{200B}og\\u{200D}.txt');
    expect(visiblePath('a\u{FEFF}b\u{2060}c\u{00AD}d')).toBe('a\\u{FEFF}b\\u{2060}c\\u{AD}d');
  });

  it('shows line breaks and other controls instead of breaking the line', () => {
    expect(visiblePath(HOSTILE.newline)).toBe('C:/Users/me/a\\u{A}C:/Windows/System32/evil.dll');
    expect(visiblePath('a\r\tb\u{0}c\u{7F}d\u{85}e\u{2028}f')).toBe(
      'a\\u{D}\\u{9}b\\u{0}c\\u{7F}d\\u{85}e\\u{2028}f',
    );
  });

  it('shows blank-looking letters', () => {
    expect(visiblePath('a\u{3164}b\u{2800}c')).toBe('a\\u{3164}b\\u{2800}c');
    expect(visiblePath('a\u{115F}b\u{1160}c\u{FFA0}d')).toBe('a\\u{115F}b\\u{1160}c\\u{FFA0}d');
  });

  it('shows tag characters and every other format character', () => {
    expect(visiblePath('a\u{E0001}b\u{E0041}c\u{600}d')).toBe('a\\u{E0001}b\\u{E0041}c\\u{600}d');
  });

  it('shows an unpaired surrogate as its code unit, as the engine does on Windows', () => {
    const lone = String.fromCharCode(0xd800);
    const low = String.fromCharCode(0xdfff);
    expect(visiblePath(`C:/a${lone}b${low}.txt`)).toBe('C:/a\\u{D800}b\\u{DFFF}.txt');
    // A real pair is one character and stays itself.
    expect(visiblePath('a\u{1F600}b')).toBe('a\u{1F600}b');
  });

  it('writes a backslash before u{ as an escape, so a name cannot spell one', () => {
    const BS = String.fromCharCode(92);
    expect(visiblePath(`/x/a${BS}u{202E}b`)).toBe(`/x/a${BS}u{5C}u{202E}b`);
    expect(visiblePath(`/x/a${BS}b${BS}u`)).toBe(`/x/a${BS}b${BS}u`);
  });

  it('keeps at most three combining marks in a row', () => {
    const v = visiblePath(HOSTILE.zalgo);
    expect(v).toBe('C:/Users/me/Z\u{0301}\u{0302}\u{0303}\\u{304}\\u{305}\\u{306}a.txt');
  });

  it('leaves ordinary names alone, in any script', () => {
    for (const s of ['C:/Users/me/report (2).pdf', 'D:/Fotos/Ma\u{00F1}ana.jpg', 'C:/\u{6587}\u{4EF6}/\u{05E9}\u{05DC}\u{05D5}\u{05DD}.txt']) {
      expect(visiblePath(s)).toBe(s);
    }
  });

  it('keeps HTML as plain characters', () => {
    expect(visiblePath(HOSTILE.html)).toBe(HOSTILE.html);
  });
});

describe('visibleProse', () => {
  it('keeps line breaks and tabs but drops carriage returns', () => {
    expect(visibleProse('one\r\ntwo\tthree')).toBe('one\ntwo\tthree');
  });

  it('escapes direction controls and zero-width spaces', () => {
    expect(visibleProse('pay \u{202E}0001\u{202C} now\u{200B}')).toBe('pay \\u{202E}0001\\u{202C} now\\u{200B}');
  });

  it('escapes the zero-width joiners too, as the engine does in names', () => {
    expect(visibleProse('\u{0915}\u{094D}\u{200D}\u{0937}')).toBe('\u{0915}\u{094D}\\u{200D}\u{0937}');
    expect(visibleProse('a\u{200C}b')).toBe('a\\u{200C}b');
  });

  it('escapes every character the engine escapes, apart from line breaks and tabs', () => {
    expect(visibleProse('a\u{2028}b\u{2029}c\u{3164}d\u{FEFF}e')).toBe('a\\u{2028}b\\u{2029}c\\u{3164}d\\u{FEFF}e');
    expect(visibleProse(`x${String.fromCharCode(0xd800)}y`)).toBe('x\\u{D800}y');
    expect(visibleProse('Z\u{0301}\u{0302}\u{0303}\u{0304}')).toBe('Z\u{0301}\u{0302}\u{0303}\\u{304}');
  });

  it('leaves the escapes the engine already wrote as they are', () => {
    expect(visibleProse('Move C:/a\\u{202E}b and C:/c\\u{5C}u{41}')).toBe('Move C:/a\\u{202E}b and C:/c\\u{5C}u{41}');
  });

  it('marks every escape in prose as one, as the path box does', () => {
    expect(proseParts('Move C:/a\\u{202E}b and C:/c\\u{5C}u{41}, \u{200B} now')).toEqual([
      { text: 'Move C:/a', escape: false },
      { text: '\\u{202E}', escape: true },
      { text: 'b and C:/c', escape: false },
      { text: '\\u{5C}', escape: true },
      { text: 'u{41}, ', escape: false },
      { text: '\\u{200B}', escape: true },
      { text: ' now', escape: false },
    ]);
    // Text that only looks like an escape is not one: its backslash is marked.
    expect(proseParts('see \\u{41}')).toEqual([
      { text: 'see ', escape: false },
      { text: '\\u{5C}', escape: true },
      { text: 'u{41}', escape: false },
    ]);
  });

  it('flattens to one line only after the hidden characters are escaped', () => {
    expect(proseParts('  a\n\n b\u{2028}c\u{FEFF}\t d ', true)).toEqual([
      { text: 'a b', escape: false },
      { text: '\\u{2028}', escape: true },
      { text: 'c', escape: false },
      { text: '\\u{FEFF}', escape: true },
      { text: ' d', escape: false },
    ]);
  });

  it('keeps a paragraph break but no run of empty lines', () => {
    expect(visibleProse('a\n\nb')).toBe('a\n\nb');
    expect(visibleProse('a\n\n\n\n \n\t\nb\n\n\nc')).toBe('a\n\nb\n\nc');
  });

  it('escapes other controls', () => {
    expect(visibleProse('a\u{0}b\u{1B}[31mc')).toBe('a\\u{0}b\\u{1B}[31mc');
  });
});

describe('truncation', () => {
  it('cuts the middle of a 10,000-character path and keeps both ends', () => {
    const { text, cut } = middleTruncate(HOSTILE.longPath, 64);
    expect(cut).toBe(true);
    expect(graphemes(text)).toHaveLength(64);
    expect(text.startsWith('C:/Users/me/')).toBe(true);
    expect(text.endsWith('/final.txt')).toBe(true);
    expect(text).toContain('\u{2026}');
  });

  it('leaves short strings whole', () => {
    expect(middleTruncate('C:/a.txt', 64)).toEqual({ text: 'C:/a.txt', cut: false });
  });

  it('never splits a character made of several code points', () => {
    const family = '\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}';
    const s = family.repeat(40);
    const { text } = middleTruncate(s, 11);
    expect(text).toBe(`${family.repeat(4)}\u{2026}${family.repeat(6)}`);
    const end = cutEnd([{ text: s, escape: false }], 2);
    expect(end.shown).toEqual([{ text: family.repeat(2), escape: false }]);
    expect(end.rest).toEqual([{ text: family.repeat(38), escape: false }]);
  });

  it('counts characters, not UTF-16 units', () => {
    expect(charCount('a\u{1F600}b')).toBe(3);
    expect(charCount(HOSTILE.longPath)).toBe(HOSTILE.longPath.length);
  });

  it('flattens to one line', () => {
    expect(oneLine('  a\n\n b\t c  ')).toBe('a b c');
  });
});

describe('words', () => {
  it('counts exactly', () => {
    expect(plural(1, 'file', 'files')).toBe('1 file');
    expect(plural(214, 'file', 'files')).toBe('214 files');
    expect(plural(1200, 'file', 'files')).toBe('1,200 files');
  });

  it('formats the time left on a code', () => {
    expect(countdown(120_000)).toBe('2:00');
    expect(countdown(107_100)).toBe('1:48');
    expect(countdown(999)).toBe('0:01');
    expect(countdown(-5)).toBe('0:00');
  });

  it('groups the code', () => {
    expect(codeGroups('482913')).toEqual(['482', '913']);
  });

  it('says today, yesterday or the date', () => {
    const now = new Date(2026, 11, 8, 15, 0);
    expect(when(new Date(2026, 11, 8, 9, 5).getTime() / 1000, now)).toMatch(/^Today /);
    expect(when(new Date(2026, 11, 7, 23, 5).getTime() / 1000, now)).toMatch(/^Yesterday /);
    expect(when(new Date(2026, 0, 2, 9, 5).getTime() / 1000, now)).toMatch(/2026/);
    expect(when(Number.NaN, now)).toBe('unknown time');
  });

  it('has words for every tool the app has', () => {
    const access = readFileSync(path.resolve(import.meta.dirname, '../../../../crates/galamay-protocol/src/access.rs'), 'utf8');
    const table = /TOOL_CLASSES: [^=]+= &\[([\s\S]*?)\n\];/.exec(access)?.[1] ?? '';
    const tools = [...table.matchAll(/\("([a-z.]+)"/g)].map((m) => m[1] ?? '');
    expect(tools.length).toBeGreaterThan(40);
    expect(tools.filter((x) => !toolInfo(x).known)).toEqual([]);
  });

  it('names known tools in words and shows unknown ones safely', () => {
    expect(toolInfo('fs.move')).toEqual({ words: 'Move or rename', glyph: 'move', known: true });
    const odd = toolInfo('fs.<b>x\u{202E}y\n</b>');
    expect(odd.known).toBe(false);
    expect(odd.words).toBe('fs.<b>x\\u{202E}y\\u{A}</b>');
    expect(toolInfo('').words).toBe('Unknown tool');
  });

  it('labels approve buttons with the action, never OK or Approve', () => {
    expect(allowLabel(preview({ tool: 'fs.move' }))).toBe('Move');
    expect(allowLabel(preview({ tool: 'fs.write', risk: 'write' }))).toBe('Create file');
    expect(allowLabel(preview({ tool: 'fs.write', risk: 'overwrite' }))).toBe('Replace file');
    expect(allowLabel(preview({ tool: 'fs.delete', risk: 'delete' }))).toBe('Delete');
    expect(allowLabel(preview({ tool: 'fs.mkdir' }))).toBe('Create folder');
    expect(allowLabel(preview({ tool: 'fs.copy' }))).toBe('Copy file');
    expect(allowLabel(preview({ tool: 'other' }))).toBe('Allow this change');
    expect(allowAllLabel([preview(), preview({ call_id: 'c2' })])).toBe('Allow all 2 changes');
    for (const p of [preview(), preview({ risk: 'delete' })]) {
      expect(allowLabel(p)).not.toMatch(/^(OK|Yes|Approve)$/i);
    }
  });
});

describe('paths as shown on this system', () => {
  // Backslashes are built, not typed, so the expectations read plainly.
  const BS = String.fromCharCode(92);
  const win = (s: string): string => s.split('/').join(BS);
  const esc = (hexDigits: string): string => `${BS}u{${hexDigits}}`;

  afterEach(() => {
    setPathStyle('posix');
  });

  it('uses backslashes on Windows and leaves other systems alone', () => {
    expect(displayPathText('C:/Users/me/Documents/report.pdf')).toBe('C:/Users/me/Documents/report.pdf');
    setPathStyle('windows');
    expect(displayPathText('C:/Users/me/Documents/report.pdf')).toBe(win('C:/Users/me/Documents/report.pdf'));
    expect(displayPathText(win('C:/Users/me/data'))).toBe(win('C:/Users/me/data'));
    expect(nativePath('C:/a/b')).toBe(win('C:/a/b'));
  });

  it('shows the same characters as before, apart from the separators', () => {
    for (const s of Object.values(HOSTILE)) expect(displayPathText(s)).toBe(visiblePath(s));
    setPathStyle('windows');
    for (const s of Object.values(HOSTILE)) expect(displayPathText(s)).toBe(win(visiblePath(s)));
  });

  it('keeps an escape apart from the text, so it cannot read as a folder name', () => {
    setPathStyle('windows');
    expect(displayPath(HOSTILE.rtl).pieces).toEqual([
      { text: win('C:/Users/me/Downloads/invoice'), escape: false },
      { text: esc('202E'), escape: true },
      { text: 'txt.exe', escape: false },
    ]);
    const zw = displayPath(HOSTILE.zeroWidth).pieces.filter((x) => x.escape).map((x) => x.text);
    expect(zw).toEqual([esc('200B'), esc('200D')]);
    const marks = displayPath(HOSTILE.zalgo).pieces.filter((x) => x.escape).map((x) => x.text);
    expect(marks).toEqual([esc('304'), esc('305'), esc('306')]);
    const lines = displayPath(HOSTILE.newline).pieces.filter((x) => x.escape).map((x) => x.text);
    expect(lines).toEqual([esc('A')]);
  });

  it('cuts the middle of a 10,000-character path and keeps both ends', () => {
    setPathStyle('windows');
    const { pieces, cut } = displayPath(HOSTILE.longPath, 64);
    const text = pieces.map((x) => x.text).join('');
    expect(cut).toBe(true);
    expect(graphemes(text)).toHaveLength(64);
    expect(text.startsWith(win('C:/Users/me/'))).toBe(true);
    expect(text.endsWith(win('/final.txt'))).toBe(true);
    expect(displayPath('C:/a.txt', 64)).toEqual({ pieces: [{ text: win('C:/a.txt'), escape: false }], cut: false });
  });

  it('never splits an escape when cutting', () => {
    const s = `C:/${'\u{202E}'.repeat(200)}/x.txt`;
    const { pieces, cut } = displayPath(s, 20);
    expect(cut).toBe(true);
    for (const p of pieces) if (p.escape) expect(p.text).toBe(esc('202E'));
    // 19 characters kept around the cut: "C:/", 5 escapes, 5 escapes, "/x.txt".
    expect(pieces.filter((p) => p.escape)).toHaveLength(10);
  });

  it('rewrites only the known paths inside engine prose', () => {
    setPathStyle('windows');
    const from = 'C:/Users/me/Downloads/report.pdf';
    const to = 'C:/Users/me/Documents/report.pdf';
    expect(nativePathsIn(`Move ${from} to ${to} (read/write)`, [from, to, null])).toBe(
      `Move ${win(from)} to ${win(to)} (read/write)`,
    );
    // The engine quotes a direction control in its own text as an escape.
    const odd = 'C:/Users/me/invoice\u{202E}fdp.exe';
    const quoted = `C:/Users/me/invoice${esc('202E')}fdp.exe`;
    expect(nativePathsIn(`Move ${quoted}`, [odd])).toBe(`Move ${win(quoted)}`);
    setPathStyle('posix');
    expect(nativePathsIn(`Move ${from}`, [from])).toBe(`Move ${from}`);
  });

  it('tells the tag what a call would do by the names alone', () => {
    const move = (from: string, to: string): string => tagWords(preview({ summary: `Move ${from} to ${to}`, effects: [{ op: 'move', from, to }] }));
    expect(move('C:/a/trip/tickets.pdf', 'C:/a/trip/Bookings/tickets.pdf')).toBe('Move tickets.pdf into Bookings');
    expect(move('C:/a/old.txt', 'C:/a/new.txt')).toBe('Move old.txt to new.txt');
    expect(move('/tickets.pdf', '/x/tickets.pdf')).toBe('Move tickets.pdf into x');
    const odd = `C:/a/x${esc('202E')}y`;
    expect(tagWords(preview({ summary: `Delete ${odd}`, effects: [{ op: 'delete', path: odd }] }))).toBe(`Delete x${esc('202E')}y`);
    expect(tagWords(preview({ summary: 'Run npm test', effects: [] }))).toBe('Run npm test');
  });
});

describe('escapes the engine already wrote into a path', () => {
  const BS = String.fromCharCode(92);
  const esc = (hexDigits: string): string => `${BS}u{${hexDigits}}`;

  afterEach(() => {
    setPathStyle('posix');
  });

  it('are marked as escapes, not read as a backslash and a folder', () => {
    setPathStyle('windows');
    const fromEngine = `C:/Users/me/invoice${esc('202E')}fdp.exe`;
    expect(displayPath(fromEngine).pieces).toEqual([
      { text: `C:${BS}Users${BS}me${BS}invoice`, escape: false },
      { text: esc('202E'), escape: true },
      { text: 'fdp.exe', escape: false },
    ]);
    expect(displayPath(`C:/a${esc('1b')}b`).pieces.filter((x) => x.escape)).toEqual([{ text: esc('1B'), escape: true }]);
  });

  it('are all marked, whatever they stand for, and never turned back into characters', () => {
    // In the engine's text a backslash and u{ always start an escape.
    for (const code of ['200D', 'FEFF', '2028', '2029', '115F', '1160', '3164', 'FFA0', '2800', '301', 'E0041', 'D800', 'DFFF', 'DC80', '5C']) {
      expect(displayPath(`/home/me/a${esc(code)}b`).pieces).toEqual([
        { text: '/home/me/a', escape: false },
        { text: esc(code), escape: true },
        { text: 'b', escape: false },
      ]);
    }
  });

  it('are only the ones the engine writes; anything else that looks like one has its backslash marked', () => {
    for (const code of ['41', '20', '1F600', '110000', 'ZZ']) {
      expect(displayPath(`/home/me/a${esc(code)}b`).pieces).toEqual([
        { text: '/home/me/a', escape: false },
        { text: esc('5C'), escape: true },
        { text: `u{${code}}b`, escape: false },
      ]);
    }
  });

  it('are shown in the engine form, upper case and without leading zeros', () => {
    expect(displayPath(`/a${esc('0301')}${esc('00202e')}${esc('5c')}`).pieces.filter((x) => x.escape)).toEqual([
      { text: esc('301'), escape: true },
      { text: esc('202E'), escape: true },
      { text: esc('5C'), escape: true },
    ]);
  });

  it('keep a name with an unpaired surrogate apart from every other name', () => {
    setPathStyle('windows');
    const fromEngine = `C:/x/bad${esc('D800')}name.txt`;
    expect(displayPath(fromEngine).pieces).toEqual([
      { text: `C:${BS}x${BS}bad`, escape: false },
      { text: esc('D800'), escape: true },
      { text: 'name.txt', escape: false },
    ]);
    expect(displayPathText(fromEngine)).not.toBe(displayPathText(`C:/x/bad${esc('DC00')}name.txt`));
  });

  it('count as one character when a path is cut', () => {
    const fromEngine = `C:/${esc('202E').repeat(100)}/x.txt`;
    const { pieces, cut } = displayPath(fromEngine, 20);
    expect(cut).toBe(true);
    expect(pieces.filter((p) => p.escape)).toHaveLength(10);
  });

  it('mark an escaped backslash, so a name that spells an escape is not read as one', () => {
    setPathStyle('windows');
    // A file really named `a\u{202E}b`: the engine writes its backslash as `\u{5C}`.
    const fromEngine = `C:/x/a${esc('5C')}u{202E}b`;
    expect(displayPath(fromEngine).pieces).toEqual([
      { text: `C:${BS}x${BS}a`, escape: false },
      { text: esc('5C'), escape: true },
      { text: 'u{202E}b', escape: false },
    ]);
    // It differs from the escaped character itself.
    expect(displayPathText(fromEngine)).not.toBe(displayPathText(`C:/x/a${esc('202E')}b`));
  });

  it('keep the note of a path the engine shortened apart, and never expand it', () => {
    const shown = `C:/Users/me/${'d/'.repeat(10)}\u{2026}/d/end.txt (shortened: 32,011 characters in full)`;
    expect(splitShortened(shown)).toEqual({ path: `C:/Users/me/${'d/'.repeat(10)}\u{2026}/d/end.txt`, fullLength: '32,011' });
    expect(splitShortened('C:/a (shortened: x characters in full)/b.txt')).toEqual({
      path: 'C:/a (shortened: x characters in full)/b.txt',
      fullLength: null,
    });
    setPathStyle('windows');
    expect(nativePathsIn(`Delete C:/a/${'x'.repeat(5)}\u{2026}/z.txt`, [`C:/a/${'x'.repeat(5)}\u{2026}/z.txt (shortened: 900 characters in full)`])).toBe(
      `Delete C:${BS}a${BS}${'x'.repeat(5)}\u{2026}${BS}z.txt`,
    );
  });
});

describe('paths that did not come from the engine', () => {
  const BS = String.fromCharCode(92);
  const esc = (hexDigits: string): string => `${BS}u{${hexDigits}}`;

  afterEach(() => {
    setPathStyle('posix');
  });

  it('are put in the form the engine shows paths, escaped the same way', () => {
    setPathStyle('windows');
    const lone = String.fromCharCode(0xdc00);
    expect(shownPath(`C:${BS}Users${BS}me${BS}a${lone}b\u{202E}c`)).toBe(`C:/Users/me/a${esc('DC00')}b${esc('202E')}c`);
    // On Windows a backslash is a separator, never part of a name; shown
    // right before u{ it is the marked escape, so it cannot read as one.
    expect(shownPath(`C:${BS}u{41}`)).toBe('C:/u{41}');
    expect(displayPath(shownPath(`C:${BS}u{41}`)).pieces).toEqual([
      { text: 'C:', escape: false },
      { text: esc('5C'), escape: true },
      { text: 'u{41}', escape: false },
    ]);
    setPathStyle('posix');
    // Elsewhere it is part of the name, and is escaped before u{.
    expect(shownPath(`/home/me/a${BS}u{41}`)).toBe(`/home/me/a${esc('5C')}u{41}`);
  });

  it('are found in engine prose in the form the engine writes them', () => {
    setPathStyle('windows');
    const raw = `C:${BS}Users${BS}me${BS}l\u{200B}og`;
    expect(nativePathsIn(`Grant C:/Users/me/l${esc('200B')}og now`, [raw])).toBe(`Grant C:${BS}Users${BS}me${BS}l${esc('200B')}og now`);
  });
});

describe('a separator right before u{', () => {
  const BS = String.fromCharCode(92);
  const esc = (hexDigits: string): string => `${BS}u{${hexDigits}}`;
  // A folder x holding a file named `u{202E}fdp.txt`, and one holding a
  // file whose name holds the real U+202E, as the engine shows them.
  const literal = 'C:/p/x/u{202E}fdp.txt';
  const real = `C:/p/x/${esc('202E')}fdp.txt`;

  afterEach(() => {
    setPathStyle('posix');
  });

  it('is shown as the escape of a backslash, so the two names never read the same', () => {
    setPathStyle('windows');
    expect(displayPath(literal).pieces).toEqual([
      { text: `C:${BS}p${BS}x`, escape: false },
      { text: esc('5C'), escape: true },
      { text: 'u{202E}fdp.txt', escape: false },
    ]);
    expect(displayPath(real).pieces).toEqual([
      { text: `C:${BS}p${BS}x${BS}`, escape: false },
      { text: esc('202E'), escape: true },
      { text: 'fdp.txt', escape: false },
    ]);
    expect(displayPathText(literal)).not.toBe(displayPathText(real));
  });

  it('is written the same way in prose, step text, shortened paths and the app own paths', () => {
    setPathStyle('windows');
    const a = nativePathsIn(`Delete ${literal}.`, [literal]);
    const b = nativePathsIn(`Delete ${real}.`, [real]);
    expect(a).toBe(`Delete C:${BS}p${BS}x${esc('5C')}u{202E}fdp.txt.`);
    expect(b).toBe(`Delete C:${BS}p${BS}x${BS}${esc('202E')}fdp.txt.`);
    expect(a).not.toBe(b);
    // A shortened path, as a card or a summary names it.
    const short = `C:/p/${'d'.repeat(5)}\u{2026}/x/u{41}.txt`;
    expect(nativePathsIn(`Delete ${short}`, [`${short} (shortened: 900 characters in full)`])).toBe(
      `Delete C:${BS}p${BS}${'d'.repeat(5)}\u{2026}${BS}x${esc('5C')}u{41}.txt`,
    );
    // A folder the user typed, named in a message of the app.
    const typed = `D:${BS}Work${BS}u{41}`;
    expect(nativePathsIn(`Galamay cannot use ${typed}.`, [typed])).toBe(`Galamay cannot use D:${BS}Work${esc('5C')}u{41}.`);
    expect(displayPathText(shownPath(typed))).toBe(`D:${BS}Work${esc('5C')}u{41}`);
    // On other systems nothing is rewritten.
    setPathStyle('posix');
    expect(displayPath(literal).pieces).toEqual([{ text: literal, escape: false }]);
  });

  it('is marked when the separator ends a path and the text after it starts with u{', () => {
    setPathStyle('windows');
    // A folder named in prose, its trailing separator directly followed by
    // text that spells an escape.
    const folder = 'C:/p/x/';
    expect(nativePathsIn(`In ${folder}u{202E}fdp.txt`, [folder])).toBe(`In C:${BS}p${BS}x${esc('5C')}u{202E}fdp.txt`);
    expect(nativePathsIn(`In ${folder}u{202E} and ${folder}a`, [folder])).toBe(`In C:${BS}p${BS}x${esc('5C')}u{202E} and C:${BS}p${BS}x${BS}a`);
    // A path the app wrote with backslashes, the same way.
    const typed = `D:${BS}Work${BS}`;
    expect(nativePathsIn(`${typed}u{41}`, [typed])).toBe(`D:${BS}Work${esc('5C')}u{41}`);
    // It never reads like the escape the engine writes for a real character.
    expect(nativePathsIn(`In ${folder}u{202E}`, [folder])).not.toBe(nativePathsIn(`In ${folder}${esc('202E')}`, [folder]));
  });

  it('keeps every two different texts apart when they name paths that end in a separator', () => {
    setPathStyle('windows');
    // Paths the text names, some ending in a separator, and engine text
    // around them that spells or holds escapes. The engine writes a real
    // backslash in its text as `\u{5C}` and paths with `/`, so on Windows a
    // text that differs from another only by `/` against a backslash names
    // the same thing; such texts are left out.
    const named = ['C:/x/', 'C:/x', 'C:/x/y/', 'C:/x/y'];
    const tokens = [...named, 'u{', 'u', '{', '202E}', '41}', esc('202E'), esc('41'), 'a', ' '];
    let state = 0x1f2e3d4c;
    const random = (n: number): number => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return (state >>> 0) % n;
    };
    const seen = new Map<string, string>();
    const texts = [
      'C:/x/u{202E}',
      `C:/x${esc('202E')}`,
      ...Array.from({ length: 20000 }, () => Array.from({ length: 1 + random(5) }, () => tokens[random(tokens.length)] ?? 'a').join('')),
    ];
    for (const text of texts) {
      const shown = nativePathsIn(text, named);
      expect(seen.get(shown) ?? text).toBe(text);
      seen.set(shown, text);
    }
    expect(seen.size).toBeGreaterThan(5000);
  });

  it('keeps every two different engine texts apart in what prose shows and marks', () => {
    setPathStyle('windows');
    // Only text the engine can write: its escapes are of characters it
    // escapes, and a backslash before u{ is written as \u{5C}. On Windows a
    // text that differs from another only by \u{5C} against `/` names the
    // same thing, as above, and may show the same.
    const named = ['C:/x/', 'C:/x', 'C:/x/y/', 'C:/x/y', 'C:/x/u'];
    const tokens = [...named, 'u{', 'u', '{', '202E}', '41}', esc('202E'), esc('5C'), esc('301'), 'a', ' ', '/'];
    let state = 0x3a4b5c6d;
    const random = (n: number): number => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return (state >>> 0) % n;
    };
    const seen = new Map<string, string>();
    for (let n = 0; n < 20000; n++) {
      const text = Array.from({ length: 1 + random(5) }, () => tokens[random(tokens.length)] ?? 'a').join('');
      const same = text.replaceAll(esc('5C'), '/');
      const marked = JSON.stringify(proseParts(nativePathsIn(text, named)));
      expect(seen.get(marked) ?? same, marked).toBe(same);
      seen.set(marked, same);
    }
    expect(seen.size).toBeGreaterThan(5000);
  });

  it('keeps every two different paths apart, in what is shown and what is marked', () => {
    // Names built from the pieces that can be confused: the parts of an
    // escape, backslashes (a name may hold one outside Windows), hidden and
    // combining characters, an unpaired surrogate, and the replacement
    // character that one turns into elsewhere.
    const tokens = ['u', 'u{', '{', '}', '202E}', '5C}', 'D800}', 'a', BS, '\u{202E}', '\u{200D}', '\u{301}', '\u{FFFD}', String.fromCharCode(0xd800)];
    let state = 0x2545f491;
    const random = (n: number): number => {
      state ^= state << 13;
      state ^= state >>> 17;
      state ^= state << 5;
      return (state >>> 0) % n;
    };
    const randomPath = (windows: boolean): string => {
      const names = Array.from({ length: 1 + random(3) }, () =>
        Array.from({ length: 1 + random(4) }, () => tokens[random(tokens.length)] ?? 'a')
          .join('')
          // On Windows a backslash is a separator, never part of a name.
          .replaceAll(windows ? BS : '\u{0}', ''),
      );
      return `${windows ? 'C:' : ''}/${names.filter((n) => n !== '').join('/')}`;
    };
    // Pairs that read the same if a separator before u{ is not marked.
    const known = ['/p/x/u{202E}fdp.txt', '/p/x/\u{202E}fdp.txt', '/p/xu{5C}u{202E}', '/p/x/u{5C}u{202E}', '/p/x\u{202E}', '/p/x/u{D800}', `/p/x/${String.fromCharCode(0xd800)}`];
    for (const style of ['windows', 'posix'] as const) {
      setPathStyle(style);
      const byText = new Map<string, string>();
      const byPieces = new Map<string, string>();
      const paths = [...known.map((k) => (style === 'windows' ? `C:${k}` : k)), ...Array.from({ length: 5000 }, () => randomPath(style === 'windows'))];
      for (const raw of paths) {
        // The engine's form of the path, then what the window shows of it.
        const shown = displayPath(shownPath(raw)).pieces;
        const text = shown.map((x) => x.text).join('');
        const marked = JSON.stringify(shown);
        expect(byText.get(text) ?? raw).toBe(raw);
        expect(byPieces.get(marked) ?? raw).toBe(raw);
        byText.set(text, raw);
        byPieces.set(marked, raw);
        // Prose names it the same way, as plain text.
        expect(nativePathsIn(`Delete ${shownPath(raw)}`, [shownPath(raw)])).toBe(`Delete ${text}`);
      }
      expect(byText.size).toBeGreaterThan(1000);
    }
  });
});

describe('sizes and folder contents', () => {
  it('writes sizes in the largest unit that keeps them at 1 or more', () => {
    expect(size(0)).toBe('0 bytes');
    expect(size(1)).toBe('1 byte');
    expect(size(1023)).toBe('1,023 bytes');
    expect(size(1024)).toBe('1 KB');
    expect(size(1536)).toBe('1.5 KB');
    expect(size(15 * 1024 * 1024)).toBe('15 MB');
    expect(size(3 * 1024 ** 3)).toBe('3 GB');
    expect(size(2 * 1024 ** 5)).toBe('2,048 TB');
  });

  it('says what a folder holds, and when the count stopped early', () => {
    expect(folderContentsLine({ files: 0, folders: 0, bytes: 0, complete: true })).toBe('The folder is empty.');
    expect(folderContentsLine({ files: 2, folders: 1, bytes: 2048, complete: true })).toBe('2 files and 1 folder, 2 KB in total.');
    expect(folderContentsLine({ files: 10_000, folders: 20, bytes: 1024 ** 3, complete: false })).toBe(
      'At least 10,000 files and 20 folders, at least 1 GB.',
    );
    expect(folderContentsLine({ files: 0, folders: 0, bytes: 0, complete: false })).toContain('stopped counting');
  });

  it('words a reply too large to read', () => {
    expect(replyTooLargeText(250_000, 170_000)).toBe(
      'A reply in a chat was too long for Galamay to read: it has 250,000 characters and the limit is 170,000. Nothing in it was run, and Galamay told the AI in that chat.',
    );
  });
});

describe('a paired origin in friendly words', () => {
  it('names the browser family and a short id for a Chrome or Edge extension', () => {
    expect(originText('chrome-extension://abcdefghijklmnopabcdefghijklmnop')).toBe('Chrome or Edge, id abcdefgh');
  });

  it('names Firefox and the first group of its random id', () => {
    expect(originText('moz-extension://1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d')).toBe('Firefox, id 1a2b3c4d');
  });

  it('shows anything else as text, with hidden characters made visible', () => {
    expect(originText('https://example.org')).toBe('https://example.org');
    expect(originText('chrome-extension://')).toBe('chrome-extension://');
    expect(originText('moz-extension://x\u{202E}y')).toContain('\\u{202E}');
    expect(originText('chrome-extension://abc\ndef')).not.toContain('\n');
  });
});

describe('serverAddress', () => {
  it('takes https and wss, and http and ws only for this computer', () => {
    expect(serverAddress('https://example.com/mcp')).toEqual({ kind: 'http' });
    expect(serverAddress('wss://example.com/mcp')).toEqual({ kind: 'websocket' });
    expect(serverAddress(' ws://127.0.0.1:3000/mcp ')).toEqual({ kind: 'websocket' });
    expect(serverAddress('ws://localhost/mcp')).toEqual({ kind: 'websocket' });
    expect(serverAddress('ws://[::1]:8080/')).toEqual({ kind: 'websocket' });
    expect(serverAddress('http://127.0.0.1:3845/mcp')).toEqual({ kind: 'http' });
  });

  it('says what is wrong with the rest', () => {
    for (const bad of ['ws://example.com/mcp', 'http://example.com/mcp', 'ftp://example.com', 'example.com', 'wss://']) {
      expect(serverAddress(bad), bad).toHaveProperty('error');
    }
  });
});

describe('the arguments of a call', () => {
  const json = (v: unknown): string => JSON.stringify(v, null, 2);

  it('a text of several lines is shown as its lines, the rest as JSON', () => {
    expect(shownArguments(json({ code: 'if a:\n    b()', times: 2, on: null, name: 'x' }))).toEqual([
      { name: 'code', value: 'if a:\n    b()', lines: true },
      { name: 'times', value: '2', lines: false },
      { name: 'on', value: 'null', lines: false },
      { name: 'name', value: '"x"', lines: false },
    ]);
  });

  it.each([
    ['no text of several lines', json({ q: 'plans' })],
    ['a list', json(['a\nb'])],
    ['not an object', '"a\\nb"'],
    ['nothing', 'null'],
    ['cut in the middle', json({ code: 'a\nb' }).slice(0, -3)],
    ['a number too large to hold', '{\n  "code": "a\\nb",\n  "id": 12345678901234567890\n}'],
    ['a name twice', '{\n  "code": "a\\nb",\n  "code": "c\\nd"\n}'],
    ['a mark of the engine for a hidden character', '{\n  "code": "a\\nb\\u{202E}"\n}'],
  ])('the JSON itself is shown: %s', (_, text) => {
    expect(shownArguments(text)).toBeNull();
  });
});

it('exact text keeps every space, tab and empty line, and marks a carriage return', () => {
  expect(exactParts('a:\n    b\n\n\n\tc\r')).toEqual([{ text: 'a:\n    b\n\n\n\tc', escape: false }, { text: '\\u{D}', escape: true }]);
});

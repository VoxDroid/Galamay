/**
 * Hidden and direction-changing characters in text from the AI, the engine or
 * the disk are shown as escapes, the same way as in the desktop app.
 */
import { afterEach, describe, expect, it } from 'vitest';
import {
  cutEnd,
  displayPath,
  displayPathText,
  piecesText,
  proseParts,
  rawParts,
  setPathStyle,
  type Piece,
} from '../../src/ui/lib/visible.ts';

const RLO = '\u{202E}';
const escapes = (p: Piece[]): string[] => p.filter((x) => x.escape).map((x) => x.text);
/** Any character that must never reach the screen as itself. */
const HIDDEN = /(?![\n\t])[\p{Cc}\u{200B}-\u{200F}\u{202A}-\u{202E}\u{2060}-\u{2069}\u{FEFF}]/u;

afterEach(() => setPathStyle('posix'));

describe('raw text (View raw)', () => {
  it('escapes bidi overrides and isolates', () => {
    const raw = `{"path":"invoice${RLO}fdp.exe"} \u{2066}x\u{2069} \u{202B}y\u{202C}`;
    const p = rawParts(raw);
    expect(escapes(p)).toEqual(['\\u{202E}', '\\u{2066}', '\\u{2069}', '\\u{202B}', '\\u{202C}']);
    expect(piecesText(p)).toBe('{"path":"invoice\\u{202E}fdp.exe"} \\u{2066}x\\u{2069} \\u{202B}y\\u{202C}');
    expect(piecesText(p)).not.toMatch(HIDDEN);
  });

  it('escapes zero-width characters, joiners and the byte order mark included', () => {
    const p = rawParts('a\u{200B}b\u{200C}c\u{200D}d\u{FEFF}e\u{2060}f');
    expect(escapes(p)).toEqual(['\\u{200B}', '\\u{200C}', '\\u{200D}', '\\u{FEFF}', '\\u{2060}']);
    expect(piecesText(p)).not.toMatch(HIDDEN);
  });

  it('escapes control characters but keeps line breaks and tabs', () => {
    const p = rawParts('a\u{0000}b\u{0007}c\u{001B}[31md\re\u{007F}f\u{0085}g\nh\ti');
    expect(escapes(p)).toEqual(['\\u{0}', '\\u{7}', '\\u{1B}', '\\u{D}', '\\u{7F}', '\\u{85}']);
    expect(piecesText(p)).toContain('g\nh\ti');
    expect(piecesText(p)).not.toMatch(HIDDEN);
  });

  it('keeps markup as plain text, unchanged', () => {
    const markup = '<script>alert(1)</script><img src=x onerror="alert(2)"> &amp; <b>bold</b>';
    expect(rawParts(markup)).toEqual([{ text: markup, escape: false }]);
  });

  it('leaves ordinary text of any script alone', () => {
    const text = 'Gr\u{00FC}\u{00DF}e, \u{05E9}\u{05DC}\u{05D5}\u{05DD}, \u{0645}\u{0631}\u{062D}\u{0628}\u{0627}, \u{65E5}\u{672C}';
    expect(rawParts(text)).toEqual([{ text, escape: false }]);
  });

  it('marks an escape the engine already wrote, so it is not read as a backslash', () => {
    const p = rawParts('name\\u{202E}gpj.exe');
    expect(escapes(p)).toEqual(['\\u{202E}']);
    expect(piecesText(p)).toBe('name\\u{202E}gpj.exe');
  });

  it('marks the escaped backslash: a name that holds the text \\u{202E} is not taken for the character', () => {
    // The engine writes a backslash right before `u{` as \u{5C} (section 7 item 11).
    const p = rawParts('a\\u{5C}u{202E}b');
    expect(escapes(p)).toEqual(['\\u{5C}']);
    expect(piecesText(p)).toBe('a\\u{5C}u{202E}b');
    // Two different names never look the same.
    expect(rawParts('a\\u{202E}b')).not.toEqual(p);
  });

  it('marks a plain backslash before u{ the same way, in text that did not come escaped', () => {
    const p = proseParts('see \\u{41} and \\u{ZZ} and \\n');
    expect(escapes(p)).toEqual(['\\u{5C}', '\\u{5C}']);
    expect(piecesText(p)).toBe('see \\u{5C}u{41} and \\u{5C}u{ZZ} and \\n');
  });

  it('escapes a long run of combining marks past the third', () => {
    const p = rawParts(`a${'\u{0301}'.repeat(6)}`);
    expect(escapes(p)).toHaveLength(3);
  });
});

describe('prose (summaries, reasons, errors)', () => {
  it('keeps the joiners ordinary text needs and escapes the rest', () => {
    const p = proseParts(`Rename my invoice${RLO}gpj.exe and log\u{200B}s, \u{0928}\u{094D}\u{200D}`);
    expect(escapes(p)).toEqual(['\\u{202E}', '\\u{200B}']);
    expect(piecesText(p)).toContain('\u{200D}');
  });

  it('drops carriage returns, keeps paragraphs and squeezes runs of empty lines', () => {
    expect(piecesText(proseParts('a\r\nb\n\n\n\n\nc'))).toBe('a\nb\n\nc');
  });

  it('keeps markup as text', () => {
    expect(piecesText(proseParts('<img src=x onerror=alert(1)>'))).toBe('<img src=x onerror=alert(1)>');
  });

  it('cuts long prose at the end without splitting an escape or a character', () => {
    // e and a combining acute accent: two code points, one character.
    const p = proseParts(`${'x'.repeat(10)}${RLO}e\u{0301}${'y'.repeat(10)}`);
    const c = cutEnd(p, 12);
    expect(c.cut).toBe(true);
    expect(piecesText(c.shown)).toBe(`${'x'.repeat(10)}\\u{202E}e\u{0301}`);
    // Nothing is lost: the rest is kept for "Show all".
    expect(piecesText([...c.shown, ...c.rest])).toBe(piecesText(p));
    expect(cutEnd(proseParts('short'), 12).cut).toBe(false);
  });
});

describe('paths', () => {
  it('escapes every hidden character, line breaks included', () => {
    const d = displayPath(`C:/x/a${RLO}b\u{200B}\n.txt`);
    expect(d.cut).toBe(false);
    expect(escapes(d.head)).toEqual(['\\u{202E}', '\\u{200B}', '\\u{A}']);
  });

  it('cuts the middle, keeps both ends and the whole text', () => {
    const p = `C:/Users/Public/${'a-long-folder/'.repeat(10)}final.txt`;
    const d = displayPath(p, 40);
    expect(d.cut).toBe(true);
    expect(piecesText(d.head).startsWith('C:/Users/')).toBe(true);
    expect(piecesText(d.tail).endsWith('/final.txt')).toBe(true);
    expect(piecesText([...d.head, ...d.middle, ...d.tail])).toBe(p);
    expect(Array.from(piecesText([...d.head, ...d.tail]))).toHaveLength(39);
  });

  it('never splits an escape when cutting', () => {
    const p = `${'a'.repeat(30)}${RLO}${'b'.repeat(30)}`;
    for (let max = 5; max < 70; max++) {
      const d = displayPath(p, max);
      for (const part of [d.head, d.middle, d.tail]) {
        for (const x of part) if (x.text.includes('\\u{')) expect(x.text).toBe('\\u{202E}');
      }
    }
  });

  it('shows backslashes on Windows, for display only', () => {
    expect(displayPathText('C:/Users/Public/a.txt')).toBe('C:/Users/Public/a.txt');
    setPathStyle('windows');
    expect(displayPathText('C:/Users/Public/a.txt')).toBe('C:\\Users\\Public\\a.txt');
    // An escape keeps its own backslash and is never taken for a separator.
    const d = displayPath('C:/a/\\u{202E}b');
    expect(piecesText(d.head)).toBe('C:\\a\\\\u{202E}b');
    expect(escapes(d.head)).toEqual(['\\u{202E}']);
    // A separator turned into a backslash before `u{` is marked, like the engine marks one.
    const e = displayPath('C:/u{41}');
    expect(piecesText(e.head)).toBe('C:\\u{5C}u{41}');
    expect(escapes(e.head)).toEqual(['\\u{5C}']);
    expect(escapes(displayPath('C:\\u{5C}u{202E}').head)).toEqual(['\\u{5C}']);
    setPathStyle('posix');
  });

  it('shows a path the engine shortened as it came, its note in view', () => {
    const p = `C:/Users/me/${'deep/'.repeat(50)}…/last/file.txt (shortened: 32,000 characters in full)`;
    const d = displayPath(p, 80);
    expect(d.cut).toBe(true);
    expect(piecesText(d.head).startsWith('C:/Users/me/')).toBe(true);
    expect(piecesText(d.tail).endsWith('file.txt (shortened: 32,000 characters in full)')).toBe(true);
    expect(piecesText([...d.head, ...d.middle, ...d.tail])).toBe(p);
  });
});

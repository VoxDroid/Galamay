/**
 * Hidden and direction-changing characters in text from the AI, the engine or
 * the disk are shown as escapes, the same way as in the desktop app.
 */
import { afterEach, describe, expect, it } from 'vitest';
import {
  cutEnd,
  PATH_SHOWN_WHOLE,
  displayPath,
  displayPathText,
  effectPaths,
  merge,
  nativePathsIn,
  piecesText,
  proseParts,
  rawParts,
  setPathStyle,
  shownArguments,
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
  it('escapes every hidden character, the joiners included, as the engine does', () => {
    const p = proseParts(`Rename my invoice${RLO}gpj.exe and log\u{200B}s, \u{0928}\u{094D}\u{200D}`);
    expect(escapes(p)).toEqual(['\\u{202E}', '\\u{200B}', '\\u{200D}']);
    expect(piecesText(p)).not.toContain('\u{200D}');
  });

  it('is at least as wide as section 7 item 11 in text that did not come escaped', () => {
    const own = [
      '\u{0}', '\u{7F}', '\u{85}', '\u{AD}', '\u{200B}', '\u{200C}', '\u{200D}', '\u{2060}', '\u{FEFF}', '\u{E0001}', '\u{E0041}',
      '\u{2028}', '\u{2029}', '\u{115F}', '\u{1160}', '\u{3164}', '\u{FFA0}', '\u{2800}', '\u{061C}', '\u{2066}',
    ];
    for (const c of own) {
      const want = `\\u{${(c.codePointAt(0) ?? 0).toString(16).toUpperCase()}}`;
      expect(escapes(proseParts(`a${c}b`)), want).toEqual([want]);
      expect(escapes(rawParts(`a${c}b`)), want).toEqual([want]);
      expect(escapes(displayPath(`C:/a${c}b`).head), want).toEqual([want]);
    }
    // An unpaired surrogate is no character: shown as its code unit.
    for (const [s, want] of [['a\u{D800}b', '\\u{D800}'], ['a\u{DFFF}b', '\\u{DFFF}'], ['\u{DC80}', '\\u{DC80}']] as const) {
      expect(escapes(proseParts(s))).toEqual([want]);
      expect(escapes(displayPath(s).head)).toEqual([want]);
    }
    // A pair stays one character.
    expect(escapes(proseParts('a\u{1F600}b'))).toEqual([]);
    // Three combining marks in a row stay; the fourth and later are escaped.
    expect(escapes(proseParts(`e${'\u{0301}'.repeat(3)}`))).toEqual([]);
    expect(escapes(proseParts(`e${'\u{0301}'.repeat(5)}`))).toEqual(['\\u{301}', '\\u{301}']);
  });

  it('marks every escape the engine writes (section 7 item 11) and no other', () => {
    const written = [
      '0', 'A', '7F', '85', 'AD', '200B', '200C', '200D', '200E', '202E', '2060', '2066', 'FEFF', 'E0001', 'E0041',
      '2028', '2029', '115F', '1160', '3164', 'FFA0', '2800', '301', '20DD', 'D800', 'DBFF', 'DC00', 'DC80', 'DCFF', 'DFFF', '5C',
    ];
    for (const code of written) {
      const p = proseParts(`name\\u{${code}}x`);
      expect(escapes(p), code).toEqual([`\\u{${code}}`]);
      expect(piecesText(p), code).toBe(`name\\u{${code}}x`);
    }
    // Codes the engine never writes as an escape: the text is not taken for one, its backslash is marked.
    for (const code of ['41', '20', '1F600', '110000']) {
      expect(escapes(proseParts(`name\\u{${code}}x`)), code).toEqual(['\\u{5C}']);
    }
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
    const d = displayPath(p, PATH_SHOWN_WHOLE);
    expect(d.cut).toBe(true);
    expect(piecesText(d.head).startsWith('C:/Users/me/')).toBe(true);
    expect(piecesText(d.tail).endsWith('file.txt (shortened: 32,000 characters in full)')).toBe(true);
    expect(piecesText([...d.head, ...d.middle, ...d.tail])).toBe(p);
  });
});

describe('paths named in text the app wrote', () => {
  it('turns exactly the named paths to backslashes on Windows and leaves every other slash', () => {
    setPathStyle('windows');
    try {
      const summary = 'Move C:/Users/me/a.txt to C:/Users/me/b.txt (read/write folder, 1/2 done)';
      expect(nativePathsIn(summary, ['C:/Users/me/a.txt', 'C:/Users/me/b.txt'])).toBe(
        'Move C:\\Users\\me\\a.txt to C:\\Users\\me\\b.txt (read/write folder, 1/2 done)',
      );
      // A path that is not named stays as written.
      expect(nativePathsIn('Read C:/Other/x.txt', ['C:/Users/me/a.txt'])).toBe('Read C:/Other/x.txt');
      // The longer path wins where one path starts another.
      expect(nativePathsIn('C:/a/b and C:/a', ['C:/a', 'C:/a/b'])).toBe('C:\\a\\b and C:\\a');
    } finally {
      setPathStyle('posix');
    }
  });

  it('finds a shortened path with or without its note', () => {
    setPathStyle('windows');
    try {
      const shortened = 'C:/Users/me/deep/…/end/file.txt (shortened: 32,000 characters in full)';
      expect(nativePathsIn(`Delete ${shortened}`, [shortened])).toBe('Delete C:\\Users\\me\\deep\\…\\end\\file.txt (shortened: 32,000 characters in full)');
      expect(nativePathsIn('Delete C:/Users/me/deep/…/end/file.txt now', [shortened])).toBe('Delete C:\\Users\\me\\deep\\…\\end\\file.txt now');
    } finally {
      setPathStyle('posix');
    }
  });

  it('keeps an escaped backslash marked, and finds a path the app quotes with escapes', () => {
    setPathStyle('windows');
    try {
      // A name that holds the text \u{41}: the app writes its backslash as \u{5C}.
      const p = 'C:/odd/\\u{5C}u{41}.txt';
      const shown = nativePathsIn(`Create ${p}`, [p]);
      expect(shown).toBe('Create C:\\odd\\\\u{5C}u{41}.txt');
      const parts = proseParts(shown);
      expect(escapes(parts)).toEqual(['\\u{5C}']);
      expect(piecesText(parts)).toBe('Create C:\\odd\\\\u{5C}u{41}.txt');
      // The raw path holds a direction change; the text quotes it as an escape.
      expect(nativePathsIn('Move C:/x/a\\u{202E}b.txt away', [`C:/x/a${RLO}b.txt`])).toBe('Move C:\\x\\a\\u{202E}b.txt away');
      // The same for the wider set: a blank-looking letter, a fourth combining mark, an unpaired surrogate.
      const odd = `C:/x/a\u{2800}e${'\u{0301}'.repeat(4)}\u{D800}.txt`;
      expect(nativePathsIn(`Move C:/x/a\\u{2800}e${'\u{0301}'.repeat(3)}\\u{301}\\u{D800}.txt away`, [odd])).toBe(
        `Move C:\\x\\a\\u{2800}e${'\u{0301}'.repeat(3)}\\u{301}\\u{D800}.txt away`,
      );
    } finally {
      setPathStyle('posix');
    }
  });

  it('changes nothing for a system that writes slashes', () => {
    expect(nativePathsIn('Move /home/me/a.txt', ['/home/me/a.txt'])).toBe('Move /home/me/a.txt');
    expect(effectPaths([{ path: '/a' }, { from: '/b', to: '/c' }])).toEqual(['/a', '/b', '/c']);
  });

  it('never makes a separator before u{ read as an escape: a file named u{202E}fdp.txt is not one with a real U+202E', () => {
    setPathStyle('windows');
    try {
      // In folder x, a file literally named u{202E}fdp.txt; beside it, x‮fdp.txt with a real U+202E.
      const literal = 'C:/p/x/u{202E}fdp.txt';
      const real = 'C:/p/x\\u{202E}fdp.txt';
      const a = nativePathsIn(`Read ${literal}`, [literal]);
      const b = nativePathsIn(`Read ${real}`, [real]);
      expect(a).toBe('Read C:\\p\\x\\u{5C}u{202E}fdp.txt');
      expect(b).toBe('Read C:\\p\\x\\u{202E}fdp.txt');
      expect(escapes(proseParts(a))).toEqual(['\\u{5C}']);
      expect(escapes(proseParts(b))).toEqual(['\\u{202E}']);
      // The summary line and the path box read the same.
      expect(piecesText(proseParts(a))).toBe(`Read ${displayPathText(literal)}`);
      expect(piecesText(proseParts(b))).toBe(`Read ${displayPathText(real)}`);
      // A path that ends in a separator, with u{ in the text right after it.
      expect(nativePathsIn('In C:/p/u{41} now', ['C:/p/'])).toBe('In C:\\p\\u{5C}u{41} now');
    } finally {
      setPathStyle('posix');
    }
  });
});

/** Section 7 item 11, as the node writes a real name: the text the extension receives. */
const NODE_HIDDEN = /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\u{115F}\u{1160}\u{3164}\u{FFA0}\u{2800}]/u;
const nodeEscape = (c: string): string => `\\u{${(c.codePointAt(0) ?? 0).toString(16).toUpperCase()}}`;
function nodeQuote(real: string): string {
  const cs = Array.from(real);
  let marks = 0;
  return cs
    .map((c, i) => {
      if (/\p{M}/u.test(c)) {
        marks += 1;
        return marks > 3 ? nodeEscape(c) : c;
      }
      marks = 0;
      if (NODE_HIDDEN.test(c)) return nodeEscape(c);
      if (c === '\\' && cs[i + 1] === 'u' && cs[i + 2] === '{') return nodeEscape(c);
      return c;
    })
    .join('');
}

/** A small, seeded generator, so a failure can be run again. */
function rng(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** What the user sees, with which spans are marked as escapes. */
const shownWithMarks = (pieces: readonly Piece[]): string => JSON.stringify(pieces.map((p) => [p.escape, p.text]));

describe('displayed paths stay one-to-one (section 7 item 11)', () => {
  // Pieces of names that make look-alikes: the escape syntax whole and in parts, the
  // characters those escapes stand for, marks, a lone surrogate.
  const NAME_CHARS = [
    'a',
    'x',
    'u',
    '{',
    '}',
    '2',
    'E',
    '.',
    ' ',
    'u{202E}',
    'u{5C}',
    'u{D800}',
    'u{301}',
    'u{41}',
    RLO,
    '\u{200D}',
    '\u{0301}',
    '\u{2800}',
    '\u{D800}',
    '\u{3164}',
  ];
  for (const style of ['windows', 'posix'] as const) {
    it(`two different real paths never render the same, in the path box or in a summary (${style})`, () => {
      setPathStyle(style);
      try {
        const rand = rng(style === 'windows' ? 0x5eed1 : 0x5eed2);
        // On Windows a name cannot hold a backslash (it is a separator); elsewhere it can.
        const chars = style === 'windows' ? NAME_CHARS : [...NAME_CHARS, '\\', '\\', '\\'];
        const pick = (xs: readonly string[]): string => xs[Math.floor(rand() * xs.length)] ?? '';
        // A path as its pieces: a root, then names and separators.
        // Names often start with an escape-like piece, the case a separator can turn into an escape.
        const name = (): string[] => [
          rand() < 0.4 ? pick(['u{202E}', 'u{D800}', 'u{301}', 'u{5C}']) : pick(chars),
          ...Array.from({ length: Math.floor(rand() * 4) }, () => pick(chars)),
        ];
        const pieces = (): string[] => {
          const out = [style === 'windows' ? 'C:/' : '/', ...name()];
          for (let k = Math.floor(rand() * 3); k > 0; k--) out.push('/', ...name());
          return out;
        };
        // The characters some of the escape-like pieces stand for.
        const REAL: Record<string, string> = { 'u{202E}': RLO, 'u{D800}': '\u{D800}', 'u{301}': '\u{0301}', 'u{5C}': '\\' };
        // Near look-alikes: one piece changed, from or into a separator too; or a separator
        // and the escape-like piece after it folded into the one real character it reads as.
        const mutate = (p: readonly string[]): string[] => {
          const out = [...p];
          const folds = out.flatMap((x, i) => (x === '/' && (out[i + 1] ?? '') in REAL ? [i] : []));
          if (folds.length > 0 && rand() < 0.5) {
            const i = folds[Math.floor(rand() * folds.length)] ?? 0;
            const real = REAL[out[i + 1] ?? ''] ?? '';
            if (style !== 'windows' || real !== '\\') out.splice(i, 2, real);
            return out;
          }
          const i = 1 + Math.floor(rand() * (out.length - 1));
          out[i] = rand() < 0.3 ? '/' : pick(chars);
          return out;
        };
        const render = (real: string): [string, string] => {
          const q = nodeQuote(real);
          const box = displayPath(q);
          const summary = proseParts(nativePathsIn(`Read ${q} now`, [q]));
          return [shownWithMarks(merge([...box.head, ...box.middle, ...box.tail])), shownWithMarks(summary)];
        };
        let compared = 0;
        for (let n = 0; n < 4000; n++) {
          const pa = pieces();
          const a = pa.join('');
          const b = (rand() < 0.7 ? mutate(pa) : pieces()).join('');
          // A path with an empty name is not a real path.
          if (a === b || b.includes('//') || b.endsWith('/') || (style === 'windows' && !b.startsWith('C:/'))) continue;
          const [boxA, sumA] = render(a);
          const [boxB, sumB] = render(b);
          expect(boxA, `${JSON.stringify(a)} and ${JSON.stringify(b)} in the path box`).not.toBe(boxB);
          expect(sumA, `${JSON.stringify(a)} and ${JSON.stringify(b)} in a summary`).not.toBe(sumB);
          compared++;
        }
        expect(compared).toBeGreaterThan(3000);
      } finally {
        setPathStyle('posix');
      }
    });
  }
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

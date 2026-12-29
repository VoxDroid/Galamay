/**
 * Turning untrusted strings into safe, readable text: the same rules as the
 * desktop app (apps/desktop/src/lib/text.ts).
 *
 * Text that came from the AI, the engine or the disk (paths, summaries,
 * reasons, errors, raw exchanges) is only ever rendered as text nodes. On top
 * of that, characters that are invisible or that change the reading direction
 * are shown as visible escapes such as \u{202E}, kept apart from the text as
 * pieces so the panel can set them in the accent colour, and so `\u{202E}`
 * cannot be mistaken for a backslash and a folder name.
 */

/** A run of displayed text: plain text, or the escape of a hidden character. */
export interface Piece {
  text: string;
  escape: boolean;
}

export const hex = (c: string): string => `\\u{${Number(c.codePointAt(0)).toString(16).toUpperCase()}}`;

/**
 * Never shown as themselves, whatever the text (protocol section 7 item 11,
 * the same set the node and the engine escape): controls (Cc), format
 * characters (Cf: direction controls, zero-width space, non-joiner and
 * joiner, word joiner, the byte order mark, soft hyphen, tags), line and
 * paragraph separators, the blank-looking letters U+115F, U+1160, U+3164,
 * U+FFA0 and U+2800, every other character Unicode says to draw as nothing
 * (the variation selectors, but see `keepsForm`), and an unpaired surrogate
 * (Cs), which is no character
 * at all. In prose, line breaks and tabs are kept for layout and handled
 * apart.
 */
const HIDDEN = /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u{2800}]/u;

/**
 * What the engine and the node write as an escape in their own text
 * (section 7 item 11): everything in `HIDDEN`, a combining mark (the fourth
 * or later in a row), and a part of a name that is not valid Unicode, from
 * `\u{D800}` to `\u{DFFF}`.
 */
const ENGINE_HIDDEN = /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{M}\p{Default_Ignorable_Code_Point}\u{2800}]/u;

/** An escape as the engine writes it. */
const ENGINE_ESCAPE = /(\\u\{[0-9A-Fa-f]{1,6}\})/;

const MARK = /\p{M}/u;

/** A symbol that has an emoji form: an emoji that is not a letter. */
const SYMBOL = /^(?!\p{L})\p{Emoji}$/u;
const KEYCAP_BASE = /^[0-9#*]$/;

/**
 * Whether `c`, between `before` and `after`, is a variation selector that is
 * shown as it is: the one U+FE0E or U+FE0F directly after a symbol with an
 * emoji form, which picks how that symbol is drawn; after a digit, `#` or `*`
 * only in a keycap (U+20E3 follows). The same rule as the engine's.
 */
function keepsForm(before: string | undefined, c: string, after: string | undefined): boolean {
  return (c === '\uFE0E' || c === '\uFE0F') && before !== undefined && SYMBOL.test(before) && (!KEYCAP_BASE.test(before) || after === '\u20E3');
}

/** More than this many combining marks in a row are escaped. */
const MAX_MARKS = 3;

/**
 * The character an engine escape stands for, if it is one the engine
 * escapes. The engine also writes a backslash that comes right before `u{`
 * as `\u{5C}`, so that `\u{` in its text always starts an escape (protocol
 * section 7 item 11).
 */
function engineEscaped(token: string): string | null {
  const cp = Number.parseInt(token.slice(3, -1), 16);
  if (!Number.isInteger(cp) || cp > 0x10ffff) return null;
  // A code from D800 to DFFF is a part of a name that is not valid Unicode; it is kept as that code unit.
  const c = cp >= 0xd800 && cp <= 0xdfff ? String.fromCharCode(cp) : String.fromCodePoint(cp);
  return c === '\\' || ENGINE_HIDDEN.test(c) ? c : null;
}

/**
 * The same rule for text shown here: a plain backslash right before `u{` is
 * shown as the escape `\u{5C}`, so text that only looks like an escape is
 * never taken for one. `us` holds one character per piece.
 */
function markBackslashes(us: Piece[]): Piece[] {
  return us.map((u, i) => {
    const a = us[i + 1];
    const b = us[i + 2];
    return !u.escape && u.text === '\\' && a?.escape === false && a.text === 'u' && b?.escape === false && b.text === '{'
      ? { text: hex('\\'), escape: true }
      : u;
  });
}

/** Joins neighbouring plain runs; escapes stay one piece each. */
export function merge(units: readonly Piece[]): Piece[] {
  const out: Piece[] = [];
  for (const u of units) {
    const last = out.at(-1);
    if (last && !last.escape && !u.escape) last.text += u.text;
    else out.push({ ...u });
  }
  return out;
}

/** The pieces as plain text, as a screen reader or a copy would give it. */
export function piecesText(pieces: readonly Piece[]): string {
  return pieces.map((p) => p.text).join('');
}

const segmenter = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

/** The user-perceived characters of a string. */
export function graphemes(s: string): string[] {
  return Array.from(segmenter.segment(s), (x) => x.segment);
}

/** Length in characters as people count them (code points). */
export function charCount(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    // A low surrogate is the second half of a character already counted.
    if (c < 0xdc00 || c > 0xdfff) n++;
  }
  return n;
}

type Mode = 'path' | 'prose' | 'raw';

/**
 * Each character as shown, in order: hidden characters (and engine escapes
 * of them) become escape pieces; everything else stays as written.
 */
function units(s: string, mode: Mode): Piece[] {
  const out: Piece[] = [];
  let marks = 0;
  const chars: [string, boolean][] = [];
  s.split(ENGINE_ESCAPE).forEach((part, i) => {
    const c = i % 2 === 1 ? engineEscaped(part) : null;
    if (c !== null) chars.push([c, true]);
    else for (const ch of part) chars.push([ch, false]);
  });
  // A neighbour as it stands in the text; an escape of the engine's is no symbol.
  const plain = (i: number): string | undefined => (chars[i]?.[1] === false ? chars[i][0] : undefined);
  chars.forEach(([c, fromEngine], i) => {
    if (mode !== 'path' && (c === '\n' || c === '\t') && !fromEngine) {
      marks = 0;
      out.push({ text: c, escape: false });
      return;
    }
    if (fromEngine || (HIDDEN.test(c) && !keepsForm(plain(i - 1), c, plain(i + 1)))) {
      marks = 0;
      out.push({ text: hex(c), escape: true });
    } else if (MARK.test(c)) {
      marks += 1;
      out.push(marks > MAX_MARKS ? { text: hex(c), escape: true } : { text: c, escape: false });
    } else {
      marks = 0;
      out.push({ text: c, escape: false });
    }
  });
  return markBackslashes(out);
}

/**
 * Prose from the AI, the engine or the user (a summary, a reason, an error).
 * Line breaks and tabs stay, carriage returns go, every other hidden
 * character becomes an escape (the zero-width joiner and non-joiner too, as
 * the engine writes them). A run of empty lines becomes one.
 *
 * With `flat`, the prose is shown on one line, as the desktop app does
 * (apps/desktop/src/lib/text.ts): hidden characters are escaped first, then
 * in the plain text only, every run of `FLAT_SPACE` becomes one space and
 * the ends are trimmed. A hidden character such as U+2028, U+2029, U+FEFF or
 * U+000B is an escape by then, so it is never turned into a space.
 */
export function proseParts(s: string, flat = false): Piece[] {
  const tidy = s.replace(/\r\n?/g, '\n').replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, '\n\n');
  const parts = merge(units(tidy, 'prose'));
  if (!flat) return parts;
  const out = parts.map((x) => (x.escape ? x : { text: x.text.replace(FLAT_SPACE, ' '), escape: false }));
  const first = out.at(0);
  const last = out.at(-1);
  if (first && !first.escape) first.text = first.text.replace(LEADING_SPACE, '');
  if (last && !last.escape) last.text = last.text.replace(TRAILING_SPACE, '');
  return out.filter((x) => x.text !== '');
}

/**
 * The white space flattened on one line: the line break and the tab (the
 * only controls prose keeps plain; a carriage return is already dropped) and
 * the space separators (Zs: the space, the no-break space U+00A0, U+1680,
 * U+2000 to U+200A, U+202F, U+205F and U+3000). The other characters `\s`
 * matches (U+000B, U+000C, U+2028, U+2029, U+FEFF) are hidden and already
 * escapes, so on the plain text this is the same set as the `\s` the desktop
 * app uses.
 */
const FLAT_SPACE = /[\n\t\p{Zs}]+/gu;
const LEADING_SPACE = /^[\n\t\p{Zs}]+/u;
const TRAILING_SPACE = /[\n\t\p{Zs}]+$/u;

/**
 * The exact text exchanged with the chat (the raw view): nothing is dropped,
 * line breaks and tabs stay, every other hidden character is an escape.
 */
export function rawParts(s: string): Piece[] {
  return merge(units(s, 'raw'));
}

/** One argument of a call as it is shown: a text of several lines as those lines, anything else as JSON. */
export interface ShownArgument {
  name: string;
  value: string;
  lines: boolean;
}

/**
 * The arguments of a call with each text of several lines (a script, a
 * letter) as real lines, so it can be read before it is allowed. Null when
 * there is no such text, or when that would not be exact: the JSON is cut,
 * carries the engine's marks for hidden characters, or does not come out
 * the same when written again (a number too large to hold, an order that
 * changes). Then the JSON itself is shown.
 */
export function shownArguments(json: string): ShownArgument[] | null {
  let v: unknown;
  try {
    v = JSON.parse(json);
  } catch {
    return null;
  }
  if (typeof v !== 'object' || v === null || JSON.stringify(v, null, 2) !== json) return null;
  const all = Object.entries(v).map(([name, x]: [string, unknown]) =>
    typeof x === 'string' && x.includes('\n') ? { name, value: x, lines: true } : { name, value: JSON.stringify(x, null, 2), lines: false },
  );
  return !Array.isArray(v) && all.some((a) => a.lines) ? all : null;
}

/** How this system writes paths; set when the engine reports its system. */
export type PathStyle = 'windows' | 'posix';
let pathStyle: PathStyle = 'posix';

export function setPathStyle(style: PathStyle): void {
  pathStyle = style;
}

/**
 * A path with this system's separators: backslashes on Windows. For display
 * only; what is sent to the engine is never rewritten.
 */
export function nativePath(p: string): string {
  return pathStyle === 'windows' ? p.replace(/\//g, '\\') : p;
}

/** Each character of a path as shown: graphemes, and escapes kept whole. */
function pathUnits(p: string): Piece[] {
  // Separators are turned first, so a `/` that becomes `\` before `u{` is marked as well.
  const raw = markBackslashes(units(p, 'path').map((u) => (u.escape ? u : { text: nativePath(u.text), escape: false })));
  return merge(raw).flatMap((x) => (x.escape ? [x] : graphemes(x.text).map((text) => ({ text, escape: false }))));
}

/**
 * Paths up to this many characters are shown whole, wrapped over as many
 * lines as they need; only a longer one loses its middle, with "Show all"
 * one click away. The same number as the desktop app's (PATH_SHOWN_WHOLE in
 * apps/desktop/src/lib/text.ts), so a path looks the same in both. Ordinary
 * paths are far shorter and are never cut: their middle is the folder chain
 * the user is deciding on.
 */
export const PATH_SHOWN_WHOLE = 160;

/**
 * A path cut for display. All of it stays in the document, so it can be
 * read, searched and copied whole; when `cut` is true only the head and the
 * tail are on screen, with an ellipsis drawn between them, until "Show all".
 */
export interface ShownPath {
  head: Piece[];
  middle: Piece[];
  tail: Piece[];
  cut: boolean;
}

/**
 * The one way a path is shown: this system's separators, every hidden
 * character as an escape, and the middle cut out of a long path so the start
 * and the file name stay in view. An escape is never split.
 */
export function displayPath(p: string, max = Number.POSITIVE_INFINITY): ShownPath {
  // A path the node shortened ends with a note giving its full length
  // (protocol section 7 item 14). It is shown as it came, never expanded,
  // and the note always stays in view after the path.
  const noted = SHORTENED_NOTE.exec(p);
  const note: Piece[] = noted ? [{ text: noted[0], escape: false }] : [];
  const all = pathUnits(noted ? p.slice(0, noted.index) : p);
  if (all.length <= max || max < 5) return { head: merge([...all, ...note]), middle: [], tail: [], cut: false };
  const keep = max - 1;
  const tailN = Math.ceil(keep * 0.55);
  const headN = keep - tailN;
  return {
    head: merge(all.slice(0, headN)),
    middle: merge(all.slice(headN, all.length - tailN)),
    tail: merge([...all.slice(all.length - tailN), ...note]),
    cut: true,
  };
}

/** The node's note at the end of a shortened path, for example "(shortened: 32,000 characters in full)". */
const SHORTENED_NOTE = / \(shortened: [0-9][0-9,]* characters in full\)$/;

const quotedCache = new Map<string, string>();

/**
 * A raw path as the engine quotes it in its text: every hidden character, a
 * fourth combining mark in a row and a backslash before `u{` as escapes.
 */
function engineQuoted(p: string): string {
  let q = quotedCache.get(p);
  if (q === undefined) {
    q = piecesText(units(p, 'path'));
    // Every step's text is checked against the task's paths: each path is quoted once, not once per step.
    if (quotedCache.size >= 4096) quotedCache.clear();
    quotedCache.set(p, q);
  }
  return q;
}

/**
 * Text the engine wrote (a summary, a reason, a step note, an error) with
 * the paths it names in this system's separators, as the desktop app shows
 * it (apps/desktop/src/lib/text.ts). Only the exact paths given, from the
 * same message or task, are touched: as written, without the node's
 * "(shortened: …)" note, and as the engine quotes them with escapes. Every
 * other slash in the text, such as "read/write", stays as it is.
 */
export function nativePathsIn(text: string, paths: readonly (string | null | undefined)[]): string {
  if (pathStyle !== 'windows') return text;
  const forms = new Set<string>();
  for (const p of paths) {
    if (!p?.includes('/')) continue;
    const noted = SHORTENED_NOTE.exec(p);
    for (const form of new Set([p, noted ? p.slice(0, noted.index) : p])) {
      forms.add(form);
      forms.add(engineQuoted(form));
    }
  }
  let out = text;
  for (const f of [...forms].sort((a, b) => b.length - a.length)) {
    if (!f.includes('/') || !out.includes(f)) continue;
    const parts = out.split(f);
    out = parts.reduce((acc, part, i) => (i === 0 ? part : acc + windowsSeparators(f, part) + part), '');
  }
  return out;
}

/**
 * A path as the engine quotes it, with `\` for `/`. A backslash made here
 * that would stand right before `u{` (in the path, or in `after`, the text
 * that follows it) is written as the escape `\u{5C}`, as the engine writes
 * such a backslash, so it can never be read as the start of an escape and
 * the text stays one-to-one (protocol section 7 item 11).
 */
function windowsSeparators(path: string, after: string): string {
  let out = '';
  for (let i = 0; i < path.length; i++) {
    const c = path.charAt(i);
    if (c !== '/') {
      out += c;
      continue;
    }
    const next = (path.slice(i + 1, i + 3) + after.slice(0, 2)).slice(0, 2);
    out += next === 'u{' ? hex('\\') : '\\';
  }
  return out;
}

/** Every path a call names in its effects. */
export function effectPaths(effects: ReadonlyArray<{ path: string } | { from: string; to: string }>): string[] {
  return effects.flatMap((e) => ('from' in e ? [e.from, e.to] : [e.path]));
}

/** A displayed path as plain text, whole. */
export function displayPathText(p: string): string {
  const d = displayPath(p);
  return piecesText([...d.head, ...d.middle, ...d.tail]);
}

/**
 * Prose cut at the end when long: `shown` is on screen, `rest` stays in the
 * document but out of view until "Show all". Never splits a character or an
 * escape.
 */
export function cutEnd(pieces: readonly Piece[], max: number): { shown: Piece[]; rest: Piece[]; cut: boolean } {
  let total = 0;
  for (const p of pieces) total += p.escape ? 1 : charCount(p.text);
  // Graphemes are never more than code points, so a short text needs no segmenting.
  if (total <= max) return { shown: [...pieces], rest: [], cut: false };
  const shown: Piece[] = [];
  const rest: Piece[] = [];
  let left = max;
  for (const p of pieces) {
    if (left <= 0) {
      rest.push(p);
    } else if (p.escape) {
      shown.push(p);
      left -= 1;
    } else {
      const g = graphemes(p.text);
      if (g.length <= left) {
        shown.push(p);
        left -= g.length;
      } else {
        shown.push({ text: g.slice(0, left).join(''), escape: false });
        rest.push({ text: g.slice(left).join(''), escape: false });
        left = 0;
      }
    }
  }
  return rest.length === 0 ? { shown, rest, cut: false } : { shown, rest, cut: true };
}

/**
 * Pieces of a path in groups that end after a separator: each group is drawn
 * as one box, so a line breaks only after a separator, and inside a name only
 * when the name alone is wider than the line.
 */
export function segments(pieces: readonly Piece[]): Piece[][] {
  const out: Piece[][] = [[]];
  for (const p of pieces) {
    if (p.escape) {
      out.at(-1)?.push(p);
      continue;
    }
    p.text.split(/(?<=[\\/])/).forEach((text, i) => {
      if (i > 0) out.push([]);
      out.at(-1)?.push({ text, escape: false });
    });
  }
  // A path that ends in a separator, and no pieces at all, leave an empty group.
  return out.filter((g) => g.some((p) => p.text !== ''));
}

/** The last name of a path: of a folder too, whose path ends in a separator. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter((s) => s !== '').at(-1) ?? path;
}

/**
 * The folder a list of paths has in common, with the rest of each path, so a
 * list names the folder once. Null when they share no folder below the root
 * or there is only one.
 */
export function commonFolder(paths: readonly string[]): { folder: string; names: string[] } | null {
  if (paths.length < 2) return null;
  const parts = paths.map((p) => p.split(/(?<=[\\/])/));
  const [first = []] = parts;
  let n = 0;
  // The last part of each path is its own name, never part of the common folder.
  while (parts.every((p) => n < p.length - 1 && p[n] === first[n])) n++;
  const folder = first.slice(0, n).join('').replace(/(?<=.)[\\/]$/, '');
  // Nothing, "/" or "C:" says nothing: then each path is shown whole.
  if (/^([A-Za-z]:|[\\/])?$/.test(folder)) return null;
  return { folder, names: parts.map((p) => p.slice(n).join('')) };
}

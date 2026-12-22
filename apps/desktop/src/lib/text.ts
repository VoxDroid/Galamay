// Turning untrusted strings into safe, readable text, and the plain-language
// words the app uses for tools, states and risks.
//
// Untrusted strings (paths, summaries, goals, reasons, file names) are only
// ever rendered as text nodes. On top of that, characters that are invisible
// or that change the reading direction are shown as visible escapes such as
// \u{202E}, kept apart from the text as pieces so they can be set in the
// accent colour, in a path box and in prose alike. The rules are the same as
// in the browser extension (apps/extension/src/ui/lib/visible.ts); the table
// in test/fixtures/visible-table.json holds both apps to them.

import type { LastRun, When, CallPreview, CheckLine, CommandClass, EffectOp, HistoryState, PageState, PathStyle, Risk, SiteMode, StepStatus } from './types.ts';

const hex = (c: string): string => `\\u{${(c.codePointAt(0) ?? 0).toString(16).toUpperCase()}}`;

/**
 * Characters never shown as themselves, as the engine escapes them (protocol
 * section 7 item 11): controls (including line breaks), format characters
 * (direction controls, zero-width characters and joiners, the byte order
 * mark, soft hyphen, tags), line and paragraph separators, blank-looking
 * letters, every other character Unicode says to draw as nothing (the
 * variation selectors, but see `keepsForm`), and an unpaired surrogate, which
 * is no character at all. In
 * prose, line breaks and tabs are kept for layout and handled apart.
 * Combining marks past the third in a row are escaped too, below.
 */
const HIDDEN = /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{Default_Ignorable_Code_Point}\u{2800}]/u;

/**
 * What the engine writes as an escape in its own text (section 7 item 11):
 * everything in `HIDDEN`, a combining mark (the fourth or later in a row),
 * and a part of a name that is not valid Unicode, `\u{D800}` to `\u{DFFF}`.
 */
const ENGINE_HIDDEN = /[\p{Cc}\p{Cf}\p{Cs}\p{Zl}\p{Zp}\p{M}\p{Default_Ignorable_Code_Point}\u{2800}]/u;

/** Text in the form of an escape, as the engine writes one. */
const ENGINE_ESCAPE = /(\\u\{[0-9A-Fa-f]{1,6}\})/;

/** More than this many combining marks in a row are escaped. */
const MAX_MARKS = 3;

const MARK = /\p{M}/u;
const BACKSLASH = 0x5c;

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

/** A run of displayed text: plain text, or the escape of a hidden character. */
export interface Piece {
  text: string;
  escape: boolean;
}

/**
 * Each character of text that did not come from the engine, with every
 * character the engine would escape escaped the same way: the hidden
 * characters above, an unpaired surrogate as its code unit (`\u{D800}` to
 * `\u{DFFF}`), and a combining mark that is the fourth or later in a row.
 * With `backslash`, a backslash directly before `u{` is written as
 * `\u{5C}`, so in the result `\u{` always starts an escape, as in the
 * engine's own text.
 */
function escapeUnits(s: string, backslash: boolean): Piece[] {
  const chars = Array.from(s);
  const out: Piece[] = [];
  let marks = 0;
  chars.forEach((c, i) => {
    const mark = MARK.test(c);
    marks = mark ? marks + 1 : 0;
    const hidden =
      (HIDDEN.test(c) && !keepsForm(chars[i - 1], c, chars[i + 1])) ||
      (mark && marks > MAX_MARKS) ||
      (backslash && c.codePointAt(0) === BACKSLASH && chars[i + 1] === 'u' && chars[i + 2] === '{');
    out.push(hidden ? { text: hex(c), escape: true } : { text: c, escape: false });
  });
  return out;
}

/** The pieces as plain text, as a screen reader or a copy would give it. */
export function piecesText(pieces: readonly Piece[]): string {
  return pieces.map((x) => x.text).join('');
}

/** A name or other short text that did not come from the engine, with every hidden character made visible. */
export function visiblePath(s: string): string {
  return piecesText(escapeUnits(s, true));
}

/** How this system writes paths; set from the app's snapshot. */
let pathStyle: PathStyle = 'posix';

export function setPathStyle(style: PathStyle): void {
  pathStyle = style;
}

/** Whether Galamay runs on Windows. */
export function onWindows(): boolean {
  return pathStyle === 'windows';
}

/** A separator that, written as a backslash, would stand right before `u{`. */
const SEPARATOR_BEFORE_ESCAPE = /\/(?=u\{)/g;

/**
 * A path with this system's separators: backslashes on Windows. For display
 * only; what is sent to the engine is never rewritten. A backslash written
 * for a separator right before `u{` would read as the start of an escape, so
 * it is written as the escape `\u{5C}` itself: a folder `x` holding a file
 * named `u{202E}a` shows as `x\u{5C}u{202E}a`, never like a file whose name
 * holds the real character, `x\\u{202E}a`.
 */
export function nativePath(p: string): string {
  return pathStyle === 'windows' ? p.replace(SEPARATOR_BEFORE_ESCAPE, '\\u{5C}').replace(/\//g, '\\') : p;
}

/**
 * A path that did not come from the engine (the data folder, a folder the
 * user typed or picked) in the form the engine shows paths: `/` between
 * names, and every hidden character escaped as the engine escapes it, so it
 * is shown exactly like a path from the engine.
 */
export function shownPath(raw: string): string {
  return visiblePath(pathStyle === 'windows' ? raw.replace(/\\/g, '/') : raw);
}

/**
 * Whether a location is a full path on this system, as the engine asks of a
 * tool server's program and start folder: a drive or a network share on
 * Windows, a leading `/` elsewhere.
 */
export function isFullPath(p: string): boolean {
  return pathStyle === 'windows' ? /^(?:[A-Za-z]:[\\/]|\\\\[^\\/]+[\\/][^\\/]+)/u.test(p) : p.startsWith('/');
}

/**
 * How an address typed for a tool server is reached, or what is wrong with it. As the engine checks it: `https`
 * or `wss`, and `http` or `ws` only to this computer. `wss` and `ws` mean a WebSocket.
 */
export function serverAddress(raw: string): { kind: 'http' | 'websocket' } | { error: string } {
  let url: URL;
  try {
    url = new URL(raw.trim());
  } catch {
    return { error: 'The address is not a valid URL. Type it in full, such as https://example.com/mcp or wss://example.com/mcp.' };
  }
  const host = url.hostname.replace(/^\[|\]$/gu, '').toLowerCase();
  const local = host === 'localhost' || host === '::1' || /^127(?:\.\d{1,3}){3}$/u.test(host);
  switch (url.protocol) {
    case 'https:':
      return { kind: 'http' };
    case 'wss:':
      return { kind: 'websocket' };
    case 'http:':
      return local ? { kind: 'http' } : { error: 'A server on another computer must use https, so what is sent to it cannot be read on the way.' };
    case 'ws:':
      return local ? { kind: 'websocket' } : { error: 'A server on another computer must use wss, so what is sent to it cannot be read on the way.' };
    default:
      return { error: 'The address must start with https:// or wss://.' };
  }
}

/** A program typed by name alone, such as `node`: no folder and no drive in it. */
export function isBareProgramName(p: string): boolean {
  const name = p.trim();
  return name !== '' && !['/', ':', String.fromCharCode(92)].some((c) => name.includes(c));
}

/** Why a tool server's program cannot be used as typed: it is not a full path. With an example for this system. */
export function programNotFullPath(): string {
  const example = pathStyle === 'windows' ? 'C:\\Program Files\\nodejs\\node.exe' : '/usr/local/bin/node';
  return `The program must be given with its full path, such as ${example}. A name alone, such as node, is not looked up in PATH, so Galamay could not start it.`;
}

/** The same for the folder a tool server starts in. */
export function startFolderNotFullPath(): string {
  const example = pathStyle === 'windows' ? 'C:\\Projects\\notes' : '/home/projects/notes';
  return `The folder it starts in must be given with its full path, such as ${example}.`;
}

/** A folder as a person would type it on this system. */
export function exampleFolder(): string {
  if (pathStyle === 'windows') return 'C:\\Users\\you\\Documents';
  return /Mac/u.test(navigator.userAgent) ? '/Users/you/Documents' : '/home/you/Documents';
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

/**
 * The character an escape in the engine's text stands for, if it is one the
 * engine escapes, or null. Anything else only looks like an escape (`\u{41}`,
 * `\u{110000}`) and is text. The engine writes a backslash that comes right
 * before `u{` as `\u{5C}`, so in its text `\u{` always starts an escape.
 */
function engineEscaped(token: string): string | null {
  const cp = Number.parseInt(token.slice(3, -1), 16);
  if (!Number.isInteger(cp) || cp > 0x10ffff) return null;
  // A code from D800 to DFFF is a part of a name that is not valid Unicode; it is kept as that code unit.
  const c = cp >= 0xd800 && cp <= 0xdfff ? String.fromCharCode(cp) : String.fromCodePoint(cp);
  return c === '\\' || ENGINE_HIDDEN.test(c) ? c : null;
}

/**
 * A plain backslash right before `u{` is shown as the escape `\u{5C}`, so
 * text that only looks like an escape is never taken for one. `us` holds one
 * character per piece.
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

/**
 * Each character of text from the engine as shown, in order: escapes the
 * engine wrote are marked and written in its own form (upper case, no
 * leading zeros), every hidden character is escaped, and a plain backslash
 * before `u{` is marked as `\u{5C}`. In prose, line breaks and tabs stay as
 * they are.
 */
function units(s: string, prose: boolean): Piece[] {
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
    if (prose && (c === '\n' || c === '\t') && !fromEngine) {
      marks = 0;
      out.push({ text: c, escape: false });
    } else if (fromEngine || (HIDDEN.test(c) && !keepsForm(plain(i - 1), c, plain(i + 1)))) {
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

/** Each character of a path as shown: graphemes, and escapes kept whole. */
function pathUnits(p: string): Piece[] {
  // Separators are turned first, so a `/` that becomes `\` before `u{` is marked as well.
  const turned = units(p, false).map((u) => (u.escape || u.text !== '/' || pathStyle !== 'windows' ? u : { text: '\\', escape: false }));
  return merge(markBackslashes(turned)).flatMap((x) => (x.escape ? [x] : graphemes(x.text).map((text) => ({ text, escape: false }))));
}

/**
 * Paths up to this many characters are shown whole, wrapped over as many
 * lines as they need (about three in an approval card); only a longer one
 * loses its middle, with "Show all" one click away. Ordinary paths are far
 * shorter, so they are never cut: their middle is the folder chain the user
 * is deciding on. The engine's own bound on what it sends (512) is a
 * different thing and is not changed here.
 */
export const PATH_SHOWN_WHOLE = 160;

/**
 * The one way a path is shown: this system's separators, and every hidden
 * character as an escape kept apart from the text, so `\u{202E}` cannot be
 * mistaken for a folder name after a backslash. Long paths lose their middle
 * so the start and the file name stay in view; an escape is never split.
 */
export function displayPath(p: string, max = Number.POSITIVE_INFINITY): { pieces: Piece[]; cut: boolean } {
  const all = pathUnits(p);
  if (all.length <= max || max < 5) return { pieces: merge(all), cut: false };
  const keep = max - 1;
  const tail = Math.ceil(keep * 0.55);
  const head = keep - tail;
  return {
    pieces: merge([...all.slice(0, head), { text: '\u{2026}', escape: false }, ...all.slice(all.length - tail)]),
    cut: true,
  };
}

/**
 * The engine shows a path longer than it allows with its middle cut and a
 * note at the end giving the full length (protocol section 7 item 14). The
 * note is read apart from the path, so it is never cut or taken for part of
 * a name. The path itself cannot be expanded again.
 */
const SHORTENED = / \(shortened: ([\d,]+) characters in full\)$/;

export function splitShortened(p: string): { path: string; fullLength: string | null } {
  const m = SHORTENED.exec(p);
  return m ? { path: p.slice(0, m.index), fullLength: m[1] ?? null } : { path: p, fullLength: null };
}

/** A displayed path as plain text. */
export function displayPathText(p: string, max?: number): string {
  return piecesText(displayPath(p, max).pieces);
}

/**
 * Prose from the engine that names known paths (a summary, a reason), with
 * those paths in this system's separators. Only the exact paths given are
 * touched, in the form the engine shows them (a path that did not come from
 * the engine is turned into that form first), so other slashes in the text
 * stay as they are.
 */
export function nativePathsIn(text: string, paths: readonly (string | null | undefined)[]): string {
  if (pathStyle !== 'windows') return text;
  // Each form a path may be written in, and the path in the engine's form.
  const forms = new Map<string, string>();
  for (const p of paths) {
    if (!p) continue;
    for (const form of [p, splitShortened(p).path, shownPath(p)]) {
      if (form.includes('/')) forms.set(form, form);
    }
    // A path the app wrote itself with backslashes only (the engine always
    // writes `/`) is shown as the engine would show it, so it reads the
    // same as everywhere else.
    if (p.includes('\\') && !p.includes('/')) forms.set(p, shownPath(p));
  }
  let out = text;
  for (const [f, path] of [...forms].sort((a, b) => b[0].length - a[0].length)) {
    if (!path.includes('/') || !out.includes(f)) continue;
    const parts = out.split(f);
    out = parts.reduce((acc, part, i) => (i === 0 ? part : acc + windowsSeparators(path, part) + part), '');
  }
  return out;
}

/** The last part of a path in the engine's form, '' for a drive or the root. An escape in a name stays whole. */
function lastPart(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1);
}

/**
 * What a call would do, in the few words the arm's tag has room for: the
 * engine's summary with every known path cut to its name, and a move or copy
 * that keeps the name told by the folder it goes into. It leaves out where
 * the files are, so it never stands where something is allowed.
 */
export function tagWords(call: Pick<CallPreview, 'summary' | 'effects'>): string {
  const only = call.effects.length === 1 ? call.effects[0] : undefined;
  if (only && (only.op === 'move' || only.op === 'copy') && only.from && only.to) {
    const from = splitShortened(shownPath(only.from)).path;
    const to = splitShortened(shownPath(only.to)).path;
    const name = lastPart(to);
    const folder = lastPart(to.slice(0, Math.max(0, to.lastIndexOf('/'))));
    if (from !== to && name !== '' && folder !== '' && lastPart(from) === name) return `${OP_WORDS[only.op]} ${name} into ${folder}`;
  }
  const names = new Map<string, string>();
  for (const p of call.effects.flatMap((e) => [e.path, e.from, e.to])) {
    if (!p) continue;
    for (const form of [p, splitShortened(p).path, shownPath(p)]) {
      const name = lastPart(form);
      if (name !== '' && name !== form) names.set(form, name);
    }
  }
  let out = call.summary;
  for (const [form, name] of [...names].sort((a, b) => b[0].length - a[0].length)) out = out.split(form).join(name);
  return out;
}

/**
 * A path in the engine's form with `\` for `/`. A backslash made here that
 * would stand right before `u{` (in the path, or in `after`, the text that
 * follows it) is written as the escape `\u{5C}`, as the engine writes such a
 * backslash, so it can never be read as the start of an escape and the text
 * stays one-to-one (protocol section 7 item 11).
 */
function windowsSeparators(path: string, after: string): string {
  let out = '';
  for (let i = 0; i < path.length; i++) {
    const c = path[i] ?? '';
    if (c !== '/') {
      out += c;
      continue;
    }
    const next = (path.slice(i + 1, i + 3) + after.slice(0, 2)).slice(0, 2);
    out += next === 'u{' ? hex('\\') : '\\';
  }
  return out;
}

/**
 * Prose from the AI, the engine or the app (a goal, a summary, a reason, an
 * error), as pieces. Line breaks and tabs stay, carriage returns become line
 * breaks, and a run of empty lines becomes one. Every other hidden character
 * is an escape, the zero-width joiners included, as the engine writes them;
 * the escapes the engine already wrote are marked, never escaped twice; and
 * a backslash before `u{` that does not start one is marked as `\u{5C}`.
 * With `flat`, line breaks and runs of white space become one space, after
 * the hidden characters are escaped, so none of them is turned into a space.
 */
export function proseParts(s: string, flat = false): Piece[] {
  const tidy = s.replace(/\r\n?/g, '\n').replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, '\n\n');
  const parts = merge(units(tidy, true));
  if (!flat) return parts;
  const out = parts.map((x) => (x.escape ? x : { text: x.text.replace(/\s+/gu, ' '), escape: false }));
  const first = out.at(0);
  const last = out.at(-1);
  if (first && !first.escape) first.text = first.text.trimStart();
  if (last && !last.escape) last.text = last.text.trimEnd();
  return out.filter((x) => x.text !== '');
}

/** Prose as shown, as plain text. */
export function visibleProse(s: string): string {
  return piecesText(proseParts(s));
}

/**
 * Prose cut at the end when long: `shown` is on screen, `rest` is out of
 * view until "Show all". Never splits a character or an escape; an escape
 * counts as one character.
 */
export function cutEnd(pieces: readonly Piece[], max: number): { shown: Piece[]; rest: Piece[]; cut: boolean } {
  let total = 0;
  for (const p of pieces) total += p.escape ? 1 : graphemes(p.text).length;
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
  return { shown, rest, cut: true };
}

/** One line: line breaks and runs of white space become one space. */
export function oneLine(s: string): string {
  return s.replace(/\s+/gu, ' ').trim();
}

const segmenter = new Intl.Segmenter(undefined, { granularity: 'grapheme' });

/** The user-perceived characters of a string. */
export function graphemes(s: string): string[] {
  return Array.from(segmenter.segment(s), (x) => x.segment);
}

/** Length in characters as people count them (code points). */
export function charCount(s: string): number {
  return Array.from(s).length;
}

/**
 * Cuts the middle out of a long string so both ends stay visible: the start
 * of a path and its file name. Never splits a character.
 */
export function middleTruncate(s: string, max: number): { text: string; cut: boolean } {
  const g = graphemes(s);
  if (g.length <= max || max < 5) return { text: s, cut: false };
  const keep = max - 1;
  const tail = Math.ceil(keep * 0.55);
  const head = keep - tail;
  return { text: `${g.slice(0, head).join('')}\u{2026}${g.slice(g.length - tail).join('')}`, cut: true };
}

export function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString('en')} ${n === 1 ? one : many}`;
}

/** A size in bytes, in the largest unit that keeps it at 1 or more. */
export function size(bytes: number): string {
  if (bytes < 1024) return plural(bytes, 'byte', 'bytes');
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u += 1;
  }
  const shown = v < 10 ? v.toLocaleString('en', { maximumFractionDigits: 1 }) : Math.round(v).toLocaleString('en');
  return `${shown} ${units[u] ?? 'TB'}`;
}

/** What a folder holds, in one sentence. */
export function folderContentsLine(c: { files: number; folders: number; bytes: number; complete: boolean }): string {
  if (c.files === 0 && c.folders === 0) return c.complete ? 'The folder is empty.' : 'No files were counted before Galamay stopped counting.';
  const parts = `${plural(c.files, 'file', 'files')} and ${plural(c.folders, 'folder', 'folders')}`;
  return c.complete ? `${parts}, ${size(c.bytes)} in total.` : `At least ${parts}, at least ${size(c.bytes)}.`;
}

/** The notice for a chat reply too long to read. */
export function replyTooLargeText(chars: number, limit: number): string {
  return `A reply in a chat was too long for Galamay to read: it has ${chars.toLocaleString('en')} characters and the limit is ${limit.toLocaleString('en')}. Nothing in it was run, and Galamay told the AI in that chat.`;
}

/** Why a pairing code stopped working, in the app's words. */
export function pairingClosedText(closed: { cause: string; reason: string }): string {
  switch (closed.cause) {
    case 'unfinished':
      return 'The browser started pairing with this code but did not finish, so the code is used up. Any earlier pairing still works.';
    case 'attempts':
      return 'All five tries with this code failed or did not finish, so the code no longer works.';
    case 'locked':
      return 'Pairing was locked after several wrong codes, so this code no longer works.';
    case 'expired':
      return 'The code ran out of time.';
    case 'replaced':
      return 'A newer code replaced this one.';
    case 'cancelled':
      return 'Pairing was cancelled.';
    case 'paired':
      return 'A browser paired with this code.';
    case 'error':
      return `The code was right, but Galamay could not finish pairing. ${closed.reason}`;
    default:
      return closed.reason;
  }
}

/** "1:47" for a number of milliseconds left. */
export function countdown(ms: number): string {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${String(Math.floor(s / 60))}:${String(s % 60).padStart(2, '0')}`;
}

/** The ports a process listens on, each once: `port 8765` or `ports 5173, 24678`. */
export function portsText(ports: readonly { port: number }[]): string {
  const each = [...new Set(ports.map((p) => p.port))];
  return `${each.length === 1 ? 'port' : 'ports'} ${each.join(', ')}`;
}

/** A length of time in words: "9 min 57 s", "2 h 5 min", "12 s". */
export function duration(ms: number): string {
  const s = Math.floor(Math.max(0, ms) / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  if (h > 0) return `${String(h)} h ${String(m)} min`;
  if (m > 0) return `${String(m)} min ${String(r)} s`;
  return `${String(r)} s`;
}

/** How far a call is, as its server reported: "3 of 10" with a total, "3 done" without. */
export function progressText(p: { done: number; total?: number | null }): string {
  const n = (x: number): string => x.toLocaleString('en');
  return p.total != null && p.total > 0 ? `${n(Math.min(p.done, p.total))} of ${n(p.total)}` : `${n(p.done)} done`;
}

/** The share done, from 0 to 1, or null when the server gave no total. */
export function progressFraction(p: { done: number; total?: number | null }): number | null {
  return p.total != null && p.total > 0 ? Math.max(0, Math.min(1, p.done / p.total)) : null;
}

/** Whether a tool belongs to a connected tool server, whose running call can be stopped on its own. */
export function isServerTool(tool: string | null | undefined): boolean {
  return tool?.startsWith('mcp.') === true;
}

/** A pairing code as two groups of three digits. */
export function codeGroups(code: string): [string, string] {
  return [code.slice(0, 3), code.slice(3)];
}

const timeFmt = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
const dateFmt = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', year: 'numeric' });

/** "Today 14:02", "Yesterday 09:15" or "3 Dec 2026 09:15". */
export function when(secs: number, now: Date = new Date()): string {
  const d = new Date(secs * 1000);
  if (Number.isNaN(d.getTime())) return 'unknown time';
  const day = (x: Date): number => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 86_400_000);
  const t = timeFmt.format(d);
  if (diff === 0) return `Today ${t}`;
  if (diff === 1) return `Yesterday ${t}`;
  return `${dateFmt.format(d)} ${t}`;
}

/** The same for a time in milliseconds since 1970, as the pairing records them. */
export function whenMs(ms: number, now: Date = new Date()): string {
  return when(ms / 1000, now);
}

/**
 * The paired browser in words: "Chrome 131 on Windows". The three parts are
 * the extension's own words, so each is shown as text with hidden characters
 * made visible. Null when the extension did not say.
 */
export function browserText(client: { browser: string; browser_version?: string | null; platform?: string | null } | null | undefined): string | null {
  const clean = (s: string | null | undefined): string => oneLine(visibleProse(s ?? ''));
  const browser = clean(client?.browser);
  if (browser === '') return null;
  const version = clean(client?.browser_version);
  const platform = clean(client?.platform);
  return `${browser}${version ? ` ${version}` : ''}${platform ? ` on ${platform}` : ''}`;
}

/**
 * The paired extension's origin in friendly words: the browser family and a short id, such as
 * "Chrome or Edge, id abcdefgh" or "Firefox, id 1a2b3c4d". The engine accepts `chrome-extension://<id>`
 * and `moz-extension://<uuid>`. Any other text is shown as it is, with hidden characters made visible.
 */
export function originText(origin: string): string {
  const m = /^(chrome-extension|moz-extension):\/\/([A-Za-z0-9-]+)$/.exec(origin);
  if (!m) return oneLine(visiblePath(origin));
  const browser = m[1] === 'moz-extension' ? 'Firefox' : 'Chrome or Edge';
  return `${browser}, id ${(m[2] as string).slice(0, 8)}`;
}

/** A tool, in words and with its glyph. Unknown tools show their name. */
export function toolInfo(tool: string): { words: string; glyph: ToolGlyph; known: boolean } {
  const known = TOOLS[tool];
  if (known) return { ...known, known: true };
  if (tool.startsWith('mcp.')) return { words: "A tool server's tool", glyph: 'running', known: true };
  return { words: oneLine(visiblePath(tool)) || 'Unknown tool', glyph: 'file', known: false };
}

type ToolGlyph = 'list' | 'file' | 'read' | 'mkdir' | 'write' | 'copy' | 'move' | 'delete' | 'running' | 'stop';

const TOOLS: Record<string, { words: string; glyph: ToolGlyph } | undefined> = {
  'fs.list': { words: 'List a folder', glyph: 'list' },
  'fs.stat': { words: 'Look at a file', glyph: 'file' },
  'fs.read': { words: 'Read a file', glyph: 'read' },
  'fs.mkdir': { words: 'Create a folder', glyph: 'mkdir' },
  'fs.write': { words: 'Write a file', glyph: 'write' },
  'fs.copy': { words: 'Copy a file', glyph: 'copy' },
  'fs.move': { words: 'Move or rename', glyph: 'move' },
  'fs.delete': { words: 'Delete', glyph: 'delete' },
  'proc.run': { words: 'Run a command', glyph: 'running' },
  'proc.read': { words: "Read a process's output", glyph: 'read' },
  'proc.stop': { words: 'Stop a process', glyph: 'stop' },
  'proc.list': { words: 'List processes', glyph: 'list' },
  'web.fetch': { words: 'Read a web page', glyph: 'read' },
  'web.search': { words: 'Search the web', glyph: 'read' },
  'http.request': { words: 'Send a web request', glyph: 'running' },
  'fs.find': { words: 'Find files by name', glyph: 'list' },
  'fs.search': { words: 'Search inside files', glyph: 'read' },
  'fs.outline': { words: 'Show what code files define', glyph: 'list' },
  'fs.tree': { words: 'Show a folder as a tree', glyph: 'list' },
  'fs.count': { words: 'Count files and lines', glyph: 'list' },
  'fs.hash': { words: "Check a file's fingerprint", glyph: 'file' },
  'fs.diff': { words: 'Compare two files', glyph: 'read' },
  'fs.attach': { words: 'Attach files to the chat', glyph: 'file' },
  'fs.edit': { words: 'Edit a file', glyph: 'write' },
  'fs.replace': { words: 'Find and replace', glyph: 'write' },
  'fs.patch': { words: 'Apply a patch', glyph: 'write' },
  'fs.zip': { words: 'Pack files into a zip', glyph: 'write' },
  'fs.unzip': { words: 'Unpack a zip', glyph: 'write' },
  'fs.restore': { words: 'Put back an earlier version', glyph: 'write' },
  'notebook.read': { words: 'Read a notebook', glyph: 'read' },
  'notebook.edit': { words: 'Edit a notebook', glyph: 'write' },
  'fs.watch': { words: 'Watch for changes', glyph: 'read' },
  'fs.watch.read': { words: 'Read the changes of a watch', glyph: 'read' },
  'fs.watch.stop': { words: 'Stop a watch', glyph: 'stop' },
  'hook.before': { words: 'Your hook, before a tool', glyph: 'running' },
  'hook.after': { words: 'Your hook, after a tool', glyph: 'running' },
  'proc.restart': { words: 'Restart a command', glyph: 'running' },
  'proc.shell': { words: 'Run a line in a terminal', glyph: 'running' },
  'proc.write': { words: 'Type into a command', glyph: 'running' },
  'proc.ports': { words: 'List the open ports', glyph: 'list' },
  'git.status': { words: 'Show what changed in Git', glyph: 'list' },
  'git.diff': { words: 'Show the changes in Git', glyph: 'read' },
  'git.log': { words: 'Show the Git history', glyph: 'list' },
  'git.commit': { words: 'Commit with Git', glyph: 'write' },
  'git.worktree_add': { words: 'Make a Git worktree', glyph: 'write' },
  'git.worktree_remove': { words: 'Remove a Git worktree', glyph: 'delete' },
  'clipboard.read': { words: 'Read the clipboard', glyph: 'read' },
  'clipboard.write': { words: 'Put text on the clipboard', glyph: 'write' },
  'screen.capture': { words: 'Take a picture of the screen', glyph: 'read' },
  'todo.write': { words: 'Update its task list', glyph: 'write' },
  'todo.read': { words: 'Read its task list', glyph: 'read' },
  'notes.read': { words: "Read the folder's notes", glyph: 'read' },
  'notes.write': { words: "Write in the folder's notes", glyph: 'write' },
  'skills.list': { words: 'List the skills', glyph: 'list' },
  'skills.read': { words: 'Read a skill', glyph: 'read' },
  'plan.enter': { words: 'Start a plan', glyph: 'list' },
  'plan.submit': { words: 'Show you its plan', glyph: 'list' },
  'chat.list': { words: 'See which chats take work', glyph: 'list' },
  'chat.ask': { words: 'Ask another chat', glyph: 'write' },
  'chat.answer': { words: "Read another chat's answer", glyph: 'read' },
  'galamay.help': { words: 'Look up how a tool works', glyph: 'read' },
  'tools.list': { words: "List a server's tools", glyph: 'list' },
  'project.instructions': { words: "Read the folder's instructions", glyph: 'read' },
  'sys.info': { words: 'Look at this computer', glyph: 'read' },
  'sqlite.query': { words: 'Ask a database', glyph: 'read' },
  'sqlite.schema': { words: 'Look at a database', glyph: 'list' },
};

/** Whether a tool runs a command, whose effects Galamay cannot undo. */
export function isCommand(tool: string): boolean {
  return tool === 'proc.run' || tool === 'proc.shell' || tool === 'proc.write';
}

/** The Git tools that change a repository; Galamay cannot undo any of them. */
const GIT_CHANGES: readonly string[] = ['git.commit', 'git.worktree_add', 'git.worktree_remove'];

/** Whether undo can reverse a kind of step: a change to files, not a command, a Git commit or worktree, or a call to a connected server, which names no file. */
export function reversibleStep(step: { tool: string; paths: readonly string[] }): boolean {
  return !step.tool.startsWith('proc.') && !GIT_CHANGES.includes(step.tool) && step.paths.length > 0;
}

/** What an effect does, as a short phrase that comes before its path. */
export const OP_WORDS: Record<EffectOp, string> = {
  list: 'List',
  stat: 'Look at',
  read: 'Read',
  mkdir: 'Create the folder',
  write: 'Create the file',
  overwrite: 'Replace the content of',
  copy: 'Copy',
  move: 'Move',
  delete: "Move to Galamay's trash",
  run: 'Run in',
  call: 'Call',
};

/** What a call risks, in words. */
export const RISK_WORDS: Record<Risk, string> = {
  write: 'Creates or moves files',
  overwrite: "Replaces a file's content",
  delete: "Deletes (moves to Galamay's trash)",
  run: 'Runs a command',
  external: 'Calls a connected server',
};

/** Galamay's own tools with the risk `external`: they call no connected server. */
const OWN_EXTERNAL: Readonly<Record<string, string>> = {
  'web.fetch': 'Loads a page from the web',
  'web.search': 'Searches the web',
  'clipboard.read': 'Reads the clipboard',
  'clipboard.write': 'Replaces what is on the clipboard',
  'screen.capture': 'Takes a picture of the screen',
  'chat.ask': 'Sends a message to another chat',
};

/** What kind of change a call is, in words. */
export function kindOfChange(p: CallPreview): string {
  return (p.risk === 'external' && Object.hasOwn(OWN_EXTERNAL, p.tool) ? OWN_EXTERNAL[p.tool] : undefined) ?? RISK_WORDS[p.risk];
}

/** The approve button's label: the action, never "OK" or "Approve". */
export function allowLabel(p: CallPreview): string {
  if (p.risk === 'delete') return 'Delete';
  if (p.risk === 'overwrite') return 'Replace file';
  if (p.risk === 'run') return 'Run command';
  if (p.tool === 'chat.ask') return 'Send';
  if (p.risk === 'external') return 'Run this tool';
  switch (p.tool) {
    case 'fs.mkdir':
      return 'Create folder';
    case 'fs.write':
      return 'Create file';
    case 'fs.copy':
      return 'Copy file';
    case 'fs.move':
      return 'Move';
    default:
      return 'Allow this change';
  }
}

/** The approve-all button's label. */
export function allowAllLabel(calls: CallPreview[]): string {
  return `Allow all ${plural(calls.length, 'change', 'changes')}`;
}

/** Chip styles, one per status palette in the design. */
export type Palette = 'waiting' | 'approval' | 'running' | 'done' | 'failed' | 'blocked' | 'paused';

export type StatusGlyph =
  | 'waiting'
  | 'needs-approval'
  | 'running'
  | 'done'
  | 'failed'
  | 'blocked'
  | 'paused'
  | 'denied'
  | 'undone'
  | 'stop';

export interface StatusLook {
  palette: Palette;
  glyph: StatusGlyph;
  word: string;
}

/** What a notice is about. Each call site names one; the glyph and the word come from here. */
export type NoticeKind = 'failed' | 'done' | 'note';

/**
 * The one place a notice gets its glyph. A status glyph always sits next to
 * its word (docs/design.md, Icons): "Not done." beside the ink blot for an
 * action that failed, "Done." beside the seal for one that worked. A plain
 * note (a request withdrawn or changed) has neither, so no glyph stands
 * beside a sentence it does not name.
 */
export const NOTICE_LOOK: Record<NoticeKind, { glyph: 'failed' | 'done' | null; word: string | null }> = {
  failed: { glyph: 'failed', word: 'Not done.' },
  done: { glyph: 'done', word: 'Done.' },
  note: { glyph: null, word: null },
};

export const TASK_LOOK: Record<HistoryState, StatusLook> = {
  running: { palette: 'running', glyph: 'running', word: 'running' },
  waiting_approval: { palette: 'approval', glyph: 'needs-approval', word: 'needs approval' },
  paused: { palette: 'paused', glyph: 'paused', word: 'paused' },
  done: { palette: 'done', glyph: 'done', word: 'done' },
  stopped: { palette: 'paused', glyph: 'stop', word: 'stopped' },
  failed: { palette: 'failed', glyph: 'failed', word: 'failed' },
  unknown: { palette: 'waiting', glyph: 'waiting', word: 'ended' },
};

export const STEP_LOOK: Record<StepStatus, StatusLook> = {
  pending: { palette: 'waiting', glyph: 'waiting', word: 'not finished' },
  done: { palette: 'done', glyph: 'done', word: 'done' },
  failed: { palette: 'failed', glyph: 'failed', word: 'failed' },
  undoing: { palette: 'running', glyph: 'running', word: 'undoing' },
  undone: { palette: 'waiting', glyph: 'undone', word: 'undone' },
};

/**
 * An item of the AI's task list: its status as a word beside the glyph the
 * same state has everywhere else. A status the app does not know reads as
 * not started.
 */
export function todoLook(status: string): StatusLook {
  switch (status) {
    case 'doing':
      return { palette: 'running', glyph: 'running', word: 'in progress' };
    case 'done':
      return { palette: 'done', glyph: 'done', word: 'done' };
    default:
      return { palette: 'waiting', glyph: 'waiting', word: 'to do' };
  }
}

/**
 * How risky a command is, as a chip: safe has the look of done, caution the
 * look of needs approval, dangerous the look of failed (the one chip that
 * inverts). The word always sits beside the glyph.
 */
export const COMMAND_CLASS_LOOK: Record<CommandClass, StatusLook> = {
  safe: { palette: 'done', glyph: 'done', word: 'safe' },
  caution: { palette: 'approval', glyph: 'needs-approval', word: 'caution' },
  dangerous: { palette: 'failed', glyph: 'failed', word: 'dangerous' },
};

/** The chip look of a command's class; null when the class is not known. */
export function commandClassLook(c: string | null | undefined): StatusLook | null {
  return c === 'safe' || c === 'caution' || c === 'dangerous' ? COMMAND_CLASS_LOOK[c] : null;
}

/** A sentence that explains a history state. */
export const TASK_STATE_SENTENCE: Record<HistoryState, string> = {
  running: 'This task is still running.',
  waiting_approval: 'This task is waiting for your answer.',
  paused: 'This task is paused. Write in the chat to carry on.',
  done: 'This task finished.',
  stopped: 'This task was stopped.',
  failed: 'This task failed.',
  unknown: 'This task ended before Galamay could record how.',
};

/** What Settings says about masking values that look like secrets. */
export const SAFETY_WORDS = {
  label: 'Mask values that look like secrets',
  help: 'Before results are typed into a chat, Galamay replaces values that look like passwords, keys or tokens with [masked by Galamay]. The files on your computer are not changed. It works by pattern and can miss a secret of an unusual shape.',
  offQuestion: 'Turn masking off?',
  offDetail: 'Results typed into a chat can then contain passwords, keys and tokens from your files and command output.',
  offConfirm: 'Turn masking off',
  modelLabel: 'Pause the task when the model changes',
  modelHelp: 'A task that runs is paused when the chat page shows another model than before; a step in progress is finished first. Galamay can read the model on Mistral Le Chat, Qwen, Z.ai and Duck.ai, and never changes it.',
} as const;

/** What Safety settings and the approval say about the Auto allow-list. */
export const RULE_WORDS = {
  heading: 'Commands that run without asking',
  intro:
    'In Auto mode a command asks for your answer unless it matches a rule here. A rule names a program and the arguments it may have. A dangerous command always asks, whatever rules there are, and only you can add or remove a rule.',
  empty: 'There are no rules. Every command asks.',
  nameHelp: (): string =>
    `Write a program name such as git, and Galamay lets through only the program it finds through PATH under that name, never a file of that name in a folder the AI can write to. Or write the full path of one program, such as ${onWindows() ? 'C:/Tools/lint.exe' : '/usr/local/bin/lint'}; that file must lie outside the folders you gave the AI to read and change.`,
  codeHelp:
    'A shell, an interpreter, or a tool that runs a project\'s own scripts (cmd, powershell, python, node, npm, cargo, make and the like) can only have a rule with exact arguments, because the AI can write what they run.',
  anyWarning: 'With any arguments, Auto mode runs every command of a program Galamay does not know, unless it is dangerous. For a program it knows, such as git, it runs only the commands that read; the rest still asks.',
  offerExact: 'Always allow this program with these arguments',
  offerAny: 'Always allow this program with any arguments',
  offerNote: 'Auto mode will then run it without asking. You can remove the rule in Settings, under Commands.',
  offerDangerous: 'A dangerous command always asks, so no rule can allow it.',
  offerNone:
    'No rule is offered for this program: it runs code the AI can write, or it lies in a folder the AI can change.',
} as const;

/** A rule in plain words, as the engine states it in the journal. */
export function ruleText(r: { program: string; scope: 'exact' | 'prefix' | 'any'; args: readonly string[] }): string {
  const quote = (a: string): string => (a === '' || /[\s"]/.test(a) ? `"${a.replaceAll('"', '\\"')}"` : a);
  const args = r.args.map(quote).join(' ');
  switch (r.scope) {
    case 'any':
      return `${r.program} with any arguments`;
    case 'exact':
      return r.args.length === 0 ? `${r.program} with no arguments` : `${r.program} ${args}`;
    case 'prefix':
      return `${r.program} ${args} and anything after`;
  }
}

/** What Settings says about instruction files, and what the status shows of them. */
export const INSTRUCTION_WORDS = {
  legend: 'Instruction files',
  label: 'Give the AI my instruction files at the start of a chat',
  help: 'A file named GALAMAY.md, AGENTS.md or .galamay/instructions.md in a folder you gave Galamay, and in the folders above it up to that folder, is read as text and given to the AI once, marked as your instructions. At most 12,000 characters go in; the rest is cut. A file can ask the AI for things, but cannot widen what Galamay allows. Includes with @ are not followed. Chats that start later use this setting.',
  userLabel: 'Instructions for every chat',
  userHelp: 'Kept in Galamay\'s own folder and given first, before any file of a folder. At most 12,000 characters.',
  saved: 'The instructions were saved. New chats get them.',
  opened: 'The file is open in Notepad. Save it there; new chats then get the change.',
  useTitle: 'Instructions this chat was given',
  userWide: 'Your own:',
  cut: ', cut at the limit',
  masked: (n: number): string => `, ${plural(n, 'secret', 'secrets')} masked`,
  skillsListed: (n: number): string => `${plural(n, 'skill', 'skills')} listed by name.`,
} as const;

/** What the Skills screen says of the prompt library. */
export const PROMPT_WORDS = {
  title: 'Your prompts',
  explain:
    'Texts you send again and again. In a chat, start your message with the name, like /review, and Galamay sends the text in its place. The side panel can also put one into the message box for you to change first.',
  none: 'No prompts yet.',
  name: 'Name',
  nameHelp: 'Up to 32 of a-z, 0-9, - and _.',
  text: 'Text',
  textHelp: 'Write {input} where the rest of your message should go. Without it, the rest goes at the end.',
  sure: 'Delete it?',
} as const;

/** What the block of roles and the role picker of a chat say. */
export const ROLE_WORDS = {
  title: 'Your roles',
  explain:
    'A role sets up a chat for one kind of work in one step: what the AI may do, which tools are off, and a few words about what you want. Give a chat its role on Home, under Chats.',
  none: 'No roles yet.',
  name: 'Name',
  nameHelp: 'Up to 40 characters.',
  words: 'What the AI is told',
  wordsHelp: 'Up to 1,500 characters. Leave it empty to set only what the AI may do.',
  access: 'Access',
  tools: 'Tools',
  toolsHelp: 'The AI cannot use what you switch off.',
  keeps: 'A chat keeps its role as it was when you gave it. Give it again after a change.',
  sure: 'Delete it?',
  pick: 'Role',
  noRole: 'No role',
} as const;

/** What the block of the user's own commands says. */
export const COMMAND_WORDS = {
  title: 'Your commands',
  explain:
    'Commands you want the AI to have at hand, such as building a project or running one test. The AI asks for one by its name. It is approved and run like any other command: you see the whole command line first.',
  none: 'No commands yet.',
  off: 'Commands are off for every folder, so the AI is not told of these. Turn them on for a folder under Folders.',
  nameHelp: 'Up to 32 of a-z, 0-9, - and _. The AI calls it my.name.',
  argsHelp: 'Write {word} where the AI should fill something in, like {file}. Do not write secrets here: the file is not protected.',
  folderHelp: 'A folder you granted, with commands on.',
  sure: 'Delete it?',
} as const;

/** The values a command's arguments ask the AI for, each once (as the engine reads them). */
export function commandValues(args: string[]): string[] {
  const all = args.flatMap((a) => [...a.matchAll(/\{([a-z][a-z0-9_]{0,31})\}/g)].map((m) => m[1] ?? ''));
  return [...new Set(all)];
}

/** A saved command as one line, an argument with a space or a quote in it in quotes. */
export function commandLine(c: { program: string; args: string[] }): string {
  return [c.program, ...c.args].map((a) => (a === '' || /[\s"]/.test(a) ? JSON.stringify(a) : a)).join(' ');
}

export const HOOK_WORDS = {
  title: 'Your hooks',
  explain:
    'A hook is a program of yours that Galamay runs by itself before or after a tool, to check a change or to tidy a file. Before a tool it can only stop the call: unless it ends with exit code 0 in its time, the call is not run. After a tool it can only add a note to the result. While a hook runs before a call, the calls of other chats wait.',
  trust:
    'You are not asked before a hook runs, in any approval mode. It gets the call as JSON on its standard input, with the arguments whole, and starts in the folder of its program, without a shell. Keep the program and its scripts where the AI cannot write.',
  none: 'No hooks yet.',
  on: 'On',
  before: 'Before the tool',
  after: 'After the tool',
  nameHelp: 'Up to 32 of a-z, 0-9, - and _.',
  toolsHelp:
    'A tool such as fs.write, or a start with a star, such as fs.* or *. Your own commands run as proc.run, and a hook for proc.run also sees lines in a terminal, restarts and text typed into a program. No hook runs for the help, the task list, plan mode, skills, project instructions, watches, or reading and stopping processes. Hooks run in the order of this list, and the first that refuses ends it.',
  anyFolder: 'Any folder',
  folderHelp:
    'For calls that name a place in this folder, or a folder that holds it. A command can reach files its call does not name, so this limit does not cover them.',
  lost: 'Your list of hooks could not be read, so nothing the AI asks for is run. Go on without the old hooks, or add them anew. The file:',
  goOn: 'Go on without the old hooks',
  programHelp: 'Its full path.',
  argsHelp: 'Given as written; nothing of the call is put into them. Do not write secrets here: the file is not protected.',
  timeHelp: '1 to 60. A hook that takes longer is stopped.',
  badTime: 'The time limit is a number of seconds from 1 to 60.',
  sure: 'Delete it?',
} as const;

/** When a hook runs and for what, as one line. */
export function hookLine(h: { when: 'before' | 'after'; tools: string[]; timeout_secs: number }): string {
  return `${h.when} ${h.tools.join(', ')}, at most ${h.timeout_secs} s`;
}

/** What the Skills screen says. */
export const SKILL_WORDS = {
  explain:
    'A skill is a folder with a SKILL.md file of instructions for one kind of task. The AI is told each skill\'s name and one line, and reads the rest only when a task fits.',
  trust:
    'A skill is text instructions that can ask the AI to run commands. Commands still need your approval as usual, but only add skills you trust.',
  where: 'Skills in a granted folder are found in its .galamay/skills folder.',
  none: 'No skills yet. Put a folder with a SKILL.md file in the skills folder.',
  userSource: 'Yours, for every chat',
  projectSource: 'From a granted folder',
  broken: 'Broken, not offered',
  on: 'On',
} as const;

/** What Settings says about the web tools. */
export const WEB_WORDS = {
  legend: 'Web access',
  label: 'Let the AI search the web, read web pages and send web requests',
  help: 'Every call asks first, with the full address shown. Galamay refuses addresses on this computer and your network unless you allow them below, and never reaches the cloud metadata address.',
  localLabel: 'Allow addresses on this computer and network',
  localHelp: 'Such a call asks every time, in every mode except Bypass, and an allowed host below never covers it.',
  localQuestion: 'Allow web calls to this computer and your network?',
  localDetail: 'A page the AI reads could point it at your router, a local service or a program on this computer. Each call still asks, with the address shown.',
  localConfirm: 'Allow local addresses',
  readLabel: 'Hosts that may be read without asking in Auto mode',
  writeLabel: 'Hosts that may also be changed without asking in Auto mode',
  hostHelp: 'Host names such as docs.rs, one per line. *.docs.rs means every host below docs.rs.',
  searchLegend: 'Where the AI searches',
  duckLabel: "DuckDuckGo's results page",
  duckHelp:
    'No key and no account. The search words go to DuckDuckGo. Galamay reads its public page, which can change or refuse; the AI is then told that the search was not done.',
  searxLabel: 'Your own SearXNG instance',
  searxHelp:
    'The search words go to the instance you name, which passes them on to the search services it uses. It has to allow the JSON format. For one on this computer or network, allow local addresses above; each search then asks.',
  searxUrlLabel: 'Address of the instance',
  searxUnsaved: 'Not saved yet. Searches still go to DuckDuckGo until you save an address.',
  searxSave: 'Save address',
} as const;

/** What Settings says about the optional tool groups. */
export const EXTRA_TOOL_WORDS = {
  legend: 'Extra tools',
  intro: 'Optional tools for the AI. Each is off until you turn it on, and the AI is told about a tool only while it is on.',
  groups: [
    {
      key: 'sys_info',
      label: 'System information',
      help: 'Lets the AI read the operating system, processor, memory, disks and the versions of a few developer tools. It never sees your user name, computer name, folders, network addresses or running programs. No question is asked.',
    },
    {
      key: 'sqlite',
      label: 'Read SQLite databases',
      help: 'Lets the AI run read-only queries on SQLite files inside a folder you gave it. It cannot change a database or open one outside your folders. No question is asked.',
    },
    {
      key: 'clipboard',
      label: 'Clipboard',
      help: 'Lets the AI ask to read or replace the text on your clipboard. You are asked every time, in every mode, and shown the text first. Nothing is sent until you allow it.',
    },
    {
      key: 'screen',
      label: 'Screenshots',
      help: "Lets the AI ask for a picture of a screen or of a window you choose. You are asked every time, in every mode, and shown the picture first. Nothing is sent until you allow it. On Windows you can pick a window. On macOS and Linux only the whole screen is captured, by the system's own screenshot program. macOS needs Galamay allowed in System Settings, under Privacy and Security, Screen Recording; without that the picture can show the desktop without your windows. Linux needs one of grim, gnome-screenshot, spectacle, scrot, maim or ImageMagick.",
    },
  ],
} as const;

/** What an approval says about a clipboard or screen call. */
export const EXTRA_CALL_WORDS = {
  readTitle: 'The AI asks to read your clipboard.',
  readNote: 'This is the text on the clipboard now. If you allow, the AI receives exactly this text, with values that look like secrets masked.',
  readEmpty: 'The clipboard holds no text.',
  writeTitle: 'The AI asks to put text on your clipboard.',
  writeNote: 'This replaces what is on the clipboard now. The text below is exactly what will be put there.',
  screenTitle: 'The AI asks for a picture of your screen.',
  screenNote: 'This is the picture. If you allow, the AI receives exactly this picture, as a file attached to the chat.',
  chooseTitle: 'The AI asks for a picture of a window. Choose which one.',
  chooseNote: 'Nothing is captured until you pick a window. The AI cannot pick it for you.',
  chooseLoad: 'Show open windows',
  chooseNone: 'No window can be captured now.',
  chooseButton: 'Use this window',
} as const;

/** What Settings says about the control server, for developers. */
export const CONTROL_WORDS = {
  legend: 'For developers',
  label: 'Control server',
  help: "Lets a program on this computer, such as a coding agent, see Galamay's chats, tasks and events, to find faults or to pass work to a chat. It cannot approve a request, grant a folder, change the mode or change any setting.",
  onQuestion: 'Turn the control server on?',
  onDetail: "Any program running under your user account can then read what Galamay sees: chat titles, task summaries, results and events.",
  onConfirm: 'Turn on the control server',
  address: 'Address',
  token: 'Token',
  tokenChanges: 'The token changes every time the control server starts.',
  sendLabel: 'Allow sending messages into chats',
  sendHelp:
    'A program can then type a message into a chat as if you had typed it, at most one every 10 seconds per chat and 30 an hour. Use it only with a program you trust, on chats you do not mind it writing in.',
  sendQuestion: 'Allow sending?',
  sendDetail: 'A program on this computer can then write messages in your signed-in chats. It still cannot approve anything.',
  sendConfirm: 'Allow sending',
  turnedOff: 'The control server is off.',
  turnedOffSending: 'The control server is off. Sending messages into chats is off too.',
} as const;

/** What Settings says about letting an agent switch a site's two modes. */
export const CONTROL_MODE_WORDS = {
  label: 'Let agents switch Gemini between Chat and Task',
  help: "A program using the control server can then ask a Gemini chat to switch, also when the chat already has messages. Galamay presses Gemini's own mode switch only when it is asked, and never Gemini's Allow button. With this off, only an empty new chat is switched. It changes the site's page, not anything in Galamay.",
} as const;

/** What Settings says about the tool server for other programs. */
export const TOOL_SERVER_WORDS = {
  legend: 'Tool server',
  label: "Let other programs use Galamay's tools",
  help: 'Another program on this computer that speaks MCP, such as an editor, a desktop chat app or an agent in a terminal, can then read and change files and run commands with Galamay, in your folders and with your approvals, History and Undo. It is not the control server below, which lets a program look at Galamay itself.',
  onQuestion: 'Turn the tool server on?',
  onDetail:
    'A program that has the address and the token can then use these tools. Each one starts read only and can read the files in your folders. You raise it under Chat access, and it asks for approval as a chat does; in Bypass it is treated as Auto. Give the token only to programs you trust.',
  onConfirm: 'Turn on the tool server',
  address: 'Address',
  token: 'Token',
  add: 'To add it to a program, choose an HTTP tool server (also called Streamable HTTP), give it this address, and add a header named Authorization whose value is the word Bearer, a space, and the token.',
  kept: 'The address and the token stay the same when Galamay starts again.',
  newToken: 'New token',
  newTokenQuestion: 'Make a new token?',
  newTokenDetail: 'Every program that has the old token is cut off and needs the new one.',
  newTokenConfirm: 'Make a new token',
  newPort: 'Use another port',
  newPortNote: 'Programs then need the new address.',
  programs: 'Connected programs',
  none: 'No program is connected.',
  disconnect: 'Disconnect',
  disconnectNote: 'Disconnecting stops its work and what it left running.',
  turnedOff: 'The tool server is off.',
} as const;

/** The note under a connected program in Chat access. */
export const PROGRAM_ACCESS_WORDS = {
  own: 'Set by you for this program, while it is connected.',
  starts: 'A program starts read only. What you set here holds while it is connected.',
} as const;

/** Said where a task or a request belongs to a connected program. */
export const FROM_PROGRAM = 'From another program on this computer, not from a browser chat.';

/** The two modes of a site that has them, as the chat's name is followed by. */
export const SITE_MODE_WORDS: Record<SiteMode, string> = { chat: 'Chat', task: 'Task' };

/**
 * A chat tab that waits because it is in the background. One sentence, for
 * Status, the task's page and the Sites screen, worded as the extension's
 * own page note is.
 */
export const TAB_HIDDEN_WORDS = "This chat's tab is in the background. Open it so the site goes on.";

/**
 * A chat page's state in the words the page's chip uses: ready, working,
 * needs you with the reason, and the limit reached. `needs` is the reason the
 * site needs the user; null when it does not.
 */
export const CHAT_STATE_WORDS: Record<PageState, { word: string; needs: string | null }> = {
  ready: { word: 'ready', needs: null },
  busy: { word: 'working', needs: null },
  signed_out: { word: 'needs you', needs: 'Signed out of the site' },
  message_cap: { word: 'needs you', needs: "The site's message limit is reached" },
  captcha: { word: 'needs you', needs: 'The site is checking that you are a person' },
  needs_user: { word: 'needs you', needs: 'The site is asking something' },
  error: { word: 'not readable', needs: 'Galamay could not read the page' },
};

/** What the Sites screen says. */
export const SITES_WORDS = {
  title: 'Sites',
  lead: 'The chat sites Galamay works on, and the chats open on them now. Galamay works in the browser where the extension is installed: open a site there, or press Open to start a new chat in your default browser.',
  noExtension: 'No browser is connected.',
  noExtensionDetail:
    'Galamay works in the browser where the extension is installed. Open that browser with the Galamay extension; the sites it supports are listed here once it connects.',
  noChat: 'No chat is open on this site.',
  open: 'Open',
  openLabel: (name: string): string => `Open a new chat on ${name}`,
  opens: 'Opens a new chat in your default browser. You sign in on the site yourself.',
  lastCheck: (fine: boolean, when: string): string => `Last check ${when}: ${fine ? 'the page looks as expected.' : "the page does not look the way Galamay expects."}`,
  noCheck: 'Not checked yet.',
} as const;

/** What the site check says about a chat's page. */
export const SITE_CHECK_WORDS = {
  warning: "This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.",
  again: 'Check again',
  start: "Check this site's page",
  checking: 'Checking the page.',
  fine: 'Checked just now: the page looks as expected.',
  noAnswer: "The browser did not answer. Is the chat's tab still open?",
} as const;

export const SELF_CHECK_LOOK: Record<CheckLine['state'], StatusLook> = {
  ok: { palette: 'done', glyph: 'done', word: 'works' },
  todo: { palette: 'waiting', glyph: 'waiting', word: 'to do' },
  problem: { palette: 'failed', glyph: 'failed', word: 'problem' },
};

export const SELF_CHECK_WORDS = {
  what: 'Galamay tries its data folder, the link with the browser, your folders and the open chat pages. It writes nothing in your folders.',
  running: 'Checking.',
  fine: 'Everything works.',
  notAll: 'Some lines need a look.',
  start: 'Check that everything works',
  again: 'Check again',
  names: { storage: 'Saving', extension: 'Browser extension', folders: 'Your folders', page: 'Chat pages' },
  places: {
    storage: null,
    extension: { screen: 'pairing', label: 'Go to pairing' },
    folders: { screen: 'folders', label: 'Go to folders' },
    page: { screen: 'sites', label: 'See the sites' },
  },
} as const;

/** The extension connected does not know how to type a message of Galamay's at once. */
export const UPDATE_EXTENSION = 'Update the Galamay extension: this version cannot take the messages Galamay sends by itself, so none is sent.';

export const SCHEDULE_WORDS = {
  title: 'Scheduled messages',
  explain:
    'Galamay types a message into a chat at a set time and sends it as yours, with a first line that says Galamay sent it and you may be away. It does this only while it runs, and only into a chat that is open: it opens no tab and no new chat.',
  limits:
    'If the chat is busy or not open, Galamay waits up to 15 minutes, then the message counts as missed. Three misses or failures in a row pause it. Nothing is sent in Bypass. At most one a minute and 24 a day in one chat, and 60 a day in all. After such a message, until you write in that chat, Galamay is as careful there as after the AI has read a file: Auto then asks before a delete too.',
  sites: "The chat site counts these messages like your own. Some sites do not allow automatic use, so know their rules before you save one.",
  none: 'No scheduled messages yet.',
  noChat: 'Open a chat on one of the sites first: a message goes into a chat that is already there.',
  add: 'Add a message',
  name: 'Name',
  chat: 'Chat',
  source: 'Message',
  ownText: 'Written here',
  savedPrompt: 'One of your saved prompts',
  text: 'Text',
  prompt: 'Saved prompt',
  promptHelp: 'The prompt is read when the message is sent. {input} in it is left empty.',
  noPrompts: 'You have no saved prompts.',
  when: 'When',
  once: 'Once',
  days: 'On chosen days',
  hours: 'Every few hours',
  at: 'Date and time',
  time: 'Time',
  every: 'Hours between two messages',
  timeHelp: "Times are this computer's local time.",
  runNow: 'Run now',
  pause: 'Pause',
  goOn: 'Go on',
  sure: 'Remove it',
  paused: 'Paused.',
  pausedByFailures: 'Paused after three misses or failures in a row.',
  notOpen: 'The chat is not open now.',
  gone: (name: string): string => `"${name}" is not among your saved prompts any more.`,
} as const;

export const AWAY_WORDS = {
  label: 'Tell the AI when its processes end',
  on: 'While you are away, Galamay writes one short message into this chat when a command it left running ends. After one, until you write there, Auto asks before a delete too. Nothing in Bypass, and at most 5 in a row without a word from you.',
  resting: 'It has had 5 in a row. Write in this chat or answer an approval there, and it goes on.',
} as const;

/** The two switches for work between chats, and what goes with them. */
export const HELPER_WORDS = {
  ask: 'May ask other chats',
  takes: 'Takes work from other chats',
  last: 'Last request:',
  named: (name: string): string => `Other chats and the AI know this chat as ${name}.`,
  told: 'A question from another chat is typed into this one, so its text goes to another service, and the site counts the message like your own. The answer goes back to the asking chat\'s site, and may hold what this chat contains, including output of commands running in it.',
  asked: (level: string): string =>
    `Another chat asked this one for work. Until you write in it, its access is ${level}, Bypass counts as Auto, and it cannot ask other chats.`,
} as const;

export const WEEKDAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'] as const;

/** When a scheduled message goes, in words. */
export function scheduleWords(w: When): string {
  switch (w.kind) {
    case 'once': {
      const d = new Date(w.at);
      return Number.isNaN(d.getTime()) ? `Once, ${w.at}` : `Once, ${dateFmt.format(d)} ${timeFmt.format(d)}`;
    }
    case 'days': {
      const days = w.days.length === 7 ? 'Every day' : [...w.days].sort((a, b) => a - b).map((d) => WEEKDAYS[d - 1]).join(', ');
      return `${days} at ${w.time}`;
    }
    case 'hours':
      return w.hours === 1 ? 'Every hour' : `Every ${String(w.hours)} hours`;
  }
}

/** The last thing a schedule did, in words. */
export function lastRunWords(last: LastRun, now: Date = new Date()): string {
  const what = { sent: 'Sent', missed: 'Missed', failed: 'Failed' }[last.result];
  const why = last.why ? `: ${last.why}.` : '.';
  return `${what} ${whenMs(last.at, now)}${why}`;
}


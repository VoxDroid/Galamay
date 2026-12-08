// Turning untrusted strings into safe, readable text, and the plain-language
// words the app uses for tools, states and risks.
//
// Untrusted strings (paths, summaries, goals, reasons, file names) are only
// ever rendered as text nodes. On top of that, characters that are invisible
// or that change the reading direction are shown as visible escapes such as
// \u{202E}, so a name cannot be made to look like a different one.

import type { CallPreview, EffectOp, HistoryState, PathStyle, Risk, StepStatus } from './types.ts';

const hex = (c: string): string => `\\u{${(c.codePointAt(0) ?? 0).toString(16).toUpperCase()}}`;

/**
 * Characters never shown as themselves in a path or name, as the engine
 * escapes them (protocol section 7 item 11): controls (including line
 * breaks), format characters (direction controls, zero-width characters and
 * joiners, the byte order mark, soft hyphen, tags), line and paragraph
 * separators, and blank-looking letters. Unpaired surrogates and combining
 * marks past the third in a row are escaped too, below.
 */
const HIDDEN = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\u{115F}\u{1160}\u{3164}\u{FFA0}\u{2800}]/u;

/** More than this many combining marks in a row are escaped. */
const MAX_MARKS = 3;

const MARK = /\p{M}/u;
const BACKSLASH = 0x5c;

/** A run of a displayed path: plain text, or the escape of a hidden character. */
export interface PathPiece {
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
function escapeUnits(s: string, backslash: boolean): PathPiece[] {
  const chars = Array.from(s);
  const out: PathPiece[] = [];
  let marks = 0;
  chars.forEach((c, i) => {
    const cp = c.codePointAt(0) ?? 0;
    const mark = MARK.test(c);
    marks = mark ? marks + 1 : 0;
    const hidden =
      HIDDEN.test(c) ||
      (cp >= 0xd800 && cp <= 0xdfff) ||
      (mark && marks > MAX_MARKS) ||
      (backslash && cp === BACKSLASH && chars[i + 1] === 'u' && chars[i + 2] === '{');
    out.push(hidden ? { text: hex(c), escape: true } : { text: c, escape: false });
  });
  return out;
}

const joined = (units: PathPiece[]): string => units.map((x) => x.text).join('');

/** A name or other short text, with every hidden character made visible. */
export function visiblePath(s: string): string {
  return joined(escapeUnits(s, true));
}

/** How this system writes paths; set from the app's snapshot. */
let pathStyle: PathStyle = 'posix';

export function setPathStyle(style: PathStyle): void {
  pathStyle = style;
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

function pieces(units: PathPiece[]): PathPiece[] {
  const out: PathPiece[] = [];
  for (const u of units) {
    const last = out.at(-1);
    if (last && !last.escape && !u.escape) last.text += u.text;
    else out.push({ ...u });
  }
  return out;
}

/**
 * The engine writes paths with every hidden character already replaced by
 * an escape such as `\u{202E}`, and a backslash that stands right before
 * `u{` as `\u{5C}` (protocol section 7 item 11), so in its text `\u{` always
 * starts an escape. Every such escape is marked, whatever it stands for (a
 * control, a format character, a blank-looking letter, a combining mark, an
 * invalid part of a name such as `\u{D800}`, a backslash), and never read as
 * a backslash and a folder. It is never turned back into the character.
 */
const ENGINE_ESCAPE = /(\\u\{[0-9A-Fa-f]{1,6}\})/;

/** Each character of a path as shown: graphemes, and escapes kept whole. */
function pathUnits(p: string): PathPiece[] {
  const raw: PathPiece[] = [];
  p.split(ENGINE_ESCAPE).forEach((part, i) => {
    if (i % 2 === 1) {
      raw.push({ text: `\\u{${part.slice(3, -1).toUpperCase()}}`, escape: true });
      return;
    }
    // Anything the engine left as itself is checked again, in case it
    // should not have been: a backslash it passed through right before
    // `u{` is marked as `\u{5C}`.
    const units = escapeUnits(part, true);
    units.forEach((u, j) => {
      if (u.escape || u.text !== '/' || pathStyle !== 'windows') raw.push(u);
      else if (units[j + 1]?.text === 'u' && units[j + 2]?.text === '{') raw.push({ text: '\\u{5C}', escape: true });
      else raw.push({ text: '\\', escape: false });
    });
  });
  return pieces(raw).flatMap((x) => (x.escape ? [x] : graphemes(x.text).map((text) => ({ text, escape: false }))));
}

/**
 * The one way a path is shown: this system's separators, and every hidden
 * character as an escape kept apart from the text, so `\u{202E}` cannot be
 * mistaken for a folder name after a backslash. Long paths lose their middle
 * so the start and the file name stay in view; an escape is never split.
 */
export function displayPath(p: string, max = Number.POSITIVE_INFINITY): { pieces: PathPiece[]; cut: boolean } {
  const units = pathUnits(p);
  if (units.length <= max || max < 5) return { pieces: pieces(units), cut: false };
  const keep = max - 1;
  const tail = Math.ceil(keep * 0.55);
  const head = keep - tail;
  return {
    pieces: pieces([...units.slice(0, head), { text: '\u{2026}', escape: false }, ...units.slice(units.length - tail)]),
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
  return displayPath(p, max)
    .pieces.map((x) => x.text)
    .join('');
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
  // Each form a path may be written in, and how it is shown.
  const forms = new Map<string, string>();
  for (const p of paths) {
    if (!p) continue;
    for (const form of [p, splitShortened(p).path, shownPath(p)]) {
      if (form.includes('/')) forms.set(form, nativePath(form));
    }
    // A path the app wrote itself with backslashes only (the engine always
    // writes `/`) is shown as the engine would show it, so it reads the
    // same as everywhere else.
    if (p.includes('\\') && !p.includes('/')) forms.set(p, nativePath(shownPath(p)));
  }
  let out = text;
  for (const [f, shown] of [...forms].sort((a, b) => b[0].length - a[0].length)) {
    if (f !== shown) out = out.split(f).join(shown);
  }
  return out;
}

/**
 * Prose from the AI, the engine or the app (a goal, a summary, a reason).
 * Line breaks and tabs stay; every other character the engine escapes in a
 * name is made visible the same way, the zero-width joiners included. A
 * backslash is left as it is: the engine has already written its own
 * escapes into its text, and they must not be escaped twice.
 */
export function visibleProse(s: string): string {
  const out = s
    .split(/(\r|\n|\t)/)
    .map((part) => (part === '\r' ? '' : part === '\n' || part === '\t' ? part : joined(escapeUnits(part, false))))
    .join('');
  // Paragraphs stay apart, but a run of empty lines cannot push the rest of
  // the screen away.
  return out.replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, '\n\n');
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

/** Cuts the end off a long string, never splitting a character. */
export function endTruncate(s: string, max: number): { text: string; cut: boolean } {
  const g = graphemes(s);
  if (g.length <= max) return { text: s, cut: false };
  return { text: `${g.slice(0, Math.max(0, max - 1)).join('')}\u{2026}`, cut: true };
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

/** A tool, in words and with its glyph. Unknown tools show their name. */
export function toolInfo(tool: string): { words: string; glyph: ToolGlyph; known: boolean } {
  const known = TOOLS[tool];
  if (known) return { ...known, known: true };
  return { words: oneLine(visiblePath(tool)) || 'Unknown tool', glyph: 'file', known: false };
}

type ToolGlyph = 'list' | 'file' | 'read' | 'mkdir' | 'write' | 'copy' | 'move' | 'delete';

const TOOLS: Record<string, { words: string; glyph: ToolGlyph } | undefined> = {
  'fs.list': { words: 'List a folder', glyph: 'list' },
  'fs.stat': { words: 'Look at a file', glyph: 'file' },
  'fs.read': { words: 'Read a file', glyph: 'read' },
  'fs.mkdir': { words: 'Create a folder', glyph: 'mkdir' },
  'fs.write': { words: 'Write a file', glyph: 'write' },
  'fs.copy': { words: 'Copy a file', glyph: 'copy' },
  'fs.move': { words: 'Move or rename', glyph: 'move' },
  'fs.delete': { words: 'Delete', glyph: 'delete' },
};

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
};

/** What a call risks, in words. */
export const RISK_WORDS: Record<Risk, string> = {
  write: 'Creates or moves files',
  overwrite: "Replaces a file's content",
  delete: "Deletes (moves to Galamay's trash)",
};

/** The approve button's label: the action, never "OK" or "Approve". */
export function allowLabel(p: CallPreview): string {
  if (p.risk === 'delete') return 'Delete';
  if (p.risk === 'overwrite') return 'Replace file';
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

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
 * Characters never shown as themselves in a path or name: controls
 * (including line breaks), format characters (direction controls, zero-width
 * characters, the byte order mark, soft hyphen, tags), line and paragraph
 * separators, and blank-looking letters.
 */
const PATH_HIDDEN = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\u{115F}\u{1160}\u{3164}\u{FFA0}\u{2800}]/gu;

/** More than this many combining marks in a row are escaped. */
const MAX_MARKS = 3;

function limitMarks(s: string, escapeExtra: (c: string) => string): string {
  return s.replace(/\p{M}{4,}/gu, (run) => {
    const marks = Array.from(run);
    return marks.slice(0, MAX_MARKS).join('') + marks.slice(MAX_MARKS).map(escapeExtra).join('');
  });
}

/** A path or file name, with every hidden character made visible. */
export function visiblePath(s: string): string {
  return limitMarks(s.replace(PATH_HIDDEN, hex), hex);
}

/** How this system writes paths; set from the app's snapshot. */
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

/** A run of a displayed path: plain text, or the escape of a hidden character. */
export interface PathPiece {
  text: string;
  escape: boolean;
}

const ONE_HIDDEN = new RegExp(PATH_HIDDEN.source, 'u');
const MARK = /\p{M}/u;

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
 * The engine writes paths with control and direction-changing characters
 * already replaced by escapes such as `\u{202E}` (protocol section 7 item
 * 11). Such an escape is read back as the character it stands for, so it is
 * marked like any other and never mistaken for a backslash and a folder.
 */
const ENGINE_ESCAPE = /(\\u\{[0-9A-Fa-f]{1,6}\})/;

function engineEscaped(token: string): string | null {
  const cp = Number.parseInt(token.slice(3, -1), 16);
  if (!Number.isInteger(cp) || cp > 0x10ffff) return null;
  const c = String.fromCodePoint(cp);
  return new RegExp(ENGINE_HIDDEN.source, 'u').test(c) ? c : null;
}

/** Each character of a path as shown: graphemes, and escapes kept whole. */
function pathUnits(p: string): PathPiece[] {
  const chars: string[] = [];
  p.split(ENGINE_ESCAPE).forEach((part, i) => {
    const c = i % 2 === 1 ? engineEscaped(part) : null;
    if (c !== null) chars.push(c);
    else chars.push(...Array.from(i % 2 === 1 ? part : nativePath(part)));
  });
  const raw: PathPiece[] = [];
  let marks = 0;
  for (const c of chars) {
    if (ONE_HIDDEN.test(c)) {
      marks = 0;
      raw.push({ text: hex(c), escape: true });
    } else if (MARK.test(c)) {
      marks += 1;
      raw.push(marks > MAX_MARKS ? { text: hex(c), escape: true } : { text: c, escape: false });
    } else {
      marks = 0;
      raw.push({ text: c, escape: false });
    }
  }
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

/** A displayed path as plain text. */
export function displayPathText(p: string, max?: number): string {
  return displayPath(p, max)
    .pieces.map((x) => x.text)
    .join('');
}

/** What the engine writes in place of a hidden character in its own text. */
const ENGINE_HIDDEN = /[\p{Cc}\u{202A}-\u{202E}\u{2066}-\u{2069}\u{200E}\u{200F}\u{061C}]/gu;

/**
 * Prose from the engine that names known paths (a summary, a reason), with
 * those paths in this system's separators. Only the exact paths given are
 * touched, as written raw or as the engine quotes them, so other slashes in
 * the text stay as they are.
 */
export function nativePathsIn(text: string, paths: readonly (string | null | undefined)[]): string {
  if (pathStyle !== 'windows') return text;
  const forms = new Set<string>();
  for (const p of paths) {
    if (!p?.includes('/')) continue;
    forms.add(p);
    forms.add(p.replace(ENGINE_HIDDEN, hex));
  }
  let out = text;
  for (const f of [...forms].sort((a, b) => b.length - a.length)) {
    out = out.split(f).join(f.replace(/\//g, '\\'));
  }
  return out;
}

/**
 * Prose from the AI or the user (a goal, a summary, a reason). Line breaks
 * and tabs stay; other controls, direction controls and format characters
 * are made visible, except the zero-width joiner and non-joiner, which
 * ordinary text in several scripts needs.
 */
export function visibleProse(s: string): string {
  const out = s.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, (c) => {
    if (c === '\n' || c === '\t') return c;
    if (c === '\r') return '';
    if (c === '\u{200D}' || c === '\u{200C}') return c;
    return hex(c);
  });
  // Paragraphs stay apart, but a run of empty lines cannot push the rest of
  // the screen away.
  return limitMarks(out, hex).replace(/\n[ \t]*\n(?:[ \t]*\n)+/g, '\n\n');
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
  interrupted: { palette: 'paused', glyph: 'paused', word: 'interrupted' },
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
  interrupted: 'This task was still open when Galamay was closed. Tasks do not carry on after a restart, but their changes can still be undone.',
  unknown: 'This task ended before Galamay could record how.',
};

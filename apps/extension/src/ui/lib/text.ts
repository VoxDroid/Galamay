/** Plain-language labels for the UI. Pure functions, easy to test and translate later. */
import type { Found, LinkStatus } from '../../background/link.ts';
import type { AdapterState, CallPreview, CardStatus, EffectOp, Risk, TaskState } from '../../shared/protocol.ts';
import type { GlyphName } from '../../generated/glyphs.ts';
import { oneLine } from './visible.ts';

const retry = (ms: number): string => `Trying again in ${Math.ceil(ms / 1000)} s.`;

/** What else the last search found, when the paired app was not among it. */
function foundText(found: Found): string {
  switch (found) {
    case 'nothing':
      return '';
    case 'other_app':
      return ' A Galamay app answered, but not the one this browser is paired with. If you removed the pairing in the app, pair again.';
    case 'needs_update':
      return ' Galamay needs an update: an app of another version answered.';
  }
}

export function linkStatusText(s: LinkStatus): string {
  switch (s.kind) {
    case 'not_paired':
      return 'Not paired with the Galamay app.';
    case 'old_pairing':
      return 'Galamay was updated, and the old pairing no longer works. Pair this browser with the app again.';
    case 'connecting':
      return 'Connecting to the Galamay app…';
    case 'pairing':
      return 'Pairing…';
    case 'connected':
      return s.appVersion ? `Connected to the Galamay app (version ${s.appVersion}).` : 'Connected to the Galamay app.';
    case 'app_not_found':
      return `The paired Galamay app was not found. Is it running?${foundText(s.found)} ${retry(s.retryInMs)}`;
    case 'disconnected':
      return `Lost the connection to the Galamay app.${foundText(s.found)} ${retry(s.retryInMs)}`;
    case 'pairing_failed':
      return `Pairing failed: ${pairFailureText(s.reason, s.message)}`;
  }
}

export function pairFailureText(reason: string, message: string): string {
  switch (reason) {
    case 'bad_code':
      return 'the code was not accepted. Check the code in the Galamay app and try again. After five wrong tries, or two minutes, start pairing again in the app.';
    case 'incomplete':
      return 'pairing did not complete, and that code may no longer work. Start a new code in the Galamay app, then type it here.';
    case 'busy':
      return 'the Galamay app is busy and could not take the code just now. Wait a few seconds and try the same code again.';
    case 'pairing_closed':
      return 'no Galamay app is waiting for a code. Start pairing again in the app, then type the new code.';
    case 'app_not_running':
      return 'no Galamay app answered. Start the app and try again.';
    case 'needs_update':
      return 'Galamay needs an update: an app of another version answered. Update the app and the extension so they match.';
    case 'interrupted':
      return 'Galamay was restarting and the pairing did not finish. Start pairing again in the app.';
    default:
      return message || 'unknown error.';
  }
}

export function adapterStateText(s: AdapterState): string {
  switch (s) {
    case 'ready':
      return 'Ready';
    case 'busy':
      return 'The AI is answering';
    case 'signed_out':
      return 'Signed out: sign in on the chat page';
    case 'message_cap':
      return 'Message limit reached on the chat page';
    case 'captcha':
      return 'The chat page asks you to solve a check';
    case 'needs_user':
      return 'The chat page needs you: check the tab';
    case 'error':
      return 'Galamay cannot read this chat page';
  }
}

export function taskStateText(s: TaskState | null): string {
  switch (s) {
    case null:
      return 'Starting';
    case 'running':
      return 'Running';
    case 'waiting_approval':
      return 'Waiting for your approval';
    case 'paused':
      return 'Paused';
    case 'done':
      return 'Done';
    case 'stopped':
      return 'Stopped';
    case 'failed':
      return 'Failed';
  }
}

export function cardStatusText(s: CardStatus): string {
  switch (s) {
    case 'waiting':
      return 'waiting';
    case 'needs_approval':
      return 'needs approval';
    case 'running':
      return 'running';
    case 'done':
      return 'done';
    case 'failed':
      return 'failed';
    case 'blocked':
      return 'blocked';
    case 'denied':
      return 'denied';
    case 'skipped':
      return 'skipped';
    case 'undone':
      return 'undone';
  }
}

export function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString('en')} ${n === 1 ? one : many}`;
}

/** A size: exact bytes, with a rounded figure in KB, MB or GB from 1 KB up (1 KB = 1,024 bytes). */
export function bytesText(n: number): string {
  const exact = plural(n, 'byte', 'bytes');
  const units = ['KB', 'MB', 'GB', 'TB'];
  let v = n;
  let u = -1;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  if (u < 0) return exact;
  const rounded = v >= 100 ? Math.round(v).toLocaleString('en') : v.toLocaleString('en', { maximumFractionDigits: 1 });
  return `${rounded} ${units[u] ?? ''} (${exact})`;
}

/** Chip styles, one per status palette in the design. */
export type Palette = 'waiting' | 'approval' | 'running' | 'done' | 'failed' | 'blocked' | 'paused';

/** How a status looks: its palette, its glyph and its word. Never colour alone. */
export interface StatusLook {
  palette: Palette;
  glyph: GlyphName;
  word: string;
}

export const CARD_LOOK: Record<CardStatus, StatusLook> = {
  waiting: { palette: 'waiting', glyph: 'waiting', word: 'waiting' },
  needs_approval: { palette: 'approval', glyph: 'needs-approval', word: 'needs approval' },
  running: { palette: 'running', glyph: 'running', word: 'running' },
  done: { palette: 'done', glyph: 'done', word: 'done' },
  failed: { palette: 'failed', glyph: 'failed', word: 'failed' },
  blocked: { palette: 'blocked', glyph: 'blocked', word: 'blocked' },
  denied: { palette: 'waiting', glyph: 'denied', word: 'denied' },
  skipped: { palette: 'paused', glyph: 'stop', word: 'skipped' },
  undone: { palette: 'waiting', glyph: 'undone', word: 'undone' },
};

/** The look of a task's state; `null` is a task the engine has not named a state for yet. */
export function taskLook(s: TaskState | null): StatusLook {
  switch (s) {
    case null:
    case 'running':
      return { palette: 'running', glyph: 'running', word: 'running' };
    case 'waiting_approval':
      return { palette: 'approval', glyph: 'needs-approval', word: 'needs approval' };
    case 'paused':
      return { palette: 'paused', glyph: 'paused', word: 'paused' };
    case 'done':
      return { palette: 'done', glyph: 'done', word: 'done' };
    case 'stopped':
      return { palette: 'paused', glyph: 'stop', word: 'stopped' };
    case 'failed':
      return { palette: 'failed', glyph: 'failed', word: 'failed' };
  }
}

/** A tool, in words and with its glyph. Unknown tools show their name, escaped. */
export function toolInfo(tool: string): { words: string; glyph: GlyphName; known: boolean } {
  const known = TOOLS[tool];
  if (known) return { ...known, known: true };
  return { words: oneLine(tool) || 'Unknown tool', glyph: 'file', known: false };
}

const TOOLS: Record<string, { words: string; glyph: GlyphName } | undefined> = {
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

/** Deletes and overwrites need a deliberate press and hold. */
export function needsHold(calls: readonly CallPreview[]): boolean {
  return calls.some((c) => c.risk !== 'write');
}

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

export function allowAllLabel(n: number): string {
  return `Allow all ${plural(n, 'change', 'changes')}`;
}

/** Splits a diff into lines tagged for display. Text only. */
export function diffLines(text: string): Array<{ kind: 'add' | 'del' | 'ctx'; line: string }> {
  return text.split('\n').map((line) => ({
    kind: line.startsWith('+') && !line.startsWith('+++') ? 'add' : line.startsWith('-') && !line.startsWith('---') ? 'del' : 'ctx',
    line,
  }));
}

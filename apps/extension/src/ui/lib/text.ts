/** Plain-language labels for the UI. Pure functions, easy to test and translate later. */
import type { Found, LinkStatus } from '../../background/link.ts';
import type { AdapterState, CallPreview, Card, CardStatus, ChatLimits, EffectOp, Risk, TaskState, ToolGroup } from '../../shared/protocol.ts';
import type { GlyphName } from '../../generated/glyphs.ts';
import { NEEDS_YOU_WORDS } from '../../shared/activity.ts';
import { pairFailureWords, type PairFailure } from '../../shared/pairing-words.ts';
import { toolWords } from '../../shared/tool-words.ts';
import type { AppSettings, ApprovalView, NoticeKind, PageNote, PageProblem, SentAnswer, Withdrawn } from '../../shared/internal.ts';
import { proseParts } from './visible.ts';

/**
 * The kinds of notice the panel shows, and the one place that says how each
 * looks. A status glyph always sits next to the words of its state (the
 * design's rule that a status glyph never stands beside other text):
 *
 * - `not_done`: something the user asked for, or a step of a task, did not
 *   happen. The `failed` blot, after which comes "Not done.".
 * - `app_error`: the app reported an error that belongs to no task. The
 *   `failed` blot and "The app reported an error:".
 * - `not_passed`: a message between the chat page and the app was lost. The
 *   `failed` blot and "Not passed on.".
 * - `not_read`: the AI's reply was over the size limit, so Galamay refused to
 *   read it. A rule said no: the `blocked` seal, in blue, and "Not read.".
 * - `shortened`: the user's message was passed on only in part. Not a state
 *   of anything, so no status glyph; the plain edge and "Shortened." mark it.
 * - `note`: a plain note that nothing went wrong, such as an answer that came
 *   after the request was answered in the app. No glyph and no opening
 *   words, as the desktop app's `note`.
 */
export type AlertKind = 'not_done' | 'app_error' | 'not_passed' | 'not_read' | 'shortened' | 'note';

export interface AlertLook {
  /** The status glyph, drawn in its palette's mark colour; null for none. */
  glyph: { name: GlyphName; palette: 'failed' | 'blocked' } | null;
  lead: string;
  /** Announced at once (role "alert") or politely (role "status"). */
  urgent: boolean;
}

export const ALERT_LOOK: Readonly<Record<AlertKind, AlertLook>> = {
  not_done: { glyph: { name: 'failed', palette: 'failed' }, lead: 'Not done.', urgent: true },
  app_error: { glyph: { name: 'failed', palette: 'failed' }, lead: 'The app reported an error:', urgent: true },
  not_passed: { glyph: { name: 'failed', palette: 'failed' }, lead: 'Not passed on.', urgent: true },
  not_read: { glyph: { name: 'blocked', palette: 'blocked' }, lead: 'Not read.', urgent: true },
  shortened: { glyph: null, lead: 'Shortened.', urgent: false },
  note: { glyph: null, lead: '', urgent: false },
};

/** The kind of alert the app's answer about a task is shown as: a late answer is a note, not a failure. */
export function taskErrorAlertKind(code: string | null | undefined): AlertKind {
  return code === 'not_waiting' ? 'note' : 'not_done';
}

/** The kind of alert a stored notice is shown as. */
export function noticeAlertKind(kind: NoticeKind): AlertKind {
  switch (kind) {
    case 'oversize':
      return 'not_read';
    case 'lost':
    case 'unreadable':
      return 'not_passed';
    case 'cut':
      return 'shortened';
    case 'replaced':
      return 'note';
    case 'not_sent':
      return 'not_done';
    case 'model':
      return 'note';
  }
}

const retry = (ms: number): string => `Trying again in ${Math.ceil(ms / 1000)} s.`;

/** What else the last search found, when the paired app was not among it. */
/**
 * An app that is paired with another browser refuses the connection before
 * any message, which looks the same from here as no app at all.
 */
const OTHER_BROWSER = ' If it is, it may be paired with another browser since: its Home screen says so. Then unpair there and pair this browser again.';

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

/**
 * Section 2, "Pending pairing": a first pairing cut off before it finished,
 * until an engine shows whether it kept it. Never "paired" meanwhile.
 */
export const NOT_CONFIRMED = 'Pairing not confirmed yet.';

/** The link can only work once this browser is paired (again): the status line offers "Pair with the app". */
export function linkNeedsPairing(s: LinkStatus): boolean {
  return (
    s.kind === 'not_paired' ||
    s.kind === 'old_pairing' ||
    s.kind === 'pairing_failed' ||
    ((s.kind === 'app_not_found' || s.kind === 'disconnected') && s.found === 'other_app')
  );
}

export function linkStatusText(s: LinkStatus): string {
  switch (s.kind) {
    case 'not_paired':
      return 'Not paired with the Galamay app.';
    case 'old_pairing':
      return 'Galamay was updated, and the old pairing no longer works. Pair this browser with the app again.';
    case 'connecting':
      return s.unconfirmed ? `${NOT_CONFIRMED} Connecting to the Galamay app…` : 'Connecting to the Galamay app…';
    case 'pairing':
      return 'Pairing…';
    case 'connected':
      return s.appVersion ? `Connected to the Galamay app (version ${s.appVersion}).` : 'Connected to the Galamay app.';
    case 'app_not_found':
      return s.unconfirmed
        ? `${NOT_CONFIRMED} The Galamay app was not found. Is it running?${foundText(s.found)} ${retry(s.retryInMs)}`
        : `The paired Galamay app was not found. Is it running?${s.found === 'nothing' ? OTHER_BROWSER : foundText(s.found)} ${retry(s.retryInMs)}`;
    case 'disconnected':
      return `${s.unconfirmed ? `${NOT_CONFIRMED} ` : ''}Lost the connection to the Galamay app.${foundText(s.found)} ${retry(s.retryInMs)}`;
    case 'pairing_failed':
      return `Pairing failed: ${pairFailureText(s.reason, s.message, s.cause)}`;
  }
}

/**
 * The words of section 2 for a pairing that did not pair, to follow
 * "Pairing failed:". `cause` is the engine's, for `pairing_closed`.
 */
export function pairFailureText(reason: PairFailure, message: string, cause?: string): string {
  const words = pairFailureWords(reason, cause, message);
  // After the colon the sentence goes on in lower case, except for the name.
  return words.startsWith('Galamay') ? words : words.charAt(0).toLowerCase() + words.slice(1);
}

export function adapterStateText(s: AdapterState): string {
  switch (s) {
    case 'ready':
      return 'Ready';
    case 'busy':
      return 'The AI is answering';
    // The same words as the chip on the page.
    case 'signed_out':
    case 'message_cap':
    case 'captcha':
    case 'needs_user':
      return NEEDS_YOU_WORDS[s];
    case 'error':
      return 'Galamay cannot read this chat page';
  }
}

/**
 * What keeps Galamay from working on a page of a supported site, in plain
 * words. Null when nothing does.
 */
export function pageProblemText(problems: readonly PageProblem[]): string | null {
  if (problems.includes('off_route')) return 'Not a chat page of this site. Open a chat to use Galamay here.';
  if (problems.includes('design')) return 'This version of the chat page is not supported yet, so Galamay does nothing on it.';
  const parts: string[] = [];
  if (problems.includes('composer')) parts.push('the message box');
  if (problems.includes('messages')) parts.push('the list of messages');
  if (parts.length === 0) return null;
  return `Galamay cannot find ${parts.join(' or ')} on this page. The site may have changed; Galamay does nothing here until it is updated.`;
}

/** The quiet line shown when the last probe of the page said it does not look the way the site's adapter expects. */
export const PROBE_PROBLEM_TEXT = "This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.";

/** What the user should know about the chat page, in plain words, by the site's name. */
export function pageNoteText(note: PageNote, site: string): string {
  const words: Record<PageNote, string> = {
    web_search: `${site}'s web search is on, so the AI may mix web content into its replies, Galamay's requests and results included. Galamay does not switch it off; you can, on the page. It may come back on when the page reloads.`,
    background: "This chat's tab is in the background. Open it so the site goes on.",
    site_asks: `${site} is asking to allow something. Answer it in the chat.`,
  };
  return words[note];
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
/** A time span in milliseconds, in whole seconds, minutes and hours: "8 s", "3 min 12 s", "2 h 5 min". */
export function durationText(ms: number): string {
  const s = Math.floor(Math.max(0, ms) / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m} min ${s % 60} s`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

/**
 * What the app's attachment settings mean on the site shown, or null when
 * they do not matter there (the app does not let the AI attach files).
 */
export function filesNoteText(app: AppSettings | null, site: { name: string; attach?: 'unconfirmed' | 'verified' | 'none' } | null): string | null {
  if (app === null || site === null || site.attach === 'none' || !app.aiAttachments) return null;
  const long = app.longResultsAsFile ? ' Long results go as an attached text file too.' : '';
  const unconfirmed = site.attach === 'verified' ? '' : ` Attaching files on ${site.name} has not been confirmed yet.`;
  return `Files a connected server returns are attached to Galamay's messages on ${site.name}. They may count against the site's upload limits.${long}${unconfirmed}`;
}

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

/** A task the app did not name after it reconnected: it is shown as ended (section 3, "After welcome"). */
export const GONE_TEXT = 'Ended';
export const GONE_LOOK: StatusLook = { palette: 'paused', glyph: 'stop', word: 'ended' };

/** Why a request the panel showed was withdrawn. */
export function withdrawnText(why: Withdrawn): string {
  switch (why) {
    case 'ended':
      return 'The Galamay app reconnected and reports that this task no longer waits for an answer. Nothing was approved or denied.';
    case 'closed':
      return 'The Galamay app reconnected and did not send this request again, so it is closed. Nothing was approved or denied.';
    case 'unknown':
      // Shown under the task's own GONE_WORDS line.
      return 'The Galamay app no longer has the task this request belonged to. Nothing was approved or denied.';
  }
}

/** A tool, in words and with its glyph. Unknown tools show their name, escaped. */
export function toolInfo(tool: string): { words: string; glyph: GlyphName; known: boolean } {
  const glyph = TOOL_GLYPHS[tool];
  const words = toolWords(tool);
  if (words !== null) return { words, glyph: glyph ?? 'running', known: true };
  // Shown with proseParts(words, true): on one line, hidden characters escaped before white space is flattened.
  return { words: proseParts(tool, true).length > 0 ? tool : 'Unknown tool', glyph: 'file', known: false };
}

const TOOL_GLYPHS: Record<string, GlyphName | undefined> = {
  'fs.list': 'list',
  'fs.stat': 'file',
  'fs.read': 'read',
  'fs.find': 'list',
  'fs.search': 'read',
  'fs.outline': 'list',
  'fs.tree': 'list',
  'fs.mkdir': 'mkdir',
  'fs.write': 'write',
  'fs.edit': 'write',
  'fs.replace': 'write',
  'fs.patch': 'write',
  'notebook.read': 'read',
  'notebook.edit': 'write',
  'fs.watch': 'read',
  'fs.watch.read': 'read',
  'fs.watch.stop': 'deny',
  'fs.copy': 'copy',
  'fs.move': 'move',
  'fs.delete': 'delete',
  'proc.run': 'running',
  'proc.read': 'read',
  'proc.stop': 'deny',
  'proc.list': 'list',
  'tools.list': 'list',
  'fs.count': 'list',
  'fs.hash': 'file',
  'fs.diff': 'read',
  'fs.attach': 'file',
  'fs.zip': 'write',
  'fs.unzip': 'write',
  'fs.restore': 'write',
  'proc.restart': 'running',
  'proc.shell': 'running',
  'proc.write': 'running',
  'proc.ports': 'list',
  'git.status': 'list',
  'git.diff': 'read',
  'git.log': 'list',
  'git.commit': 'write',
  'git.worktree_add': 'write',
  'git.worktree_remove': 'delete',
  'clipboard.read': 'read',
  'clipboard.write': 'write',
  'screen.capture': 'read',
  'web.fetch': 'read',
  'web.search': 'read',
  'http.request': 'running',
  'todo.write': 'write',
  'todo.read': 'read',
  'notes.read': 'read',
  'notes.write': 'write',
  'skills.list': 'list',
  'skills.read': 'read',
  'plan.enter': 'list',
  'plan.submit': 'list',
  'galamay.help': 'read',
  'project.instructions': 'read',
  'sys.info': 'read',
  'sqlite.query': 'read',
  'sqlite.schema': 'list',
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
  run: 'Run a command in',
  call: 'Use a tool of a connected server:',
};

/** What a call risks, in words. */
export const RISK_WORDS: Record<Risk, string> = {
  write: 'Creates or moves files',
  overwrite: "Replaces a file's content",
  delete: "Deletes (moves to Galamay's trash)",
  run: 'Runs a command (Galamay cannot undo it)',
  external: 'Uses a tool of a connected server (Galamay cannot undo it)',
};

/**
 * Calls that show the user what only the Galamay app may show (the text on the
 * clipboard, a picture of the screen). The app refuses an Allow from here, so
 * this panel offers Deny only.
 */
const APP_ONLY_TOOLS: ReadonlySet<string> = new Set(['clipboard.read', 'screen.capture']);

export function appOnly(call: Pick<CallPreview, 'tool'>): boolean {
  return APP_ONLY_TOOLS.has(call.tool);
}

/** Said in place of Allow for a call that only the Galamay app can allow. */
export const APP_ONLY_WORDS = 'This can be allowed only in the Galamay app, which shows you the text or picture first. You can deny it here.';

/** Deletes and overwrites need a deliberate press and hold. */
export function needsHold(calls: readonly CallPreview[]): boolean {
  return calls.some((c) => c.risk !== 'write' || isFolderMove(c));
}

/**
 * Moving a whole folder: a move whose preview lists what the folder holds.
 * It needs approval every time, is never allowed for the rest of the task
 * (a decision that tries gets bad_message) and counts as a delete for the
 * approval modes.
 */
export function isFolderMove(c: CallPreview): boolean {
  return c.contents !== undefined && c.effects.some((e) => e.op === 'move');
}

/** "Also allow for this task" is offered only when every call shown creates something and none moves a folder. */
export function canRememberForTask(calls: readonly CallPreview[]): boolean {
  return calls.length > 0 && calls.every((c) => c.risk === 'write' && !isFolderMove(c));
}

/**
 * A change simple enough to be shown in one row among others like it, as in
 * the desktop app: one folder made, or one file copied or moved without
 * replacing anything, which can be undone.
 */
export function isBrief(c: CallPreview): boolean {
  const [only, ...more] = c.effects;
  return (
    c.risk === 'write' &&
    c.reversible &&
    more.length === 0 &&
    only !== undefined &&
    (only.op === 'mkdir' || only.op === 'copy' || only.op === 'move') &&
    c.contents === undefined &&
    c.content === undefined &&
    c.command === undefined &&
    c.external === undefined &&
    !appOnly(c)
  );
}

/** From this many simple changes on, they are shown as rows. */
export const BRIEF_FROM = 3;

/** The reason most of the calls share; a row with another one shows its own. */
export function commonReason(calls: readonly CallPreview[]): string {
  const counts = new Map<string, number>();
  for (const c of calls) counts.set(c.reason, (counts.get(c.reason) ?? 0) + 1);
  return [...counts].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '';
}

/** The approve button's label: the action, never "OK" or "Approve". */
export function allowLabel(p: CallPreview): string {
  if (p.risk === 'delete') return 'Delete';
  if (p.risk === 'overwrite' && (p.tool === 'fs.edit' || p.tool === 'fs.replace' || p.tool === 'fs.patch' || p.tool === 'notebook.edit')) return p.effects.length > 1 ? 'Change files' : 'Change file';
  if (p.risk === 'overwrite') return 'Replace file';
  if (p.risk === 'run') return 'Run command';
  if (p.tool === 'chat.ask') return 'Send';
  if (p.risk === 'external') return 'Use tool';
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

/**
 * A call answered from this panel that the app has not settled yet. The
 * words say what was sent, never what happened: the app's cards say that.
 */
/**
 * Why a skipped card did not run, from its `skipped_after`: the words, and
 * the summary of the call that caused it when the task's cards of the same
 * step still hold it (card ids are `<task>:<step>:<call id>`). Null when the
 * card names no cause.
 */
export function skipCause(card: Card, cards: readonly Card[]): { words: string; summary: string | null; callId: string } | null {
  const after = card.skipped_after;
  if (card.status !== 'skipped' || after === undefined || after === '') return null;
  const step = card.id.endsWith(card.call_id) ? card.id.slice(0, card.id.length - card.call_id.length) : null;
  const cause = step === null ? undefined : cards.find((c) => c.id === step + after);
  if (!cause) return { words: 'Not run, because an earlier call in this step did not succeed. Its call id:', summary: null, callId: after };
  const how =
    cause.status === 'denied' ? 'was denied' : cause.status === 'blocked' ? 'was blocked' : cause.status === 'failed' ? 'failed' : 'did not succeed';
  return { words: `Not run, because an earlier call in this step ${how}:`, summary: cause.summary, callId: after };
}

/**
 * The listed changes after `callId` in this request that denying it would
 * stop: the ones not already answered "deny". Only the calls listed here are
 * counted; changes the approval mode let go ahead are not listed.
 */
export function changesAfter(approval: ApprovalView, callId: string): number {
  const at = approval.calls.findIndex((c) => c.call_id === callId);
  if (at < 0) return 0;
  return approval.calls.slice(at + 1).filter((c) => approval.sent[c.call_id] !== 'deny').length;
}

/** The warning under Deny for a call with listed changes after it. */
export function denyCascadeText(n: number): string {
  return `Denying this also stops ${n === 1 ? 'the change listed after it' : `the ${String(n)} changes listed after it`} in this step, and any other change after it that would go ahead without asking. They show as skipped, naming this one.`;
}

export function sentText(answer: SentAnswer): string {
  return answer === 'allow' ? 'You allowed this. Waiting for the Galamay app to confirm.' : 'You denied this. Waiting for the Galamay app to confirm.';
}

/** The chip of a call answered from this panel and not settled yet. */
export const SENT_LOOK: StatusLook = { palette: 'waiting', glyph: 'waiting', word: 'waiting' };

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

const GROUP_NAMES: Record<ToolGroup, string> = {
  commands: 'Commands',
  git: 'Git',
  web: 'Web',
  servers: 'Tool servers',
  computer: 'This computer',
  databases: 'Databases',
};

/** What the user lets a chat do, in the words the Galamay app uses. */
export function limitsWords(l: ChatLimits): { name: string; line: string; off: string | null } {
  const off = l.off.length === 0 ? null : `Tools off in this chat: ${l.off.map((g) => GROUP_NAMES[g]).join(', ')}.`;
  if (l.plan) return { name: 'Plan mode', line: 'Only tools that read run until you approve a plan in the Galamay app.', off };
  switch (l.access) {
    case 'read_only':
      return { name: 'Read only', line: 'Only tools that change nothing run. You change this in the Galamay app.', off };
    case 'read_write':
      return { name: 'Read and write', line: 'Files can be changed. No commands and no tool servers. You change this in the Galamay app.', off };
    case 'full':
      return { name: 'Full access', line: 'Everything your folders, commands and approval mode allow. You change this in the Galamay app.', off };
  }
}

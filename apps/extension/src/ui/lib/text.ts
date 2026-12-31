/**
 * Plain-language labels for the UI, in the user's language. Pure functions,
 * easy to test. This loads after the language is set, so constants may hold
 * translated words.
 */
import type { UpdateNote } from '../../background/app-copy.ts';
import type { Found, LinkStatus } from '../../background/link.ts';
import type { AdapterState, CallPreview, Card, CardStatus, ChatLimits, EffectOp, ProcessEnd, ProcessEntry, TaskState, ToolGroup } from '../../shared/protocol.ts';
import type { GlyphName } from '../../generated/glyphs.ts';
import { NEEDS_YOU_WORDS } from '../../shared/activity.ts';
import { pairFailureWords, type PairFailure } from '../../shared/pairing-words.ts';
import { toolWords } from '../../shared/tool-words.ts';
import type { AppSettings, ApprovalView, NoticeKind, PageNote, PageProblem, SentAnswer, Withdrawn } from '../../shared/internal.ts';
import { proseParts } from './visible.ts';
import { linkNeedsPairing } from '../../shared/link-need.ts';
import { language, num, say, tr, trKey, trn } from '../../generated/i18n/tr.ts';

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
  not_done: { glyph: { name: 'failed', palette: 'failed' }, lead: tr('Not done.'), urgent: true },
  app_error: { glyph: { name: 'failed', palette: 'failed' }, lead: tr('The app reported an error:'), urgent: true },
  not_passed: { glyph: { name: 'failed', palette: 'failed' }, lead: tr('Not passed on.'), urgent: true },
  not_read: { glyph: { name: 'blocked', palette: 'blocked' }, lead: tr('Not read.'), urgent: true },
  shortened: { glyph: null, lead: tr('Shortened.'), urgent: false },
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

/** What the side panel says about a newer extension in the app (src/background/app-copy.ts). */
export function updateNoteText(note: UpdateNote): string {
  switch (note) {
    case 'press_reload':
      return tr('Galamay needs an update. Press the reload button of Galamay on the extensions page of the browser.');
    case 'load_app_folder':
      return tr('Galamay needs an update. Load it from the folder the app shows under Settings, Browser. Remove this one first and pair again, because the extension gets a new id. It starts in every chat: set Only when I ask, or switched-off sites, again. After that, updates come by themselves.');
  }
}

/**
 * An app that is paired with another browser refuses the connection before
 * any message, which looks the same from here as no app at all. Said under
 * "Still not connecting?".
 */
export const OTHER_BROWSER = tr('If it is running, it may be paired with another browser since: its Home screen says so. Then unpair there and pair this browser again.');

/** What else the last search found: a whole sentence, to stand after another one. */
function foundText(found: Exclude<Found, 'nothing'>): string {
  switch (found) {
    case 'other_app':
      return tr('A Galamay app answered, but not the one this browser is paired with. If you removed the pairing in the app, pair again.');
    case 'needs_update':
      return tr('Galamay needs an update: an app of another version answered.');
  }
}

/** Whole sentences one after another. */
const sentences = (...parts: string[]): string => parts.filter((p) => p !== '').join(' ');

/**
 * Section 2, "Pending pairing": a first pairing cut off before it finished,
 * until an engine shows whether it kept it. Never "paired" meanwhile.
 */
export const NOT_CONFIRMED = tr('Pairing not confirmed yet.');

export { linkNeedsPairing };

export function linkStatusText(s: LinkStatus): string {
  switch (s.kind) {
    case 'not_paired':
      return tr('Not paired with the Galamay app.');
    case 'old_pairing':
      return tr('Galamay was updated, and the old pairing no longer works. Pair this browser with the app again.');
    case 'connecting':
      return sentences(s.unconfirmed ? NOT_CONFIRMED : '', tr('Connecting to the Galamay app…'));
    case 'pairing':
      return tr('Pairing…');
    case 'connected':
      return s.appVersion ? tr('Connected to the Galamay app (version {version}).', { version: s.appVersion }) : tr('Connected to the Galamay app.');
    // One line and one thing to do; the next try comes by itself.
    case 'app_not_found':
    case 'disconnected':
      return sentences(s.unconfirmed ? NOT_CONFIRMED : '', s.found === 'nothing' ? tr('Open the Galamay app.') : foundText(s.found));
    case 'pairing_failed':
      return tr('Pairing failed: {why}', { why: pairFailureText(s.reason, s.message, s.cause) });
  }
}

/**
 * The words of section 2 for a pairing that did not pair, to follow
 * "Pairing failed:". `cause` is the engine's, for `pairing_closed`.
 */
export function pairFailureText(reason: PairFailure, message: string, cause?: string): string {
  const words = say(pairFailureWords(reason, cause, message));
  // After the colon an English sentence goes on in lower case, except for the name. Other languages keep their capitals.
  return language() !== 'en' || words.startsWith('Galamay') ? words : words.charAt(0).toLowerCase() + words.slice(1);
}

export function adapterStateText(s: AdapterState): string {
  switch (s) {
    case 'ready':
      return tr('Ready');
    case 'busy':
      return tr('The AI is answering');
    // The same words as the chip on the page.
    case 'signed_out':
    case 'message_cap':
    case 'captcha':
    case 'needs_user':
      return trKey(NEEDS_YOU_WORDS[s]);
    case 'error':
      return tr('Galamay cannot read this chat page');
  }
}

/**
 * What keeps Galamay from working on a page of a supported site, in plain
 * words. Null when nothing does.
 */
export function pageProblemText(problems: readonly PageProblem[]): string | null {
  if (problems.includes('off_route')) return tr('Not a chat page of this site. Open a chat to use Galamay here.');
  if (problems.includes('design')) return tr('This version of the chat page is not supported yet, so Galamay does nothing on it.');
  const composer = problems.includes('composer');
  const messages = problems.includes('messages');
  if (composer && messages) return tr('Galamay cannot find the message box or the list of messages on this page. The site may have changed; Galamay does nothing here until it is updated.');
  if (composer) return tr('Galamay cannot find the message box on this page. The site may have changed; Galamay does nothing here until it is updated.');
  if (messages) return tr('Galamay cannot find the list of messages on this page. The site may have changed; Galamay does nothing here until it is updated.');
  return null;
}

/** The quiet line shown when the last probe of the page said it does not look the way the site's adapter expects. */
export const PROBE_PROBLEM_TEXT = tr("This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.");

/** What the user should know about the chat page, in plain words, by the site's name. */
export function pageNoteText(note: PageNote, site: string): string {
  const words: Record<PageNote, string> = {
    web_search: tr("{site}'s web search is on, so the AI may mix web content into its replies, Galamay's requests and results included. Galamay does not switch it off; you can, on the page. It may come back on when the page reloads.", { site }),
    background: tr("This chat's page is not on screen: its tab is in the background, or another window covers the browser. Show it so the site goes on."),
    site_asks: tr('{site} is asking to allow something. Answer it in the chat.', { site }),
  };
  return words[note];
}

export function taskStateText(s: TaskState | null): string {
  switch (s) {
    case null:
      return tr('Starting');
    case 'running':
      return tr('Running');
    case 'waiting_approval':
      return tr('Waiting for your approval');
    case 'paused':
      return tr('Paused');
    case 'done':
      return tr('Done');
    case 'stopped':
      return tr('Stopped');
    case 'failed':
      return tr('Failed');
  }
}

export function cardStatusText(s: CardStatus): string {
  switch (s) {
    case 'waiting':
      return tr('waiting');
    case 'needs_approval':
      return tr('needs approval');
    case 'running':
      return tr('running');
    case 'done':
      return tr('done');
    case 'failed':
      return tr('failed');
    case 'blocked':
      return tr('blocked');
    case 'denied':
      return tr('denied');
    case 'skipped':
      return tr('skipped');
    case 'undone':
      return tr('undone');
  }
}

/** A size: exact bytes, with a rounded figure in KB, MB or GB from 1 KB up (1 KB = 1,024 bytes). */
/** A time span in milliseconds, in whole seconds, minutes and hours: "8 s", "3 min 12 s", "2 h 5 min". */
export function durationText(ms: number): string {
  const s = Math.floor(Math.max(0, ms) / 1000);
  if (s < 60) return tr('{s} s', { s: String(s) });
  const m = Math.floor(s / 60);
  if (m < 60) return tr('{m} min {s} s', { m: String(m), s: String(s % 60) });
  return tr('{h} h {m} min', { h: String(Math.floor(m / 60)), m: String(m % 60) });
}

/**
 * What the app's attachment settings mean on the site shown, or null when
 * they do not matter there (the app does not let the AI attach files).
 */
export function filesNoteText(app: AppSettings | null, site: { name: string; attach?: 'unconfirmed' | 'verified' | 'none' } | null): string | null {
  if (app === null || site === null || site.attach === 'none' || !app.aiAttachments) return null;
  const long = app.longResultsAsFile ? tr('Long results go as an attached text file too.') : '';
  const unconfirmed = site.attach === 'verified' ? '' : tr('Attaching files on {site} has not been confirmed yet.', { site: site.name });
  return sentences(tr("Files a connected server returns are attached to Galamay's messages on {site}. They may count against the site's upload limits.", { site: site.name }), long, unconfirmed);
}

export function bytesText(n: number): string {
  const exact = trn(n, '{n} byte', '{n} bytes');
  const units = [
    (size: string) => tr('{size} KB ({exact})', { size, exact }),
    (size: string) => tr('{size} MB ({exact})', { size, exact }),
    (size: string) => tr('{size} GB ({exact})', { size, exact }),
    (size: string) => tr('{size} TB ({exact})', { size, exact }),
  ];
  let v = n;
  let u = -1;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  const sized = units[u];
  if (sized === undefined) return exact;
  return sized(v >= 100 ? num(Math.round(v)) : num(v, { maximumFractionDigits: 1 }));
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
  waiting: { palette: 'waiting', glyph: 'waiting', word: tr('waiting') },
  needs_approval: { palette: 'approval', glyph: 'needs-approval', word: tr('needs approval') },
  running: { palette: 'running', glyph: 'running', word: tr('running') },
  done: { palette: 'done', glyph: 'done', word: tr('done') },
  failed: { palette: 'failed', glyph: 'failed', word: tr('failed') },
  blocked: { palette: 'blocked', glyph: 'blocked', word: tr('blocked') },
  denied: { palette: 'waiting', glyph: 'denied', word: tr('denied') },
  skipped: { palette: 'paused', glyph: 'stop', word: tr('skipped') },
  undone: { palette: 'waiting', glyph: 'undone', word: tr('undone') },
};

/** The look of a task's state; `null` is a task the engine has not named a state for yet. */
export function taskLook(s: TaskState | null): StatusLook {
  switch (s) {
    case null:
    case 'running':
      return { palette: 'running', glyph: 'running', word: tr('running') };
    case 'waiting_approval':
      return { palette: 'approval', glyph: 'needs-approval', word: tr('needs approval') };
    case 'paused':
      return { palette: 'paused', glyph: 'paused', word: tr('paused') };
    case 'done':
      return { palette: 'done', glyph: 'done', word: tr('done') };
    case 'stopped':
      return { palette: 'paused', glyph: 'stop', word: tr('stopped') };
    case 'failed':
      return { palette: 'failed', glyph: 'failed', word: tr('failed') };
  }
}

/** A task the app did not name after it reconnected: it is shown as ended (section 3, "After welcome"). */
export const GONE_TEXT = tr('Ended');
export const GONE_LOOK: StatusLook = { palette: 'paused', glyph: 'stop', word: tr('ended') };

/** Why a request the panel showed was withdrawn. */
export function withdrawnText(why: Withdrawn): string {
  switch (why) {
    case 'ended':
      return tr('The Galamay app reconnected and reports that this task no longer waits for an answer. Nothing was approved or denied.');
    case 'closed':
      return tr('The Galamay app reconnected and did not send this request again, so it is closed. Nothing was approved or denied.');
    case 'unknown':
      // Shown under the task's own GONE_WORDS line.
      return tr('The Galamay app no longer has the task this request belonged to. Nothing was approved or denied.');
  }
}

/** A tool, in words and with its glyph. Unknown tools show their name, escaped. */
export function toolInfo(tool: string): { words: string; glyph: GlyphName; known: boolean } {
  const glyph = TOOL_GLYPHS[tool];
  const words = toolWords(tool);
  if (words !== null) return { words, glyph: glyph ?? 'running', known: true };
  // Shown with proseParts(words, true): on one line, hidden characters escaped before white space is flattened.
  return { words: proseParts(tool, true).length > 0 ? tool : tr('Unknown tool'), glyph: 'file', known: false };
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
  list: tr('List'),
  stat: tr('Look at'),
  read: tr('Read'),
  mkdir: tr('Create the folder'),
  write: tr('Create the file'),
  overwrite: tr('Replace the content of'),
  copy: tr('Copy'),
  move: tr('Move'),
  delete: tr("Move to Galamay's trash"),
  run: tr('Run a command in'),
  call: tr('Use a tool of a connected server:'),
};

/**
 * Whether a call's summary says more than the rest of its request. It does
 * not for a folder made, or a file copied, moved or deleted (the list of
 * what will change names it all) or a command (its line is shown). Every other
 * summary stays: for a commit, a tool of a server and more it is the only
 * place that names what the call does.
 */
export function saysMore(call: CallPreview): boolean {
  if (call.command !== undefined && (call.tool === 'proc.run' || call.tool === 'proc.shell')) return false;
  return !(/^fs\.(mkdir|copy|move|delete)$/.test(call.tool) && call.effects.length > 0);
}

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
export const APP_ONLY_WORDS = tr('This can be allowed only in the Galamay app, which shows you the text or picture first. You can deny it here.');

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

/** A commit, another change by Git and a folder note create something, and still need an answer each time. */
function asksEachTime(c: CallPreview): boolean {
  return c.tool.startsWith('git.') || c.tool === 'notes.write';
}

/** An answer can be remembered for the task only when every call shown creates something, none moves a folder and none asks each time. */
export function canRememberForTask(calls: readonly CallPreview[]): boolean {
  return calls.length > 0 && calls.every((c) => c.risk === 'write' && !isFolderMove(c) && !asksEachTime(c));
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
  if (p.risk === 'delete') return tr('Delete');
  if (p.risk === 'overwrite' && (p.tool === 'fs.edit' || p.tool === 'fs.replace' || p.tool === 'fs.patch' || p.tool === 'notebook.edit')) return p.effects.length > 1 ? tr('Change files') : tr('Change file');
  if (p.risk === 'overwrite') return tr('Replace file');
  if (p.risk === 'run') return tr('Run command');
  if (p.tool === 'chat.ask') return tr('Send');
  if (p.risk === 'external') return tr('Use tool');
  switch (p.tool) {
    case 'fs.mkdir':
      return tr('Create folder');
    case 'fs.write':
      return tr('Create file');
    case 'fs.copy':
      return tr('Copy file');
    case 'fs.move':
      return tr('Move');
    default:
      return tr('Allow this change');
  }
}

/** The words on a button that is pressed and held, for the labels `allowLabel` gives a call that needs it. */
export function holdText(label: string): string {
  const whole: ReadonlyArray<readonly [string, string]> = [
    [tr('Delete'), tr('Hold to delete')],
    [tr('Change files'), tr('Hold to change files')],
    [tr('Change file'), tr('Hold to change file')],
    [tr('Replace file'), tr('Hold to replace file')],
    [tr('Run command'), tr('Hold to run command')],
    [tr('Send'), tr('Hold to send')],
    [tr('Use tool'), tr('Hold to use tool')],
    [tr('Move'), tr('Hold to move')],
    [tr('Allow this change'), tr('Hold to allow this change')],
  ];
  return whole.find(([l]) => l === label)?.[1] ?? `Hold to ${label.toLowerCase()}`;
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
  if (!cause) return { words: tr('Not run, because an earlier call in this step did not succeed. Its call id:'), summary: null, callId: after };
  const words =
    cause.status === 'denied'
      ? tr('Not run, because an earlier call in this step was denied:')
      : cause.status === 'blocked'
        ? tr('Not run, because an earlier call in this step was blocked:')
        : cause.status === 'failed'
          ? tr('Not run, because an earlier call in this step failed:')
          : tr('Not run, because an earlier call in this step did not succeed:');
  return { words, summary: cause.summary, callId: after };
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
  return trn(
    n,
    'Denying this also stops the change listed after it in this step, and any other change after it that would go ahead without asking. They show as skipped, naming this one.',
    'Denying this also stops the {n} changes listed after it in this step, and any other change after it that would go ahead without asking. They show as skipped, naming this one.',
    { n: String(n) },
  );
}

export function sentText(answer: SentAnswer): string {
  return answer === 'allow' ? tr('You allowed this. Waiting for the Galamay app to confirm.') : tr('You denied this. Waiting for the Galamay app to confirm.');
}

/** The chip of a call answered from this panel and not settled yet. */
export const SENT_LOOK: StatusLook = { palette: 'waiting', glyph: 'waiting', word: tr('waiting') };

export function allowAllLabel(n: number): string {
  return trn(n, 'Allow all {n} change', 'Allow all {n} changes');
}

/** Splits a diff into lines tagged for display. Text only. */
export function diffLines(text: string): Array<{ kind: 'add' | 'del' | 'ctx'; line: string }> {
  return text.split('\n').map((line) => ({
    kind: line.startsWith('+') && !line.startsWith('+++') ? 'add' : line.startsWith('-') && !line.startsWith('---') ? 'del' : 'ctx',
    line,
  }));
}

const GROUP_NAMES: Record<ToolGroup, string> = {
  commands: tr('Commands'),
  git: tr('Git'),
  web: tr('Web'),
  servers: tr('Tool servers'),
  computer: tr('This computer'),
  databases: tr('Databases'),
};

/** What the user lets a chat do, in the words the Galamay app uses. */
export function limitsWords(l: ChatLimits): { name: string; line: string; off: string | null } {
  const off = l.off.length === 0 ? null : tr('Tools off in this chat: {groups}.', { groups: l.off.map((g) => GROUP_NAMES[g]).join(', ') });
  if (l.plan) return { name: tr('Plan mode'), line: tr('Only tools that read run until you approve a plan in the Galamay app.'), off };
  switch (l.access) {
    case 'read_only':
      return { name: tr('Read only'), line: tr('Only tools that change nothing run. You change this in the Galamay app.'), off };
    case 'read_write':
      return { name: tr('Read and write'), line: tr('Files can be changed. No commands and no tool servers. You change this in the Galamay app.'), off };
    case 'full':
      return { name: tr('Full access'), line: tr('Everything your folders, commands and approval mode allow. You change this in the Galamay app.'), off };
  }
}

/**
 * How an ended process ended. An older app sends no `ended`: its words are
 * read then, and only what clearly failed is a failure.
 */
export function processEnd(p: Pick<ProcessEntry, 'state' | 'ended'>): ProcessEnd {
  if (p.ended !== undefined) return p.ended;
  if (p.state.startsWith('could not start')) return 'failed';
  const code = /^exited with code (-?\d+)$/.exec(p.state)?.[1];
  if (code !== undefined) return code === '0' ? 'ok' : 'failed';
  return 'stopped';
}

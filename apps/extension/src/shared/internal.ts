/**
 * Messages between the extension's own parts (content script, background
 * service worker, side panel and pairing page). They travel over
 * `chrome.runtime` ports, never over `window.postMessage` or DOM events, so
 * page scripts cannot see or send them. The receiving side still validates
 * every message, because a content script runs next to a hostile page.
 */
import {
  ADAPTER_STATES,
  REMEMBER,
  REPLY_MAX_CHARS,
  type AdapterState,
  type CallPreview,
  type Card,
  type DecidedCall,
  type PathStyle,
  type Remember,
  type TaskState,
  type UndoFailure,
} from './protocol.ts';
import { isB64Value } from './auth.ts';
import type { LinkStatus, PairResult } from '../background/link.ts';

export const CONTENT_PORT = 'galamay-content';
export const PANEL_PORT = 'galamay-panel';

/** Every text the extension types into a chat starts with this (protocol section 5). */
export const GALAMAY_MARKER = '[galamay';
export const INSTRUCTIONS_START = '[galamay instructions]';
export const INSTRUCTIONS_END = '[/galamay instructions]';
export const RESULTS_START = '[galamay results]';
export const RESULTS_END = '[/galamay results]';

/**
 * The only words the in-page status chip can show. Nothing else ever reaches
 * the page. `not sent`: a message the user sent was held back because
 * Galamay's instructions could not be added to it (shown for a short while).
 * `off`: Galamay is switched off in the browser (or on this site) and leaves
 * the page alone.
 */
export const CHIP_WORDS = ['idle', 'working', 'needs approval', 'paused', 'not sent', 'off'] as const;
export type ChipWord = (typeof CHIP_WORDS)[number];

/**
 * Send failures where the text was certainly not sent. `not_recorded`: the
 * record that keeps a send from being typed twice could not be stored, so
 * nothing was typed. `not_inserted`: the composer did not take the text as
 * text and was emptied again. (`pasted_as_attachment` is final: the site
 * made the text an attachment, which was removed; typing it again would do
 * the same.) The engine's single
 * retry of the same `(task, seq)` may type these. Every other result
 * (success, `not_sent`, `page_left_during_send` and anything unknown) is
 * final: a repeat gets the same answer and nothing is typed.
 */
export function notTyped(error: string | undefined): boolean {
  if (error === undefined) return false;
  return (
    error === SWITCHED_OFF ||
    error.startsWith('provider_') ||
    error === 'adapter_stopped' ||
    error === 'composer_not_found' ||
    error === 'composer_not_empty' ||
    error === 'composer_changed' ||
    error === 'send_button_unavailable' ||
    error === 'tab_not_available' ||
    error === 'not_recorded' ||
    error === 'not_inserted'
  );
}

/**
 * The `delivery` error for a text the app asked to type while Galamay is
 * switched off for that tab: nothing was typed. The engine sends it once
 * more and then pauses the task, quoting these words (protocol section 9,
 * "Delivery"); the user lets the task go on by switching Galamay on and
 * sending a message in the chat.
 */
export const SWITCHED_OFF = 'Galamay is switched off in the browser';

/** Longest provider id taken from the side panel. */
const MAX_PROVIDER = 64;

/** Longest key for one `(task, seq)` send. */
const MAX_KEY = 600;

const MAX_TEXT = 1024 * 1024;

// ---- content script -> background ------------------------------------------

/**
 * What keeps Galamay from working on a page of a supported site, named for
 * the side panel: not one of the site's chat pages, a design of the site
 * Galamay does not support, or a part it works with that is not found.
 */
export const PAGE_PROBLEMS = ['off_route', 'design', 'composer', 'messages'] as const;
export type PageProblem = (typeof PAGE_PROBLEMS)[number];

/**
 * Which conversation a message is about. `chatId` is the provider's own id
 * read from the page address (null when it has none); `session` is a random
 * token the content script makes for each page load and each new chat.
 * Neither goes on the wire as is: the background derives `chat` from them.
 */
export interface Conv {
  chatId: string | null;
  session: string;
}

/**
 * A finished reply. `text` is null when the reply is longer than the limit
 * of protocol section 3 ("Reply size"): such a reply is never read further
 * or sent on, only its length `chars` (UTF-16 code units) is.
 */
export interface ReplyReport {
  turn: number;
  text: string | null;
  chars: number;
  complete: boolean;
  /** The reply replaces one already reported for this turn (regenerated, or the message that asked was edited). */
  again?: boolean;
}

export type ContentToBg =
  /** `lost`: messages this page could not keep for the worker since its last hello. */
  | ({ k: 'hello'; state: AdapterState; inflight: string[]; lost: number; problems?: PageProblem[] } & Conv)
  | ({ k: 'state'; state: AdapterState; problems?: PageProblem[] } & Conv)
  | ({ k: 'user_message'; text: string; turn: number } & Conv)
  | ({ k: 'expect'; turn: number } & Conv)
  | ({ k: 'assistant_done' } & ReplyReport & Conv)
  | { k: 'delivery'; rid: string; key: string; ok: boolean; error?: string }
  | { k: 'instructions_delivered'; chatId: string; hash: string }
  /**
   * The user's own message could not get the instruction block in front of
   * it as text (`not_inserted`), or the site made it an attachment
   * (`pasted_as_attachment`). Their text was put back; nothing was sent.
   */
  | { k: 'send_blocked'; reason: SendBlocked };

export const SEND_BLOCKED = ['not_inserted', 'pasted_as_attachment'] as const;
export type SendBlocked = (typeof SEND_BLOCKED)[number];

// ---- background -> content script ------------------------------------------

export interface ContentInit {
  k: 'init';
  instructions: string | null;
  /** chat id -> hash of the instruction block already put into that chat. */
  delivered: Record<string, string>;
  /** The reply the engine still waits for: conversation key (see `chatKey`) and turn. */
  expect: { key: string; turn: number } | null;
  /** Conversation key -> last assistant turn reported to the engine. */
  reported: Record<string, number>;
  /** Conversation key -> highest turn used in it, kept across browser restarts: a new turn is always above it. */
  turns: Record<string, number>;
  /** Whether Galamay is switched on for this page (globally and for its site). */
  active: boolean;
  /** Whether Galamay's own text in the chat is collapsed into a chip. */
  collapse: boolean;
}

export type BgToContent =
  | ContentInit
  | { k: 'instructions'; text: string }
  /** Highest turns used in conversations, for one the page just opened. */
  | { k: 'turns'; turns: Record<string, number> }
  | { k: 'send_text'; rid: string; key: string; text: string }
  | { k: 'stop_reply' }
  | { k: 'chip'; word: ChipWord }
  /** Galamay was switched on or off for this page. */
  | { k: 'active'; on: boolean }
  /** Collapsing Galamay's own text in the chat was turned on or off. */
  | { k: 'collapse'; on: boolean };

// ---- side panel and pairing page -> background ------------------------------

export type PanelToBg =
  | { k: 'subscribe' }
  /** `calls` carry the `preview` of each call preview the panel showed. */
  | { k: 'decision'; task: string; calls: DecidedCall[]; allow: boolean; remember: Remember }
  | { k: 'stop'; task: string }
  | { k: 'undo'; task: string }
  | { k: 'pair'; code: string; req: number }
  | { k: 'unpair' }
  | { k: 'reconnect' }
  | { k: 'dismiss'; id: number }
  /** Switches Galamay on or off: everywhere, or on one site (`provider`). */
  | { k: 'switch'; on: boolean; provider?: string }
  /** Turns collapsing Galamay's own text in the chat on or off. */
  | { k: 'collapse'; on: boolean };

// ---- background -> side panel ------------------------------------------------

export interface ApprovalView {
  /** The calls the app offers: the newest `approval` of the task is the whole offer (section 9, "Approval"). */
  calls: CallPreview[];
  /**
   * call_id -> the answer this panel sent and the app has not settled yet.
   * Never what happened: the app's cards and its next `approval` or
   * `task_state` say that. Taken back when the app refuses the answer.
   */
  sent: Record<string, SentAnswer>;
  /** When the request comes in several messages: how many there are, and which have arrived. */
  parts?: { of: number; got: number[] };
  /**
   * The link session it came in (see `TaskView.session`). Only a request of
   * the current session can be answered; one from before the app reconnected
   * waits until the app sends it again.
   */
  session?: string | null;
}

export type SentAnswer = 'allow' | 'deny';

/**
 * The start of `s`, at most `max` UTF-16 code units long, never ending in
 * the first half of a surrogate pair: when the limit falls inside a pair,
 * the cut is one unit earlier.
 */
export function cutUnits(s: string, max: number): string {
  if (s.length <= max) return s;
  const last = s.charCodeAt(max - 1);
  return s.slice(0, last >= 0xd800 && last <= 0xdbff ? max - 1 : max);
}

/** True while some messages of a request sent in parts have not arrived. */
export function partsMissing(a: ApprovalView): number {
  return a.parts ? a.parts.of - a.parts.got.length : 0;
}

export interface TaskView {
  task: string;
  tab: number;
  state: TaskState | null;
  reason: string | null;
  cards: Card[];
  approval: ApprovalView | null;
  undo: { pending: boolean; restored?: number; failed?: UndoFailure[]; moreFailed?: number } | null;
  /**
   * The app's answer to something the user asked of this task (a decision,
   * stop or undo) when it was not done, in plain words. It belongs to that
   * moment: the app's next `approval` or `task_state` for the task, the
   * user's next request for it, and a new session take it away (one
   * exception: "the request changed" stays next to the new request it
   * explains until the user answers it or the request closes).
   */
  error: string | null;
  /**
   * Paths the app named in this task's requests, newest first: the text the
   * app writes for the task shows exactly these with the system's separators.
   */
  paths?: string[];
  /** The app's error code for `error`, when it came from the app (for example `preview_mismatch`). */
  errorCode?: string | null;
  updatedAt: number;
  /**
   * The link session in which the app last told anything about this task. A
   * session starts with each `welcome`; after a new one, what the panel shows
   * for an open task (its state, a request) is not trusted until the app
   * speaks of the task again in that session.
   */
  session?: string | null;
  /**
   * The app did not confirm this open task after it reconnected: it no
   * longer knows it (it restarted without it, or it is another app).
   */
  gone?: boolean;
  /**
   * A request the panel showed was withdrawn after the app reconnected: the
   * app reports the task no longer waiting (`ended`), named the task but did
   * not send the request again (`closed`), or no longer has the task (`unknown`).
   */
  withdrawn?: Withdrawn | null;
  /** Steps dropped from the start of the list to keep it bounded; the app's History has them all. */
  earlier?: number;
  /** The highest step number among the dropped steps: a late update to one of them is not shown again. */
  earlierStep?: number;
}

export type Withdrawn = 'ended' | 'closed' | 'unknown';

/** Section 3, "After welcome": what the user is told of a task the app did not name. */
export const GONE_WORDS = 'Galamay no longer has this task (it was closed or restarted).';

/** A task the panel shows as going on, or with a request: after a new session it waits for the app to confirm it. */
export function needsConfirming(t: TaskView): boolean {
  return t.approval !== null || t.state === null || t.state === 'running' || t.state === 'waiting_approval' || t.state === 'paused';
}

/**
 * True while what is shown for an open task must not be trusted: no session
 * is open, or the app has not spoken of the task in the current one.
 */
export function unconfirmed(t: TaskView, session: string | null): boolean {
  return t.gone !== true && needsConfirming(t) && (session === null || t.session !== session);
}

/**
 * Something the user should know that is not part of a task: a reply that
 * was too large, a message that could not be passed on. Shown in the panel
 * of its tab (or every panel when `tab` is null) until dismissed.
 */
export type NoticeKind = 'oversize' | 'lost' | 'unreadable' | 'cut' | 'replaced' | 'not_sent';
export interface Notice {
  id: number;
  at: number;
  tab: number | null;
  kind: NoticeKind;
  text: string;
}

export interface TabView {
  tab: number;
  provider: string;
  providerName: string;
  state: AdapterState;
  live: boolean;
  /** What keeps Galamay from working on the page, when anything does. */
  problems: PageProblem[];
}

/**
 * What the user set in the side panel. Kept in `chrome.storage.local`, so it
 * outlives a browser restart.
 */
export interface Settings {
  /** Galamay is switched on in this browser (the default). Off, it leaves every chat page alone. */
  on: boolean;
  /** Providers (ids) on whose sites Galamay is switched off while it is on elsewhere. */
  offSites: string[];
  /** Galamay's own text in the chat (the instruction block, results) is shown as a one-line chip with Show (the default). */
  collapse: boolean;
}

export function defaultSettings(): Settings {
  return { on: true, offSites: [], collapse: true };
}

/** Whether Galamay works on pages of `provider` with these settings. */
export function activeOn(settings: Settings, provider: string): boolean {
  return settings.on && !settings.offSites.includes(provider);
}

export interface Snapshot {
  link: LinkStatus;
  settings: Settings;
  build: 'production' | 'development';
  providers: Array<{ id: string; name: string }>;
  tabs: TabView[];
  tasks: TaskView[];
  /** The last error the app reported that was not tied to a task. */
  lastError: string | null;
  /** Frames from the app that failed validation and were dropped since the worker started. */
  dropped: number;
  /** How the app's system writes paths, from its last `welcome`. */
  pathStyle: PathStyle;
  /** Messages for the app kept until it is connected. */
  waiting: number;
  notices: Notice[];
  /** The current link session (see `TaskView.session`), or null when no session is open. */
  session: string | null;
}

export type BgToPanel =
  | { k: 'snapshot'; snapshot: Snapshot }
  | { k: 'pair_result'; req: number; result: PairResult }
  /** Something asked of the background was not done; `note` when nothing went wrong (it was answered elsewhere already). */
  | { k: 'refused'; what: string; why: string; note?: boolean };

// ---- validators --------------------------------------------------------------

type Obj = Record<string, unknown>;
const isObj = (x: unknown): x is Obj => typeof x === 'object' && x !== null && !Array.isArray(x);
const isStr = (x: unknown, max = MAX_TEXT): x is string => typeof x === 'string' && x.length <= max;
const isChatId = (x: unknown): x is string | null => x === null || (typeof x === 'string' && x.length > 0 && x.length <= 256);
const isTurn = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 1;
const isState = (x: unknown): x is AdapterState => typeof x === 'string' && (ADAPTER_STATES as readonly string[]).includes(x);
const isTask = (x: unknown): x is string => typeof x === 'string' && x.length > 0 && x.length <= 256;
const isCount = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 0;

/** Page problems from a content script: absent is none; anything not on the list makes the message invalid. */
function problemList(x: unknown): PageProblem[] | null {
  if (x === undefined) return [];
  if (!Array.isArray(x) || x.length > PAGE_PROBLEMS.length) return null;
  const out: PageProblem[] = [];
  for (const p of x as unknown[]) {
    if (typeof p !== 'string' || !(PAGE_PROBLEMS as readonly string[]).includes(p)) return null;
    if (!out.includes(p as PageProblem)) out.push(p as PageProblem);
  }
  return out;
}

/** A session token: random, and already in the form of a wire `chat` value. */
export const SESSION_PATTERN = /^[A-Za-z0-9_-]{16,64}$/;

function conv(x: Obj): Conv | null {
  const chatId = x['chatId'];
  const session = x['session'];
  if (!isChatId(chatId) || typeof session !== 'string' || !SESSION_PATTERN.test(session)) return null;
  return { chatId, session };
}

/** Validates a message from a content script. Returns null when it is not acceptable. */
export function parseContentMessage(x: unknown): ContentToBg | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'hello': {
      const c = conv(x);
      const inflight = x['inflight'];
      if (!c || !isState(x['state']) || !Array.isArray(inflight) || inflight.length > 1000) return null;
      if (!inflight.every((key) => isStr(key, MAX_KEY))) return null;
      const lost = x['lost'] === undefined ? 0 : x['lost'];
      if (!isCount(lost)) return null;
      const problems = problemList(x['problems']);
      if (problems === null) return null;
      return { k: 'hello', ...c, state: x['state'], inflight: inflight.slice(), lost, problems };
    }
    case 'state': {
      const c = conv(x);
      const problems = problemList(x['problems']);
      return c && isState(x['state']) && problems !== null ? { k: 'state', ...c, state: x['state'], problems } : null;
    }
    case 'user_message': {
      const c = conv(x);
      return c && isStr(x['text']) && isTurn(x['turn']) ? { k: 'user_message', ...c, text: x['text'], turn: x['turn'] } : null;
    }
    case 'expect': {
      const c = conv(x);
      return c && isTurn(x['turn']) ? { k: 'expect', ...c, turn: x['turn'] } : null;
    }
    case 'assistant_done': {
      const c = conv(x);
      const text = x['text'];
      const chars = x['chars'];
      if (!c || !isTurn(x['turn']) || typeof x['complete'] !== 'boolean' || !isCount(chars)) return null;
      if (x['again'] !== undefined && x['again'] !== true) return null;
      const again = x['again'] === true ? { again: true } : {};
      // Text over the limit is never carried; only its length is.
      if (text === null) return chars > REPLY_MAX_CHARS ? { k: 'assistant_done', ...c, turn: x['turn'], text: null, chars, complete: x['complete'], ...again } : null;
      return isStr(text) ? { k: 'assistant_done', ...c, turn: x['turn'], text, chars: text.length, complete: x['complete'], ...again } : null;
    }
    case 'delivery': {
      if (!isStr(x['rid'], 128) || !isStr(x['key'], MAX_KEY) || typeof x['ok'] !== 'boolean') return null;
      const m: ContentToBg = { k: 'delivery', rid: x['rid'], key: x['key'], ok: x['ok'] };
      if (x['error'] !== undefined) {
        if (!isStr(x['error'], 512)) return null;
        m.error = x['error'];
      }
      return m;
    }
    case 'instructions_delivered':
      return isChatId(x['chatId']) && x['chatId'] !== null && isStr(x['hash'], 64)
        ? { k: 'instructions_delivered', chatId: x['chatId'], hash: x['hash'] }
        : null;
    case 'send_blocked': {
      const reason = x['reason'];
      return typeof reason === 'string' && (SEND_BLOCKED as readonly string[]).includes(reason)
        ? { k: 'send_blocked', reason: reason as SendBlocked }
        : null;
    }
    default:
      return null;
  }
}

/** Validates a message from the side panel or the pairing page. */
export function parsePanelMessage(x: unknown): PanelToBg | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'subscribe':
    case 'unpair':
    case 'reconnect':
      return { k: x['k'] };
    case 'decision': {
      const raw = x['calls'];
      if (!isTask(x['task']) || !Array.isArray(raw) || raw.length === 0 || raw.length > 50) return null;
      const calls: DecidedCall[] = [];
      for (const c of raw as unknown[]) {
        if (!isObj(c)) return null;
        const id = c['call_id'];
        const preview = c['preview'];
        if (typeof id !== 'string' || id.length === 0 || id.length > 4096) return null;
        if (typeof preview !== 'string' || !isB64Value(preview)) return null;
        calls.push({ call_id: id, preview });
      }
      if (new Set(calls.map((c) => c.call_id)).size !== calls.length) return null;
      if (typeof x['allow'] !== 'boolean') return null;
      const remember = x['remember'];
      if (typeof remember !== 'string' || !(REMEMBER as readonly string[]).includes(remember)) return null;
      return { k: 'decision', task: x['task'], calls, allow: x['allow'], remember: remember as Remember };
    }
    case 'dismiss':
      return isCount(x['id']) ? { k: 'dismiss', id: x['id'] } : null;
    case 'switch': {
      if (typeof x['on'] !== 'boolean') return null;
      const provider = x['provider'];
      if (provider === undefined) return { k: 'switch', on: x['on'] };
      return isStr(provider, MAX_PROVIDER) && provider !== '' ? { k: 'switch', on: x['on'], provider } : null;
    }
    case 'collapse':
      return typeof x['on'] === 'boolean' ? { k: 'collapse', on: x['on'] } : null;
    case 'stop':
    case 'undo':
      return isTask(x['task']) ? { k: x['k'], task: x['task'] } : null;
    case 'pair':
      return typeof x['code'] === 'string' && /^\d{6}$/.test(x['code']) && Number.isSafeInteger(x['req'])
        ? { k: 'pair', code: x['code'], req: x['req'] as number }
        : null;
    default:
      return null;
  }
}

/** A map of conversation key -> turn; anything else in it is left out. */
function turnMap(x: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!isObj(x)) return out;
  for (const [key, v] of Object.entries(x)) if (key.length <= 300 && isTurn(v)) out[key] = v;
  return out;
}

/** Validates a message from the background worker, as seen by a content script. */
export function parseBgToContent(x: unknown): BgToContent | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'init': {
      const instructions = x['instructions'];
      if (instructions !== null && !isStr(instructions)) return null;
      const delivered = x['delivered'];
      const reported = x['reported'];
      if (!isObj(delivered) || !isObj(reported)) return null;
      const d: Record<string, string> = {};
      for (const [key, v] of Object.entries(delivered)) if (typeof v === 'string') d[key] = v;
      const r: Record<string, number> = {};
      for (const [key, v] of Object.entries(reported)) if (isTurn(v)) r[key] = v;
      const e = x['expect'];
      const expect = isObj(e) && isStr(e['key'], 300) && isTurn(e['turn']) ? { key: e['key'], turn: e['turn'] } : null;
      // Absent means on: switching off is always said.
      return { k: 'init', instructions, delivered: d, expect, reported: r, turns: turnMap(x['turns']), active: x['active'] !== false, collapse: x['collapse'] !== false };
    }
    case 'turns':
      return { k: 'turns', turns: turnMap(x['turns']) };
    case 'instructions':
      return isStr(x['text']) ? { k: 'instructions', text: x['text'] } : null;
    case 'send_text':
      return isStr(x['rid'], 128) && isStr(x['key'], MAX_KEY) && isStr(x['text'])
        ? { k: 'send_text', rid: x['rid'], key: x['key'], text: x['text'] }
        : null;
    case 'stop_reply':
      return { k: 'stop_reply' };
    case 'chip': {
      const word = x['word'];
      return typeof word === 'string' && (CHIP_WORDS as readonly string[]).includes(word) ? { k: 'chip', word: word as ChipWord } : null;
    }
    case 'active':
      return typeof x['on'] === 'boolean' ? { k: 'active', on: x['on'] } : null;
    case 'collapse':
      return typeof x['on'] === 'boolean' ? { k: 'collapse', on: x['on'] } : null;
    default:
      return null;
  }
}

/**
 * Key used to recognise "the same conversation" in persisted maps: the
 * provider's chat id when the page has one, otherwise the session token
 * (prefixed so the two can never collide).
 */
export function chatKey(c: Conv): string {
  return c.chatId ?? `~${c.session}`;
}

/** A new session token: 22 random characters from A-Z a-z 0-9 _ -. */
export function newSession(): string {
  const bytes = new Uint8Array(22);
  crypto.getRandomValues(bytes);
  const abc = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789_-';
  let s = '';
  for (const b of bytes) s += abc[b & 63] ?? '';
  return s;
}

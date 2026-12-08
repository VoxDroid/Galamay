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
  type AdapterState,
  type CallPreview,
  type Card,
  type Remember,
  type TaskState,
  type UndoFailure,
} from './protocol.ts';
import type { LinkStatus, PairResult } from '../background/link.ts';

export const CONTENT_PORT = 'galamay-content';
export const PANEL_PORT = 'galamay-panel';

/** Every text the extension types into a chat starts with this (protocol section 5). */
export const GALAMAY_MARKER = '[galamay';
export const INSTRUCTIONS_START = '[galamay instructions]';

/** The only words the in-page status chip can show. Nothing else ever reaches the page. */
export const CHIP_WORDS = ['idle', 'working', 'needs approval', 'paused'] as const;
export type ChipWord = (typeof CHIP_WORDS)[number];

/**
 * Send failures where the text was certainly not sent. The engine's single
 * retry of the same `(task, seq)` may type these. Every other result
 * (success, `not_sent`, `page_left_during_send` and anything unknown) is
 * final: a repeat gets the same answer and nothing is typed.
 */
export function notTyped(error: string | undefined): boolean {
  if (error === undefined) return false;
  return (
    error.startsWith('provider_') ||
    error === 'adapter_stopped' ||
    error === 'composer_not_found' ||
    error === 'composer_not_empty' ||
    error === 'composer_changed' ||
    error === 'send_button_unavailable' ||
    error === 'tab_not_available'
  );
}

/** Longest key for one `(task, seq)` send. */
const MAX_KEY = 600;

const MAX_TEXT = 1024 * 1024;

// ---- content script -> background ------------------------------------------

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

export type ContentToBg =
  | ({ k: 'hello'; state: AdapterState; inflight: string[] } & Conv)
  | ({ k: 'state'; state: AdapterState } & Conv)
  | ({ k: 'user_message'; text: string; turn: number } & Conv)
  | ({ k: 'expect'; turn: number } & Conv)
  | ({ k: 'assistant_done'; turn: number; text: string; complete: boolean } & Conv)
  | { k: 'delivery'; rid: string; key: string; ok: boolean; error?: string }
  | { k: 'instructions_delivered'; chatId: string; hash: string };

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
}

export type BgToContent =
  | ContentInit
  | { k: 'instructions'; text: string }
  | { k: 'send_text'; rid: string; key: string; text: string }
  | { k: 'stop_reply' }
  | { k: 'chip'; word: ChipWord };

// ---- side panel and pairing page -> background ------------------------------

export type PanelToBg =
  | { k: 'subscribe' }
  | { k: 'decision'; task: string; call_ids: string[]; allow: boolean; remember: Remember }
  | { k: 'stop'; task: string }
  | { k: 'undo'; task: string }
  | { k: 'pair'; code: string; req: number }
  | { k: 'unpair' }
  | { k: 'reconnect' };

// ---- background -> side panel ------------------------------------------------

export interface ApprovalView {
  calls: CallPreview[];
  /** call_id -> decision already sent. */
  decided: Record<string, 'allowed' | 'denied'>;
}

export interface TaskView {
  task: string;
  tab: number;
  state: TaskState | null;
  reason: string | null;
  cards: Card[];
  approval: ApprovalView | null;
  undo: { pending: boolean; restored?: number; failed?: UndoFailure[] } | null;
  error: string | null;
  updatedAt: number;
}

export interface TabView {
  tab: number;
  provider: string;
  providerName: string;
  state: AdapterState;
  live: boolean;
}

export interface Snapshot {
  link: LinkStatus;
  build: 'production' | 'development';
  providers: Array<{ id: string; name: string }>;
  tabs: TabView[];
  tasks: TaskView[];
  /** The last error the app reported that was not tied to a task. */
  lastError: string | null;
  /** Frames from the app that failed validation and were dropped since the worker started. */
  dropped: number;
}

export type BgToPanel =
  | { k: 'snapshot'; snapshot: Snapshot }
  | { k: 'pair_result'; req: number; result: PairResult }
  | { k: 'refused'; what: string; why: string };

// ---- validators --------------------------------------------------------------

type Obj = Record<string, unknown>;
const isObj = (x: unknown): x is Obj => typeof x === 'object' && x !== null && !Array.isArray(x);
const isStr = (x: unknown, max = MAX_TEXT): x is string => typeof x === 'string' && x.length <= max;
const isChatId = (x: unknown): x is string | null => x === null || (typeof x === 'string' && x.length > 0 && x.length <= 256);
const isTurn = (x: unknown): x is number => typeof x === 'number' && Number.isSafeInteger(x) && x >= 1;
const isState = (x: unknown): x is AdapterState => typeof x === 'string' && (ADAPTER_STATES as readonly string[]).includes(x);
const isTask = (x: unknown): x is string => typeof x === 'string' && x.length > 0 && x.length <= 256;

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
      return { k: 'hello', ...c, state: x['state'], inflight: inflight.slice() };
    }
    case 'state': {
      const c = conv(x);
      return c && isState(x['state']) ? { k: 'state', ...c, state: x['state'] } : null;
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
      return c && isTurn(x['turn']) && isStr(x['text']) && typeof x['complete'] === 'boolean'
        ? { k: 'assistant_done', ...c, turn: x['turn'], text: x['text'], complete: x['complete'] }
        : null;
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
      const ids = x['call_ids'];
      if (!isTask(x['task']) || !Array.isArray(ids) || ids.length === 0 || ids.length > 50) return null;
      if (!ids.every((i) => typeof i === 'string' && i.length > 0 && i.length <= 4096)) return null;
      if (typeof x['allow'] !== 'boolean') return null;
      const remember = x['remember'];
      if (typeof remember !== 'string' || !(REMEMBER as readonly string[]).includes(remember)) return null;
      return { k: 'decision', task: x['task'], call_ids: ids as string[], allow: x['allow'], remember: remember as Remember };
    }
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
      return { k: 'init', instructions, delivered: d, expect, reported: r };
    }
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

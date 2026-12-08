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

export type ContentToBg =
  | { k: 'hello'; chatId: string | null; state: AdapterState; inflight: string[] }
  | { k: 'state'; chatId: string | null; state: AdapterState }
  | { k: 'user_message'; chatId: string | null; text: string; turn: number }
  | { k: 'expect'; chatId: string | null; turn: number }
  | { k: 'assistant_done'; chatId: string | null; turn: number; text: string; complete: boolean }
  | { k: 'delivery'; rid: string; key: string; ok: boolean; error?: string }
  | { k: 'instructions_delivered'; chatId: string; hash: string };

// ---- background -> content script ------------------------------------------

export interface ContentInit {
  k: 'init';
  instructions: string | null;
  /** chat id -> hash of the instruction block already put into that chat. */
  delivered: Record<string, string>;
  expect: { chatId: string | null; turn: number } | null;
  /** chat id ('' for a chat without id) -> last assistant turn reported to the engine. */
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

/** Validates a message from a content script. Returns null when it is not acceptable. */
export function parseContentMessage(x: unknown): ContentToBg | null {
  if (!isObj(x)) return null;
  switch (x['k']) {
    case 'hello': {
      const inflight = x['inflight'];
      if (!isChatId(x['chatId']) || !isState(x['state']) || !Array.isArray(inflight) || inflight.length > 1000) return null;
      if (!inflight.every((key) => isStr(key, MAX_KEY))) return null;
      return { k: 'hello', chatId: x['chatId'], state: x['state'], inflight: inflight.slice() };
    }
    case 'state':
      return isChatId(x['chatId']) && isState(x['state']) ? { k: 'state', chatId: x['chatId'], state: x['state'] } : null;
    case 'user_message':
      return isChatId(x['chatId']) && isStr(x['text']) && isTurn(x['turn'])
        ? { k: 'user_message', chatId: x['chatId'], text: x['text'], turn: x['turn'] }
        : null;
    case 'expect':
      return isChatId(x['chatId']) && isTurn(x['turn']) ? { k: 'expect', chatId: x['chatId'], turn: x['turn'] } : null;
    case 'assistant_done':
      return isChatId(x['chatId']) && isTurn(x['turn']) && isStr(x['text']) && typeof x['complete'] === 'boolean'
        ? { k: 'assistant_done', chatId: x['chatId'], turn: x['turn'], text: x['text'], complete: x['complete'] }
        : null;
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
      const expect = isObj(e) && isChatId(e['chatId']) && isTurn(e['turn']) ? { chatId: e['chatId'], turn: e['turn'] } : null;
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

/** Key used to recognise "the same chat" in persisted maps. */
export function chatKey(chatId: string | null): string {
  return chatId ?? '';
}

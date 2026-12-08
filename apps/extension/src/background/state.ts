/**
 * What the background worker remembers. Kept in `chrome.storage.session`
 * (memory only, cleared when the browser closes, not readable by content
 * scripts) so that a service worker restart mid-task loses nothing.
 */
import type {
  AdapterState,
  ApprovalMsg,
  CardsMsg,
  TaskStateMsg,
  UndoReportMsg,
} from '../shared/protocol.ts';
import { notTyped, type ChipWord, type Conv, type TaskView } from '../shared/internal.ts';
import { CHAT_ID_PATTERN } from '../shared/protocol.ts';
import { hashText } from '../shared/hash.ts';

export interface TabRecord {
  tab: number;
  provider: string;
  state: AdapterState;
  chatId: string | null;
  /** Session token of the conversation the page shows (see `Conv`). */
  session: string;
  /** The wire `chat` value last derived for this tab. */
  chat: string;
  live: boolean;
  instructions: string | null;
  delivered: Record<string, string>;
  expect: { key: string; turn: number } | null;
  reported: Record<string, number>;
}

/**
 * One `send_text`, by `(task, seq)`. `pending` while the tab is typing it;
 * `done` once the result is known. A done record answers every repeat of the
 * same `(task, seq)`, so nothing is typed twice.
 */
export interface SendRecord {
  tab: number;
  status: 'pending' | 'done';
  ok: boolean;
  error?: string;
  at: number;
}

export interface PersistedState {
  tabs: Record<string, TabRecord>;
  tasks: Record<string, TaskView>;
  sendLog: Record<string, SendRecord>;
  /** provider + chat id -> wire `chat` kept for a conversation that started without an id. */
  chatAliases: Record<string, string>;
}

export const LIMITS = Object.freeze({
  tasks: 50,
  cardsPerTask: 2000,
  sendLog: 500,
  chatAliases: 500,
  deliveredPerTab: 200,
});

export function emptyState(): PersistedState {
  return { tabs: {}, tasks: {}, sendLog: {}, chatAliases: {} };
}

/** Key of one send in the log. `seq` is digits, so the first colon ends it. */
export function sendKey(task: string, seq: number): string {
  return `${seq}:${task}`;
}

export { notTyped };

/** Keeps the log bounded: drops the oldest done records. Pending records stay. */
export function pruneSendLog(s: PersistedState): void {
  const entries = Object.entries(s.sendLog);
  if (entries.length <= LIMITS.sendLog) return;
  const done = entries.filter(([, r]) => r.status === 'done').sort((a, b) => a[1].at - b[1].at);
  for (const [k] of done.slice(0, entries.length - LIMITS.sendLog)) delete s.sendLog[k];
}

/** Accepts whatever storage returned and keeps only well-formed parts. */
export function reviveState(raw: unknown): PersistedState {
  const s = emptyState();
  const isObj = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null;
  if (!isObj(raw)) return s;
  const { tabs, tasks, sendLog, chatAliases } = raw;
  if (isObj(tabs)) {
    for (const [k, t] of Object.entries(tabs)) {
      if (isObj(t) && typeof t['tab'] === 'number' && typeof t['provider'] === 'string' && typeof t['chat'] === 'string' && typeof t['session'] === 'string') {
        s.tabs[k] = { ...(t as unknown as TabRecord), live: false };
      }
    }
  }
  if (isObj(tasks)) {
    for (const [k, t] of Object.entries(tasks)) {
      if (isObj(t) && typeof t['task'] === 'string' && Array.isArray(t['cards'])) s.tasks[k] = t as unknown as TaskView;
    }
  }
  if (isObj(sendLog)) {
    for (const [k, r] of Object.entries(sendLog)) {
      if (
        isObj(r) &&
        typeof r['tab'] === 'number' &&
        (r['status'] === 'pending' || r['status'] === 'done') &&
        typeof r['ok'] === 'boolean' &&
        typeof r['at'] === 'number' &&
        (r['error'] === undefined || typeof r['error'] === 'string')
      ) {
        s.sendLog[k] = r as unknown as SendRecord;
      }
    }
  }
  if (isObj(chatAliases)) {
    for (const [k, v] of Object.entries(chatAliases)) if (typeof v === 'string' && CHAT_ID_PATTERN.test(v)) s.chatAliases[k] = v;
  }
  return s;
}

function taskRecord(s: PersistedState, task: string, tab: number, now: number): TaskView {
  let t = s.tasks[task];
  if (!t) {
    t = { task, tab, state: null, reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: now };
    s.tasks[task] = t;
    pruneTasks(s);
  }
  t.tab = tab;
  t.updatedAt = now;
  return t;
}

function pruneTasks(s: PersistedState): void {
  const all = Object.values(s.tasks);
  if (all.length <= LIMITS.tasks) return;
  all.sort((a, b) => a.updatedAt - b.updatedAt);
  for (const t of all.slice(0, all.length - LIMITS.tasks)) delete s.tasks[t.task];
}

export function applyCards(s: PersistedState, m: CardsMsg, now: number): void {
  const t = taskRecord(s, m.task, m.tab, now);
  const index = new Map(t.cards.map((c, i) => [c.id, i]));
  for (const c of m.cards) {
    const i = index.get(c.id);
    if (i !== undefined) t.cards[i] = c;
    else {
      index.set(c.id, t.cards.length);
      t.cards.push(c);
    }
  }
  if (t.cards.length > LIMITS.cardsPerTask) t.cards = t.cards.slice(t.cards.length - LIMITS.cardsPerTask);
}

export function applyApproval(s: PersistedState, m: ApprovalMsg, now: number): void {
  const t = taskRecord(s, m.task, m.tab, now);
  t.approval = { calls: m.calls, decided: {} };
  t.error = null;
}

export function applyTaskState(s: PersistedState, m: TaskStateMsg, now: number): void {
  const t = taskRecord(s, m.task, m.tab, now);
  t.state = m.state;
  t.reason = m.reason ?? null;
  if (m.state !== 'waiting_approval') t.approval = null;
}

export function applyUndoReport(s: PersistedState, m: UndoReportMsg, now: number): void {
  const t = s.tasks[m.task];
  if (!t) return;
  t.undo = { pending: false, restored: m.restored, failed: m.failed };
  t.updatedAt = now;
}

/** Records decisions sent for calls. Returns false if any call is not awaiting a decision. */
export function applyDecision(s: PersistedState, task: string, callIds: string[], allow: boolean): boolean {
  const t = s.tasks[task];
  const a = t?.approval;
  if (!t || !a) return false;
  const known = new Set(a.calls.map((c) => c.call_id));
  if (!callIds.every((id) => known.has(id) && a.decided[id] === undefined)) return false;
  for (const id of callIds) a.decided[id] = allow ? 'allowed' : 'denied';
  return true;
}

/** The one word the in-page chip shows for a tab: from the tab's most recent task. */
export function chipWord(s: PersistedState, tab: number): ChipWord {
  let latest: TaskView | null = null;
  for (const t of Object.values(s.tasks)) {
    if (t.tab === tab && (latest === null || t.updatedAt >= latest.updatedAt)) latest = t;
  }
  switch (latest?.state) {
    case 'running':
      return 'working';
    case 'waiting_approval':
      return 'needs approval';
    case 'paused':
      return 'paused';
    default:
      return 'idle';
  }
}

export function recordDelivered(t: TabRecord, chatId: string, hash: string): void {
  t.delivered[chatId] = hash;
  const keys = Object.keys(t.delivered);
  if (keys.length > LIMITS.deliveredPerTab) {
    for (const k of keys.slice(0, keys.length - LIMITS.deliveredPerTab)) delete t.delivered[k];
  }
}

/**
 * The wire `chat` for a conversation with a provider chat id: a hash of the
 * provider and the id, in the allowed characters. The page address itself
 * never leaves the browser.
 */
export function chatFromId(provider: string, chatId: string): string {
  const input = `${provider}\u0000${chatId}`;
  return `c${hashText(input, 1)}_${hashText(input, 2)}`;
}

/**
 * Derives the wire `chat` for a conversation seen in tab `t`, before `t` is
 * updated. A page without a chat id uses its session token. A chat id keeps
 * the value of the conversation it was born in (a new chat gets its id after
 * the first message), so a reload of that conversation keeps it too.
 */
export function wireChat(s: PersistedState, t: TabRecord | undefined, provider: string, c: Conv): string {
  if (c.chatId === null) return c.session;
  const k = `${provider}\u0000${c.chatId}`;
  const alias = s.chatAliases[k];
  if (alias !== undefined) return alias;
  if (t && t.provider === provider && t.chatId === null && t.session === c.session && t.chat === c.session) {
    s.chatAliases[k] = c.session;
    const keys = Object.keys(s.chatAliases);
    for (const old of keys.slice(0, Math.max(0, keys.length - LIMITS.chatAliases))) delete s.chatAliases[old];
    return c.session;
  }
  return chatFromId(provider, c.chatId);
}
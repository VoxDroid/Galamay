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
import type { TaskView } from '../shared/internal.ts';

export interface TabRecord {
  tab: number;
  provider: string;
  state: AdapterState;
  chatId: string | null;
  live: boolean;
  instructions: string | null;
  delivered: Record<string, string>;
  expect: { chatId: string | null; turn: number } | null;
  reported: Record<string, number>;
}

export interface Unreported {
  ok: boolean;
  error?: string;
  at: number;
}

export interface PersistedState {
  tabs: Record<string, TabRecord>;
  tasks: Record<string, TaskView>;
  unreported: Record<string, Unreported>;
}

export const LIMITS = Object.freeze({
  tasks: 50,
  cardsPerTask: 2000,
  unreportedMs: 2 * 60_000,
  deliveredPerTab: 200,
});

export function emptyState(): PersistedState {
  return { tabs: {}, tasks: {}, unreported: {} };
}

/** Accepts whatever storage returned and keeps only well-formed parts. */
export function reviveState(raw: unknown): PersistedState {
  const s = emptyState();
  const isObj = (x: unknown): x is Record<string, unknown> => typeof x === 'object' && x !== null;
  if (!isObj(raw)) return s;
  const { tabs, tasks, unreported } = raw;
  if (isObj(tabs)) {
    for (const [k, t] of Object.entries(tabs)) {
      if (isObj(t) && typeof t['tab'] === 'number' && typeof t['provider'] === 'string') {
        s.tabs[k] = { ...(t as unknown as TabRecord), live: false };
      }
    }
  }
  if (isObj(tasks)) {
    for (const [k, t] of Object.entries(tasks)) {
      if (isObj(t) && typeof t['task'] === 'string' && Array.isArray(t['cards'])) s.tasks[k] = t as unknown as TaskView;
    }
  }
  if (isObj(unreported)) {
    for (const [k, u] of Object.entries(unreported)) {
      if (isObj(u) && typeof u['ok'] === 'boolean' && typeof u['at'] === 'number') s.unreported[k] = u as unknown as Unreported;
    }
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

export function dropExpiredUnreported(s: PersistedState, now: number): void {
  for (const [k, u] of Object.entries(s.unreported)) {
    if (now - u.at > LIMITS.unreportedMs) delete s.unreported[k];
  }
}

export function recordDelivered(t: TabRecord, chatId: string, hash: string): void {
  t.delivered[chatId] = hash;
  const keys = Object.keys(t.delivered);
  if (keys.length > LIMITS.deliveredPerTab) {
    for (const k of keys.slice(0, keys.length - LIMITS.deliveredPerTab)) delete t.delivered[k];
  }
}

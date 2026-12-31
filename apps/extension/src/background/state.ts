/**
 * What the background worker remembers. Most of it is kept in
 * `chrome.storage.session` (memory only, cleared when the browser closes or
 * the extension is reloaded or updated, not readable by content scripts) so
 * that a service worker restart mid-task loses nothing.
 *
 * What keeps a text from being typed twice and a conversation from changing
 * its name must outlive all of that: the send records, the chat aliases and
 * the turns used per chat are kept in `chrome.storage.local` as well (see
 * `durablePart`). They hold hashes and numbers, never the texts typed or the
 * chat addresses. The user's settings from the side panel (how Galamay works:
 * in every chat, only in chats the user chooses, or off; the sites it is off
 * on; collapsing) are kept there too. The chats the user chose are kept for
 * the browser session only, with the rest of the session part.
 */
import { en, trMark } from '../generated/i18n/tr.ts';
import { pacingMs } from './pacing.ts';
import type {
  AdapterState,
  ApprovalMsg,
  CallPreview,
  Card,
  DecidedCall,
  Outgoing,
  PathStyle,
  ChatLimits,
  ProcessEntry,
  Remember,
  SiteMode,
  CardsMsg,
  TaskStateMsg,
  UndoReportMsg,
} from '../shared/protocol.ts';
import {
  EARLIER_TASKS_SHOWN,
  MAX_CHOSEN,
  MODES,
  defaultSettings,
  newerFirst,
  modeOn,
  needsConfirming,
  taskActive,
  todoCount,
  type TodoCount,
  notTyped,
  unconfirmed,
  undoableChanges,
  type ApprovalView,
  type ChipWord,
  type SentAnswer,
  type Conv,
  type Notice,
  type NoticeKind,
  type PageNote,
  type PageProblem,
  type Settings,
  type TaskView,
} from '../shared/internal.ts';
import { CHAT_ID_PATTERN, EXCHANGE_TYPES, PATH_STYLES } from '../shared/protocol.ts';
import { hashText } from '../shared/hash.ts';
import { cleanModelName } from '../shared/model-name.ts';
import { deriveActivity, type Activity } from '../shared/activity.ts';

export interface TabRecord {
  tab: number;
  provider: string;
  state: AdapterState;
  /** What keeps Galamay from working on the page, as the page last said. */
  problems?: PageProblem[];
  /** What the user should know about the page, as the page last said. */
  notes?: PageNote[];
  /** The page's last probe said it does not look the way the site's adapter expects (see src/shared/probe.ts). */
  probeFailed?: boolean;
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
  /** The conversation (`chat`) where the user pressed Stop in the side panel and has not written since: its replies are not passed on. */
  stopped?: string;
  /** Galamay is used in the conversation the page shows (the page says so; see `Mode`). */
  inUse?: boolean;
  /** The conversation's title as the page last said; told to the app only while Galamay is used here. */
  title?: string;
  /** The tab is in the background, as the page last said. */
  hidden?: boolean;
  /** The site's mode (Gemini: Chat or Task), as the page last said; absent for a site without modes. */
  mode?: SiteMode;
  /** The chosen model's name as the page last showed it; absent where the adapter reads none. */
  model?: string;
  /** The app's newest `processes` for a chat this tab showed, with when it came. */
  processes?: { chat: string; list: ProcessEntry[]; at: number };
  /** What the app said the user lets a chat this tab showed do. */
  limits?: ChatLimits & { chat: string };
  /** The task that had already ended when the user last wrote in this tab: the chip says no more about how it ended. */
  endSeen?: string;
  /** Why a program of this tab was not stopped from here. */
  processNote?: { chat: string; process: string; text: string };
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
  /** `chatFromId(provider, chat id)` -> wire `chat` kept for a conversation that started without an id. */
  chatAliases: Record<string, string>;
  /** Wire `chat` -> highest turn used in it. */
  turns: Record<string, number>;
  /** From the engine's last `welcome`; for display only. */
  pathStyle: PathStyle;
  /** Messages for the engine kept until the next session, so a worker restart does not lose them. */
  outbox: Outgoing[];
  notices: Notice[];
  nextNotice: number;
  /** What the user set in the side panel; kept in the durable part. */
  settings: Settings;
  /**
   * Provider -> ids of its chats the user chose for Galamay ("Use Galamay in
   * this chat"), oldest first, at most `MAX_CHOSEN` in all. Session part
   * only: after the browser closes no chat is chosen.
   */
  chosen: Record<string, string[]>;
}

export const LIMITS = Object.freeze({
  tasks: 50,
  /**
   * Steps kept per task, the newest: what the panel shows and what is
   * stored. Older ones are dropped with a count; the app's History has them.
   */
  cardsPerTask: 200,
  /**
   * All tasks' steps together, in characters of their JSON: the stored state
   * stays far below the 10 MB of `chrome.storage.session` however long the
   * steps are. The tasks touched longest ago lose steps first.
   */
  cardChars: 1_500_000,
  sendLog: 500,
  chatAliases: 500,
  turns: 500,
  deliveredPerTab: 200,
  notices: 20,
  pathsPerTask: 200,
});

export function emptyState(): PersistedState {
  return {
    tabs: {},
    tasks: {},
    sendLog: {},
    chatAliases: {},
    turns: {},
    pathStyle: 'posix',
    outbox: [],
    notices: [],
    nextNotice: 1,
    settings: defaultSettings(),
    chosen: {},
  };
}

/**
 * Key of one send in the log: a hash of `(task, seq)` (106 bits), so the
 * stored log holds no task ids. `seq` is digits, so the first colon ends it.
 */
export function sendKey(task: string, seq: number): string {
  const raw = `${seq}:${task}`;
  return `s${hashText(raw, 1)}_${hashText(raw, 2)}`;
}

/** What is kept in `chrome.storage.local`: bounded, hashes and numbers only. */
export interface DurableState {
  v: 1;
  sendLog: Record<string, SendRecord>;
  chatAliases: Record<string, string>;
  turns: Record<string, number>;
  /** Added later: absent in what older versions stored, which means the defaults. */
  settings?: Settings;
}

export function durablePart(s: PersistedState): DurableState {
  return { v: 1, sendLog: s.sendLog, chatAliases: s.chatAliases, turns: s.turns, settings: s.settings };
}

type SessionPart = Omit<PersistedState, 'sendLog' | 'chatAliases' | 'turns' | 'settings'>;

/** Everything else, for `chrome.storage.session`. */
export function sessionPart(s: PersistedState): SessionPart {
  const rest: Partial<PersistedState> = { ...s };
  delete rest.sendLog;
  delete rest.chatAliases;
  delete rest.turns;
  delete rest.settings;
  return rest as SessionPart;
}

/**
 * Settings as stored, keeping only well-formed parts; anything else is the
 * default. What the version with an on/off switch stored keeps its meaning:
 * on is "Every chat", off is off. Nothing stored means the default, "Every
 * chat".
 */
export function reviveSettings(raw: unknown): Settings {
  const s = defaultSettings();
  if (typeof raw !== 'object' || raw === null) return s;
  const { mode, on, offSites, collapse, skipCard, pacing } = raw as Record<string, unknown>;
  if (typeof mode === 'string' && (MODES as readonly string[]).includes(mode)) s.mode = mode as Settings['mode'];
  else if (typeof on === 'boolean') s.mode = on ? 'every' : 'off';
  if (typeof collapse === 'boolean') s.collapse = collapse;
  if (typeof skipCard === 'boolean') s.skipCard = skipCard;
  if (Array.isArray(offSites)) {
    s.offSites = [...new Set(offSites.filter((p): p is string => typeof p === 'string' && p !== '' && p.length <= 64))].slice(0, 64);
  }
  if (typeof pacing === 'object' && pacing !== null) {
    for (const [p, ms] of Object.entries(pacing).slice(0, 64)) if (p !== '' && p.length <= 64 && typeof ms === 'number') s.pacing[p] = pacingMs(ms);
  }
  return s;
}

/** Puts what `chrome.storage.local` returned into `s`, keeping only well-formed parts. Returns false when there was none. */
export function reviveDurable(s: PersistedState, raw: unknown): boolean {
  if (typeof raw !== 'object' || raw === null || (raw as { v?: unknown }).v !== 1) return false;
  const d = reviveState(raw);
  s.sendLog = d.sendLog;
  s.chatAliases = d.chatAliases;
  s.turns = d.turns;
  s.settings = reviveSettings((raw as { settings?: unknown }).settings);
  pruneSendLog(s);
  return true;
}

/**
 * The browser (or the extension) started again: no page from before is
 * typing anything. A send still pending may or may not have gone out; it is
 * settled as such, final, and never typed again. Returns whether any was.
 */
export function settleAfterRestart(s: PersistedState, now: number): boolean {
  let any = false;
  for (const r of Object.values(s.sendLog)) {
    if (r.status !== 'pending') continue;
    r.status = 'done';
    r.ok = false;
    r.error = 'page_left_during_send';
    r.at = now;
    any = true;
  }
  return any;
}

/**
 * The `decision` messages one answer of the user goes out as. Only a call
 * of risk `write` can be allowed for the rest of the task (docs/protocol.md
 * section 7 item 7): an allow with remember "task" over calls of other risks
 * goes as two messages, the `write` calls with "task" and the others with
 * "once". A deny remembers nothing and goes as "once".
 */
export function decisionParts(
  calls: readonly DecidedCall[],
  shown: readonly CallPreview[],
  allow: boolean,
  remember: Remember,
): Array<{ calls: DecidedCall[]; remember: Remember }> {
  if (!allow || remember === 'once') return [{ calls: calls.slice(), remember: 'once' }];
  // A folder move (a move whose preview lists the folder's contents) is never remembered: it gets bad_message.
  const writes = (c: DecidedCall): boolean => {
    const s = shown.find((x) => x.call_id === c.call_id);
    return s !== undefined && s.risk === 'write' && !(s.contents !== undefined && s.effects.some((e) => e.op === 'move'));
  };
  const task = calls.filter(writes);
  const once = calls.filter((c) => !writes(c));
  const parts: Array<{ calls: DecidedCall[]; remember: Remember }> = [];
  if (task.length > 0) parts.push({ calls: task, remember: 'task' });
  if (once.length > 0) parts.push({ calls: once, remember: 'once' });
  return parts;
}

/** Records that `turn` was used in `chat`. Returns whether that is news. */
export function noteTurn(s: PersistedState, chat: string, turn: number): boolean {
  if ((s.turns[chat] ?? 0) >= turn) return false;
  delete s.turns[chat]; // the newest go last; the oldest are dropped first
  s.turns[chat] = turn;
  const keys = Object.keys(s.turns);
  for (const old of keys.slice(0, Math.max(0, keys.length - LIMITS.turns))) delete s.turns[old];
  return true;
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
  const { tabs, tasks, sendLog, chatAliases, turns, pathStyle, outbox, notices, nextNotice } = raw;
  if (isObj(tabs)) {
    for (const [k, t] of Object.entries(tabs)) {
      if (isObj(t) && typeof t['tab'] === 'number' && typeof t['provider'] === 'string' && typeof t['chat'] === 'string' && typeof t['session'] === 'string') {
        const v = t as unknown as TabRecord;
        s.tabs[k] = { ...v, live: false, delivered: isObj(t['delivered']) ? v.delivered : {}, reported: isObj(t['reported']) ? v.reported : {} };
      }
    }
  }
  if (isObj(tasks)) {
    for (const [k, t] of Object.entries(tasks)) {
      if (isObj(t) && typeof t['task'] === 'string' && Array.isArray(t['cards'])) {
        const v = t as unknown as TaskView;
        v.cards = v.cards.filter((c: unknown) => isObj(c) && typeof c['id'] === 'string');
        // A request without its calls asks nothing.
        if (isObj(v.approval) && !Array.isArray(v.approval.calls)) v.approval = null;
        // A request stored without its sent answers has none.
        if (isObj(v.approval) && !isObj(v.approval.sent)) v.approval.sent = {};
        if (v.todo !== undefined && !(Array.isArray(v.todo) && v.todo.every((i: unknown) => isObj(i) && typeof i['text'] === 'string' && typeof i['status'] === 'string'))) delete v.todo;
        s.tasks[k] = v;
      }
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
  if (isObj(turns)) {
    for (const [k, v] of Object.entries(turns)) if (CHAT_ID_PATTERN.test(k) && typeof v === 'number' && Number.isSafeInteger(v) && v >= 1) s.turns[k] = v;
  }
  if (typeof pathStyle === 'string' && (PATH_STYLES as readonly string[]).includes(pathStyle)) s.pathStyle = pathStyle as PathStyle;
  if (Array.isArray(outbox)) {
    for (const m of outbox as unknown[]) {
      if (isObj(m) && typeof m['type'] === 'string' && !EXCHANGE_TYPES.includes(m['type'])) s.outbox.push(m as unknown as Outgoing);
    }
  }
  if (Array.isArray(notices)) {
    for (const n of notices as unknown[]) {
      if (isObj(n) && typeof n['id'] === 'number' && typeof n['text'] === 'string' && typeof n['kind'] === 'string') s.notices.push(n as unknown as Notice);
    }
  }
  if (typeof nextNotice === 'number' && Number.isSafeInteger(nextNotice)) s.nextNotice = nextNotice;
  if (isObj(raw['chosen'])) {
    for (const [provider, ids] of Object.entries(raw['chosen'])) {
      if (provider.length > 0 && provider.length <= 64 && Array.isArray(ids)) {
        const ok = (ids as unknown[]).filter((c): c is string => typeof c === 'string' && c.length > 0 && c.length <= 256);
        if (ok.length > 0) s.chosen[provider] = [...new Set(ok)];
      }
    }
    boundChosen(s);
  }
  return s;
}

/** Keeps (`on`) or drops the chat `chatId` of `provider` as one the user chose for Galamay. Returns whether anything changed. */
export function setChosen(s: PersistedState, provider: string, chatId: string, on: boolean): boolean {
  const ids = s.chosen[provider] ?? [];
  const had = ids.includes(chatId);
  if (had === on) return false;
  const next = on ? [...ids, chatId] : ids.filter((c) => c !== chatId);
  if (next.length > 0) s.chosen[provider] = next;
  else delete s.chosen[provider];
  boundChosen(s);
  return true;
}

/** At most `MAX_CHOSEN` chosen chats in all: the sites with the most lose their oldest first. */
function boundChosen(s: PersistedState): void {
  for (;;) {
    const lists = Object.entries(s.chosen);
    if (lists.reduce((n, [, ids]) => n + ids.length, 0) <= MAX_CHOSEN) return;
    const [provider, ids] = lists.reduce((a, b) => (b[1].length > a[1].length ? b : a));
    if (ids.length <= 1) delete s.chosen[provider];
    else s.chosen[provider] = ids.slice(1);
  }
}

/** Records something the user should know. The oldest notices go first. */
export function addNotice(s: PersistedState, tab: number | null, kind: NoticeKind, text: string, now: number): Notice {
  const n: Notice = { id: s.nextNotice++, at: now, tab, kind, text };
  s.notices.push(n);
  if (s.notices.length > LIMITS.notices) s.notices.splice(0, s.notices.length - LIMITS.notices);
  return n;
}

/**
 * The page of `t` shows the model `raw` (`''`: none, which keeps the last).
 * A change from another name while a task of the tab runs is said in the side
 * panel; the first name is no change, and the content script holds back the
 * names of a page still loading (src/content/model.ts).
 */
export function noteModel(s: PersistedState, t: TabRecord, raw: string, now: number): void {
  const name = cleanModelName(raw);
  const was = t.model;
  if (name === '' || name === was) return;
  t.model = name;
  if (was === undefined) return;
  const running = Object.values(s.tasks).some((x) => x.tab === t.tab && x.gone !== true && (x.state === 'running' || x.state === 'waiting_approval'));
  if (running) addNotice(s, t.tab, 'model', en(trMark('The model changed from {was} to {name}.'), { was, name }), now);
}

/**
 * The task a message from the app is about, created if new. The app spoke of
 * it in `session`, so what it says now is confirmed for this session.
 */
function taskRecord(s: PersistedState, task: string, tab: number, now: number, session: string | null): TaskView {
  let t = s.tasks[task];
  if (!t) {
    const chat = s.tabs[String(tab)]?.chat;
    t = { task, tab, ...(chat === undefined ? {} : { chat }), state: null, reason: null, cards: [], approval: null, undo: null, error: null, errorCode: null, updatedAt: now, startedAt: now };
    s.tasks[task] = t;
    pruneTasks(s);
  }
  t.tab = tab;
  t.updatedAt = now;
  t.session = session;
  t.gone = false;
  return t;
}

export { needsConfirming, unconfirmed };

/** Only a request the app sent in the current session can be answered. */
export function canDecide(t: TaskView, session: string | null): boolean {
  return session !== null && t.approval !== null && t.approval.session === session && t.session === session && !t.gone;
}

/**
 * `synced` (section 3, "After welcome"): the app has named every task it
 * knows in `session`. An open task it did not name is one it no longer has:
 * its request is withdrawn and the task is shown as ended. A named task whose
 * request the app did not send again has that request closed. An ended task
 * that was not named stays as it is: it ended, and the app's History keeps
 * it. Returns whether anything changed.
 */
export function settleUnconfirmed(s: PersistedState, session: string): boolean {
  let changedAny = false;
  for (const t of Object.values(s.tasks)) {
    if (t.gone) continue;
    if (t.session === session) {
      if (t.approval && t.approval.session !== session) {
        t.approval = null;
        t.withdrawn = 'closed';
        changedAny = true;
      }
      continue;
    }
    if (!needsConfirming(t)) continue;
    t.gone = true;
    if (t.approval) {
      t.approval = null;
      t.withdrawn = 'unknown';
    }
    changedAny = true;
  }
  return changedAny;
}

/** The step number in a card id `<task>:<step>:<call id>` (section 3), or null. */
function stepOf(task: string, id: string): number | null {
  if (!id.startsWith(`${task}:`)) return null;
  const m = /^(\d{1,9}):/.exec(id.slice(task.length + 1));
  return m ? Number(m[1]) : null;
}

/** Drops the oldest `n` steps of a task, counting them. */
function dropEarlier(t: TaskView, n: number): void {
  const gone = t.cards.splice(0, n);
  t.earlier = (t.earlier ?? 0) + gone.length;
  for (const c of gone) {
    const step = stepOf(t.task, c.id);
    if (step !== null) t.earlierStep = Math.max(t.earlierStep ?? 0, step);
  }
}

/** A card of a step already dropped: a late update to it is left to the app's History. */
function isEarlier(t: TaskView, id: string): boolean {
  const step = stepOf(t.task, id);
  return step !== null && t.earlierStep !== undefined && step <= t.earlierStep;
}

const cardSizes = new WeakMap<Card, number>();
function cardSize(c: Card): number {
  let n = cardSizes.get(c);
  if (n === undefined) {
    n = JSON.stringify(c).length;
    cardSizes.set(c, n);
  }
  return n;
}

/** Keeps all tasks' steps within `LIMITS.cardChars`: the tasks touched longest ago lose their oldest steps first. */
function boundCardChars(s: PersistedState): void {
  const tasks = Object.values(s.tasks);
  let total = 0;
  for (const t of tasks) for (const c of t.cards) total += cardSize(c);
  if (total <= LIMITS.cardChars) return;
  tasks.sort((a, b) => a.updatedAt - b.updatedAt);
  for (const t of tasks) {
    let n = 0;
    while (total > LIMITS.cardChars && n < t.cards.length) total -= cardSize(t.cards[n++] as Card);
    if (n > 0) dropEarlier(t, n);
    if (total <= LIMITS.cardChars) return;
  }
}

function pruneTasks(s: PersistedState): void {
  const all = Object.values(s.tasks);
  if (all.length <= LIMITS.tasks) return;
  all.sort((a, b) => a.updatedAt - b.updatedAt);
  for (const t of all.slice(0, all.length - LIMITS.tasks)) delete s.tasks[t.task];
}

export function applyCards(s: PersistedState, m: CardsMsg, now: number, session: string | null = null): void {
  const t = taskRecord(s, m.task, m.tab, now, session);
  // The card of each offered call while it waits: a call id repeats in later steps, the card id does not.
  const waiting = new Set(t.cards.filter((c) => c.status === 'needs_approval').map((c) => c.id));
  const index = new Map(t.cards.map((c, i) => [c.id, i]));
  for (const c of m.cards) {
    const i = index.get(c.id);
    if (i !== undefined) t.cards[i] = c;
    else if (!isEarlier(t, c.id)) {
      index.set(c.id, t.cards.length);
      t.cards.push(c);
    }
  }
  if (t.cards.length > LIMITS.cardsPerTask) dropEarlier(t, t.cards.length - LIMITS.cardsPerTask);
  boundCardChars(s);
  // A call whose card no longer needs approval was decided (by the user, in the app or by the
  // approval mode raised meanwhile): it is no longer offered, so it shows no buttons while the
  // app's next request or task state is on its way (section 7, "Approval modes").
  const decided = new Set(m.cards.filter((c) => c.status !== 'needs_approval' && waiting.has(c.id)).map((c) => c.call_id));
  if (t.approval && decided.size > 0) {
    const a = t.approval;
    const left = a.calls.filter((c) => !decided.has(c.call_id));
    if (left.length !== a.calls.length) {
      for (const id of decided) delete a.sent[id];
      if (left.length === 0 && !a.parts) t.approval = null;
      else a.calls = left;
    }
  }
  // The paths the cards name, for the task's own notes (its reason, an error, an undo report).
  const named = m.cards.flatMap((c) => c.paths ?? []);
  if (named.length > 0) t.paths = [...new Set([...named, ...(t.paths ?? [])])].slice(0, LIMITS.pathsPerTask);
}

export function applyApproval(s: PersistedState, m: ApprovalMsg, now: number, session: string | null = null): void {
  const t = taskRecord(s, m.task, m.tab, now, session);
  const named = m.calls.flatMap((c) => c.effects.flatMap((e) => ('from' in e ? [e.from, e.to] : [e.path])));
  t.paths = [...new Set([...named, ...(t.paths ?? [])])].slice(0, LIMITS.pathsPerTask);
  t.withdrawn = null;
  const part = m.part ?? 1;
  const old = t.approval;
  if (part === 1 || !old || old.parts?.of !== m.parts || old.session !== session) {
    // A whole request, or its first part: it is the whole offer and replaces
    // what was shown, so a call it leaves out (decided in the app, or by an
    // answer from here) is no longer offered. A later part that belongs to
    // nothing shown (its first part was lost) is shown on its own, and the
    // panel says that parts are missing. A part never joins a request from an
    // earlier session: the app sends all parts again.
    t.approval = { calls: m.calls, sent: keptSent(old, m.calls, session), session };
    if (m.parts !== undefined) t.approval.parts = { of: m.parts, got: [part] };
  } else {
    // A later part adds its calls. A call sent again replaces its older copy.
    const ids = new Set(m.calls.map((c) => c.call_id));
    const sent = keptSent(old, m.calls, session);
    old.calls = [...old.calls.filter((c) => !ids.has(c.call_id)), ...m.calls];
    for (const id of ids) {
      const s = sent[id];
      if (s === undefined) delete old.sent[id];
      else old.sent[id] = s;
    }
    if (old.parts && !old.parts.got.includes(part)) old.parts.got.push(part);
  }
  // "The request changed" stays next to the new request it explains, until the user answers.
  if (t.errorCode !== 'preview_mismatch') clearTaskError(t);
}

/**
 * The answers sent from this panel that still stand for `calls`: the app has
 * not settled them yet, so they are not offered again. Only on the same
 * session, and only for a call offered with the same preview: an answer goes
 * with the preview the user saw, never with a newer one.
 */
function keptSent(old: ApprovalView | null, calls: CallPreview[], session: string | null): Record<string, SentAnswer> {
  const kept: Record<string, SentAnswer> = {};
  if (!old || old.session !== session) return kept;
  for (const c of calls) {
    const s = old.sent[c.call_id];
    if (s !== undefined && old.calls.some((x) => x.call_id === c.call_id && x.preview === c.preview)) kept[c.call_id] = s;
  }
  return kept;
}

/** Takes away the app's last answer about the task, which belonged to that moment. */
export function clearTaskError(t: TaskView): void {
  t.error = null;
  t.errorCode = null;
}

/**
 * The app refused an answer sent from this panel: it decided nothing of it
 * (section 3, `decision`). Each of its calls still offered with the preview
 * that was answered can be answered again.
 */
export function takeBackSent(t: TaskView, calls: readonly DecidedCall[]): void {
  const a = t.approval;
  if (!a) return;
  for (const c of calls) {
    if (a.calls.some((x) => x.call_id === c.call_id && x.preview === c.preview)) delete a.sent[c.call_id];
  }
}

export function applyTaskState(s: PersistedState, m: TaskStateMsg, now: number, session: string | null = null): void {
  const t = taskRecord(s, m.task, m.tab, now, session);
  t.state = m.state;
  t.reason = m.reason ?? null;
  if (m.activity !== undefined) t.activity = m.activity;
  else delete t.activity;
  // Sent only when there is something new: a state without it keeps the list.
  if (m.todo !== undefined) {
    if (m.todo.items.length > 0) t.todo = m.todo.items;
    else delete t.todo;
  }
  if (taskActive(t)) delete t.endedAt;
  else t.endedAt ??= now;
  // The task moved on (or the app restated it after reconnecting): the app's last answer
  // about it is over. "The request changed" stays only while its request is still open.
  if (!(m.state === 'waiting_approval' && t.errorCode === 'preview_mismatch')) clearTaskError(t);
  if (m.state !== 'waiting_approval') {
    // A request from before the app reconnected that the app now reports as
    // not waiting: it is withdrawn, and the panel says so.
    if (t.approval && t.approval.session !== session) t.withdrawn = 'ended';
    t.approval = null;
  }
}

export function applyUndoReport(s: PersistedState, m: UndoReportMsg, now: number): void {
  const t = s.tasks[m.task];
  if (!t) return;
  t.undo = { pending: false, restored: m.restored, failed: m.failed };
  if (m.more_failed !== undefined) t.undo.moreFailed = m.more_failed;
  t.updatedAt = now;
}

/**
 * Records answers sent for calls, as sent and not yet settled: the panel
 * never shows a call as decided on its own word. Returns false if any call
 * is not offered or already has an answer on its way, or the request is not
 * one of `session`.
 */
export function markSent(s: PersistedState, task: string, callIds: string[], allow: boolean, session: string | null = null): boolean {
  const t = s.tasks[task];
  const a = t?.approval;
  if (!t || !a || !canDecide(t, session)) return false;
  const known = new Set(a.calls.map((c) => c.call_id));
  if (!callIds.every((id) => known.has(id) && a.sent[id] === undefined)) return false;
  for (const id of callIds) a.sent[id] = allow ? 'allow' : 'deny';
  return true;
}

/**
 * How many changes wait for the user's answer, over every tab: the offered
 * calls of tasks the app has confirmed in this session that this panel has
 * not answered yet. The toolbar badge shows it.
 */
export function waitingAnswers(s: PersistedState, session: string | null): number {
  let n = 0;
  for (const t of Object.values(s.tasks)) {
    if (t.gone === true || !t.approval || unconfirmed(t, session)) continue;
    n += t.approval.calls.filter((c) => t.approval?.sent[c.call_id] === undefined).length;
  }
  return n;
}

/**
 * What goes to the panels of each tab: its latest task whole, and its
 * earlier tasks (at most `EARLIER_TASKS_SHOWN`, newest first) without their
 * steps, request or paths, only with how many changes can be undone. So a
 * panel's share of a long task is the latest task's, however many tasks the
 * tab had.
 */
export function panelTasks(tasks: Record<string, TaskView>): TaskView[] {
  const byTab = new Map<number, TaskView[]>();
  for (const t of Object.values(tasks)) {
    const list = byTab.get(t.tab) ?? [];
    list.push(t);
    byTab.set(t.tab, list);
  }
  const out: TaskView[] = [];
  for (const list of byTab.values()) {
    list.sort(newerFirst);
    // The latest goes whole, the ones before it without their steps.
    for (const [i, t] of list.slice(0, 1 + EARLIER_TASKS_SHOWN).entries()) {
      if (i === 0) out.push(t);
      else {
        const earlier: TaskView = { ...t, cards: [], approval: null, paths: [], undoable: undoableChanges(t) };
        delete earlier.todo;
        out.push(earlier);
      }
    }
  }
  return out;
}

/** The toolbar badge's text for that number: empty (no badge) when none waits. */
export function badgeText(n: number): string {
  return n <= 0 ? '' : n > 99 ? '99+' : String(n);
}

/** The tab's newest task, unless it is gone or not confirmed by the app in this session. */
export function latestTask(s: PersistedState, tab: number, session: string | null = null): TaskView | null {
  const latest = Object.values(s.tasks).filter((t) => t.tab === tab).sort(newerFirst)[0] ?? null;
  return !latest || latest.gone || unconfirmed(latest, session) ? null : latest;
}

/**
 * What Galamay is doing for the tab's chat now (see activity.ts). `typing`
 * and `held`: Galamay is typing a message there, or holding one until the
 * chat is free. `runningSince` keeps when each running card was first seen
 * (`task/card` -> ms since 1970); entries of cards no longer running go.
 */
export function tabActivity(
  s: PersistedState,
  tab: number,
  session: string | null,
  now: { typing: boolean; held: boolean; at: number; resend?: { at: number; attempt: number; of: number } | undefined },
  runningSince: Map<string, number>,
): Activity | null {
  const t = latestTask(s, tab, session);
  if (t === null) return null;
  const since = new Map<string, number>();
  for (const c of t.cards) {
    const key = `${t.task}/${c.id}`;
    if (c.status !== 'running') {
      runningSince.delete(key);
      continue;
    }
    const at = runningSince.get(key) ?? now.at;
    runningSince.set(key, at);
    since.set(c.id, at);
  }
  // Plug-in point: the engine's activity value and per-call progress, once the app sends them, go in `engine`.
  return deriveActivity({ state: t.state, reason: t.reason, cards: t.cards, runningSince: since, typing: now.typing, held: now.held, engine: t.activity, resend: now.resend });
}

/**
 * The one word the in-page chip shows for a tab: from the tab's most recent
 * task, while the app has confirmed it in `session`. How it ended is said
 * until the user writes again, and only in the chat it belongs to.
 */
export function chipWord(s: PersistedState, tab: number, session: string | null = null): ChipWord {
  const page = s.tabs[String(tab)];
  if (page !== undefined) {
    const mode = modeOn(s.settings, page.provider);
    if (mode === 'off') return 'off';
    if (mode === 'ask' && page.inUse !== true) return 'not in use';
  }
  const latest = latestTask(s, tab, session);
  if (latest === null) return 'idle';
  switch (latest.state) {
    case 'running':
      return 'working';
    case 'waiting_approval':
      return 'needs approval';
    case 'paused':
      return 'paused';
    case 'done':
    case 'failed':
      return endedHere(page, latest) ? latest.state : 'idle';
    default:
      return 'idle';
  }
}

/** Whether how `t` ended is still news on the page: its chat is shown, and the user has not written since. */
function endedHere(page: TabRecord | undefined, t: TaskView): boolean {
  return page !== undefined && page.endSeen !== t.task && (t.chat === undefined || t.chat === page.chat);
}

/** The counts of the to-do list the chip shows for a tab, or null: while its task goes on or its end is news. */
export function chipCount(s: PersistedState, tab: number, session: string | null = null): TodoCount | null {
  const latest = latestTask(s, tab, session);
  if (latest === null) return null;
  const word = chipWord(s, tab, session);
  return word === 'idle' || word === 'off' || word === 'not in use' ? null : todoCount(latest.todo);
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
  // Keyed by the hash: the stored aliases hold no chat address.
  const k = chatFromId(provider, c.chatId);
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
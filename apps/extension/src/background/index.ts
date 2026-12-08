/**
 * Background service worker: owns the link to the desktop engine, routes
 * engine messages to chat tabs and side panels, and keeps task state.
 *
 * It makes no decisions. Everything the engine sends is validated, and every
 * port that connects is checked: content scripts only from provider origins
 * in a top frame, panels only from the extension's own pages.
 */
import { PROVIDERS, BUILD_KIND } from '#providers';
import { LinkClient, type LinkStatus, type SocketLike } from './link.ts';
import {
  CONTENT_PORT,
  GALAMAY_MARKER,
  PANEL_PORT,
  chatKey,
  parseContentMessage,
  parsePanelMessage,
  type BgToContent,
  type BgToPanel,
  type ContentToBg,
  type PanelToBg,
  type Snapshot,
} from '../shared/internal.ts';
import type { EngineMessage } from '../shared/protocol.ts';
import { hashText } from '../shared/hash.ts';
import { providerForOrigin, type ProviderSpec } from '../providers/spec.ts';
import { PATHS } from '../manifest.ts';
import {
  applyApproval,
  applyCards,
  applyDecision,
  applyTaskState,
  applyUndoReport,
  dropExpiredUnreported,
  emptyState,
  recordDelivered,
  reviveState,
  type PersistedState,
  type TabRecord,
} from './state.ts';

const STATE_KEY = 'galamay.state';
const TOKEN_KEY = 'galamay.token';
const WAKE_ALARM = 'galamay.wake';
const CLOSE_GRACE_MS = 4000;

const log = (msg: string): void => console.info(`[galamay] ${msg}`);

// ---- state -------------------------------------------------------------------

let state: PersistedState = emptyState();
let linkStatus: LinkStatus = { kind: 'connecting' };
let lastError: string | null = null;
let dropped = 0;

const contentPorts = new Map<number, chrome.runtime.Port>();
const panelPorts = new Set<chrome.runtime.Port>();
const closeTimers = new Map<number, ReturnType<typeof setTimeout>>();
/** tab -> [session generation, state] last announced to the engine. */
const announced = new Map<number, [number, string]>();
/** Our request id for a `send_text` -> where the answer goes. */
const sends = new Map<string, { engineId: string; gen: number; key: string; tab: number }>();
/** Ids of messages we sent that may get an `error` or a report back -> task. */
const requests = new Map<string, string>();

const ready: Promise<void> = (async () => {
  try {
    await chrome.storage.session.setAccessLevel({ accessLevel: 'TRUSTED_CONTEXTS' });
  } catch {
    // older browsers: session storage is trusted-only by default anyway
  }
  try {
    const got = await chrome.storage.session.get(STATE_KEY);
    state = reviveState(got[STATE_KEY]);
  } catch (e) {
    log(`could not restore state: ${String(e)}`);
  }
  // Tabs closed while the worker was not running.
  for (const key of Object.keys(state.tabs)) {
    const tab = Number(key);
    try {
      await chrome.tabs.get(tab);
    } catch {
      delete state.tabs[key];
    }
  }
})();

let saveQueued = false;
function save(): void {
  if (saveQueued) return;
  saveQueued = true;
  queueMicrotask(() => {
    saveQueued = false;
    dropExpiredUnreported(state, Date.now());
    chrome.storage.session.set({ [STATE_KEY]: state }).catch((e: unknown) => log(`save failed: ${String(e)}`));
  });
}

let broadcastQueued = false;
function changed(): void {
  save();
  if (broadcastQueued) return;
  broadcastQueued = true;
  queueMicrotask(() => {
    broadcastQueued = false;
    const msg: BgToPanel = { k: 'snapshot', snapshot: snapshot() };
    for (const p of panelPorts) safePost(p, msg);
  });
}

function snapshot(): Snapshot {
  const providerName = (id: string): string => PROVIDERS.find((p) => p.id === id)?.name ?? id;
  return {
    link: linkStatus,
    build: BUILD_KIND,
    providers: PROVIDERS.map((p) => ({ id: p.id, name: p.name })),
    tabs: Object.values(state.tabs).map((t) => ({
      tab: t.tab,
      provider: t.provider,
      providerName: providerName(t.provider),
      state: t.state,
      live: t.live,
    })),
    tasks: Object.values(state.tasks),
    lastError,
    dropped,
  };
}

function safePost(port: chrome.runtime.Port, msg: BgToContent | BgToPanel): boolean {
  try {
    port.postMessage(msg);
    return true;
  } catch {
    return false;
  }
}

// ---- link ----------------------------------------------------------------------

function createSocket(url: string): SocketLike {
  const ws = new WebSocket(url);
  const s: SocketLike = {
    get readyState() {
      return ws.readyState;
    },
    send: (d) => ws.send(d),
    close: (code, reason) => ws.close(code, reason),
    onopen: null,
    onclose: null,
    onerror: null,
    onmessage: null,
  };
  ws.onopen = (ev) => s.onopen?.(ev);
  ws.onclose = (ev) => s.onclose?.({ code: ev.code, reason: ev.reason });
  ws.onerror = (ev) => s.onerror?.(ev);
  // Binary frames are delivered as Blob/ArrayBuffer and rejected by the validator.
  ws.onmessage = (ev: MessageEvent<unknown>) => s.onmessage?.({ data: ev.data });
  return s;
}

const link = new LinkClient(
  {
    createSocket,
    extVersion: chrome.runtime.getManifest().version,
    tokens: {
      load: async () => {
        const got = await chrome.storage.local.get(TOKEN_KEY);
        const t = got[TOKEN_KEY];
        return typeof t === 'string' && t.length > 0 ? t : null;
      },
      save: (token) => chrome.storage.local.set({ [TOKEN_KEY]: token }),
      clear: () => chrome.storage.local.remove(TOKEN_KEY),
    },
    log,
  },
  {
    status: (s) => {
      linkStatus = s;
      changed();
    },
    welcome: () => {
      // A new session: the engine knows nothing about our tabs yet.
      announced.clear();
      for (const t of Object.values(state.tabs)) if (t.live) announce(t);
    },
    message: (m) => void ready.then(() => onEngine(m)),
    invalid: (why) => {
      dropped++;
      log(`ignored invalid message from the app: ${why}`);
      changed();
    },
  },
);

function announce(t: TabRecord): void {
  const gen = link.sessionGeneration;
  const prev = announced.get(t.tab);
  if (prev && prev[0] === gen && prev[1] === t.state) return;
  if (link.send({ type: 'chat_ready', tab: t.tab, provider: t.provider, state: t.state }) !== null) {
    announced.set(t.tab, [gen, t.state]);
  }
}

function toTab(tab: number, msg: BgToContent): boolean {
  const p = contentPorts.get(tab);
  return p !== undefined && safePost(p, msg);
}

function onEngine(m: EngineMessage): void {
  const now = Date.now();
  switch (m.type) {
    case 'instructions': {
      const t = state.tabs[String(m.tab)];
      if (!t) {
        log(`instructions for unknown tab ${m.tab}`);
        return;
      }
      if (!m.text.trimStart().startsWith('[galamay instructions]')) {
        log('instructions without the [galamay instructions] marker were refused');
        return;
      }
      t.instructions = m.text;
      toTab(m.tab, { k: 'instructions', text: m.text });
      save();
      return;
    }
    case 'send_text':
      onSendText(m.id, m.tab, m.task, m.text);
      return;
    case 'cards':
      applyCards(state, m, now);
      break;
    case 'approval':
      applyApproval(state, m, now);
      break;
    case 'task_state':
      applyTaskState(state, m, now);
      break;
    case 'undo_report':
      applyUndoReport(state, m, now);
      requests.delete(m.re);
      break;
    case 'error': {
      const task = m.re !== undefined ? requests.get(m.re) : undefined;
      const text = `${m.code}: ${m.message}`;
      const t = task !== undefined ? state.tasks[task] : undefined;
      if (t) {
        t.error = text;
        if (t.undo?.pending) t.undo = null;
      } else lastError = text;
      log(`app error ${text}`);
      break;
    }
    case 'paired':
    case 'welcome':
    case 'pong':
      return;
  }
  changed();
}

function reply(engineId: string, ok: boolean, error?: string): void {
  link.send(error === undefined ? { type: 'delivery', re: engineId, ok } : { type: 'delivery', re: engineId, ok, error });
}

function onSendText(engineId: string, tab: number, task: string, text: string): void {
  const gen = link.sessionGeneration;
  if (!text.startsWith(GALAMAY_MARKER)) {
    reply(engineId, false, 'missing_marker');
    return;
  }
  const key = hashText(`${tab}\u0000${task}\u0000${text}`);
  // Same text still being typed from before a reconnect: answer this request when it finishes.
  for (const s of sends.values()) {
    if (s.key === key && s.gen !== gen) {
      s.engineId = engineId;
      s.gen = gen;
      return;
    }
  }
  // Already typed, but the answer was lost with the old connection: do not type it twice.
  const old = state.unreported[key];
  if (old && Date.now() - old.at <= 120_000) {
    delete state.unreported[key];
    save();
    reply(engineId, old.ok, old.error);
    return;
  }
  const rid = crypto.randomUUID();
  if (!toTab(tab, { k: 'send_text', rid, key, text })) {
    reply(engineId, false, 'tab_not_available');
    return;
  }
  sends.set(rid, { engineId, gen, key, tab });
}

// ---- content scripts ---------------------------------------------------------

function senderProvider(port: chrome.runtime.Port): ProviderSpec | null {
  const s = port.sender;
  if (!s || s.id !== chrome.runtime.id || s.frameId !== 0 || typeof s.tab?.id !== 'number') return null;
  let origin = s.origin;
  if (!origin && s.url) {
    try {
      origin = new URL(s.url).origin;
    } catch {
      return null;
    }
  }
  return origin ? providerForOrigin(PROVIDERS, origin) : null;
}

function onContentConnect(port: chrome.runtime.Port, provider: ProviderSpec, tab: number): void {
  const prev = contentPorts.get(tab);
  if (prev && prev !== port) prev.disconnect();
  contentPorts.set(tab, port);
  const timer = closeTimers.get(tab);
  if (timer !== undefined) {
    clearTimeout(timer);
    closeTimers.delete(tab);
  }
  port.onMessage.addListener((raw: unknown) => {
    const m = parseContentMessage(raw);
    if (m === null) {
      log(`ignored malformed message from tab ${tab}`);
      return;
    }
    onContent(tab, provider, port, m);
  });
  port.onDisconnect.addListener(() => {
    if (contentPorts.get(tab) !== port) return;
    contentPorts.delete(tab);
    // The page went away while typing: we cannot know whether the text was sent.
    for (const [rid, s] of sends) {
      if (s.tab !== tab) continue;
      sends.delete(rid);
      if (s.gen === link.sessionGeneration) reply(s.engineId, false, 'page_left_during_send');
    }
    // A reload reconnects within moments; only a tab that stays away is closed.
    closeTimers.set(
      tab,
      setTimeout(() => {
        closeTimers.delete(tab);
        if (!contentPorts.has(tab)) chatClosed(tab);
      }, CLOSE_GRACE_MS),
    );
  });
}

function chatClosed(tab: number): void {
  const t = state.tabs[String(tab)];
  if (!t) return;
  t.live = false;
  announced.delete(tab);
  link.send({ type: 'chat_closed', tab });
  changed();
}

function onContent(tab: number, provider: ProviderSpec, port: chrome.runtime.Port, m: ContentToBg): void {
  const key = String(tab);
  let t = state.tabs[key];
  if (m.k === 'hello') {
    if (!t || t.provider !== provider.id) {
      t = {
        tab,
        provider: provider.id,
        state: m.state,
        chatId: m.chatId,
        live: true,
        instructions: null,
        delivered: {},
        expect: null,
        reported: {},
      };
      state.tabs[key] = t;
    }
    t.live = true;
    t.state = m.state;
    t.chatId = m.chatId;
    safePost(port, {
      k: 'init',
      instructions: t.instructions,
      delivered: t.delivered,
      expect: t.expect,
      reported: t.reported,
    });
    chrome.sidePanel
      .setOptions({ tabId: tab, path: `${PATHS.sidePanel}?tab=${tab}`, enabled: true })
      .catch(() => undefined);
    announce(t);
    changed();
    return;
  }
  if (!t) return; // must say hello first
  switch (m.k) {
    case 'state':
      t.state = m.state;
      t.chatId = m.chatId;
      announce(t);
      break;
    case 'user_message':
      t.expect = { chatId: m.chatId, turn: m.turn };
      link.send({ type: 'user_message', tab, text: m.text }, true);
      break;
    case 'expect':
      t.expect = { chatId: m.chatId, turn: m.turn };
      break;
    case 'assistant_done': {
      const k = chatKey(m.chatId);
      if ((t.reported[k] ?? 0) >= m.turn) {
        log(`turn ${m.turn} in tab ${tab} was already reported`);
        return;
      }
      t.reported[k] = m.turn;
      if (t.expect && t.expect.turn <= m.turn) t.expect = null;
      link.send({ type: 'assistant_done', tab, turn: m.turn, text: m.text, complete: m.complete }, true);
      break;
    }
    case 'delivery': {
      const s = sends.get(m.rid);
      sends.delete(m.rid);
      const current = s !== undefined && s.gen === link.sessionGeneration && link.isReady;
      const sent =
        current &&
        link.send(
          m.error === undefined
            ? { type: 'delivery', re: s.engineId, ok: m.ok }
            : { type: 'delivery', re: s.engineId, ok: m.ok, error: m.error },
        ) !== null;
      if (!sent) {
        const u = m.error === undefined ? { ok: m.ok, at: Date.now() } : { ok: m.ok, error: m.error, at: Date.now() };
        state.unreported[m.key] = u;
      }
      break;
    }
    case 'instructions_delivered':
      recordDelivered(t, m.chatId, m.hash);
      break;
  }
  changed();
}

// ---- panels ------------------------------------------------------------------

function isOwnPage(port: chrome.runtime.Port): boolean {
  const s = port.sender;
  if (!s || s.id !== chrome.runtime.id || typeof s.url !== 'string') return false;
  return s.url.startsWith(chrome.runtime.getURL(''));
}

function onPanel(port: chrome.runtime.Port, m: PanelToBg): void {
  const refuse = (what: string, why: string): void => void safePost(port, { k: 'refused', what, why });
  switch (m.k) {
    case 'subscribe':
      safePost(port, { k: 'snapshot', snapshot: snapshot() });
      return;
    case 'decision': {
      if (!link.isReady) return refuse('decision', 'The Galamay app is not connected. Nothing was approved or denied.');
      const t = state.tasks[m.task];
      const a = t?.approval;
      if (!t || !a || !m.call_ids.every((id) => a.calls.some((c) => c.call_id === id) && a.decided[id] === undefined)) {
        return refuse('decision', 'That approval is no longer open.');
      }
      const id = link.send({ type: 'decision', task: m.task, call_ids: m.call_ids, allow: m.allow, remember: m.remember });
      if (id === null) return refuse('decision', 'The Galamay app is not connected. Nothing was approved or denied.');
      requests.set(id, m.task);
      applyDecision(state, m.task, m.call_ids, m.allow);
      if (Object.keys(a.decided).length >= a.calls.length) t.approval = null;
      changed();
      return;
    }
    case 'stop': {
      const t = state.tasks[m.task];
      const id = link.send({ type: 'stop', task: m.task }, true);
      if (id !== null) requests.set(id, m.task);
      if (t) {
        toTab(t.tab, { k: 'stop_reply' });
        t.reason = link.isReady ? t.reason : 'Stop will be sent when the app is back.';
        changed();
      }
      return;
    }
    case 'undo': {
      if (!link.isReady) return refuse('undo', 'The Galamay app is not connected.');
      const t = state.tasks[m.task];
      if (!t) return refuse('undo', 'Unknown task.');
      const id = link.send({ type: 'undo', task: m.task });
      if (id === null) return refuse('undo', 'The Galamay app is not connected.');
      requests.set(id, m.task);
      t.undo = { pending: true };
      t.error = null;
      changed();
      return;
    }
    case 'pair': {
      const req = m.req;
      void link.pair(m.code).then((result) => safePost(port, { k: 'pair_result', req, result }));
      return;
    }
    case 'unpair':
      void link.unpair();
      return;
    case 'reconnect':
      void link.reconnectNow();
      return;
  }
}

// ---- listeners (registered synchronously so a restarted worker gets its events) ----

chrome.runtime.onConnect.addListener((port) => {
  if (port.name === CONTENT_PORT) {
    const provider = senderProvider(port);
    const tab = port.sender?.tab?.id;
    if (!provider || typeof tab !== 'number') {
      port.disconnect();
      return;
    }
    // Attach listeners now so no message is lost while state loads.
    const early: unknown[] = [];
    const buffer = (raw: unknown): void => void early.push(raw);
    port.onMessage.addListener(buffer);
    void ready.then(() => {
      port.onMessage.removeListener(buffer);
      onContentConnect(port, provider, tab);
      for (const raw of early) {
        const m = parseContentMessage(raw);
        if (m) onContent(tab, provider, port, m);
      }
    });
    return;
  }
  if (port.name === PANEL_PORT && isOwnPage(port)) {
    panelPorts.add(port);
    port.onDisconnect.addListener(() => panelPorts.delete(port));
    port.onMessage.addListener((raw: unknown) => {
      const m = parsePanelMessage(raw);
      if (m === null) return;
      void ready.then(() => onPanel(port, m));
    });
    return;
  }
  port.disconnect();
});

chrome.tabs.onRemoved.addListener((tab) => {
  void ready.then(() => {
    contentPorts.delete(tab);
    const timer = closeTimers.get(tab);
    if (timer !== undefined) clearTimeout(timer);
    closeTimers.delete(tab);
    if (state.tabs[String(tab)]?.live) chatClosed(tab);
    delete state.tabs[String(tab)];
    changed();
  });
});

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === WAKE_ALARM) void ready.then(() => link.ensureConnected());
});

void chrome.sidePanel.setPanelBehavior({ openPanelOnActionClick: true }).catch(() => undefined);
void chrome.alarms.create(WAKE_ALARM, { periodInMinutes: 1 });
void ready.then(() => link.ensureConnected());

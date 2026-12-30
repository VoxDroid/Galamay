/**
 * The background worker as a whole, between a made-up browser and a made-up
 * app. The app proves itself with the stored key as the real one does, and
 * what the worker sends is checked by the rules of the protocol, so a message
 * the real app would refuse fails here too.
 *
 * Each `startWorker` loads the worker anew. The stores stay between two of
 * them, so a test can end the worker (the session store is kept) or the
 * browser (only the local store is kept).
 */
import { expect, vi } from 'vitest';
import { LABELS, decodeB64, encodeB64, proof, randomNonce, toHex, type Bytes } from '../../src/shared/auth.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import { CONTENT_PORT, PANEL_PORT } from '../../src/shared/internal.ts';
import { PAIRING_KEY } from '../../src/background/pairing-store.ts';

export type Msg = Record<string, unknown>;
type Listener = (...args: unknown[]) => unknown;

// Captured before timers are faked: WebCrypto answers on real turns of the event loop.
const realImmediate = globalThis.setImmediate;

export function event() {
  const listeners: Listener[] = [];
  return {
    addListener: (l: Listener): void => void listeners.push(l),
    removeListener: (l: Listener): void => void listeners.splice(listeners.indexOf(l) >>> 0, 1),
    fire: (...args: unknown[]): void => {
      for (const l of [...listeners]) l(...args);
    },
  };
}

/** Any part of the extension API a test does not care about: it takes listeners and answers with nothing. */
function quiet(known: Msg = {}): unknown {
  const made = new Map<string | symbol, unknown>(Object.entries(known));
  return new Proxy(function () {}, {
    get: (_, name) => {
      if (name === 'then') return undefined;
      if (!made.has(name)) made.set(name, typeof name === 'string' && name.startsWith('on') ? event() : quiet());
      return made.get(name);
    },
    apply: () => Promise.resolve(undefined),
  });
}

const key: Bytes = randomNonce();
const paired = (): Array<[string, unknown]> => [[PAIRING_KEY, { version: 3, link_key: toHex(key) }]];

/** What the browser and the app are like; a test changes it before or while the worker runs. */
export const world = {
  local: new Map<string, unknown>(paired()),
  session: new Map<string, unknown>(),
  /** Tabs the browser no longer has. */
  goneTabs: new Set<number>(),
  /** The app is running and takes connections. */
  appRuns: true,
  /** The app is of another version and says so to whoever greets it. */
  otherVersion: false,
  /** The app names its tasks right after `welcome`: these messages, then `synced`. Null: it stays silent there. */
  restated: [] as Msg[] | null,
  /** Reasons a store refuses to write or read, by store. */
  localWriteFails: false,
  localReadFails: false,
  sessionFails: false,
  /** While set, a write to the local store waits for it. */
  slowWrite: null as Promise<void> | null,
  /** The connection takes nothing more, though it still looks open. */
  linkBroken: false,
  /** The badge as last set: text and colours. */
  badge: [] as Msg[],
  badgeFails: false,
  /** The browser has a toolbar button, and can colour its text. */
  action: 'full' as 'full' | 'no_text_colour' | 'none',
  sent: [] as Msg[],
  panels: [] as Array<{ tab: number; path: string }>,
  log: [] as string[],
  /** What `welcome` names besides: the app's copy of the extension. */
  appCopyVersion: undefined as string | undefined,
  /** The manifest's `version_name`, and what `management.getSelf` says of the install. */
  versionName: undefined as string | undefined,
  installType: 'normal',
  /** How often the worker loaded the extension again. */
  reloads: 0,
  /** Connections the worker tried to open. */
  tries: 0,
};

export function resetWorld(): void {
  world.local = new Map(paired());
  world.session = new Map();
  world.goneTabs = new Set();
  world.appRuns = true;
  world.otherVersion = false;
  world.restated = [];
  world.localWriteFails = false;
  world.localReadFails = false;
  world.sessionFails = false;
  world.slowWrite = null;
  world.linkBroken = false;
  world.badge = [];
  world.badgeFails = false;
  world.action = 'full';
  world.sent = [];
  world.panels = [];
  world.log = [];
  world.appCopyVersion = undefined;
  world.versionName = undefined;
  world.installType = 'normal';
  world.reloads = 0;
  world.tries = 0;
}

let ids = 0;
let socket: FakeApp | null = null;
let events = { connect: event(), startup: event(), added: event(), removed: event(), alarm: event(), installed: event(), message: event() };

const opened = (s: FakeApp): void => void (socket = s);

/** The app's side of one connection. */
class FakeApp {
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: { code: number; reason: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  private readonly port: number;

  constructor(url: string) {
    this.port = Number(new URL(url).port);
    world.tries++;
    setTimeout(() => {
      if (world.appRuns) {
        this.readyState = 1;
        this.onopen?.({});
      } else {
        this.readyState = 3;
        this.onerror?.({});
        this.onclose?.({ code: 1006, reason: '' });
      }
    }, 0);
  }

  deliver(m: Msg): string {
    const id = `e${String(++ids)}`;
    this.onmessage?.({ data: JSON.stringify({ v: 3, id, ...m }) });
    return id;
  }

  send(data: string): void {
    if (world.linkBroken) throw new Error('the connection is broken');
    const m = JSON.parse(data) as Msg;
    const r = validateExtensionMessage(m);
    if (!r.ok) throw new Error(`the worker sent an invalid message: ${r.error}`);
    if (m['type'] === 'pair') this.deliver({ type: 'error', re: m['id'], code: 'pairing_closed', message: 'no code is shown' });
    else if (m['type'] === 'ping') this.deliver({ type: 'pong', re: m['id'] });
    else if (m['type'] === 'hello' && world.otherVersion) this.deliver({ type: 'error', re: m['id'], code: 'bad_version', message: 'another version' });
    else if (m['type'] === 'hello' || m['type'] === 'prove') void this.exchange(m);
    else world.sent.push(m);
  }

  private async exchange(m: Msg): Promise<void> {
    if (m['type'] === 'hello') {
      const ne = decodeB64(String(m['nonce']));
      if (ne === null) return;
      const ng = randomNonce();
      this.deliver({ type: 'challenge', re: m['id'], nonce: encodeB64(ng), proof: encodeB64(await proof(key, LABELS.linkEngine, this.port, ne, ng)) });
      return;
    }
    opened(this);
    const copy = world.appCopyVersion === undefined ? {} : { extension_version: world.appCopyVersion };
    this.deliver({ type: 'welcome', re: m['id'], app_version: '9.9', path_style: 'windows', ...copy });
    if (world.restated === null) return;
    for (const r of world.restated) this.deliver(r);
    this.deliver({ type: 'synced', tasks: new Set(world.restated.map((r) => r['task']).filter(Boolean)).size });
  }

  close(): void {
    if (this.readyState === 3) return;
    this.readyState = 3;
    if (socket === this) socket = null;
    queueMicrotask(() => this.onclose?.({ code: 1000, reason: '' }));
  }

  /** The app quits. */
  quit(): void {
    this.readyState = 3;
    if (socket === this) socket = null;
    this.onclose?.({ code: 1006, reason: '' });
  }
}

/** What the worker asks the browser to open. */
export const extension = {
  openOptionsPage: vi.fn(() => Promise.resolve()),
  openPanel: vi.fn(() => Promise.resolve()),
};

function browser(): unknown {
  const store = (map: () => Map<string, unknown>, writeFails: () => boolean, readFails: () => boolean) => ({
    get: (keys: string | string[] | null) =>
      readFails()
        ? Promise.reject(new Error('the store cannot be read'))
        : Promise.resolve(Object.fromEntries([...map()].filter(([k]) => keys === null || (Array.isArray(keys) ? keys : [keys]).includes(k)).map(([k, v]) => [k, structuredClone(v)]))),
    set: async (values: Msg) => {
      if (map() === world.local && world.slowWrite !== null) await world.slowWrite;
      if (writeFails()) return Promise.reject(new Error('the store is full'));
      for (const [k, v] of Object.entries(values)) map().set(k, structuredClone(v));
      return undefined;
    },
    remove: (k: string | string[]) => {
      for (const one of Array.isArray(k) ? k : [k]) map().delete(one);
      return Promise.resolve();
    },
    setAccessLevel: () => (readFails() ? Promise.reject(new Error('not known here')) : Promise.resolve()),
  });
  const badge = (m: Msg): Promise<void> => {
    world.badge.push(m);
    return world.badgeFails ? Promise.reject(new Error('no window')) : Promise.resolve();
  };
  return quiet({
    runtime: quiet({
      id: 'ext',
      getURL: (path: string) => `chrome-extension://ext/${path}`,
      getManifest: () => ({
        version: '0.0.0',
        permissions: ['storage'],
        content_scripts: [{ matches: ['https://claude.ai/*'] }],
        ...(world.versionName === undefined ? {} : { version_name: world.versionName }),
      }),
      reload: () => {
        world.reloads++;
      },
      onConnect: events.connect,
      onStartup: events.startup,
      onInstalled: events.installed,
      onMessage: events.message,
      openOptionsPage: extension.openOptionsPage,
    }),
    storage: quiet({
      local: store(() => world.local, () => world.localWriteFails, () => world.localReadFails),
      session: store(() => world.session, () => world.sessionFails, () => world.sessionFails),
    }),
    management: { getSelf: () => Promise.resolve({ installType: world.installType }) },
    permissions: quiet({ onAdded: events.added, getAll: () => Promise.resolve({ permissions: [], origins: [] }) }),
    alarms: quiet({ onAlarm: events.alarm }),
    // Chrome, not Firefox: it has a side panel and no sidebar.
    sidebarAction: undefined,
    sidePanel: quiet({
      setOptions: (o: { tabId: number; path: string }) => {
        world.panels.push({ tab: o.tabId, path: o.path });
        return Promise.resolve();
      },
      open: extension.openPanel,
    }),
    tabs: quiet({
      onRemoved: events.removed,
      get: (id: number) => (world.goneTabs.has(id) ? Promise.reject(new Error('no tab')) : Promise.resolve({ id })),
      query: () => Promise.resolve([]),
    }),
    action:
      world.action === 'none'
        ? undefined
        : quiet({
            setBadgeText: (o: { text: string }) => badge({ text: o.text }),
            setBadgeBackgroundColor: (o: { color: string }) => badge({ background: o.color }),
            setBadgeTextColor: world.action === 'full' ? (o: { color: string }) => badge({ colour: o.color }) : null,
          }),
  });
}

/** Lets `ms` pass, with the promises and the WebCrypto work that belong to it. */
export async function pass(ms = 0): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
  for (let i = 0; i < 4; i++) {
    await new Promise<void>((r) => realImmediate(r));
    await vi.advanceTimersByTimeAsync(0);
  }
}

/** Waits until `ok` holds, a few milliseconds of the made-up clock at a time. */
export async function until(ok: () => boolean, what = 'the condition'): Promise<void> {
  for (let i = 0; i < 2000; i++) {
    if (ok()) return;
    await pass(5);
  }
  throw new Error(`${what} never came`);
}

/** Loads the worker and waits until it is connected (when the app runs). Fake timers must be on. */
export async function startWorker(opts: { connected?: boolean } = {}): Promise<void> {
  events = { connect: event(), startup: event(), added: event(), removed: event(), alarm: event(), installed: event(), message: event() };
  extension.openOptionsPage.mockClear();
  extension.openPanel.mockClear();
  socket = null;
  vi.clearAllTimers();
  vi.resetModules();
  vi.stubGlobal('chrome', browser());
  vi.stubGlobal('WebSocket', FakeApp);
  vi.stubGlobal('navigator', { languages: ['en-US'] });
  vi.spyOn(console, 'info').mockImplementation((line: unknown) => void world.log.push(String(line)));
  await import('../../src/background/index.ts');
  if (opts.connected !== false && world.appRuns) {
    await until(() => socket !== null, 'the connection');
    await pass(20);
  } else await pass(20);
}

/** The worker ends without a word, as the browser ends it: nothing it had waiting runs any more. */
export function endWorker(): void {
  vi.clearAllTimers();
  socket = null;
}

/** The app says `m`; returns its id. It must be a message the real app may send. */
export function app(m: Msg): string {
  const r = validateEngineMessage({ v: 3, id: 'x', ...m });
  if (!r.ok) throw new Error(`not a message of the app: ${r.error}`);
  if (socket === null) throw new Error('the app is not connected');
  return socket.deliver(m);
}
/** The app sends something no app should. */
export const garbled = (m: Msg): void => void socket?.deliver(m);
export const connected = (): boolean => socket !== null;
export const quitApp = (): void => {
  world.appRuns = false;
  socket?.quit();
};
/** What the worker sent the app, of one type. */
export const told = (type: string): Msg[] => world.sent.filter((m) => m['type'] === type);
export const answerTo = (id: string): Msg | undefined => world.sent.find((m) => m['re'] === id);

export interface Port {
  got: Msg[];
  say: (m: unknown) => void;
  close: () => void;
  of: (k: string) => Msg[];
  /** The page is gone in a way only a send finds out. */
  broken: boolean;
  /** The worker ended the connection. */
  ended: boolean;
}

export function port(name: string, sender: Msg | undefined): Port {
  const onMessage = event();
  const onDisconnect = event();
  const self: Port = {
    got: [],
    broken: false,
    ended: false,
    say: (m) => onMessage.fire(m),
    close: () => onDisconnect.fire(raw),
    of: (k) => self.got.filter((m) => m['k'] === k),
  };
  const raw = {
    name,
    sender,
    onMessage,
    onDisconnect,
    postMessage: (m: Msg) => {
      if (self.broken) throw new Error('the port is closed');
      self.got.push(structuredClone(m));
    },
    disconnect: () => void (self.ended = true),
  };
  events.connect.fire(raw);
  return self;
}

export const page = (tab: number, origin = 'https://claude.ai'): Port => port(CONTENT_PORT, { id: 'ext', frameId: 0, tab: { id: tab }, origin });
export const hello = (tab: number, more: Msg = {}): Msg => ({ k: 'hello', chatId: null, session: `test-session-${String(tab).padStart(4, '0')}`, state: 'ready', inflight: [], lost: 0, ...more });
/** The conversation of a tab, as its page names it in every message about it. */
export const conv = (tab: number, chatId: string | null = null): Msg => ({ chatId, session: `test-session-${String(tab).padStart(4, '0')}` });

/** A chat page that is open, known to the worker and in use. */
export async function openChat(tab: number, more: Msg = {}): Promise<Port> {
  const p = page(tab);
  await pass();
  p.say(hello(tab, more));
  p.say({ k: 'in_use', on: true, chatId: (more['chatId'] as string | undefined) ?? null, remember: false });
  await pass();
  return p;
}

export async function openPanel(): Promise<Port> {
  const p = port(PANEL_PORT, { id: 'ext', url: 'chrome-extension://ext/sidepanel.html' });
  p.say({ k: 'subscribe' });
  await pass(150);
  return p;
}

export const snapshot = (p: Port): Msg => p.of('snapshot').at(-1)?.['snapshot'] as Msg;
export const tabIn = (p: Port, tab: number): Msg | undefined => (snapshot(p)['tabs'] as Msg[]).find((t) => t['tab'] === tab);
export const taskIn = (p: Port, task: string): Msg | undefined => (snapshot(p)['tasks'] as Msg[]).find((t) => t['task'] === task);
export const notices = (p: Port): Array<{ kind: string; text: string; tab: number | null; id: number }> => snapshot(p)['notices'] as never;
export const removed = (tab: number): void => events.removed.fire(tab);
export const alarm = (name: string): void => events.alarm.fire({ name });
export const startup = (): void => events.startup.fire();
export const installed = (reason: string): void => events.installed.fire({ reason });
/** A `runtime.sendMessage` from a page. */
export const message = (m: unknown, sender: Msg): void => events.message.fire(m, sender);
export const permissionAdded = (): void => events.added.fire();

/** A request for one call; `preview` names what the user sees, 32 bytes as the app sends them. */
export const call = (call_id: string, more: Msg = {}): Msg => ({
  call_id,
  tool: 'fs.write',
  summary: `Write ${call_id}`,
  risk: 'write',
  reversible: true,
  reason: '',
  effects: [{ op: 'write', path: `C:/x/${call_id}.txt` }],
  preview: encodeB64(new Uint8Array(32).fill(call_id.length + call_id.charCodeAt(call_id.length - 1))),
  ...more,
});
export const previewOf = (c: Msg): Msg => ({ call_id: c['call_id'], preview: c['preview'] });
export const running = (tab: number, task: string, more: Msg = {}): Msg => ({ type: 'task_state', tab, task, state: 'running', ...more });

/** Reads better in a failure than an index into a list. */
export const only = <T>(list: readonly T[]): T => {
  expect(list).toHaveLength(1);
  return list[0] as T;
};

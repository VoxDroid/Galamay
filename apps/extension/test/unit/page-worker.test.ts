/**
 * "Attach a page" through the background worker itself, with a browser made of
 * plain objects: the file from the side panel to the chat page and the answer
 * back, the waiting file told to the panel and "The file is gone" told to the
 * page, and the permissions given back when the panel disconnects, when a
 * grant comes late and at a browser start.
 */
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { PANEL_PORT, CONTENT_PORT } from '../../src/shared/internal.ts';
import { ACCESS_PREFIX } from '../../src/shared/page-access.ts';

type Listener = (...args: unknown[]) => unknown;

function event() {
  const listeners: Listener[] = [];
  return {
    addListener: (l: Listener): void => void listeners.push(l),
    removeListener: (l: Listener): void => void listeners.splice(listeners.indexOf(l) >>> 0, 1),
    fire: (...args: unknown[]): void => {
      for (const l of [...listeners]) l(...args);
    },
  };
}

/** Any part of the extension API the test does not care about: it takes listeners and answers with nothing. */
function quiet(known: Record<string, unknown> = {}): unknown {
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

const stored = new Map<string, unknown>();
const granted = new Set(['storage', 'sidePanel', 'alarms']);
const events = { connect: event(), startup: event(), added: event(), alarm: event(), removed: event() };
/** What the worker last stored for its own next start. */
const session = new Map<string, unknown>();

const area = {
  get: (keys: string | string[] | null) =>
    Promise.resolve(Object.fromEntries([...stored].filter(([k]) => keys === null || (Array.isArray(keys) ? keys : [keys]).includes(k)))),
  set: (values: Record<string, unknown>) => {
    for (const [k, v] of Object.entries(values)) stored.set(k, structuredClone(v));
    return Promise.resolve();
  },
  remove: (key: string) => {
    stored.delete(key);
    return Promise.resolve();
  },
  setAccessLevel: () => Promise.resolve(),
};

const chromeFake = quiet({
  runtime: quiet({
    id: 'ext',
    getURL: (path: string) => `chrome-extension://ext/${path}`,
    getManifest: () => ({ version: '0.0.0', permissions: ['storage', 'sidePanel', 'alarms'], content_scripts: [{ matches: ['https://claude.ai/*'] }] }),
    onConnect: events.connect,
    onStartup: events.startup,
  }),
  storage: quiet({ local: area, session: quiet({ get: () => Promise.resolve({}), set: (v: Record<string, unknown>) => {
    for (const [k, x] of Object.entries(v)) session.set(k, structuredClone(x));
    return Promise.resolve();
  }, setAccessLevel: () => Promise.resolve() }) }),
  permissions: quiet({
    onAdded: events.added,
    getAll: () => Promise.resolve({ permissions: [...granted].filter((g) => !g.includes('://')), origins: [...granted].filter((g) => g.includes('://')) }),
    remove: (p: { permissions?: string[]; origins?: string[] }) => {
      for (const g of [...(p.permissions ?? []), ...(p.origins ?? [])]) granted.delete(g);
      return Promise.resolve(true);
    },
  }),
  alarms: quiet({ onAlarm: events.alarm }),
  tabs: quiet({ onRemoved: events.removed, get: (id: number) => Promise.resolve({ id }), query: () => Promise.resolve([]) }),
});

function port(name: string, sender: Record<string, unknown>) {
  const onMessage = event();
  const onDisconnect = event();
  const got: Array<Record<string, unknown>> = [];
  const p = { name, sender, onMessage, onDisconnect, postMessage: (m: Record<string, unknown>) => void got.push(m), disconnect: () => undefined };
  events.connect.fire(p);
  return { got, say: (m: unknown): void => onMessage.fire(m), close: (): void => onDisconnect.fire(p), of: (k: string) => got.filter((m) => m['k'] === k) };
}

const panel = () => port(PANEL_PORT, { id: 'ext', url: 'chrome-extension://ext/sidepanel.html' });
const chat = (tab: number) => port(CONTENT_PORT, { id: 'ext', frameId: 0, tab: { id: tab }, origin: 'https://claude.ai' });
const settle = async (ms = 50): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};
const entry = (state: string) => ({ asked: { permissions: ['tabs', 'scripting'], origins: ['https://a.example.org/*'] }, keep: { permissions: [], origins: [] }, at: Date.now(), state });
const allow = (): void => {
  for (const g of ['tabs', 'scripting', 'https://a.example.org/*']) granted.add(g);
};
const extra = (): string[] => [...granted].filter((g) => !['storage', 'sidePanel', 'alarms'].includes(g)).sort();

beforeAll(async () => {
  vi.useFakeTimers();
  vi.stubGlobal('chrome', chromeFake);
  vi.stubGlobal(
    'WebSocket',
    class {
      addEventListener(): void {}
      send(): void {}
      close(): void {}
    },
  );
  await import('../../src/background/index.ts');
  await settle(10_000);
});

afterAll(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const tabView = (p: ReturnType<typeof panel>): Record<string, unknown> | undefined =>
  (p.of('snapshot').at(-1)?.['snapshot'] as { tabs: Array<Record<string, unknown>> } | undefined)?.tabs.find((t) => t['tab'] === 7);

describe('the worker', () => {
  it('passes the file to the chat page, the answer back, the waiting file to the panel and "gone" to the page', async () => {
    const page = chat(7);
    await settle();
    page.say({ k: 'hello', chatId: null, session: 'test-session-0001', state: 'ready', inflight: [], lost: 0 });
    const side = panel();
    side.say({ k: 'subscribe' });
    await settle();
    side.say({ k: 'attach_page', req: 4, tab: 7, name: 'page.txt', text: 'hello' });
    await settle();
    const [asked] = page.of('attach');
    expect(asked).toMatchObject({ name: 'page.txt', text: 'hello' });
    page.say({ k: 'page_file', waiting: true });
    page.say({ k: 'attach_result', rid: asked?.['rid'], error: null });
    await settle(1000);
    expect(side.of('attach_result')).toEqual([{ k: 'attach_result', req: 4, error: null }]);
    expect(tabView(side)?.['pageFile']).toBe(true);
    side.say({ k: 'file_gone', tab: 7 });
    await settle();
    expect(page.of('file_gone')).toHaveLength(1);
    page.say({ k: 'page_file', waiting: false });
    await settle(1000);
    expect(tabView(side)?.['pageFile']).toBeUndefined();
    page.close();
    side.close();
  });

  it('tells the chip its word on a page that connects before the end of the one before it was told', async () => {
    const hello = { k: 'hello', chatId: null, session: 'test-session-0002', state: 'ready', inflight: [], lost: 0 };
    const first = chat(9);
    first.say(hello);
    await settle(1000);
    expect(first.of('chip')).toHaveLength(1);
    // The tab went straight to another chat page: its port comes first, the end of the old one after it (seen live).
    const second = chat(9);
    second.say({ ...hello, session: 'test-session-0003' });
    await settle();
    first.close();
    await settle(1000);
    expect(second.of('chip')).toEqual(first.of('chip'));
    expect(second.of('activity')).toEqual(first.of('activity'));
    second.close();
  });

  it('shows the waiting file again once a page that connected anew has told it', async () => {
    const side = panel();
    side.say({ k: 'subscribe' });
    for (const waiting of [true, true]) {
      const page = chat(7);
      await settle();
      page.say({ k: 'hello', chatId: null, session: 'test-session-0001', state: 'ready', inflight: [], lost: 0 });
      await settle(1000);
      expect(tabView(side)?.['pageFile']).toBeUndefined();
      page.say({ k: 'page_file', waiting });
      await settle(1000);
      expect(tabView(side)?.['pageFile']).toBe(true);
      page.close();
      await settle(1000);
    }
    side.close();
  });

  it('gives back what a panel had open when it disconnects, and keeps another panel’s', async () => {
    const [one, two] = [panel(), panel()];
    stored.set(`${ACCESS_PREFIX}a`, entry('open'));
    stored.set(`${ACCESS_PREFIX}b`, entry('open'));
    one.say({ k: 'page_access', id: 'a', open: true });
    two.say({ k: 'page_access', id: 'b', open: true });
    allow();
    one.close();
    await settle(1000);
    expect(extra()).toEqual(['https://a.example.org/*', 'scripting', 'tabs']);
    two.close();
    await settle(1000);
    expect(extra()).toEqual([]);
    expect([...stored.keys()].filter((k) => k.startsWith(ACCESS_PREFIX))).toEqual([]);
  });

  it('takes back a grant that comes after its panel closed', async () => {
    const side = panel();
    stored.set(`${ACCESS_PREFIX}c`, entry('open'));
    side.say({ k: 'page_access', id: 'c', open: true });
    side.close();
    await settle(1000);
    allow();
    events.added.fire({});
    await settle(10_000);
    expect(extra()).toEqual([]);
  });

  it('gives back at a browser start', async () => {
    stored.set(`${ACCESS_PREFIX}d`, entry('open'));
    allow();
    events.startup.fire();
    await settle(1000);
    expect(extra()).toEqual([]);
  });

  it('keeps one copy of a message that waits for the app, however often the wake alarm fires', async () => {
    const waiting = (): Array<{ type: string; tab?: number }> =>
      [...session.values()].flatMap((v) => (v as { outbox?: Array<{ type: string; tab?: number }> } | null)?.outbox ?? []).filter((m) => m.type === 'chat_closed' && m.tab === 23);
    const page = chat(23);
    await settle();
    page.say({ k: 'hello', chatId: null, session: 'test-session-0023', state: 'ready', inflight: [], lost: 0 });
    await settle(1000);
    events.removed.fire(23);
    await settle(1000);
    expect(waiting()).toHaveLength(1);
    for (let minute = 0; minute < 5; minute++) {
      events.alarm.fire({ name: 'galamay.wake' });
      await settle(60_000);
    }
    expect(waiting()).toHaveLength(1);
  });

  it('no longer tells the app that a tab closed once a chat page is open in it again', async () => {
    // Seen live on 2026-12-23: the app was closed, the tab went to another chat site, and when the app came back
    // the kept `chat_closed` went out right after the tab's `chat_ready`: the app then knew no such tab.
    const waiting = (tab: number): unknown[] =>
      [...session.values()].flatMap((v) => (v as { outbox?: Array<{ type: string; tab?: number }> } | null)?.outbox ?? []).filter((m) => m.type === 'chat_closed' && m.tab === tab);
    const hello = { k: 'hello', chatId: null, session: 'test-session-0031', state: 'ready', inflight: [], lost: 0 };
    for (const tab of [31, 32]) {
      const page = chat(tab);
      await settle();
      page.say(hello);
      await settle(1000);
      page.close();
    }
    await settle(6000);
    expect(waiting(31)).toHaveLength(1);
    expect(waiting(32)).toHaveLength(1);
    const again = chat(31);
    await settle();
    again.say({ ...hello, session: 'test-session-0032' });
    await settle(1000);
    expect(waiting(31)).toEqual([]);
    // The other tab did close, and the app is told so.
    expect(waiting(32)).toHaveLength(1);
    again.close();
  });
});

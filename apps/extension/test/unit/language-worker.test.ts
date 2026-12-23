/**
 * The language through the background worker: the app's `settings` name it,
 * the worker keeps it in the browser's storage, and every open chat page gets
 * the texts it may show. The worker runs against a browser made of plain
 * objects and an app that proves itself with a stored key.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { LABELS, decodeB64, encodeB64, proof, randomNonce, toHex, type Bytes } from '../../src/shared/auth.ts';
import { CONTENT_PORT } from '../../src/shared/internal.ts';
import { PAIRING_KEY } from '../../src/background/pairing-store.ts';

type Listener = (...args: unknown[]) => unknown;
type Msg = Record<string, unknown>;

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

const key: Bytes = randomNonce();
const stored = new Map<string, unknown>([[PAIRING_KEY, { version: 3, link_key: toHex(key) }]]);
const events = { connect: event() };

const area = {
  get: (keys: string | string[] | null) =>
    Promise.resolve(Object.fromEntries([...stored].filter(([k]) => keys === null || (Array.isArray(keys) ? keys : [keys]).includes(k)))),
  set: (values: Msg) => {
    for (const [k, v] of Object.entries(values)) stored.set(k, structuredClone(v));
    return Promise.resolve();
  },
  remove: (k: string) => {
    stored.delete(k);
    return Promise.resolve();
  },
  setAccessLevel: () => Promise.resolve(),
};

const chromeFake = quiet({
  runtime: quiet({
    id: 'ext',
    getURL: (path: string) => `chrome-extension://ext/${path}`,
    getManifest: () => ({ version: '0.0.0', permissions: ['storage'], content_scripts: [{ matches: ['https://claude.ai/*'] }] }),
    onConnect: events.connect,
  }),
  storage: quiet({ local: area, session: quiet({ get: () => Promise.resolve({}), set: () => Promise.resolve(), setAccessLevel: () => Promise.resolve() }) }),
  permissions: quiet({ getAll: () => Promise.resolve({ permissions: [], origins: [] }) }),
  tabs: quiet({ get: (id: number) => Promise.resolve({ id }), query: () => Promise.resolve([]) }),
});

/** What the worker sent the app. */
const sent: Msg[] = [];
const app: { socket: FakeApp | null } = { socket: null };
let ids = 0;

/** The app's side of the link: it proves the stored key and takes what follows. */
class FakeApp {
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: unknown) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  private readonly port: number;

  constructor(url: string) {
    this.port = Number(new URL(url).port);
    setTimeout(() => {
      this.readyState = 1;
      this.onopen?.({});
    }, 0);
  }

  deliver(m: Msg): void {
    this.onmessage?.({ data: JSON.stringify({ v: 3, id: `e${String(++ids)}`, ...m }) });
  }

  send(data: string): void {
    const m = JSON.parse(data) as Msg;
    sent.push(m);
    void this.answer(m);
  }

  private async answer(m: Msg): Promise<void> {
    if (m['type'] === 'hello') {
      const ne = decodeB64(String(m['nonce']));
      if (ne === null) return;
      const ng = randomNonce();
      this.deliver({ type: 'challenge', re: m['id'], nonce: encodeB64(ng), proof: encodeB64(await proof(key, LABELS.linkEngine, this.port, ne, ng)) });
    } else if (m['type'] === 'prove') {
      app.socket = this;
      this.deliver({ type: 'welcome', re: m['id'], app_version: '9.9', path_style: 'windows' });
      this.deliver({ type: 'synced', tasks: 0 });
    }
  }

  close(): void {
    this.readyState = 3;
  }
}

function port(name: string, sender: Msg) {
  const onMessage = event();
  const onDisconnect = event();
  const got: Msg[] = [];
  const p = { name, sender, onMessage, onDisconnect, postMessage: (m: Msg) => void got.push(m), disconnect: () => undefined };
  events.connect.fire(p);
  return { got, say: (m: unknown): void => onMessage.fire(m), of: (k: string) => got.filter((m) => m['k'] === k) };
}

const chat = (tab: number) => port(CONTENT_PORT, { id: 'ext', frameId: 0, tab: { id: tab }, origin: 'https://claude.ai' });
const hello = (tab: number) => ({ k: 'hello', chatId: null, session: `test-session-000${String(tab)}`, state: 'ready', inflight: [], lost: 0 });

/** A locale file: one text the chat page may show, and one only the side panel shows. */
const GERMAN = { working: 'arbeitet', 'Pair with the app': 'Mit der App koppeln' };
const asked: string[] = [];

beforeAll(async () => {
  vi.stubGlobal('chrome', chromeFake);
  vi.stubGlobal('WebSocket', FakeApp);
  vi.stubGlobal('navigator', { languages: ['en-US'] });
  vi.stubGlobal('fetch', (url: string) => {
    asked.push(url);
    return Promise.resolve({ ok: true, json: () => Promise.resolve(GERMAN) });
  });
  await import('../../src/background/index.ts');
  await vi.waitFor(() => expect(app.socket).not.toBeNull(), { timeout: 5000 });
});

// The made-up browser stays until this file's process ends: the worker still has a save waiting on a timer then.

describe('the language the app names', () => {
  it('is kept in storage and told to the open chat pages, and to a page that comes later', async () => {
    const open = chat(1);
    open.say(hello(1));
    await vi.waitFor(() => expect(open.got.length).toBeGreaterThan(0));
    expect(open.of('language')).toEqual([]); // English needs no texts

    app.socket?.deliver({ type: 'settings', long_results_as_file: false, ai_attachments: false, language: 'de' });
    const told = { k: 'language', code: 'de', texts: { working: 'arbeitet' } };
    await vi.waitFor(() => expect(open.of('language')).toEqual([told]));
    expect(stored.get('language')).toBe('de');
    expect(asked).toEqual(['chrome-extension://ext/locales/de.json']);

    const later = chat(2);
    later.say(hello(2));
    await vi.waitFor(() => expect(later.of('language')).toEqual([told]));
  });
});

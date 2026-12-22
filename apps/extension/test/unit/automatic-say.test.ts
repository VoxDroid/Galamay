/**
 * The messages the app sends by itself, through the background worker: a `say`
 * with `now` is typed at once or answered `chat_busy`, and the message seen in
 * the chat is never the user's own act. The worker runs against a browser made
 * of plain objects and an app that proves itself with a stored key.
 */
import { readFileSync } from 'node:fs';
import { beforeAll, describe, expect, it, vi } from 'vitest';
import { LABELS, decodeB64, encodeB64, proof, randomNonce, toHex, type Bytes } from '../../src/shared/auth.ts';
import { AUTOMATIC_LINES, isAutomatic } from '../../src/shared/automatic.ts';
import { CONTENT_PORT, INSTRUCTIONS_END, INSTRUCTIONS_START, PANEL_PORT } from '../../src/shared/internal.ts';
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

const TAB = 7;
const SESSION = 'test-session-0001';
let page: ReturnType<typeof port>;
let panel: ReturnType<typeof port>;

/** The `delivery` answer to the app's message `id`. */
const delivery = (id: string): Msg | undefined => sent.find((m) => m['type'] === 'delivery' && m['re'] === id);

/** A `say` from the app; its id. */
function say(extra: Msg = {}): string {
  app.socket?.deliver({ type: 'say', tab: TAB, text: 'Run the tests.', ...extra });
  return `e${String(ids)}`;
}

const answered = async (id: string): Promise<Msg> => vi.waitFor(() => {
  const d = delivery(id);
  if (d === undefined) throw new Error('no delivery yet');
  return d;
}, { timeout: 5000 });

/** The page types the `say` it was handed last. */
async function typed(count: number): Promise<void> {
  await vi.waitFor(() => expect(page.of('say')).toHaveLength(count), { timeout: 5000 });
  page.say({ k: 'say_result', rid: page.of('say').at(-1)?.['rid'], ok: true });
}

const task = (): Msg | undefined => {
  const snapshot = panel.of('snapshot').at(-1)?.['snapshot'] as { tasks: Msg[] } | undefined;
  return snapshot?.tasks.find((t) => t['task'] === 't1');
};

beforeAll(async () => {
  vi.stubGlobal('chrome', chromeFake);
  vi.stubGlobal('WebSocket', FakeApp);
  await import('../../src/background/index.ts');
  await vi.waitFor(() => expect(app.socket).not.toBeNull(), { timeout: 5000 });
  page = port(CONTENT_PORT, { id: 'ext', frameId: 0, tab: { id: TAB }, origin: 'https://claude.ai' });
  page.say({ k: 'hello', chatId: null, session: SESSION, state: 'ready', inflight: [], lost: 0 });
  panel = port(PANEL_PORT, { id: 'ext', url: 'chrome-extension://ext/sidepanel.html' });
  panel.say({ k: 'subscribe' });
  await vi.waitFor(() => expect(sent.some((m) => m['type'] === 'chat_ready')).toBe(true), { timeout: 5000 });
}, 60_000);

describe('a say with now', () => {
  it('tells the app that the worker knows it', () => {
    expect(sent.find((m) => m['type'] === 'hello')?.['say_now']).toBe(true);
  });

  it('is typed at once, or answered chat_busy where the gap would hold it', async () => {
    const first = say({ now: true });
    await typed(1);
    expect(await answered(first)).toMatchObject({ ok: true });
    expect(page.of('say')[0]).toMatchObject({ now: true });

    // Within the site's gap: not queued, not typed later.
    const second = say({ now: true });
    expect(await answered(second)).toMatchObject({ ok: false, error: 'chat_busy' });
    expect(page.of('say')).toHaveLength(1);

    // Without `now` it waits for the gap, as before.
    const third = say();
    await typed(2);
    expect(await answered(third)).toMatchObject({ ok: true });
  }, 15_000);

  it('is answered chat_busy while a file of the user waits in the message box', async () => {
    await new Promise((r) => setTimeout(r, 3000));
    page.say({ k: 'page_file', waiting: true });
    const held = say({ now: true });
    expect(await answered(held)).toMatchObject({ ok: false, error: 'chat_busy' });
    page.say({ k: 'page_file', waiting: false });
  }, 15_000);
});

describe('a message the app sent by itself, seen in the chat', () => {
  it('closes no request for approval, where the user writing does', async () => {
    const fixture = JSON.parse(readFileSync(new URL('../../../../crates/galamay-protocol/fixtures/wire/approval.json', import.meta.url), 'utf8')) as Msg;
    app.socket?.deliver({ ...fixture, tab: TAB, task: 't1' });
    await vi.waitFor(() => expect(task()?.['approval']).toBeTruthy(), { timeout: 5000 });
    let turn = 1;
    for (const line of AUTOMATIC_LINES) {
      const text = `${line}\nRun the tests.`;
      // The page says which message it typed for the app; the words alone do not.
      page.say({ k: 'user_message', chatId: null, session: SESSION, text, turn: ++turn, own: true });
      await vi.waitFor(() => expect(sent.some((m) => m['type'] === 'user_message' && m['text'] === text)).toBe(true), { timeout: 5000 });
      await new Promise((r) => setTimeout(r, 300));
      expect(task()?.['approval']).toBeTruthy();
    }
    // A line of the app's that the user copied, with their own word after it, is theirs.
    page.say({ k: 'user_message', chatId: null, session: SESSION, text: `${AUTOMATIC_LINES[0]}\nstop`, turn: turn + 1 });
    await vi.waitFor(() => expect(task()?.['approval']).toBeFalsy(), { timeout: 5000 });
  }, 20_000);

  it('is known by its first line, with or without the instruction block', () => {
    for (const line of AUTOMATIC_LINES) {
      expect(isAutomatic(`${line}\nanything`)).toBe(true);
      expect(isAutomatic(`${INSTRUCTIONS_START}\nrules\n${INSTRUCTIONS_END}\n\n${line} anything`)).toBe(true);
    }
    expect(isAutomatic(`What does "${AUTOMATIC_LINES[0]}" mean?`)).toBe(false);
    expect(isAutomatic('')).toBe(false);
  });

  it('has the lines the protocol gives', () => {
    const protocol = readFileSync(new URL('../../../../docs/protocol.md', import.meta.url), 'utf8');
    for (const line of AUTOMATIC_LINES) expect(protocol).toContain(line);
  });
});

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkClient, backoffDelay, type LinkStatus, type SocketLike, type TokenStore } from '../../src/background/link.ts';
import type { EngineMessage, ExtensionMessage } from '../../src/shared/protocol.ts';

/** A scripted engine on one port: decides how each socket behaves. */
type Behavior = 'refuse' | 'hang' | 'engine' | 'garbage' | 'silent';

class FakeSocket implements SocketLike {
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: { code: number; reason: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  readonly sent: ExtensionMessage[] = [];
  closed = false;

  constructor(
    readonly url: string,
    private readonly net: FakeNet,
  ) {}

  send(data: string): void {
    if (this.readyState !== 1) throw new Error('not open');
    const m = JSON.parse(data) as ExtensionMessage;
    this.sent.push(m);
    this.net.onSend(this, m);
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    queueMicrotask(() => this.onclose?.({ code: 1000, reason: '' }));
  }

  // test side
  open(): void {
    this.readyState = 1;
    this.onopen?.({});
  }
  fail(): void {
    this.readyState = 3;
    this.closed = true;
    this.onerror?.({});
    this.onclose?.({ code: 1006, reason: '' });
  }
  deliver(data: unknown): void {
    this.onmessage?.({ data: typeof data === 'string' ? data : JSON.stringify(data) });
  }
  drop(): void {
    this.readyState = 3;
    this.closed = true;
    this.onclose?.({ code: 1006, reason: '' });
  }
}

class FakeNet {
  readonly sockets: FakeSocket[] = [];
  behaviors = new Map<number, Behavior>();
  token = 'good-token';
  pairCode = '123456';
  pairAttempts = 0;
  private n = 1;

  create = (url: string): SocketLike => {
    const s = new FakeSocket(url, this);
    this.sockets.push(s);
    const port = Number(new URL(url).port);
    const b = this.behaviors.get(port) ?? 'refuse';
    queueMicrotask(() => {
      if (b === 'refuse') s.fail();
      else if (b !== 'hang') s.open();
    });
    return s;
  };

  reply(s: FakeSocket, m: Record<string, unknown>): void {
    s.deliver({ v: 1, id: `e${this.n++}`, ...m });
  }

  onSend(s: FakeSocket, m: ExtensionMessage): void {
    const port = Number(new URL(s.url).port);
    const b = this.behaviors.get(port);
    if (b === 'garbage') {
      queueMicrotask(() => s.deliver('this is not json'));
      return;
    }
    if (b === 'silent') return;
    queueMicrotask(() => {
      switch (m.type) {
        case 'hello':
          if (m.token === this.token) this.reply(s, { type: 'welcome', re: m.id, app_version: '9.9' });
          else {
            this.reply(s, { type: 'error', re: m.id, code: 'unauthorized', message: 'no' });
            s.drop();
          }
          return;
        case 'pair':
          this.pairAttempts++;
          if (m.code === this.pairCode) this.reply(s, { type: 'paired', re: m.id, token: this.token });
          else this.reply(s, { type: 'error', re: m.id, code: this.pairAttempts >= 5 ? 'pairing_closed' : 'bad_code', message: 'x' });
          return;
        case 'ping':
          this.reply(s, { type: 'pong', re: m.id });
          return;
        default:
          return;
      }
    });
  }

  ports(): number[] {
    return this.sockets.map((s) => Number(new URL(s.url).port));
  }

  current(): FakeSocket | undefined {
    return [...this.sockets].reverse().find((s) => s.readyState === 1);
  }
}

class MemoryTokens implements TokenStore {
  constructor(public token: string | null = null) {}
  load = (): Promise<string | null> => Promise.resolve(this.token);
  save = (t: string): Promise<void> => {
    this.token = t;
    return Promise.resolve();
  };
  clear = (): Promise<void> => {
    this.token = null;
    return Promise.resolve();
  };
}

/** Lets queued microtasks and zero-delay work run. */
async function settle(): Promise<void> {
  for (let i = 0; i < 20; i++) await vi.advanceTimersByTimeAsync(0);
}

function setup(opts: { token?: string | null; random?: () => number } = {}) {
  const net = new FakeNet();
  const tokens = new MemoryTokens(opts.token === undefined ? 'good-token' : opts.token);
  const statuses: LinkStatus[] = [];
  const messages: EngineMessage[] = [];
  const invalid: string[] = [];
  const welcomes: number[] = [];
  const link = new LinkClient(
    { createSocket: net.create, tokens, extVersion: '0.1.0', random: opts.random ?? (() => 0.5), now: () => Date.now() },
    {
      status: (s) => statuses.push(s),
      message: (m) => messages.push(m),
      invalid: (r) => invalid.push(r),
      welcome: (w) => welcomes.push(w.generation),
    },
  );
  return { net, tokens, link, statuses, messages, invalid, welcomes };
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('backoffDelay', () => {
  it('grows exponentially, stays within jitter bounds and is capped', () => {
    for (let attempt = 0; attempt < 12; attempt++) {
      const exp = Math.min(30_000, 500 * 2 ** attempt);
      expect(backoffDelay(attempt, 500, 30_000, () => 0)).toBe(exp / 2);
      expect(backoffDelay(attempt, 500, 30_000, () => 0.999999)).toBeLessThanOrEqual(exp);
      expect(backoffDelay(attempt, 500, 30_000, () => 0.999999)).toBeGreaterThan(exp * 0.99);
    }
    expect(backoffDelay(100, 500, 30_000, () => 1)).toBe(30_000);
  });

  it('spreads clients apart (jitter)', () => {
    const values = new Set([0, 0.25, 0.5, 0.75].map((r) => backoffDelay(4, 500, 30_000, () => r)));
    expect(values.size).toBe(4);
  });
});

describe('LinkClient: port scan and hello', () => {
  it('tries 47615..47624 in order and uses the first engine that answers', async () => {
    const t = setup();
    t.net.behaviors.set(47618, 'engine');
    t.net.behaviors.set(47620, 'engine');
    await t.link.ensureConnected();
    await settle();
    expect(t.net.ports()).toEqual([47615, 47616, 47617, 47618]);
    expect(t.link.isReady).toBe(true);
    expect(t.link.connectedPort).toBe(47618);
    expect(t.net.sockets[3]?.url).toBe('ws://127.0.0.1:47618/link');
    const hello = t.net.sockets[3]?.sent[0];
    expect(hello).toMatchObject({ v: 1, type: 'hello', token: 'good-token', ext_version: '0.1.0' });
    expect(t.statuses.at(-1)).toEqual({ kind: 'connected', port: 47618, appVersion: '9.9' });
  });

  it('skips a port whose server is not a Galamay engine', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'garbage');
    t.net.behaviors.set(47616, 'silent');
    t.net.behaviors.set(47617, 'engine');
    void t.link.ensureConnected();
    await settle();
    await vi.advanceTimersByTimeAsync(5000); // handshake timeout on the silent port
    await settle();
    expect(t.link.connectedPort).toBe(47617);
    expect(t.invalid.length).toBeGreaterThan(0);
  });

  it('reports app_not_running when no port answers, then retries with backoff', async () => {
    const t = setup({ random: () => 0 });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(10);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_running', retryInMs: 250 });
    // Next attempts: 250, 500, 1000 ms ... (random 0 = half of the exponential delay)
    await vi.advanceTimersByTimeAsync(249);
    expect(t.net.sockets).toHaveLength(10);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(t.net.sockets).toHaveLength(20);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_running', retryInMs: 500 });
    t.net.behaviors.set(47615, 'engine');
    await vi.advanceTimersByTimeAsync(500);
    await settle();
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('times out a port that never opens', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'hang');
    t.net.behaviors.set(47616, 'engine');
    void t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    await vi.advanceTimersByTimeAsync(3000);
    await settle();
    expect(t.link.connectedPort).toBe(47616);
  });

  it('does nothing without a token and says not paired', async () => {
    const t = setup({ token: null });
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(0);
    expect(t.statuses.at(-1)).toEqual({ kind: 'not_paired' });
  });

  it('forgets a token the engine rejects and stops retrying', async () => {
    const t = setup({ token: 'stale' });
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    expect(t.statuses.at(-1)).toEqual({ kind: 'unauthorized' });
    expect(t.tokens.token).toBeNull();
    await vi.advanceTimersByTimeAsync(120_000);
    expect(t.net.sockets).toHaveLength(1);
  });
});

describe('LinkClient: keepalive', () => {
  it('sends ping every 20 seconds', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(s?.sent.filter((m) => m.type === 'ping')).toHaveLength(3);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('treats an engine that stopped answering as gone and reconnects', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    t.net.behaviors.set(47615, 'silent');
    await vi.advanceTimersByTimeAsync(61_000);
    await settle();
    expect(t.statuses.some((s) => s.kind === 'disconnected')).toBe(true);
    t.net.behaviors.set(47615, 'engine');
    // A retry may already be waiting on the silent engine's handshake timeout.
    await vi.advanceTimersByTimeAsync(10_000);
    await settle();
    expect(t.link.isReady).toBe(true);
    expect(t.welcomes).toEqual([1, 2]);
    t.link.dispose();
  });
});

describe('LinkClient: reconnect and no duplicate sends', () => {
  it('reconnects after the engine drops, with growing delays', async () => {
    const t = setup({ random: () => 0 });
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    t.net.behaviors.set(47615, 'refuse');
    t.net.current()?.drop();
    await settle();
    const delays: number[] = [];
    for (let i = 0; i < 4; i++) {
      const s = t.statuses.at(-1);
      expect(s?.kind).toBe('disconnected');
      if (s?.kind === 'disconnected') delays.push(s.retryInMs);
      await vi.advanceTimersByTimeAsync(s?.kind === 'disconnected' ? s.retryInMs : 0);
      await settle();
    }
    expect(delays).toEqual([250, 500, 1000, 2000]);
    t.net.behaviors.set(47615, 'engine');
    await vi.advanceTimersByTimeAsync(4000);
    await settle();
    expect(t.link.isReady).toBe(true);
    // A successful session resets the backoff.
    t.net.behaviors.set(47615, 'refuse');
    t.net.current()?.drop();
    await settle();
    expect(t.statuses.at(-1)).toEqual({ kind: 'disconnected', retryInMs: 250 });
    t.link.dispose();
  });

  it('queues messages while offline and sends each exactly once after welcome', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    const first = t.net.current();
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'one' }, true)).not.toBeNull();
    first?.drop();
    await settle();
    // Offline now: queued, not sent anywhere.
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'two' }, true)).toBeNull();
    expect(t.link.send({ type: 'assistant_done', tab: 1, chat: 'c1', turn: 1, text: 'x', complete: true }, true)).toBeNull();
    // Not queued: dropped.
    expect(t.link.send({ type: 'decision', task: 't', call_ids: ['c1'], allow: true, remember: 'once' })).toBeNull();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    const second = t.net.current();
    expect(second).not.toBe(first);
    const texts = (s: FakeSocket | undefined): string[] =>
      (s?.sent ?? []).flatMap((m) => (m.type === 'user_message' ? [m.text] : []));
    expect(texts(first)).toEqual(['one']);
    expect(texts(second)).toEqual(['two']);
    expect(second?.sent.filter((m) => m.type === 'assistant_done')).toHaveLength(1);
    expect(second?.sent.filter((m) => m.type === 'decision')).toHaveLength(0);
    // Order: hello first, then the queue in order.
    expect(second?.sent.map((m) => m.type).slice(0, 3)).toEqual(['hello', 'user_message', 'assistant_done']);
    // Another reconnect does not send the queue again.
    second?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    const third = t.net.current();
    expect(third?.sent.map((m) => m.type)).toEqual(['hello']);
    t.link.dispose();
  });

  it('uses fresh, unique ids per connection', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    for (let i = 0; i < 5; i++) t.link.send({ type: 'stop', task: 't' });
    const ids = t.net.current()?.sent.map((m) => m.id) ?? [];
    expect(new Set(ids).size).toBe(ids.length);
    for (const id of ids) expect(id.length).toBeGreaterThan(0);
    t.link.dispose();
  });

  it('bounds the outbox', async () => {
    const t = setup({ token: null });
    for (let i = 0; i < 250; i++) t.link.send({ type: 'user_message', tab: 1, text: String(i) }, true);
    t.tokens.token = 'good-token';
    t.net.behaviors.set(47615, 'engine');
    await t.link.reconnectNow();
    await settle();
    const sent = t.net.current()?.sent.filter((m) => m.type === 'user_message') ?? [];
    expect(sent).toHaveLength(200);
    expect(sent[0]?.type === 'user_message' && sent[0].text).toBe('50');
    t.link.dispose();
  });
});

describe('LinkClient: incoming messages', () => {
  it('passes valid messages on and drops invalid ones without disconnecting', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    if (!s) throw new Error('no socket');
    s.deliver('not json');
    s.deliver({ v: 2, type: 'cards', id: 'a', tab: 1, task: 't', cards: [] });
    s.deliver({ v: 1, type: 'cards', id: 'a', tab: '1', task: 't', cards: [] });
    s.deliver({ v: 1, type: 'bogus', id: 'a' });
    s.onmessage?.({ data: new ArrayBuffer(8) });
    s.deliver(JSON.stringify({ v: 1, type: 'send_text', id: 'z', tab: 1, task: 't', seq: 1, text: 'x'.repeat(1024 * 1024) }));
    s.deliver({ v: 1, type: 'task_state', id: 'b', tab: 1, task: 't', state: 'running' });
    expect(t.invalid).toHaveLength(6);
    expect(t.messages.map((m) => m.type)).toEqual(['task_state']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });
});

describe('LinkClient: pairing', () => {
  it('pairs, stores the token and opens a session on the same connection', async () => {
    const t = setup({ token: null });
    t.net.behaviors.set(47615, 'engine');
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toEqual({ ok: true });
    expect(t.tokens.token).toBe('good-token');
    expect(t.net.sockets).toHaveLength(1);
    expect(t.net.sockets[0]?.sent.map((m) => m.type)).toEqual(['pair', 'hello']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('reports a wrong code and then a closed pairing', async () => {
    const t = setup({ token: null });
    t.net.behaviors.set(47615, 'engine');
    for (let i = 0; i < 4; i++) {
      const r = t.link.pair('000000');
      await settle();
      await expect(r).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    }
    const last = t.link.pair('000000');
    await settle();
    await expect(last).resolves.toMatchObject({ ok: false, reason: 'pairing_closed' });
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'pairing_failed', reason: 'pairing_closed' });
    expect(t.tokens.token).toBeNull();
    expect(t.link.isReady).toBe(false);
  });

  it('reports that the app is not running', async () => {
    const t = setup({ token: null });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'app_not_running' });
  });

  it('rejects a code that is not six digits without connecting', async () => {
    const t = setup({ token: null });
    await expect(t.link.pair('12345')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    await expect(t.link.pair('12345a')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    expect(t.net.sockets).toHaveLength(0);
  });

  it('unpair closes the link and forgets the token', async () => {
    const t = setup();
    t.net.behaviors.set(47615, 'engine');
    await t.link.ensureConnected();
    await settle();
    await t.link.unpair();
    await settle();
    expect(t.tokens.token).toBeNull();
    expect(t.link.isReady).toBe(false);
    expect(t.statuses.at(-1)).toEqual({ kind: 'not_paired' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(t.net.sockets).toHaveLength(1);
  });
});

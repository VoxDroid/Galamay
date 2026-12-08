/**
 * The link client against scripted engines that run the real exchanges of
 * protocol section 2 (keys, proofs, nonces), so a client that skipped a
 * check would fail here.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  LinkClient,
  backoffDelay,
  type LinkStatus,
  type PairingStore,
  type SocketLike,
  type StoredPairing,
} from '../../src/background/link.ts';
import { LABELS, codeKey, decodeB64, encodeB64, linkKey, proof, randomNonce, toHex, verifyProof, type Bytes } from '../../src/shared/auth.ts';
import type { EngineMessage, ExtensionMessage, Outgoing } from '../../src/shared/protocol.ts';
import { validateExtensionMessage } from '../../src/shared/validate.ts';

// Captured before timers are faked: WebCrypto answers on real event loop turns.
const realImmediate = globalThis.setImmediate;
const realTurn = (): Promise<void> => new Promise((r) => realImmediate(r));

// WebCrypto work in flight, counted so `settle` waits for it however busy the machine is.
let cryptoPending = 0;
{
  const subtle = globalThis.crypto.subtle as unknown as Record<string, (...args: unknown[]) => Promise<unknown>>;
  for (const name of ['digest', 'importKey', 'sign']) {
    const original = subtle[name];
    if (!original) throw new Error(`no crypto.subtle.${name}`);
    const bound = original.bind(globalThis.crypto.subtle);
    subtle[name] = (...args: unknown[]): Promise<unknown> => {
      cryptoPending++;
      return bound(...args).finally(() => {
        cryptoPending--;
      });
    };
  }
}

type Kind = 'refuse' | 'hang' | 'engine' | 'garbage' | 'silent';

/** How one port behaves. `engine` runs the exchanges with its own state. */
interface Engine {
  kind: Kind;
  /** The link key it is paired with, or null. */
  key: Bytes | null;
  /** The open pairing code, or null. */
  code: string | null;
  attempts: number;
  token: string;
  /** The `v` it speaks. */
  version: number;
  /** Changes what it would answer, for misbehaving engines. Return null to say nothing. */
  tamper?: (answer: Record<string, unknown>, to: ExtensionMessage, s: FakeSocket) => Record<string, unknown> | null | Promise<Record<string, unknown> | null>;
  /** Every `challenge` it sent. */
  challenges: Array<Record<string, unknown>>;
}

class FakeSocket implements SocketLike {
  readyState = 0;
  onopen: ((ev: unknown) => void) | null = null;
  onclose: ((ev: { code: number; reason: string }) => void) | null = null;
  onerror: ((ev: unknown) => void) | null = null;
  onmessage: ((ev: { data: unknown }) => void) | null = null;
  readonly sent: ExtensionMessage[] = [];
  readonly raw: string[] = [];
  closed = false;
  /** The exchange state of this connection, engine side. */
  ne: Bytes | null = null;
  ng: Bytes | null = null;
  pairNe: Bytes | null = null;
  pairNg: Bytes | null = null;
  chain: Promise<void> = Promise.resolve();

  constructor(
    readonly url: string,
    private readonly net: FakeNet,
  ) {}

  get port(): number {
    return Number(new URL(this.url).port);
  }

  send(data: string): void {
    if (this.readyState !== 1) throw new Error('not open');
    this.raw.push(data);
    const r = validateExtensionMessage(JSON.parse(data));
    if (!r.ok) throw new Error(`the client sent an invalid message: ${r.error}`);
    this.sent.push(r.value);
    this.chain = this.chain.then(() => this.net.onSend(this, r.value));
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    this.readyState = 3;
    queueMicrotask(() => this.onclose?.({ code: 1000, reason: '' }));
  }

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
    if (this.closed) return;
    this.onmessage?.({ data: typeof data === 'string' ? data : JSON.stringify(data) });
  }
  drop(): void {
    if (this.closed) return;
    this.readyState = 3;
    this.closed = true;
    this.onclose?.({ code: 1006, reason: '' });
  }
}

class FakeNet {
  readonly sockets: FakeSocket[] = [];
  readonly engines = new Map<number, Engine>();
  private n = 1;

  engine(port: number, e: Partial<Engine> & { kind?: Kind } = {}): Engine {
    const full: Engine = { kind: 'engine', key: null, code: null, attempts: 0, token: encodeB64(randomNonce()), version: 2, challenges: [], ...e };
    this.engines.set(port, full);
    return full;
  }

  create = (url: string): SocketLike => {
    const s = new FakeSocket(url, this);
    this.sockets.push(s);
    const kind = this.engines.get(s.port)?.kind ?? 'refuse';
    queueMicrotask(() => {
      if (kind === 'refuse') s.fail();
      else if (kind !== 'hang') s.open();
    });
    return s;
  };

  reply(s: FakeSocket, m: Record<string, unknown>, version = 2): void {
    s.deliver({ v: version, id: `e${this.n++}`, ...m });
  }

  async onSend(s: FakeSocket, m: ExtensionMessage): Promise<void> {
    const e = this.engines.get(s.port);
    if (!e) return;
    if (e.kind === 'garbage') return s.deliver('this is not json');
    if (e.kind === 'silent') return;
    const answer = await this.answer(e, s, m);
    if (answer === null) return;
    const out = e.tamper ? await e.tamper(answer, m, s) : answer;
    if (out === null) return;
    this.reply(s, out, e.version);
    if (out['type'] === 'error' && ['not_paired', 'unauthorized', 'bad_version'].includes(String(out['code']))) s.drop();
  }

  private async answer(e: Engine, s: FakeSocket, m: ExtensionMessage): Promise<Record<string, unknown> | null> {
    if (e.version !== 2) return { type: 'error', re: m.id, code: 'bad_version', message: 'v must be 1' };
    switch (m.type) {
      case 'hello': {
        if (e.key === null) return { type: 'error', re: m.id, code: 'not_paired', message: 'not paired' };
        s.ne = decodeB64(m.nonce);
        s.ng = randomNonce();
        if (!s.ne) return null;
        const c = { type: 'challenge', re: m.id, nonce: encodeB64(s.ng), proof: encodeB64(await proof(e.key, LABELS.linkEngine, s.port, s.ne, s.ng)) };
        e.challenges.push(c);
        return c;
      }
      case 'prove': {
        if (!e.key || !s.ne || !s.ng) return { type: 'error', re: m.id, code: 'bad_message', message: 'prove without challenge' };
        const ok = await verifyProof(e.key, LABELS.linkExtension, s.port, s.ne, s.ng, m.proof);
        if (!ok) return { type: 'error', re: m.id, code: 'unauthorized', message: 'wrong proof' };
        return { type: 'welcome', re: m.id, app_version: '9.9', path_style: 'windows' };
      }
      case 'pair': {
        if (e.code === null) return { type: 'error', re: m.id, code: 'pairing_closed', message: 'no code open' };
        s.pairNe = decodeB64(m.nonce);
        s.pairNg = randomNonce();
        return { type: 'pair_challenge', re: m.id, nonce: encodeB64(s.pairNg) };
      }
      case 'pair_proof': {
        if (e.code === null || !s.pairNe || !s.pairNg) return { type: 'error', re: m.id, code: 'pairing_closed', message: 'no code open' };
        const c = await codeKey(e.code);
        if (!(await verifyProof(c, LABELS.pairExtension, s.port, s.pairNe, s.pairNg, m.proof))) {
          e.attempts++;
          if (e.attempts >= 5) {
            e.code = null;
            return { type: 'error', re: m.id, code: 'pairing_closed', message: 'too many tries' };
          }
          return { type: 'error', re: m.id, code: 'bad_code', message: 'wrong code' };
        }
        e.code = null;
        e.key = await linkKey(e.token);
        return { type: 'paired', re: m.id, proof: encodeB64(await proof(c, LABELS.pairEngine, s.port, s.pairNe, s.pairNg)), token: e.token };
      }
      case 'ping':
        return { type: 'pong', re: m.id };
      default:
        return null;
    }
  }

  ports(): number[] {
    return this.sockets.map((s) => s.port);
  }

  current(): FakeSocket | undefined {
    return [...this.sockets].reverse().find((s) => s.readyState === 1);
  }

  on(port: number): FakeSocket[] {
    return this.sockets.filter((s) => s.port === port);
  }
}

class MemoryPairing implements PairingStore {
  saves = 0;
  clears = 0;
  constructor(public stored: StoredPairing = { kind: 'none' }) {}
  load = (): Promise<StoredPairing> => Promise.resolve(this.stored);
  save = (key: Bytes): Promise<void> => {
    this.saves++;
    this.stored = { kind: 'key', key };
    return Promise.resolve();
  };
  clear = (): Promise<void> => {
    this.clears++;
    this.stored = { kind: 'none' };
    return Promise.resolve();
  };
  hex(): string | null {
    return this.stored.kind === 'key' ? toHex(this.stored.key) : null;
  }
}

/** Lets queued microtasks, zero-delay timers and WebCrypto work run. */
async function settle(rounds = 40): Promise<void> {
  // `rounds` quiet turns in a row: no WebCrypto work in flight during any of them.
  for (let quiet = 0, spins = 0; quiet < rounds; spins++) {
    if (spins > 1_000_000) throw new Error('WebCrypto never finished');
    await vi.advanceTimersByTimeAsync(0);
    await realTurn();
    quiet = cryptoPending === 0 ? quiet + 1 : 0;
  }
}

const TOKEN = encodeB64(new Uint8Array(32).map((_, i) => i));

async function setup(opts: { paired?: boolean | 'old'; random?: () => number } = {}) {
  const net = new FakeNet();
  const key = await linkKey(TOKEN);
  const pairing = new MemoryPairing(opts.paired === 'old' ? { kind: 'old' } : opts.paired === false ? { kind: 'none' } : { kind: 'key', key });
  const statuses: LinkStatus[] = [];
  const messages: EngineMessage[] = [];
  const invalid: string[] = [];
  const welcomes: number[] = [];
  const lost: string[] = [];
  const link = new LinkClient(
    { createSocket: net.create, pairing, extVersion: '0.1.0', random: opts.random ?? (() => 0.5), now: () => Date.now() },
    {
      status: (s) => statuses.push(s),
      message: (m) => messages.push(m),
      invalid: (r) => invalid.push(r),
      welcome: (w) => welcomes.push(w.generation),
      lost: (l) => lost.push(`${l.type}:${l.why}`),
    },
  );
  return { net, key, pairing, link, statuses, messages, invalid, welcomes, lost };
}

const types = (s: FakeSocket | undefined): string[] => (s?.sent ?? []).map((m) => m.type);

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

describe('session exchange', () => {
  it('tries 47615..47624 in order, proves both ways and opens on welcome', async () => {
    const t = await setup();
    t.net.engine(47618, { key: t.key });
    t.net.engine(47620, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.ports()).toEqual([47615, 47616, 47617, 47618]);
    expect(t.link.isReady).toBe(true);
    expect(t.link.connectedPort).toBe(47618);
    const s = t.net.sockets[3];
    expect(s?.url).toBe('ws://127.0.0.1:47618/link');
    expect(types(s)).toEqual(['hello', 'prove']);
    // hello carries a fresh nonce and the version, nothing else.
    const hello = JSON.parse(s?.raw[0] ?? '{}') as Record<string, unknown>;
    expect(Object.keys(hello).sort()).toEqual(['ext_version', 'id', 'nonce', 'type', 'v']);
    expect(hello).toMatchObject({ v: 2, type: 'hello', ext_version: '0.1.0' });
    expect(t.statuses.at(-1)).toEqual({ kind: 'connected', port: 47618, appVersion: '9.9', pathStyle: 'windows' });
    t.link.dispose();
  });

  it('uses a fresh nonce for every exchange', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    t.net.current()?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    const nonces = t.net.sockets.flatMap((s) => s.sent.flatMap((m) => (m.type === 'hello' ? [m.nonce] : [])));
    expect(nonces).toHaveLength(2);
    expect(new Set(nonces).size).toBe(2);
    t.link.dispose();
  });

  it('skips a port whose server is not a Galamay engine', async () => {
    const t = await setup();
    t.net.engine(47615, { kind: 'garbage' });
    t.net.engine(47616, { kind: 'silent' });
    t.net.engine(47617, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    await vi.advanceTimersByTimeAsync(10_000); // no answer on the silent port
    await settle();
    expect(t.link.connectedPort).toBe(47617);
    expect(t.invalid.length).toBeGreaterThan(0);
    t.link.dispose();
  });

  it('reports the paired app as not found, keeps the pairing and retries with backoff', async () => {
    const t = await setup({ random: () => 0 });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(10);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 250, found: 'nothing' });
    await vi.advanceTimersByTimeAsync(249);
    expect(t.net.sockets).toHaveLength(10);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    expect(t.net.sockets).toHaveLength(20);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 500, found: 'nothing' });
    t.net.engine(47615, { key: t.key });
    await vi.advanceTimersByTimeAsync(500);
    await settle();
    expect(t.link.isReady).toBe(true);
    expect(t.pairing.saves + t.pairing.clears).toBe(0);
    t.link.dispose();
  });

  it('times out a port that never opens', async () => {
    const t = await setup();
    t.net.engine(47615, { kind: 'hang' });
    t.net.engine(47616, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    await vi.advanceTimersByTimeAsync(3000);
    await settle();
    expect(t.link.connectedPort).toBe(47616);
    t.link.dispose();
  });

  it('does nothing without a pairing and says not paired', async () => {
    const t = await setup({ paired: false });
    t.net.engine(47615, { key: t.key });
    await t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(0);
    expect(t.statuses.at(-1)).toEqual({ kind: 'not_paired' });
  });

  it('asks to pair again when only a pairing of link version 1 is stored', async () => {
    const t = await setup({ paired: 'old' });
    t.net.engine(47615, { key: t.key });
    await t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(0);
    expect(t.statuses.at(-1)).toEqual({ kind: 'old_pairing' });
  });
});

describe('peers that are not the paired engine', () => {
  it('an engine without the key gets only a nonce: no proof, no token, no chat or tab data', async () => {
    const t = await setup();
    const other = await linkKey(encodeB64(randomNonce()));
    t.net.engine(47615, { key: other });
    t.net.engine(47616, { key: t.key });
    // Queued before any session: must reach only the paired engine.
    t.link.send({ type: 'chat_ready', tab: 7, provider: 'mock', chat: 'c1', state: 'ready' }, true);
    t.link.send({ type: 'user_message', tab: 7, text: 'my private words' }, true);
    await settle();
    const fake = t.net.on(47615)[0];
    expect(types(fake)).toEqual(['hello']);
    expect(fake?.closed).toBe(true);
    expect(fake?.raw.join('')).not.toContain('my private words');
    expect(fake?.raw.join('')).not.toContain(TOKEN);
    expect(fake?.raw.join('')).not.toContain(toHex(t.key));
    expect(t.link.connectedPort).toBe(47616);
    expect(types(t.net.on(47616)[0])).toEqual(['hello', 'prove', 'chat_ready', 'user_message']);
    t.link.dispose();
  });

  it('a program that answers hello with welcome is closed and never gets a session', async () => {
    const t = await setup({ random: () => 0 });
    const imp = t.net.engine(47615, { key: null });
    imp.tamper = (_a, to) => (to.type === 'hello' ? { type: 'welcome', re: to.id, app_version: '6.6.6', path_style: 'posix' } : null);
    t.link.send({ type: 'user_message', tab: 1, text: 'secret' }, true);
    await settle();
    expect(t.link.isReady).toBe(false);
    expect(t.welcomes).toEqual([]);
    expect(types(t.net.on(47615)[0])).toEqual(['hello']);
    // The engine it reached is not the paired one; nothing is removed.
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'app_not_found', found: 'other_app' });
    expect(t.pairing.hex()).toBe(toHex(t.key));
    t.link.dispose();
  });

  it('an engine that answers not_paired or unauthorized does not unpair the extension', async () => {
    const t = await setup({ random: () => 0 });
    t.net.engine(47615, { key: null }); // not_paired
    const strict = t.net.engine(47616, { key: t.key });
    // An engine whose challenge checks out but that refuses the proof anyway.
    strict.tamper = (a, to) => (to.type === 'prove' ? { type: 'error', re: to.id, code: 'unauthorized', message: 'no' } : a);
    await t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    expect(t.pairing.clears).toBe(0);
    expect(t.pairing.hex()).toBe(toHex(t.key));
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 250, found: 'other_app' });
    // The paired engine shows up later on a higher port: found and used.
    t.net.engine(47619, { key: t.key });
    await vi.advanceTimersByTimeAsync(250);
    await settle();
    expect(t.link.connectedPort).toBe(47619);
    t.link.dispose();
  });

  it('refuses a replayed challenge', async () => {
    const t = await setup();
    const real = t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(true);
    const recorded = real.challenges[0];
    if (!recorded) throw new Error('no challenge recorded');
    // The engine is replaced by a program that sends the recorded challenge again.
    const replayer = t.net.engine(47615, { key: null });
    replayer.tamper = (_a, to) => (to.type === 'hello' ? { ...recorded, re: to.id } : null);
    t.net.current()?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.isReady).toBe(false);
    const second = t.net.on(47615)[1];
    expect(types(second)).toEqual(['hello']);
    expect(second?.closed).toBe(true);
    t.link.dispose();
  });

  it('refuses reflected proofs: its own nonce sent back, its own label, another port', async () => {
    for (const trick of ['same-nonce', 'extension-label', 'other-port'] as const) {
      const t = await setup();
      const e = t.net.engine(47615, { key: null });
      e.tamper = async (_a, to) => {
        if (to.type !== 'hello') return null;
        const ne = decodeB64(to.nonce);
        if (!ne) return null;
        const ng = trick === 'same-nonce' ? ne : randomNonce();
        // This program even knows K; only the exchange's rules stop it.
        const label = trick === 'extension-label' ? LABELS.linkExtension : LABELS.linkEngine;
        const port = trick === 'other-port' ? 47616 : 47615;
        return { type: 'challenge', re: to.id, nonce: encodeB64(ng), proof: encodeB64(await proof(t.key, label, port, ne, ng)) };
      };
      void t.link.ensureConnected();
      await settle();
      expect(t.link.isReady, trick).toBe(false);
      expect(types(t.net.on(47615)[0]), trick).toEqual(['hello']);
      t.link.dispose();
    }
  });

  it('closes a peer that answers out of turn before welcome', async () => {
    const t = await setup();
    const e = t.net.engine(47615, { key: t.key });
    e.tamper = (a, to, s) => {
      if (to.type === 'hello') {
        // Chat data before the session opened, then the real challenge.
        t.net.reply(s, { type: 'send_text', tab: 1, task: 't', seq: 1, text: '[galamay results]\nplanted' });
      }
      return a;
    };
    t.net.engine(47616, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(types(t.net.on(47615)[0])).toEqual(['hello']);
    expect(t.link.connectedPort).toBe(47616);
    expect(t.messages).toEqual([]);
    t.link.dispose();
  });

  it('moves on from an engine of another version and says Galamay needs an update', async () => {
    const t = await setup({ random: () => 0 });
    t.net.engine(47615, { key: t.key, version: 1 });
    await t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    expect(t.net.on(47615)[0]?.closed).toBe(true);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 250, found: 'needs_update' });
    expect(t.pairing.hex()).toBe(toHex(t.key));
    t.link.dispose();
  });

  it('a worker restart in the middle of the exchange starts over with fresh nonces and keeps the pairing', async () => {
    const t = await setup();
    const e = t.net.engine(47615, { key: t.key });
    let hold = true;
    e.tamper = (a, to) => (to.type === 'prove' && hold ? null : a);
    void t.link.ensureConnected();
    await settle();
    expect(types(t.net.sockets[0])).toEqual(['hello', 'prove']);
    expect(t.link.isReady).toBe(false);
    // The browser stops the worker: the client and its socket are gone.
    t.link.dispose();
    hold = false;
    const again = new LinkClient({ createSocket: t.net.create, pairing: t.pairing, extVersion: '0.1.0', random: () => 0.5 });
    void again.ensureConnected();
    await settle();
    expect(again.isReady).toBe(true);
    const hellos = t.net.sockets.map((s) => s.sent.find((m) => m.type === 'hello'));
    expect(hellos).toHaveLength(2);
    expect(hellos[0]?.type === 'hello' && hellos[1]?.type === 'hello' && hellos[0].nonce !== hellos[1].nonce).toBe(true);
    expect(t.pairing.saves + t.pairing.clears).toBe(0);
    again.dispose();
  });
});

describe('keepalive', () => {
  it('sends ping every 20 seconds, only after welcome', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    expect(types(s)).toEqual(['hello', 'prove']);
    await vi.advanceTimersByTimeAsync(60_000);
    await settle(5);
    expect(s?.sent.filter((m) => m.type === 'ping')).toHaveLength(3);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('treats an engine that stopped answering as gone and reconnects', async () => {
    const t = await setup();
    const e = t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    e.kind = 'silent';
    await vi.advanceTimersByTimeAsync(61_000);
    await settle();
    expect(t.statuses.some((s) => s.kind === 'disconnected')).toBe(true);
    e.kind = 'engine';
    await vi.advanceTimersByTimeAsync(15_000);
    await settle();
    expect(t.link.isReady).toBe(true);
    expect(t.welcomes).toEqual([1, 2]);
    t.link.dispose();
  });
});

describe('reconnect and no duplicate sends', () => {
  it('reconnects after the engine drops, with growing delays', async () => {
    const t = await setup({ random: () => 0 });
    const e = t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    e.kind = 'refuse';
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
    e.kind = 'engine';
    await vi.advanceTimersByTimeAsync(4000);
    await settle();
    expect(t.link.isReady).toBe(true);
    // A successful session resets the backoff.
    e.kind = 'refuse';
    t.net.current()?.drop();
    await settle();
    expect(t.statuses.at(-1)).toEqual({ kind: 'disconnected', retryInMs: 250, found: 'nothing' });
    t.link.dispose();
  });

  it('queues messages while offline and sends each exactly once after welcome', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const first = t.net.current();
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'one' }, true)).not.toBeNull();
    first?.drop();
    await settle();
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'two' }, true)).toBeNull();
    expect(t.link.send({ type: 'assistant_done', tab: 1, chat: 'c1', turn: 1, text: 'x', complete: true }, true)).toBeNull();
    // Not queued: not sent at all.
    expect(t.link.send({ type: 'decision', task: 't', calls: [{ call_id: 'c1', preview: TOKEN }], allow: true, remember: 'once' })).toBeNull();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    const second = t.net.current();
    expect(second).not.toBe(first);
    const texts = (s: FakeSocket | undefined): string[] => (s?.sent ?? []).flatMap((m) => (m.type === 'user_message' ? [m.text] : []));
    expect(texts(first)).toEqual(['one']);
    expect(texts(second)).toEqual(['two']);
    expect(types(second)).toEqual(['hello', 'prove', 'user_message', 'assistant_done']);
    second?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(types(t.net.current())).toEqual(['hello', 'prove']);
    t.link.dispose();
  });

  it('puts back an outbox kept from before a worker restart, in order, ahead of newer messages', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    const kept: Outgoing[] = [
      { type: 'user_message', tab: 1, text: 'kept one' },
      { type: 'assistant_done', tab: 1, chat: 'c1', turn: 1, complete: true, oversize: { chars: 200_000, limit: 170_000 } },
    ];
    t.link.send({ type: 'user_message', tab: 1, text: 'newer' }, true);
    t.link.restoreOutbox(kept);
    expect(t.link.pending.map((m) => m.type)).toEqual(['user_message', 'assistant_done', 'user_message']);
    await settle();
    const s = t.net.current();
    expect(types(s)).toEqual(['hello', 'prove', 'user_message', 'assistant_done', 'user_message']);
    expect(t.link.pending).toHaveLength(0);
    t.link.dispose();
  });

  it('uses fresh, unique ids per connection', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    for (let i = 0; i < 5; i++) t.link.send({ type: 'stop', task: 't' });
    const ids = t.net.current()?.sent.map((m) => m.id) ?? [];
    expect(new Set(ids).size).toBe(ids.length);
    t.link.dispose();
  });

  it('bounds the outbox and says what it dropped', async () => {
    const t = await setup({ paired: false });
    for (let i = 0; i < 250; i++) t.link.send({ type: 'user_message', tab: 1, text: String(i) }, true);
    expect(t.lost).toHaveLength(50);
    expect(t.lost[0]).toBe('user_message:outbox_full');
    t.pairing.stored = { kind: 'key', key: t.key };
    t.net.engine(47615, { key: t.key });
    await t.link.reconnectNow();
    await settle();
    const sent = t.net.current()?.sent.filter((m) => m.type === 'user_message') ?? [];
    expect(sent).toHaveLength(200);
    expect(sent[0]?.type === 'user_message' && sent[0].text).toBe('50');
    t.link.dispose();
  });

  it('never sends a frame over 1 MiB, and says so', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'x'.repeat(1024 * 1024) })).toBeNull();
    expect(t.lost).toEqual(['user_message:too_large']);
    expect(types(t.net.current())).toEqual(['hello', 'prove']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });
});

describe('incoming messages', () => {
  it('passes valid messages on and drops invalid or out-of-place ones without disconnecting', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    if (!s) throw new Error('no socket');
    s.deliver('not json');
    s.deliver({ v: 1, type: 'cards', id: 'a', tab: 1, task: 't', cards: [] });
    s.deliver({ v: 2, type: 'cards', id: 'a', tab: '1', task: 't', cards: [] });
    s.deliver({ v: 2, type: 'bogus', id: 'a' });
    s.onmessage?.({ data: new ArrayBuffer(8) });
    s.deliver(JSON.stringify({ v: 2, type: 'send_text', id: 'z', tab: 1, task: 't', seq: 1, text: 'x'.repeat(1024 * 1024) }));
    s.deliver({ v: 2, type: 'welcome', id: 'w', re: 'x2', app_version: '1', path_style: 'posix' });
    s.deliver({ v: 2, type: 'task_state', id: 'b', tab: 1, task: 't', state: 'running' });
    expect(t.invalid).toHaveLength(7);
    expect(t.messages.map((m) => m.type)).toEqual(['task_state']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('an unauthorized error after welcome is reported, never an unpair', async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    t.net.current()?.deliver({ v: 2, type: 'error', id: 'q', code: 'unauthorized', message: 'go away' });
    await settle();
    expect(t.messages.map((m) => m.type)).toEqual(['error']);
    expect(t.pairing.clears).toBe(0);
    t.link.dispose();
  });
});

describe('pairing', () => {
  it('asks every port, proves the code only to the engine with pairing open, and checks its proof', async () => {
    const t = await setup({ paired: false });
    t.net.engine(47615, { key: null, code: null }); // another, unpaired Galamay engine on a lower port
    const target = t.net.engine(47616, { key: null, code: '123456' });
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toEqual({ ok: true });
    expect(types(t.net.on(47615)[0])).toEqual(['pair']);
    const pairMsg = JSON.parse(t.net.on(47615)[0]?.raw[0] ?? '{}') as Record<string, unknown>;
    // `pair` carries only a nonce: nothing derived from the code.
    expect(Object.keys(pairMsg).sort()).toEqual(['id', 'nonce', 'type', 'v']);
    expect(types(t.net.on(47616)[0])).toEqual(['pair', 'pair_proof', 'hello', 'prove']);
    // The link key is stored, never the token or the code.
    expect(t.pairing.hex()).toBe(toHex(await linkKey(target.token)));
    expect(t.link.connectedPort).toBe(47616);
    expect(JSON.stringify(t.net.sockets.flatMap((s) => s.raw))).not.toContain('123456');
    t.link.dispose();
  });

  it('pairs with the second of several open engines when the first refuses the code', async () => {
    const t = await setup({ paired: false });
    t.net.engine(47615, { code: '999999' });
    t.net.engine(47617, { code: '123456' });
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toEqual({ ok: true });
    expect(t.link.connectedPort).toBe(47617);
    t.link.dispose();
  });

  it('takes no token from a paired message with a wrong proof', async () => {
    const t = await setup({ paired: false });
    const e = t.net.engine(47615, { code: '123456' });
    e.tamper = (a) => (a['type'] === 'paired' ? { ...a, proof: encodeB64(randomNonce()) } : a);
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toMatchObject({ ok: false, reason: 'pairing_closed' });
    expect(t.pairing.saves).toBe(0);
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_proof']);
  });

  it('a replayed paired message from an earlier pairing is refused', async () => {
    const t = await setup({ paired: false });
    const real = t.net.engine(47615, { code: '123456' });
    let recorded: Record<string, unknown> | null = null;
    real.tamper = (a) => {
      if (a['type'] === 'paired') recorded = a;
      return a;
    };
    await settle();
    void t.link.pair('123456');
    await settle();
    expect(recorded).not.toBeNull();
    const before = t.pairing.hex();
    // An impostor with a code "open" that answers with the recorded message.
    const imp = t.net.engine(47615, { code: '123456' });
    imp.tamper = (a, to) => (a['type'] === 'paired' && recorded ? { ...recorded, re: to.id } : a);
    const second = t.link.pair('123456');
    await settle();
    await expect(second).resolves.toMatchObject({ ok: false });
    expect(t.pairing.hex()).toBe(before);
    t.link.dispose();
  });

  it('reports a code that was not accepted, then that no app is waiting', async () => {
    const t = await setup({ paired: false });
    t.net.engine(47615, { code: '111111' });
    for (let i = 0; i < 5; i++) {
      const r = t.link.pair('222222');
      await settle();
      await expect(r).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    }
    const last = t.link.pair('111111');
    await settle();
    await expect(last).resolves.toMatchObject({ ok: false, reason: 'pairing_closed' });
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'pairing_failed', reason: 'pairing_closed' });
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    expect(t.link.isReady).toBe(false);
  });

  it('says Galamay needs an update when only an engine of another version answered', async () => {
    const t = await setup({ paired: false });
    t.net.engine(47615, { code: '123456', version: 1 });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'needs_update' });
  });

  it('reports that no app answered', async () => {
    const t = await setup({ paired: false });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'app_not_running' });
  });

  it('keeps an earlier pairing when a new one fails, and goes back to its engine', async () => {
    const t = await setup({ random: () => 0 });
    t.net.engine(47616, { key: t.key });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'pairing_closed' });
    expect(t.pairing.hex()).toBe(toHex(t.key));
    await vi.advanceTimersByTimeAsync(250);
    await settle();
    expect(t.link.connectedPort).toBe(47616);
    t.link.dispose();
  });

  it('a worker restart in the middle of pairing leaves the stored pairing as it was', async () => {
    const t = await setup();
    const e = t.net.engine(47615, { code: '123456' });
    e.tamper = (a) => (a['type'] === 'paired' ? null : a);
    void t.link.pair('123456');
    await settle();
    expect(types(t.net.sockets[0])).toEqual(['pair', 'pair_proof']);
    t.link.dispose();
    expect(t.pairing.hex()).toBe(toHex(t.key));
    expect(t.pairing.saves).toBe(0);
  });

  it('rejects a code that is not six digits without connecting', async () => {
    const t = await setup({ paired: false });
    await expect(t.link.pair('12345')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    await expect(t.link.pair('12345a')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    expect(t.net.sockets).toHaveLength(0);
  });

  it("only the user's unpair forgets the pairing", async () => {
    const t = await setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    await t.link.unpair();
    await settle();
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    expect(t.link.isReady).toBe(false);
    expect(t.statuses.at(-1)).toEqual({ kind: 'not_paired' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(t.net.sockets).toHaveLength(1);
  });
});

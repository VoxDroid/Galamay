/**
 * The link client against scripted engines that run the real exchanges of
 * protocol section 2 (CPace pairing with attempts counted as the engine
 * counts them, session proofs, nonces), so a client that skipped a check
 * would fail here.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  LinkClient,
  OUTBOX_MAX_BYTES,
  SYNC_TIMEOUT_MS,
  backoffDelay,
  type LinkStatus,
  type PairingStore,
  type SocketLike,
  type StoredPairing,
} from '../../src/background/link.ts';
import { LABELS, decodeB64, encodeB64, proof, randomNonce, toHex, verifyProof, type Bytes } from '../../src/shared/auth.ts';
import { CPaceParty, type PairingKeys } from '../../src/shared/cpace.ts';
import type { EngineMessage, ExtensionMessage, Outgoing } from '../../src/shared/protocol.ts';
import { utf8Length, validateExtensionMessage } from '../../src/shared/validate.ts';
import { REPLY_MAX_CHARS } from '../../src/shared/protocol.ts';
import { pairFailureWords } from '../../src/shared/pairing-words.ts';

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

/** The extension's origin in these tests (the one of the protocol vectors). */
const ORIGIN = 'chrome-extension://abcdefghijklmnopabcdefghijklmnop';

/** How one port behaves. `engine` runs the exchanges with its own state. */
interface Engine {
  kind: Kind;
  /** The link key it is paired with, or null. */
  key: Bytes | null;
  /** The open pairing code, or null. */
  code: string | null;
  /** Attempts started against the open code: counted when `pair_share` is read (section 2, step 5). */
  attempts: number;
  /** Answers `pair` with `busy` and closes, as a flooded engine does. */
  busy: boolean;
  /** The origin the engine sees on the connection. */
  origin: string;
  /** The `v` it speaks. */
  version: number;
  /** Changes what it would answer, for misbehaving engines. Return null to say nothing. */
  tamper?: ((answer: Record<string, unknown>, to: ExtensionMessage, s: FakeSocket) => Record<string, unknown> | null | Promise<Record<string, unknown> | null>) | undefined;
  /** Every `challenge` it sent. */
  challenges: Array<Record<string, unknown>>;
  /** How the last code ended, given as the cause of `pairing_closed` while no code is open. */
  ended: string;
  /** The connection whose pairing is pending (section 2, "Pending pairing"), or null. */
  pendingOn: FakeSocket | null;
  /**
   * What happens to the `prove` that would confirm a pending pairing:
   * answered as usual, refused, or the connection cut or left silent
   * before or after the engine stored the new key.
   */
  prove: 'normal' | 'unauthorized' | 'pairing_closed' | 'cut_before' | 'cut_after' | 'hang_before' | 'hang_after';
  /** Sends `synced` right after `welcome`, as an engine with no tasks does (section 3, "After welcome"). */
  sync: boolean;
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
  /** The engine's keys once it accepted the extension's share. */
  pairKeys: PairingKeys | null = null;
  /** The key of this connection's pending pairing, held until a right `prove`. */
  pendingKey: Bytes | null = null;
  /** How this connection's pending pairing ended without being confirmed. */
  pendingGone: string | null = null;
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
    this.net.ended(this);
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
    this.net.ended(this);
    this.onclose?.({ code: 1006, reason: '' });
  }
}

class FakeNet {
  readonly sockets: FakeSocket[] = [];
  readonly engines = new Map<number, Engine>();
  private n = 1;

  engine(port: number, e: Partial<Engine> & { kind?: Kind } = {}): Engine {
    const full: Engine = {
      kind: 'engine',
      key: null,
      code: null,
      attempts: 0,
      busy: false,
      origin: ORIGIN,
      version: 3,
      challenges: [],
      ended: 'none_open',
      pendingOn: null,
      prove: 'normal',
      sync: true,
      ...e,
    };
    this.engines.set(port, full);
    return full;
  }

  /** Ends the code of `e` with `cause`, as the engine does once. */
  private endCode(e: Engine, cause: string): void {
    e.code = null;
    e.ended = cause;
  }

  /** A connection ended: a pairing pending on it is dropped and its code ends as `unfinished`. */
  ended(s: FakeSocket): void {
    const e = this.engines.get(s.port);
    if (!e || e.pendingOn !== s) return;
    e.pendingOn = null;
    s.pendingKey = null;
    s.pendingGone = 'unfinished';
    this.endCode(e, 'unfinished');
  }

  /** Why `pair` or `pair_share` gets `pairing_closed` now, or null when the code takes it. */
  private closedNow(e: Engine): string | null {
    if (e.code === null) return e.ended;
    if (e.pendingOn !== null) return 'finishing';
    if (e.attempts >= 5) return 'all_started';
    return null;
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

  reply(s: FakeSocket, m: Record<string, unknown>, version = 3): void {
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
    if (out['type'] === 'welcome' && e.sync) this.reply(s, { type: 'synced', tasks: 0 }, e.version);
    // Section 3: these errors close the connection; `pairing_closed` after `pair` does not.
    const closing = ['not_paired', 'unauthorized', 'bad_version', 'busy', 'bad_code', 'bad_message'];
    if (out['type'] === 'error' && (closing.includes(String(out['code'])) || (out['code'] === 'pairing_closed' && m.type !== 'pair'))) s.drop();
  }

  private async answer(e: Engine, s: FakeSocket, m: ExtensionMessage): Promise<Record<string, unknown> | null> {
    if (e.version !== 3) return { type: 'error', re: m.id, code: 'bad_version', message: `v must be ${e.version}` };
    const closed = (re: string, cause: string): Record<string, unknown> => ({ type: 'error', re, code: 'pairing_closed', message: `closed: ${cause}`, cause });
    switch (m.type) {
      case 'hello': {
        if (s.pendingGone !== null) return closed(m.id, s.pendingGone);
        // The connection holding a pending pairing proves under the new key.
        const key = s.pendingKey ?? e.key;
        if (key === null) return { type: 'error', re: m.id, code: 'not_paired', message: 'not paired' };
        s.ne = decodeB64(m.nonce);
        s.ng = randomNonce();
        if (!s.ne) return null;
        const c = { type: 'challenge', re: m.id, nonce: encodeB64(s.ng), proof: encodeB64(await proof(key, LABELS.linkEngine, s.port, s.ne, s.ng)) };
        e.challenges.push(c);
        return c;
      }
      case 'prove': {
        if (s.pendingGone !== null) return closed(m.id, s.pendingGone);
        const pending = s.pendingKey;
        const key = pending ?? e.key;
        if (!key || !s.ne || !s.ng) return { type: 'error', re: m.id, code: 'bad_message', message: 'prove without challenge' };
        const ok = await verifyProof(key, LABELS.linkExtension, s.port, s.ne, s.ng, m.proof);
        if (pending) {
          const how = e.prove;
          if (how === 'cut_before' || how === 'hang_before') {
            if (how === 'cut_before') s.drop();
            return null;
          }
          if (how === 'unauthorized' || how === 'pairing_closed' || !ok) {
            // Dropped: nothing is stored, the code ends as unfinished.
            e.pendingOn = null;
            s.pendingKey = null;
            this.endCode(e, 'unfinished');
            return how === 'pairing_closed' ? closed(m.id, 'unfinished') : { type: 'error', re: m.id, code: 'unauthorized', message: 'wrong proof' };
          }
          // Confirmed: the new key replaces the stored one, the code ends as used.
          e.key = pending;
          e.pendingOn = null;
          s.pendingKey = null;
          this.endCode(e, 'used');
          if (how === 'cut_after' || how === 'hang_after') {
            if (how === 'cut_after') s.drop();
            return null;
          }
        } else if (!ok) return { type: 'error', re: m.id, code: 'unauthorized', message: 'wrong proof' };
        return { type: 'welcome', re: m.id, app_version: '9.9', path_style: 'windows' };
      }
      case 'pair': {
        if (e.busy) return { type: 'error', re: m.id, code: 'busy', message: 'too many pairing requests' };
        const why = this.closedNow(e);
        if (why !== null) return closed(m.id, why);
        s.pairNe = decodeB64(m.nonce);
        s.pairNg = randomNonce();
        return { type: 'pair_challenge', re: m.id, nonce: encodeB64(s.pairNg) };
      }
      case 'pair_share': {
        // The attempt counts as soon as the share is read, before anything is computed.
        const why = this.closedNow(e);
        if (why !== null || e.code === null || !s.pairNe || !s.pairNg) return closed(m.id, why ?? 'none_open');
        e.attempts++;
        const party = CPaceParty.start('engine', { code: e.code, origin: e.origin, port: s.port, ne: s.pairNe, ng: s.pairNg });
        const keys = party.finish(m.share);
        if (!keys) return { type: 'error', re: m.id, code: 'bad_message', message: 'share refused' };
        s.pairKeys = keys;
        return { type: 'pair_reply', re: m.id, share: party.share };
      }
      case 'pair_confirm': {
        const keys = s.pairKeys;
        if (!keys) return { type: 'error', re: m.id, code: 'bad_message', message: 'pair_confirm out of turn' };
        if (e.code === null) return closed(m.id, e.ended);
        if (!keys.checkPeerTag(m.confirm)) {
          if (e.attempts >= 5) {
            this.endCode(e, 'attempts');
            return closed(m.id, 'attempts');
          }
          return { type: 'error', re: m.id, code: 'bad_code', message: 'wrong code' };
        }
        // A right tag: the key is pending on this connection; nothing is stored yet.
        s.pendingKey = keys.linkKey;
        e.pendingOn = s;
        return { type: 'paired', re: m.id, confirm: keys.ownTag };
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
  adds = 0;
  drops = 0;
  constructor(public stored: StoredPairing = { kind: 'none' }) {}
  load = (): Promise<StoredPairing> => Promise.resolve(this.stored);
  save = (key: Bytes): Promise<void> => {
    this.saves++;
    this.stored = { kind: 'key', key };
    return Promise.resolve();
  };
  private put(key: Bytes | null, unconfirmed: Bytes[]): void {
    if (key) this.stored = unconfirmed.length > 0 ? { kind: 'key', key, unconfirmed } : { kind: 'key', key };
    else this.stored = unconfirmed.length > 0 ? { kind: 'unconfirmed', unconfirmed } : { kind: 'none' };
  }
  private parts(): [Bytes | null, Bytes[]] {
    const s = this.stored;
    if (s.kind === 'key') return [s.key, [...(s.unconfirmed ?? [])]];
    if (s.kind === 'unconfirmed') return [null, [...s.unconfirmed]];
    return [null, []];
  }
  addUnconfirmed = (key: Bytes): Promise<void> => {
    this.adds++;
    const [k, u] = this.parts();
    this.put(k, [...u.filter((x) => toHex(x) !== toHex(key)), key]);
    return Promise.resolve();
  };
  dropUnconfirmed = (key: Bytes): Promise<void> => {
    this.drops++;
    const [k, u] = this.parts();
    this.put(k, u.filter((x) => toHex(x) !== toHex(key)));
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
  /** The unconfirmed keys, in hex. */
  unconfirmedHex(): string[] {
    return this.parts()[1].map(toHex);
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

/**
 * Moves the fake clock `ms` forward in steps, letting WebCrypto finish after
 * each. One long `advanceTimersByTimeAsync` does not wait for WebCrypto, which
 * runs in real time: an exchange started early in the jump then ends at a fake
 * time that depends on how busy the machine is, and so do the retries after it.
 */
async function advance(ms: number, step = 50): Promise<void> {
  for (let left = ms; left > 0; left -= step) {
    await vi.advanceTimersByTimeAsync(Math.min(step, left));
    await settle();
  }
}

/** As `advance`, until `done` holds or `maxMs` has passed. */
async function advanceUntil(done: () => boolean, maxMs: number, step = 50): Promise<void> {
  for (let waited = 0; !done() && waited < maxMs; waited += step) await advance(step, step);
}

/** The longest a reconnect waits (the link's default `backoffCapMs`). */
const BACKOFF_CAP_MS = 30_000;

/** A value in the wire form of a preview. */
const PREVIEW = encodeB64(new Uint8Array(32).map((_, i) => i));

function setup(opts: { paired?: boolean | 'old'; random?: () => number } = {}) {
  const net = new FakeNet();
  const key = new Uint8Array(32).map((_, i) => 0xa0 + i);
  const pairing = new MemoryPairing(opts.paired === 'old' ? { kind: 'old' } : opts.paired === false ? { kind: 'none' } : { kind: 'key', key });
  const statuses: LinkStatus[] = [];
  const messages: EngineMessage[] = [];
  const invalid: string[] = [];
  const welcomes: number[] = [];
  const lost: string[] = [];
  /** The `tasks` of every `synced`, apart from the other messages. */
  const syncs: number[] = [];
  const link = new LinkClient(
    { createSocket: net.create, pairing, extVersion: '0.1.0', origin: ORIGIN, client: () => BROWSER, random: opts.random ?? (() => 0.5), now: () => Date.now() },
    {
      status: (s) => statuses.push(s),
      message: (m) => (m.type === 'synced' ? syncs.push(m.tasks) : messages.push(m)),
      invalid: (r) => invalid.push(r),
      welcome: (w) => welcomes.push(w.generation),
      lost: (l) => lost.push(`${l.type}:${l.why}`),
    },
  );
  return { net, key, pairing, link, statuses, messages, invalid, welcomes, lost, syncs };
}

/** The browser the tests' links report in `client_info`. */
const BROWSER = { browser: 'Brave', browser_version: '131', platform: 'Windows' } as const;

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
    const t = setup();
    t.net.engine(47618, { key: t.key });
    t.net.engine(47620, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.ports()).toEqual([47615, 47616, 47617, 47618]);
    expect(t.link.isReady).toBe(true);
    expect(t.link.connectedPort).toBe(47618);
    const s = t.net.sockets[3];
    expect(s?.url).toBe('ws://127.0.0.1:47618/link');
    expect(types(s)).toEqual(['hello', 'prove', 'client_info']);
    // hello carries a fresh nonce and the version, nothing else: nothing about the browser.
    const hello = JSON.parse(s?.raw[0] ?? '{}') as Record<string, unknown>;
    expect(Object.keys(hello).sort()).toEqual(['ext_version', 'id', 'nonce', 'say_now', 'type', 'v']);
    expect(hello).toMatchObject({ v: 3, type: 'hello', ext_version: '0.1.0' });
    expect(t.statuses.at(-1)).toEqual({ kind: 'connected', port: 47618, appVersion: '9.9', pathStyle: 'windows' });
    t.link.dispose();
  });

  it('uses a fresh nonce for every exchange', async () => {
    const t = setup();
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

  it('sends client_info once, right after welcome and before anything else the extension sends', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    // Queued before any session: it goes out after client_info, never before.
    t.link.send({ type: 'chat_ready', tab: 7, provider: 'mock', chat: 'c1', state: 'ready' }, true);
    await settle();
    const s = t.net.on(47615)[0];
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'chat_ready']);
    expect(t.link.isReady).toBe(true);
    const raw = JSON.parse(s?.raw[2] ?? '{}') as Record<string, unknown>;
    expect(Object.keys(raw).sort()).toEqual(['browser', 'browser_version', 'id', 'platform', 'type', 'v']);
    expect(raw).toMatchObject({ v: 3, type: 'client_info', ...BROWSER });
    // Sent again by nothing else: one per session, also when more messages follow.
    t.link.send({ type: 'user_message', tab: 7, text: 'hello' });
    await settle();
    expect(s?.sent.filter((m) => m.type === 'client_info')).toHaveLength(1);
    t.link.dispose();
  });

  it('leaves out a browser version or platform it could not read', async () => {
    const net = new FakeNet();
    const key = new Uint8Array(32).map((_, i) => 0xa0 + i);
    net.engine(47615, { key });
    const link = new LinkClient({ createSocket: net.create, pairing: new MemoryPairing({ kind: 'key', key }), extVersion: '0.1.0', origin: ORIGIN, client: () => ({ browser: 'Chromium' }) });
    void link.ensureConnected();
    await settle();
    const raw = JSON.parse(net.on(47615)[0]?.raw[2] ?? '{}') as Record<string, unknown>;
    expect(Object.keys(raw).sort()).toEqual(['browser', 'id', 'type', 'v']);
    link.dispose();
  });

  it('sends the sites list once, right after client_info, and nothing when the build has none', async () => {
    const net = new FakeNet();
    const key = new Uint8Array(32).map((_, i) => 0xa0 + i);
    net.engine(47615, { key });
    const sites = [{ id: 'chatgpt', name: 'ChatGPT', origins: ['https://chatgpt.com'], new_chat_url: 'https://chatgpt.com/' }];
    const link = new LinkClient({ createSocket: net.create, pairing: new MemoryPairing({ kind: 'key', key }), extVersion: '0.1.0', origin: ORIGIN, sites: () => sites });
    link.send({ type: 'chat_ready', tab: 7, provider: 'mock', chat: 'c1', state: 'ready' }, true);
    void link.ensureConnected();
    await settle();
    const s = net.on(47615)[0];
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'sites', 'chat_ready']);
    expect(s?.sent.find((m) => m.type === 'sites')).toMatchObject({ v: 3, type: 'sites', sites });
    link.dispose();
    // The default list is empty: no `sites` message at all.
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(types(t.net.on(47615)[0])).toEqual(['hello', 'prove', 'client_info']);
    t.link.dispose();
  });

  it('never sends client_info, or the browser, to an engine that does not prove itself', async () => {
    const wrongProof = async (_a: Record<string, unknown>, to: ExtensionMessage): Promise<Record<string, unknown> | null> => {
      if (to.type !== 'hello') return null;
      const ne = decodeB64(to.nonce);
      const ng = randomNonce();
      // Right label and port, but a key the extension does not hold.
      return { type: 'challenge', re: to.id, nonce: encodeB64(ng), proof: encodeB64(await proof(randomNonce(), LABELS.linkEngine, 47615, ne ?? ng, ng)) };
    };
    const cases: Array<[string, Partial<Engine>]> = [
      ['a wrong proof', { key: null, tamper: wrongProof }],
      ['welcome in answer to hello', { key: null, tamper: (_a, to) => (to.type === 'hello' ? { type: 'welcome', re: to.id, app_version: '6.6.6', path_style: 'posix' } : null) }],
      ['not_paired', { key: null }],
      ['garbage', { kind: 'garbage' }],
      ['silence', { kind: 'silent' }],
    ];
    for (const [name, engine] of cases) {
      const t = setup({ random: () => 0 });
      t.net.engine(47615, engine);
      void t.link.ensureConnected();
      await settle();
      await vi.advanceTimersByTimeAsync(10_000);
      await settle();
      const sent = t.net.sockets.flatMap((s) => s.sent);
      expect(sent.some((m) => m.type === 'client_info'), name).toBe(false);
      expect(t.net.sockets.map((s) => s.raw.join('')).join(''), name).not.toContain('Brave');
      expect(t.link.isReady, name).toBe(false);
      t.link.dispose();
    }
  });

  it('an engine that proves itself but never sends welcome is not told the browser either', async () => {
    const t = setup();
    const e = t.net.engine(47615, { key: t.key });
    e.tamper = (a, to) => (to.type === 'prove' ? null : a);
    void t.link.ensureConnected();
    await settle();
    expect(types(t.net.on(47615)[0])).toEqual(['hello', 'prove']);
    expect(t.link.isReady).toBe(false);
    t.link.dispose();
  });

  it('sends client_info again in the next session after a reconnect', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    t.net.current()?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.isReady).toBe(true);
    const first = t.net.on(47615)[0];
    const second = t.net.on(47615)[1];
    expect(types(first)).toEqual(['hello', 'prove', 'client_info']);
    expect(types(second)).toEqual(['hello', 'prove', 'client_info']);
    expect(second?.sent[2]).toMatchObject({ type: 'client_info', ...BROWSER });
    t.link.dispose();
  });

  it('skips a port whose server is not a Galamay engine', async () => {
    const t = setup();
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
    const t = setup({ random: () => 0 });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(10);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 250, found: 'nothing' });
    await vi.advanceTimersByTimeAsync(249);
    expect(t.net.sockets).toHaveLength(10);
    await vi.advanceTimersByTimeAsync(1);
    await settle();
    // The next one tries only the default port: a browser holds back a process whose WebSockets keep failing.
    expect(t.net.sockets).toHaveLength(11);
    expect(t.net.sockets.at(-1)?.port).toBe(47615);
    expect(t.statuses.at(-1)).toEqual({ kind: 'app_not_found', retryInMs: 500, found: 'nothing' });
    t.net.engine(47615, { key: t.key });
    await vi.advanceTimersByTimeAsync(500);
    await settle();
    expect(t.link.isReady).toBe(true);
    expect(t.pairing.saves + t.pairing.clears).toBe(0);
    t.link.dispose();
  });

  it('times out a port that never opens', async () => {
    const t = setup();
    t.net.engine(47615, { kind: 'hang' });
    t.net.engine(47616, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    // Longer than the 5 seconds a browser may hold a connection back.
    await vi.advanceTimersByTimeAsync(5500);
    await settle();
    expect(t.net.sockets).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(2500);
    await settle();
    expect(t.link.connectedPort).toBe(47616);
    t.link.dispose();
  });

  it('searches every port again after two minutes, or at once when asked to', async () => {
    const t = setup({ random: () => 0 });
    void t.link.ensureConnected();
    await settle();
    t.net.engine(47620, { key: t.key });
    await advance(60_000, 500);
    expect(t.link.isReady).toBe(false);
    expect(t.net.sockets.slice(10).every((s) => s.port === 47615)).toBe(true);
    await advance(66_000, 500);
    expect(t.link.connectedPort).toBe(47620);
    t.link.dispose();

    const u = setup({ random: () => 0 });
    void u.link.ensureConnected();
    await settle();
    u.net.engine(47620, { key: u.key });
    void u.link.reconnectNow();
    await settle();
    expect(u.link.connectedPort).toBe(47620);
    u.link.dispose();
  });

  it('starts with the port the app was last on', async () => {
    const t = setup({ random: () => 0 });
    t.net.engine(47618, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const before = t.net.sockets.length;
    t.net.current()?.drop();
    await vi.advanceTimersByTimeAsync(250);
    await settle();
    expect(t.link.connectedPort).toBe(47618);
    expect(t.net.sockets).toHaveLength(before + 1);
    t.link.dispose();
  });

  it('pairing does not wait for a search that is running', async () => {
    const t = setup();
    // The search for the old pairing hangs on the first port.
    const e = t.net.engine(47615, { kind: 'hang' });
    void t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(1);
    e.kind = 'engine';
    e.code = '123456';
    const paired = t.link.pair('123456');
    await settle();
    await expect(paired).resolves.toEqual({ ok: true });
    expect(t.link.connectedPort).toBe(47615);
    expect(t.net.sockets).toHaveLength(2);
    t.link.dispose();
  });

  it('unpairing ends a search that is running', async () => {
    const t = setup();
    t.net.engine(47615, { kind: 'hang' });
    t.net.engine(47616, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    await t.link.unpair();
    await advance(20_000, 500);
    expect(t.net.sockets).toHaveLength(1);
    expect(t.link.status).toEqual({ kind: 'not_paired' });
    t.link.dispose();
  });

  it('does nothing without a pairing and says not paired', async () => {
    const t = setup({ paired: false });
    t.net.engine(47615, { key: t.key });
    await t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(0);
    expect(t.statuses.at(-1)).toEqual({ kind: 'not_paired' });
  });

  it('asks to pair again when only a pairing of link version 1 is stored', async () => {
    const t = setup({ paired: 'old' });
    t.net.engine(47615, { key: t.key });
    await t.link.ensureConnected();
    await settle();
    expect(t.net.sockets).toHaveLength(0);
    expect(t.statuses.at(-1)).toEqual({ kind: 'old_pairing' });
  });
});

describe('peers that are not the paired engine', () => {
  it('an engine without the key gets only a nonce: no proof, no chat or tab data', async () => {
    const t = setup();
    const other = randomNonce();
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

    expect(fake?.raw.join('')).not.toContain(toHex(t.key));
    expect(t.link.connectedPort).toBe(47616);
    expect(types(t.net.on(47616)[0])).toEqual(['hello', 'prove', 'client_info', 'chat_ready', 'user_message']);
    t.link.dispose();
  });

  it('a program that answers hello with welcome is closed and never gets a session', async () => {
    const t = setup({ random: () => 0 });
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
    const t = setup({ random: () => 0 });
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
    const t = setup();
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
      const t = setup();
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
    const t = setup();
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
    const t = setup({ random: () => 0 });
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
    const t = setup();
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
    const again = new LinkClient({ createSocket: t.net.create, pairing: t.pairing, extVersion: '0.1.0', origin: ORIGIN, random: () => 0.5 });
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
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    expect(types(s)).toEqual(['hello', 'prove', 'client_info']);
    await vi.advanceTimersByTimeAsync(60_000);
    await settle(5);
    expect(s?.sent.filter((m) => m.type === 'ping')).toHaveLength(3);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('treats an engine that stopped answering as gone and reconnects', async () => {
    const t = setup();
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
    const t = setup({ random: () => 0 });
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
    const t = setup();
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
    expect(t.link.send({ type: 'decision', task: 't', calls: [{ call_id: 'c1', preview: PREVIEW }], allow: true, remember: 'once' })).toBeNull();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    const second = t.net.current();
    expect(second).not.toBe(first);
    const texts = (s: FakeSocket | undefined): string[] => (s?.sent ?? []).flatMap((m) => (m.type === 'user_message' ? [m.text] : []));
    expect(texts(first)).toEqual(['one']);
    expect(texts(second)).toEqual(['two']);
    expect(types(second)).toEqual(['hello', 'prove', 'client_info', 'user_message', 'assistant_done']);
    second?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(types(t.net.current())).toEqual(['hello', 'prove', 'client_info']);
    t.link.dispose();
  });

  it('puts back an outbox kept from before a worker restart, in order, ahead of newer messages', async () => {
    const t = setup();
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
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'user_message', 'assistant_done', 'user_message']);
    expect(t.link.pending).toHaveLength(0);
    t.link.dispose();
  });

  it('uses fresh, unique ids per connection', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    for (let i = 0; i < 5; i++) t.link.send({ type: 'stop', task: 't' });
    const ids = t.net.current()?.sent.map((m) => m.id) ?? [];
    expect(new Set(ids).size).toBe(ids.length);
    t.link.dispose();
  });

  it('bounds the outbox and says what it dropped', async () => {
    const t = setup({ paired: false });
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

  it('bounds the outbox by size, so the stored state stays within the session storage quota', () => {
    // 200 replies of 170,000 characters are some 34 MB; the session storage holds 10 MB in all.
    const t = setup({ paired: false });
    const text = 'x'.repeat(REPLY_MAX_CHARS);
    for (let i = 0; i < 200; i++) t.link.send({ type: 'assistant_done', tab: 1, chat: 'c1', turn: i + 1, text, complete: true }, true);
    const kept = t.link.pending;
    const bytes = kept.reduce((n, m) => n + utf8Length(JSON.stringify(m)), 0);
    expect(bytes).toBeLessThanOrEqual(OUTBOX_MAX_BYTES);
    expect(kept.length).toBe(Math.floor(OUTBOX_MAX_BYTES / utf8Length(JSON.stringify(kept[0]))));
    expect(t.lost).toHaveLength(200 - kept.length);
    expect(t.lost.every((l) => l === 'assistant_done:outbox_full')).toBe(true);
    // The newest are kept.
    const newest = kept.at(-1);
    expect(newest?.type === 'assistant_done' ? newest.turn : null).toBe(200);
    t.link.dispose();
  });

  it('never sends a frame over 1 MiB, and says so', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    expect(t.link.send({ type: 'user_message', tab: 1, text: 'x'.repeat(1024 * 1024) })).toBeNull();
    expect(t.lost).toEqual(['user_message:too_large']);
    expect(types(t.net.current())).toEqual(['hello', 'prove', 'client_info']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });
});

describe('incoming messages', () => {
  it('passes valid messages on and drops invalid or out-of-place ones without disconnecting', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    if (!s) throw new Error('no socket');
    s.deliver('not json');
    s.deliver({ v: 1, type: 'cards', id: 'a', tab: 1, task: 't', cards: [] });
    s.deliver({ v: 3, type: 'cards', id: 'a', tab: '1', task: 't', cards: [] });
    s.deliver({ v: 3, type: 'bogus', id: 'a' });
    s.onmessage?.({ data: new ArrayBuffer(8) });
    s.deliver(JSON.stringify({ v: 3, type: 'send_text', id: 'z', tab: 1, task: 't', seq: 1, text: 'x'.repeat(1024 * 1024) }));
    s.deliver({ v: 3, type: 'welcome', id: 'w', re: 'x2', app_version: '1', path_style: 'posix' });
    s.deliver({ v: 3, type: 'pair_reply', id: 'r', re: 'x2', share: PREVIEW });
    s.deliver({ v: 2, type: 'task_state', id: 'c', tab: 1, task: 't', state: 'running' });
    s.deliver({ v: 3, type: 'task_state', id: 'b', tab: 1, task: 't', state: 'running' });
    expect(t.invalid).toHaveLength(9);
    expect(t.messages.map((m) => m.type)).toEqual(['task_state']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it('an unauthorized error after welcome is reported, never an unpair', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key });
    void t.link.ensureConnected();
    await settle();
    t.net.current()?.deliver({ v: 3, type: 'error', id: 'q', code: 'unauthorized', message: 'go away' });
    await settle();
    expect(t.messages.map((m) => m.type)).toEqual(['error']);
    expect(t.pairing.clears).toBe(0);
    t.link.dispose();
  });
});

describe('after welcome, until synced (section 3)', () => {
  const decision: Outgoing = { type: 'decision', task: 't', calls: [{ call_id: 'c1', preview: PREVIEW }], allow: true, remember: 'once' };

  it('holds decision, stop and undo until synced, then sends those the caller keeps, in order', async () => {
    const t = setup();
    const e = t.net.engine(47615, { key: t.key, sync: false });
    t.link.send({ type: 'stop', task: 'gone' }, true);
    t.link.send({ type: 'user_message', tab: 1, text: 'hi' }, true);
    t.link.send({ type: 'stop', task: 't' }, true);
    await settle();
    const s = t.net.current();
    if (!s) throw new Error('no socket');
    expect(t.link.isReady).toBe(true);
    expect(t.link.isSynced).toBe(false);
    // Everything else goes out at once; the stops wait.
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'user_message']);
    expect(t.link.pending.map((m) => m.type)).toEqual(['stop', 'stop']);
    // Not queued: refused outright. Queued: kept.
    expect(t.link.send(decision)).toBeNull();
    expect(t.link.send({ type: 'undo', task: 't' })).toBeNull();
    expect(t.link.send({ type: 'chat_closed', tab: 2 })).not.toBeNull();
    // Releasing before synced does nothing.
    t.link.releaseHeld(() => true);
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'user_message', 'chat_closed']);
    // The engine restates a task, then ends with synced.
    t.net.reply(s, { type: 'task_state', tab: 1, task: 't', state: 'running' });
    t.net.reply(s, { type: 'synced', tasks: 1 });
    expect(t.syncs).toEqual([1]);
    expect(t.link.isSynced).toBe(true);
    expect(types(s)).toEqual(['hello', 'prove', 'client_info', 'user_message', 'chat_closed']);
    t.link.releaseHeld((m) => m.type !== 'stop' || m.task !== 'gone');
    expect(s.sent.slice(5)).toMatchObject([{ type: 'stop', task: 't' }]);
    expect(t.link.pending).toHaveLength(0);
    // From now on they go out at once.
    expect(t.link.send(decision)).not.toBeNull();
    expect(types(s).at(-1)).toBe('decision');
    e.sync = true;
    t.link.dispose();
  });

  it('takes only the mode, the settings, task states, cards and approvals before synced, and one synced per session', async () => {
    const t = setup();
    t.net.engine(47615, { key: t.key, sync: false });
    void t.link.ensureConnected();
    await settle();
    const s = t.net.current();
    if (!s) throw new Error('no socket');
    // The mode is the first message after welcome (section 3, "After welcome").
    t.net.reply(s, { type: 'mode', mode: 'auto' });
    // Then the attachment settings.
    t.net.reply(s, { type: 'settings', long_results_as_file: false, ai_attachments: true });
    t.net.reply(s, { type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' });
    t.net.reply(s, { type: 'cards', tab: 1, task: 't', cards: [] });
    t.net.reply(s, { type: 'send_text', tab: 1, task: 't', seq: 1, text: '[galamay results]\nearly' });
    t.net.reply(s, { type: 'instructions', tab: 1, text: '[galamay instructions]\nearly' });
    t.net.reply(s, { type: 'error', code: 'internal', message: 'early' });
    expect(t.messages.map((m) => m.type)).toEqual(['mode', 'settings', 'task_state', 'cards']);
    expect(t.invalid).toEqual(['send_text before synced', 'instructions before synced', 'error before synced']);
    t.net.reply(s, { type: 'synced', tasks: 1 });
    t.net.reply(s, { type: 'synced', tasks: 1 });
    t.net.reply(s, { type: 'instructions', tab: 1, text: '[galamay instructions]\nnow' });
    expect(t.syncs).toEqual([1]);
    expect(t.invalid.at(-1)).toBe('a second synced in one session');
    expect(t.messages.map((m) => m.type)).toEqual(['mode', 'settings', 'task_state', 'cards', 'instructions']);
    expect(t.link.isReady).toBe(true);
    t.link.dispose();
  });

  it(`treats a session without synced within ${SYNC_TIMEOUT_MS / 1000} seconds as failed and connects again`, async () => {
    const t = setup();
    const e = t.net.engine(47615, { key: t.key, sync: false });
    void t.link.ensureConnected();
    await settle();
    const first = t.net.current();
    expect(t.welcomes).toEqual([1]);
    await vi.advanceTimersByTimeAsync(SYNC_TIMEOUT_MS - 100);
    await settle();
    expect(t.net.current()).toBe(first);
    e.sync = true;
    await vi.advanceTimersByTimeAsync(200);
    await settle();
    expect(first?.closed).toBe(true);
    expect(t.statuses.some((s) => s.kind === 'disconnected')).toBe(true);
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.welcomes).toEqual([1, 2]);
    expect(t.link.isSynced).toBe(true);
    // A synced session is not cut off later.
    await vi.advanceTimersByTimeAsync(SYNC_TIMEOUT_MS * 2);
    await settle();
    expect(t.welcomes).toEqual([1, 2]);
    t.link.dispose();
  });
});

describe('pairing', () => {
  /** Every message of `type` the extension sent to `port`, over all connections. */
  const sentTo = (t: ReturnType<typeof setup>, port: number, type: string): ExtensionMessage[] =>
    t.net.on(port).flatMap((s) => s.sent.filter((m) => m.type === type));

  /**
   * A program posing as an engine with pairing open that does not know the
   * code: it plays its side of CPace with a guess, and whatever the
   * extension's tag, answers `paired` with its own tag.
   */
  function impostor(t: ReturnType<typeof setup>, port: number, guess: string): { tags: Array<{ tag: string; rightForGuess: boolean }> } {
    const seen = { tags: [] as Array<{ tag: string; rightForGuess: boolean }> };
    const e = t.net.engine(port, { code: guess });
    e.tamper = (a, to, s) => {
      if (to.type !== 'pair_confirm') return a;
      seen.tags.push({ tag: to.confirm, rightForGuess: s.pairKeys?.checkPeerTag(to.confirm) ?? false });
      return { type: 'paired', re: to.id, confirm: s.pairKeys?.ownTag ?? encodeB64(new Uint8Array(64)) };
    };
    return seen;
  }

  it('asks every port, runs the exchange only with the engine with pairing open, and checks its tag', async () => {
    const t = setup({ paired: false });
    t.net.engine(47615, { key: null, code: null }); // another, unpaired Galamay engine on a lower port
    const target = t.net.engine(47616, { key: null, code: '123456' });
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toEqual({ ok: true });
    expect(types(t.net.on(47615)[0])).toEqual(['pair']);
    const pairMsg = JSON.parse(t.net.on(47615)[0]?.raw[0] ?? '{}') as Record<string, unknown>;
    // `pair` carries only a nonce: nothing derived from the code.
    expect(Object.keys(pairMsg).sort()).toEqual(['id', 'nonce', 'type', 'v']);
    expect(types(t.net.on(47616)[0])).toEqual(['pair', 'pair_share', 'pair_confirm', 'hello', 'prove', 'client_info']);
    // Both sides computed the same K; only K is stored, never the code.
    expect(target.key).not.toBeNull();
    expect(t.pairing.hex()).toBe(toHex(target.key ?? new Uint8Array()));
    expect(t.link.connectedPort).toBe(47616);
    expect(target.attempts).toBe(1);
    // The key was unconfirmed for the moment between prove and welcome, then the pairing.
    expect(t.pairing.adds).toBe(1);
    expect(t.pairing.stored).toEqual({ kind: 'key', key: target.key });
    expect(JSON.stringify(t.net.sockets.flatMap((s) => s.raw))).not.toContain('123456');
    t.link.dispose();
  });

  it('refuses a wrong code with one exchange on that port and stores nothing', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: '111111' });
    const r = t.link.pair('222222');
    await settle();
    await expect(r).resolves.toEqual({ ok: false, reason: 'bad_code', message: 'The code was not accepted. Check the code the Galamay app shows.' });
    expect(t.net.on(47615)).toHaveLength(1);
    expect(sentTo(t, 47615, 'pair_share')).toHaveLength(1);
    expect(sentTo(t, 47615, 'pair_confirm')).toHaveLength(1);
    expect(e.attempts).toBe(1);
    expect(e.key).toBeNull();
    expect(t.pairing.saves).toBe(0);
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'pairing_failed', reason: 'bad_code' });
  });

  it('two engines with pairing open: the first with the right code pairs, the second gets nothing', async () => {
    const t = setup({ paired: false });
    const first = t.net.engine(47615, { code: '123456' });
    const second = t.net.engine(47616, { code: '123456' });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toEqual({ ok: true });
    expect(t.link.connectedPort).toBe(47615);
    expect(t.net.on(47616)).toHaveLength(0);
    expect(first.attempts).toBe(1);
    expect(second.attempts).toBe(0);
    t.link.dispose();
  });

  it('two engines with pairing open: the first refuses the code, the second pairs, each gets one exchange', async () => {
    const t = setup({ paired: false });
    const first = t.net.engine(47615, { code: '999999' });
    const second = t.net.engine(47617, { code: '123456' });
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toEqual({ ok: true });
    expect(t.link.connectedPort).toBe(47617);
    expect(first.attempts).toBe(1);
    expect(second.attempts).toBe(1);
    // Each port had its own nonce and share; nothing from the first exchange was reused.
    const [a, b] = [sentTo(t, 47615, 'pair_share')[0], sentTo(t, 47617, 'pair_share')[0]];
    expect(a?.type === 'pair_share' && b?.type === 'pair_share' && a.share !== b.share).toBe(true);
    const [na, nb] = [sentTo(t, 47615, 'pair')[0], sentTo(t, 47617, 'pair')[0]];
    expect(na?.type === 'pair' && nb?.type === 'pair' && na.nonce !== nb.nonce).toBe(true);
    t.link.dispose();
  });

  it('a program that answers the challenge and a share but cannot confirm gets one guess and no key', async () => {
    const t = setup({ paired: false });
    const seen = impostor(t, 47615, '000000');
    const r = t.link.pair('123456');
    await settle();
    // Section 2, "If no port pairs", item 3: it failed the pairing check.
    await expect(r).resolves.toEqual({
      ok: false,
      reason: 'failed_check',
      message:
        'Pairing did not complete: a program on this computer answered for Galamay but failed the pairing check, so nothing was paired with it. Start pairing in the Galamay app again. If this keeps happening, look for programs you do not know.',
    });
    expect(t.pairing.saves).toBe(0);
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    // One exchange on that port, no second try with the same code.
    expect(t.net.on(47615)).toHaveLength(1);
    expect(sentTo(t, 47615, 'pair_share')).toHaveLength(1);
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share', 'pair_confirm']);
    expect(t.net.on(47615)[0]?.closed).toBe(true);
    // The tag it got answers exactly one question: was its guess the code? It was not.
    expect(seen.tags).toEqual([{ tag: expect.any(String) as string, rightForGuess: false }]);
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'pairing_failed', reason: 'failed_check' });
  });

  it('a program that guessed the code would pass its one check, which is why it gets only one', async () => {
    const t = setup({ paired: false });
    const seen = impostor(t, 47615, '123456');
    const r = t.link.pair('123456');
    await settle();
    // The program's tag is right, so the extension pairs with it: the price of a correct guess, 1 in 10^6.
    await expect(r).resolves.toEqual({ ok: true });
    expect(seen.tags.map((s) => s.rightForGuess)).toEqual([true]);
    t.link.dispose();
  });

  it('refuses its own share sent back, and its own nonce sent back, before sending any tag', async () => {
    for (const trick of ['share', 'nonce'] as const) {
      const t = setup({ paired: false });
      const e = t.net.engine(47615, { code: '123456' });
      e.tamper = (a, to) => {
        if (trick === 'share' && to.type === 'pair_share') return { type: 'pair_reply', re: to.id, share: to.share };
        if (trick === 'nonce' && to.type === 'pair') return { type: 'pair_challenge', re: to.id, nonce: to.nonce };
        return a;
      };
      const r = t.link.pair('123456');
      await settle();
      await expect(r, trick).resolves.toMatchObject({ ok: false });
      expect(sentTo(t, 47615, 'pair_confirm'), trick).toHaveLength(0);
      expect(t.net.on(47615)[0]?.closed, trick).toBe(true);
      expect(t.pairing.saves, trick).toBe(0);
      if (trick === 'nonce') expect(sentTo(t, 47615, 'pair_share')).toHaveLength(0);
    }
  });

  it('refuses invalid, non-canonical and identity shares without sending a tag', async () => {
    const refused = [
      'A'.repeat(43), // the identity
      '_________________________________________38', // a field element above p
      'wL8rG8GQqV9FdJYJt6TUlgWz8zPif4EGou2UOXcVAY4', // the high bit set
      'KzxrjE84AOeu9oZAJbTteb1ZkRfkJ8Qb1H2T1lS0pRw', // not a valid point
    ];
    for (const share of refused) {
      const t = setup({ paired: false });
      const e = t.net.engine(47615, { code: '123456' });
      e.tamper = (a) => (a['type'] === 'pair_reply' ? { ...a, share } : a);
      const r = t.link.pair('123456');
      await settle();
      await expect(r, share).resolves.toMatchObject({ ok: false, reason: 'failed_check' });
      expect(types(t.net.on(47615)[0]), share).toEqual(['pair', 'pair_share']);
      expect(t.net.on(47615)[0]?.closed, share).toBe(true);
      expect(t.pairing.saves, share).toBe(0);
    }
  });

  it('bad_message after the share: the peer failed the pairing check, and the port is spent for this code', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: '123456' });
    e.tamper = (a, to) => (to.type === 'pair_share' ? { type: 'error', re: to.id, code: 'bad_message', message: 'share refused' } : a);
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'failed_check' });
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share']);
    e.tamper = undefined;
    const again = t.link.pair('123456');
    await settle();
    await expect(again).resolves.toMatchObject({ ok: false, reason: 'failed_check' });
    expect(t.net.on(47615)).toHaveLength(1);
    t.link.dispose();
  });

  it('internal after the share: the app had a problem, the code is not called wrong, and the same code can be tried again', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: '123456' });
    e.tamper = (a, to) => (to.type === 'pair_share' ? { type: 'error', re: to.id, code: 'internal', message: 'no random numbers' } : a);
    const r = t.link.pair('123456');
    await settle();
    const first = await r;
    expect(first).toMatchObject({ ok: false, reason: 'app_problem' });
    expect(!first.ok && first.message).toBe(pairFailureWords('app_problem'));
    expect(!first.ok && first.message).not.toContain('not accepted');
    expect(t.pairing.saves).toBe(0);
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share']);
    // The port is not spent: the same code goes there again, and pairs.
    e.tamper = undefined;
    const again = t.link.pair('123456');
    await settle();
    await expect(again).resolves.toMatchObject({ ok: true });
    expect(t.net.on(47615).length).toBeGreaterThan(1);
    t.link.dispose();
  });

  it('keeps nothing from a paired message with a wrong tag', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: '123456' });
    e.tamper = (a) => (a['type'] === 'paired' ? { ...a, confirm: encodeB64(crypto.getRandomValues(new Uint8Array(64))) } : a);
    const result = t.link.pair('123456');
    await settle();
    await expect(result).resolves.toMatchObject({ ok: false, reason: 'failed_check' });
    expect(t.pairing.saves).toBe(0);
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share', 'pair_confirm']);
    // No hello: the session never starts on an exchange that did not end with a right tag.
    expect(sentTo(t, 47615, 'hello')).toHaveLength(0);
  });

  it('refuses a replay of a recorded exchange', async () => {
    const t = setup({ paired: false });
    const real = t.net.engine(47615, { code: '123456' });
    const recorded: Record<string, Record<string, unknown>> = {};
    real.tamper = (a) => {
      recorded[String(a['type'])] = a;
      return a;
    };
    void t.link.pair('123456');
    await settle();
    expect(Object.keys(recorded)).toEqual(expect.arrayContaining(['pair_challenge', 'pair_reply', 'paired']));
    const before = t.pairing.hex();
    t.link.dispose();
    // A program on the same port that sends the recorded answers again, in order.
    const t2 = setup({ paired: false });
    t2.pairing.stored = t.pairing.stored;
    const replayer = t2.net.engine(47615, { code: null });
    replayer.tamper = (_a, to) => {
      const kind = to.type === 'pair' ? 'pair_challenge' : to.type === 'pair_share' ? 'pair_reply' : to.type === 'pair_confirm' ? 'paired' : '';
      const r = recorded[kind];
      return r ? { ...r, re: to.id } : null;
    };
    const second = t2.link.pair('123456');
    await settle();
    await expect(second).resolves.toMatchObject({ ok: false, reason: 'failed_check' });
    expect(t2.pairing.hex()).toBe(before);
    expect(t2.pairing.saves).toBe(0);
    expect(sentTo(t2, 47615, 'hello')).toHaveLength(0);
    t2.link.dispose();
  });

  it('moves past a busy engine, and says the app is busy when no port works', async () => {
    const t = setup({ paired: false });
    t.net.engine(47615, { busy: true, code: '123456' });
    t.net.engine(47616, { code: '123456' });
    const ok = t.link.pair('123456');
    await settle();
    await expect(ok).resolves.toEqual({ ok: true });
    expect(types(t.net.on(47615)[0])).toEqual(['pair']);
    expect(t.net.on(47615)[0]?.closed).toBe(true);
    t.link.dispose();

    const u = setup({ paired: false });
    const flooded = u.net.engine(47615, { busy: true, code: '123456' });
    const r = u.link.pair('123456');
    await settle();
    await expect(r).resolves.toEqual({
      ok: false,
      reason: 'busy',
      message: 'The Galamay app is handling other pairing attempts. Wait a few seconds and try again.',
    });
    expect(flooded.attempts).toBe(0);
  });

  it('a connection closed in the middle of the exchange leaks nothing the next port could use', async () => {
    const t = setup({ paired: false });
    // The reviewer's case: the engine's connection is cut right after the share arrives ...
    const evicted = t.net.engine(47615, { code: '123456' });
    evicted.tamper = (a, to, s) => {
      if (to.type === 'pair_share') {
        s.drop();
        return null;
      }
      return a;
    };
    // ... and a program waits on the next port, posing as an engine with pairing open.
    const seen = impostor(t, 47616, '000000');
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'incomplete' });
    // The cut exchange: no tag was ever sent on it, and it was not tried again.
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share']);
    expect(t.net.on(47615)).toHaveLength(1);
    // The next port got its own nonce and share, nothing of the cut exchange, and a tag only after its own share.
    const cut = t.net.on(47615)[0]?.raw.join('\n') ?? '';
    const next = t.net.on(47616)[0];
    expect(types(next)).toEqual(['pair', 'pair_share', 'pair_confirm']);
    for (const m of next?.sent ?? []) {
      for (const value of Object.values(m)) {
        if (typeof value === 'string' && value.length >= 43) expect(cut).not.toContain(value);
      }
    }
    // What the program learnt answers only whether its own guess was the code.
    expect(seen.tags.map((s) => s.rightForGuess)).toEqual([false]);
    expect(t.pairing.saves).toBe(0);
  });

  it('reports a code that was not accepted, then why the code no longer works', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: '111111' });
    for (let i = 0; i < 4; i++) {
      const r = t.link.pair('222222');
      await settle();
      await expect(r).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    }
    // The fifth wrong tag voids the code: `pairing_closed` with its cause, worded for that cause.
    const fifth = t.link.pair('222222');
    await settle();
    await expect(fifth).resolves.toEqual({
      ok: false,
      reason: 'pairing_closed',
      cause: 'attempts',
      message: 'Too many tries with this code failed, so it no longer works. Start pairing in the Galamay app again for a new code.',
    });
    expect(e.attempts).toBe(5);
    expect(e.code).toBeNull();
    const last = t.link.pair('111111');
    await settle();
    // Now `pair` itself is answered `pairing_closed`, with how the code ended.
    await expect(last).resolves.toMatchObject({ ok: false, reason: 'pairing_closed', cause: 'attempts' });
    expect(t.statuses.at(-1)).toMatchObject({ kind: 'pairing_failed', reason: 'pairing_closed', cause: 'attempts' });
    expect(t.pairing.stored).toEqual({ kind: 'none' });
    expect(t.link.isReady).toBe(false);
  });

  it('says Galamay needs an update when only an engine of another version answered', async () => {
    const t = setup({ paired: false });
    t.net.engine(47615, { code: '123456', version: 2 });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'needs_update' });
    expect(sentTo(t, 47615, 'pair_share')).toHaveLength(0);
  });

  it('says no app is waiting when nothing answered', async () => {
    const t = setup({ paired: false });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toEqual({
      ok: false,
      reason: 'pairing_closed',
      cause: 'none_open',
      message: 'No Galamay app is waiting for a code. Start pairing in the Galamay app.',
    });
  });

  it('keeps an earlier pairing when a new one fails, and goes back to its engine', async () => {
    const t = setup({ random: () => 0 });
    t.net.engine(47616, { key: t.key });
    const r = t.link.pair('123456');
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'pairing_closed', cause: 'none_open' });
    expect(t.pairing.hex()).toBe(toHex(t.key));
    await vi.advanceTimersByTimeAsync(250);
    await settle();
    expect(t.link.connectedPort).toBe(47616);
    t.link.dispose();
  });

  it('a worker restart in the middle of the exchange stores nothing and does not try the code again', async () => {
    for (const held of ['pair_reply', 'paired'] as const) {
      for (const paired of [false, true]) {
        const t = setup({ paired });
        const e = t.net.engine(47615, { code: '123456' });
        e.tamper = (a) => (a['type'] === held ? null : a);
        void t.link.pair('123456');
        await settle();
        const sent = held === 'pair_reply' ? ['pair', 'pair_share'] : ['pair', 'pair_share', 'pair_confirm'];
        expect(types(t.net.sockets[0])).toEqual(sent);
        // The browser stops the worker: the client, its socket and the exchange are gone.
        t.link.dispose();
        expect(t.pairing.saves).toBe(0);
        expect(t.pairing.hex()).toBe(paired ? toHex(t.key) : null);
        // The new worker knows no code: it never sends another share for it.
        const again = new LinkClient({ createSocket: t.net.create, pairing: t.pairing, extVersion: '0.1.0', origin: ORIGIN, random: () => 0.5 });
        void again.ensureConnected();
        await settle();
        expect(t.net.sockets.flatMap((s) => s.sent).filter((m) => m.type === 'pair_share')).toHaveLength(1);
        expect(e.attempts).toBe(1);
        if (!paired) expect(again.status).toEqual({ kind: 'not_paired' });
        again.dispose();
      }
    }
  });

  it('rejects a code that is not six digits without connecting', async () => {
    const t = setup({ paired: false });
    await expect(t.link.pair('12345')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    await expect(t.link.pair('12345a')).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    expect(t.net.sockets).toHaveLength(0);
  });

  it("only the user's unpair forgets the pairing", async () => {
    const t = setup();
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

describe('pending pairing and the two-key check (section 2)', () => {
  const CODE = '123456';
  const INCOMPLETE = 'Pairing did not complete. Start pairing in the Galamay app again and type the new code.';
  const sentTo = (t: ReturnType<typeof setup>, port: number, type: string): ExtensionMessage[] =>
    t.net.on(port).flatMap((s) => s.sent.filter((m) => m.type === type));
  const restart = (t: ReturnType<typeof setup>): LinkClient =>
    new LinkClient({ createSocket: t.net.create, pairing: t.pairing, extVersion: '0.1.0', origin: ORIGIN, random: () => 0 });

  /** An engine paired with the earlier key `t.key`, with a code open. */
  const pairedEngine = (t: ReturnType<typeof setup>, over: Partial<Engine> = {}): Engine => t.net.engine(47615, { key: t.key, code: CODE, ...over });

  it('keeps the new key only on welcome; until then the earlier pairing is the one stored', async () => {
    const t = setup();
    const e = pairedEngine(t);
    const seen: Record<string, StoredPairing> = {};
    e.tamper = (a, to) => {
      seen[to.type] = t.pairing.stored;
      return a;
    };
    const r = t.link.pair(CODE);
    await settle();
    await expect(r).resolves.toEqual({ ok: true });
    const newKey = e.key ?? new Uint8Array();
    expect(toHex(newKey)).not.toBe(toHex(t.key));
    // `paired` changed nothing; right before `prove` the new key was written beside the earlier one, unconfirmed.
    expect(seen['hello']).toEqual({ kind: 'key', key: t.key });
    expect(seen['prove']).toEqual({ kind: 'key', key: t.key, unconfirmed: [newKey] });
    // `welcome`: the new key alone.
    expect(t.pairing.stored).toEqual({ kind: 'key', key: newKey });
    expect(types(t.net.on(47615)[0])).toEqual(['pair', 'pair_share', 'pair_confirm', 'hello', 'prove', 'client_info']);
    expect(e.ended).toBe('used');
    expect(t.link.connectedPort).toBe(47615);
    t.link.dispose();
  });

  it('after a right paired, anything but welcome before prove: pairing did not complete, the earlier pairing stays, no other port is tried', async () => {
    const cases: Array<[string, (e: Engine) => void]> = [
      [
        'closed before the challenge',
        (e) => {
          e.tamper = (a, to, s) => {
            if (to.type !== 'hello') return a;
            s.drop();
            return null;
          };
        },
      ],
      ['no answer to hello', (e) => (e.tamper = (a, to) => (to.type === 'hello' ? null : a))],
      ['a challenge wrong under the new key', (e) => (e.tamper = (a) => (a['type'] === 'challenge' ? { ...a, proof: encodeB64(new Uint8Array(32).fill(7)) } : a))],
      [
        'pairing_closed to hello',
        (e) => (e.tamper = (a, to) => (to.type === 'hello' ? { type: 'error', re: to.id, code: 'pairing_closed', message: 'gone', cause: 'unfinished' } : a)),
      ],
      ['not_paired to hello', (e) => (e.tamper = (a, to) => (to.type === 'hello' ? { type: 'error', re: to.id, code: 'not_paired', message: 'no' } : a))],
    ];
    for (const [name, arrange] of cases) {
      const t = setup({ random: () => 0 });
      const e = pairedEngine(t);
      const other = t.net.engine(47616, { code: CODE });
      arrange(e);
      const r = t.link.pair(CODE);
      await settle();
      // The earlier pairing is retried meanwhile, with a backoff that grows with every failed try.
      await advance(10_000);
      await expect(r, name).resolves.toEqual({ ok: false, reason: 'incomplete', message: INCOMPLETE });
      expect(sentTo(t, 47615, 'prove'), name).toHaveLength(0);
      // Nothing new was ever written: the earlier key is the pairing on both sides.
      expect(t.pairing.adds, name).toBe(0);
      expect(t.pairing.stored, name).toEqual({ kind: 'key', key: t.key });
      expect(e.key, name).toEqual(t.key);
      expect(e.ended, name).toBe('unfinished');
      // Stop: the code goes to no other port.
      expect(other.attempts, name).toBe(0);
      expect(t.net.on(47616).flatMap((s) => s.sent).filter((m) => m.type !== 'hello' && m.type !== 'prove'), name).toEqual([]);
      // And the earlier pairing is looked for again, as before: found at the next retry, at most a full backoff away.
      e.tamper = undefined;
      await advanceUntil(() => t.link.connectedPort === 47615, BACKOFF_CAP_MS);
      expect(t.link.connectedPort, name).toBe(47615);
      t.link.dispose();
    }
  });

  it('unauthorized or pairing_closed after prove: the engine kept nothing, so the new key is dropped again', async () => {
    for (const how of ['unauthorized', 'pairing_closed'] as const) {
      const t = setup();
      const e = pairedEngine(t, { prove: how });
      const r = t.link.pair(CODE);
      await settle();
      await expect(r, how).resolves.toEqual({ ok: false, reason: 'incomplete', message: INCOMPLETE });
      expect(t.pairing.adds, how).toBe(1);
      expect(t.pairing.drops, how).toBe(1);
      expect(t.pairing.stored, how).toEqual({ kind: 'key', key: t.key });
      expect(e.key, how).toEqual(t.key);
      t.link.dispose();
    }
  });

  it('the connection ends after prove: both keys are kept, and the engine proof on the next exchange settles which stays', async () => {
    for (const [how, kept] of [
      ['cut_after', 'new'],
      ['cut_before', 'old'],
      ['hang_after', 'new'],
      ['hang_before', 'old'],
    ] as const) {
      const t = setup({ random: () => 0 });
      const e = pairedEngine(t, { prove: how });
      const r = t.link.pair(CODE);
      await settle();
      // A silent engine: the answer to prove times out after 10 seconds (the next try comes later).
      if (how.startsWith('hang')) await vi.advanceTimersByTimeAsync(10_000);
      await settle();
      await expect(r, how).resolves.toEqual({ ok: false, reason: 'incomplete', message: INCOMPLETE });
      const [newHex] = t.pairing.unconfirmedHex();
      expect(newHex, how).toBeDefined();
      expect(t.pairing.hex(), how).toBe(toHex(t.key));
      expect(toHex(e.key ?? new Uint8Array()), how).toBe(kept === 'new' ? newHex : toHex(t.key));
      // The next session exchange: the engine proves under the key it holds, and only that key is kept.
      e.prove = 'normal';
      await vi.advanceTimersByTimeAsync(1000);
      await settle();
      expect(t.link.connectedPort, how).toBe(47615);
      expect(t.pairing.stored, how).toEqual({ kind: 'key', key: e.key });
      // Kept the new pairing: the pairing page says so. Kept the earlier one: nothing new to say.
      if (kept === 'new') expect(t.link.status, how).toMatchObject({ kind: 'connected', keptAfterCut: true });
      else expect(t.link.status, how).not.toHaveProperty('keptAfterCut');
      // The settling took no extra message: one hello and one prove on that connection.
      expect(types(t.net.sockets.at(-1)), how).toEqual(['hello', 'prove', 'client_info']);
      t.link.dispose();
    }
  });

  it('a first pairing cut off after prove: the unconfirmed key is used once the engine proves it, and only then', async () => {
    for (const how of ['cut_after', 'cut_before'] as const) {
      const t = setup({ paired: false, random: () => 0 });
      const e = t.net.engine(47615, { code: CODE, prove: how });
      const r = t.link.pair(CODE);
      await settle();
      await expect(r, how).resolves.toMatchObject({ ok: false, reason: 'incomplete' });
      expect(t.pairing.stored.kind, how).toBe('unconfirmed');
      // Until it is settled: "Pairing not confirmed yet", never "paired".
      expect(t.link.status, how).toMatchObject({ kind: 'app_not_found', unconfirmed: true });
      await vi.advanceTimersByTimeAsync(1000);
      await settle();
      if (how === 'cut_after') {
        expect(t.link.connectedPort, how).toBe(47615);
        expect(t.pairing.stored, how).toEqual({ kind: 'key', key: e.key });
        expect(t.link.status, how).toMatchObject({ kind: 'connected', keptAfterCut: true });
      } else {
        // The engine kept nothing: it answers not_paired, and no engine proved with the key in that
        // whole round, so the key is dropped and this browser is not paired.
        expect(e.key, how).toBeNull();
        expect(t.link.isReady, how).toBe(false);
        expect(t.pairing.stored, how).toEqual({ kind: 'none' });
        expect(t.link.status, how).toEqual({ kind: 'not_paired' });
        // And it stays so: nothing is retried.
        const sockets = t.net.sockets.length;
        await vi.advanceTimersByTimeAsync(60_000);
        await settle();
        expect(t.net.sockets, how).toHaveLength(sockets);
      }
      t.link.dispose();
    }
  });

  it('a round in which engines answered and none proved with any key drops the unconfirmed key, never the earlier one', async () => {
    const t = setup({ random: () => 0 });
    const newKey = new Uint8Array(32).map((_, i) => 0x10 + i);
    t.pairing.stored = { kind: 'key', key: t.key, unconfirmed: [newKey] };
    t.net.engine(47615, { key: crypto.getRandomValues(new Uint8Array(32)) }); // a program with a key of its own
    t.net.engine(47616, { key: null }); // an engine that is not paired
    void t.link.ensureConnected();
    await settle();
    expect(t.link.isReady).toBe(false);
    // Neither peer could steer anything towards a key of its own: no key was saved, the earlier one stays.
    expect(t.pairing.saves).toBe(0);
    expect(t.pairing.stored).toEqual({ kind: 'key', key: t.key });
    expect(t.link.status).toMatchObject({ kind: 'app_not_found' });
    expect(t.link.status).not.toHaveProperty('unconfirmed');
    // An engine holding the earlier key is found as usual.
    t.net.engine(47617, { key: t.key });
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.connectedPort).toBe(47617);
    expect(t.link.status).not.toHaveProperty('keptAfterCut');
    t.link.dispose();
  });

  it('a round in which no engine answered settles nothing: the unconfirmed key waits', async () => {
    const t = setup({ random: () => 0 });
    const newKey = new Uint8Array(32).map((_, i) => 0x10 + i);
    t.pairing.stored = { kind: 'unconfirmed', unconfirmed: [newKey] };
    void t.link.ensureConnected();
    await settle();
    expect(t.link.status).toMatchObject({ kind: 'app_not_found', unconfirmed: true });
    expect(t.pairing.stored).toEqual({ kind: 'unconfirmed', unconfirmed: [newKey] });
    // The app starts, holding the key: it is the pairing now, and the user is told.
    t.net.engine(47615, { key: newKey });
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.connectedPort).toBe(47615);
    expect(t.pairing.stored).toEqual({ kind: 'key', key: newKey });
    expect(t.link.status).toMatchObject({ kind: 'connected', keptAfterCut: true });
    // Told once: the next session is an ordinary one.
    t.net.current()?.drop();
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.status).toMatchObject({ kind: 'connected' });
    expect(t.link.status).not.toHaveProperty('keptAfterCut');
    t.link.dispose();
  });

  it('a new pairing drops a key still waiting to be confirmed, and keeps the pairing in force', async () => {
    const t = setup({ random: () => 0 });
    const newKey = new Uint8Array(32).map((_, i) => 0x10 + i);
    t.pairing.stored = { kind: 'key', key: t.key, unconfirmed: [newKey] };
    const r = t.link.pair(CODE);
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false });
    expect(t.pairing.stored).toEqual({ kind: 'key', key: t.key });
    t.link.dispose();
  });

  it('internal after the confirming prove: the app could not save it, the new key is dropped and the earlier one kept', async () => {
    const t = setup({ random: () => 0 });
    const e = pairedEngine(t);
    const other = t.net.engine(47616, { code: CODE });
    e.tamper = (a, to) => {
      if (to.type !== 'prove') return a;
      // The engine wrote nothing: its earlier pairing stays in force.
      e.key = t.key;
      return { type: 'error', re: to.id, code: 'internal', message: 'The disk is full.' };
    };
    const r = t.link.pair(CODE);
    await settle();
    await expect(r).resolves.toEqual({
      ok: false,
      reason: 'not_saved',
      message: 'Galamay could not save the pairing. Start pairing in the Galamay app again. The disk is full.',
    });
    expect(t.pairing.stored).toEqual({ kind: 'key', key: t.key });
    expect(t.pairing.drops).toBe(1);
    // Stop: the code goes to no other port.
    expect(other.attempts).toBe(0);
    // The earlier pairing is looked for again.
    e.tamper = undefined;
    await vi.advanceTimersByTimeAsync(1000);
    await settle();
    expect(t.link.connectedPort).toBe(47615);
    t.link.dispose();
  });

  it('a worker restart between paired and welcome: the next worker keeps the key the engine holds', async () => {
    const cases: Array<[string, (e: Engine) => void, 'old' | 'new']> = [
      ['stopped before the challenge came', (e) => (e.tamper = (a) => (a['type'] === 'challenge' ? null : a)), 'old'],
      ['stopped after prove, before the engine stored', (e) => (e.prove = 'hang_before'), 'old'],
      ['stopped after prove, after the engine stored', (e) => (e.prove = 'hang_after'), 'new'],
    ];
    for (const [name, arrange, kept] of cases) {
      const t = setup();
      const e = pairedEngine(t);
      arrange(e);
      void t.link.pair(CODE);
      await settle();
      // The browser stops the worker: the client and its socket are gone.
      t.link.dispose();
      const unconfirmed = t.pairing.unconfirmedHex();
      expect(unconfirmed, name).toHaveLength(name.includes('after prove') ? 1 : 0);
      expect(t.pairing.hex(), name).toBe(toHex(t.key));
      e.tamper = undefined;
      e.prove = 'normal';
      const again = restart(t);
      void again.ensureConnected();
      await settle();
      expect(again.connectedPort, name).toBe(47615);
      expect(toHex(e.key ?? new Uint8Array()), name).toBe(kept === 'new' ? unconfirmed[0] : toHex(t.key));
      expect(t.pairing.stored, name).toEqual({ kind: 'key', key: e.key });
      // The new worker knows no code: no second share.
      expect(sentTo(t, 47615, 'pair_share'), name).toHaveLength(1);
      again.dispose();
    }
  });

  it('never sends a code again to a port where its exchange was cut off, while another code may go there', async () => {
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: CODE });
    e.tamper = (a, to, s) => {
      if (to.type !== 'pair_share') return a;
      s.drop();
      return null;
    };
    const first = t.link.pair(CODE);
    await settle();
    await expect(first).resolves.toEqual({ ok: false, reason: 'incomplete', message: INCOMPLETE });
    expect(e.attempts).toBe(1);
    e.tamper = undefined;
    // The user types the same code again: that port is not even opened for it.
    const again = t.link.pair(CODE);
    await settle();
    await expect(again).resolves.toEqual({ ok: false, reason: 'incomplete', message: INCOMPLETE });
    expect(t.net.on(47615)).toHaveLength(1);
    expect(e.attempts).toBe(1);
    // A different code is a new try there.
    const other = t.link.pair('654321');
    await settle();
    await expect(other).resolves.toMatchObject({ ok: false, reason: 'bad_code' });
    expect(t.net.on(47615)).toHaveLength(2);
    expect(e.attempts).toBe(2);
  });

  it('words each cause of pairing_closed as section 2 says, and an unknown or missing cause with the general sentence', async () => {
    const words: Record<string, string> = {
      none_open: 'No Galamay app is waiting for a code. Start pairing in the Galamay app.',
      expired: 'The code expired. Start pairing in the Galamay app again for a new code.',
      replaced: 'This code was replaced by a newer one. Type the code the Galamay app shows now.',
      cancelled: 'Pairing was cancelled in the Galamay app.',
      used: 'This code has been used already. Start pairing in the Galamay app again for a new code.',
      attempts: 'Too many tries with this code failed, so it no longer works. Start pairing in the Galamay app again for a new code.',
      all_started: 'This code is being tried elsewhere and takes no more tries. Start pairing in the Galamay app again for a new code.',
      finishing: 'Another pairing with this code is finishing. If this extension is not paired within a few seconds, start pairing in the Galamay app again.',
      unfinished: INCOMPLETE,
      locked: 'Pairing is locked after several wrong codes. Wait for the lock to end, then start pairing in the Galamay app again.',
      melted: 'Pairing is not open for this code. Start pairing in the Galamay app again for a new code.',
    };
    for (const [cause, message] of Object.entries(words)) {
      // Answered to `pair`, and to an attempt (after `pair_share` and after `pair_confirm`).
      for (const at of ['pair', 'pair_share', 'pair_confirm'] as const) {
        const t = setup({ paired: false });
        const e = t.net.engine(47615, at === 'pair' ? { code: null, ended: cause } : { code: CODE });
        if (at !== 'pair') e.tamper = (a, to) => (to.type === at ? { type: 'error', re: to.id, code: 'pairing_closed', message: 'closed', cause } : a);
        const r = t.link.pair(CODE);
        await settle();
        await expect(r, `${cause} at ${at}`).resolves.toEqual({ ok: false, reason: 'pairing_closed', cause, message });
      }
    }
    const t = setup({ paired: false });
    const e = t.net.engine(47615, { code: null });
    e.tamper = (a) => (a['type'] === 'error' ? { type: 'error', re: a['re'], code: 'pairing_closed', message: 'closed' } : a);
    const r = t.link.pair(CODE);
    await settle();
    await expect(r).resolves.toEqual({ ok: false, reason: 'pairing_closed', message: words['melted'] });
    // "The code was not accepted" is only for a wrong code.
    expect(Object.values(words).some((w) => w.includes('not accepted'))).toBe(false);
  });

  it('tells the first that applies: did not complete, a wrong code, a cause after an attempt, busy, another version, a cause given to pair', async () => {
    type Arrange = (t: ReturnType<typeof setup>) => void;
    const closedAfterShare: Arrange = (t) => {
      const e = t.net.engine(47618, { code: CODE });
      e.tamper = (a, to) => (to.type === 'pair_share' ? { type: 'error', re: to.id, code: 'pairing_closed', message: 'x', cause: 'replaced' } : a);
    };
    const engines: Array<[string, Arrange]> = [
      ['pairing_closed to pair', (t) => void t.net.engine(47615, { code: null, ended: 'expired' })],
      ['another version', (t) => void t.net.engine(47616, { code: CODE, version: 2 })],
      ['busy', (t) => void t.net.engine(47617, { code: CODE, busy: true })],
      ['pairing_closed after an attempt', closedAfterShare],
      ['a wrong code', (t) => void t.net.engine(47619, { code: '999999' })],
      [
        'cut off after the share',
        (t) => {
          const e = t.net.engine(47620, { code: CODE });
          e.tamper = (a, to, s) => {
            if (to.type !== 'pair_share') return a;
            s.drop();
            return null;
          };
        },
      ],
    ];
    const expected = [
      { reason: 'incomplete' },
      { reason: 'bad_code' },
      { reason: 'pairing_closed', cause: 'replaced' },
      { reason: 'busy' },
      { reason: 'needs_update' },
      { reason: 'pairing_closed', cause: 'expired' },
    ];
    for (let n = engines.length; n >= 1; n--) {
      const t = setup({ paired: false });
      for (const [, arrange] of engines.slice(0, n)) arrange(t);
      const r = t.link.pair(CODE);
      await settle();
      await expect(r, engines[n - 1]?.[0]).resolves.toMatchObject({ ok: false, ...expected[engines.length - n] });
    }
    // Among engines that answered `pair` with pairing_closed, a cause other than none_open is told.
    const t = setup({ paired: false });
    t.net.engine(47615, { code: null });
    t.net.engine(47616, { code: null, ended: 'cancelled' });
    const r = t.link.pair(CODE);
    await settle();
    await expect(r).resolves.toMatchObject({ ok: false, reason: 'pairing_closed', cause: 'cancelled' });
  });
});
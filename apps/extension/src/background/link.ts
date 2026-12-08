/**
 * Link client: the extension's end of the local WebSocket (docs/protocol.md
 * section 2, link version 3).
 *
 * - Scans ports 47615..47624 in order. On each port that accepts the socket
 *   it runs the session exchange: `hello` with a fresh nonce, the engine's
 *   `challenge`, a check of the engine's proof, then `prove`. Only `welcome`
 *   opens the session. A peer that fails, times out, speaks another version
 *   or answers anything unexpected is closed and the scan moves on.
 * - Pairs with a code by CPace (src/shared/cpace.ts): `pair` on every port
 *   (it reveals nothing about the code), then one exchange of shares and
 *   tags with each engine that has pairing open, in port order, until one
 *   engine's tag is right. Each port gets at most one exchange per code the
 *   user typed, with its own nonce and scalar, and never a second try: a
 *   program posing as the engine gets one online guess at the code and
 *   nothing it could test offline. A share the extension must refuse ends
 *   the exchange before its tag is sent.
 * - Keeps only the link key `K` (never the code). The stored pairing changes
 *   only when pairing succeeds or the user unpairs: nothing a peer says or
 *   fails to say removes it.
 * - Sends `ping` every 20 seconds once the session is open and treats a
 *   silent engine as gone. Reconnects with exponential backoff and jitter.
 * - Sends nothing about tabs, chats or tasks before `welcome`. Every outgoing
 *   message is written to one open socket or kept in the outbox, never both;
 *   the outbox is flushed once after the next `welcome`.
 *
 * Everything that touches the outside world (sockets, timers, nonces,
 * storage) is injected so the class can be tested with fakes. The pairing
 * scalar is not: it is always drawn fresh from the system's random
 * generator, and only the vector tests of src/shared/cpace.ts fix one.
 */
import {
  ANSWER_TIMEOUT_MS,
  EXCHANGE_TYPES,
  LINK_PATH,
  LINK_PORTS,
  MAX_FRAME_BYTES,
  PING_INTERVAL_MS,
  PROTOCOL_VERSION,
  type EngineMessage,
  type ExtensionMessage,
  type Outgoing,
  type PathStyle,
} from '../shared/protocol.ts';
import { isBadVersionAnswer, parseEngineMessage, utf8Length } from '../shared/validate.ts';
import {
  LABELS,
  decodeB64,
  encodeB64,
  proof,
  randomNonce,
  sameBytes,
  verifyProof,
  type Bytes,
} from '../shared/auth.ts';
import { CPaceParty } from '../shared/cpace.ts';

/** The subset of the browser WebSocket the client uses. */
export interface SocketLike {
  readonly readyState: number;
  send(data: string): void;
  close(code?: number, reason?: string): void;
  onopen: ((ev: unknown) => void) | null;
  onclose: ((ev: { code: number; reason: string }) => void) | null;
  onerror: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
}

export type SocketFactory = (url: string) => SocketLike;

/**
 * What is stored about the pairing: the link key, an old pairing from link
 * version 1 or 2 (which no engine accepts any more), or nothing.
 */
export type StoredPairing = { kind: 'none' } | { kind: 'old' } | { kind: 'key'; key: Bytes };

export interface PairingStore {
  load(): Promise<StoredPairing>;
  /** Replaces whatever was stored, an old pairing included. */
  save(key: Bytes): Promise<void>;
  clear(): Promise<void>;
}

export interface LinkOptions {
  createSocket: SocketFactory;
  pairing: PairingStore;
  extVersion: string;
  /**
   * The extension's own origin, `chrome-extension://<id>`, bound into every
   * pairing exchange (section 2, `O`). Never taken from a peer.
   */
  origin: string;
  random?: () => number;
  now?: () => number;
  /** A fresh 32-byte nonce for each exchange. */
  nonce?: () => Bytes;
  ports?: readonly number[];
  host?: string;
  openTimeoutMs?: number;
  /** How long to wait for each answer of the pairing and session exchanges. */
  answerTimeoutMs?: number;
  pingIntervalMs?: number;
  /** An engine that has sent nothing for this long is treated as gone. */
  silenceLimitMs?: number;
  backoffBaseMs?: number;
  backoffCapMs?: number;
  outboxMax?: number;
  log?: (msg: string) => void;
}

/**
 * Why pairing failed. `incomplete`: an exchange started (a share was sent)
 * but did not end with a right tag, so the code may be used up; `busy`: an
 * engine turned the request away because it was flooded.
 */
export type PairFailure = 'bad_code' | 'incomplete' | 'busy' | 'pairing_closed' | 'app_not_running' | 'needs_update' | 'interrupted' | 'error';

/**
 * What the last scan found besides the paired engine: nothing at all, an
 * engine that is not the one this browser is paired with, or an engine that
 * speaks another version.
 */
export type Found = 'nothing' | 'other_app' | 'needs_update';

export type LinkStatus =
  | { kind: 'not_paired' }
  | { kind: 'old_pairing' }
  | { kind: 'connecting' }
  | { kind: 'pairing' }
  | { kind: 'connected'; port: number; appVersion: string; pathStyle: PathStyle }
  | { kind: 'app_not_found'; retryInMs: number; found: Found }
  | { kind: 'disconnected'; retryInMs: number; found: Found }
  | { kind: 'pairing_failed'; reason: PairFailure; message: string };

export type PairResult = { ok: true } | { ok: false; reason: PairFailure; message: string };

export interface LinkEvents {
  status?: (s: LinkStatus) => void;
  /** Called once per session right after `welcome`, before the outbox is flushed. */
  welcome?: (info: { port: number; appVersion: string; pathStyle: PathStyle; generation: number }) => void;
  /** Validated engine messages received after `welcome` (`pong` excluded). */
  message?: (m: EngineMessage) => void;
  /** A frame that failed validation, or came at the wrong time, and was dropped. */
  invalid?: (reason: string) => void;
  /** The outbox changed (so it can be kept across a worker restart). */
  outbox?: (items: readonly Outgoing[]) => void;
  /** A message that could not be sent and was dropped. */
  lost?: (what: { type: string; why: 'outbox_full' | 'too_large' }) => void;
}

const OPEN = 1;

/** Delay before reconnect attempt `attempt` (0-based): exponential with "equal jitter". */
export function backoffDelay(attempt: number, baseMs: number, capMs: number, random: () => number): number {
  const exp = Math.min(capMs, baseMs * 2 ** Math.min(attempt, 30));
  const half = exp / 2;
  return Math.round(half + random() * half);
}

/**
 * What a peer did that made the scan move on, as far as the user should
 * know. `incomplete`: a pairing exchange that got as far as the share and
 * then failed; `refused`: an engine refused the tag (`bad_code`, or
 * `pairing_closed` after `pair_confirm`).
 */
type Saw = 'old_version' | 'stranger' | 'closed' | 'refused' | 'busy' | 'incomplete';

type Item =
  | { kind: 'message'; m: EngineMessage }
  | { kind: 'closed' }
  | { kind: 'garbage'; why: string }
  | { kind: 'bad_version' }
  | { kind: 'timeout' };

/**
 * Reads the frames of one socket in order, before the session opens. Every
 * frame is kept, so nothing that arrives while the client is busy hashing is
 * skipped: the exchange looks at each one.
 */
class Reader {
  readonly queue: Item[] = [];
  private waiter: ((i: Item) => void) | null = null;
  private ended = false;

  constructor(socket: SocketLike, onInvalid: (why: string) => void) {
    socket.onmessage = (ev) => {
      if (isBadVersionAnswer(ev.data)) return this.push({ kind: 'bad_version' });
      const r = parseEngineMessage(ev.data);
      if (!r.ok) {
        onInvalid(r.error);
        this.push({ kind: 'garbage', why: r.error });
      } else this.push({ kind: 'message', m: r.value });
    };
    socket.onclose = () => this.end();
    socket.onerror = () => this.end();
  }

  private end(): void {
    if (this.ended) return;
    this.ended = true;
    this.push({ kind: 'closed' });
  }

  private push(i: Item): void {
    const w = this.waiter;
    if (w) {
      this.waiter = null;
      w(i);
    } else this.queue.push(i);
  }

  next(timeoutMs: number): Promise<Item> {
    const first = this.queue.shift();
    if (first) return Promise.resolve(first);
    if (this.ended) return Promise.resolve({ kind: 'closed' });
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        if (this.waiter === done) this.waiter = null;
        resolve({ kind: 'timeout' });
      }, timeoutMs);
      const done = (i: Item): void => {
        clearTimeout(timer);
        resolve(i);
      };
      this.waiter = done;
    });
  }
}

type SessionOutcome =
  | { kind: 'welcome'; appVersion: string; pathStyle: PathStyle }
  | { kind: 'next'; why: string; saw?: Saw }
  | { kind: 'superseded' };

type PairOutcome = { kind: 'paired'; key: Bytes } | { kind: 'next'; why: string; saw?: Saw } | { kind: 'superseded' };

const next = (why: string, saw?: Saw): { kind: 'next'; why: string; saw?: Saw } =>
  saw === undefined ? { kind: 'next', why } : { kind: 'next', why, saw };

function foundFrom(seen: ReadonlySet<Saw>): Found {
  if (seen.has('old_version')) return 'needs_update';
  if (seen.size > 0) return 'other_app';
  return 'nothing';
}

export class LinkClient {
  private readonly o: Required<Omit<LinkOptions, 'log'>> & { log: (msg: string) => void };
  private readonly events: LinkEvents;

  private socket: SocketLike | null = null;
  private port = 0;
  private ready = false;
  private generation = 0;
  private nextId = 1;
  private outbox: Outgoing[] = [];
  private lastInbound = 0;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private attempt = 0;
  private running: Promise<void> | null = null;
  private stopped = false;
  private currentStatus: LinkStatus = { kind: 'not_paired' };
  private everConnected = false;

  constructor(options: LinkOptions, events: LinkEvents = {}) {
    this.o = {
      random: Math.random,
      now: Date.now,
      nonce: randomNonce,
      ports: LINK_PORTS,
      host: '127.0.0.1',
      openTimeoutMs: 3000,
      answerTimeoutMs: ANSWER_TIMEOUT_MS,
      pingIntervalMs: PING_INTERVAL_MS,
      silenceLimitMs: 45_000,
      backoffBaseMs: 500,
      backoffCapMs: 30_000,
      outboxMax: 200,
      log: () => {},
      ...options,
    };
    this.events = events;
  }

  get status(): LinkStatus {
    return this.currentStatus;
  }

  /** True when a session is open (`welcome` received) and messages go out right away. */
  get isReady(): boolean {
    return this.ready && this.socket !== null && this.socket.readyState === OPEN;
  }

  /** Increases each time a new session opens. */
  get sessionGeneration(): number {
    return this.generation;
  }

  /** The port of the open session, or 0. */
  get connectedPort(): number {
    return this.isReady ? this.port : 0;
  }

  /** Messages waiting for the next session. */
  get pending(): readonly Outgoing[] {
    return this.outbox;
  }

  /** Puts back messages kept from before a worker restart, ahead of anything newer. */
  restoreOutbox(items: readonly Outgoing[]): void {
    if (items.length === 0) return;
    this.outbox = [...items, ...this.outbox];
    while (this.outbox.length > this.o.outboxMax) this.dropOldest();
    this.outboxChanged();
    if (this.isReady) this.flush();
  }

  /** Connects with the stored pairing if there is one. Safe to call repeatedly. */
  async ensureConnected(): Promise<void> {
    if (this.stopped) return;
    if (this.running) return this.running;
    if (this.isReady) return;
    if (this.retryTimer !== null) return; // a retry is already scheduled
    const stored = await this.o.pairing.load();
    if (stored.kind !== 'key') {
      if (this.currentStatus.kind !== 'pairing_failed') {
        this.setStatus(stored.kind === 'old' ? { kind: 'old_pairing' } : { kind: 'not_paired' });
      }
      return;
    }
    // Read again: the load above gave other calls a turn.
    if (this.busy()) return;
    this.running = this.scan({ kind: 'session', key: stored.key }).finally(() => {
      this.running = null;
    });
    return this.running;
  }

  /** Reconnects now, skipping any scheduled backoff delay. */
  async reconnectNow(): Promise<void> {
    this.clearRetry();
    this.attempt = 0;
    await this.ensureConnected();
  }

  /** Pairs with the six-digit code shown by the desktop app. */
  async pair(code: string): Promise<PairResult> {
    if (!/^\d{6}$/.test(code)) {
      return { ok: false, reason: 'bad_code', message: 'The code has six digits.' };
    }
    this.clearRetry();
    if (this.running) await this.running.catch(() => {});
    this.dropSocket(1000, 'pairing');
    this.setStatus({ kind: 'pairing' });
    let result: PairResult = { ok: false, reason: 'error', message: 'Pairing did not finish.' };
    this.running = this.scan({ kind: 'pair', code }, (r) => {
      result = r;
    }).finally(() => {
      this.running = null;
    });
    await this.running;
    return result;
  }

  /** The user's own unpair: forgets the link key and closes the link. */
  async unpair(): Promise<void> {
    this.clearRetry();
    this.dropSocket(1000, 'unpaired');
    await this.o.pairing.clear();
    this.outbox = [];
    this.outboxChanged();
    this.setStatus({ kind: 'not_paired' });
  }

  /**
   * Sends a message. When no session is open the message is kept in the
   * outbox if `queue` is true (sent once after the next `welcome`), and not
   * sent otherwise. Returns the id it was sent with, or null.
   */
  send(msg: Outgoing, queue = false): string | null {
    if (EXCHANGE_TYPES.includes(msg.type)) throw new Error(`${msg.type} belongs to the link exchanges`);
    if (this.isReady && this.socket) return this.write(this.socket, msg);
    if (queue) {
      if (this.outbox.length >= this.o.outboxMax) this.dropOldest();
      this.outbox.push(msg);
      this.outboxChanged();
      void this.ensureConnected();
    }
    return null;
  }

  /** Stops the client for good (used by tests and on extension shutdown). */
  dispose(): void {
    this.stopped = true;
    this.clearRetry();
    this.dropSocket(1000, 'disposed');
  }

  // ---------------------------------------------------------------------

  /** Whether a scan runs, a session is open, or the client was stopped; read fresh after an await. */
  private busy(): boolean {
    return this.running !== null || this.isReady || this.stopped;
  }

  /** Whether the client was stopped; read fresh after an await. */
  private halted(): boolean {
    return this.stopped;
  }

  private setStatus(s: LinkStatus): void {
    this.currentStatus = s;
    this.events.status?.(s);
  }

  private outboxChanged(): void {
    this.events.outbox?.(this.outbox.slice());
  }

  private dropOldest(): void {
    const old = this.outbox.shift();
    if (old) {
      this.o.log(`outbox full: dropped the oldest message (${old.type})`);
      this.events.lost?.({ type: old.type, why: 'outbox_full' });
    }
  }

  /** Writes one message to `socket`. Returns its id, or null when it was not written. */
  private write(socket: SocketLike, msg: Outgoing): string | null {
    if (socket.readyState !== OPEN) return null;
    const id = `x${this.nextId++}`;
    const framed: ExtensionMessage = { v: PROTOCOL_VERSION, id, ...msg };
    const text = JSON.stringify(framed);
    // The engine closes the link on a frame over the limit; such a message is never sent.
    if (text.length > MAX_FRAME_BYTES || utf8Length(text) > MAX_FRAME_BYTES) {
      this.o.log(`not sent, larger than a frame: ${msg.type}`);
      this.events.lost?.({ type: msg.type, why: 'too_large' });
      return null;
    }
    try {
      socket.send(text);
    } catch (e) {
      this.o.log(`send failed: ${String(e)}`);
      return null;
    }
    return id;
  }

  private clearRetry(): void {
    if (this.retryTimer !== null) {
      clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
  }

  private stopPing(): void {
    if (this.pingTimer !== null) {
      clearInterval(this.pingTimer);
      this.pingTimer = null;
    }
  }

  private dropSocket(code: number, reason: string): void {
    this.stopPing();
    const s = this.socket;
    this.socket = null;
    this.ready = false;
    if (s) closeQuietly(s, code, reason);
  }

  private scheduleRetry(found: Found): void {
    if (this.stopped) return;
    this.clearRetry();
    const delay = backoffDelay(this.attempt, this.o.backoffBaseMs, this.o.backoffCapMs, this.o.random);
    this.attempt++;
    this.setStatus(
      this.everConnected ? { kind: 'disconnected', retryInMs: delay, found } : { kind: 'app_not_found', retryInMs: delay, found },
    );
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      void this.ensureConnected();
    }, delay);
  }

  /** Opens a socket to one port; resolves with it once open, or null. */
  private open(port: number): Promise<SocketLike | null> {
    return new Promise((resolve) => {
      let socket: SocketLike;
      try {
        socket = this.o.createSocket(`ws://${this.o.host}:${port}${LINK_PATH}`);
      } catch {
        resolve(null);
        return;
      }
      let settled = false;
      const done = (ok: boolean): void => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        socket.onopen = null;
        socket.onerror = null;
        socket.onclose = null;
        if (ok) resolve(socket);
        else {
          closeQuietly(socket, 1000, 'not used');
          resolve(null);
        }
      };
      const timer = setTimeout(() => done(false), this.o.openTimeoutMs);
      socket.onopen = () => done(true);
      socket.onerror = () => done(false);
      socket.onclose = () => done(false);
    });
  }

  /** Waits for the answer to the message with id `re`; anything else ends the exchange. */
  private async answer(reader: Reader, re: string): Promise<EngineMessage | { why: string; saw?: Saw }> {
    const a = await reader.next(this.o.answerTimeoutMs);
    if (a.kind === 'bad_version') return { why: 'another version', saw: 'old_version' };
    if (a.kind !== 'message') return { why: a.kind === 'garbage' ? `invalid frame: ${a.why}` : a.kind };
    this.lastInbound = this.o.now();
    if (a.m.re !== re) return { why: `unexpected ${a.m.type}`, saw: 'stranger' };
    if (a.m.type === 'error' && a.m.code === 'bad_version') return { why: 'another version', saw: 'old_version' };
    return a.m;
  }

  /**
   * The session exchange (section 2, "Session"). The engine's proof is
   * checked before anything else is sent; a wrong one ends it at once.
   */
  private async session(socket: SocketLike, reader: Reader, port: number, key: Bytes): Promise<SessionOutcome> {
    const ne = this.o.nonce();
    const helloId = this.write(socket, { type: 'hello', nonce: encodeB64(ne), ext_version: this.o.extVersion });
    if (helloId === null) return next('could not send');
    const challenge = await this.answer(reader, helloId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in challenge)) return next(challenge.why, challenge.saw);
    if (challenge.type === 'error') return next(`error ${challenge.code}`, challenge.code === 'not_paired' ? 'closed' : 'stranger');
    if (challenge.type !== 'challenge') return next(`unexpected ${challenge.type}`, 'stranger');
    const ng = decodeB64(challenge.nonce);
    // A nonce sent back as the engine's own is a reflection, never an engine.
    if (ng === null || sameBytes(ng, ne)) return next('reflected nonce', 'stranger');
    const right = await verifyProof(key, LABELS.linkEngine, port, ne, ng, challenge.proof);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!right) return next('wrong engine proof', 'stranger');
    const mine = await proof(key, LABELS.linkExtension, port, ne, ng);
    if (this.socket !== socket) return { kind: 'superseded' };
    const proveId = this.write(socket, { type: 'prove', proof: encodeB64(mine) });
    if (proveId === null) return next('could not send');
    const welcome = await this.answer(reader, proveId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in welcome)) return next(welcome.why, welcome.saw);
    if (welcome.type === 'welcome') return { kind: 'welcome', appVersion: welcome.app_version, pathStyle: welcome.path_style };
    if (welcome.type === 'error') return next(`error ${welcome.code}`, 'stranger');
    return next(`unexpected ${welcome.type}`, 'stranger');
  }

  /**
   * The pairing exchange (section 2, "Pairing") on one port. `pair` only asks
   * whether pairing is open. The share goes only to an engine that answered
   * with a challenge, the tag only after that engine's share was accepted,
   * and the key is taken only with a right tag from the engine. Whatever
   * happens after the share is sent, this port has had its one exchange for
   * this code: the scan moves on and never tries it again.
   */
  private async pairOn(socket: SocketLike, reader: Reader, port: number, code: string): Promise<PairOutcome> {
    const ne = this.o.nonce();
    const pairId = this.write(socket, { type: 'pair', nonce: encodeB64(ne) });
    if (pairId === null) return next('could not send');
    const challenge = await this.answer(reader, pairId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in challenge)) return next(challenge.why, challenge.saw);
    if (challenge.type === 'error') {
      const saw = challenge.code === 'pairing_closed' ? 'closed' : challenge.code === 'busy' ? 'busy' : 'stranger';
      return next(`error ${challenge.code}`, saw);
    }
    if (challenge.type !== 'pair_challenge') return next(`unexpected ${challenge.type}`, 'stranger');
    const ng = decodeB64(challenge.nonce);
    // A nonce sent back as the engine's own is a reflection, never an engine.
    if (ng === null || sameBytes(ng, ne)) return next('reflected nonce', 'stranger');
    // A fresh scalar for this port and these nonces: nothing from another port's exchange is reused.
    const party = CPaceParty.start('extension', { code, origin: this.o.origin, port, ne, ng });
    const shareId = this.write(socket, { type: 'pair_share', share: party.share });
    if (shareId === null) return next('could not send', 'incomplete');
    const reply = await this.answer(reader, shareId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in reply)) return next(`after pair_share: ${reply.why}`, 'incomplete');
    if (reply.type === 'error') return next(`error ${reply.code} after pair_share`, 'incomplete');
    if (reply.type !== 'pair_reply') return next(`unexpected ${reply.type}`, 'incomplete');
    // Invalid, non-canonical, the identity or our own share: refused before any tag is sent.
    const keys = party.finish(reply.share);
    if (keys === null) return next('refused share', 'incomplete');
    const confirmId = this.write(socket, { type: 'pair_confirm', confirm: keys.ownTag });
    if (confirmId === null) return next('could not send', 'incomplete');
    const paired = await this.answer(reader, confirmId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in paired)) return next(`after pair_confirm: ${paired.why}`, 'incomplete');
    if (paired.type === 'error') {
      const refused = paired.code === 'bad_code' || paired.code === 'pairing_closed';
      return next(`error ${paired.code} after pair_confirm`, refused ? 'refused' : 'incomplete');
    }
    if (paired.type !== 'paired') return next(`unexpected ${paired.type}`, 'incomplete');
    // The engine's tag is checked in full before anything is kept; a wrong one discards the exchange.
    if (!keys.checkPeerTag(paired.confirm)) return next('wrong engine tag in paired', 'incomplete');
    return { kind: 'paired', key: keys.linkKey };
  }
  private async scan(mode: { kind: 'session'; key: Bytes } | { kind: 'pair'; code: string }, onPair?: (r: PairResult) => void): Promise<void> {
    if (this.stopped) return;
    if (mode.kind === 'session') this.setStatus({ kind: 'connecting' });
    const seen = new Set<Saw>();
    for (const port of this.o.ports) {
      if (this.halted()) return;
      const socket = await this.open(port);
      if (!socket) continue;
      if (this.halted()) {
        closeQuietly(socket, 1000, 'stopped');
        return;
      }
      this.dropSocket(1000, 'replaced');
      this.socket = socket;
      this.nextId = 1;
      this.lastInbound = this.o.now();
      const reader = new Reader(socket, (why) => this.events.invalid?.(why));
      let key: Bytes;
      if (mode.kind === 'pair') {
        const out = await this.pairOn(socket, reader, port, mode.code);
        if (out.kind === 'superseded' || this.socket !== socket) return superseded(socket);
        if (out.kind === 'next') {
          this.o.log(`port ${port}: ${out.why}`);
          if (out.saw) seen.add(out.saw);
          this.dropSocket(1000, 'not paired here');
          continue;
        }
        try {
          await this.o.pairing.save(out.key);
        } catch (e) {
          this.dropSocket(1000, 'could not store');
          const failure = { reason: 'error' as const, message: `The pairing could not be stored: ${String(e)}` };
          this.setStatus({ kind: 'pairing_failed', ...failure });
          onPair?.({ ok: false, ...failure });
          return;
        }
        if (this.socket !== socket) return superseded(socket);
        onPair?.({ ok: true });
        key = out.key;
      } else key = mode.key;
      // The session exchange; after pairing it runs on the same connection.
      const out = await this.session(socket, reader, port, key);
      if (out.kind === 'superseded' || this.socket !== socket) return superseded(socket);
      if (out.kind === 'welcome') {
        this.opened(socket, reader, port, out.appVersion, out.pathStyle);
        return;
      }
      this.o.log(`port ${port}: ${out.why}`);
      if (out.saw) seen.add(out.saw);
      this.dropSocket(1000, 'not the paired engine');
      if (mode.kind === 'pair') {
        // Paired, but no session yet: look for the engine as usual.
        this.scheduleRetry(foundFrom(seen));
        return;
      }
    }
    if (mode.kind === 'pair') {
      const failure = pairFailure(seen);
      this.setStatus({ kind: 'pairing_failed', ...failure });
      onPair?.({ ok: false, ...failure });
      // An earlier pairing, if any, is still good: keep looking for its engine.
      const stored = await this.o.pairing.load();
      if (stored.kind === 'key') this.scheduleRetry(foundFrom(new Set()));
      return;
    }
    this.scheduleRetry(foundFrom(seen));
  }

  private startPing(socket: SocketLike): void {
    this.stopPing();
    this.pingTimer = setInterval(() => {
      if (this.socket !== socket) return;
      if (this.o.now() - this.lastInbound > this.o.silenceLimitMs) {
        this.o.log('engine silent: reconnecting');
        this.lost();
        return;
      }
      this.write(socket, { type: 'ping' });
    }, this.o.pingIntervalMs);
  }

  private opened(socket: SocketLike, reader: Reader, port: number, appVersion: string, pathStyle: PathStyle): void {
    this.ready = true;
    this.port = port;
    this.attempt = 0;
    this.everConnected = true;
    this.generation++;
    socket.onmessage = (ev) => this.receive(socket, ev.data);
    socket.onclose = () => {
      if (this.socket === socket) this.lost();
    };
    socket.onerror = () => {
      if (this.socket === socket) this.lost();
    };
    this.startPing(socket);
    this.setStatus({ kind: 'connected', port, appVersion, pathStyle });
    this.events.welcome?.({ port, appVersion, pathStyle, generation: this.generation });
    this.flush();
    // Frames that came right behind `welcome`, while it was being handled.
    for (const item of reader.queue.splice(0)) {
      if (this.socket !== socket) break;
      if (item.kind === 'message') this.deliver(item.m);
      else if (item.kind === 'closed') this.lost();
    }
  }

  private flush(): void {
    const socket = this.socket;
    if (!socket || !this.ready) return;
    const pending = this.outbox;
    if (pending.length === 0) return;
    this.outbox = [];
    for (let i = 0; i < pending.length; i++) {
      const msg = pending[i];
      if (msg === undefined) continue;
      if (this.write(socket, msg) === null && socket.readyState !== OPEN) {
        // The socket went away while flushing: keep the rest, in order.
        this.outbox = pending.slice(i).concat(this.outbox);
        break;
      }
    }
    this.outboxChanged();
  }

  private receive(socket: SocketLike, data: unknown): void {
    if (this.socket !== socket) return;
    const r = parseEngineMessage(data);
    if (!r.ok) {
      this.o.log(`dropped invalid frame: ${r.error}`);
      this.events.invalid?.(r.error);
      return;
    }
    this.lastInbound = this.o.now();
    this.deliver(r.value);
  }

  private deliver(m: EngineMessage): void {
    if (m.type === 'pong') return;
    if (EXCHANGE_TYPES.includes(m.type)) {
      // Only meaningful during the exchanges.
      this.events.invalid?.(`${m.type} after welcome`);
      return;
    }
    this.events.message?.(m);
  }

  private lost(): void {
    this.dropSocket(1000, 'lost');
    if (this.stopped) return;
    this.scheduleRetry('nothing');
  }
}

function closeQuietly(s: SocketLike, code: number, reason: string): void {
  s.onopen = null;
  s.onmessage = null;
  s.onerror = null;
  s.onclose = null;
  try {
    s.close(code, reason);
  } catch {
    // already closed
  }
}

/** Another call took over (unpair, a newer pairing, dispose): leave quietly. */
function superseded(socket: SocketLike): void {
  closeQuietly(socket, 1000, 'superseded');
}

/** Section 2: what to tell the user when no port paired. */
function pairFailure(seen: ReadonlySet<Saw>): { reason: PairFailure; message: string } {
  if (seen.has('refused')) return { reason: 'bad_code', message: 'The code was not accepted.' };
  if (seen.has('incomplete')) {
    return { reason: 'incomplete', message: 'Pairing did not complete. Start a new code in the Galamay app.' };
  }
  if (seen.has('old_version')) return { reason: 'needs_update', message: 'Galamay needs an update.' };
  if (seen.has('busy')) return { reason: 'busy', message: 'The Galamay app is busy.' };
  if (seen.has('closed') || seen.has('stranger')) return { reason: 'pairing_closed', message: 'No Galamay app is waiting for a code.' };
  return { reason: 'app_not_running', message: 'No Galamay app answered.' };
}

/**
 * Link client: the extension's end of the local WebSocket (docs/protocol.md section 2).
 *
 * - Scans ports 47615..47624 in order and uses the first one where a Galamay
 *   engine answers the handshake.
 * - Opens a session with `hello` and the stored token, or pairs with a code.
 * - Sends `ping` every 20 seconds and treats a silent engine as gone.
 * - Reconnects with exponential backoff and jitter.
 * - Sends every outgoing message at most once: a message is either written to
 *   one open socket or kept in the outbox, never both, and the outbox is
 *   flushed once after the next `welcome`.
 *
 * Everything that touches the outside world (sockets, timers, randomness,
 * token storage) is injected so the class can be tested with fakes.
 */
import {
  LINK_PATH,
  LINK_PORTS,
  PING_INTERVAL_MS,
  type EngineMessage,
  type ExtensionMessage,
  type Outgoing,
} from '../shared/protocol.ts';
import { parseEngineMessage } from '../shared/validate.ts';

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

export interface TokenStore {
  load(): Promise<string | null>;
  save(token: string): Promise<void>;
  clear(): Promise<void>;
}

export interface LinkOptions {
  createSocket: SocketFactory;
  tokens: TokenStore;
  extVersion: string;
  random?: () => number;
  now?: () => number;
  ports?: readonly number[];
  host?: string;
  openTimeoutMs?: number;
  handshakeTimeoutMs?: number;
  pingIntervalMs?: number;
  /** An engine that has sent nothing for this long is treated as gone. */
  silenceLimitMs?: number;
  backoffBaseMs?: number;
  backoffCapMs?: number;
  outboxMax?: number;
  log?: (msg: string) => void;
}

export type PairFailure = 'bad_code' | 'pairing_closed' | 'app_not_running' | 'timeout' | 'error';

export type LinkStatus =
  | { kind: 'not_paired' }
  | { kind: 'connecting' }
  | { kind: 'pairing' }
  | { kind: 'connected'; port: number; appVersion: string }
  | { kind: 'app_not_running'; retryInMs: number }
  | { kind: 'disconnected'; retryInMs: number }
  | { kind: 'pairing_failed'; reason: PairFailure; message: string }
  | { kind: 'unauthorized' };

export type PairResult = { ok: true } | { ok: false; reason: PairFailure; message: string };

export interface LinkEvents {
  status?: (s: LinkStatus) => void;
  /** Called once per session right after `welcome`, before the outbox is flushed. */
  welcome?: (info: { port: number; appVersion: string; generation: number }) => void;
  /** Validated engine messages received after `welcome` (`pong` excluded). */
  message?: (m: EngineMessage) => void;
  /** A frame that failed validation and was dropped. */
  invalid?: (reason: string) => void;
}

const OPEN = 1;

/** Delay before reconnect attempt `attempt` (0-based): exponential with "equal jitter". */
export function backoffDelay(attempt: number, baseMs: number, capMs: number, random: () => number): number {
  const exp = Math.min(capMs, baseMs * 2 ** Math.min(attempt, 30));
  const half = exp / 2;
  return Math.round(half + random() * half);
}

type Handshake =
  | { kind: 'hello'; token: string }
  | { kind: 'pair'; code: string };

type HandshakeOutcome =
  | { kind: 'welcome'; appVersion: string }
  | { kind: 'paired'; token: string; appVersion: string }
  | { kind: 'unauthorized' }
  | { kind: 'pair_failed'; reason: PairFailure; message: string }
  | { kind: 'not_engine'; why: string };

export class LinkClient {
  private readonly o: Required<Omit<LinkOptions, 'log'>> & { log: (msg: string) => void };
  private readonly events: LinkEvents;

  private socket: SocketLike | null = null;
  private port = 0;
  private ready = false;
  private generation = 0;
  private nextId = 1;
  private outbox: Array<Outgoing> = [];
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
      ports: LINK_PORTS,
      host: '127.0.0.1',
      openTimeoutMs: 3000,
      handshakeTimeoutMs: 5000,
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

  /** Connects with the stored token if there is one. Safe to call repeatedly. */
  async ensureConnected(): Promise<void> {
    if (this.isStopped()) return;
    if (this.running) return this.running;
    if (this.isReady) return;
    if (this.retryTimer !== null) return; // a retry is already scheduled
    const token = await this.o.tokens.load();
    if (!token) {
      if (this.currentStatus.kind !== 'pairing_failed' && this.currentStatus.kind !== 'unauthorized') {
        this.setStatus({ kind: 'not_paired' });
      }
      return;
    }
    if (this.busy()) return;
    this.running = this.connect({ kind: 'hello', token }).finally(() => {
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
    this.running = this.connect({ kind: 'pair', code }, (r) => {
      result = r;
    }).finally(() => {
      this.running = null;
    });
    await this.running;
    return result;
  }

  /** Forgets the token and closes the link. */
  async unpair(): Promise<void> {
    this.clearRetry();
    this.dropSocket(1000, 'unpaired');
    await this.o.tokens.clear();
    this.outbox = [];
    this.setStatus({ kind: 'not_paired' });
  }

  /**
   * Sends a message. When no session is open the message is kept in the
   * outbox if `queue` is true (sent once after the next `welcome`), and
   * dropped otherwise. Returns the id it was sent with, or null.
   */
  send(msg: Outgoing, queue = false): string | null {
    if (this.isReady) return this.write(msg);
    if (queue) {
      if (this.outbox.length >= this.o.outboxMax) {
        this.outbox.shift();
        this.o.log('outbox full: dropped the oldest message');
      }
      this.outbox.push(msg);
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

  private isStopped(): boolean {
    return this.stopped;
  }

  private busy(): boolean {
    return this.isReady || this.running !== null;
  }

  private setStatus(s: LinkStatus): void {
    this.currentStatus = s;
    this.events.status?.(s);
  }

  private write(msg: Outgoing): string | null {
    const socket = this.socket;
    if (!socket || socket.readyState !== OPEN) return null;
    const id = `x${this.nextId++}`;
    const full = { v: 1, id, ...msg } as ExtensionMessage;
    try {
      socket.send(JSON.stringify(full));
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
    if (s) {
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
  }

  private scheduleRetry(): void {
    if (this.stopped) return;
    this.clearRetry();
    const delay = backoffDelay(this.attempt, this.o.backoffBaseMs, this.o.backoffCapMs, this.o.random);
    this.attempt++;
    this.setStatus(this.everConnected ? { kind: 'disconnected', retryInMs: delay } : { kind: 'app_not_running', retryInMs: delay });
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
          try {
            socket.close();
          } catch {
            // ignore
          }
          resolve(null);
        }
      };
      const timer = setTimeout(() => done(false), this.o.openTimeoutMs);
      socket.onopen = () => done(true);
      socket.onerror = () => done(false);
      socket.onclose = () => done(false);
    });
  }

  private nextFrom(socket: SocketLike, ids: Set<string>, timeoutMs: number): Promise<EngineMessage | 'closed' | 'timeout' | 'garbage'> {
    return new Promise((resolve) => {
      let settled = false;
      const finish = (r: EngineMessage | 'closed' | 'timeout' | 'garbage'): void => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve(r);
      };
      const timer = setTimeout(() => finish('timeout'), timeoutMs);
      socket.onclose = () => finish('closed');
      socket.onerror = () => finish('closed');
      socket.onmessage = (ev) => {
        const r = parseEngineMessage(ev.data);
        if (!r.ok) {
          this.events.invalid?.(r.error);
          finish('garbage');
          return;
        }
        this.lastInbound = this.o.now();
        const m = r.value;
        if (m.type === 'pong') return;
        if (m.re !== undefined && ids.has(m.re)) finish(m);
        else if (m.type === 'error' && m.re === undefined) finish(m);
        // Anything else before the session opens is ignored.
      };
    });
  }

  private async handshake(socket: SocketLike, hs: Handshake): Promise<HandshakeOutcome> {
    this.nextId = 1;
    this.socket = socket;
    this.lastInbound = this.o.now();
    const ids = new Set<string>();
    const first = hs.kind === 'hello'
      ? this.write({ type: 'hello', token: hs.token, ext_version: this.o.extVersion })
      : this.write({ type: 'pair', code: hs.code });
    if (first === null) return { kind: 'not_engine', why: 'could not send' };
    ids.add(first);
    const timeout = hs.kind === 'pair' ? Math.max(this.o.handshakeTimeoutMs, 10_000) : this.o.handshakeTimeoutMs;
    const answer = await this.nextFrom(socket, ids, timeout);
    if (answer === 'closed' || answer === 'timeout' || answer === 'garbage') {
      return { kind: 'not_engine', why: answer };
    }
    if (answer.type === 'error') {
      if (hs.kind === 'hello' && answer.code === 'unauthorized') return { kind: 'unauthorized' };
      if (hs.kind === 'pair' && (answer.code === 'bad_code' || answer.code === 'pairing_closed')) {
        return { kind: 'pair_failed', reason: answer.code, message: answer.message };
      }
      if (hs.kind === 'pair') return { kind: 'pair_failed', reason: 'error', message: `${answer.code}: ${answer.message}` };
      return { kind: 'not_engine', why: `error ${answer.code}` };
    }
    if (hs.kind === 'hello' && answer.type === 'welcome') return { kind: 'welcome', appVersion: answer.app_version };
    if (hs.kind === 'pair' && answer.type === 'paired') {
      const token = answer.token;
      await this.o.tokens.save(token);
      if (this.socket !== socket) return { kind: 'not_engine', why: 'superseded' };
      const helloId = this.write({ type: 'hello', token, ext_version: this.o.extVersion });
      if (helloId === null) return { kind: 'not_engine', why: 'closed after pairing' };
      const w = await this.nextFrom(socket, new Set([helloId]), this.o.handshakeTimeoutMs);
      if (typeof w !== 'string' && w.type === 'welcome') return { kind: 'paired', token, appVersion: w.app_version };
      if (typeof w !== 'string' && w.type === 'error' && w.code === 'unauthorized') return { kind: 'unauthorized' };
      return { kind: 'not_engine', why: 'no welcome after pairing' };
    }
    return { kind: 'not_engine', why: `unexpected ${answer.type}` };
  }

  private async connect(hs: Handshake, onPair?: (r: PairResult) => void): Promise<void> {
    if (this.isStopped()) return;
    if (hs.kind === 'hello') this.setStatus({ kind: 'connecting' });
    for (const port of this.o.ports) {
      if (this.isStopped()) return;
      const socket = await this.open(port);
      if (!socket) continue;
      this.startPing(socket);
      const outcome = await this.handshake(socket, hs);
      if (this.socket !== socket) {
        // Superseded (for example by unpair or a newer pairing attempt).
        try {
          socket.close();
        } catch {
          // ignore
        }
        return;
      }
      switch (outcome.kind) {
        case 'welcome':
        case 'paired':
          this.opened(socket, port, outcome.appVersion);
          onPair?.({ ok: true });
          return;
        case 'unauthorized':
          this.dropSocket(1000, 'unauthorized');
          await this.o.tokens.clear();
          this.outbox = [];
          this.setStatus({ kind: 'unauthorized' });
          onPair?.({ ok: false, reason: 'error', message: 'The app refused the new token.' });
          return;
        case 'pair_failed':
          this.dropSocket(1000, 'pairing failed');
          this.setStatus({ kind: 'pairing_failed', reason: outcome.reason, message: outcome.message });
          onPair?.({ ok: false, reason: outcome.reason, message: outcome.message });
          await this.resumeWithStoredToken();
          return;
        case 'not_engine':
          this.o.log(`port ${port}: ${outcome.why}`);
          this.dropSocket(1000, 'not a Galamay engine');
          continue;
      }
    }
    if (hs.kind === 'pair') {
      const failure = { reason: 'app_not_running' as const, message: 'The Galamay app is not running.' };
      this.setStatus({ kind: 'pairing_failed', ...failure });
      onPair?.({ ok: false, ...failure });
      await this.resumeWithStoredToken();
      return;
    }
    this.scheduleRetry();
  }

  private async resumeWithStoredToken(): Promise<void> {
    const token = await this.o.tokens.load();
    if (token) this.scheduleRetry();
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
      this.write({ type: 'ping' });
    }, this.o.pingIntervalMs);
  }

  private opened(socket: SocketLike, port: number, appVersion: string): void {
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
    this.setStatus({ kind: 'connected', port, appVersion });
    this.events.welcome?.({ port, appVersion, generation: this.generation });
    const pending = this.outbox;
    this.outbox = [];
    for (let i = 0; i < pending.length; i++) {
      const msg = pending[i];
      if (msg === undefined) continue;
      if (this.write(msg) === null) {
        // The socket went away while flushing: keep the rest, in order.
        this.outbox = pending.slice(i).concat(this.outbox);
        break;
      }
    }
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
    const m = r.value;
    if (m.type === 'pong') return;
    if (m.type === 'paired' || m.type === 'welcome') return; // only meaningful during the handshake
    if (m.type === 'error' && m.code === 'unauthorized') {
      this.dropSocket(1000, 'unauthorized');
      void this.o.tokens.clear();
      this.outbox = [];
      this.setStatus({ kind: 'unauthorized' });
      return;
    }
    this.events.message?.(m);
  }

  private lost(): void {
    this.dropSocket(1000, 'lost');
    if (this.stopped) return;
    this.scheduleRetry();
  }

  /** The port of the open session, or 0. */
  get connectedPort(): number {
    return this.isReady ? this.port : 0;
  }
}

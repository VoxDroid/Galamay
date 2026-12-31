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
 *   the exchange before its tag is sent. A port where an exchange was cut
 *   off after the share never gets that code again.
 * - A right tag from the engine makes the new key pending, not kept: the
 *   session exchange runs with it at once on the same connection, and only
 *   its `welcome` makes it the pairing. Until then an earlier pairing stays
 *   in force. When the connection ends after `prove` and before `welcome`,
 *   the new key is kept beside the earlier one, unconfirmed, and the next
 *   session exchange keeps whichever key the engine's own proof shows.
 * - Keeps only link keys (never the code). The stored pairing changes only
 *   when a pairing ends with `welcome`, when the engine's proof settles an
 *   unconfirmed key, or when the user unpairs: nothing a peer says or fails
 *   to say removes it.
 * - Sends `ping` every 20 seconds once the session is open and treats a
 *   silent engine as gone. Reconnects with exponential backoff and jitter.
 * - `hello` carries only a nonce and the extension's version. The browser's
 *   name, version and platform go in `client_info`, sent once per session,
 *   right after `welcome` (the engine has proven it holds the key by then) and
 *   before anything else the extension sends in that session.
 * - Sends nothing about tabs, chats or tasks before `welcome`. Every outgoing
 *   message is written to one open socket or kept in the outbox, never both;
 *   the outbox is flushed once after the next `welcome`.
 *
 * Everything that touches the outside world (sockets, timers, nonces,
 * storage) is injected so the class can be tested with fakes. The pairing
 * scalar is not: it is always drawn fresh from the system's random
 * generator, and only the vector tests of src/shared/cpace.ts fix one.
 */
import { clientInfo } from '../shared/client.ts';
import {
  ANSWER_TIMEOUT_MS,
  EXCHANGE_TYPES,
  LINK_PATH,
  LINK_PORTS,
  MAX_FRAME_BYTES,
  PING_INTERVAL_MS,
  PROTOCOL_VERSION,
  type ClientInfo,
  type EngineMessage,
  type ExtensionMessage,
  type Outgoing,
  type PathStyle,
  type SiteEntry,
  type WelcomeMsg,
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
import { pairFailureWords, type PairFailure } from '../shared/pairing-words.ts';
import { en, trMark } from '../generated/i18n/tr.ts';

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
 * What is stored about the pairing: the link key, possibly with newer keys
 * not yet confirmed (section 2, "Pending pairing"); only unconfirmed keys,
 * when the pairing they came from was the first; an old pairing from link
 * version 1 or 2 (which no engine accepts any more); or nothing.
 */
export type StoredPairing =
  | { kind: 'none' }
  | { kind: 'old' }
  | { kind: 'key'; key: Bytes; unconfirmed?: readonly Bytes[] }
  | { kind: 'unconfirmed'; unconfirmed: readonly Bytes[] };

export interface PairingStore {
  load(): Promise<StoredPairing>;
  /** Makes `key` the pairing, replacing whatever was stored: unconfirmed keys and an old pairing included. */
  save(key: Bytes): Promise<void>;
  /**
   * Keeps `key` beside the stored pairing, which stays in force, until a
   * session exchange shows which of them the engine holds.
   */
  addUnconfirmed(key: Bytes): Promise<void>;
  /** Forgets an unconfirmed key that the engine certainly did not keep. */
  dropUnconfirmed(key: Bytes): Promise<void>;
  clear(): Promise<void>;
}

/** The keys a session exchange may meet: the stored one, then unconfirmed ones. */
interface SessionKeys {
  key: Bytes | null;
  unconfirmed: readonly Bytes[];
}

function sessionKeys(s: StoredPairing): SessionKeys | null {
  if (s.kind === 'key') return { key: s.key, unconfirmed: s.unconfirmed ?? [] };
  if (s.kind === 'unconfirmed' && s.unconfirmed.length > 0) return { key: null, unconfirmed: s.unconfirmed };
  return null;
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
  /**
   * The browser's details for `client_info`. Read only once a session is
   * proven open, never while pairing or before the engine's proof is checked.
   */
  client?: () => ClientInfo;
  /**
   * The chat sites this extension supports, told to the app once per session
   * with `sites`, right after `client_info`. None: nothing is sent.
   */
  sites?: () => SiteEntry[];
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
  /**
   * How long after `welcome` the engine has to finish what it sends then
   * with `synced` (section 3, "After welcome"). A session without it by then
   * is treated as failed: it is closed and the client connects again.
   */
  syncTimeoutMs?: number;
  backoffBaseMs?: number;
  backoffCapMs?: number;
  outboxMax?: number;
  /**
   * Most bytes (UTF-8 of their JSON) the outbox holds. It is stored with the
   * rest of the state in `chrome.storage.session` (10 MB in all): 200
   * replies of 170,000 characters would be some 34 MB, and a write over the
   * quota stores nothing at all. The oldest messages go first.
   */
  outboxMaxBytes?: number;
  log?: (msg: string) => void;
}

export type { PairFailure } from '../shared/pairing-words.ts';

/**
 * What the last scan found besides the paired engine: nothing at all, an
 * engine that is not the one this browser is paired with, or an engine that
 * speaks another version.
 */
export type Found = 'nothing' | 'other_app' | 'needs_update';

/**
 * `unconfirmed`: the only pairing is one whose last step was cut off, and no
 * engine has shown yet whether it kept it (section 2, "Pending pairing"): the
 * user is told "Pairing not confirmed yet", not that this browser is paired.
 * `keptAfterCut` on `connected`: this session's engine showed that it kept
 * such a pairing.
 */
export type LinkStatus =
  | { kind: 'not_paired' }
  | { kind: 'old_pairing' }
  | { kind: 'connecting'; unconfirmed?: true }
  | { kind: 'pairing' }
  | { kind: 'connected'; port: number; appVersion: string; pathStyle: PathStyle; keptAfterCut?: true }
  | { kind: 'app_not_found'; retryInMs: number; found: Found; unconfirmed?: true }
  | { kind: 'disconnected'; retryInMs: number; found: Found; unconfirmed?: true }
  | ({ kind: 'pairing_failed' } & Failure);

/**
 * Why pairing did not pair: the reason, the user's words for it (section 2),
 * and for `pairing_closed` the engine's cause when it gave one.
 */
export interface Failure {
  reason: PairFailure;
  message: string;
  cause?: string;
}

export type PairResult = { ok: true } | ({ ok: false } & Failure);

export interface LinkEvents {
  status?: (s: LinkStatus) => void;
  /** Called once per session right after `welcome`, before the outbox is flushed. */
  welcome?: (info: { port: number; appVersion: string; pathStyle: PathStyle; generation: number; extensionVersion?: string }) => void;
  /** Validated engine messages received after `welcome` (`pong` excluded). */
  message?: (m: SessionMessage) => void;
  /** A frame that failed validation, or came at the wrong time, and was dropped. */
  invalid?: (reason: string) => void;
  /** The outbox changed (so it can be kept across a worker restart). */
  outbox?: (items: readonly Outgoing[]) => void;
  /** A message that could not be sent and was dropped. */
  lost?: (what: { type: string; why: 'outbox_full' | 'too_large' }) => void;
}

const OPEN = 1;

/** What the app says after `welcome`: a message of the exchanges, or a `pong`, never gets this far. */
export type SessionMessage = Exclude<EngineMessage, { type: 'pair_challenge' | 'pair_reply' | 'paired' | 'challenge' | 'welcome' | 'pong' }>;
const isSessionMessage = (m: EngineMessage): m is SessionMessage => !EXCHANGE_TYPES.includes(m.type) && m.type !== 'pong';

/** A `decision`, a `stop` or an `undo`: held until the session is synced. */
export type HeldMessage = Extract<Outgoing, { type: 'decision' | 'stop' | 'undo' }>;
const isHeld = (m: Outgoing): m is HeldMessage => HELD_UNTIL_SYNCED.includes(m.type);
/** What the chat said after a `stop` that waits: it waits too, so the engine hears both in the order they happened. */
const waitsBehind = (m: Outgoing, before: readonly Outgoing[]): boolean => (m.type === 'user_message' || m.type === 'assistant_done') && before.some((b) => b.type === 'stop');

/**
 * Bytes the outbox may hold. With the steps of all tasks (at most 1,500,000
 * characters, up to 4.5 MB as UTF-8) and the rest of the state, this keeps a
 * write of the state under the 10 MB of `chrome.storage.session`.
 */
export const OUTBOX_MAX_BYTES = 3_000_000;

/**
 * Section 3, "After welcome": until `synced` arrives the extension sends no
 * `decision`, `stop` or `undo`, so none is made against a request the engine
 * is about to send again or close.
 */
export const HELD_UNTIL_SYNCED: readonly string[] = Object.freeze(['decision', 'stop', 'undo']);

/** Section 3, "After welcome": what the engine may send between `welcome` and `synced` (`pong` aside). */
const BEFORE_SYNCED: readonly string[] = Object.freeze(['mode', 'settings', 'task_state', 'cards', 'approval', 'synced']);

/** How long the engine has after `welcome` to send `synced`. It names at most a few hundred messages' worth of tasks over a local socket. */
export const SYNC_TIMEOUT_MS = 15_000;

/** Delay before reconnect attempt `attempt` (0-based): exponential with "equal jitter". */
export function backoffDelay(attempt: number, baseMs: number, capMs: number, random: () => number): number {
  const exp = Math.min(capMs, baseMs * 2 ** Math.min(attempt, 30));
  const half = exp / 2;
  return Math.round(half + random() * half);
}

/** What a peer did that made a session scan move on, as far as the user should know. */
type Saw = 'old_version' | 'stranger' | 'closed';

/**
 * What one port's pairing exchange left for the user (section 2, "If no
 * port pairs"). `incomplete`: the exchange ended after the share without an
 * answer, or after a right `paired` without `welcome`; `closed`: the engine
 * answered `pairing_closed`, to `pair` or to an attempt, with its cause.
 */
type PairNote =
  | { kind: 'incomplete' }
  | { kind: 'failed_check' }
  | { kind: 'app_problem' }
  | { kind: 'bad_code' }
  | { kind: 'closed'; at: 'pair' | 'attempt'; cause: string | undefined }
  | { kind: 'busy' }
  | { kind: 'old_version' }
  | { kind: 'nothing' };

const INCOMPLETE: PairNote = { kind: 'incomplete' };
/**
 * A peer failed the pairing check (section 2, "If no port pairs", item 3):
 * `bad_message` after the share, a share that must be refused, or a wrong
 * `Tb`. The real engine does none of these with an honest extension.
 */
const FAILED_CHECK: PairNote = { kind: 'failed_check' };
/**
 * `internal` after the share (section 2, pairing step 5): the engine could not
 * draw its random scalar. The attempt counted and failed, but the code was not
 * wrong and stays open while it has time and tries left, so the port is not
 * spent: the user can try the same code again.
 */
const APP_PROBLEM: PairNote = { kind: 'app_problem' };
const NOTHING: PairNote = { kind: 'nothing' };

/**
 * How long one port may take to open. Chromium holds back a process's
 * WebSockets by up to 5 seconds each once many have failed, and a search over
 * closed ports is nothing but failures. A shorter wait gives up on an app that
 * is there. A closed port still answers at once.
 */
const OPEN_TIMEOUT_MS = 8_000;

/**
 * While the app stays away, a search over the whole port range runs at most
 * this often. The ones in between try only the port the app was last on
 * (at first the default port), so that they do not add to the failures the
 * browser counts (see `OPEN_TIMEOUT_MS`).
 */
const FULL_SEARCH_EVERY_MS = 2 * 60_000;

/** How long the ports a code was spent on are remembered: longer than any code lives (120 seconds). */
const SPENT_KEEP_MS = 5 * 60_000;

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
export class Reader {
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

  /** Ends the wait of a search that was called off. */
  cancel(): void {
    this.end();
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

/**
 * `noKey` on `next`: an engine answered, and holds none of the keys (it said
 * `not_paired`, or its proof is right under none of them).
 */
type SessionOutcome =
  | { kind: 'welcome'; welcome: WelcomeMsg }
  | { kind: 'next'; why: string; saw?: Saw; noKey?: true }
  | { kind: 'superseded' };

/**
 * One port's pairing exchange. `spent`: the exchange went far enough that
 * this code is never sent to this port again (section 2, the answer table).
 */
type PairOutcome =
  | { kind: 'paired'; key: Bytes }
  | { kind: 'next'; why: string; note: PairNote; spent: boolean }
  | { kind: 'superseded'; spent?: true };

/** The session exchange with a new key right after `paired` (section 2, pairing steps 8 and 9). */
type ConfirmOutcome =
  | { kind: 'welcome'; welcome: WelcomeMsg }
  | { kind: 'failed'; why: string; error?: string; notSaved?: string }
  | { kind: 'superseded' };

const next = (why: string, saw?: Saw): { kind: 'next'; why: string; saw?: Saw } =>
  saw === undefined ? { kind: 'next', why } : { kind: 'next', why, saw };

const passOn = (why: string, note: PairNote, spent = false): PairOutcome => ({ kind: 'next', why, note, spent });
const failed = (why: string): ConfirmOutcome => ({ kind: 'failed', why });

function failure(reason: PairFailure, cause?: string, engineMessage = ''): Failure {
  const message = pairFailureWords(reason, cause, engineMessage);
  return cause === undefined ? { reason, message } : { reason, message, cause };
}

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
  /** `synced` arrived in the open session. */
  private synced = false;
  private syncTimer: ReturnType<typeof setTimeout> | null = null;
  private generation = 0;
  private nextId = 1;
  private outbox: Outgoing[] = [];
  private lastInbound = 0;
  private pingTimer: ReturnType<typeof setInterval> | null = null;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  /** The search that may go on; a search with another number was called off. */
  private search = 0;
  /** What the running search waits for, so that it can be called off at once. */
  private waitingFor: (() => void) | null = null;
  /** The running search looks for the paired app (not a pairing). */
  private lookingForApp = false;
  /** When the whole port range was last searched for the paired app, and what that found. */
  private fullSearchAt: number | null = null;
  private fullSearchFound: Found = 'nothing';
  private attempt = 0;
  private running: Promise<void> | null = null;
  private stopped = false;
  private currentStatus: LinkStatus = { kind: 'not_paired' };
  private everConnected = false;
  /** An engine's proof showed it kept a pairing whose last step was cut off; the next `connected` says so. */
  private keptAfterCut = false;
  /** The only stored pairing is unconfirmed (a first pairing cut off before `welcome`). */
  private onlyUnconfirmed = false;
  /**
   * For each code the user typed lately, the ports it must never be sent to
   * again and what their exchange left for the user. Kept in memory only:
   * no code is ever stored.
   */
  private readonly spentCodes = new Map<string, { until: number; ports: Map<number, PairNote> }>();

  constructor(options: LinkOptions, events: LinkEvents = {}) {
    this.o = {
      client: () => clientInfo(navigator),
      sites: () => [],
      random: Math.random,
      now: Date.now,
      nonce: randomNonce,
      ports: LINK_PORTS,
      host: '127.0.0.1',
      openTimeoutMs: OPEN_TIMEOUT_MS,
      answerTimeoutMs: ANSWER_TIMEOUT_MS,
      pingIntervalMs: PING_INTERVAL_MS,
      silenceLimitMs: 45_000,
      syncTimeoutMs: SYNC_TIMEOUT_MS,
      backoffBaseMs: 500,
      backoffCapMs: 8_000,
      outboxMax: 200,
      outboxMaxBytes: OUTBOX_MAX_BYTES,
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

  /** True when a session is open and the engine has sent `synced` in it: its view of the tasks is complete. */
  get isSynced(): boolean {
    return this.isReady && this.synced;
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
    this.trimOutbox();
    this.outboxChanged();
    if (this.isReady) this.flush();
  }

  /** Connects with the stored pairing if there is one. Safe to call repeatedly. */
  async ensureConnected(): Promise<void> {
    if (this.stopped) return;
    if (this.running) return this.running;
    // A pairing is about to look at the ports: a search now would end it.
    if (this.isReady || this.pairs > 0) return;
    if (this.retryTimer !== null) return; // a retry is already scheduled
    if (this.toForget && !(await this.clearPairing())) return;
    const unpairs = this.unpairs;
    let stored: Awaited<ReturnType<typeof this.o.pairing.load>>;
    try {
      stored = await this.o.pairing.load();
    } catch (e) {
      // Not the same as not paired: the pairing is there and could not be read now. Tried again like an app not found.
      this.o.log(`could not read the pairing: ${String(e)}`);
      if (!this.busy()) this.scheduleRetry('nothing');
      return;
    }
    // Unpaired while it was read: what was read is no pairing any more.
    if (this.unpairs !== unpairs) return;
    const keys = sessionKeys(stored);
    this.onlyUnconfirmed = keys !== null && keys.key === null;
    if (keys === null) {
      if (this.currentStatus.kind !== 'pairing_failed') {
        this.setStatus(stored.kind === 'old' ? { kind: 'old_pairing' } : { kind: 'not_paired' });
      }
      return;
    }
    // Read again: the load above gave other calls a turn.
    if (this.busy()) return;
    this.running = this.scan({ kind: 'session', keys }).finally(() => {
      this.running = null;
    });
    return this.running;
  }

  /** Reconnects now, on every port, skipping any scheduled backoff delay. */
  async reconnectNow(): Promise<void> {
    this.clearRetry();
    this.attempt = 0;
    this.fullSearchAt = null;
    await this.ensureConnected();
  }

  /** Pairs with the six-digit code shown by the desktop app. */
  async pair(code: string): Promise<PairResult> {
    if (!/^\d{6}$/.test(code)) {
      return { ok: false, reason: 'bad_code', message: en(trMark('The code has six digits.')) };
    }
    this.pairs++;
    try {
      return await this.pairWith(code);
    } finally {
      this.pairs--;
    }
  }

  /** Pairings begun and not ended. */
  private pairs = 0;

  private async pairWith(code: string): Promise<PairResult> {
    this.clearRetry();
    const unpairs = this.unpairs;
    // The user waits: a search for the app this browser was paired with ends now.
    if (this.lookingForApp) this.callOffSearch('pairing');
    if (this.running) await this.running.catch(() => {});
    this.dropSocket(1000, 'pairing');
    this.setStatus({ kind: 'pairing' });
    this.keptAfterCut = false;
    // A new pairing drops keys still waiting to be confirmed (never the pairing in force).
    await this.dropAllUnconfirmed('a new pairing started');
    let result: PairResult = { ok: false, reason: 'error', message: en(trMark('Pairing did not finish.')) };
    // The user forgot the pairing meanwhile, or the store still holds one it could not forget: none is made.
    let forgotten = true;
    if (this.toForget) forgotten = await this.clearPairing();
    if (!forgotten || this.unpairs !== unpairs) {
      this.setStatus({ kind: 'not_paired' });
      return result;
    }
    this.running = this.scan({ kind: 'pair', code }, (r) => {
      result = r;
    }).finally(() => {
      this.running = null;
    });
    await this.running;
    return result;
  }

  /**
   * The user's own unpair: forgets the link key and closes the link. A pairing
   * under way ends too. When the store cannot forget the key now, this client
   * does not use it any more, and it is forgotten the next time one is needed.
   */
  async unpair(): Promise<void> {
    this.unpairs++;
    this.clearRetry();
    this.callOffSearch('unpaired');
    this.dropSocket(1000, 'unpaired');
    this.keptAfterCut = false;
    this.onlyUnconfirmed = false;
    this.outbox = [];
    this.outboxChanged();
    this.setStatus({ kind: 'not_paired' });
    await this.clearPairing();
  }

  /** How often the user unpaired: what was begun before the last time does not go on. */
  private unpairs = 0;
  /** The pairing the user wanted forgotten is still in the store. */
  private toForget = false;

  /** Forgets the stored pairing. False when the store failed; then it is tried again (`ensureConnected`, `pair`). */
  private async clearPairing(): Promise<boolean> {
    this.toForget = true;
    try {
      await this.o.pairing.clear();
      this.toForget = false;
    } catch (e) {
      this.o.log(`could not forget the pairing: ${String(e)}`);
    }
    return !this.toForget;
  }

  /**
   * Sends a message. When no session is open the message is kept in the
   * outbox if `queue` is true (sent once after the next `welcome`), and not
   * sent otherwise. Returns the id it was sent with, or null.
   */
  send(msg: Outgoing, queue = false): string | null {
    if (EXCHANGE_TYPES.includes(msg.type)) throw new Error(`${msg.type} belongs to the link exchanges`);
    const held = !this.synced && (HELD_UNTIL_SYNCED.includes(msg.type) || waitsBehind(msg, this.outbox));
    if (this.isReady && this.socket && !held) return this.write(this.socket, msg);
    if (queue) {
      this.outbox.push(msg);
      this.trimOutbox();
      this.outboxChanged();
      void this.ensureConnected();
    }
    return null;
  }

  /**
   * Sends the held `decision`, `stop` and `undo` messages once the session
   * is synced, keeping only those `keep` accepts (the caller drops those for
   * tasks the engine no longer has). Does nothing before `synced`.
   */
  releaseHeld(keep: (msg: HeldMessage) => boolean): void {
    if (!this.isSynced) return;
    const before = this.outbox.length;
    this.outbox = this.outbox.filter((m) => !isHeld(m) || keep(m));
    if (this.outbox.length !== before) this.outboxChanged();
    this.flush();
  }

  /** Takes back kept messages that are no longer true (`drop` names them) before they are sent. */
  takeBack(drop: (msg: Outgoing) => boolean): void {
    const kept = this.outbox.filter((m) => !drop(m));
    if (kept.length === this.outbox.length) return;
    this.outbox = kept;
    this.outboxChanged();
  }

  /** Stops the client for good (used by tests and on extension shutdown). */
  dispose(): void {
    this.stopped = true;
    this.clearRetry();
    this.dropSocket(1000, 'disposed');
  }

  // ---------------------------------------------------------------------

  /** Whether a scan runs, a pairing was begun, a session is open, or the client was stopped; read fresh after an await. */
  private busy(): boolean {
    return this.running !== null || this.pairs > 0 || this.isReady || this.stopped;
  }

  /** Whether the client was stopped; read fresh after an await. */
  private halted(): boolean {
    return this.stopped;
  }

  /** Whether the next search for the paired app covers every port. */
  private fullSearchDue(now: number): boolean {
    if (this.fullSearchAt === null) return true;
    // Another program answered somewhere: the app may have had to take a higher port.
    if (this.fullSearchFound !== 'nothing') return true;
    return now - this.fullSearchAt >= FULL_SEARCH_EVERY_MS || now < this.fullSearchAt;
  }

  /** Ends the search or the pairing that is running, without waiting for its ports. */
  private callOffSearch(reason: string): void {
    if (this.running === null) return;
    this.search++;
    this.dropSocket(1000, reason);
    this.waitingFor?.();
  }

  private setStatus(s: LinkStatus): void {
    this.currentStatus = s;
    this.events.status?.(s);
  }

  private outboxChanged(): void {
    this.events.outbox?.(this.outbox.slice());
  }

  /** Keeps the outbox within its count and its bytes, dropping the oldest messages. */
  private trimOutbox(): void {
    let bytes = 0;
    for (const m of this.outbox) bytes += this.sizeOf(m);
    for (let old = this.outbox[0]; old !== undefined && (this.outbox.length > this.o.outboxMax || bytes > this.o.outboxMaxBytes); old = this.outbox[0]) {
      bytes -= this.sizeOf(old);
      this.outbox.shift();
      this.o.log(`outbox full: dropped the oldest message (${old.type})`);
      this.events.lost?.({ type: old.type, why: 'outbox_full' });
    }
  }

  private readonly sizes = new WeakMap<Outgoing, number>();

  private sizeOf(m: Outgoing): number {
    let n = this.sizes.get(m);
    if (n === undefined) {
      n = utf8Length(JSON.stringify(m));
      this.sizes.set(m, n);
    }
    return n;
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

  private clearSyncTimer(): void {
    if (this.syncTimer !== null) {
      clearTimeout(this.syncTimer);
      this.syncTimer = null;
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
    this.clearSyncTimer();
    const s = this.socket;
    this.socket = null;
    this.ready = false;
    this.synced = false;
    if (s) closeQuietly(s, code, reason);
  }

  private scheduleRetry(found: Found): void {
    if (this.stopped) return;
    this.clearRetry();
    const delay = backoffDelay(this.attempt, this.o.backoffBaseMs, this.o.backoffCapMs, this.o.random);
    this.attempt++;
    const base = this.everConnected ? ({ kind: 'disconnected', retryInMs: delay, found } as const) : ({ kind: 'app_not_found', retryInMs: delay, found } as const);
    this.setStatus(this.onlyUnconfirmed ? { ...base, unconfirmed: true } : base);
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
        this.waitingFor = null;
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
      this.waitingFor = () => done(false);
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
   *
   * With unconfirmed keys (section 2, "Pending pairing") the engine's proof
   * is checked against each key: the one it is right under is the key the
   * engine holds. That key becomes the pairing and the others are dropped,
   * before anything is sent. A proof that is right under no key settles
   * nothing.
   */
  private async session(socket: SocketLike, reader: Reader, port: number, keys: SessionKeys): Promise<SessionOutcome> {
    const ne = this.o.nonce();
    const helloId = this.write(socket, { type: 'hello', nonce: encodeB64(ne), ext_version: this.o.extVersion, say_now: true });
    if (helloId === null) return next('could not send');
    const challenge = await this.answer(reader, helloId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in challenge)) return next(challenge.why, challenge.saw);
    if (challenge.type === 'error') {
      if (challenge.code === 'not_paired') return { kind: 'next', why: 'error not_paired', saw: 'closed', noKey: true };
      return next(`error ${challenge.code}`, 'stranger');
    }
    if (challenge.type !== 'challenge') return next(`unexpected ${challenge.type}`, 'stranger');
    const ng = decodeB64(challenge.nonce);
    // A nonce sent back as the engine's own is a reflection, never an engine.
    if (ng === null || sameBytes(ng, ne)) return next('reflected nonce', 'stranger');
    let key: Bytes | null = null;
    // Every key is checked, whichever is right.
    for (const k of keys.key ? [keys.key, ...keys.unconfirmed] : keys.unconfirmed) {
      if ((await verifyProof(k, LABELS.linkEngine, port, ne, ng, challenge.proof)) && key === null) key = k;
    }
    if (this.socket !== socket) return { kind: 'superseded' };
    if (key === null) return { kind: 'next', why: 'wrong engine proof', saw: 'stranger', noKey: true };
    if (keys.unconfirmed.length > 0) {
      const keptNew = key !== keys.key;
      // Told to the user with the next session that opens, even if this one goes no further.
      this.keptAfterCut = keptNew;
      try {
        await this.o.pairing.save(key);
        this.o.log(keptNew ? 'the engine holds the newer key: it is now the pairing' : 'the engine holds the earlier key: unconfirmed keys dropped');
      } catch (e) {
        this.o.log(`could not settle the unconfirmed keys: ${String(e)}`);
      }
      if (this.socket !== socket) return { kind: 'superseded' };
    }
    const mine = await proof(key, LABELS.linkExtension, port, ne, ng);
    if (this.socket !== socket) return { kind: 'superseded' };
    const proveId = this.write(socket, { type: 'prove', proof: encodeB64(mine) });
    if (proveId === null) return next('could not send');
    const welcome = await this.answer(reader, proveId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in welcome)) return next(welcome.why, welcome.saw);
    if (welcome.type === 'welcome') return { kind: 'welcome', welcome };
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
    if (pairId === null) return passOn('could not send', NOTHING);
    const challenge = await this.answer(reader, pairId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in challenge)) return passOn(challenge.why, challenge.saw === 'old_version' ? { kind: 'old_version' } : NOTHING);
    if (challenge.type === 'error') {
      const note: PairNote =
        challenge.code === 'pairing_closed'
          ? { kind: 'closed', at: 'pair', cause: challenge.cause }
          : challenge.code === 'busy'
            ? { kind: 'busy' }
            : NOTHING;
      return passOn(`error ${challenge.code}`, note);
    }
    if (challenge.type !== 'pair_challenge') return passOn(`unexpected ${challenge.type}`, NOTHING);
    const ng = decodeB64(challenge.nonce);
    // A nonce sent back as the engine's own is a reflection, never an engine.
    if (ng === null || sameBytes(ng, ne)) return passOn('reflected nonce', NOTHING);
    // A fresh scalar for this port and these nonces: nothing from another port's exchange is reused.
    const party = CPaceParty.start('extension', { code, origin: this.o.origin, port, ne, ng });
    // From here on the engine counts an attempt: anything but a clear answer spends this code on this port.
    const shareId = this.write(socket, { type: 'pair_share', share: party.share });
    if (shareId === null) return passOn('could not send', INCOMPLETE, true);
    const reply = await this.answer(reader, shareId);
    if (this.socket !== socket) return { kind: 'superseded', spent: true };
    if (!('type' in reply)) return passOn(`after pair_share: ${reply.why}`, INCOMPLETE, true);
    if (reply.type === 'error') {
      if (reply.code === 'pairing_closed') return passOn('pairing_closed after pair_share', { kind: 'closed', at: 'attempt', cause: reply.cause });
      // The real engine refuses a share only from a peer that is not an honest extension.
      if (reply.code === 'bad_message') return passOn('bad_message after pair_share', FAILED_CHECK, true);
      // The engine's random source failed: a problem of the app, not a wrong code.
      if (reply.code === 'internal') return passOn('internal after pair_share', APP_PROBLEM);
      return passOn(`error ${reply.code} after pair_share`, INCOMPLETE, true);
    }
    if (reply.type !== 'pair_reply') return passOn(`unexpected ${reply.type}`, INCOMPLETE, true);
    // Invalid, non-canonical, the identity or our own share: refused before any tag is sent.
    const keys = party.finish(reply.share);
    if (keys === null) return passOn('refused share', FAILED_CHECK, true);
    const confirmId = this.write(socket, { type: 'pair_confirm', confirm: keys.ownTag });
    if (confirmId === null) return passOn('could not send', INCOMPLETE, true);
    const paired = await this.answer(reader, confirmId);
    if (this.socket !== socket) return { kind: 'superseded', spent: true };
    if (!('type' in paired)) return passOn(`after pair_confirm: ${paired.why}`, INCOMPLETE, true);
    if (paired.type === 'error') {
      if (paired.code === 'bad_code') return passOn('bad_code', { kind: 'bad_code' });
      if (paired.code === 'pairing_closed') return passOn('pairing_closed after pair_confirm', { kind: 'closed', at: 'attempt', cause: paired.cause });
      return passOn(`error ${paired.code} after pair_confirm`, INCOMPLETE, true);
    }
    if (paired.type !== 'paired') return passOn(`unexpected ${paired.type}`, INCOMPLETE, true);
    // The engine's tag is checked in full before anything is used; a wrong one discards the exchange.
    if (!keys.checkPeerTag(paired.confirm)) return passOn('wrong engine tag in paired', FAILED_CHECK, true);
    return { kind: 'paired', key: keys.linkKey };
  }

  /**
   * Section 2, pairing steps 8 and 9: the session exchange with the new key,
   * on the connection whose `paired` was right. The engine holds the key as
   * pending and keeps it on a right `prove`; the extension keeps it on
   * `welcome`. The new key is written as unconfirmed right before `prove`,
   * so that if the connection ends between the two, the next session
   * exchange can tell which key the engine kept; it is dropped again when
   * the engine's answer shows it did not keep it.
   */
  private async confirmPairing(socket: SocketLike, reader: Reader, port: number, key: Bytes): Promise<ConfirmOutcome> {
    const ne = this.o.nonce();
    const helloId = this.write(socket, { type: 'hello', nonce: encodeB64(ne), ext_version: this.o.extVersion, say_now: true });
    if (helloId === null) return failed('could not send hello');
    const challenge = await this.answer(reader, helloId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!('type' in challenge)) return failed(`after paired: ${challenge.why}`);
    if (challenge.type === 'error') return failed(`error ${challenge.code} after paired`);
    if (challenge.type !== 'challenge') return failed(`unexpected ${challenge.type} after paired`);
    const ng = decodeB64(challenge.nonce);
    if (ng === null || sameBytes(ng, ne)) return failed('reflected nonce');
    const right = await verifyProof(key, LABELS.linkEngine, port, ne, ng, challenge.proof);
    if (this.socket !== socket) return { kind: 'superseded' };
    if (!right) return failed('challenge proof wrong under the new key');
    const mine = await proof(key, LABELS.linkExtension, port, ne, ng);
    if (this.socket !== socket) return { kind: 'superseded' };
    try {
      await this.o.pairing.addUnconfirmed(key);
    } catch (e) {
      return { kind: 'failed', why: 'could not store the new key', error: en(trMark('The pairing could not be stored: {error}'), { error: String(e) }) };
    }
    if (this.socket !== socket) return { kind: 'superseded' };
    const proveId = this.write(socket, { type: 'prove', proof: encodeB64(mine) });
    if (proveId === null) {
      // Nothing was sent, so the engine cannot have kept the key.
      await this.forget(key);
      return failed('could not send prove');
    }
    const welcome = await this.answer(reader, proveId);
    if (this.socket !== socket) return { kind: 'superseded' };
    if ('type' in welcome && welcome.type === 'welcome') {
      try {
        await this.o.pairing.save(key);
      } catch (e) {
        // The key stays unconfirmed beside the earlier one; the next session exchange settles it.
        this.o.log(`could not store the new pairing: ${String(e)}`);
      }
      if (this.socket !== socket) return { kind: 'superseded' };
      return { kind: 'welcome', welcome };
    }
    if ('type' in welcome && welcome.type === 'error' && (welcome.code === 'unauthorized' || welcome.code === 'pairing_closed')) {
      // The engine dropped its pending pairing: it did not keep the new key.
      await this.forget(key);
      return failed(`error ${welcome.code} after prove`);
    }
    if ('type' in welcome && welcome.type === 'error' && welcome.code === 'internal') {
      // The engine could not save the pairing: it wrote nothing, and its earlier pairing stays in force.
      await this.forget(key);
      return { kind: 'failed', why: 'error internal after prove: the engine could not save the pairing', notSaved: welcome.message };
    }
    // Closed, no answer or anything else: the engine may have kept either key.
    const why = 'type' in welcome ? `unexpected ${welcome.type === 'error' ? `error ${welcome.code}` : welcome.type}` : welcome.why;
    return failed(`after prove: ${why}; both keys kept until the engine shows which it holds`);
  }

  /** Drops every unconfirmed key; the pairing in force, if any, stays. Returns whether one was dropped. */
  private async dropAllUnconfirmed(why: string): Promise<boolean> {
    let stored: StoredPairing;
    try {
      stored = await this.o.pairing.load();
    } catch (e) {
      this.o.log(`could not read the pairing: ${String(e)}`);
      return false;
    }
    const keys = sessionKeys(stored);
    if (keys === null || keys.unconfirmed.length === 0) return false;
    for (const k of keys.unconfirmed) await this.forget(k);
    this.o.log(`unconfirmed keys dropped: ${why}`);
    return true;
  }

  private async forget(key: Bytes): Promise<void> {
    try {
      await this.o.pairing.dropUnconfirmed(key);
    } catch (e) {
      this.o.log(`could not drop an unconfirmed key: ${String(e)}`);
    }
  }

  /** The ports `code` must not be sent to again, with what their exchange left for the user. */
  private spentPorts(code: string): Map<number, PairNote> {
    const now = this.o.now();
    for (const [c, e] of this.spentCodes) if (e.until <= now) this.spentCodes.delete(c);
    let entry = this.spentCodes.get(code);
    if (!entry) {
      entry = { until: now + SPENT_KEEP_MS, ports: new Map() };
      this.spentCodes.set(code, entry);
    }
    return entry.ports;
  }

  /** Reports a pairing that did not pair; an earlier pairing, if any, stays in force and is looked for again. */
  private async pairingFailed(f: Failure, onPair?: (r: PairResult) => void): Promise<void> {
    this.setStatus({ kind: 'pairing_failed', ...f });
    onPair?.({ ok: false, ...f });
    const unpairs = this.unpairs;
    const keys = await this.keysLeft();
    if (this.unpairs !== unpairs) return;
    this.onlyUnconfirmed = keys !== null && keys.key === null;
    if (keys !== null && !this.busyElsewhere()) this.scheduleRetry(foundFrom(new Set()));
  }

  /** The keys stored now; `unread` when the store cannot be read. */
  private async keysLeft(unread: SessionKeys | null = null): Promise<SessionKeys | null> {
    try {
      return sessionKeys(await this.o.pairing.load());
    } catch (e) {
      this.o.log(`could not read the pairing: ${String(e)}`);
      return unread;
    }
  }

  /** Whether a session is open or the client was stopped; read fresh after an await. */
  private busyElsewhere(): boolean {
    return this.isReady || this.stopped;
  }

  private async scan(mode: { kind: 'session'; keys: SessionKeys } | { kind: 'pair'; code: string }, onPair?: (r: PairResult) => void): Promise<void> {
    if (this.stopped) return;
    const search = ++this.search;
    this.lookingForApp = mode.kind === 'session';
    /** Whether this search was called off or the client stopped; read fresh after an await. */
    const ended = (): boolean => this.halted() || this.search !== search;
    const now = this.o.now();
    const known = this.port === 0 ? this.o.ports[0] : this.port;
    const full = mode.kind === 'pair' || known === undefined || this.fullSearchDue(now);
    if (full && mode.kind === 'session') this.fullSearchAt = now;
    if (mode.kind === 'session') this.setStatus(this.onlyUnconfirmed ? { kind: 'connecting', unconfirmed: true } : { kind: 'connecting' });
    const seen = new Set<Saw>();
    /** In this round, an engine answered that holds none of the keys. */
    let answeredNoKey = false;
    const notes: PairNote[] = [];
    const spent = mode.kind === 'pair' ? this.spentPorts(mode.code) : new Map<number, PairNote>();
    const ports = known === undefined || mode.kind === 'pair' ? this.o.ports : full ? [known, ...this.o.ports.filter((p) => p !== known)] : [known];
    for (const port of ports) {
      if (ended()) return;
      const before = spent.get(port);
      if (before) {
        // This code was already spent on this port: it never goes there again.
        this.o.log(`port ${port}: this code was spent here already`);
        notes.push(before);
        continue;
      }
      const socket = await this.open(port);
      if (!socket) continue;
      if (ended()) {
        closeQuietly(socket, 1000, 'stopped');
        return;
      }
      this.dropSocket(1000, 'replaced');
      this.socket = socket;
      this.nextId = 1;
      this.lastInbound = this.o.now();
      const reader = new Reader(socket, (why) => this.events.invalid?.(why));
      this.waitingFor = () => reader.cancel();
      if (mode.kind === 'pair') {
        const out = await this.pairOn(socket, reader, port, mode.code);
        if (out.kind === 'superseded' || this.socket !== socket) {
          if (out.kind === 'superseded' && out.spent === true) spent.set(port, INCOMPLETE);
          return superseded(socket);
        }
        if (out.kind === 'next') {
          this.o.log(`port ${port}: ${out.why}`);
          notes.push(out.note);
          if (out.spent) spent.set(port, out.note);
          this.dropSocket(1000, 'not paired here');
          continue;
        }
        // A right tag: the code is used up on this engine whatever happens next.
        spent.set(port, INCOMPLETE);
        const conf = await this.confirmPairing(socket, reader, port, out.key);
        if (conf.kind === 'superseded' || this.socket !== socket) return superseded(socket);
        if (conf.kind === 'welcome') {
          this.opened(socket, reader, port, conf.welcome);
          onPair?.({ ok: true });
          return;
        }
        // Pairing did not complete. Stop: no other port gets this code.
        this.o.log(`port ${port}: ${conf.why}`);
        this.dropSocket(1000, 'pairing did not complete');
        const f: Failure =
          conf.notSaved !== undefined
            ? failure('not_saved', undefined, conf.notSaved)
            : conf.error === undefined
              ? failure('incomplete')
              : { reason: 'error', message: conf.error };
        await this.pairingFailed(f, onPair);
        return;
      }
      const out = await this.session(socket, reader, port, mode.keys);
      if (out.kind === 'superseded' || this.socket !== socket) return superseded(socket);
      if (out.kind === 'welcome') {
        this.opened(socket, reader, port, out.welcome);
        return;
      }
      this.o.log(`port ${port}: ${out.why}`);
      if (out.saw) seen.add(out.saw);
      if (out.noKey) answeredNoKey = true;
      this.dropSocket(1000, 'not the paired engine');
    }
    if (ended()) return;
    if (mode.kind === 'pair') {
      await this.pairingFailed(pairFailure(notes), onPair);
      return;
    }
    // Section 2, "Pending pairing": a whole round in which an engine answered and none proved with
    // any key means the engine that made the unconfirmed keys is up and did not keep them. (A key
    // that was proved with was settled on the spot.) A round with no answer at all settles nothing.
    if (full && answeredNoKey && mode.keys.unconfirmed.length > 0 && (await this.dropAllUnconfirmed('a whole round found no engine holding them'))) {
      if (ended()) return;
      const left = await this.keysLeft(mode.keys);
      if (ended()) return;
      this.onlyUnconfirmed = left !== null && left.key === null;
      if (left === null) {
        // A first pairing that was never confirmed: this browser is not paired.
        this.setStatus({ kind: 'not_paired' });
        return;
      }
    }
    const found = foundFrom(seen);
    if (full) this.fullSearchFound = found;
    // A search of one port says nothing about what the others hold.
    this.scheduleRetry(found === 'nothing' ? this.fullSearchFound : found);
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

  private opened(socket: SocketLike, reader: Reader, port: number, welcome: WelcomeMsg): void {
    const { app_version: appVersion, path_style: pathStyle, extension_version: extensionVersion } = welcome;
    this.ready = true;
    this.synced = false;
    this.port = port;
    this.attempt = 0;
    this.everConnected = true;
    this.generation++;
    this.clearSyncTimer();
    this.syncTimer = setTimeout(() => {
      this.syncTimer = null;
      if (this.socket !== socket || this.synced) return;
      // Section 3, "After welcome": a session whose engine never finished telling its tasks has failed.
      this.o.log(`no synced within ${this.o.syncTimeoutMs} ms of welcome: reconnecting`);
      this.lost();
    }, this.o.syncTimeoutMs);
    socket.onmessage = (ev) => this.receive(socket, ev.data);
    socket.onclose = () => {
      if (this.socket === socket) this.lost();
    };
    socket.onerror = () => {
      if (this.socket === socket) this.lost();
    };
    this.startPing(socket);
    // The browser's details go first, before anything else the extension originates in this session:
    // the engine has proven that it holds the key, so only now is it told which browser this is.
    this.write(socket, { type: 'client_info', ...this.o.client() });
    const sites = this.o.sites();
    if (sites.length > 0) this.write(socket, { type: 'sites', sites });
    this.onlyUnconfirmed = false;
    const kept = this.keptAfterCut;
    this.keptAfterCut = false;
    this.setStatus(kept ? { kind: 'connected', port, appVersion, pathStyle, keptAfterCut: true } : { kind: 'connected', port, appVersion, pathStyle });
    this.events.welcome?.({ port, appVersion, pathStyle, generation: this.generation, ...(extensionVersion === undefined ? {} : { extensionVersion }) });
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
    // Before `synced`, decisions, stops and undos stay, in order, for `releaseHeld`. So do messages and
    // replies that came after a stop: the reply must not run, and the message begins something new.
    const held: Outgoing[] = [];
    for (const [i, msg] of pending.entries()) {
      if (!this.synced && (HELD_UNTIL_SYNCED.includes(msg.type) || waitsBehind(msg, held))) {
        held.push(msg);
        continue;
      }
      if (this.write(socket, msg) === null && socket.readyState !== OPEN) {
        // The socket went away while flushing: keep the rest, in order.
        this.outbox = pending.slice(i).concat(this.outbox);
        break;
      }
    }
    this.outbox = held.concat(this.outbox);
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
    if (!isSessionMessage(m)) {
      // Only meaningful during the exchanges.
      this.events.invalid?.(`${m.type} after welcome`);
      return;
    }
    if (m.type === 'synced') {
      // Sent once per session.
      if (this.synced) {
        this.events.invalid?.('a second synced in one session');
        return;
      }
      this.synced = true;
      this.clearSyncTimer();
    } else if (!this.synced && !BEFORE_SYNCED.includes(m.type)) {
      // Section 3, "After welcome": before `synced` the engine sends only the mode, the settings, task states, cards and approvals.
      this.events.invalid?.(`${m.type} before synced`);
      return;
    }
    this.events.message?.(m);
  }

  private lost(): void {
    this.dropSocket(1000, 'lost');
    // A client that was disposed of schedules nothing (`scheduleRetry`).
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

/** Section 2, "If no port pairs": the first of these that applies. */
function pairFailure(notes: readonly PairNote[]): Failure {
  const has = (kind: PairNote['kind']): boolean => notes.some((n) => n.kind === kind);
  if (has('incomplete')) return failure('incomplete');
  if (has('failed_check')) return failure('failed_check');
  // Before a wrong code: an engine that failed on its side never judged the code.
  if (has('app_problem')) return failure('app_problem');
  if (has('bad_code')) return failure('bad_code');
  const closed = notes.filter((n): n is Extract<PairNote, { kind: 'closed' }> => n.kind === 'closed');
  const onAttempt = closed.find((n) => n.at === 'attempt');
  if (onAttempt) return failure('pairing_closed', onAttempt.cause);
  if (has('busy')) return failure('busy');
  if (has('old_version')) return failure('needs_update');
  // Every engine answered `pairing_closed` to `pair`, or nothing answered: an engine
  // that gave a reason other than "no code open" says the most about the user's code.
  const told = closed.find((n) => n.cause !== 'none_open');
  return failure('pairing_closed', told ? told.cause : 'none_open');
}

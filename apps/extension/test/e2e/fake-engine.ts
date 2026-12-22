/**
 * A fake Galamay engine for end-to-end tests: a WebSocket server that follows
 * docs/protocol.md section 2 (path, Host and Origin checks, frame limits, the
 * pairing exchange by CPace with attempts counted and a rate limit, and the
 * session exchange with real keys and proofs) and records everything the
 * extension sends. Tests drive the rest of the conversation by hand.
 *
 * The engine's side of CPace is written here from the spec, apart from the
 * extension's own code (src/shared/cpace.ts): hashes and HMAC come from
 * node:crypto, and only the group operations from @noble/curves. So a
 * mistake in the extension's encoding does not hide on this side.
 */
import { createServer, type IncomingMessage, type Server } from 'node:http';
import { createHash, createHmac, randomBytes, timingSafeEqual } from 'node:crypto';
import { ristretto255, ristretto255_hasher } from '@noble/curves/ed25519.js';
import { bytesToNumberLE } from '@noble/curves/utils.js';
import type { Duplex } from 'node:stream';
import { WebSocketServer, WebSocket, type RawData } from 'ws';
import { MAX_FRAME_BYTES } from '../../src/shared/protocol.ts';
import type { ExtensionMessage, PathStyle } from '../../src/shared/protocol.ts';
import { validateExtensionMessage } from '../../src/shared/validate.ts';

export interface UpgradeAttempt {
  path: string;
  host: string | undefined;
  origin: string | undefined;
  accepted: boolean;
}

type Waiter = { pred: (m: ExtensionMessage) => boolean; resolve: (m: ExtensionMessage) => void };


/** Section 2: HMAC-SHA-256 over label, zero byte, port (2 bytes), Ne, Ng. */
function makeProof(key: Buffer, label: string, port: number, ne: Buffer, ng: Buffer): Buffer {
  const p = Buffer.alloc(2);
  p.writeUInt16BE(port);
  return createHmac('sha256', key).update(Buffer.concat([Buffer.from(label, 'ascii'), Buffer.from([0]), p, ne, ng])).digest();
}

/** Canonical base64url without padding of exactly `n` bytes, or null. */
function fromB64(s: string, n = 32): Buffer | null {
  if (!new RegExp(`^[A-Za-z0-9_-]{${Math.ceil((n * 8) / 6)}}$`).test(s)) return null;
  const b = Buffer.from(s, 'base64url');
  return b.length === n && b.toString('base64url') === s ? b : null;
}

// ---- CPace, the engine's side (section 2, "Pairing") ------------------------

const ascii = (s: string): Buffer => Buffer.from(s, 'ascii');
const sha512 = (b: Buffer): Buffer => createHash('sha512').update(b).digest();

/** `lv(x)`: unsigned LEB128 length, then x. */
function lv(x: Buffer): Buffer {
  const head: number[] = [];
  let n = x.length;
  do {
    const low = n & 0x7f;
    n >>>= 7;
    head.push(n > 0 ? low | 0x80 : low);
  } while (n > 0);
  return Buffer.concat([Buffer.from(head), x]);
}
const lvCat = (...parts: Buffer[]): Buffer => Buffer.concat(parts.map(lv));

/** One engine side of one pairing exchange. */
interface EngineExchange {
  y: bigint;
  yb: Buffer;
  sid: Buffer;
}

function startExchange(code: string, origin: string, port: number, ne: Buffer, ng: Buffer): EngineExchange {
  const p = Buffer.alloc(2);
  p.writeUInt16BE(port);
  const ci = lvCat(ascii('galamay pairing v3'), ascii('extension'), ascii(origin), ascii('engine'), p);
  const sid = Buffer.concat([ne, ng]);
  const dsi = ascii('CPaceRistretto255');
  const prs = ascii(code);
  // len_zpad = 128 - len(lv(PRS)) - len(lv(DSI)) - 1; both lengths are under 128, so each prefix is one byte.
  const zpad = Buffer.alloc(Math.max(0, 128 - (1 + prs.length) - (1 + dsi.length) - 1));
  if (!ristretto255_hasher.deriveToCurve) throw new Error('no element derivation');
  const g = ristretto255_hasher.deriveToCurve(sha512(lvCat(dsi, prs, zpad, ci, sid)));
  let y = 0n;
  while (y === 0n) y = ristretto255.Point.Fn.create(bytesToNumberLE(randomBytes(64)));
  return { y, yb: Buffer.from(g.multiply(y).toBytes()), sid };
}

/** Takes the extension's share: null when it must be refused (section 2, step 4). */
function finishExchange(x: EngineExchange, share: string): { ta: Buffer; tb: Buffer; linkKey: Buffer } | null {
  const ya = fromB64(share);
  if (!ya || ya.equals(x.yb)) return null;
  let point;
  try {
    point = ristretto255.Point.fromBytes(ya);
  } catch {
    return null;
  }
  if (point.is0()) return null;
  const k = point.multiply(x.y);
  if (k.is0()) return null;
  const aIn = lvCat(ya, ascii('extension'));
  const bIn = lvCat(x.yb, ascii('engine'));
  const transcript = Buffer.concat([aIn, bIn]);
  const isk = sha512(Buffer.concat([lvCat(ascii('CPaceRistretto255_ISK'), x.sid, Buffer.from(k.toBytes())), transcript]));
  const macKey = sha512(Buffer.concat([ascii('CPaceMac'), x.sid, isk]));
  return {
    ta: createHmac('sha512', macKey).update(aIn).digest(),
    tb: createHmac('sha512', macKey).update(bIn).digest(),
    linkKey: sha512(lvCat(ascii('galamay link key v3'), isk, transcript)).subarray(0, 32),
  };
}

/** A stable preview token for a call preview, as the engine makes one from what the user sees. */
export function previewOf(task: string, call: Record<string, unknown>): string {
  const fields = Object.fromEntries(Object.entries(call).filter(([k]) => k !== 'preview'));
  return createHash('sha256').update(`galamay preview v2\0${task}\0${JSON.stringify(fields)}`).digest('base64url');
}

/** The `cause` of an `error` `pairing_closed` (section 2, "Why pairing is closed"). */
export type ClosedCause =
  | 'none_open'
  | 'expired'
  | 'replaced'
  | 'cancelled'
  | 'used'
  | 'attempts'
  | 'all_started'
  | 'finishing'
  | 'unfinished';

/** How a code ended, as the app is told (section 2, "What the desktop app is told"). */
export type CodeEnd = 'paired' | 'unfinished' | 'attempts' | 'expired' | 'replaced' | 'cancelled';

/**
 * A task as the engine holds it, built from what the test sent: its last
 * state, every card by id, and the calls of its open request that are still
 * undecided (each with the preview it was first offered with).
 */
export interface KnownTask {
  tab: number;
  state: string;
  reason?: string;
  cards: Map<string, Record<string, unknown>>;
  approval: Array<Record<string, unknown> & { call_id: string; preview: string }> | null;
}

const OPEN_STATES = ['running', 'waiting_approval', 'paused'];

const MODE_ORDER = ['manual', 'accept_edits', 'auto', 'bypass'] as const;
/** The engine's words on the cards of a batch a user message cancelled (section 9, "The user speaks"). */
export const USER_SPOKE = 'Not run: your message in the chat came before these calls ran, so they were cancelled.';
type ModeName = (typeof MODE_ORDER)[number];

/** A card without `allowed_by_mode`. */
function withoutMode(card: Record<string, unknown>): Record<string, unknown> {
  return Object.fromEntries(Object.entries(card).filter(([k]) => k !== 'allowed_by_mode'));
}

/**
 * A call the approval mode let through in a batch that waits for the user's
 * answer on other calls: its card, the preview it was planned with, and the
 * lowest mode that lets it through (the test decides, as the engine would
 * from its risk and the task's taint).
 */
export interface ByModeCall {
  card: Record<string, unknown> & { call_id: string };
  preview: Record<string, unknown> & { call_id: string };
  allowedFrom: Exclude<ModeName, 'manual'>;
}

export class FakeEngine {
  /**
   * The origin of the extension under test, set by the fixtures before any
   * engine starts. A connection from any other origin is refused (and listed
   * in `upgrades` as not accepted): a Galamay extension in another browser on
   * this computer, for example one paired with the real app, looks for its
   * engine on the same ports and would otherwise reach this one and be
   * counted with the messages of the browser under test. An extension loaded
   * from the same folder has the same origin and cannot be told apart.
   */
  static extensionOrigin: string | null = null;
  readonly port: number;
  appVersion = '0.0.0-fake';
  pathStyle: PathStyle = 'posix';
  /** The attachment settings sent right after `mode` (section 3, "After welcome"). */
  appSettings: { long_results_as_file: boolean; ai_attachments: boolean; language?: string } = {
    long_results_as_file: false,
    ai_attachments: true,
    ...(process.env['GALAMAY_LANG'] === undefined ? {} : { language: process.env['GALAMAY_LANG'] }),
  };
  /** The user's saved prompts, sent with the settings. */
  prompts: Array<{ name: string; text: string }> = [];
  /** Files the engine holds, by `task id`: what `get_attachment` is answered from. */
  readonly files = new Map<string, Buffer>();
  /** While set, the part at this offset is answered with these bytes instead (a file that does not match). */
  corruptPart: { offset: number; data: Buffer } | null = null;
  /** Holds `bytes` as file `id` of `task` and returns the `Attachment` a `send_text` names it with. */
  holdFile(task: string, id: string, name: string, mime: string, bytes: Buffer): { id: string; name: string; mime: string; bytes: number; sha256: string } {
    this.files.set(`${task} ${id}`, bytes);
    return { id, name, mime, bytes: bytes.length, sha256: createHash('sha256').update(bytes).digest('hex') };
  }
  /** Every valid message received, in order, across connections. */
  readonly received: ExtensionMessage[] = [];
  readonly upgrades: UpgradeAttempt[] = [];
  /** Close codes the engine used, for assertions. */
  readonly closes: number[] = [];
  /** Sent automatically after each `chat_ready` with state `ready`, if set. */
  autoInstructions: string | null = null;
  /** While true, a right `prove` gets no answer: the session exchange stays open. */
  holdWelcome = false;
  /** While true, every `pair` is answered `busy`, as when the engine is flooded. */
  forceBusy = false;
  /** While true, the connection is cut right after a `pair_share` is read (and counted). */
  dropOnShare = false;
  /** Attempts started against the open code: counted when `pair_share` is read. */
  codeAttempts = 0;
  /** Started attempts that failed: refused share, wrong `Ta`, or connection ended before a right `Ta`. */
  codeFailed = 0;
  /**
   * What a right `prove` that confirms a pending pairing does: answer
   * `welcome` (`normal`); cut the connection before storing the key
   * (`cut_before`) or store it and then cut (`cut_after`); give no answer
   * without storing (`hold_before`) or after storing (`hold_after`).
   */
  pendingProve: 'normal' | 'cut_before' | 'cut_after' | 'hold_before' | 'hold_after' | 'not_saved' = 'normal';
  /** What the engine did with each `pair_share` and `pair_confirm`, in order, for assertions. */
  readonly pairLog: string[] = [];
  /** How each code ended, in order: the `cause` of the app's `pairing_closed` event. */
  readonly codeEnds: Array<CodeEnd> = [];
  /**
   * Section 3, "After welcome": `auto` names every task this engine holds
   * right after each `welcome` (its state, its cards, its undecided calls)
   * and then sends `synced`; `manual` sends nothing, so a test can send that
   * itself (with `restate()` or by hand) or leave it out.
   */
  syncMode: 'auto' | 'manual' = 'auto';
  /**
   * The approval mode (section 7, "Approval modes"): sent first after each
   * `welcome`. The extension may only lower it; `setModeInApp` sets any mode,
   * as the desktop app does.
   */
  approvalMode: 'manual' | 'accept_edits' | 'auto' | 'bypass' = 'manual';
  /** Calls the mode let through while their batch waits, by task (see `ByModeCall`); a lowering decides them again. */
  readonly byMode = new Map<string, ByModeCall[]>();
  /** The tasks this engine holds, in the order it first spoke of them. */
  readonly tasks = new Map<string, KnownTask>();

  private http: Server | null = null;
  private wss: WebSocketServer | null = null;
  private client: WebSocket | null = null;
  private code: string | null = null;
  /** Increases with each new code, so an exchange can tell that its code was replaced. */
  private codeGeneration = 0;
  /** How each code that ended did so, by generation. */
  private readonly endedBy = new Map<number, ClosedCause>();
  /** Section 2, "Pending pairing": the key of a right `Ta`, held for its connection only until a right `prove`. */
  private pending: { ws: WebSocket; key: Buffer; origin: string; generation: number; timer: NodeJS.Timeout } | null = null;
  /** Connections whose pending pairing was dropped, with how the code ended. */
  private readonly droppedOn = new WeakMap<WebSocket, ClosedCause>();
  /** Section 2: `pair` at most 10 per second after a burst of 20. */
  private pairTokens = 20;
  private pairRefilled = Date.now();
  private linkKey: Buffer | null = null;
  private pairedOrigin: string | null = null;
  private nextId = 1;
  private waiters: Waiter[] = [];
  /**
   * While true (the engine's behaviour), a decision is followed at once by
   * the cards of the decided calls and the new offer or `task_state`. False
   * holds them back for good: a test that needs the moment before the app
   * answered (its parts still arriving) sends what follows itself.
   */
  followDecisions = true;
  /** Every decision the engine made, in order, and which surface it came from. */
  readonly decided: Array<{ task: string; calls: string[]; allow: boolean; by: 'app' | 'extension' }> = [];
  /** What decisions made in the app still have to tell the panel (see `decideInApp`). */
  private readonly followUps: Array<() => void> = [];
  /** task -> call id -> preview of the open approval. */
  private readonly open = new Map<string, Map<string, string>>();

  constructor(port = 47615) {
    this.port = port;
  }

  async start(): Promise<void> {
    const wss = new WebSocketServer({ noServer: true, maxPayload: 4 * MAX_FRAME_BYTES });
    const http = createServer((_req, res) => res.writeHead(404).end());
    http.on('upgrade', (req: IncomingMessage, socket: Duplex, head: Buffer) => this.upgrade(wss, req, socket, head));
    await new Promise<void>((resolve, reject) => {
      http.once('error', reject);
      http.listen(this.port, '127.0.0.1', () => resolve());
    });
    this.http = http;
    this.wss = wss;
  }

  /** Simulates the engine dying: drops every connection and stops listening. */
  async stop(): Promise<void> {
    // Nothing of a pending pairing survives the engine stopping.
    this.dropPending('unfinished');
    if (this.wss) for (const c of this.wss.clients) c.terminate();
    this.client = null;
    this.wss?.close();
    this.wss = null;
    const http = this.http;
    this.http = null;
    if (http) {
      http.closeAllConnections();
      await new Promise<void>((resolve) => http.close(() => resolve()));
    }
  }

  get connected(): boolean {
    return this.client !== null && this.client.readyState === WebSocket.OPEN;
  }

  get paired(): boolean {
    return this.linkKey !== null;
  }

  /** The link key this engine stored, as hex, or null. */
  get linkKeyHex(): string | null {
    return this.linkKey?.toString('hex') ?? null;
  }

  /** Whether a code is open. */
  get pairingOpen(): boolean {
    return this.code !== null;
  }

  /** Whether a pairing is pending: a right `Ta` arrived and its `prove` has not. */
  get pairingPending(): boolean {
    return this.pending !== null;
  }

  /** Starts pairing as the desktop app would: a code valid for one use. Voids an earlier code (`replaced`). */
  openPairing(code = String(100000 + Math.floor(Math.random() * 900000))): string {
    if (this.pending) this.dropPending('replaced');
    else this.endCode('replaced');
    this.code = code;
    this.codeGeneration++;
    this.codeAttempts = 0;
    this.codeFailed = 0;
    return code;
  }

  /**
   * Ends the open code as the app would: `cancelled` drops a pending pairing
   * too; `expired` does not cut a pending pairing short (section 2).
   */
  endPairing(cause: 'expired' | 'cancelled'): void {
    if (this.pending) {
      if (cause === 'cancelled') this.dropPending('cancelled');
      return;
    }
    this.endCode(cause);
  }

  private endCode(cause: CodeEnd): void {
    if (this.code === null) return;
    this.endedBy.set(this.codeGeneration, cause === 'paired' ? 'used' : cause);
    this.codeEnds.push(cause);
    this.code = null;
  }

  /** Drops the pending pairing: nothing is stored, and the code ends as `cause`. */
  private dropPending(cause: 'unfinished' | 'replaced' | 'cancelled'): void {
    const p = this.pending;
    if (!p) return;
    this.pending = null;
    clearTimeout(p.timer);
    this.droppedOn.set(p.ws, cause);
    this.endCode(cause);
  }

  /** Why a `pair_share` or `pair_confirm` of this exchange finds its code closed, or null when it is open. */
  private closedFor(generation: number): ClosedCause | null {
    if (generation !== this.codeGeneration) return this.endedBy.get(generation) ?? 'replaced';
    if (this.code === null) return this.endedBy.get(generation) ?? 'none_open';
    return null;
  }

  /** A started attempt failed; the fifth failure voids the code. */
  private failAttempt(generation: number): void {
    if (generation !== this.codeGeneration || this.code === null) return;
    this.codeFailed++;
    if (this.codeFailed >= 5) this.endCode('attempts');
  }

  /** Takes one `pair` from the rate limit; false when the engine is over it. */
  private takePair(): boolean {
    const now = Date.now();
    this.pairTokens = Math.min(20, this.pairTokens + ((now - this.pairRefilled) / 1000) * 10);
    this.pairRefilled = now;
    if (this.forceBusy || this.pairTokens < 1) return false;
    this.pairTokens -= 1;
    return true;
  }

  /**
   * Sends a message with `v` and a fresh `id` filled in. Returns the id. An
   * `approval` gets a `preview` for each call that has none, made from what
   * the call shows, and is remembered so decisions can be checked.
   */
  send(msg: Record<string, unknown>): string {
    const id = `e${this.nextId++}`;
    let body = msg;
    if (msg['type'] === 'approval' && Array.isArray(msg['calls']) && typeof msg['task'] === 'string') {
      const task = msg['task'];
      const calls = (msg['calls'] as Array<Record<string, unknown>>).map((c): Record<string, unknown> & { preview: string } => ({
        ...c,
        preview: typeof c['preview'] === 'string' ? c['preview'] : previewOf(task, c),
      }));
      // Part 1 (or a whole request) replaces what is open for the task; a later part adds to it.
      const later = typeof msg['part'] === 'number' && msg['part'] > 1;
      const open = later ? (this.open.get(task) ?? new Map<string, string>()) : new Map<string, string>();
      for (const c of calls) open.set(String(c['call_id']), c.preview);
      this.open.set(task, open);
      body = { ...msg, calls };
    }
    this.sendRaw(JSON.stringify({ v: 3, id, ...body }));
    this.remember(body);
    return id;
  }

  /** Keeps what a message says about a task, so it can be named again after the next `welcome`. */
  private remember(m: Record<string, unknown>): void {
    const task = m['task'];
    const tab = m['tab'];
    if (typeof task !== 'string' || typeof tab !== 'number') return;
    let t = this.tasks.get(task);
    if (!t) {
      t = { tab, state: 'running', cards: new Map(), approval: null };
      this.tasks.set(task, t);
    }
    t.tab = tab;
    switch (m['type']) {
      case 'task_state':
        t.state = String(m['state']);
        if (typeof m['reason'] === 'string') t.reason = m['reason'];
        else delete t.reason;
        // Any state but waiting closes the request, all its parts: none of its calls can be decided any more.
        if (t.state !== 'waiting_approval') {
          t.approval = null;
          this.open.delete(task);
        }
        return;
      case 'cards':
        for (const c of m['cards'] as Array<Record<string, unknown>>) t.cards.set(String(c['id']), c);
        return;
      case 'approval': {
        const calls = m['calls'] as NonNullable<KnownTask['approval']>;
        const later = typeof m['part'] === 'number' && m['part'] > 1;
        const kept = later ? (t.approval ?? []).filter((c) => !calls.some((n) => n.call_id === c.call_id)) : [];
        t.approval = [...kept, ...calls];
        return;
      }
      default:
        return;
    }
  }

  /**
   * Section 7, "A change meets calls not decided yet", lowered: in each batch
   * still waiting, what the mode decided is decided again. A call the lower
   * mode still lets through keeps its card, now naming the lower mode; any
   * other is taken back: its card goes back to `needs_approval` without
   * `allowed_by_mode`, and the request is sent again with it and the calls
   * still waiting. Sent after `mode`: cards, then approval.
   */
  private decideAgain(mode: ModeName): void {
    for (const [task, calls] of this.byMode) {
      const t = this.tasks.get(task);
      if (!t || t.state !== 'waiting_approval' || calls.length === 0) continue;
      const kept = calls.filter((c) => MODE_ORDER.indexOf(mode) >= MODE_ORDER.indexOf(c.allowedFrom));
      const back = calls.filter((c) => !kept.includes(c));
      const cards = [
        ...back.map((c) => ({ ...withoutMode(c.card), status: 'needs_approval' })),
        ...kept.map((c) => ({ ...c.card, allowed_by_mode: mode })),
      ];
      this.send({ type: 'cards', tab: t.tab, task, cards });
      if (back.length > 0) this.send({ type: 'approval', tab: t.tab, task, calls: [...back.map((c) => c.preview), ...(t.approval ?? [])] });
      this.byMode.set(
        task,
        kept.map((c) => ({ ...c, card: { ...c.card, allowed_by_mode: mode } })),
      );
    }
  }

  /**
   * Section 9, "The user speaks": a user message in a tab whose task waits
   * for an answer cancels the batch, whatever the mode decided: its cards
   * not yet run show `denied` with the engine's words, no results are sent,
   * and the task stays open (`running`).
   */
  private cancelForUser(tab: number): void {
    for (const [task, t] of this.tasks) {
      if (t.tab !== tab || t.state !== 'waiting_approval') continue;
      const cards = [...t.cards.values()]
        .filter((c) => c['status'] === 'needs_approval' || c['status'] === 'waiting')
        .map((c) => ({ ...withoutMode(c), status: 'denied', detail: { kind: 'text', text: USER_SPOKE } }));
      if (cards.length > 0) this.send({ type: 'cards', tab, task, cards });
      this.send({ type: 'task_state', tab, task, state: 'running' });
      this.byMode.delete(task);
    }
  }

  /** The desktop app changes the approval mode: the extension is told, without `re`. */
  setModeInApp(mode: 'manual' | 'accept_edits' | 'auto' | 'bypass'): void {
    this.approvalMode = mode;
    this.send({ type: 'mode', mode });
  }

  /**
   * Section 3, "After welcome": names every task this engine holds, each with
   * its state, its cards and, when it waits, one approval with every call
   * still undecided (same previews), then `synced`. Sent by itself after each
   * `welcome` in `auto` mode.
   */
  restate(): void {
    for (const [task, t] of this.tasks) {
      this.send(t.reason === undefined ? { type: 'task_state', tab: t.tab, task, state: t.state } : { type: 'task_state', tab: t.tab, task, state: t.state, reason: t.reason });
      // Every card, in as many messages as it takes.
      const cards = [...t.cards.values()];
      for (let i = 0; i < cards.length; i += 100) this.send({ type: 'cards', tab: t.tab, task, cards: cards.slice(i, i + 100) });
      const calls = t.approval ?? [];
      if (t.state !== 'waiting_approval' || calls.length === 0) continue;
      // At most 50 calls in one message (section 3); more go in parts.
      const parts = Math.ceil(calls.length / 50);
      for (let p = 1; p <= parts; p++) {
        const slice = calls.slice((p - 1) * 50, p * 50);
        this.send(parts === 1 ? { type: 'approval', tab: t.tab, task, calls: slice } : { type: 'approval', tab: t.tab, task, calls: slice, part: p, parts });
      }
    }
    this.send({ type: 'synced', tasks: this.tasks.size });
  }

  /**
   * The engine restarted with the same data folder (section 9, "Engine
   * restart"): every open task is recorded as `failed` (or `stopped` after an
   * orderly stop) and nothing else of it survives; ended tasks stay as they
   * ended, without their cards.
   */
  restartTasks(how: 'failed' | 'stopped' = 'failed'): void {
    for (const t of this.tasks.values()) {
      if (OPEN_STATES.includes(t.state)) {
        t.state = how;
        t.reason = how === 'failed' ? 'Galamay stopped before this task ended.' : 'Galamay was closed while this task was open.';
      }
      t.cards.clear();
      t.approval = null;
    }
    this.open.clear();
  }

  /** The engine starts with a fresh data folder: it knows no task. */
  forgetTasks(): void {
    this.tasks.clear();
    this.open.clear();
  }

  sendRaw(data: string | Buffer, binary = false): void {
    if (!this.client || this.client.readyState !== WebSocket.OPEN) throw new Error('no extension connected');
    this.client.send(data, { binary });
  }

  /** Resolves with the first message (already received or future) that matches. */
  waitFor<T extends ExtensionMessage['type']>(
    type: T,
    pred: (m: Extract<ExtensionMessage, { type: T }>) => boolean = () => true,
    timeoutMs = 10_000,
    since = 0,
  ): Promise<Extract<ExtensionMessage, { type: T }>> {
    const match = (m: ExtensionMessage): boolean => m.type === type && pred(m as Extract<ExtensionMessage, { type: T }>);
    const found = this.received.slice(since).find(match);
    if (found) return Promise.resolve(found as Extract<ExtensionMessage, { type: T }>);
    return new Promise((resolve, reject) => {
      const w: Waiter = { pred: match, resolve: (m) => resolve(m as Extract<ExtensionMessage, { type: T }>) };
      this.waiters.push(w);
      setTimeout(() => {
        const i = this.waiters.indexOf(w);
        if (i >= 0) {
          this.waiters.splice(i, 1);
          reject(new Error(`timed out waiting for ${type}; received: ${this.received.map((m) => m.type).join(', ')}`));
        }
      }, timeoutMs);
    });
  }

  all<T extends ExtensionMessage['type']>(type: T): Array<Extract<ExtensionMessage, { type: T }>> {
    return this.received.filter((m) => m.type === type) as Array<Extract<ExtensionMessage, { type: T }>>;
  }

  /** A mark for `waitFor(..., since)` to ignore earlier messages. */
  mark(): number {
    return this.received.length;
  }

  /** Waits until a session is open (a `prove` was answered with `welcome`). */
  async waitSession(since = 0, timeoutMs = 30_000): Promise<void> {
    const deadline = Date.now() + timeoutMs;
    const opened = (): boolean => this.welcomedAt.some((i) => i > since);
    while (!opened() && Date.now() < deadline) await new Promise((r) => setTimeout(r, 50));
    if (!opened()) throw new Error(`no session; received: ${this.received.slice(since).map((m) => m.type).join(', ')}`);
  }

  /** For each session opened, how many messages had been received when it opened. */
  private readonly welcomedAt: number[] = [];

  // ---- section 2 ------------------------------------------------------------

  private upgrade(wss: WebSocketServer, req: IncomingMessage, socket: Duplex, head: Buffer): void {
    const path = req.url ?? '';
    const host = req.headers.host;
    const origin = req.headers.origin;
    const hostOk = host === `127.0.0.1:${this.port}` || host === `localhost:${this.port}`;
    const originOk =
      typeof origin === 'string' &&
      /^(chrome|moz)-extension:\/\//.test(origin) &&
      (FakeEngine.extensionOrigin === null || origin === FakeEngine.extensionOrigin);
    const pairedOk = this.pairedOrigin === null || origin === this.pairedOrigin;
    const accepted = path === '/link' && hostOk && originOk && pairedOk;
    this.upgrades.push({ path, host, origin, accepted });
    if (!accepted) {
      socket.end('HTTP/1.1 403 Forbidden\r\nConnection: close\r\nContent-Length: 0\r\n\r\n');
      return;
    }
    wss.handleUpgrade(req, socket, head, (ws) => this.accept(ws, origin));
  }

  private accept(ws: WebSocket, origin: string): void {
    let session = false;
    // The exchange this connection is in, and its nonces. One pair exchange per connection.
    let pairing: { ne: Buffer; ng: Buffer; generation: number } | null = null;
    let exchange: (EngineExchange & { generation: number }) | null = null;
    let keys: { ta: Buffer; tb: Buffer; linkKey: Buffer; generation: number } | null = null;
    let pairedOnce = false;
    // The attempt this connection started against a code, until it failed or got a right `Ta`.
    let attempt: { generation: number } | null = null;
    let hello: { ne: Buffer; ng: Buffer; key: Buffer } | null = null;
    const raw = (m: Record<string, unknown>): void => {
      if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ v: 3, id: `e${this.nextId++}`, ...m }));
    };
    const close = (code: number): void => {
      this.closes.push(code);
      ws.close(code);
    };
    const error = (re: string | undefined, code: string, message: string): void => {
      const body: Record<string, unknown> = { type: 'error', code, message };
      if (re !== undefined) body['re'] = re;
      raw(body);
    };
    /** An exchange message out of its place, or a session message before `welcome`. */
    const refuse = (re: string, why: string): void => {
      error(re, 'bad_message', why);
      close(1008);
    };
    const closed = (re: string, cause: ClosedCause): void => {
      raw({ type: 'error', re, code: 'pairing_closed', message: `Pairing is closed (${cause}).`, cause });
    };
    const failAttempt = (): void => {
      if (attempt) this.failAttempt(attempt.generation);
      attempt = null;
    };
    ws.on('message', (data: RawData, isBinary: boolean) => {
      if (isBinary) return close(1008);
      const buf = Array.isArray(data) ? Buffer.concat(data) : Buffer.from(data as ArrayBuffer);
      if (buf.length > MAX_FRAME_BYTES) return close(1008);
      let value: unknown;
      try {
        value = JSON.parse(buf.toString('utf8'));
      } catch {
        return close(1008);
      }
      const obj = (typeof value === 'object' && value !== null ? value : {}) as Record<string, unknown>;
      const id = typeof obj['id'] === 'string' ? obj['id'] : undefined;
      const type = obj['type'];
      if (obj['v'] !== 3) {
        error(id, 'bad_version', 'v must be 3');
        if (!session) close(1008);
        return;
      }
      const r = validateExtensionMessage(value);
      if (!r.ok) {
        const known = [
          'pair',
          'pair_share',
          'pair_confirm',
          'hello',
          'prove',
          'chat_ready',
          'chat_closed',
          'user_message',
          'assistant_done',
          'delivery',
          'decision',
          'stop',
          'undo',
          'ping',
          'client_info',
          'probe_result',
        ];
        error(id, typeof type === 'string' && !known.includes(type) ? 'unknown_type' : 'bad_message', r.error);
        if (!session) close(1008);
        return;
      }
      const m = r.value;
      this.received.push(m);
      for (const w of [...this.waiters]) {
        if (w.pred(m)) {
          this.waiters.splice(this.waiters.indexOf(w), 1);
          w.resolve(m);
        }
      }
      // Before welcome only the exchanges and ping, each at its place: anything else is answered
      // `bad_message`, naming what was refused, and the connection is closed (section 2).
      if (!session && !['pair', 'pair_share', 'pair_confirm', 'hello', 'prove', 'ping'].includes(m.type)) {
        return refuse(m.id, `${m.type} before welcome`);
      }
      switch (m.type) {
        case 'ping':
          raw({ type: 'pong', re: m.id });
          return;
        case 'pair': {
          if (pairedOnce || pairing || exchange || keys || session) return refuse(m.id, 'pair out of place');
          if (!this.takePair()) {
            error(m.id, 'busy', 'Too many pairing requests.');
            close(1013);
            return;
          }
          if (this.code === null) return closed(m.id, 'none_open');
          if (this.pending) return closed(m.id, 'finishing');
          if (this.codeAttempts >= 5) return closed(m.id, 'all_started');
          const ne = fromB64(m.nonce);
          if (!ne) return error(m.id, 'bad_message', 'nonce');
          pairing = { ne, ng: randomBytes(32), generation: this.codeGeneration };
          raw({ type: 'pair_challenge', re: m.id, nonce: pairing.ng.toString('base64url') });
          return;
        }
        case 'pair_share': {
          const p = pairing;
          pairing = null;
          if (!p) return refuse(m.id, 'pair_share without pair_challenge');
          pairedOnce = true;
          // The attempt counts as soon as the share is read, before anything is computed.
          const shut: ClosedCause | null =
            this.closedFor(p.generation) ?? (this.pending ? 'finishing' : this.codeAttempts >= 5 ? 'all_started' : null);
          if (shut !== null || this.code === null) {
            this.pairLog.push(`share: closed ${shut ?? 'none_open'}`);
            closed(m.id, shut ?? 'none_open');
            close(1008);
            return;
          }
          this.codeAttempts++;
          attempt = { generation: p.generation };
          if (this.dropOnShare) {
            this.pairLog.push('share: dropped');
            ws.terminate();
            return;
          }
          const x = startExchange(this.code, origin, this.port, p.ne, p.ng);
          const k = finishExchange(x, m.share);
          if (!k) {
            this.pairLog.push('share: refused');
            failAttempt();
            error(m.id, 'bad_message', 'The share was refused.');
            close(1008);
            return;
          }
          this.pairLog.push('share: taken');
          exchange = { ...x, generation: p.generation };
          keys = { ...k, generation: p.generation };
          raw({ type: 'pair_reply', re: m.id, share: x.yb.toString('base64url') });
          return;
        }
        case 'pair_confirm': {
          const k = keys;
          keys = null;
          exchange = null;
          if (!k) return refuse(m.id, 'pair_confirm without pair_reply');
          const shut = this.closedFor(k.generation);
          if (shut !== null) {
            // Expired, replaced, cancelled or used while this exchange ran: whatever `Ta` is.
            this.pairLog.push(`confirm: closed ${shut}`);
            attempt = null;
            closed(m.id, shut);
            close(1008);
            return;
          }
          const got = fromB64(m.confirm, 64) ?? Buffer.alloc(64);
          const right = timingSafeEqual(got, k.ta) && fromB64(m.confirm, 64) !== null;
          if (!right) {
            this.pairLog.push('confirm: wrong');
            failAttempt();
            if (this.code === null) closed(m.id, 'attempts');
            else error(m.id, 'bad_code', 'Wrong code.');
            close(1008);
            return;
          }
          // A right `Ta`: the attempt does not fail; the pairing is pending until a right `prove`.
          this.pairLog.push('confirm: right');
          attempt = null;
          this.pending = {
            ws,
            key: Buffer.from(k.linkKey),
            origin,
            generation: k.generation,
            timer: setTimeout(() => {
              if (this.pending?.ws === ws) this.dropPending('unfinished');
            }, 10_000),
          };
          raw({ type: 'paired', re: m.id, confirm: k.tb.toString('base64url') });
          return;
        }
        case 'hello': {
          if (session) return error(m.id, 'bad_message', 'hello after welcome');
          hello = null;
          const dropped = this.droppedOn.get(ws);
          if (dropped !== undefined) {
            closed(m.id, dropped);
            close(1008);
            return;
          }
          // On the connection of a pending pairing, the proof is under the pending key.
          const key = this.pending?.ws === ws ? this.pending.key : this.linkKey;
          if (key === null) {
            error(m.id, 'not_paired', 'This app is not paired.');
            close(1008);
            return;
          }
          const ne = fromB64(m.nonce);
          if (!ne) return refuse(m.id, 'nonce');
          hello = { ne, ng: randomBytes(32), key };
          raw({
            type: 'challenge',
            re: m.id,
            nonce: hello.ng.toString('base64url'),
            proof: makeProof(key, 'galamay link engine v2', this.port, hello.ne, hello.ng).toString('base64url'),
          });
          return;
        }
        case 'prove': {
          const h = hello;
          hello = null;
          const dropped = this.droppedOn.get(ws);
          if (dropped !== undefined) {
            closed(m.id, dropped);
            close(1008);
            return;
          }
          if (session) return error(m.id, 'bad_message', 'prove after welcome');
          if (!h) return refuse(m.id, 'prove without challenge');
          const pending = this.pending?.ws === ws ? this.pending : null;
          const got = fromB64(m.proof);
          const want = makeProof(h.key, 'galamay link extension v2', this.port, h.ne, h.ng);
          if (!got || !timingSafeEqual(got, want)) {
            if (pending) this.dropPending('unfinished');
            error(m.id, 'unauthorized', 'Wrong proof.');
            close(1008);
            return;
          }
          if (pending) {
            if (this.pendingProve === 'cut_before') {
              this.pairLog.push('prove: cut before storing');
              ws.terminate();
              return;
            }
            if (this.pendingProve === 'not_saved') {
              // The pairing record could not be written: nothing replaces the earlier one, the code ends with `error`.
              this.pairLog.push('prove: could not save');
              clearTimeout(pending.timer);
              this.pending = null;
              this.endedBy.set(this.codeGeneration, 'used');
              this.code = null;
              error(m.id, 'internal', 'The pairing could not be written to the data folder.');
              close(1008);
              return;
            }
            if (this.pendingProve === 'hold_before') {
              // No answer; the pending pairing is dropped when the connection ends or its 10 seconds pass.
              this.pairLog.push('prove: held before storing');
              return;
            }
            // Stores the key and the origin, replacing any earlier pairing; the code ends as used.
            clearTimeout(pending.timer);
            this.pending = null;
            this.linkKey = pending.key;
            this.pairedOrigin = pending.origin;
            this.endCode('paired');
            if (this.pendingProve === 'cut_after') {
              this.pairLog.push('prove: stored, cut before welcome');
              ws.terminate();
              return;
            }
            if (this.pendingProve === 'hold_after') {
              this.pairLog.push('prove: stored, welcome held');
              return;
            }
          }
          if (this.holdWelcome) return;
          // One session at a time: a newer one replaces the older.
          if (this.client && this.client !== ws) this.client.close(1000);
          this.client = ws;
          session = true;
          this.welcomedAt.push(this.received.length);
          raw({ type: 'welcome', re: m.id, app_version: this.appVersion, path_style: this.pathStyle });
          // Section 3, "After welcome": the approval mode first, then every task it holds, then `synced`.
          raw({ type: 'mode', mode: this.approvalMode });
          raw({ type: 'settings', ...this.appSettings, ...(this.prompts.length > 0 ? { prompts: this.prompts } : {}) });
          if (this.syncMode === 'auto') this.restate();
          return;
        }
        case 'get_attachment': {
          // Section 3, "Attachments": one part of 393,216 bytes from `offset`, or unknown_attachment.
          const file = this.files.get(`${m.task} ${m.attachment}`);
          const PART = 393_216;
          if (!file || m.offset % PART !== 0 || (m.offset >= file.length && !(m.offset === 0 && file.length === 0))) {
            return error(m.id, 'unknown_attachment', 'Galamay no longer holds that file, or the offset is not the start of a part.');
          }
          const part = this.corruptPart?.offset === m.offset ? this.corruptPart.data : file.subarray(m.offset, m.offset + PART);
          raw({ type: 'attachment_part', re: m.id, task: m.task, attachment: m.attachment, offset: m.offset, data: part.toString('base64'), last: m.offset + PART >= file.length });
          return;
        }
        case 'user_message':
          // Section 9, "The user speaks": a batch not yet running is cancelled, in any mode.
          this.cancelForUser(m.tab);
          return;
        case 'chat_ready':
          if (m.state === 'ready' && this.autoInstructions !== null) {
            raw({ type: 'instructions', tab: m.tab, text: this.autoInstructions });
          }
          return;
        case 'set_mode': {
          // Section 7, "Approval modes": the extension may only lower the mode, or name the one in force.
          const order = ['manual', 'accept_edits', 'auto', 'bypass'];
          if (order.indexOf(m.mode) > order.indexOf(this.approvalMode)) {
            return error(m.id, 'mode_refused', `Only the Galamay app can raise the approval mode. The mode is still ${this.approvalMode}.`);
          }
          const lowered = order.indexOf(m.mode) < order.indexOf(this.approvalMode);
          this.approvalMode = m.mode;
          raw({ type: 'mode', re: m.id, mode: m.mode });
          if (lowered) this.decideAgain(m.mode);
          return;
        }
        case 'decision': {
          // What the app told meanwhile went out before this answer (section 9, "Approval").
          this.releaseFollowUps();
          // Section 3, `decision`: checked in this order, and the first that applies answers.
          const t = this.tasks.get(m.task);
          if (!t) return error(m.id, 'unknown_task', 'No such task.');
          if (m.calls.length === 0 || new Set(m.calls.map((c) => c.call_id)).size !== m.calls.length) {
            return error(m.id, 'bad_message', 'The decision names no call, or a call twice.');
          }
          const open = this.open.get(m.task);
          if (!open || open.size === 0) return error(m.id, 'not_waiting', 'No approval is open for this task; nothing was decided.');
          for (const c of m.calls) {
            if (!open.has(c.call_id)) return error(m.id, 'not_waiting', `Call \`${c.call_id}\` is no longer waiting for a decision; nothing was decided.`);
          }
          for (const c of m.calls) {
            if (open.get(c.call_id) !== c.preview) return error(m.id, 'preview_mismatch', `The approval for ${c.call_id} changed after it was shown. Nothing was decided.`);
          }
          // Section 7 item 7: only a call of risk `write` can be allowed for the rest of the task.
          if (m.allow && m.remember === 'task') {
            const risky = m.calls.find((c) => (t.approval ?? []).find((x) => x.call_id === c.call_id)?.['risk'] !== 'write');
            if (risky) return error(m.id, 'bad_message', `Call \`${risky.call_id}\` cannot be allowed for the rest of the task.`);
          }
          this.decided.push({ task: m.task, calls: m.calls.map((c) => c.call_id), allow: m.allow, by: 'extension' });
          this.settle(m.task, m.calls.map((c) => c.call_id), m.allow, false);
          return;
        }
        default:
          return;
      }
    });
    ws.on('close', () => {
      if (this.client === ws) this.client = null;
      // A started attempt without a right `Ta` fails; a pending pairing is dropped.
      failAttempt();
      if (this.pending?.ws === ws) this.dropPending('unfinished');
    });
  }

  /**
   * Decides calls of an open approval, as the engine does whichever surface
   * decided (section 9, "Approval"): the calls are no longer waiting, their
   * cards say so (`waiting` with "Approved.", or `denied`), and what is left
   * is sent again as the whole offer, or `task_state` `running` once nothing
   * is left. `hold` keeps those messages back, as if they were still on
   * their way when the panel answered; the next `decision` (or
   * `releaseFollowUps`) sends them first.
   */
  private settle(task: string, ids: string[], allow: boolean, hold: boolean): void {
    const t = this.tasks.get(task);
    const open = this.open.get(task);
    if (!t || !open) return;
    for (const id of ids) open.delete(id);
    const left = (t.approval ?? []).filter((c) => !ids.includes(c.call_id));
    t.approval = left;
    const cards = [...t.cards.values()]
      .filter((c) => ids.includes(String(c['call_id'])))
      .map((c) => ({ ...c, status: allow ? 'waiting' : 'denied', detail: { kind: 'text', text: allow ? 'Approved.' : 'You denied this call.' } }));
    const tab = t.tab;
    const tell = (): void => {
      if (cards.length > 0) this.send({ type: 'cards', tab, task, cards });
      if (left.length === 0) {
        this.send({ type: 'task_state', tab, task, state: 'running' });
        return;
      }
      // At most 50 calls in one message; more go in parts, part 1 first.
      const parts = Math.ceil(left.length / 50);
      for (let p = 1; p <= parts; p++) {
        const slice = left.slice((p - 1) * 50, p * 50);
        this.send(parts === 1 ? { type: 'approval', tab, task, calls: slice } : { type: 'approval', tab, task, calls: slice, part: p, parts });
      }
    };
    if (hold) this.followUps.push(tell);
    else if (this.followDecisions) tell();
  }

  /**
   * The user decides calls in the desktop app. Returns false when one of them
   * is not waiting there. With `hold`, the panel does not hear of it until
   * its next `decision` reaches the engine (or `releaseFollowUps`).
   */
  decideInApp(task: string, ids: string[], allow: boolean, hold = false): boolean {
    const open = this.open.get(task);
    if (!open || ids.length === 0 || !ids.every((id) => open.has(id))) return false;
    this.decided.push({ task, calls: ids, allow, by: 'app' });
    this.settle(task, ids, allow, hold);
    return true;
  }

  /** Sends what decisions made in the app left to tell the panel, in order. */
  releaseFollowUps(): void {
    const all = this.followUps.splice(0);
    for (const tell of all) tell();
  }

  /** Forgets the pairing (as if the user removed it in the app). */
  revokeAll(): void {
    this.linkKey = null;
    this.pairedOrigin = null;
  }

  /**
   * The request for this call changed in the app (it planned again) and the
   * new approval has not reached the panel yet: a decision with the old
   * preview is answered with `preview_mismatch`.
   */
  changePreview(task: string, callId: string): void {
    this.open.get(task)?.set(callId, randomBytes(32).toString('base64url'));
  }

  /** Pairs this engine with some other browser: it has a link key, not the extension's. */
  pairElsewhere(): void {
    this.linkKey = randomBytes(32);
    this.pairedOrigin = null;
  }

  /** Copies pairing state from another engine (the "same app" restarted, or a copy of its data folder). */
  adoptPairing(other: FakeEngine): void {
    this.linkKey = other.linkKey;
    this.pairedOrigin = other.pairedOrigin;
  }
}

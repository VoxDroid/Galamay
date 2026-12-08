/**
 * A fake Galamay engine for end-to-end tests: a WebSocket server that follows
 * docs/protocol.md section 2 (path, Host and Origin checks, pairing, hello,
 * ping, frame limits, the "hello first" rule) and records everything the
 * extension sends. Tests drive the rest of the conversation by hand.
 */
import { createServer, type IncomingMessage, type Server } from 'node:http';
import { createHash, randomBytes, timingSafeEqual } from 'node:crypto';
import type { Duplex } from 'node:stream';
import { WebSocketServer, WebSocket, type RawData } from 'ws';
import { MAX_FRAME_BYTES } from '../../src/shared/protocol.ts';
import type { ExtensionMessage } from '../../src/shared/protocol.ts';
import { validateExtensionMessage } from '../../src/shared/validate.ts';

export interface UpgradeAttempt {
  path: string;
  host: string | undefined;
  origin: string | undefined;
  accepted: boolean;
}

type Waiter = { pred: (m: ExtensionMessage) => boolean; resolve: (m: ExtensionMessage) => void };

const sha256 = (s: string): Buffer => createHash('sha256').update(s).digest();

export class FakeEngine {
  readonly port: number;
  appVersion = '0.0.0-fake';
  /** Every valid message received, in order, across connections. */
  readonly received: ExtensionMessage[] = [];
  readonly upgrades: UpgradeAttempt[] = [];
  /** Close codes the engine used, for assertions. */
  readonly closes: number[] = [];
  /** Sent automatically after each `chat_ready` with state `ready`, if set. */
  autoInstructions: string | null = null;

  private http: Server | null = null;
  private wss: WebSocketServer | null = null;
  private client: WebSocket | null = null;
  private code: string | null = null;
  private codeAttempts = 0;
  private tokenHashes = new Map<string, string>(); // hash hex -> origin
  private pairedOrigin: string | null = null;
  private nextId = 1;
  private waiters: Waiter[] = [];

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

  /** Starts pairing as the desktop app would: a code valid for one use. */
  openPairing(code = String(100000 + Math.floor(Math.random() * 900000))): string {
    this.code = code;
    this.codeAttempts = 0;
    return code;
  }

  /** Sends a message with `v` and a fresh `id` filled in. Returns the id. */
  send(msg: Record<string, unknown>): string {
    const id = `e${this.nextId++}`;
    this.sendRaw(JSON.stringify({ v: 1, id, ...msg }));
    return id;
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

  // ---- section 2 ------------------------------------------------------------

  private upgrade(wss: WebSocketServer, req: IncomingMessage, socket: Duplex, head: Buffer): void {
    const path = req.url ?? '';
    const host = req.headers.host;
    const origin = req.headers.origin;
    const hostOk = host === `127.0.0.1:${this.port}` || host === `localhost:${this.port}`;
    const originOk = typeof origin === 'string' && origin.startsWith('chrome-extension://');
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
    // One extension at a time, like the real engine with one paired browser.
    if (this.client && this.client !== ws) this.client.terminate();
    this.client = ws;
    let session = false;
    const close = (code: number): void => {
      this.closes.push(code);
      ws.close(code);
    };
    const error = (re: string | undefined, code: string, message: string): void => {
      const body: Record<string, unknown> = { type: 'error', code, message };
      if (re !== undefined) body['re'] = re;
      this.send(body);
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
      if (!session && type !== 'hello' && type !== 'pair' && type !== 'ping') return close(1008);
      if (obj['v'] !== 1) return error(id, 'bad_version', 'v must be 1');
      const r = validateExtensionMessage(value);
      if (!r.ok) {
        const known = ['pair', 'hello', 'chat_ready', 'chat_closed', 'user_message', 'assistant_done', 'delivery', 'decision', 'stop', 'undo', 'ping'];
        return error(id, typeof type === 'string' && !known.includes(type) ? 'unknown_type' : 'bad_message', r.error);
      }
      const m = r.value;
      this.received.push(m);
      for (const w of [...this.waiters]) {
        if (w.pred(m)) {
          this.waiters.splice(this.waiters.indexOf(w), 1);
          w.resolve(m);
        }
      }
      switch (m.type) {
        case 'ping':
          this.send({ type: 'pong', re: m.id });
          return;
        case 'pair': {
          if (this.code === null) return error(m.id, 'pairing_closed', 'No pairing is open.');
          const ok = m.code.length === this.code.length && timingSafeEqual(Buffer.from(m.code), Buffer.from(this.code));
          if (!ok) {
            this.codeAttempts++;
            if (this.codeAttempts >= 5) {
              this.code = null;
              return error(m.id, 'pairing_closed', 'Too many wrong codes.');
            }
            return error(m.id, 'bad_code', 'Wrong code.');
          }
          this.code = null;
          const token = randomBytes(32).toString('base64url');
          this.tokenHashes.set(sha256(token).toString('hex'), origin);
          this.pairedOrigin = origin;
          this.send({ type: 'paired', re: m.id, token });
          return;
        }
        case 'hello': {
          const known = this.tokenHashes.get(sha256(m.token).toString('hex'));
          if (known === undefined || known !== origin) {
            error(m.id, 'unauthorized', 'Unknown token.');
            close(1008);
            return;
          }
          session = true;
          this.send({ type: 'welcome', re: m.id, app_version: this.appVersion });
          return;
        }
        case 'chat_ready':
          if (m.state === 'ready' && this.autoInstructions !== null) {
            this.send({ type: 'instructions', tab: m.tab, text: this.autoInstructions });
          }
          return;
        default:
          return;
      }
    });
    ws.on('close', () => {
      if (this.client === ws) this.client = null;
    });
  }

  /** Forgets all tokens (as if the user removed the pairing in the app). */
  revokeAll(): void {
    this.tokenHashes.clear();
    this.pairedOrigin = null;
  }

  /** Copies pairing state from another engine (the "same app" restarted). */
  adoptPairing(other: FakeEngine): void {
    this.tokenHashes = new Map(other.tokenHashes);
    this.pairedOrigin = other.pairedOrigin;
  }
}

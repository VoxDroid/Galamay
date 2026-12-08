/**
 * The local link of docs/protocol.md section 2, version 3, from the outside:
 * pairing by CPace for either side and the session proofs (both checked
 * against crates/galamay-protocol/fixtures/link/vectors.json), a raw
 * WebSocket client that sets any header a local program could set, and a raw
 * WebSocket server for programs that pretend to be the engine. Text frames
 * only; written here so a test controls every byte, including close codes.
 *
 * Group operations come from @noble/curves (the extension's own copy) and
 * hashes from node:crypto; nothing here does group arithmetic of its own.
 */
import { createHash, createHmac, randomBytes } from 'node:crypto';
import { createServer, type Server } from 'node:http';
import { connect, type Socket } from 'node:net';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { ristretto255, ristretto255_hasher } from '@noble/curves/ed25519.js';
import { REPO_ROOT } from './paths.ts';
import type { Json } from './galamayd.ts';

export const VERSION = 3;

export const LABELS = {
  linkEngine: 'galamay link engine v2',
  linkExtension: 'galamay link extension v2',
} as const;
export type Label = (typeof LABELS)[keyof typeof LABELS];

export const b64 = (b: Uint8Array): string => Buffer.from(b).toString('base64url');
export const unb64 = (s: string): Buffer => Buffer.from(s, 'base64url');
export const nonce = (): Buffer => randomBytes(32);

/** A session proof in its wire form. */
export function proof(key: Uint8Array, label: Label, port: number, ne: Uint8Array, ng: Uint8Array): string {
  const h = createHmac('sha256', key);
  h.update(Buffer.concat([Buffer.from(label, 'ascii'), Buffer.from([0, port >> 8, port & 0xff]), ne, ng]));
  return b64(h.digest());
}

// ---- pairing: CPace over ristretto255 with SHA-512 ----------------------------

const ascii = (s: string): Buffer => Buffer.from(s, 'ascii');
const sha512 = (b: Uint8Array): Buffer => createHash('sha512').update(b).digest();
const hmac512 = (key: Uint8Array, b: Uint8Array): Buffer => createHmac('sha512', key).update(b).digest();
/** The ristretto255 group order. */
const ORDER = 2n ** 252n + 27742317777372353535851937790883648493n;

function lv(x: Uint8Array): Buffer {
  const head: number[] = [];
  let n = x.length;
  do {
    const low = n % 128;
    n = Math.floor(n / 128);
    head.push(n > 0 ? low | 0x80 : low);
  } while (n > 0);
  return Buffer.concat([Buffer.from(head), x]);
}
const lvCat = (parts: readonly Uint8Array[]): Buffer => Buffer.concat(parts.map(lv));

/** What both sides bind into the generator: the code, the extension's origin, the engine's port and both nonces. */
export interface PairInput {
  code: string;
  origin: string;
  port: number;
  ne: Uint8Array;
  ng: Uint8Array;
}

export function channelId(origin: string, port: number): Buffer {
  return lvCat([ascii('galamay pairing v3'), ascii('extension'), ascii(origin), ascii('engine'), Buffer.from([port >> 8, port & 0xff])]);
}

export function generatorString(i: PairInput): Buffer {
  const prs = ascii(i.code);
  const dsi = ascii('CPaceRistretto255');
  const zpad = Math.max(0, 128 - lv(prs).length - lv(dsi).length - 1);
  return lvCat([dsi, prs, Buffer.alloc(zpad), channelId(i.origin, i.port), Buffer.concat([i.ne, i.ng])]);
}

/** Everything one side computes from the other side's share. */
export interface PairKeys {
  shared: Buffer;
  isk: Buffer;
  macKey: Buffer;
  /** The extension's tag. */
  ta: string;
  /** The engine's tag. */
  tb: string;
  linkKey: Buffer;
}

/**
 * One side of one pairing exchange. `seed` (64 bytes) fixes the scalar for
 * the worked values only; otherwise it is random.
 */
export class Cpace {
  readonly generator: Buffer;
  readonly shareBytes: Buffer;
  private readonly y: bigint;
  private readonly sid: Buffer;

  constructor(
    readonly role: 'extension' | 'engine',
    readonly input: PairInput,
    seed?: Uint8Array,
  ) {
    const g = ristretto255_hasher.deriveToCurve!(sha512(generatorString(input)));
    this.generator = Buffer.from(g.toBytes());
    let y = 0n;
    while (y === 0n) y = BigInt(`0x${Buffer.from(seed ?? randomBytes(64)).reverse().toString('hex')}`) % ORDER;
    this.y = y;
    this.sid = Buffer.concat([input.ne, input.ng]);
    this.shareBytes = Buffer.from(g.multiply(y).toBytes());
  }

  get share(): string {
    return b64(this.shareBytes);
  }

  /** The keys from the other side's share, or why it must be refused. */
  finish(peerShare: string): PairKeys | string {
    const peer = unb64(peerShare);
    if (b64(peer) !== peerShare || peer.length !== 32) return 'not 32 bytes of canonical base64url';
    if (peer.equals(this.shareBytes)) return 'our own share';
    let point;
    try {
      point = ristretto255.Point.fromBytes(peer);
    } catch {
      return 'not a valid encoding';
    }
    if (point.is0()) return 'the identity';
    const k = point.multiply(this.y);
    if (k.is0()) return 'the shared point is the identity';
    const ya = this.role === 'extension' ? this.shareBytes : peer;
    const yb = this.role === 'extension' ? peer : this.shareBytes;
    const a = lvCat([ya, ascii('extension')]);
    const b = lvCat([yb, ascii('engine')]);
    const tr = Buffer.concat([a, b]);
    const shared = Buffer.from(k.toBytes());
    const isk = sha512(Buffer.concat([lvCat([ascii('CPaceRistretto255_ISK'), this.sid, shared]), tr]));
    const macKey = sha512(Buffer.concat([ascii('CPaceMac'), this.sid, isk]));
    return {
      shared,
      isk,
      macKey,
      ta: b64(hmac512(macKey, a)),
      tb: b64(hmac512(macKey, b)),
      linkKey: sha512(lvCat([ascii('galamay link key v3'), isk, tr])).subarray(0, 32),
    };
  }
}

/** Throws unless every value in the spec's vectors comes out the same here. */
export function checkVectors(): void {
  const v = JSON.parse(readFileSync(path.join(REPO_ROOT, 'crates', 'galamay-protocol', 'fixtures', 'link', 'vectors.json'), 'utf8'));
  const eq = (what: string, a: string, b: string): void => {
    if (a !== b) throw new Error(`link helper disagrees with vectors.json on ${what}: ${a} != ${b}`);
  };
  const keys = (x: PairKeys | string, what: string): PairKeys => {
    if (typeof x === 'string') throw new Error(`link helper refused the ${what} share of vectors.json: ${x}`);
    return x;
  };
  const p = v.pairing;
  const input: PairInput = { code: v.code, origin: v.origin, port: v.port, ne: unb64(p.extension_nonce), ng: unb64(p.engine_nonce) };
  eq('channel id', channelId(v.origin, v.port).toString('hex'), p.ci_hex);
  eq('generator string', generatorString(input).toString('hex'), p.generator_string_hex);
  eq('sid', Buffer.concat([input.ne, input.ng]).toString('hex'), p.sid_hex);
  const ext = new Cpace('extension', input, Buffer.from(p.extension_scalar_seed_hex, 'hex'));
  const eng = new Cpace('engine', input, Buffer.from(p.engine_scalar_seed_hex, 'hex'));
  eq('generator', ext.generator.toString('hex'), p.generator_hex);
  eq('extension share', ext.share, p.extension_share);
  eq('engine share', eng.share, p.engine_share);
  const ka = keys(ext.finish(eng.share), 'engine');
  const kb = keys(eng.finish(ext.share), 'extension');
  for (const [name, k] of [['extension', ka], ['engine', kb]] as const) {
    eq(`${name}: shared point`, k.shared.toString('hex'), p.shared_point_hex);
    eq(`${name}: ISK`, k.isk.toString('hex'), p.isk_hex);
    eq(`${name}: mac key`, k.macKey.toString('hex'), p.mac_key_hex);
    eq(`${name}: extension tag`, k.ta, p.extension_confirm);
    eq(`${name}: engine tag`, k.tb, p.engine_confirm);
    eq(`${name}: link key`, k.linkKey.toString('hex'), p.link_key_hex);
  }
  // Shares that must be refused, by the engine (the last one is its own).
  for (const r of v.refused_shares) {
    const got = eng.finish(r.share);
    if (typeof got !== 'string') throw new Error(`link helper accepted a share vectors.json refuses (${r.why})`);
  }
  // The same exchange where the engine listens on another port, or holds another code.
  for (const [name, w, changed] of [
    ['engine on port 47616', v.wrong.engine_on_port_47616, { port: 47616 }],
    ['engine with code 482914', v.wrong.engine_with_code_482914, { code: '482914' }],
  ] as const) {
    const other = new Cpace('engine', { ...input, ...changed }, Buffer.from(p.engine_scalar_seed_hex, 'hex'));
    eq(`${name}: share`, other.share, w.engine_share);
    const k = keys(other.finish(ext.share), name);
    eq(`${name}: its tag`, k.tb, w.engine_confirm);
    eq(`${name}: the extension tag it expects`, k.ta, w.extension_confirm_it_expects);
    if (k.ta === ka.ta) throw new Error(`${name}: the tags agree although the exchange differs`);
  }
  const K = Buffer.from(p.link_key_hex, 'hex');
  const s = v.session;
  eq('session engine proof', proof(K, LABELS.linkEngine, v.port, unb64(s.extension_nonce), unb64(s.engine_nonce)), s.engine_proof);
  eq('session extension proof', proof(K, LABELS.linkExtension, v.port, unb64(s.extension_nonce), unb64(s.engine_nonce)), s.extension_proof);
  eq('engine proof on another port', proof(K, LABELS.linkEngine, v.port + 1, unb64(s.extension_nonce), unb64(s.engine_nonce)), v.wrong.session_engine_proof_on_port_47616);
}

// ---- frames -------------------------------------------------------------------

function frame(op: number, data: Buffer, masked: boolean): Buffer {
  const len = data.length;
  let head: Buffer;
  if (len < 126) head = Buffer.from([0x80 | op, len]);
  else if (len < 65536) head = Buffer.from([0x80 | op, 126, len >> 8, len & 0xff]);
  else {
    head = Buffer.alloc(10);
    head[0] = 0x80 | op;
    head[1] = 127;
    head.writeBigUInt64BE(BigInt(len), 2);
  }
  if (!masked) return Buffer.concat([head, data]);
  head[1]! |= 0x80;
  const mask = randomBytes(4);
  const body = Buffer.from(data);
  for (let i = 0; i < body.length; i++) body[i]! ^= mask[i % 4]!;
  return Buffer.concat([head, mask, body]);
}

export type Incoming = { kind: 'text'; text: string; value: Json } | { kind: 'close'; code: number; reason: string } | { kind: 'end' };

/** Reads frames from a socket and queues what arrives. */
class Reader {
  private buf = Buffer.alloc(0);
  readonly queue: Incoming[] = [];
  private waiters: Array<() => void> = [];
  ended = false;
  closeCode: number | null = null;

  constructor(sock: Socket, initial: Buffer) {
    sock.on('data', (c: Buffer) => this.feed(c));
    sock.on('close', () => this.push({ kind: 'end' }));
    sock.on('error', () => undefined);
    if (initial.length) this.feed(initial);
  }

  private push(i: Incoming): void {
    if (this.ended) return;
    if (i.kind === 'end') this.ended = true;
    if (i.kind === 'close') this.closeCode = i.code;
    this.queue.push(i);
    const w = this.waiters;
    this.waiters = [];
    for (const f of w) f();
  }

  private feed(chunk: Buffer): void {
    this.buf = Buffer.concat([this.buf, chunk]);
    for (;;) {
      const b = this.buf;
      if (b.length < 2) return;
      let len = b[1]! & 0x7f;
      let off = 2;
      if (len === 126) {
        if (b.length < 4) return;
        len = b.readUInt16BE(2);
        off = 4;
      } else if (len === 127) {
        if (b.length < 10) return;
        len = Number(b.readBigUInt64BE(2));
        off = 10;
      }
      const masked = (b[1]! & 0x80) !== 0;
      const total = off + (masked ? 4 : 0) + len;
      if (b.length < total) return;
      const payload = Buffer.from(b.subarray(off + (masked ? 4 : 0), total));
      if (masked) {
        const mask = b.subarray(off, off + 4);
        for (let i = 0; i < payload.length; i++) payload[i]! ^= mask[i % 4]!;
      }
      const op = b[0]! & 0x0f;
      this.buf = b.subarray(total);
      if (op === 1) {
        const text = payload.toString('utf8');
        let value: Json = null;
        try {
          value = JSON.parse(text);
        } catch {
          value = null;
        }
        this.push({ kind: 'text', text, value });
      } else if (op === 8) {
        this.push({ kind: 'close', code: payload.length >= 2 ? payload.readUInt16BE(0) : 1005, reason: payload.subarray(2).toString('utf8') });
      }
    }
  }

  /** The next frame, or `end`; null when nothing came within the time. */
  async next(timeoutMs = 10_000): Promise<Incoming | null> {
    const deadline = Date.now() + timeoutMs;
    for (;;) {
      const i = this.queue.shift();
      if (i) return i;
      if (this.ended) return { kind: 'end' };
      const left = deadline - Date.now();
      if (left <= 0) return null;
      await new Promise<void>((r) => {
        const t = setTimeout(r, left);
        this.waiters.push(() => {
          clearTimeout(t);
          r();
        });
      });
    }
  }
}

/** One WebSocket connection, from either side. */
export class Ws {
  private readonly sock: Socket;
  private readonly reader: Reader;
  private readonly masked: boolean;
  private n = 1;
  /** Every text frame received, in order. */
  readonly received: Json[] = [];
  readonly sentFrames: Json[] = [];

  constructor(sock: Socket, initial: Buffer, masked: boolean) {
    this.sock = sock;
    this.masked = masked;
    this.reader = new Reader(sock, initial);
  }

  get closed(): boolean {
    return this.reader.ended || this.sock.destroyed;
  }

  get closeCode(): number | null {
    return this.reader.closeCode;
  }

  sendRaw(text: string): void {
    if (!this.sock.destroyed) this.sock.write(frame(1, Buffer.from(text, 'utf8'), this.masked));
  }

  /** Sends a message with `v: 3` and a fresh id (both can be overridden). Returns the id. */
  send(m: Json): string {
    const full = { v: VERSION, id: `t${this.n++}`, ...m };
    this.sentFrames.push(full);
    this.sendRaw(JSON.stringify(full));
    return full.id as string;
  }

  /** The next message (text frame), or why there is none: `close`, `end` or `timeout`. */
  async next(timeoutMs = 10_000): Promise<Json> {
    const i = await this.reader.next(timeoutMs);
    if (i === null) return { __: 'timeout' };
    if (i.kind === 'end') return { __: 'end', code: this.reader.closeCode };
    if (i.kind === 'close') return { __: 'close', code: i.code, reason: i.reason };
    this.received.push(i.value);
    return i.value;
  }

  /** Waits for the connection to end; the close code, or null if it stayed open. */
  async waitClosed(timeoutMs = 10_000): Promise<number | 'no close frame' | null> {
    const deadline = Date.now() + timeoutMs;
    while (Date.now() < deadline) {
      const m = await this.next(deadline - Date.now());
      if (m.__ === 'timeout') return null;
      if (m.__ === 'close') return m.code as number;
      if (m.__ === 'end') return this.reader.closeCode ?? 'no close frame';
    }
    return null;
  }

  close(code = 1000): void {
    if (this.sock.destroyed) return;
    const p = Buffer.alloc(2);
    p.writeUInt16BE(code, 0);
    try {
      this.sock.write(frame(8, p, this.masked));
    } catch {
      // gone
    }
    this.sock.end();
    setTimeout(() => this.sock.destroy(), 500).unref();
  }

  destroy(): void {
    this.sock.destroy();
  }
}

/**
 * Opens `ws://127.0.0.1:<port><path>` the way a local program can: with any
 * `Origin` and `Host`. Resolves with the HTTP status when the upgrade is
 * refused.
 */
export function wsConnect(port: number, opts: { origin?: string; host?: string; path?: string } = {}): Promise<Ws | number> {
  return new Promise((resolve, reject) => {
    const sock = connect({ host: '127.0.0.1', port });
    let buf = Buffer.alloc(0);
    const timer = setTimeout(() => {
      sock.destroy();
      reject(new Error(`no answer to the upgrade on port ${port}`));
    }, 10_000);
    sock.once('error', (e) => {
      clearTimeout(timer);
      reject(e);
    });
    sock.on('connect', () => {
      const lines = [
        `GET ${opts.path ?? '/link'} HTTP/1.1`,
        `Host: ${opts.host ?? `127.0.0.1:${port}`}`,
        'Upgrade: websocket',
        'Connection: Upgrade',
        `Sec-WebSocket-Key: ${randomBytes(16).toString('base64')}`,
        'Sec-WebSocket-Version: 13',
      ];
      if (opts.origin !== undefined) lines.push(`Origin: ${opts.origin}`);
      sock.write(`${lines.join('\r\n')}\r\n\r\n`);
    });
    const onData = (c: Buffer): void => {
      buf = Buffer.concat([buf, c]);
      const end = buf.indexOf('\r\n\r\n');
      if (end < 0) return;
      sock.off('data', onData);
      clearTimeout(timer);
      const status = Number(/^HTTP\/1\.1 (\d{3})/.exec(buf.subarray(0, end).toString('latin1'))?.[1] ?? 0);
      if (status !== 101) {
        sock.destroy();
        resolve(status);
        return;
      }
      resolve(new Ws(sock, buf.subarray(end + 4), true));
    };
    sock.on('data', onData);
  });
}

/** Like `wsConnect`, but fails the test when the upgrade is refused. */
export async function wsOpen(port: number, opts: { origin?: string; host?: string; path?: string } = {}): Promise<Ws> {
  const r = await wsConnect(port, opts);
  if (typeof r === 'number') throw new Error(`upgrade on port ${port} refused with HTTP ${r}`);
  return r;
}

/** A WebSocket server on 127.0.0.1 that hands every accepted connection to `onConnection`. */
export class WsServer {
  readonly connections: Ws[] = [];
  readonly origins: string[] = [];
  private readonly server: Server;
  port = 0;

  constructor(onConnection: (ws: Ws, origin: string) => void) {
    this.server = createServer((_, res) => res.writeHead(404).end());
    this.server.on('upgrade', (req, socket, head) => {
      const key = String(req.headers['sec-websocket-key']);
      const accept = createHash('sha1').update(`${key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11`).digest('base64');
      socket.write(`HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`);
      const ws = new Ws(socket as Socket, head, false);
      const origin = String(req.headers.origin ?? '');
      this.connections.push(ws);
      this.origins.push(origin);
      onConnection(ws, origin);
    });
  }

  listen(port: number): Promise<void> {
    return new Promise((resolve, reject) => {
      this.server.once('error', reject);
      this.server.listen(port, '127.0.0.1', () => {
        this.port = (this.server.address() as { port: number }).port;
        resolve();
      });
    });
  }

  /** Every message any connection received, in order of connection. */
  get received(): Json[] {
    return this.connections.flatMap((c) => c.received);
  }

  close(): Promise<void> {
    for (const c of this.connections) c.destroy();
    return new Promise((r) => this.server.close(() => r()));
  }
}

/** How far a pairing exchange of the test's own got, and what it saw. */
export interface PairRun {
  ws: Ws;
  ne: Buffer;
  ng: Buffer | null;
  party: Cpace | null;
  keys: PairKeys | null;
  /** The last message (or `__` end, close, timeout) the engine sent. */
  last: Json;
  /** Whether the engine's `paired` tag was right under the test's keys. */
  tbRight: boolean | null;
}

/**
 * The extension's side of the pairing exchange of section 2, run by the test
 * on `ws` with `code`, as far as `upTo`: `pair` only, then `pair_share`,
 * then `pair_confirm`, then the session exchange with the new key on the
 * same connection. It stops early at any answer that is not the next step.
 * `confirm` replaces the extension's tag (to send a wrong one).
 */
export async function pairAs(
  ws: Ws,
  input: { port: number; origin: string; code: string },
  upTo: 'pair' | 'pair_share' | 'pair_confirm' | 'session',
  opts: { confirm?: string; ne?: Buffer } = {},
): Promise<PairRun> {
  const ne = opts.ne ?? nonce();
  const run: PairRun = { ws, ne, ng: null, party: null, keys: null, last: null, tbRight: null };
  ws.send({ type: 'pair', nonce: b64(ne) });
  run.last = await ws.next();
  if (run.last.type !== 'pair_challenge' || upTo === 'pair') return run;
  run.ng = unb64(run.last.nonce);
  run.party = new Cpace('extension', { ...input, ne, ng: run.ng });
  ws.send({ type: 'pair_share', share: run.party.share });
  run.last = await ws.next();
  if (run.last.type !== 'pair_reply' || upTo === 'pair_share') return run;
  const k = run.party.finish(run.last.share);
  if (typeof k === 'string') throw new Error(`the engine's share must be refused: ${k}`);
  run.keys = k;
  ws.send({ type: 'pair_confirm', confirm: opts.confirm ?? k.ta });
  run.last = await ws.next();
  if (run.last.type !== 'paired') return run;
  run.tbRight = run.last.confirm === k.tb;
  if (upTo === 'pair_confirm') return run;
  const ne2 = nonce();
  ws.send({ type: 'hello', nonce: b64(ne2), ext_version: '0.0.0-e2e' });
  run.last = await ws.next();
  if (run.last.type !== 'challenge') return run;
  const ng2 = unb64(run.last.nonce);
  if (proof(k.linkKey, LABELS.linkEngine, input.port, ne2, ng2) !== run.last.proof) throw new Error('the engine proof is wrong under the new key');
  ws.send({ type: 'prove', proof: proof(k.linkKey, LABELS.linkExtension, input.port, ne2, ng2) });
  run.last = await ws.next();
  return run;
}

/**
 * The session exchange from the extension's side, with the key the test
 * read from the engine's data folder. Returns the connection after
 * `welcome`, or throws with what the engine said.
 */
export async function openSession(port: number, origin: string, key: Uint8Array): Promise<Ws> {
  const ws = await wsOpen(port, { origin });
  const ne = nonce();
  ws.send({ type: 'hello', nonce: b64(ne), ext_version: '0.0.0-e2e' });
  const ch = await ws.next();
  if (ch.type !== 'challenge') throw new Error(`expected challenge, got ${JSON.stringify(ch)}`);
  const ng = unb64(ch.nonce);
  if (proof(key, LABELS.linkEngine, port, ne, ng) !== ch.proof) throw new Error('the engine proof is wrong');
  ws.send({ type: 'prove', proof: proof(key, LABELS.linkExtension, port, ne, ng) });
  const w = await ws.next();
  if (w.type !== 'welcome') throw new Error(`expected welcome, got ${JSON.stringify(w)}`);
  return ws;
}

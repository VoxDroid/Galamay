/**
 * Drives the real engine binary, `galamayd`, over its stdin/stdout JSON lines
 * (crates/galamay-engine/README.md). One instance per test, on a free port of
 * the range the extension scans, with a fresh data folder.
 */
import { spawn, type ChildProcess } from 'node:child_process';
import { createServer } from 'node:net';
import path from 'node:path';
import { existsSync } from 'node:fs';
import { E2E_ROOT } from './paths.ts';

export const GALAMAYD = path.join(E2E_ROOT, '.out', process.platform === 'win32' ? 'galamayd.exe' : 'galamayd');

/** The ports the extension scans, in order (docs/protocol.md section 2). */
export const LINK_PORTS = Array.from({ length: 10 }, (_, i) => 47615 + i);

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type Json = any;

export interface EngineLine {
  /** Arrival index, for "after this point" waits. */
  n: number;
  at: number;
  value: Json;
}

function portFree(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const s = createServer();
    s.once('error', () => resolve(false));
    s.listen(port, '127.0.0.1', () => s.close(() => resolve(true)));
  });
}

/**
 * The lowest free port of the link range. The extension tries the ports in
 * order and takes the first Galamay engine that answers, so the lowest free
 * port is the one it will find first.
 */
export async function freeLinkPort(): Promise<number> {
  for (const p of LINK_PORTS) {
    if (await portFree(p)) return p;
  }
  throw new Error('no free port in 47615..47624 for galamayd');
}

/** The `n` lowest free ports of the link range, lowest first. */
export async function freeLinkPorts(n: number): Promise<number[]> {
  const out: number[] = [];
  for (const p of LINK_PORTS) {
    if (out.length === n) break;
    if (await portFree(p)) out.push(p);
  }
  if (out.length < n) throw new Error(`fewer than ${n} free ports in 47615..47624`);
  return out;
}

/** Ports below `port` in the range that something else listens on. */
export async function busyPortsBelow(port: number): Promise<number[]> {
  const out: number[] = [];
  for (const p of LINK_PORTS) {
    if (p >= port) break;
    if (!(await portFree(p))) out.push(p);
  }
  return out;
}

export class Galamayd {
  readonly lines: EngineLine[] = [];
  readonly stderr: string[] = [];
  private proc: ChildProcess | null = null;
  private nextId = 1;
  private buf = '';
  private waiters: Array<() => void> = [];
  exitCode: number | null = null;
  exited: Promise<number | null> = Promise.resolve(null);
  port = 0;
  /** Every process this object ever started, for the leftover check. */
  static readonly pids = new Set<number>();

  readonly dataDir: string;
  private wantedPort: number | undefined;

  constructor(dataDir: string, wantedPort?: number) {
    this.dataDir = dataDir;
    this.wantedPort = wantedPort;
  }

  get running(): boolean {
    return this.proc !== null && this.exitCode === null;
  }

  get pid(): number | undefined {
    return this.proc?.pid;
  }

  /** Starts the process and waits for `listening` (or `fatal`). */
  async start(timeoutMs = 20_000): Promise<Json> {
    if (!existsSync(GALAMAYD)) throw new Error(`${GALAMAYD} is missing; run the suite through "pnpm e2e" so it is built first`);
    this.wantedPort ??= await freeLinkPort();
    const since = this.mark();
    this.exitCode = null;
    const proc = spawn(GALAMAYD, ['--data', this.dataDir, '--port', String(this.wantedPort)], {
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true,
    });
    this.proc = proc;
    if (proc.pid) Galamayd.pids.add(proc.pid);
    this.buf = '';
    proc.stdout?.setEncoding('utf8');
    proc.stdout?.on('data', (chunk: string) => this.onData(chunk));
    proc.stderr?.setEncoding('utf8');
    proc.stderr?.on('data', (chunk: string) => this.stderr.push(chunk));
    proc.stdin?.on('error', () => undefined);
    this.exited = new Promise((resolve) => {
      proc.once('exit', (code) => {
        this.exitCode = code ?? -1;
        this.wake();
        resolve(code);
      });
    });
    const first = await this.waitEvent((e) => e.event === 'listening' || e.event === 'fatal', { since, timeoutMs });
    if (first.event === 'fatal') throw new Error(`galamayd failed to start: ${first.message}`);
    this.port = first.port;
    return first;
  }

  private onData(chunk: string): void {
    this.buf += chunk;
    let i: number;
    while ((i = this.buf.indexOf('\n')) >= 0) {
      const line = this.buf.slice(0, i).trim();
      this.buf = this.buf.slice(i + 1);
      if (!line) continue;
      let value: Json;
      try {
        value = JSON.parse(line);
      } catch {
        value = { event: '__unparsed', line };
      }
      this.lines.push({ n: this.lines.length, at: Date.now(), value });
    }
    this.wake();
  }

  private wake(): void {
    const w = this.waiters;
    this.waiters = [];
    for (const f of w) f();
  }

  mark(): number {
    return this.lines.length;
  }

  events(pred: (e: Json) => boolean = () => true, since = 0): Json[] {
    return this.lines.slice(since).map((l) => l.value).filter(pred);
  }

  /** Waits for an output line that matches, at or after `since`. */
  async waitEvent(pred: (e: Json) => boolean, opts: { since?: number; timeoutMs?: number } = {}): Promise<Json> {
    const since = opts.since ?? 0;
    const deadline = Date.now() + (opts.timeoutMs ?? 15_000);
    let scanned = since;
    for (;;) {
      for (; scanned < this.lines.length; scanned++) {
        const v = this.lines[scanned]!.value;
        if (pred(v)) return v;
      }
      if (this.exitCode !== null && this.proc && scanned >= this.lines.length) {
        throw new Error(`galamayd exited (code ${this.exitCode}) while waiting; stderr: ${this.stderr.join('').slice(-2000)}`);
      }
      const left = deadline - Date.now();
      if (left <= 0) {
        const tail = this.lines.slice(-15).map((l) => JSON.stringify(l.value).slice(0, 400)).join('\n');
        throw new Error(`timed out waiting for a galamayd event; last lines:\n${tail}`);
      }
      await new Promise<void>((resolve) => {
        const t = setTimeout(resolve, Math.min(left, 250));
        this.waiters.push(() => {
          clearTimeout(t);
          resolve();
        });
      });
    }
  }

  /** Sends a raw line (for tests of the command reader itself). */
  writeLine(line: string): void {
    this.proc?.stdin?.write(`${line}\n`);
  }

  /** Runs a command and returns its whole reply line. */
  async request(cmd: string, fields: Record<string, unknown> = {}, timeoutMs = 30_000): Promise<Json> {
    if (!this.running) throw new Error(`galamayd is not running (command ${cmd})`);
    const id = `e2e-${this.nextId++}`;
    const since = this.mark();
    this.writeLine(JSON.stringify({ cmd, ...fields, id }));
    return this.waitEvent((e) => (e.event === 'reply' || e.event === 'pairing_code') && e.id === id, { since, timeoutMs });
  }

  /** Runs a command and returns its result, or throws its error. */
  async cmd(cmd: string, fields: Record<string, unknown> = {}, timeoutMs = 30_000): Promise<Json> {
    const r = await this.request(cmd, fields, timeoutMs);
    if (r.event === 'pairing_code') return r;
    if (!r.ok) throw new Error(`galamayd ${cmd} failed: ${r.error}`);
    return r.result;
  }

  async pairingCode(): Promise<string> {
    const r = await this.request('pair');
    if (r.event !== 'pairing_code') throw new Error(`pair failed: ${JSON.stringify(r)}`);
    return r.code as string;
  }

  /**
   * Ends a pairing lock the way the app's "End the lock now" does: over
   * stdin, the owner's side. Resolves to whether a lock was running.
   */
  async unlockPairing(): Promise<boolean> {
    return (await this.cmd('unlock_pairing')) as boolean;
  }

  async addScope(dir: string, access: 'read' | 'read_write' = 'read_write'): Promise<Json> {
    return this.cmd('add_scope', { path: dir, access });
  }

  /** Hard kill: no shutdown, no flushing (TerminateProcess on Windows). */
  async kill(): Promise<void> {
    if (!this.proc || this.exitCode !== null) return;
    this.proc.kill('SIGKILL');
    await this.exited;
  }

  /** Orderly stop: `shutdown`, then wait; kills if it hangs. */
  async stop(timeoutMs = 10_000): Promise<void> {
    if (!this.proc || this.exitCode !== null) return;
    try {
      this.writeLine(JSON.stringify({ cmd: 'shutdown', id: 'e2e-shutdown' }));
      this.proc.stdin?.end();
    } catch {
      // ignore
    }
    const t = setTimeout(() => this.proc?.kill('SIGKILL'), timeoutMs);
    await this.exited;
    clearTimeout(t);
  }

  /** Latest state of every task the engine reported, by task id. */
  taskStates(): Map<string, Json> {
    const m = new Map<string, Json>();
    for (const e of this.events((x) => x.event === 'task')) m.set(e.task, e);
    return m;
  }

  /** Latest version of every card the engine reported, by card id. */
  cards(task?: string): Map<string, Json> {
    const m = new Map<string, Json>();
    for (const e of this.events((x) => x.event === 'cards' && (task === undefined || x.task === task))) {
      for (const c of e.cards) m.set(c.id, c);
    }
    return m;
  }

  async waitTask(pred: (e: Json) => boolean, opts: { since?: number; timeoutMs?: number } = {}): Promise<Json> {
    return this.waitEvent((e) => e.event === 'task' && pred(e), opts);
  }

  /** Calls waiting for a decision in `task`, with their previews (the `approvals` command). */
  async waiting(task: string): Promise<Json[]> {
    const all = (await this.cmd('approvals')) as Json[];
    return all.filter((a) => a.task === task).flatMap((a) => a.calls);
  }

  /**
   * Decides calls the way the desktop app does: each named with the
   * `preview` it is waiting with. `which` is a list of call ids or `all`.
   * Returns the whole reply, so a refusal can be checked.
   */
  async decide(task: string, which: string[] | 'all', allow: boolean, remember: 'once' | 'task' = 'once'): Promise<Json> {
    const waiting = await this.waiting(task);
    const ids = which === 'all' ? waiting.map((c) => c.call_id as string) : which;
    const calls = ids.map((id) => ({ call_id: id, preview: waiting.find((c) => c.call_id === id)?.preview ?? 'A'.repeat(43) }));
    return this.request('decide', { task, calls, allow, remember });
  }

  async waitApproval(opts: { since?: number; timeoutMs?: number; task?: string } = {}): Promise<Json> {
    return this.waitEvent((e) => e.event === 'approval_pending' && (opts.task === undefined || e.task === opts.task), opts);
  }
}

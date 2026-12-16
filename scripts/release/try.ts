// Starts a built Galamay once and checks that its engine answers:
//
//   node scripts/release/try.ts <program> [arguments]
//
// It gets a data folder of its own, and is stopped afterwards.
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import net from 'node:net';
import { tmpdir } from 'node:os';
import path from 'node:path';

const PORTS = Array.from({ length: 10 }, (_, i) => 47615 + i);

const open = (port: number): Promise<boolean> =>
  new Promise((resolve) => {
    const s = net.connect({ host: '127.0.0.1', port });
    s.once('connect', () => (s.destroy(), resolve(true)));
    s.once('error', () => resolve(false));
  });
const listening = async (): Promise<number | undefined> => {
  for (const p of PORTS) if (await open(p)) return p;
  return undefined;
};

const [program, ...args] = process.argv.slice(2);
if (!program) throw new Error('name the program to start');
if (await listening()) throw new Error('a Galamay engine is already running here');

const data = mkdtempSync(path.join(tmpdir(), 'galamay-try-'));
// In a group of its own, so that everything it started can be stopped.
const child = spawn(program, [...args, `--data-dir=${data}`], { stdio: 'inherit', detached: true });
let ended: string | undefined;
child.once('error', (e) => (ended = e.message));
child.once('exit', (code, signal) => (ended = `it ended (${code ?? signal})`));

let port: number | undefined;
for (let i = 0; i < 60 && !ended && !port; i++) {
  await new Promise((r) => setTimeout(r, 1000));
  port = await listening();
}
// Still there a moment later, so it did not fail right after it started.
if (port) await new Promise((r) => setTimeout(r, 5000));
const failed = ended ?? (port ? undefined : 'its engine did not listen within a minute');
if (child.pid && !ended) process.kill(-child.pid, 'SIGTERM');
await new Promise((r) => setTimeout(r, 2000));
rmSync(data, { recursive: true, force: true });
if (failed) {
  console.error(`${program} does not work: ${failed}`);
  process.exit(1);
}
console.log(`${program} started, and its engine listens on port ${port}`);
process.exit(0);

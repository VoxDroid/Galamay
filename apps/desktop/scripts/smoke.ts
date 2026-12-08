// Starts the release build with a fresh data folder and checks that it stays
// up, that its engine created its data and accepts connections on one of the
// Galamay ports, then ends it. Run by `pnpm smoke` after `pnpm build`.
import { spawn } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmSync } from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { appPath } from './e2e-setup.ts';

const exe = appPath();
if (!existsSync(exe)) throw new Error(`Build the app first (pnpm build): ${exe} is missing.`);

const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

const ports = (): Promise<number[]> =>
  Promise.all(
    Array.from({ length: 10 }, (_, i) => 47615 + i).map(
      (port) =>
        new Promise<number>((resolve) => {
          const s = net.connect(port, '127.0.0.1', () => {
            s.end();
            resolve(port);
          });
          s.on('error', () => resolve(0));
        }),
    ),
  ).then((l) => l.filter((p) => p !== 0));

const base = mkdtempSync(path.join(os.tmpdir(), 'galamay-smoke-'));
const data = path.join(base, 'data');
const before = new Set(await ports());
const child = spawn(exe, [`--data-dir=${data}`], { stdio: 'ignore', windowsHide: true });
const run: { exited: number | null } = { exited: null };
child.on('exit', (code) => {
  run.exited = code ?? -1;
});

let ok = false;
let opened: number[] = [];
try {
  for (let i = 0; i < 60 && run.exited === null; i++) {
    await sleep(250);
    opened = (await ports()).filter((p) => !before.has(p));
    if (opened.length > 0 && existsSync(data) && readdirSync(data).length > 0) {
      ok = true;
      break;
    }
  }
  if (ok) {
    await sleep(2000);
    ok = run.exited === null;
  }
} finally {
  if (run.exited === null) {
    spawn('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
    // Wait until the app is gone, so its files are no longer open.
    const running = (): boolean => run.exited === null;
    for (let i = 0; i < 40 && running(); i++) await sleep(250);
    await sleep(500);
  }
  // A just-closed file can stay locked for a moment (for example while a
  // virus scanner reads it), so removing it is tried for a while.
  rmSync(base, { recursive: true, force: true, maxRetries: 50, retryDelay: 200 });
}

if (!ok) {
  console.error(`smoke: the release build did not start properly (exit code ${String(run.exited)}).`);
  process.exit(1);
}
console.log(`smoke: ${path.basename(exe)} started, engine listening on port ${String(opened[0])}, data folder written.`);

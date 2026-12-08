/**
 * One command for the whole suite:
 *
 *   pnpm e2e                (in tests/e2e)
 *   pnpm e2e -g "crash"     (extra arguments go to Playwright)
 *
 * Builds `galamayd` and the extension's development build, runs every spec
 * one after another, then checks that no galamayd or Chromium process and
 * no temporary folder of the run was left behind.
 */
import { spawnSync } from 'node:child_process';
import { copyFile, mkdir, readdir, rmdir } from 'node:fs/promises';
import path from 'node:path';
import { buildDevExtension } from './build-extension.ts';
import { E2E_ROOT, OUT_DIR, REPO_ROOT, SUITE_ROOT, TEMP_PREFIX } from '../lib/paths.ts';
import { GALAMAYD } from '../lib/galamayd.ts';
import { processes } from '../lib/procs.ts';
import { removeTree } from '../lib/files.ts';

const started = Date.now();
const exe = process.platform === 'win32' ? 'galamayd.exe' : 'galamayd';

function step(what: string): void {
  console.log(`\n== ${what}`);
}

step('building galamayd (cargo may wait for a lock held by another build)');
const cargo = spawnSync('cargo', ['build', '-p', 'galamay-engine', '--bin', 'galamayd'], { cwd: REPO_ROOT, stdio: 'inherit' });
if (cargo.status !== 0) {
  console.error('cargo build failed');
  process.exit(cargo.status ?? 1);
}
await mkdir(OUT_DIR, { recursive: true });
// A copy, so a run never holds the build output open and a concurrent build cannot swap it mid-run.
await copyFile(path.join(REPO_ROOT, 'target', 'debug', exe), GALAMAYD);

step('building the extension (development build, with the mock chat)');
console.log(await buildDevExtension());

const listRoot = async (): Promise<string[]> => readdir(SUITE_ROOT).catch(() => []);
const tempBefore = new Set(await listRoot());

step('running the suite');
const cli = path.join(REPO_ROOT, 'apps', 'extension', 'node_modules', '@playwright', 'test', 'cli.js');
const pw = spawnSync(process.execPath, [cli, 'test', '-c', 'playwright.config.ts', ...process.argv.slice(2)], { cwd: E2E_ROOT, stdio: 'inherit' });

step('checking for leftovers');
let leftovers = 0;
const gal = path.resolve(GALAMAYD).toLowerCase();
for (const p of processes()) {
  const cmd = p.cmd.toLowerCase();
  const ours = cmd.includes(gal) || (cmd.includes(TEMP_PREFIX) && /chrom/i.test(p.name + cmd));
  if (!ours) continue;
  leftovers++;
  console.error(`left behind: ${p.name} (pid ${p.pid}) ${p.cmd.slice(0, 200)}`);
  try {
    process.kill(p.pid, 'SIGKILL');
  } catch {
    // gone already
  }
}
for (const name of await listRoot()) {
  if (tempBefore.has(name)) continue;
  leftovers++;
  console.error(`left behind: temporary folder ${path.join(SUITE_ROOT, name)}`);
  await removeTree(path.join(SUITE_ROOT, name));
}
// The suite's own root goes too, once nothing is left in it.
if ((await listRoot()).length === 0) await rmdir(SUITE_ROOT).catch(() => undefined);
console.log(leftovers === 0 ? 'no galamayd or Chromium process and no temporary folder left behind' : `${leftovers} leftovers removed`);
console.log(`total time ${Math.round((Date.now() - started) / 1000)} s`);
process.exit(pw.status !== 0 ? (pw.status ?? 1) : leftovers > 0 ? 3 : 0);

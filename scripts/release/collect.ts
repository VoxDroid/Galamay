// Gathers what a release publishes into one folder, under names that say what
// each file is, with the update feed and the checksums.
//
//   node scripts/release/collect.ts <folder> [base address of the files]
//
// The installer and its signature come from `tauri build`, the extension from
// `pnpm build` and `pnpm build:firefox`.
import { createHash } from 'node:crypto';
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { current, section } from './version.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const version = current();
const out = path.resolve(process.argv[2] ?? path.join(ROOT, 'target/release-files/publish'));
const base = process.argv[3] ?? `https://github.com/VoxDroid/Galamay/releases/download/v${version}`;

const setup = path.join(ROOT, 'target/release/bundle/nsis', `Galamay_${version}_x64-setup.exe`);
const sig = `${setup}.sig`;
for (const f of [setup, sig]) if (!existsSync(f)) throw new Error(`${path.relative(ROOT, f)} is missing: build the installer first (docs/releasing.md).`);

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
const installer = `Galamay-${version}-windows-setup.exe`;
copyFileSync(setup, path.join(out, installer));

// The app reads this file to learn of a new version (src-tauri/src/updates.rs).
const notes = section(readFileSync(path.join(ROOT, 'CHANGELOG.md'), 'utf8'), version);
const feed = {
  version,
  notes: notes.replace(/^#+ /gm, '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/[`*]/g, ''),
  pub_date: new Date().toISOString(),
  platforms: { 'windows-x86_64': { signature: readFileSync(sig, 'utf8').trim(), url: `${base}/${installer}` } },
};
writeFileSync(path.join(out, 'latest.json'), `${JSON.stringify(feed, null, 2)}\n`);

// Windows and GitHub's runners both have bsdtar, which writes zip files by their name.
const tar = process.platform === 'win32' ? path.join(process.env['SystemRoot'] ?? 'C:\\Windows', 'System32', 'tar.exe') : 'bsdtar';
for (const [folder, name] of [
  ['production', 'chrome-edge'],
  ['firefox', 'firefox-unsigned'],
] as const) {
  const from = path.join(ROOT, 'apps/extension/dist', folder);
  const made = (JSON.parse(readFileSync(path.join(from, 'manifest.json'), 'utf8')) as { version: string }).version;
  if (made !== version) throw new Error(`apps/extension/dist/${folder} is version ${made}, not ${version}: build it again.`);
  execFileSync(tar, ['-a', '-cf', path.join(out, `galamay-extension-${version}-${name}.zip`), ...readdirSync(from)], { cwd: from });
}
copyFileSync(path.join(ROOT, 'target/release-files/LICENSES.txt'), path.join(out, 'LICENSES.txt'));

const sums = readdirSync(out)
  .sort()
  .map((f) => `${createHash('sha256').update(readFileSync(path.join(out, f))).digest('hex')}  ${f}`);
writeFileSync(path.join(out, 'SHA256SUMS.txt'), `${sums.join('\n')}\n`);
console.log(sums.join('\n'));

// After the installers are signed: checks each signature as the app will, then
// writes the update feed and the checksums. Nothing is released when a
// signature does not fit the key that installed copies have.
//
//   node scripts/release/feed.ts <folder> [base address of the files]
import { createHash } from 'node:crypto';
import { readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { check } from './minisign.ts';
import { current, section } from './version.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const folder = process.argv[2];
if (!folder) throw new Error('Which folder?');
const out = path.resolve(folder);
const version = current();
const base = process.argv[3] ?? `https://github.com/VoxDroid/Galamay/releases/download/v${version}`;
// An installed copy asks for its own kind first (the updater plugin's names).
const setup = `Galamay-${version}-windows-setup.exe`;
const appimage = `Galamay-${version}-linux.AppImage`;
const mac = `Galamay-${version}-macos.app.tar.gz`;
const installers = {
  'windows-x86_64-nsis': setup,
  'windows-x86_64-msi': `Galamay-${version}-windows.msi`,
  'windows-x86_64': setup,
  'linux-x86_64-deb': `Galamay-${version}-linux.deb`,
  'linux-x86_64-rpm': `Galamay-${version}-linux.rpm`,
  'linux-x86_64-appimage': appimage,
  'linux-x86_64': appimage,
  'darwin-x86_64': mac,
  'darwin-aarch64': mac,
};

const config = JSON.parse(readFileSync(path.join(ROOT, 'apps/desktop/src-tauri/tauri.release.json'), 'utf8')) as { plugins: { updater: { pubkey: string } } };
const signatures = new Map<string, string>();
for (const file of new Set(Object.values(installers))) {
  const signature = readFileSync(path.join(out, `${file}.sig`), 'utf8').trim();
  check(config.plugins.updater.pubkey, signature, readFileSync(path.join(out, file)), version);
  signatures.set(file, signature);
}
for (const file of signatures.keys()) rmSync(path.join(out, `${file}.sig`));

// The app reads this file to learn of a new version (src-tauri/src/updates.rs).
const notes = section(readFileSync(path.join(ROOT, 'CHANGELOG.md'), 'utf8'), version);
const feed = {
  version,
  notes: notes.replace(/^#+ /gm, '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/[`*]/g, ''),
  pub_date: new Date().toISOString(),
  platforms: Object.fromEntries(Object.entries(installers).map(([kind, file]) => [kind, { signature: signatures.get(file), url: `${base}/${file}` }])),
};
writeFileSync(path.join(out, 'latest.json'), `${JSON.stringify(feed, null, 2)}\n`);

const sums = readdirSync(out)
  .filter((f) => f !== 'SHA256SUMS.txt')
  .sort()
  .map((f) => `${createHash('sha256').update(readFileSync(path.join(out, f))).digest('hex')}  ${f}`);
writeFileSync(path.join(out, 'SHA256SUMS.txt'), `${sums.join('\n')}\n`);
console.log(`${sums.join('\n')}\nThe signatures fit the key, the files and version ${version}.`);

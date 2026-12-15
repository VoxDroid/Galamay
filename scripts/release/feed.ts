// After the installer is signed: checks the signature as the app will, then
// writes the update feed and the checksums. Nothing is released when the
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
const installer = `Galamay-${version}-windows-setup.exe`;

const config = JSON.parse(readFileSync(path.join(ROOT, 'apps/desktop/src-tauri/tauri.release.json'), 'utf8')) as { plugins: { updater: { pubkey: string } } };
const signature = readFileSync(path.join(out, `${installer}.sig`), 'utf8').trim();
check(config.plugins.updater.pubkey, signature, readFileSync(path.join(out, installer)), version);
rmSync(path.join(out, `${installer}.sig`));

// The app reads this file to learn of a new version (src-tauri/src/updates.rs).
const notes = section(readFileSync(path.join(ROOT, 'CHANGELOG.md'), 'utf8'), version);
const feed = {
  version,
  notes: notes.replace(/^#+ /gm, '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/[`*]/g, ''),
  pub_date: new Date().toISOString(),
  platforms: { 'windows-x86_64': { signature, url: `${base}/${installer}` } },
};
writeFileSync(path.join(out, 'latest.json'), `${JSON.stringify(feed, null, 2)}\n`);

const sums = readdirSync(out)
  .filter((f) => f !== 'SHA256SUMS.txt')
  .sort()
  .map((f) => `${createHash('sha256').update(readFileSync(path.join(out, f))).digest('hex')}  ${f}`);
writeFileSync(path.join(out, 'SHA256SUMS.txt'), `${sums.join('\n')}\n`);
console.log(`${sums.join('\n')}\nThe signature fits the key, the file and version ${version}.`);

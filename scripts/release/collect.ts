// Gathers what a release publishes into one folder, under names that say what
// each file is. Signing it and writing the update feed come after (feed.ts).
//
//   node scripts/release/collect.ts <folder>
//
// The installer comes from `tauri build`, the extension from
// `pnpm build` and `pnpm build:firefox`.
import { copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { current } from './version.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const version = current();
const out = path.resolve(process.argv[2] ?? path.join(ROOT, 'target/release-files/publish'));

const setup = path.join(ROOT, 'target/release/bundle/nsis', `Galamay_${version}_x64-setup.exe`);
if (!existsSync(setup)) throw new Error(`${path.relative(ROOT, setup)} is missing: build the installer first (docs/releasing.md).`);

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
copyFileSync(setup, path.join(out, `Galamay-${version}-windows-setup.exe`));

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
console.log(readdirSync(out).sort().join('\n'));

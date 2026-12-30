// Gathers what a release publishes into one folder, under names that say what
// each file is. Signing it and writing the update feed come after (feed.ts).
//
//   node scripts/release/collect.ts <folder>
//
// Each system gathers what it built: Linux and macOS their packages, Windows
// its installers, the portable zip, the extension and the licence texts. The
// packages come from `tauri build --config src-tauri/tauri.release.json`, the
// extension from `pnpm build` and `pnpm build:firefox`.
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { current } from './version.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const version = current();
const out = path.resolve(process.argv[2] ?? path.join(ROOT, 'target/release-files/publish'));

// On macOS one program for both kinds of processor.
const bundles = path.join(ROOT, 'target', process.platform === 'darwin' ? 'universal-apple-darwin/release' : 'release', 'bundle');
const packages: Partial<Record<NodeJS.Platform, readonly (readonly [string, string])[]>> = {
  linux: [
    [`deb/Galamay_${version}_amd64.deb`, `Galamay-${version}-linux.deb`],
    [`rpm/Galamay-${version}-1.x86_64.rpm`, `Galamay-${version}-linux.rpm`],
    [`appimage/Galamay_${version}_amd64.AppImage`, `Galamay-${version}-linux.AppImage`],
  ],
  darwin: [[`dmg/Galamay_${version}_universal.dmg`, `Galamay-${version}-macos.dmg`]],
};
const mine = packages[process.platform];
if (mine) {
  rmSync(out, { recursive: true, force: true });
  mkdirSync(out, { recursive: true });
  for (const [from, to] of mine) copyFileSync(path.join(bundles, from), path.join(out, to));
  // What an installed copy on macOS updates itself from. Without the
  // variable, macOS puts a second file beside each for its own attributes.
  if (process.platform === 'darwin')
    execFileSync('tar', ['-czf', path.join(out, `Galamay-${version}-macos.app.tar.gz`), 'Galamay.app'], {
      cwd: path.join(bundles, 'macos'),
      env: { ...process.env, COPYFILE_DISABLE: '1' },
    });
  console.log(readdirSync(out).sort().join('\n'));
  process.exit(0);
}

const licences = path.join(ROOT, 'target/release-files/LICENSES.txt');
const setup = path.join(ROOT, 'target/release/bundle/nsis', `Galamay_${version}_x64-setup.exe`);
const msi = path.join(ROOT, 'target/release/bundle/msi', `Galamay_${version}_x64_en-US.msi`);
const program = path.join(ROOT, 'target/release/galamay.exe');
for (const f of [setup, msi, program, licences])
  if (!existsSync(f)) throw new Error(`${path.relative(ROOT, f)} is missing: build the installers first (docs/releasing.md).`);

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
copyFileSync(setup, path.join(out, `Galamay-${version}-windows-setup.exe`));
copyFileSync(msi, path.join(out, `Galamay-${version}-windows.msi`));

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

// The portable copy: one folder to unpack anywhere. The file portable.txt is
// what makes it portable (apps/desktop/src-tauri/src/portable.rs).
const staging = path.join(ROOT, 'target/release-files/portable');
const inside = path.join(staging, 'Galamay');
rmSync(staging, { recursive: true, force: true });
mkdirSync(inside, { recursive: true });
// The bundler marks the program for each installer and takes the mark away
// again; a marked one would ignore portable.txt.
if (!readFileSync(program).includes('__TAURI_BUNDLE_TYPE_VAR_UNK')) throw new Error('target/release/galamay.exe is marked as an installed copy: build it again.');
copyFileSync(program, path.join(inside, 'galamay.exe'));
copyFileSync(licences, path.join(inside, 'LICENSES.txt'));
// What the app copies for the browser to load; its version was checked above.
cpSync(path.join(ROOT, 'apps/extension/dist/production'), path.join(inside, 'extension'), { recursive: true });
writeFileSync(
  path.join(inside, 'portable.txt'),
  [
    'This is the portable copy of Galamay. Start galamay.exe.',
    '',
    'This file makes it portable: everything Galamay keeps (pairing, history, undo,',
    'settings) stays in this folder. Without this file it uses your Windows profile.',
    '',
    'To update it, quit Galamay from its tray icon and unpack the new zip over this',
    'folder. To remove it, turn off starting with Windows in Settings, quit Galamay',
    'and delete the folder.',
    '',
  ].join('\r\n'),
);
execFileSync(tar, ['-a', '-cf', path.join(out, `Galamay-${version}-windows-portable.zip`), 'Galamay'], { cwd: staging });

copyFileSync(licences, path.join(out, 'LICENSES.txt'));
console.log(readdirSync(out).sort().join('\n'));

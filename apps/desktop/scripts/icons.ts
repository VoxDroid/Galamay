// Generates the app icons from design/icon/out/ with the Tauri CLI.
//
// The Tauri CLI scales one source image to every size. The design has a
// separate small variant for 16, 32 and 48 px (the main mark turns into a pale
// ring below 48 px), so after the CLI runs, the small sizes are replaced by the
// design's own small renders: icon.ico (which carries 16, 32 and 48), 32x32.png
// and the tray icon.
import { execFileSync } from 'node:child_process';
import { copyFileSync, rmSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const APP = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC = path.resolve(APP, '..', '..', 'design', 'icon', 'out');
const OUT = path.join(APP, 'src-tauri', 'icons');

const cli = path.join(APP, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
execFileSync(process.execPath, [cli, 'icon', path.join(SRC, 'galamay-1024.png'), '--output', OUT], {
  cwd: APP,
  stdio: 'inherit',
});

// Desktop only: drop the mobile and store-tile sets the CLI also writes.
for (const dir of ['android', 'ios']) {
  rmSync(path.join(OUT, dir), { recursive: true, force: true });
}

copyFileSync(path.join(SRC, 'galamay.ico'), path.join(OUT, 'icon.ico'));
copyFileSync(path.join(SRC, 'galamay-32.png'), path.join(OUT, '32x32.png'));
copyFileSync(path.join(SRC, 'galamay-32.png'), path.join(OUT, 'tray.png'));

for (const f of ['icon.ico', '32x32.png', '128x128.png', '128x128@2x.png', 'tray.png']) {
  if (!existsSync(path.join(OUT, f))) {
    throw new Error(`icon ${f} was not generated`);
  }
}
console.log('icons written to', OUT);

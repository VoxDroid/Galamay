// Draws the installers' pictures from the arm of the app (design/arm): for the
// setup program the strip on its first and last page and the small picture in
// its header, for the MSI the same two in the sizes it wants, with the space
// its own text needs left white.
// Windows' installer takes plain 24-bit BMP files and nothing else.
//
//   node design/installer/render.mjs
//
// It uses the Chromium that the extension's tests use (apps/extension).
import { readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../..');
const out = path.join(root, 'apps/desktop/src-tauri/installer');
const { chromium } = createRequire(path.join(root, 'apps/extension/package.json'))('@playwright/test');

/** A 24-bit BMP: rows from the bottom up, blue first, each row filled to 4 bytes. */
function bmp(w, h, rgba) {
  const row = Math.ceil((w * 3) / 4) * 4;
  const b = Buffer.alloc(54 + row * h);
  b.write('BM');
  b.writeUInt32LE(b.length, 2);
  b.writeUInt32LE(54, 10);
  b.writeUInt32LE(40, 14);
  b.writeInt32LE(w, 18);
  b.writeInt32LE(h, 22);
  b.writeUInt16LE(1, 26);
  b.writeUInt16LE(24, 28);
  b.writeUInt32LE(row * h, 34);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = ((h - 1 - y) * w + x) * 4;
      b.set([rgba[i + 2], rgba[i + 1], rgba[i]], 54 + y * row + x * 3);
    }
  return b;
}

const browser = await chromium.launch();
const page = await browser.newPage();
await page.goto('about:blank');
const arm = `data:text/javascript;base64,${readFileSync(path.join(root, 'design/arm/arm.js')).toString('base64')}`;
for (const [name, w, h, paper, view] of [
  // The arm comes in from the right and curls; where it is cut is outside the picture.
  ['sidebar', 164, 314, '#f4ede1', { s: 0.6, x: 176, y: 214, L: 640 }],
  ['header', 150, 57, '#ffffff', { s: 0.215, x: 154, y: 46, L: 640 }],
  ['msi-dialog', 493, 312, '#f4ede1', { s: 0.6, x: 176, y: 214, L: 640, strip: 164 }],
  ['msi-banner', 493, 58, '#ffffff', { s: 0.215, x: 497, y: 46, L: 640 }],
]) {
  const px = await page.evaluate(
    async ([src, w, h, paper, v]) => {
      const { Arm, coil } = await import(src);
      // Drawn four times as large and brought down, for a clean edge.
      const big = document.createElement('canvas');
      big.width = w * 4;
      big.height = h * 4;
      const c = big.getContext('2d');
      c.fillStyle = paper;
      c.fillRect(0, 0, big.width, big.height);
      if (v.strip) {
        c.fillStyle = '#ffffff';
        c.fillRect(v.strip * 4, 0, big.width, big.height);
        c.beginPath();
        c.rect(0, 0, v.strip * 4, big.height);
        c.clip();
      }
      c.scale(4 * v.s, 4 * v.s);
      const a = new Arm({ x: v.x / v.s, y: v.y / v.s, L: v.L });
      a.jump(coil());
      a.shape();
      a.draw(c);
      const small = document.createElement('canvas');
      small.width = w;
      small.height = h;
      const d = small.getContext('2d');
      d.imageSmoothingQuality = 'high';
      d.drawImage(big, 0, 0, w, h);
      return [...d.getImageData(0, 0, w, h).data];
    },
    [arm, w, h, paper, view],
  );
  writeFileSync(path.join(out, `${name}.bmp`), bmp(w, h, px));
}
await browser.close();
console.log('drew the pictures in apps/desktop/src-tauri/installer');

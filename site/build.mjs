// Puts the project page together from this folder and the app's own parts: the
// arm and its stage, the colours, the fonts, the glyphs and the README's
// pictures. GitHub Pages serves the result (.github/workflows/pages.yml).
//
//   node site/build.mjs [folder]      (without a folder: target/site)
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '..');
const out = process.argv[2] ? path.resolve(process.argv[2]) : path.join(root, 'target/site');
const read = (f) => readFileSync(path.join(root, f), 'utf8');
const copy = (from, to) => cpSync(path.join(root, from), path.join(out, to));

// Only what this script makes is taken away, never the whole folder.
for (const d of ['images', 'fonts']) {
  rmSync(path.join(out, d), { recursive: true, force: true });
  mkdirSync(path.join(out, d), { recursive: true });
}
for (const f of ['index.html', 'page.css', 'page.js']) copy(`site/${f}`, f);
copy('design/tokens.css', 'tokens.css');
copy('design/arm/arm.js', 'arm.js');

const stage = stripTypeScriptTypes(read('apps/desktop/src/lib/stage.ts'));
const local = stage.replace('../generated/arm/arm.js', './arm.js');
if (local === stage) throw new Error('stage.ts no longer imports the arm from where this script expects it.');
writeFileSync(path.join(out, 'stage.js'), local);

const names = ['move', 'write', 'folder', 'file', 'done', 'denied', 'undone'];
const glyphs = Object.fromEntries(names.map((n) => [n, read(`design/icons/out/${n}.svg`).replace(/<\?xml[^>]*>/, '').trim()]));
writeFileSync(path.join(out, 'glyphs.js'), `export const GLYPHS = ${JSON.stringify(glyphs)};\n`);

for (const [dir, file] of [['fraunces', 'Fraunces-VF'], ['atkinson-hyperlegible-next', 'AtkinsonHyperlegibleNext-VF'], ['atkinson-hyperlegible-mono', 'AtkinsonHyperlegibleMono-VF']]) {
  copy(`design/fonts/${dir}/${file}.woff2`, `fonts/${file}.woff2`);
  copy(`design/fonts/${dir}/OFL.txt`, `fonts/${file}-OFL.txt`);
}
copy('design/icon/out/galamay-64.png', 'images/icon-64.png');
for (const n of ['app-approvals-light', 'app-approvals-dark', 'app-history-light', 'app-history-dark', 'footer', 'social-preview', 'demo-poster', 'film-blender-poster', 'film-code-poster']) copy(`docs/images/${n}.png`, `images/${n}.png`);
for (const n of ['demo', 'film-blender', 'film-code'].flatMap((f) => [`${f}.mp4`, `${f}.vtt`])) copy(`docs/images/${n}`, `images/${n}`);

// Every file the page names must be there, and every link inside the page must lead somewhere.
const html = read('site/index.html');
const used = [...html.matchAll(/(?:src|srcset|href|poster)="([^"#:]+)"/g)].map((m) => m[1]);
for (const f of [...used, ...[...read('site/page.css').matchAll(/url\(([^)]+)\)/g)].map((m) => m[1])]) readFileSync(path.join(out, f));
for (const [, id] of html.matchAll(/href="#([^"]+)"/g)) if (!html.includes(`id="${id}"`)) throw new Error(`The page has no place named ${id}.`);
console.log(`The page is in ${path.relative(process.cwd(), out)}.`);

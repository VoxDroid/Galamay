/**
 * Brings the design assets into the extension without changing them, except
 * that the app icons lose every PNG chunk that is not needed to draw them
 * (`pngDrawingOnly`): the 16 and 32 px icons are shown inside chat pages.
 *
 * Into the source tree (src/generated, not committed), so pages, the content
 * script, the type checker and the tests can import them:
 *   - design/tokens.css           -> src/generated/tokens.css
 *   - design/icons/out/*.svg      -> src/generated/glyphs.ts (the path data
 *     of each glyph and its 16 px drawing, drawn as inline SVG elements that
 *     follow `currentColor`; nothing is parsed as HTML at run time)
 *   - the six chip glyphs        -> src/generated/chip-glyphs.ts, so the
 *     content script carries only what the in-page chip draws
 *   - design/fonts/<family>/*-VF.woff2 and OFL.txt -> src/generated/public/fonts/<family>/
 *   - design/icon/out/galamay-<n>.png              -> src/generated/public/icons/
 *   - design/icons/out/approve-16.svg              -> src/generated/public/glyphs/
 *     (the check of a ticked check box, drawn by the pages' CSS as a mask)
 *     (the pages build copies public/ next to manifest.json, so the pages
 *     and the manifest find them at /fonts and /icons)
 *
 * Every glyph file must be exactly one filled path on the 24-unit grid; any
 * other shape stops the build rather than drawing something unchecked.
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { syncLanguages } from '../../../i18n/scripts/sync.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DESIGN = path.resolve(ROOT, '..', '..', 'design');
const GEN = path.join(ROOT, 'src', 'generated');
/** Copied as is into the extension root by the pages build. */
export const PUBLIC_DIR = path.join(GEN, 'public');

/** The font families and the files of each that ship: the upright variable font and its licence. */
export const FONT_FILES: Readonly<Record<string, readonly string[]>> = {
  fraunces: ['Fraunces-VF.woff2', 'OFL.txt'],
  'atkinson-hyperlegible-next': ['AtkinsonHyperlegibleNext-VF.woff2', 'OFL.txt'],
  'atkinson-hyperlegible-mono': ['AtkinsonHyperlegibleMono-VF.woff2', 'OFL.txt'],
};

/** App icon sizes copied into the build (manifest, toolbar, the panel's mark). */
export const ICON_SIZES = [16, 32, 48, 64, 128] as const;

/**
 * Glyph files the pages' CSS draws as a mask, copied unchanged to
 * public/glyphs: the 16 px check of `approve`, for a ticked check box (the
 * same file the desktop app uses).
 */
export const CSS_GLYPH_FILES = ['approve-16.svg'] as const;

/** Glyphs the in-page chip draws, one per chip word. */
const CHIP_GLYPHS = ['waiting', 'running', 'needs-approval', 'paused', 'failed', 'done'] as const;

const SVG =
  /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" width="(16|24)" height="\1" viewBox="0 0 24 24"><path fill="currentColor" d="([0-9 .MZLHVCSQTA-]+)"\/><\/svg>\s*$/i;

function readGlyphs(): Map<string, { d: string; d16: string }> {
  const dir = path.join(DESIGN, 'icons', 'out');
  const parts = new Map<string, { d?: string; d16?: string }>();
  for (const file of readdirSync(dir).sort()) {
    if (!file.endsWith('.svg')) continue;
    const m = SVG.exec(readFileSync(path.join(dir, file), 'utf8'));
    if (!m?.[2]) throw new Error(`glyph ${file} is not one filled path on the 24-unit grid`);
    const name = file.replace(/(-16)?\.svg$/, '');
    const entry = parts.get(name) ?? {};
    if (file.endsWith('-16.svg')) entry.d16 = m[2];
    else entry.d = m[2];
    parts.set(name, entry);
  }
  const out = new Map<string, { d: string; d16: string }>();
  for (const [name, g] of parts) {
    if (!g.d || !g.d16) throw new Error(`glyph ${name} lacks its 24 or 16 px drawing`);
    out.set(name, { d: g.d, d16: g.d16 });
  }
  return out;
}

/** The PNG chunks kept: the image, and how its colours are to be read. Every other chunk (text, time, EXIF, offsets, resolution) is dropped. */
export const PNG_KEPT_CHUNKS: readonly string[] = ['IHDR', 'PLTE', 'tRNS', 'sRGB', 'gAMA', 'cHRM', 'iCCP', 'IDAT', 'IEND'];

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

/**
 * A PNG with only the chunks needed to draw it. Each chunk carries its own
 * checksum, so the kept ones are copied byte for byte. Anything that is not
 * a well-formed PNG stops the build.
 */
export function pngDrawingOnly(png: Buffer): Buffer {
  if (png.length < 8 || !png.subarray(0, 8).equals(PNG_SIGNATURE)) throw new Error('not a PNG');
  const out: Buffer[] = [PNG_SIGNATURE];
  let at = 8;
  let ended = false;
  while (at < png.length) {
    if (at + 12 > png.length) throw new Error('PNG chunk cut short');
    const len = png.readUInt32BE(at);
    const type = png.toString('latin1', at + 4, at + 8);
    const end = at + 12 + len;
    if (end > png.length) throw new Error(`PNG chunk ${type} cut short`);
    if (PNG_KEPT_CHUNKS.includes(type)) out.push(png.subarray(at, end));
    at = end;
    if (type === 'IEND') {
      ended = true;
      break;
    }
  }
  if (!ended) throw new Error('PNG without its end');
  return Buffer.concat(out);
}

/**
 * Writes src/generated. Returns the number of glyphs.
 *
 * A file is written only when its content changed, and only files no longer
 * generated are removed. The build test runs this while other test files
 * import from src/generated; deleting the folder and writing it again under
 * them made such an import fail now and then.
 */
export function syncSources(): number {
  const kept = new Set<string>();
  const put = (file: string, data: string | Buffer): void => {
    kept.add(path.resolve(file));
    const bytes = typeof data === 'string' ? Buffer.from(data) : data;
    if (existsSync(file) && readFileSync(file).equals(bytes)) return;
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, bytes);
  };
  const copy = (from: string, to: string): void => {
    put(to, readFileSync(from));
  };
  copy(path.join(DESIGN, 'tokens.css'), path.join(GEN, 'tokens.css'));

  const glyphs = readGlyphs();
  const all = ['// Generated by scripts/sync-assets.ts from design/icons/out. Do not edit.', 'export const GLYPHS = {'];
  for (const [name, g] of glyphs) {
    all.push(`  ${JSON.stringify(name)}: { d: ${JSON.stringify(g.d)}, d16: ${JSON.stringify(g.d16)} },`);
  }
  all.push('} as const;', '', 'export type GlyphName = keyof typeof GLYPHS;', '');
  put(path.join(GEN, 'glyphs.ts'), all.join('\n'));

  const chip = ['// Generated by scripts/sync-assets.ts from design/icons/out. Do not edit.', '// The 16 px drawings of the glyphs the in-page chip shows.', 'export const CHIP_GLYPHS = {'];
  for (const name of CHIP_GLYPHS) {
    const g = glyphs.get(name);
    if (!g) throw new Error(`the chip needs the glyph ${name}`);
    chip.push(`  ${JSON.stringify(name)}: ${JSON.stringify(g.d16)},`);
  }
  chip.push('} as const;', '');
  put(path.join(GEN, 'chip-glyphs.ts'), chip.join('\n'));

  // The fonts, each with its licence, and the app icons.
  for (const [family, files] of Object.entries(FONT_FILES)) {
    const dir = path.join(PUBLIC_DIR, 'fonts', family);
    for (const f of files) copy(path.join(DESIGN, 'fonts', family, f), path.join(dir, f));
  }
  for (const file of CSS_GLYPH_FILES) {
    copy(path.join(DESIGN, 'icons', 'out', file), path.join(PUBLIC_DIR, 'glyphs', file));
  }
  for (const size of ICON_SIZES) {
    const name = `galamay-${String(size)}.png`;
    put(path.join(PUBLIC_DIR, 'icons', name), pngDrawingOnly(readFileSync(path.join(DESIGN, 'icon', 'out', name))));
  }
  // The languages: the lookup beside the code, the texts as files the pages and the worker read.
  for (const file of syncLanguages('extension', path.join(PUBLIC_DIR, 'locales'))) kept.add(file);
  prune(GEN, kept);
  return glyphs.size;
}

/** Removes from `dir` what was not generated this time, and folders left empty. */
function prune(dir: string, kept: ReadonlySet<string>): void {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = path.resolve(dir, e.name);
    if (e.isDirectory()) {
      prune(p, kept);
      if (readdirSync(p).length === 0) rmSync(p, { recursive: true, force: true });
    } else if (!kept.has(p)) rmSync(p, { force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const n = syncSources();
  console.log(`assets: ${String(n)} glyphs, 3 font families, icons, tokens`);
}

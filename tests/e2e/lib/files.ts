/**
 * Real files for the tests: a messy downloads folder, byte-exact snapshots
 * of a tree, and comparisons that name every difference.
 */
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { mkdir, readdir, readFile, writeFile, lstat, rm, chmod, mkdtemp } from 'node:fs/promises';
import { statSync } from 'node:fs';
import path from 'node:path';
import { deflateSync } from 'node:zlib';
import { SUITE_ROOT } from './paths.ts';

export const sha256 = (b: Buffer | string): string => createHash('sha256').update(b).digest('hex');

/** Forward slashes, as the instructions ask the AI to use. */
export const fwd = (p: string): string => p.replace(/\\/g, '/');

export async function tempDir(label: string): Promise<string> {
  await mkdir(SUITE_ROOT, { recursive: true });
  return mkdtemp(path.join(SUITE_ROOT, `${label}-`));
}

/** Removes a folder even when tests left read-only files in it. */
export async function removeTree(dir: string): Promise<void> {
  for (let i = 0; i < 5; i++) {
    try {
      await rm(dir, { recursive: true, force: true, maxRetries: 3, retryDelay: 200 });
      return;
    } catch {
      if (process.platform === 'win32') {
        try {
          execFileSync('attrib', ['-R', '-S', '-H', `${dir}\\*`, '/S', '/D'], { stdio: 'ignore' });
        } catch {
          // ignore
        }
      }
      await new Promise((r) => setTimeout(r, 300));
    }
  }
}

// ---- images made in code --------------------------------------------------

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

function crc32(buf: Buffer): number {
  let c = 0xffffffff;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type: string, data: Buffer): Buffer {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const td = Buffer.concat([Buffer.from(type, 'latin1'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(td));
  return Buffer.concat([len, td, crc]);
}

/** A real PNG with a gradient that depends on `seed`. */
export function png(width: number, height: number, seed: number): Buffer {
  const raw = Buffer.alloc((width * 3 + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (width * 3 + 1)] = 0;
    for (let x = 0; x < width; x++) {
      const o = y * (width * 3 + 1) + 1 + x * 3;
      raw[o] = (x * 7 + seed * 13) & 0xff;
      raw[o + 1] = (y * 5 + seed * 29) & 0xff;
      raw[o + 2] = ((x ^ y) + seed) & 0xff;
    }
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 2;
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

/** A real 24-bit BMP. */
export function bmp(width: number, height: number, seed: number): Buffer {
  const row = Math.ceil((width * 3) / 4) * 4;
  const size = 54 + row * height;
  const b = Buffer.alloc(size);
  b.write('BM', 0, 'latin1');
  b.writeUInt32LE(size, 2);
  b.writeUInt32LE(54, 10);
  b.writeUInt32LE(40, 14);
  b.writeInt32LE(width, 18);
  b.writeInt32LE(height, 22);
  b.writeUInt16LE(1, 26);
  b.writeUInt16LE(24, 28);
  b.writeUInt32LE(row * height, 34);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = 54 + y * row + x * 3;
      b[o] = (x + seed) & 0xff;
      b[o + 1] = (y * 3) & 0xff;
      b[o + 2] = (x * y + seed) & 0xff;
    }
  }
  return b;
}

/** Deterministic pseudo-random bytes. */
export function noise(n: number, seed: number): Buffer {
  const b = Buffer.alloc(n);
  let s = (seed * 2654435761) >>> 0 || 1;
  for (let i = 0; i < n; i++) {
    s ^= s << 13;
    s >>>= 0;
    s ^= s >>> 17;
    s ^= s << 5;
    s >>>= 0;
    b[i] = s & 0xff;
  }
  return b;
}

// ---- a downloads folder ---------------------------------------------------

export interface MadeFile {
  /** Path relative to the root, with `/`. */
  rel: string;
  kind: 'image' | 'document' | 'archive' | 'audio' | 'empty' | 'other';
}

/**
 * Tries to make `dir` case-sensitive (Windows per-folder flag). Returns
 * whether two names that differ only by case can now live in it.
 */
export async function makeCaseSensitive(dir: string): Promise<boolean> {
  if (process.platform !== 'win32') return true;
  try {
    execFileSync('fsutil.exe', ['file', 'setCaseSensitiveInfo', dir, 'enable'], { stdio: 'ignore' });
  } catch {
    return false;
  }
  try {
    await writeFile(path.join(dir, 'probe.txt'), 'a');
    await writeFile(path.join(dir, 'PROBE.txt'), 'b');
    const names = await readdir(dir);
    const ok = names.includes('probe.txt') && names.includes('PROBE.txt');
    await rm(path.join(dir, 'probe.txt'), { force: true });
    await rm(path.join(dir, 'PROBE.txt'), { force: true });
    return ok;
  } catch {
    return false;
  }
}

const UNICODE_NAMES = [
  'R\u00E9sum\u00E9 final.txt',
  '\u00DCbersicht M\u00E4rz.txt',
  '\u65E5\u672C\u8A9E\u306E\u30E1\u30E2.txt',
  '\u0417\u0430\u043C\u0435\u0442\u043A\u0438.txt',
  '\u0633\u0644\u0627\u0645.txt',
  'caf\u00E9 cr\u00E8me.txt',
  'party \u{1F389} photos.txt',
  'family \u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} trip.png',
  'rocket \u{1F680}.png',
  'emoji only \u{1F600}\u{1F601}.txt',
  '\u00C5ngstr\u00F6m.pdf',
  'na\u00EFve plan.txt',
  'combining e\u0301.txt',
  '\u212Aelvin sign.txt',
  'Kelvin letter.txt',
];

/**
 * Makes a downloads folder with `count` mixed files (at least 200), real
 * content, zero-byte files, Unicode and emoji names, a nested folder, and
 * (when the volume allows) names that differ only by case.
 */
export async function makeDownloads(root: string, count = 300): Promise<{ files: MadeFile[]; caseSensitive: boolean }> {
  await mkdir(root, { recursive: true });
  const files: MadeFile[] = [];
  const add = async (rel: string, data: Buffer | string, kind: MadeFile['kind']): Promise<void> => {
    const p = path.join(root, ...rel.split('/'));
    await mkdir(path.dirname(p), { recursive: true });
    await writeFile(p, data);
    files.push({ rel, kind });
  };
  let i = 0;
  for (const name of UNICODE_NAMES) {
    const ext = path.extname(name);
    const kind = ext === '.png' ? 'image' : 'document';
    await add(name, ext === '.png' ? png(16, 16, i) : `Text in ${name}\nline two ${i}\n`, kind);
    i++;
  }
  for (let k = 0; k < 6; k++) await add(`empty-${k}.txt`, '', 'empty');
  await add('empty.png', '', 'empty');
  // A nested folder that the AI moves as a whole.
  for (let k = 0; k < 5; k++) await add(`old project/src/file${k}.js`, `export const x${k} = ${k};\n`, 'other');
  await add('old project/README.md', '# Old project\n', 'other');

  const kinds: Array<[MadeFile['kind'], string, (n: number) => Buffer | string]> = [
    ['image', '.png', (n) => png(8 + (n % 40), 8 + (n % 23), n)],
    ['image', '.bmp', (n) => bmp(4 + (n % 17), 3 + (n % 11), n)],
    ['document', '.txt', (n) => `Note ${n}\n${'lorem ipsum '.repeat(n % 50)}\n`],
    ['document', '.csv', (n) => `id,value\n${Array.from({ length: n % 30 }, (_, j) => `${j},${j * n}`).join('\n')}\n`],
    ['document', '.json', (n) => JSON.stringify({ n, items: Array.from({ length: n % 10 }, (_, j) => j) })],
    ['archive', '.zip', (n) => Buffer.concat([Buffer.from('PK\x03\x04', 'latin1'), noise(200 + n * 3, n)])],
    ['audio', '.mp3', (n) => Buffer.concat([Buffer.from('ID3', 'latin1'), noise(500 + n * 5, n + 7)])],
    ['other', '.bin', (n) => noise(64 + (n % 300), n + 11)],
  ];
  let n = 0;
  while (files.length < count) {
    const [kind, ext, make] = kinds[n % kinds.length]!;
    await add(`download_${String(n).padStart(4, '0')}${ext}`, make(n), kind);
    n++;
  }
  // Names that differ only by case, in a case-sensitive subfolder.
  const cs = path.join(root, 'CaseTest');
  await mkdir(cs, { recursive: true });
  const caseSensitive = await makeCaseSensitive(cs);
  if (caseSensitive) {
    await add('CaseTest/report.txt', 'lower case report\n', 'document');
    await add('CaseTest/Report.txt', 'Title case report\n', 'document');
    await add('CaseTest/REPORT.txt', 'UPPER CASE REPORT\n', 'document');
  } else {
    await add('CaseTest/report.txt', 'only one report on this volume\n', 'document');
  }
  return { files, caseSensitive };
}

// ---- snapshots ------------------------------------------------------------

export interface Entry {
  type: 'file' | 'dir' | 'link';
  size: number;
  sha?: string;
}

export type Snapshot = Map<string, Entry>;

/** Every entry under `root`, by relative path, with the hash of each file. */
export async function snapshot(root: string): Promise<Snapshot> {
  const out: Snapshot = new Map();
  const walk = async (dir: string, rel: string): Promise<void> => {
    const names = await readdir(dir);
    names.sort();
    for (const name of names) {
      const p = path.join(dir, name);
      const r = rel ? `${rel}/${name}` : name;
      const st = await lstat(p);
      if (st.isSymbolicLink()) {
        out.set(r, { type: 'link', size: 0 });
      } else if (st.isDirectory()) {
        out.set(r, { type: 'dir', size: 0 });
        await walk(p, r);
      } else {
        const data = await readFile(p);
        out.set(r, { type: 'file', size: data.length, sha: sha256(data) });
      }
    }
  };
  await walk(root, '');
  return out;
}

/** Human-readable differences between two snapshots; empty when equal. */
export function diff(a: Snapshot, b: Snapshot, limit = 30): string[] {
  const out: string[] = [];
  for (const [k, v] of a) {
    const w = b.get(k);
    if (!w) out.push(`missing: ${k}`);
    else if (w.type !== v.type) out.push(`type changed: ${k} ${v.type} -> ${w.type}`);
    else if (v.sha !== w.sha || v.size !== w.size) out.push(`content changed: ${k}`);
  }
  for (const k of b.keys()) if (!a.has(k)) out.push(`extra: ${k}`);
  return out.slice(0, limit);
}

/** Makes a file read-only (or writable again). */
export async function setReadOnly(p: string, ro: boolean): Promise<void> {
  if (process.platform === 'win32') {
    execFileSync('attrib', [ro ? '+R' : '-R', p], { stdio: 'ignore' });
  } else {
    await chmod(p, ro ? 0o444 : 0o644);
  }
}

export function isReadOnly(p: string): boolean {
  if (process.platform !== 'win32') return (statSync(p).mode & 0o222) === 0;
  const out = execFileSync('attrib', [p], { encoding: 'utf8' });
  // attrib prints the attribute letters in columns before the path, as in "A    R       C:\x".
  return out.slice(0, out.indexOf(':') - 1).split(/\s+/).includes('R');
}

// Writes the licence texts that go with a release: one file with the licence
// and notice files of every library whose code is in the programs or the
// extension, as their licences ask. THIRD-PARTY-LICENSES.md is the list;
// this is the text behind it, gathered when a release is built.
//
//   node scripts/license-texts.ts <file to write>
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { ROOT, jsPackages, parseLock, rustPackages, installed } from './third-party-licenses.ts';

const NAMES = /^(licen[cs]e|copying|notice|copyright|unlicense|ofl)/i;

function textsIn(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isFile() && NAMES.test(e.name))
    .map((e) => readFileSync(path.join(dir, e.name), 'utf8').replace(/\r\n/g, '\n').trim())
    .filter((t) => t !== '');
}

const out = process.argv[2];
if (out === undefined) throw new Error('usage: node scripts/license-texts.ts <file to write>');

const meta = JSON.parse(
  execFileSync('cargo', ['metadata', '--format-version', '1', '--locked'], { cwd: ROOT, maxBuffer: 512 * 1024 * 1024, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'] }),
) as Parameters<typeof rustPackages>[0] & { packages: { name: string; version: string; manifest_path: string }[] };
const folder = new Map(meta.packages.map((p) => [`${p.name} ${p.version}`, path.dirname(p.manifest_path)]));

const users = new Map<string, { text: string; who: Set<string> }>();
const without: string[] = [];
function add(who: string, license: string, texts: string[]): void {
  if (texts.length === 0) without.push(`${who}: ${license || 'no licence stated'}`);
  for (const text of texts) {
    const key = createHash('sha256').update(text.replace(/\s+/g, ' ')).digest('hex');
    const u = users.get(key) ?? { text, who: new Set<string>() };
    u.who.add(who);
    users.set(key, u);
  }
}

for (const p of rustPackages(meta).items) {
  if (p.where !== 'ships') continue;
  add(`${p.name} ${p.version}`, p.license, textsIn(folder.get(`${p.name} ${p.version}`) ?? ''));
}
const store = installed(path.join(ROOT, 'node_modules', '.pnpm'));
for (const list of jsPackages(parseLock(readFileSync(path.join(ROOT, 'pnpm-lock.yaml'), 'utf8'))).prod.values()) {
  for (const p of list) if (!p.platform) add(`${p.name} ${p.version}`, 'see its page on npm', textsIn(store.get(`${p.name}@${p.version}`) ?? ''));
}
for (const d of readdirSync(path.join(ROOT, 'design', 'fonts'), { withFileTypes: true })) {
  if (d.isDirectory()) add(`${d.name} (font)`, 'OFL-1.1', textsIn(path.join(ROOT, 'design', 'fonts', d.name)));
}

const rule = '-'.repeat(72);
const parts = [
  'Galamay is licensed under MIT or Apache 2.0, at your choice.',
  'It contains the libraries and fonts below, under their own licences.',
  ...[...users.values()].map((u) => `${rule}\n${[...u.who].sort().join('\n')}\n${rule}\n\n${u.text}`),
];
if (without.length > 0) parts.push(`${rule}\nThese ship no licence file of their own. Their stated licence:\n\n${without.sort().join('\n')}\n${rule}`);
mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
writeFileSync(out, `${parts.join('\n\n')}\n`);
console.log(`Wrote ${out}: ${users.size} texts; ${without.length} packages without a licence file`);

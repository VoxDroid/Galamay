/**
 * The way in and out for whoever translates.
 *
 *   node scripts/batch.ts out <language> <folder> [texts per file]
 *       writes what is missing as numbered files: { "<number>": { text, one?, note?, where } }
 *   node scripts/batch.ts in <language> <folder>
 *       takes the answers, `<name>.done.json`: { "<number>": "text" or ["form", ...] }.
 *       An entry that breaks a rule is refused and named; the rest is kept.
 *   node scripts/batch.ts prune <language>
 *       takes out texts no source uses any more.
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { isLanguage } from '../src/languages.ts';
import { pluralForms, type Entry } from '../src/tr.ts';
import { check, items, readCatalog, writeCatalog, type Item } from './catalogs.ts';
import { wrong } from './rules.ts';

const [mode, language = '', folder = '', size = '150'] = process.argv.slice(2);
if (!isLanguage(language) || language === 'en') throw new Error(`no such language: ${language}`);
const { items: all, problems } = items();
if (problems.length > 0) throw new Error(problems.join('\n'));

if (mode === 'out') {
  mkdirSync(folder, { recursive: true });
  // Texts of one screen stay together, so they are translated in one tone.
  const missing = check(language, all).missing.sort((a, b) => ((a.where[0] ?? '') < (b.where[0] ?? '') ? -1 : (a.where[0] ?? '') > (b.where[0] ?? '') ? 1 : 0));
  const per = Number(size);
  const map: Record<string, string> = {};
  for (let i = 0; i * per < missing.length; i++) {
    const part: Record<string, Partial<Item>> = {};
    missing.slice(i * per, (i + 1) * per).forEach((m, j) => {
      const id = String(i * per + j + 1);
      map[id] = m.key;
      part[id] = { text: m.text, ...(m.one === undefined ? {} : { one: m.one }), ...(m.note === undefined ? {} : { note: m.note }), where: m.where };
    });
    writeFileSync(path.join(folder, `${String(i + 1).padStart(2, '0')}.json`), JSON.stringify(part, null, 1));
  }
  writeFileSync(path.join(folder, 'keys.json'), JSON.stringify(map));
  console.log(`${String(missing.length)} texts in ${String(Math.ceil(missing.length / per))} files; plural forms: ${pluralForms(language).join(', ')}`);
} else if (mode === 'in') {
  if (!existsSync(path.join(folder, 'keys.json'))) throw new Error('no keys.json in the folder');
  const map = JSON.parse(readFileSync(path.join(folder, 'keys.json'), 'utf8')) as Record<string, string>;
  const byKey = new Map(all.map((i) => [i.key, i]));
  const catalog = readCatalog(language);
  let taken = 0;
  let refused = 0;
  for (const name of readdirSync(folder).filter((f) => f.endsWith('.done.json')).sort()) {
    const answers = JSON.parse(readFileSync(path.join(folder, name), 'utf8')) as Record<string, Entry>;
    for (const [id, entry] of Object.entries(answers)) {
      const item = byKey.get(map[id] ?? '');
      const why = item === undefined ? 'no such number, or the text changed' : wrong(language, item.text, item.one, entry);
      if (item === undefined || why !== null) {
        refused++;
        console.error(`${name} ${id}: ${why ?? ''}`);
        continue;
      }
      catalog[item.key] = entry;
      taken++;
    }
  }
  writeCatalog(language, catalog);
  console.log(`${String(taken)} taken, ${String(refused)} refused, ${String(check(language, all).missing.length)} still missing`);
} else if (mode === 'prune') {
  const catalog = readCatalog(language);
  const keys = new Set(all.map((i) => i.key));
  writeCatalog(language, Object.fromEntries(Object.entries(catalog).filter(([k]) => keys.has(k))));
} else throw new Error('out, in or prune');

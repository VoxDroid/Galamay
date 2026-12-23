/**
 * Checks every language file against the texts in the code.
 *
 *   node scripts/check.ts             wrong and unused entries fail
 *   node scripts/check.ts --complete  missing ones fail too (before a release)
 */
import { check, items, TRANSLATED } from './catalogs.ts';
import { leftovers } from './leftovers.ts';

const complete = process.argv.includes('--complete');
const { items: all, problems } = items();
const left = leftovers();
let failed = problems.length > 0 || left.length > 0;
for (const p of problems) console.error(p);
for (const l of left) console.error(`not translated: ${l}`);
console.log(`${String(all.length)} texts`);
for (const language of TRANSLATED) {
  const r = check(language, all);
  console.log(`${language.padEnd(6)} ${String(all.length - r.missing.length).padStart(5)} translated, ${String(r.missing.length)} missing, ${String(r.wrong.length)} wrong, ${String(r.unused.length)} unused`);
  for (const w of r.wrong) console.error(`  ${language}: ${JSON.stringify(w.key.slice(0, 80))} ${w.why}`);
  for (const u of r.unused) console.error(`  ${language}: unused ${JSON.stringify(u.slice(0, 80))}`);
  if (r.wrong.length > 0 || r.unused.length > 0 || (complete && r.missing.length > 0)) failed = true;
}
process.exitCode = failed ? 1 : 0;

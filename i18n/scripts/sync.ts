/**
 * Puts the language files into an app's `src/generated/i18n`: the lookup, the
 * `<Tr>` component, the list of languages, and for each language only the
 * texts that app uses.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { LANGUAGES } from '../src/languages.ts';
import { readCatalog, items } from './catalogs.ts';
import { I18N, REPO, type App } from './collect.ts';

/** Returns the files it wrote or left as they were. `localesDir`: where the languages go, when not beside the rest. */
export function syncLanguages(app: App, localesDir?: string): string[] {
  const out = path.join(REPO, 'apps', app, 'src', 'generated', 'i18n');
  const kept: string[] = [];
  const put = (name: string, data: string, dir = out): void => {
    const file = path.join(dir, name);
    kept.push(path.resolve(file));
    if (existsSync(file) && readFileSync(file, 'utf8') === data) return;
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, data);
  };
  for (const f of ['tr.ts', 'Tr.svelte', 'languages.ts', 'load.ts']) put(f, readFileSync(path.join(I18N, 'src', f), 'utf8'));
  const { items: all, problems } = items();
  if (problems.length > 0) throw new Error(`texts that cannot be translated:\n${problems.join('\n')}`);
  const mine = new Set(all.filter((i) => i.apps.includes(app)).map((i) => i.key));
  for (const { code } of LANGUAGES) {
    if (code === 'en') continue;
    put(`${code}.json`, JSON.stringify(Object.fromEntries(Object.entries(readCatalog(code)).filter(([k]) => mine.has(k)))), localesDir ?? path.join(out, 'locales'));
  }
  // What is written in English first and known again by its fixed words (`say`).
  // A sentence for one thing stands before the text it belongs to.
  const patterns = all.filter((i) => i.marked && i.apps.includes(app)).flatMap((i) => [...(i.one === undefined ? [] : [[i.one, i.key]]), ...(/\{\w+\}/.test(i.key) ? [i.key] : [])]);
  put('engine.json', JSON.stringify(patterns));
  if (app === 'extension') put('content.json', JSON.stringify(all.filter((i) => i.content).map((i) => i.key)));
  return kept;
}

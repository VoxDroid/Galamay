/** Reading and writing the language files, and the list of what each must hold. */
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { LANGUAGES } from '../src/languages.ts';
import type { Entry } from '../src/tr.ts';
import { APPS, collect, engineSentences, I18N, type App } from './collect.ts';
import { wrong } from './rules.ts';

/** One text to translate. */
export interface Item {
  key: string;
  /** What is translated: the key without its context. */
  text: string;
  one?: string;
  note?: string;
  apps: readonly App[];
  where: readonly string[];
  content: boolean;
  /** Written in English first and translated where it is shown. */
  marked: boolean;
}

export const TRANSLATED = LANGUAGES.map((l) => l.code).filter((c) => c !== 'en');

export function items(): { items: Item[]; problems: string[] } {
  const { sources, problems } = collect();
  const notes = JSON.parse(readFileSync(path.join(I18N, 'notes.json'), 'utf8')) as Record<string, string>;
  const list: Item[] = sources.map((s) => ({
    key: s.key,
    text: s.context === undefined ? s.key : s.key.slice(s.context.length + 1),
    ...(s.one === undefined ? {} : { one: s.one }),
    ...(s.context !== undefined ? { note: `here it is: ${s.context}` } : Object.hasOwn(notes, s.key) ? { note: notes[s.key] ?? '' } : {}),
    apps: s.apps,
    where: s.where,
    content: s.content,
    marked: s.marked,
  }));
  const has = new Map(list.map((i) => [i.key, i]));
  for (const e of engineSentences()) {
    if (e.english === true) continue;
    const was = has.get(e.key);
    if (was !== undefined) {
      if (was.one !== e.one) problems.push(`engine.json: ${JSON.stringify(e.key)} is also in an app, with another singular`);
      was.apps = APPS;
      was.marked = true;
      was.content ||= e.chip === true;
      continue;
    }
    const item: Item = { key: e.key, text: e.key, ...(e.one === undefined ? {} : { one: e.one }), ...(e.note === undefined ? {} : { note: e.note }), apps: APPS, where: ['engine'], content: e.chip === true, marked: true };
    has.set(e.key, item);
    list.push(item);
  }
  for (const k of Object.keys(notes)) if (!has.has(k)) problems.push(`notes.json: nothing says ${JSON.stringify(k)} any more`);
  return { items: list, problems };
}

export const fileOf = (language: string): string => path.join(I18N, 'locales', `${language}.json`);

export function readCatalog(language: string): Record<string, Entry> {
  return existsSync(fileOf(language)) ? (JSON.parse(readFileSync(fileOf(language), 'utf8')) as Record<string, Entry>) : {};
}

export function writeCatalog(language: string, catalog: Record<string, Entry>): void {
  const sorted = Object.fromEntries(Object.entries(catalog).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
  writeFileSync(fileOf(language), `${JSON.stringify(sorted, null, 1)}\n`);
}

export interface Report {
  language: string;
  missing: Item[];
  /** Texts no source uses any more. */
  unused: string[];
  wrong: Array<{ key: string; why: string }>;
}

export function check(language: string, all: readonly Item[]): Report {
  const catalog = readCatalog(language);
  const keys = new Set(all.map((i) => i.key));
  const bad: Report['wrong'] = [];
  const missing: Item[] = [];
  for (const i of all) {
    const entry = Object.hasOwn(catalog, i.key) ? catalog[i.key] : undefined;
    if (entry === undefined) {
      missing.push(i);
      continue;
    }
    const why = wrong(language, i.text, i.one, entry);
    if (why !== null) bad.push({ key: i.key, why });
  }
  return { language, missing, unused: Object.keys(catalog).filter((k) => !keys.has(k)), wrong: bad };
}

/**
 * The language of the extension's own pages and of the chip on a chat page.
 * It follows the app's window: the app names its language after every
 * connection, and the worker keeps it. Before the first one it is the
 * browser's. The AI always reads English.
 */
import content from '../generated/i18n/content.json' with { type: 'json' };
import { bestLanguage, isLanguage } from '../generated/i18n/languages.ts';
import { loadLanguage } from '../generated/i18n/load.ts';
import type { Catalog } from '../generated/i18n/tr.ts';

/** In `chrome.storage.local`: the language the app last named. */
export const LANGUAGE_KEY = 'language';

/** The language's texts, from the extension's own files. */
async function read(code: string): Promise<Catalog> {
  const got = await fetch(chrome.runtime.getURL(`locales/${code}.json`));
  return (await got.json()) as Catalog;
}

/** The language to show: the app's, else the browser's, else English. */
export async function wantedLanguage(): Promise<string> {
  let kept: unknown;
  try {
    kept = (await chrome.storage.local.get(LANGUAGE_KEY))[LANGUAGE_KEY];
  } catch {
    // Storage that cannot be read says nothing.
  }
  return typeof kept === 'string' && isLanguage(kept) ? kept : (bestLanguage(navigator.languages) ?? 'en');
}

let beforeReload: () => Promise<void> = () => Promise.resolve();

/** What a page has to finish, or keep, before it loads again in another language. */
export function onLanguageReload(before: () => Promise<void>): void {
  beforeReload = before;
}

/** For a page, before it draws anything. It loads again when the app changes the language. */
export async function startPageLanguage(): Promise<void> {
  const now = await loadLanguage(await wantedLanguage(), read);
  chrome.storage.onChanged.addListener((changes, area) => {
    if (area !== 'local' || !(LANGUAGE_KEY in changes)) return;
    void wantedLanguage().then(async (l) => {
      if (l === now) return;
      await beforeReload().catch(() => undefined);
      location.reload();
    });
  });
}

/** The texts a chat page's chip needs, for the content script, which reads no files of the extension. */
export async function contentTexts(code: string): Promise<Catalog> {
  if (code === 'en') return {};
  try {
    const all = await read(code);
    return Object.fromEntries((content).flatMap((k) => (Object.hasOwn(all, k) ? [[k, all[k] ?? k]] : [])));
  } catch {
    return {};
  }
}

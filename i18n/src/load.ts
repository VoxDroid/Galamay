/** Loads one language's texts and sets it. Each language is a file of its own, read only when it is used. */
import engine from './engine.json' with { type: 'json' };
import { isLanguage } from './languages.ts';
import { setLanguage, type Catalog } from './tr.ts';

/** Sets the language with the texts `read` gives; one that cannot be read leaves English. Returns the language set. */
export async function loadLanguage(code: string, read: (code: string) => Promise<Catalog>): Promise<string> {
  let texts: Catalog | null = null;
  if (code !== 'en' && isLanguage(code)) {
    try {
      texts = await read(code);
    } catch {
      // The file is part of Galamay; without it the texts are in English.
    }
  }
  const now = texts === null ? 'en' : code;
  setLanguage(now, texts ?? {}, texts === null ? [] : engine);
  if (typeof document !== 'undefined') document.documentElement.lang = now;
  return now;
}

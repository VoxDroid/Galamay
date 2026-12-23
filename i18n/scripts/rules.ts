/** What a translation must keep, whatever the language. */
import { pluralForms, type Entry } from '../src/tr.ts';

const names = (s: string): string => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? '').sort().join(' ');
const tags = (s: string): string => [...s.matchAll(/<\/?\w+>/g)].map((m) => m[0]).sort().join(' ');
/** Pictures, and characters that draw nothing or turn the text around. */
const PICTURES = /\p{Extended_Pictographic}|[\u200b\u200e\u200f\u202a-\u202e\u2060-\u2069\ufeff]/u;

/** What is wrong with one translation of `english` (without its context), or null. `one` is the singular of a text that depends on a number. */
export function wrong(language: string, english: string, one: string | undefined, entry: Entry): string | null {
  const texts = typeof entry === 'string' ? [entry] : entry;
  if (one === undefined && typeof entry !== 'string') return 'has plural forms, and the English has none';
  if (one !== undefined) {
    const forms = pluralForms(language);
    if (typeof entry === 'string' || entry.length !== forms.length) return `needs ${String(forms.length)} plural forms (${forms.join(', ')})`;
  }
  for (const text of texts) {
    if (text.trim() === '' || text.trim() !== text) return 'is empty or has white space at its ends';
    // A form for one thing may leave the number out ("one file").
    const loose = (s: string): string => (one === undefined ? names(s) : names(s.replaceAll('{n}', '')));
    if (loose(text) !== loose(english)) return `must keep the places ${names(english) || '(none)'}`;
    if (tags(text) !== tags(english)) return `must keep the marks ${tags(english) || '(none)'}`;
    if (PICTURES.test(text)) return 'holds a picture or a hidden character';
    if (english.includes('Galamay') !== text.includes('Galamay')) return 'must name Galamay where the English does, and only there';
    if ((english.match(/\n\n/g) ?? []).length !== (text.match(/\n\n/g) ?? []).length) return 'must keep the paragraphs';
  }
  return null;
}

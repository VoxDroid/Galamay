/**
 * The words of the window and the side panel in the user's language.
 *
 * The English text stands in the code and is the key: `tr('Open the app')`.
 * A text without a translation is shown in English. What the AI reads is
 * never translated, and neither are paths, commands, names or anything that
 * comes from a page or a file: they go in as values (`{name}`) and stay as
 * they are.
 *
 * The language is set once, before the rest of the page's code is loaded, so
 * constants may hold translated text. Changing it loads the page again.
 */

export type Vars = Readonly<Record<string, string | number>>;
/** One text, or its plural forms in the order of `pluralForms`. */
export type Entry = string | readonly string[];
export type Catalog = Readonly<Record<string, Entry>>;

/** The order plural forms are written in; a language has those that `Intl.PluralRules` gives it. */
const FORMS = ['zero', 'one', 'two', 'few', 'many', 'other'] as const;

let lang = 'en';
let catalog: Catalog = {};
/** A sentence to know again: its key, or the sentence for one thing with the key it belongs to. */
export type EnginePattern = string | readonly string[];
let patterns: readonly EnginePattern[] = [];
let rules = new Intl.PluralRules('en');
let forms: readonly string[] = pluralForms('en');
let compiled: Map<string, Pattern[]> | null = null;
const said = new Map<string, string>();

/** The plural forms of a language, in the order its entries list them. */
export function pluralForms(language: string): readonly string[] {
  const has = new Set<string>(new Intl.PluralRules(language).resolvedOptions().pluralCategories);
  return FORMS.filter((f) => has.has(f));
}

/** Sets the language, its texts and the engine's sentences (see `say`). */
export function setLanguage(language: string, texts: Catalog, engine: readonly EnginePattern[] = []): void {
  lang = language;
  catalog = texts;
  patterns = engine;
  rules = new Intl.PluralRules(language);
  forms = pluralForms(language);
  compiled = null;
  said.clear();
}

declare const keyed: unique symbol;
/** An English text that is translated later, where it is shown: made by `trMark`, shown by `trKey`. */
export type Key = string & { readonly [keyed]: true };

/** Marks a text for translation without translating it: for one written where the language is not set (a worker, a table read at the start). */
export function trMark(english: string): Key {
  return english as Key;
}

/** The English of a text made by `trMark`, with its values: for a message that is translated where it is shown, by `say`. */
export function en(k: Key, vars?: Vars): string {
  return k.replace(/\{(\w+)\}/g, (whole, name: string) => (vars !== undefined && Object.hasOwn(vars, name) ? String(vars[name]) : whole));
}

/** A text made by `trMark`, in the user's language. */
export function trKey(k: Key, vars?: Vars): string {
  const entry = own(k);
  return fill(typeof entry === 'string' ? entry : k, vars);
}

/** The language set, as a BCP 47 tag. */
export function language(): string {
  return lang;
}

/** A number as the language writes it. */
export function num(n: number, options?: Intl.NumberFormatOptions): string {
  return n.toLocaleString(lang, options);
}

const own = (key: string): Entry | undefined => (Object.hasOwn(catalog, key) ? catalog[key] : undefined);

/** Puts the values in, in one pass: a value that holds `{x}` itself stays as it is. */
function fill(text: string, vars: Vars | undefined): string {
  if (vars === undefined) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => {
    if (!Object.hasOwn(vars, name)) return whole;
    const v = vars[name];
    return typeof v === 'number' ? num(v) : (v ?? whole);
  });
}

/** `english` in the user's language, with its values. A number is written the language's way. */
export function tr(english: string, vars?: Vars): string {
  const entry = own(english);
  return fill(typeof entry === 'string' ? entry : english, vars);
}

/** The same for a short text that means different things in different places: `trc('a verb', 'Open')`. */
export function trc(context: string, english: string, vars?: Vars): string {
  const entry = own(`${context}|${english}`);
  return fill(typeof entry === 'string' ? entry : english, vars);
}

/** A text that depends on a number, `{n}` in it: `trn(3, '{n} file', '{n} files')`. The plural is the key. */
export function trn(n: number, one: string, other: string, vars?: Vars): string {
  const all: Vars = { n, ...vars };
  const entry = own(other);
  if (Array.isArray(entry)) {
    const form = (entry as readonly string[])[forms.indexOf(rules.select(n))];
    if (form !== undefined) return fill(form, all);
  }
  return fill(n === 1 ? one : other, all);
}

/** A piece of a sentence: plain text, or a place (`{path}`, `<b>words</b>`) that something is drawn in. */
export interface Part {
  slot: string | null;
  text: string;
}

/** Splits a translated sentence at the places named in `slots`; everything else is text. */
export function trParts(english: string, slots: readonly string[], vars?: Vars, n?: { count: number; one: string }): Part[] {
  const entry = own(english);
  const whole =
    n === undefined
      ? typeof entry === 'string'
        ? entry
        : english
      : ((Array.isArray(entry) ? (entry as readonly string[])[forms.indexOf(rules.select(n.count))] : undefined) ?? (n.count === 1 ? n.one : english));
  const values: Vars | undefined = n === undefined ? vars : { n: n.count, ...vars };
  const out: Part[] = [];
  let from = 0;
  for (const m of whole.matchAll(/\{(\w+)\}|<(\w+)>(.*?)<\/\2>/gs)) {
    const slot = m[1] ?? m[2] ?? '';
    if (!slots.includes(slot)) continue;
    if (m.index > from) out.push({ slot: null, text: fill(whole.slice(from, m.index), values) });
    out.push({ slot, text: fill(m[3] ?? '', values) });
    from = m.index + m[0].length;
  }
  if (from < whole.length) out.push({ slot: null, text: fill(whole.slice(from), values) });
  return out;
}

interface Pattern {
  key: string;
  /** Each value as short as it can be, and as long as it can be: where the two differ, it is not certain what is a value. */
  short: RegExp;
  long: RegExp;
  names: string[];
  head: string;
  /** A sentence with another one in it, known by how it starts: looked at before all others. */
  wraps: boolean;
  weight: number;
}

const escape = (s: string): string => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** The first letters of a pattern, to look only at those that can fit. */
const HEAD = 4;

const isInner = (name: string | undefined): boolean => name?.startsWith('inner') === true;

function compile(of: EnginePattern): Pattern {
  const [text, key] = typeof of === 'string' ? [of, of] : [of[0] ?? '', of[1] ?? ''];
  const names: string[] = [];
  let short = '^';
  let long = '^';
  let from = 0;
  let head = '';
  let weight = 0;
  const fixed = (part: string): void => {
    if (names.length === 0) head = part;
    weight += part.length;
    short += escape(part);
    long += escape(part);
  };
  for (const m of text.matchAll(/\{(\w+)\}/g)) {
    fixed(text.slice(from, m.index));
    const name = m[1] ?? '';
    names.push(name);
    short += name === 'n' ? '([0-9][0-9,]*)' : '(.+?)';
    long += name === 'n' ? '([0-9][0-9,]*)' : '(.+)';
    from = m.index + m[0].length;
  }
  fixed(text.slice(from));
  return { key, short: new RegExp(`${short}$`, 's'), long: new RegExp(`${long}$`, 's'), names, head, wraps: head.length >= HEAD && names.length === 1 && isInner(names[0]), weight };
}


function candidates(text: string): Pattern[] {
  if (compiled === null) {
    compiled = new Map();
    for (const key of patterns) {
      const p = compile(key);
      const head = p.head.slice(0, HEAD);
      const bucket = head.length < HEAD ? '' : head;
      const list = compiled.get(bucket) ?? [];
      list.push(p);
      compiled.set(bucket, list);
    }
  }
  return [...(compiled.get(text.slice(0, HEAD)) ?? []), ...(compiled.get('') ?? [])].sort((a, b) => Number(b.wraps) - Number(a.wraps) || b.weight - a.weight);
}

/**
 * A sentence the engine wrote in English, in the user's language. The engine
 * fills its sentences before they get here, so they are known again by their
 * fixed words; the values stay exactly as they are. Where it is not certain
 * which words are the engine's and which are a value (a file may be called
 * anything), the English sentence stays. `{inner}` is a sentence of the
 * engine itself and is translated the same way.
 */
export function say(english: string, depth = 0): string {
  if (lang === 'en' || english === '') return english;
  const known = said.get(english);
  if (known !== undefined) return known;
  const text = sayNow(english, depth);
  if (said.size > 1000) said.clear();
  said.set(english, text);
  return text;
}

function sayNow(english: string, depth: number, again = false): string {
  const whole = own(english);
  if (typeof whole === 'string') return whole;
  for (const p of candidates(english)) {
    const entry = own(p.key);
    if (entry === undefined) continue;
    const m = p.short.exec(english);
    const other = p.long.exec(english);
    if (m === null || other === null) continue;
    if (m.some((v, i) => v !== other[i])) return english;
    const vars: Record<string, string> = {};
    let known = true;
    p.names.forEach((name, i) => {
      const value = m[i + 1] ?? '';
      vars[name] = isInner(name) && depth < 3 ? say(value, depth + 1) : value;
      if (isInner(name) && vars[name] === value) known = false;
    });
    // "Nothing was run: ..." with a rest nobody knows may be a sentence of its own; if not, this one comes again below.
    if (p.wraps && !known && !again) continue;
    if (typeof entry === 'string') return fill(entry, vars);
    const n = Number((vars['n'] ?? '').replaceAll(',', ''));
    const form = Number.isFinite(n) ? (entry as readonly string[])[forms.indexOf(rules.select(n))] : undefined;
    return form === undefined ? english : fill(form, { ...vars, n });
  }
  return again ? english : sayNow(english, depth, true);
}

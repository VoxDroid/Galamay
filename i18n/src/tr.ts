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
    const slot = m[1] ?? (m[2] as string);
    if (!slots.includes(slot)) continue;
    if (m.index > from) out.push({ slot: null, text: fill(whole.slice(from, m.index), values) });
    out.push({ slot, text: fill(m[3] ?? '', values) });
    from = m.index + m[0].length;
  }
  if (from < whole.length) out.push({ slot: null, text: fill(whole.slice(from), values) });
  return out;
}

/** Fixed words with the counts between them: `texts[0]`, a count, `texts[1]` ... */
interface Anchor {
  texts: string[];
  counts: string[];
}

interface Pattern {
  key: string;
  /** The fixed words, in order; between two of them stands one value of any words. The first starts the sentence, the last ends it. */
  anchors: Anchor[];
  /** The names of the values between the anchors. */
  names: string[];
  head: string;
  /** A sentence with another one in it, known by how it starts: looked at before all others. */
  wraps: boolean;
  /** Words added to the end of another sentence: "{inner} Nothing was changed." */
  adds: boolean;
  /** The engine's messages end with a period, its requests ("Read {path}") do not. */
  message: boolean;
  weight: number;
  /** The pattern with a sign in each place that no other pattern has in its fixed words. */
  sample: string;
}

/** What a pattern found in a sentence; `sure` is false where the values could be cut in more than one way. */
interface Hit {
  pattern: Pattern;
  vars: Record<string, string>;
  sure: boolean;
}

/** The first letters of a pattern, to look only at those that can fit. */
const HEAD = 4;
/** Longer texts are no sentence of the engine; one that is stays English. */
const MAX_SENTENCE = 4000;
/** How many sentences within a sentence are looked at. */
const MAX_INNER = 24;

const isInner = (name: string | undefined): boolean => name?.startsWith('inner') === true;

function compile(of: EnginePattern): Pattern {
  const [text, key] = typeof of === 'string' ? [of, of] : (of as readonly [string, string]);
  const names: string[] = [];
  let anchor: Anchor = { texts: [], counts: [] };
  const anchors = [anchor];
  let from = 0;
  for (const m of text.matchAll(/\{(\w+)\}/g)) {
    const name = m[1] as string;
    anchor.texts.push(text.slice(from, m.index));
    if (name === 'n') anchor.counts.push(name);
    else {
      names.push(name);
      anchor = { texts: [], counts: [] };
      anchors.push(anchor);
    }
    from = m.index + m[0].length;
  }
  anchor.texts.push(text.slice(from));
  const start = anchors[0] as Anchor;
  const head = start.texts[0] as string;
  const weight = text.replace(/\{\w+\}/g, '').length;
  const sample = text.replace(/\{(\w+)\}/g, (_, name: string) => (name === 'n' ? '7' : '\uE000'));
  return { key, anchors, names, head, wraps: head.length >= HEAD && names.length === 1 && isInner(names[0]) && start.counts.length === 0, adds: head === '' && isInner(names[0]), message: text.endsWith('.'), weight, sample };
}

const COUNT = /[0-9]+(?:,[0-9]{3})*/y;

/** Where the anchor ends when it stands at `at`, or -1; the counts in it go into `counts`. */
function endOf(a: Anchor, text: string, at: number, counts?: string[]): number {
  let to = at;
  for (let i = 0; i < a.texts.length; i += 1) {
    const part = a.texts[i] as string;
    if (!text.startsWith(part, to)) return -1;
    to += part.length;
    if (i < a.counts.length) {
      COUNT.lastIndex = to;
      const m = COUNT.exec(text);
      if (m === null) return -1;
      counts?.push(m[0]);
      to += m[0].length;
    }
  }
  return to;
}

/**
 * Finds a pattern's values without trying every way to cut the sentence (its
 * words may come from a command or a page, and be long): each anchor as far
 * left as it can stand, then as far right. Where the two differ, a value holds
 * words of the pattern, and it is not certain where it ends.
 */
function find(p: Pattern, text: string): Hit | null {
  const last = p.anchors.length - 1;
  const end = p.anchors[last] as Anchor;
  const firstEnd = endOf(p.anchors[0] as Anchor, text, 0);
  if (firstEnd < 0) return null;
  const vars: Record<string, string> = {};
  const starts = [0];
  if (last === 0) {
    if (firstEnd !== text.length) return null;
  } else {
    // The last one ends the sentence.
    const lead = end.texts[0] as string;
    let at = end.counts.length === 0 ? text.length - lead.length : text.lastIndexOf(lead);
    while (at > firstEnd && endOf(end, text, at) !== text.length) at = end.counts.length === 0 ? -1 : text.lastIndexOf(lead, at - 1);
    if (at <= firstEnd) return null;
    let from = firstEnd;
    for (let i = 1; i < last; i += 1) {
      const a = p.anchors[i] as Anchor;
      const words = a.texts[0] as string;
      let s = text.indexOf(words, from + 1);
      while (s >= 0 && s < at && endOf(a, text, s) < 0) s = text.indexOf(words, s + 1);
      if (s < 0 || s >= at) return null;
      starts.push(s);
      from = endOf(a, text, s);
    }
    if (from >= at) return null;
    starts.push(at);
  }
  let sure = true;
  let limit = starts[last] as number;
  for (let i = last - 1; i > 0 && sure; i -= 1) {
    const a = p.anchors[i] as Anchor;
    const words = a.texts[0] as string;
    let s = text.lastIndexOf(words, limit - 1);
    for (let to = endOf(a, text, s); s > 0 && (to < 0 || to >= limit); to = endOf(a, text, s)) s = text.lastIndexOf(words, s - 1);
    if (s !== starts[i]) sure = false;
    limit = s;
  }
  let from = 0;
  for (let i = 0; i <= last; i += 1) {
    const a = p.anchors[i] as Anchor;
    const at = starts[i] as number;
    if (i > 0) {
      const name = p.names[i - 1] as string;
      const value = text.slice(from, at);
      // A value named twice is the same both times. Where the text can be cut in another way too, it may still be
      // this sentence: then nobody is sure, and the text stays English.
      if (sure && vars[name] !== undefined && vars[name] !== value) return null;
      vars[name] = value;
    }
    const counts: string[] = [];
    from = endOf(a, text, at, counts);
    if (counts[0] !== undefined) vars['n'] = counts[0];
  }
  return { pattern: p, vars, sure };
}

function hits(text: string): Hit[] {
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
  return [...(compiled.get(text.slice(0, HEAD)) ?? []), ...(compiled.get('') ?? [])]
    .flatMap((p) => find(p, text) ?? [])
    .sort((a, b) => b.pattern.weight - a.pattern.weight);
}

/** Sentences within the current sentence that may still be looked at. */
let left = 0;

/**
 * A sentence the engine wrote in English, in the user's language. The engine
 * fills its sentences before they get here, so they are known again by their
 * fixed words; the values stay exactly as they are. Where it is not certain
 * which sentence it is, or which words are the engine's and which are a value
 * (a file may be called anything), the English sentence stays. `{inner}` is a
 * sentence of the engine itself and is translated the same way.
 */
export function say(english: string): string {
  if (lang === 'en' || english === '') return english;
  const known = said.get(english);
  if (known !== undefined) return known;
  left = MAX_INNER;
  const text = sayNow(english, 0);
  if (said.size > 1000) said.clear();
  said.set(english, text);
  return text;
}

/** The first line in the user's language, the rest as it is: for a text whose other lines are what a command wrote. */
export function sayFirstLine(english: string): string {
  const at = english.indexOf('\n');
  return at < 0 ? say(english) : say(english.slice(0, at)) + english.slice(at);
}

function sayNow(english: string, depth: number): string {
  const whole = own(english);
  if (typeof whole === 'string') return whole;
  if (english.length > MAX_SENTENCE || left <= 0) return english;
  left -= 1;
  const all = hits(english);
  // "Nothing was run: ..." with a sentence of the engine after it.
  for (const h of all) {
    if (!h.pattern.wraps) continue;
    const text = put(h, depth, true);
    if (text !== null) return text;
  }
  // Words added to a sentence that is known without them, whose last value took them in. A request (its last value may be a name) never gets a message added.
  for (const h of all) {
    const { adds, message, names, sample } = h.pattern;
    if (!adds || !h.sure) continue;
    const first = h.vars[names[0] as string] as string;
    const fits = (o: Hit): boolean => o === h || find(o.pattern, sample) !== null || (o.pattern.message === message && find(o.pattern, first) !== null);
    if (!all.every(fits)) continue;
    const text = put(h, depth, true);
    if (text !== null) return text;
  }
  const best = all[0];
  if (best === undefined || !best.sure) return english;
  // Another pattern that fits may only be a wider form of this one ("{path} is {inner}" of "{path} is empty"). If not, a value holds the words of a sentence.
  if (all.some((h) => h !== best && find(h.pattern, best.pattern.sample) === null)) return english;
  return put(best, depth, false) ?? english;
}

/** The translation with its values; null where there is none, or where `known` asks for an inner sentence that is known and it is not. */
function put(h: Hit, depth: number, known: boolean): string | null {
  const entry = own(h.pattern.key);
  if (entry === undefined) return null;
  const vars: Record<string, string> = { ...h.vars };
  for (const name of h.pattern.names) {
    if (!isInner(name) || depth >= 3) continue;
    const value = h.vars[name] as string;
    vars[name] = sayNow(value, depth + 1);
    if (known && vars[name] === value) return null;
  }
  if (typeof entry === 'string') return fill(entry, vars);
  const n = Number((vars['n'] ?? '').replaceAll(',', ''));
  const form = vars['n'] !== undefined && Number.isFinite(n) ? entry[forms.indexOf(rules.select(n))] : undefined;
  return form === undefined ? null : fill(form, { ...vars, n });
}

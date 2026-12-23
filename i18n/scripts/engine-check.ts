/**
 * Proves that each sentence of `engine.json` still belongs to the Rust source:
 * every fixed part between its places that is longer than five characters must
 * stand in the string literals of the engine, the node, the protocol or the
 * desktop app. Run it with `node scripts/engine-check.ts`.
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { engineSentences, REPO, type EngineSentence } from './collect.ts';

const ROOTS = ['crates/galamay-engine/src', 'crates/galamay-node/src', 'crates/galamay-protocol/src', 'apps/desktop/src-tauri/src'];

/** A part this short says nothing about where a sentence comes from. */
const SHORT = 5;
/** How many pieces of the source a part put together at run time may have. */
const PIECES = 5;

interface Token {
  /** The value of a string literal, or null for anything else. */
  str: string | null;
  text: string;
}

const ESCAPES: Readonly<Record<string, string>> = { n: '\n', t: '\t', r: '\r', '0': '\0', '"': '"', "'": "'", '\\': '\\' };

/** A string literal from its opening quote: its value and where it ends. */
function quoted(source: string, open: number): [string, number] {
  let value = '';
  let i = open + 1;
  while (i < source.length && source[i] !== '"') {
    if (source[i] !== '\\') {
      value += source[i++];
      continue;
    }
    const e = source[i + 1] ?? '';
    if (e === '\n') {
      // A backslash at the end of a line joins it to the next one.
      i += 2;
      while (/[ \t\n\r]/.test(source[i] ?? '')) i++;
    } else if (e === 'x') {
      value += String.fromCharCode(parseInt(source.slice(i + 2, i + 4), 16));
      i += 4;
    } else if (e === 'u') {
      const end = source.indexOf('}', i);
      value += String.fromCodePoint(parseInt(source.slice(i + 3, end).replaceAll('_', ''), 16));
      i = end + 1;
    } else {
      value += ESCAPES[e] ?? `\\${e}`;
      i += 2;
    }
  }
  return [value, i + 1];
}

/** The tokens of a Rust file that matter here: comments and character literals are left out. */
function tokens(source: string): Token[] {
  const out: Token[] = [];
  const at = (re: RegExp, from: number): RegExpExecArray | null => {
    re.lastIndex = from;
    return re.exec(source);
  };
  let i = 0;
  while (i < source.length) {
    const c = source[i] ?? '';
    let m: RegExpExecArray | null;
    if (/\s/.test(c)) {
      i++;
    } else if (source.startsWith('//', i)) {
      const end = source.indexOf('\n', i);
      i = end < 0 ? source.length : end;
    } else if (source.startsWith('/*', i)) {
      let depth = 1;
      i += 2;
      while (i < source.length && depth > 0) {
        if (source.startsWith('/*', i)) [depth, i] = [depth + 1, i + 2];
        else if (source.startsWith('*/', i)) [depth, i] = [depth - 1, i + 2];
        else i++;
      }
    } else if ((m = at(/[bc]?r(#*)"/y, i))) {
      const close = `"${m[1] ?? ''}`;
      const from = i + m[0].length;
      const end = source.indexOf(close, from);
      out.push({ str: source.slice(from, end), text: '"' });
      i = end + close.length;
    } else if ((m = at(/[bc]?"/y, i))) {
      const [value, end] = quoted(source, i + m[0].length - 1);
      out.push({ str: value, text: '"' });
      i = end;
    } else if ((m = at(/b?'(\\x..|\\u\{[0-9a-fA-F_]+\}|\\.|[^\\'\n])'/y, i))) {
      i += m[0].length;
    } else if ((m = at(/\w+/y, i))) {
      out.push({ str: null, text: m[0] });
      i += m[0].length;
    } else {
      out.push({ str: null, text: c });
      i++;
    }
  }
  return out;
}

/** The place after the bracket that closes the one opened at `open`. */
function after(list: readonly Token[], open: number): number {
  let depth = 0;
  for (let i = open; i < list.length; i++) {
    const t = list[i]?.text ?? '';
    if (t === '(' || t === '[' || t === '{') depth++;
    else if (t === ')' || t === ']' || t === '}') {
      if (--depth === 0) return i + 1;
    }
  }
  return list.length;
}

/** Where the item behind a `#[cfg(test)]` at `i` ends; `i` itself when there is none. */
function testEnd(list: readonly Token[], i: number): number {
  if (list[i]?.text !== '#' || list[i + 1]?.text !== '[' || list[i + 2]?.text !== 'cfg') return i;
  const end = after(list, i + 1);
  const condition = list.slice(i + 3, end - 1).map((t) => t.text).join('');
  if (!/^\((all\()?test\b/.test(condition)) return i;
  let j = end;
  while (list[j]?.text === '#') j = after(list, j + 1);
  if (list[j]?.text === 'pub') j++;
  if (list[j]?.text === '(') j = after(list, j);
  // Only whole items: a test-only field or statement holds no sentence.
  if (!/^(mod|fn|async|impl)$/.test(list[j]?.text ?? '')) return i;
  for (; j < list.length; j++) {
    const t = list[j]?.text;
    if (t === ';') return j + 1;
    if (t === '{') return after(list, j);
    if (t === '(' || t === '[') j = after(list, j) - 1;
  }
  return list.length;
}

/** The string literals of one file, without those of its tests; `concat!` is joined. */
export function literalsOf(source: string): string[] {
  const list = tokens(source.replaceAll('\r\n', '\n'));
  const out: string[] = [];
  for (let i = 0; i < list.length; i++) {
    const skip = testEnd(list, i);
    if (skip > i) {
      i = skip - 1;
      continue;
    }
    const t = list[i];
    if (t?.text === 'concat' && list[i + 1]?.text === '!') {
      const end = after(list, i + 2);
      out.push(list.slice(i + 2, end).map((x) => x.str ?? '').join(''));
    }
    if (t?.str != null) out.push(t.str);
  }
  return out;
}

function rustFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === 'tests' ? [] : rustFiles(full);
    return e.name.endsWith('.rs') && !/(^|_)tests\.rs$/.test(e.name) ? [full] : [];
  });
}

export function rustLiterals(repo: string = REPO): string[] {
  return ROOTS.flatMap((root) => rustFiles(path.join(repo, root))).flatMap((file) => literalsOf(readFileSync(file, 'utf8')));
}

const lowerFirst = (s: string): string => s.charAt(0).toLowerCase() + s.slice(1);

/** Whether a part is made of whole pieces of the source, put together as `format!` does. */
function pieced(part: string, pieces: ReadonlySet<string>): boolean {
  const words = part.trim();
  const best = new Map<number, number>([[0, 0]]);
  // A piece ends between words, or before the "s" a plural adds.
  const edge = (i: number): boolean =>
    i === 0 || i === words.length || !/\w/.test(words[i - 1] ?? '') || !/\w/.test(words[i] ?? '') || /^s(?!\w)/.test(words.slice(i));
  // After a full stop, a piece may have been given its capital at run time.
  const holds = (from: number, to: number): boolean => {
    const piece = words.slice(from, to);
    return pieces.has(piece) || (words.slice(0, from).endsWith('. ') && pieces.has(lowerFirst(piece)));
  };
  for (let from = 0; from < words.length; from++) {
    const used = best.get(from);
    if (used === undefined) continue;
    const put = (to: number, count: number): void => {
      if (count < (best.get(to) ?? PIECES + 1)) best.set(to, count);
    };
    // Spaces between pieces, and a number that was filled in, cost nothing.
    const gap = /^(\s+|[0-9]+(?!\w))/.exec(words.slice(from));
    if (gap) put(from + gap[0].length, used);
    for (let to = from + 1; to <= words.length; to++) {
      if (edge(to) && holds(from, to)) put(to, used + 1);
    }
  }
  return (best.get(words.length) ?? PIECES + 1) <= PIECES;
}

/** The sentences of `list` with a fixed part that the literals no longer hold. */
export function missing(list: readonly EngineSentence[], literals: readonly string[]): Array<{ text: string; part: string }> {
  // A literal is searched as written and as `format!` prints it.
  const all = literals.flatMap((l) => (/\{\{|\}\}/.test(l) ? [l, l.replaceAll('{{', '{').replaceAll('}}', '}')] : [l]));
  const haystack = all.join('\u0000');
  const pieces = new Set(literals.flatMap((l) => l.split(/(?<!\{)\{(?:\w*(?::[^{}]*)?)\}(?!\})/)).map((p) => p.trim()));
  pieces.delete('');

  const out: Array<{ text: string; part: string }> = [];
  for (const entry of list) {
    for (const text of entry.one === undefined ? [entry.key] : [entry.key, entry.one]) {
      const parts = text.split(/\{\w+\}/);
      for (const [i, part] of parts.entries()) {
        if (part.length <= SHORT) continue;
        // The window capitalises an engine's error and ends it with a full stop.
        const tries = [part];
        if (i === 0) tries.push(lowerFirst(part));
        if (i === parts.length - 1) tries.push(...tries.map((t) => t.replace(/\.$/, '')));
        if (!tries.some((t) => haystack.includes(t)) && !tries.some((t) => pieced(t, pieces))) out.push({ text, part });
      }
    }
  }
  return out;
}

if (process.argv[1] !== undefined && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const found = missing(engineSentences(), rustLiterals());
  for (const { text, part } of found) console.log(`${JSON.stringify(text)}\n  not in the source: ${JSON.stringify(part)}`);
  console.log(found.length === 0 ? 'engine.json matches the source' : `${found.length} fixed parts are not in the source`);
  if (found.length > 0) process.exitCode = 1;
}

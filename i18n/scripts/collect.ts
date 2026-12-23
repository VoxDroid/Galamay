/**
 * Collects the English texts of both apps from their source: the calls of
 * `tr`, `trn`, `trc` and `trMark`, and the `<Tr>` sentences. Each text must be
 * written out in place, so nothing shown is missed: a call with anything
 * else stops the run and says where.
 */
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'svelte/compiler';
import ts from 'typescript';

export const I18N = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const REPO = path.resolve(I18N, '..');
export type App = 'desktop' | 'extension';
export const APPS: readonly App[] = ['desktop', 'extension'];

/** One English text. `one`: it depends on a number, and this is its singular. */
export interface Source {
  key: string;
  one?: string;
  context?: string;
  apps: App[];
  /** The content script may show it: it is used in the extension's `content` or `shared` folder. */
  content: boolean;
  /** Written in English first and translated where it is shown (`trMark`). */
  marked: boolean;
  /** The first places it is used in, for whoever translates it. */
  where: string[];
}

const CALLS = new Set(['tr', 'trn', 'trc', 'trMark']);

interface Found {
  key: string;
  one?: string;
  context?: string;
  marked?: boolean;
}

export function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const full = path.join(dir, e.name);
    if (e.isDirectory()) return e.name === 'generated' ? [] : files(full);
    return /\.(ts|svelte)$/.test(e.name) && !e.name.endsWith('.d.ts') ? [full] : [];
  });
}

/** What a call asks for, from its arguments; a string says what is wrong. */
function ofCall(name: string, args: Array<string | null>): Found | string {
  if (name === 'tr' || name === 'trMark') return args[0] == null ? `${name}() needs its English text written out` : { key: args[0], marked: name === 'trMark' };
  if (name === 'trc') return args[0] == null || args[1] == null ? 'trc() needs its context and text written out' : { key: `${args[0]}|${args[1]}`, context: args[0] };
  return args[1] == null || args[2] == null ? 'trn() needs both its texts written out' : { key: args[2], one: args[1] };
}

function tsText(n: ts.Expression | undefined): string | null {
  if (n === undefined) return null;
  if (ts.isStringLiteralLike(n)) return n.text;
  if (ts.isParenthesizedExpression(n)) return tsText(n.expression);
  if (ts.isBinaryExpression(n) && n.operatorToken.kind === ts.SyntaxKind.PlusToken) {
    const [a, b] = [tsText(n.left), tsText(n.right)];
    return a === null || b === null ? null : a + b;
  }
  return null;
}

function fromTs(source: string, name: string, found: (f: Found | string, line: number) => void): void {
  const file = ts.createSourceFile(name, source, ts.ScriptTarget.ESNext, true);
  const visit = (n: ts.Node): void => {
    if (ts.isCallExpression(n) && ts.isIdentifier(n.expression) && CALLS.has(n.expression.text)) {
      found(ofCall(n.expression.text, n.arguments.map(tsText)), file.getLineAndCharacterOfPosition(n.getStart()).line + 1);
    }
    ts.forEachChild(n, visit);
  };
  visit(file);
}

// The Svelte tree is read loosely: only the few node kinds below matter.
type Node = Record<string, unknown> & { type?: string; start?: number };

function esText(n: Node | undefined): string | null {
  if (n === undefined) return null;
  if (n.type === 'Literal' && typeof n['value'] === 'string') return n['value'];
  if (n.type === 'TemplateLiteral' && (n['expressions'] as Node[]).length === 0) return (n['quasis'] as Array<{ value: { cooked: string } }>)[0]?.value.cooked ?? null;
  if (n.type === 'BinaryExpression' && n['operator'] === '+') {
    const [a, b] = [esText(n['left'] as Node), esText(n['right'] as Node)];
    return a === null || b === null ? null : a + b;
  }
  return null;
}

function attribute(n: Node, name: string): string | null | undefined {
  const a = (n['attributes'] as Node[]).find((x) => x.type === 'Attribute' && x['name'] === name);
  if (a === undefined) return undefined;
  const v = a['value'];
  const only = Array.isArray(v) ? (v.length === 1 ? (v[0] as Node) : undefined) : typeof v === 'object' ? (v as Node) : undefined;
  if (only?.type === 'Text') return only['data'] as string;
  return only?.type === 'ExpressionTag' ? esText(only['expression'] as Node) : null;
}

function fromSvelte(source: string, name: string, found: (f: Found | string, line: number) => void): void {
  const tree = parse(source, { modern: true, filename: name }) as unknown as Node;
  const line = (n: Node): number => source.slice(0, n.start ?? 0).split('\n').length;
  const visit = (n: unknown): void => {
    if (Array.isArray(n)) {
      n.forEach(visit);
      return;
    }
    if (typeof n !== 'object' || n === null) return;
    const node = n as Node;
    if (node.type === 'CallExpression') {
      const callee = node['callee'] as Node;
      if (callee.type === 'Identifier' && CALLS.has(callee['name'] as string)) found(ofCall(callee['name'] as string, (node['arguments'] as Node[]).map(esText)), line(node));
    }
    if (node.type === 'Component' && node['name'] === 'Tr') {
      const text = attribute(node, 'text');
      const one = attribute(node, 'one');
      if (text == null || one === null) found('<Tr> needs its text written out', line(node));
      else found(one === undefined ? { key: text } : { key: text, one }, line(node));
    }
    for (const [k, v] of Object.entries(node)) if (k !== 'parent' && k !== 'css' && k !== 'comments') visit(v);
  };
  visit(tree);
}

/** Every text of both apps, sorted; `problems` holds what could not be read. */
export function collect(repo: string = REPO): { sources: Source[]; problems: string[] } {
  const all = new Map<string, Source>();
  const problems: string[] = [];
  for (const app of APPS) {
    const root = path.join(repo, 'apps', app, 'src');
    for (const file of files(root).sort()) {
      const place = `${app}/${path.relative(root, file).replaceAll('\\', '/')}`;
      const found = (f: Found | string, line: number): void => {
        if (typeof f === 'string') {
          problems.push(`${place}:${String(line)}: ${f}`);
          return;
        }
        if (f.key.trim() !== f.key || /\s{2}|\n/.test(f.key.replaceAll('\n\n', ' '))) problems.push(`${place}:${String(line)}: white space at the ends or doubled in ${JSON.stringify(f.key.slice(0, 60))}`);
        const was = all.get(f.key);
        const content = /^extension\/(content|shared)\//.test(place);
        if (was === undefined) {
          all.set(f.key, { ...f, marked: f.marked === true, content, apps: [app], where: [place] });
          return;
        }
        was.content ||= content;
        was.marked ||= f.marked === true;
        if (was.one !== f.one) problems.push(`${place}:${String(line)}: ${JSON.stringify(f.key.slice(0, 60))} is used with and without a number, or with two singulars`);
        if (!was.apps.includes(app)) was.apps.push(app);
        if (!was.where.includes(place) && was.where.length < 3) was.where.push(place);
      };
      const source = readFileSync(file, 'utf8');
      if (file.endsWith('.svelte')) fromSvelte(source, file, found);
      else fromTs(source, file, found);
    }
  }
  return { sources: [...all.values()].sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)), problems };
}

/** An engine sentence (`engine.json`): `one` is there when it depends on `{n}`. */
export interface EngineSentence {
  key: string;
  one?: string;
  /** For the translator: what it is about, when the sentence alone does not say. */
  note?: string;
  /** The chip on a chat page may show it. */
  chip?: boolean;
  /** Written for the AI, about how it wrote its request; it stays English where a card shows it. */
  english?: boolean;
}

export function engineSentences(): EngineSentence[] {
  return JSON.parse(readFileSync(path.join(I18N, 'engine.json'), 'utf8')) as EngineSentence[];
}

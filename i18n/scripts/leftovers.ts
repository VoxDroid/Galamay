/** Finds words in the components' markup that are shown as they stand, without `tr` or `<Tr>`. */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { parse } from 'svelte/compiler';
import { APPS, files, REPO } from './collect.ts';

/** Shown the same in every language: names, addresses, examples of what a program prints. */
const SAME = new Set(['Galamay', 'VoxDroid', 'GitHub', 'Windows', 'Linux', 'macOS', 'GET', 'POST', 'JSON', 'PATH', 'MCP', 'stdio', 'HTTP']);
const SHOWN = new Set(['aria-label', 'title', 'placeholder', 'alt', 'copy', 'what', 'question', 'confirmLabel', 'cancelLabel', 'otherLabel', 'label', 'detail', 'text']);

type Node = Record<string, unknown> & { type?: string; start?: number };

/** `place: words`, one for each. A comment `i18n: same` right before an element keeps it as it is. */
export function leftovers(repo: string = REPO): string[] {
  const out: string[] = [];
  for (const app of APPS) {
    const root = path.join(repo, 'apps', app, 'src');
    for (const file of files(root).filter((f) => f.endsWith('.svelte')).sort()) {
      const source = readFileSync(file, 'utf8');
      const tell = (n: Node, words: string): void => {
        const line = source.slice(0, n.start ?? 0).split('\n').length;
        out.push(`${app}/${path.relative(root, file).replaceAll('\\', '/')}:${String(line)}: ${words.replace(/\s+/g, ' ').trim().slice(0, 90)}`);
      };
      const words = (s: unknown): s is string => typeof s === 'string' && /\p{L}{2}/u.test(s) && !SAME.has(s.trim());
      const visit = (n: unknown): void => {
        if (Array.isArray(n)) {
          let same = false;
          for (const x of n as Node[]) {
            if (x?.type === 'Comment' && /i18n: same/.test(String(x['data']))) same = true;
            else if (x?.type === 'Text' && /^\s*$/.test(String(x['data']))) continue;
            else {
              if (!same) visit(x);
              same = false;
            }
          }
          return;
        }
        if (typeof n !== 'object' || n === null) return;
        const node = n as Node;
        if (node.type === 'Text' && words(node['data'])) tell(node, node['data']);
        for (const [k, v] of Object.entries(node)) {
          if (k === 'parent' || k === 'css' || k === 'comments') continue;
          if (k !== 'attributes') {
            visit(v);
            continue;
          }
          for (const a of v as Node[]) {
            // Tr's own `text` and `one` are collected from it.
            if (a.type !== 'Attribute' || !SHOWN.has(a['name'] as string) || node['name'] === 'Tr' || !Array.isArray(a['value'])) continue;
            for (const part of a['value'] as Node[]) if (part.type === 'Text' && words(part['data'])) tell(a, `${a['name'] as string}="${part['data']}"`);
          }
        }
      };
      visit((parse(source, { modern: true, filename: file }) as unknown as Node)['fragment']);
    }
  }
  return out;
}

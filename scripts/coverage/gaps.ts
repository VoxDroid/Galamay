// What the tests do not go through: lines, regions, branches and functions of
// the program's own code, from one or more measurements put together.
//
//   node scripts/coverage/gaps.ts [--list] [--in <part of a path>] [--full] <measurement.json>...
//
// A measurement is what `cargo llvm-cov --branch --json` writes, or the
// `coverage-final.json` of Vitest. Several of the same code count as one:
// what ran in any of them ran. So the parts for Linux and macOS are counted
// from a run on Linux and macOS, not left out.
//
//   --list   names every place that did not run, as line:column
//   --in     only files whose path has this in it
//   --full   ends with an error unless everything ran
//
// Test code is not counted. Nothing else is left out: there is no list of
// exceptions here, and none belongs here.
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');

export type Kind = 'lines' | 'regions' | 'branches' | 'functions';
export const KINDS: readonly Kind[] = ['lines', 'regions', 'branches', 'functions'];
/** For each kind, each place of a file and whether it ran in any measurement. */
export type FileCover = Record<Kind, Map<string, boolean>>;
export type Cover = Map<string, FileCover>;

type Segment = [line: number, column: number, count: number, hasCount: boolean, entry: boolean, gap: boolean];
type Branch = [line: number, column: number, endLine: number, endColumn: number, yes: number, no: number, ...rest: number[]];
type Region = [line: number, column: number, endLine: number, endColumn: number, count: number, file: number, expanded: number, kind: number];
interface LlvmCov {
  data: {
    files: { filename: string; segments: Segment[]; branches?: Branch[] }[];
    functions: { count: number; filenames: string[]; regions: Region[] }[];
  }[];
}
interface Place {
  start: { line: number; column: number };
}
interface IstanbulFile {
  path: string;
  statementMap: Record<string, Place>;
  s: Record<string, number>;
  branchMap: Record<string, { loc: Place; locations: Partial<Place>[] }>;
  b: Record<string, number[]>;
  fnMap: Record<string, { loc: Place }>;
  f: Record<string, number>;
}

/** The path from the repository's root, whatever system the measurement is from. */
export function inRepository(file: string): string | null {
  const p = file.replace(/\\/g, '/');
  const m = /(?:^|\/)((?:crates\/[\w-]+|apps\/[\w-]+(?:\/src-tauri)?|i18n)\/src\/.*)$/.exec(p);
  return m?.[1] ?? null;
}

/** Whether a Rust file holds only tests. */
export function isTestFile(file: string): boolean {
  const inside = file.split('/src/').slice(1).join('/src/');
  return /(^|\/)tests?(\/|\.rs$)|_tests?\.rs$|(^|\/)(test_\w+|fakes)(\.rs$|\/)/.test(inside);
}

/** The lines of `#[cfg(test)]` items: a module, a function or anything else with a body or without. */
export function testLines(source: string): Set<number> {
  const lines = source.split(/\r?\n/);
  const out = new Set<number>();
  for (let i = 0; i < lines.length; i++) {
    const at = /^(\s*)#\[cfg\((?:all\()?test\b/.exec(lines[i] ?? '');
    if (!at) continue;
    const indent = at[1] ?? '';
    let j = i + 1;
    while (/^\s*(#\[|\/\/)/.test(lines[j] ?? '')) j++;
    // The item ends on its own line, or where what its line opens is closed as far in as it starts.
    const opens = /([{([])\s*(\/\/.*)?$/.exec(lines[j] ?? '')?.[1];
    let end = j;
    if (opens !== undefined || !/[;},]\s*(\/\/.*)?$/.test(lines[j] ?? '')) {
      const closes = opens === '(' ? '\\)' : opens === '[' ? '\\]' : '\\}';
      const last = new RegExp(`^${indent}${closes}`);
      end = j + 1;
      while (end < lines.length && !last.test(lines[end] ?? '')) end++;
    }
    for (let l = i; l <= end; l++) out.add(l + 1);
    i = end;
  }
  return out;
}

const empty = (): FileCover => ({ lines: new Map(), regions: new Map(), branches: new Map(), functions: new Map() });

function mark(m: Map<string, boolean>, key: string, ran: boolean): void {
  m.set(key, ran || (m.get(key) ?? false));
}

/** What one measurement of the Rust code says. `source` gives a file's text. */
export function fromLlvm(json: LlvmCov, source: (file: string) => string): Cover {
  const out: Cover = new Map();
  const skipped = new Map<string, Set<number>>();
  const of = (name: string): [FileCover, Set<number>] | null => {
    const file = inRepository(name);
    if (file === null || isTestFile(file)) return null;
    let skip = skipped.get(file);
    if (!skip) skipped.set(file, (skip = testLines(source(file))));
    let c = out.get(file);
    if (!c) out.set(file, (c = empty()));
    return [c, skip];
  };
  for (const d of json.data) {
    for (const f of d.files) {
      const got = of(f.filename);
      if (!got) continue;
      const [c, skip] = got;
      // A line ran when every piece of it ran.
      const missed = new Map<number, boolean>();
      f.segments.forEach(([line, , count, has, , gap], i) => {
        if (!has || gap) return;
        const next = f.segments[i + 1]?.[0] ?? line;
        for (let l = line; l <= next; l++) if (!skip.has(l)) missed.set(l, count === 0 || (missed.get(l) ?? false));
      });
      for (const [l, m] of missed) mark(c.lines, String(l), !m);
      for (const [line, column, , , yes, no] of f.branches ?? []) {
        if (skip.has(line)) continue;
        mark(c.branches, `${line}:${column} true`, yes > 0);
        mark(c.branches, `${line}:${column} false`, no > 0);
      }
    }
    for (const fn of d.functions) {
      const first = fn.regions[0];
      const got = of(fn.filenames[0] ?? '');
      if (!got || !first) continue;
      const [c, skip] = got;
      if (skip.has(first[0])) continue;
      mark(c.functions, `${first[0]}:${first[1]}`, fn.count > 0);
      // Kind 0 is code; file 0 is the function's own file, the others are macros it uses.
      for (const [line, column, endLine, endColumn, count, file, , kind] of fn.regions) {
        if (kind === 0 && file === 0 && !skip.has(line)) mark(c.regions, `${line}:${column}-${endLine}:${endColumn}`, count > 0);
      }
    }
  }
  return out;
}

/** What one measurement of Vitest says; it counts statements, shown here as lines, and no regions. */
export function fromIstanbul(json: Record<string, IstanbulFile>): Cover {
  const out: Cover = new Map();
  const at = (p: Partial<Place> | undefined): string => `${p?.start?.line ?? 0}:${p?.start?.column ?? 0}`;
  for (const f of Object.values(json)) {
    const file = inRepository(f.path);
    if (file === null) continue;
    const c = empty();
    out.set(file, c);
    for (const [k, p] of Object.entries(f.statementMap)) mark(c.lines, at(p), (f.s[k] ?? 0) > 0);
    for (const [k, p] of Object.entries(f.fnMap)) mark(c.functions, `${at(p.loc)}`, (f.f[k] ?? 0) > 0);
    for (const [k, p] of Object.entries(f.branchMap)) {
      (f.b[k] ?? []).forEach((n, i) => {
        const way = p.locations[i];
        mark(c.branches, `${way?.start?.line === undefined ? at(p.loc) : at(way)} way ${i + 1}`, n > 0);
      });
    }
  }
  return out;
}

/** Several measurements as one. */
export function together(covers: readonly Cover[]): Cover {
  const out: Cover = new Map();
  for (const cover of covers) {
    for (const [file, c] of cover) {
      let o = out.get(file);
      if (!o) out.set(file, (o = empty()));
      for (const k of KINDS) for (const [key, ran] of c[k]) mark(o[k], key, ran);
    }
  }
  return out;
}

export function read(json: unknown, source: (file: string) => string): Cover {
  return typeof json === 'object' && json !== null && 'data' in json
    ? fromLlvm(json as LlvmCov, source)
    : fromIstanbul(json as Record<string, IstanbulFile>);
}

/** 100.0 only when nothing is left: 99.96 is shown as 99.9. */
export function percent(ran: number, all: number): string {
  return all === 0 ? '-' : (Math.floor((1000 * ran) / all) / 10).toFixed(1);
}

/** The part of the program a file belongs to. */
const part = (file: string): string => file.split('/src/')[0] ?? file;

function main(args: string[]): number {
  const files: string[] = [];
  let list = false;
  let full = false;
  let only = '';
  for (let i = 0; i < args.length; i++) {
    const a = args[i] ?? '';
    if (a === '--list') list = true;
    else if (a === '--full') full = true;
    else if (a === '--in') only = args[++i] ?? '';
    else files.push(a);
  }
  if (files.length === 0) {
    console.error('Usage: node scripts/coverage/gaps.ts [--list] [--in <part of a path>] [--full] <measurement.json>...');
    return 2;
  }
  const source = (f: string): string => {
    const p = path.join(ROOT, f);
    return existsSync(p) ? readFileSync(p, 'utf8') : '';
  };
  const cover = together(files.map((f) => read(JSON.parse(readFileSync(f, 'utf8')), source)));
  const sums = new Map<string, Record<Kind, [number, number]>>();
  let left = 0;
  const show = (r: Record<Kind, [number, number]>): string => KINDS.map((k) => `${k} ${r[k][0]}/${r[k][1]} ${percent(...r[k])}`).join(' | ');
  for (const file of [...cover.keys()].filter((f) => f.includes(only)).sort()) {
    const c = cover.get(file) ?? empty();
    const row = {} as Record<Kind, [number, number]>;
    for (const k of KINDS) row[k] = [[...c[k].values()].filter(Boolean).length, c[k].size];
    for (const name of [part(file), 'everything']) {
      const s = sums.get(name) ?? { lines: [0, 0], regions: [0, 0], branches: [0, 0], functions: [0, 0] };
      for (const k of KINDS) {
        s[k][0] += row[k][0];
        s[k][1] += row[k][1];
      }
      sums.set(name, s);
    }
    const open = KINDS.reduce((n, k) => n + row[k][1] - row[k][0], 0);
    left += open;
    if (open === 0) continue;
    console.log(`${file} | ${show(row)}`);
    if (!list) continue;
    for (const k of KINDS) {
      const gaps = [...c[k]].filter(([, ran]) => !ran).map(([key]) => key);
      if (gaps.length > 0) console.log(`  ${k}: ${gaps.join(', ')}`);
    }
  }
  console.log('');
  for (const [name, s] of sums) if (name !== 'everything') console.log(`${name} | ${show(s)}`);
  const all = sums.get('everything');
  if (all) console.log(`everything | ${show(all)}`);
  if (full && left > 0) {
    console.error(`\n${left} places did not run in any test.`);
    return 1;
  }
  return all ? 0 : 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) process.exitCode = main(process.argv.slice(2));

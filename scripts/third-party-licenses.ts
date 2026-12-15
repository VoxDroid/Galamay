// Writes THIRD-PARTY-LICENSES.md from the real dependency data:
//
// - Rust: `cargo metadata --format-version 1 --locked` (the licence field
//   of each crate in Cargo.lock, and which crates the shipped programs use).
// - JavaScript: pnpm-lock.yaml (which packages the two apps use) and the
//   package.json of each package in node_modules (its licence and source).
// - Fonts: the OFL.txt that sits beside each bundled font.
//
// Usage, from the repository root (needs `cargo`, and `pnpm install` done):
//   node scripts/third-party-licenses.ts           write the file
//   node scripts/third-party-licenses.ts --check   exit 1 when the file is out of date
//
// Only Node's own modules are used. Nothing here changes a dependency.

import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const OUTPUT = path.join(ROOT, 'THIRD-PARTY-LICENSES.md');

/** The apps whose production packages are listed. */
const APPS = ['apps/extension', 'apps/desktop'] as const;

/**
 * Packages the apps list as development tools although their code ends up in
 * what is shipped: the Svelte runtime is compiled into both apps' bundles.
 */
const BUNDLED_AT_BUILD = ['svelte'];

// ---------------------------------------------------------------------------
// Licences

/** Licences the project accepts without a decision. */
const ALLOWED = new Set([
  'MIT',
  'MIT-0',
  'Apache-2.0',
  'ISC',
  'Zlib',
  'MPL-2.0',
  'CC0-1.0',
  'Unicode-DFS-2016',
  'Unicode-3.0',
  'BSD-2-Clause',
  'BSD-3-Clause',
]);

/** Allowed, with a note that goes with the list. */
const WITH_NOTE = new Set(['MPL-2.0']);

/** Why a licence that is not allowed needs a decision. */
const WHY: Record<string, string> = {
  '0BSD': 'Permissive, with no conditions at all, but not on the list of accepted licences. Fine to ship as it is; confirm it and add it to the list.',
  'BSL-1.0': 'The Boost licence is permissive (a notice is needed only in source copies) but not on the list. Confirm it and add it to the list.',
  'CDLA-Permissive-2.0': 'A permissive licence for data (root certificates), not on the list. It asks to keep the licence text with redistributed data. Confirm it.',
  'OFL-1.1': 'The SIL Open Font License covers the bundled fonts. Allowed to bundle and redistribute with the app if the copyright and licence text stay with the fonts (they do: OFL.txt beside each font); the fonts must not be sold on their own. None of the three fonts reserves a font name.',
  'Unlicense': 'Public domain dedication, not on the list. Confirm it.',
  'BSD-1-Clause': 'A BSD variant, not on the list. Confirm it.',
  'BlueOak-1.0.0': 'Permissive, not on the list. Confirm it.',
  'Python-2.0': 'Permissive, but not on the list and uncommon in a package of this kind. Confirm it.',
  'CC-BY-4.0': 'Needs attribution wherever it is shown. Decide how to credit it.',
};

/** A parsed SPDX expression: a licence id, or an AND or OR of others. */
type Expr = { id: string } | { op: 'AND' | 'OR'; items: Expr[] };

export function parseExpression(text: string): Expr {
  const tokens = text
    .replace(/\(/g, ' ( ')
    .replace(/\)/g, ' ) ')
    .split(/\s+/)
    .filter((t) => t !== '');
  let at = 0;
  const atom = (): Expr => {
    const t = tokens[at++];
    if (t === undefined) throw new Error(`bad licence expression: ${text}`);
    if (t === '(') {
      const e = or();
      if (tokens[at++] !== ')') throw new Error(`bad licence expression: ${text}`);
      return e;
    }
    let id = t.replace(/\+$/, '');
    // `X WITH exception` is X with an added permission; it is read as X.
    if (tokens[at]?.toUpperCase() === 'WITH') {
      at += 2;
    }
    if (id === '') id = t;
    return { id };
  };
  const and = (): Expr => {
    const items = [atom()];
    while (tokens[at]?.toUpperCase() === 'AND') {
      at++;
      items.push(atom());
    }
    return items.length === 1 ? (items[0] as Expr) : { op: 'AND', items };
  };
  const or = (): Expr => {
    const items = [and()];
    while (tokens[at]?.toUpperCase() === 'OR') {
      at++;
      items.push(and());
    }
    return items.length === 1 ? (items[0] as Expr) : { op: 'OR', items };
  };
  const e = or();
  if (at !== tokens.length) throw new Error(`bad licence expression: ${text}`);
  return e;
}

/** The licence ids that block `e`: empty when `e` can be met with accepted licences only. */
function blockers(e: Expr): string[] {
  if ('id' in e) return ALLOWED.has(e.id) ? [] : [e.id];
  const parts = e.items.map(blockers);
  if (e.op === 'AND') return [...new Set(parts.flat())];
  // OR: one accepted choice is enough.
  if (parts.some((p) => p.length === 0)) return [];
  return [...new Set(parts.flat())];
}

/** Whether an accepted licence of the list that has a note is part of `e`. */
function usesNoted(e: Expr): string[] {
  if ('id' in e) return WITH_NOTE.has(e.id) ? [e.id] : [];
  const parts = e.items.map(usesNoted);
  if (e.op === 'AND') return [...new Set(parts.flat())];
  // OR: the note applies only if no option without it is accepted.
  const free = e.items.some((i, k) => blockers(i).length === 0 && (parts[k] as string[]).length === 0);
  return free ? [] : [...new Set(parts.flat())];
}

export interface Item {
  name: string;
  version: string;
  license: string;
  source: string;
  /** Where it is used, for the decision table. */
  where: string;
}

export interface Judged extends Item {
  blocked: string[];
  noted: string[];
}

export function judge(item: Item): Judged {
  if (item.license.trim() === '') return { ...item, blocked: ['no licence stated'], noted: [] };
  const e = parseExpression(item.license);
  return { ...item, blocked: blockers(e), noted: usesNoted(e) };
}

// ---------------------------------------------------------------------------
// Rust

interface CargoPackage {
  id: string;
  name: string;
  version: string;
  license: string | null;
  license_file: string | null;
  repository: string | null;
  source: string | null;
}

interface CargoNode {
  id: string;
  deps: { pkg: string; dep_kinds: { kind: string | null }[] }[];
}

interface CargoMetadata {
  packages: CargoPackage[];
  workspace_members: string[];
  resolve: { nodes: CargoNode[] };
}

export type Where = 'ships' | 'build' | 'test';

export interface RustSet {
  items: (Item & { where: Where })[];
}

export function rustPackages(meta: CargoMetadata): RustSet {
  const byId = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const reach = (kinds: (string | null)[]): Set<string> => {
    const seen = new Set<string>(meta.workspace_members);
    const todo = [...meta.workspace_members];
    while (todo.length > 0) {
      const n = nodes.get(todo.pop() as string);
      for (const d of n?.deps ?? []) {
        if (!d.dep_kinds.some((k) => kinds.includes(k.kind))) continue;
        if (!seen.has(d.pkg)) {
          seen.add(d.pkg);
          todo.push(d.pkg);
        }
      }
    }
    return seen;
  };
  const ships = reach([null]);
  const build = reach([null, 'build']);
  const members = new Set(meta.workspace_members);
  const items: RustSet['items'] = [];
  for (const p of meta.packages) {
    if (members.has(p.id)) continue;
    const where: Where = ships.has(p.id) ? 'ships' : build.has(p.id) ? 'build' : 'test';
    const license = p.license ?? (p.license_file ? `see ${p.license_file}` : '');
    items.push({
      name: p.name,
      version: p.version,
      license: license.replace(/\//g, ' OR '),
      source: p.repository ?? `https://crates.io/crates/${p.name}/${p.version}`,
      where,
    });
  }
  void byId;
  return { items: sortItems(items) };
}

function readRust(): RustSet {
  const out = execFileSync('cargo', ['metadata', '--format-version', '1', '--locked'], {
    cwd: ROOT,
    maxBuffer: 512 * 1024 * 1024,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  return rustPackages(JSON.parse(out) as CargoMetadata);
}

// ---------------------------------------------------------------------------
// JavaScript

type Tree = { [key: string]: Tree | string };

/**
 * Reads the part of pnpm-lock.yaml this script needs: nested keys by indentation,
 * with a value after the colon kept as text. Flow values such as `{ a: b }` stay text.
 */
export function parseLock(text: string): Tree {
  const root: Tree = {};
  const stack: { indent: number; node: Tree }[] = [{ indent: -1, node: root }];
  for (const raw of text.split(/\r?\n/)) {
    if (raw.trim() === '' || raw.trim().startsWith('#')) continue;
    const indent = raw.length - raw.trimStart().length;
    const m = /^\s*('(?:[^']|'')*'|"[^"]*"|[^:'"]+?):(?:\s+(.*))?$/.exec(raw);
    if (!m) continue;
    let key = m[1] as string;
    if (key.startsWith("'") || key.startsWith('"')) key = key.slice(1, -1).replace(/''/g, "'");
    while (stack.length > 1 && (stack[stack.length - 1] as { indent: number }).indent >= indent) stack.pop();
    const parent = (stack[stack.length - 1] as { node: Tree }).node;
    const value = m[2];
    if (value === undefined || value === '') {
      const child: Tree = {};
      parent[key] = child;
      stack.push({ indent, node: child });
    } else {
      parent[key] = value.replace(/^'(.*)'$/, '$1');
    }
  }
  return root;
}

/** `name@version(peers)` as a lockfile writes it: the name and the version. */
export function splitKey(key: string): { name: string; version: string } {
  const clean = key.replace(/\(.*$/, '');
  const at = clean.lastIndexOf('@');
  return { name: clean.slice(0, at), version: clean.slice(at + 1) };
}

function tree(t: Tree | string | undefined): Tree {
  return typeof t === 'object' ? t : {};
}

export interface JsPackage {
  name: string;
  version: string;
  /** Platform-specific build of a tool; its licence is not read. */
  platform: boolean;
}

export interface JsSet {
  /** Production packages of each app. */
  prod: Map<string, JsPackage[]>;
  /** Packages used by nothing that ships. */
  dev: JsPackage[];
}

export function jsPackages(lock: Tree): JsSet {
  const importers = tree(lock['importers']);
  const packages = tree(lock['packages']);
  const snapshots = tree(lock['snapshots']);
  const closure = (roots: [string, string][]): Set<string> => {
    const seen = new Set<string>();
    const todo = roots.map(([n, v]) => `${n}@${v}`);
    while (todo.length > 0) {
      const key = todo.pop() as string;
      const base = key.replace(/\(.*$/, '');
      if (seen.has(base)) continue;
      seen.add(base);
      const snap = tree(snapshots[key]);
      for (const field of ['dependencies', 'optionalDependencies']) {
        for (const [n, v] of Object.entries(tree(snap[field]))) todo.push(`${n}@${String(v)}`);
      }
    }
    return seen;
  };
  const prod = new Map<string, JsPackage[]>();
  const shipped = new Set<string>();
  for (const app of APPS) {
    const imp = tree(importers[app]);
    const roots: [string, string][] = [];
    for (const field of ['dependencies', 'optionalDependencies']) {
      for (const [n, spec] of Object.entries(tree(imp[field]))) roots.push([n, String(tree(spec as Tree)['version'])]);
    }
    for (const n of BUNDLED_AT_BUILD) {
      const spec = tree(tree(imp['devDependencies'])[n]);
      if (spec['version'] !== undefined) roots.push([n, String(spec['version'])]);
    }
    const set = closure(roots);
    for (const k of set) shipped.add(k);
    prod.set(app, toList(set, packages));
  }
  const dev = toList(new Set(Object.keys(packages)), packages).filter((p) => !shipped.has(`${p.name}@${p.version}`));
  return { prod, dev };
}

function toList(keys: Set<string>, packages: Tree): JsPackage[] {
  return [...keys]
    .map((k) => {
      const { name, version } = splitKey(k);
      const meta = tree(packages[k]);
      return { name, version, platform: meta['os'] !== undefined || meta['cpu'] !== undefined };
    })
    .sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

/**
 * Every package installed under node_modules/.pnpm, by `name@version`. A
 * folder of the store holds one real package folder (the others in it are
 * links to its dependencies), and pnpm shortens the folder's name when it is
 * long, so each package.json is read for its name and version.
 */
export function installed(pnpmDir: string): Map<string, string> {
  const found = new Map<string, string>();
  for (const d of readdirSync(pnpmDir, { withFileTypes: true })) {
    if (!d.isDirectory() || d.name === 'node_modules') continue;
    const modules = path.join(pnpmDir, d.name, 'node_modules');
    if (!existsSync(modules)) continue;
    for (const e of readdirSync(modules, { withFileTypes: true })) {
      const dirs = e.name.startsWith('@') && e.isDirectory()
        ? readdirSync(path.join(modules, e.name), { withFileTypes: true }).map((x) => ({ x, dir: path.join(modules, e.name, x.name) }))
        : [{ x: e, dir: path.join(modules, e.name) }];
      for (const { x, dir } of dirs) {
        if (!x.isDirectory() || x.isSymbolicLink()) continue;
        const file = path.join(dir, 'package.json');
        if (!existsSync(file)) continue;
        try {
          const pkg = JSON.parse(readFileSync(file, 'utf8')) as { name?: string; version?: string };
          if (pkg.name && pkg.version) found.set(`${pkg.name}@${pkg.version}`, dir);
        } catch {
          // A package.json that is not JSON is reported when that package is read.
        }
      }
    }
  }
  return found;
}

function licenceOf(pkg: Record<string, unknown>): string {
  const l = pkg['license'];
  if (typeof l === 'string') return l;
  if (l && typeof l === 'object' && typeof (l as { type?: unknown }).type === 'string') return (l as { type: string }).type;
  const ls = pkg['licenses'];
  if (Array.isArray(ls)) {
    const names = ls.map((x) => (typeof x === 'string' ? x : String((x as { type?: unknown }).type ?? ''))).filter((x) => x !== '');
    if (names.length > 0) return names.join(' OR ');
  }
  return '';
}

function sourceOf(pkg: Record<string, unknown>, name: string): string {
  const r = pkg['repository'];
  let url = typeof r === 'string' ? r : r && typeof r === 'object' ? String((r as { url?: unknown }).url ?? '') : '';
  if (url === '' && typeof pkg['homepage'] === 'string') url = pkg['homepage'];
  url = url
    .replace(/^git\+/, '')
    .replace(/^git:\/\//, 'https://')
    .replace(/^ssh:\/\/git@/, 'https://')
    .replace(/^git@github\.com:/, 'https://github.com/')
    .replace(/\.git$/, '');
  if (/^[\w.-]+\/[\w.-]+$/.test(url)) url = `https://github.com/${url}`;
  if (url.startsWith('github:')) url = `https://github.com/${url.slice(7)}`;
  return url !== '' ? url : `https://www.npmjs.com/package/${name}`;
}

export interface JsItem extends Item {
  platform: boolean;
}

function readJs(): { prod: Map<string, JsItem[]>; dev: JsItem[] } {
  const lock = parseLock(readFileSync(path.join(ROOT, 'pnpm-lock.yaml'), 'utf8'));
  const set = jsPackages(lock);
  const pnpmDir = path.join(ROOT, 'node_modules', '.pnpm');
  if (!existsSync(pnpmDir)) throw new Error('node_modules is missing: run `pnpm install --frozen-lockfile` first.');
  const store = installed(pnpmDir);
  const read = (p: JsPackage, where: string): JsItem => {
    if (p.platform) return { name: p.name, version: p.version, license: '', source: '', where, platform: true };
    const dir = store.get(`${p.name}@${p.version}`);
    if (!dir) {
      throw new Error(`${p.name}@${p.version} is in the lockfile but not installed: run \`pnpm install --frozen-lockfile\`.`);
    }
    const pkg = JSON.parse(readFileSync(path.join(dir, 'package.json'), 'utf8')) as Record<string, unknown>;
    return { name: p.name, version: p.version, license: licenceOf(pkg), source: sourceOf(pkg, p.name), where, platform: false };
  };
  const prod = new Map<string, JsItem[]>();
  for (const [app, list] of set.prod) prod.set(app, list.map((p) => read(p, `JavaScript, ${app}`)));
  return { prod, dev: set.dev.map((p) => read(p, 'JavaScript, development tool')) };
}

// ---------------------------------------------------------------------------
// Fonts

function readFonts(): Item[] {
  const dir = path.join(ROOT, 'design', 'fonts');
  const items: Item[] = [];
  for (const d of readdirSync(dir, { withFileTypes: true })) {
    if (!d.isDirectory()) continue;
    const file = path.join(dir, d.name, 'OFL.txt');
    if (!existsSync(file)) continue;
    const first = (readFileSync(file, 'utf8').split(/\r?\n/)[0] ?? '').trim();
    const m = /^Copyright (.*?) \((https?:\/\/[^)]+)\)/.exec(first);
    const text = readFileSync(path.join(dir, d.name, 'OFL.txt'), 'utf8');
    const version = /Version (\d+\.\d+)/.exec(text)?.[1] ?? '1.1';
    items.push({
      name: d.name,
      version: 'bundled in the desktop app',
      license: `OFL-${version}`,
      source: m?.[2] ?? '',
      where: 'Font, desktop app',
    });
  }
  return sortItems(items);
}

// ---------------------------------------------------------------------------
// The file

function sortItems<T extends Item>(items: T[]): T[] {
  return [...items].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

const cell = (s: string): string => s.replace(/\|/g, '\\|').replace(/\r?\n/g, ' ');

function table(items: Item[]): string[] {
  const rows = ['| Name | Version | Licence | Source |', '| --- | --- | --- | --- |'];
  for (const i of items) rows.push(`| ${cell(i.name)} | ${cell(i.version)} | ${cell(i.license)} | ${cell(i.source)} |`);
  return rows;
}

/** One line per licence: `MIT (3): a 1.0, b 2.0`. */
function grouped(items: Item[]): string[] {
  const by = new Map<string, string[]>();
  for (const i of items) by.set(i.license, [...(by.get(i.license) ?? []), `${i.name} ${i.version}`]);
  return [...by.entries()]
    .sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]))
    .map(([l, names]) => `- ${l} (${names.length}): ${names.join(', ')}`);
}

export interface All {
  rust: RustSet;
  jsProd: Map<string, JsItem[]>;
  jsDev: JsItem[];
  fonts: Item[];
}

export function render(all: All): string {
  const rustShips = all.rust.items.filter((i) => i.where === 'ships');
  const rustBuild = all.rust.items.filter((i) => i.where === 'build');
  const rustTest = all.rust.items.filter((i) => i.where === 'test');
  const jsProdItems = [...all.jsProd.values()].flat();
  const jsDev = all.jsDev.filter((i) => !i.platform);
  const jsDevPlatform = all.jsDev.filter((i) => i.platform);

  const everything: Item[] = [
    ...rustShips.map((i) => ({ ...i, where: 'Rust, ships in the programs' })),
    ...rustBuild.map((i) => ({ ...i, where: 'Rust, build time only' })),
    ...rustTest.map((i) => ({ ...i, where: 'Rust, tests only' })),
    ...jsProdItems.filter((i) => !i.platform),
    ...jsDev,
    ...all.fonts,
  ];
  const judged = everything.map(judge);
  // The fonts share one licence and one answer: one row for them.
  const blocked = judged.filter((j) => j.blocked.length > 0);
  const fontRows = blocked.filter((j) => j.where.startsWith('Font'));
  const decide = blocked.filter((j) => !j.where.startsWith('Font'));
  if (fontRows.length > 0) {
    const first = fontRows[0] as Judged;
    decide.push({ ...first, name: fontRows.map((f) => f.name).join(', '), version: 'bundled in the desktop app' });
  }
  const noted = judged.filter((j) => j.blocked.length === 0 && j.noted.length > 0);

  const out: string[] = [];
  out.push('# Third-party licences');
  out.push('');
  out.push('This file is generated. Do not edit it by hand: run `node scripts/third-party-licenses.ts` from the repository root (see CONTRIBUTING.md). `node scripts/third-party-licenses.ts --check` fails when the file is out of date with `Cargo.lock`, `pnpm-lock.yaml` and the installed packages.');
  out.push('');
  out.push('Galamay itself is MIT OR Apache-2.0. The libraries below are used under their own licences. Accepted without a decision: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-DFS-2016, Unicode-3.0, MPL-2.0 and CC0-1.0. For a package with a choice of licences (`A OR B`), one accepted choice is enough.');
  out.push('');
  out.push('## Needs a decision');
  out.push('');
  if (decide.length === 0) {
    out.push('Nothing: every package is under an accepted licence.');
  } else {
    out.push('These are not on the list of accepted licences. "Where" says whether the package ships to users or is only used to build or test.');
    out.push('');
    out.push('| Name | Version | Licence | Where | Why |');
    out.push('| --- | --- | --- | --- | --- |');
    for (const j of decide) {
      const why = j.blocked.map((id) => WHY[id] ?? `Not on the list of accepted licences (${id}). Read its terms and decide.`).join(' ');
      out.push(`| ${cell(j.name)} | ${cell(j.version)} | ${cell(j.license)} | ${cell(j.where)} | ${cell(why)} |`);
    }
  }
  out.push('');
  out.push('## Accepted, with a note');
  out.push('');
  out.push('MPL-2.0 is accepted. Its terms work per file: if a file of such a package is changed, that file stays under MPL-2.0 and its source must be offered with any program that includes it; files of Galamay that only use the package are not covered. Galamay does not change these packages. Used under MPL-2.0 (a package that also offers an accepted licence of the list is not shown):');
  out.push('');
  if (noted.length === 0) out.push('None.');
  else {
    out.push('| Name | Version | Licence | Where |');
    out.push('| --- | --- | --- | --- |');
    for (const j of noted) out.push(`| ${cell(j.name)} | ${cell(j.version)} | ${cell(j.license)} | ${cell(j.where)} |`);
  }
  out.push('');
  out.push(`## Rust crates that ship in the programs (${rustShips.length})`);
  out.push('');
  out.push('Reached from the desktop app and the engine through normal dependencies, for any platform. Source: the crate\'s repository field, or its page on crates.io.');
  out.push('');
  out.push(...table(rustShips));
  out.push('');
  for (const app of APPS) {
    const list = (all.jsProd.get(app) ?? []).filter((i) => !i.platform);
    out.push(`## JavaScript packages that ship in ${app} (${list.length})`);
    out.push('');
    out.push(app === 'apps/extension' ? 'The browser extension. Includes the Svelte runtime, which the build compiles into the extension.' : 'The desktop app\'s window. Includes the Svelte runtime, which the build compiles into the window.');
    out.push('');
    out.push(...table(list));
    out.push('');
  }
  out.push(`## Bundled fonts (${all.fonts.length})`);
  out.push('');
  out.push('Shipped with the desktop app. Each folder under `design/fonts` keeps the upstream licence text unchanged, and the app ships a copy beside the fonts.');
  out.push('');
  out.push(...table(all.fonts));
  out.push('');
  out.push('## Used only to build or test (not shipped)');
  out.push('');
  out.push(`### Rust build-time crates (${rustBuild.length})`);
  out.push('');
  out.push(...grouped(rustBuild));
  out.push('');
  out.push(`### Rust crates used only by tests (${rustTest.length})`);
  out.push('');
  out.push(...grouped(rustTest));
  out.push('');
  out.push(`### JavaScript development tools (${jsDev.length})`);
  out.push('');
  out.push(...grouped(jsDev));
  if (jsDevPlatform.length > 0) {
    out.push('');
    out.push(`Platform builds of those tools (${jsDevPlatform.length}, one per system; their licence is that of the tool they belong to and is not read here): ${jsDevPlatform.map((p) => `${p.name} ${p.version}`).join(', ')}.`);
  }
  out.push('');
  return out.join('\n');
}

export function generate(): string {
  const { prod, dev } = readJs();
  return render({ rust: readRust(), jsProd: prod, jsDev: dev, fonts: readFonts() });
}

function main(): void {
  const text = generate();
  if (process.argv.includes('--check')) {
    const have = existsSync(OUTPUT) ? readFileSync(OUTPUT, 'utf8') : '';
    if (have.replace(/\r\n/g, '\n') !== text) {
      console.error('THIRD-PARTY-LICENSES.md is out of date. Run: node scripts/third-party-licenses.ts');
      process.exit(1);
    }
    console.log('THIRD-PARTY-LICENSES.md is up to date.');
    return;
  }
  writeFileSync(OUTPUT, text);
  console.log(`Wrote ${path.relative(ROOT, OUTPUT)}`);
}

if (process.argv[1] !== undefined && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main();

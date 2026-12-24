// Galamay has one version, written in several files. This keeps them the same.
//
//   node scripts/release/version.ts           prints the version; fails when the files disagree
//   node scripts/release/version.ts 0.2.0     sets it everywhere and opens its section in CHANGELOG.md
//   node scripts/release/version.ts --notes   prints the changelog's section of the version
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const VERSION = /^\d+\.\d+\.\d+$/;

/** Where the version is written. Each pattern has the version as its second group. */
export const PLACES: readonly [file: string, at: RegExp][] = [
  ['Cargo.toml', /(\[workspace\.package\]\r?\nversion = ")([^"]+)(")/],
  ['apps/desktop/src-tauri/tauri.conf.json', /("version": ")([^"]+)(")/],
  ['apps/desktop/package.json', /("version": ")([^"]+)(")/],
  ['apps/extension/package.json', /("version": ")([^"]+)(")/],
  ['tests/e2e/package.json', /("version": ")([^"]+)(")/],
  ['i18n/package.json', /("version": ")([^"]+)(")/],
];
/** The workspace's own crates in Cargo.lock, so `--locked` builds accept the new version. */
const LOCKED = /(name = "(?:galamay[\w-]*|galamayd)"\r?\nversion = ")([^"]+)(")/g;

const read = (f: string): string => readFileSync(path.join(ROOT, f), 'utf8');

/** The text under a version's heading, without the heading. */
export function section(changelog: string, version: string): string {
  const lines = changelog.replace(/\r\n/g, '\n').split('\n');
  const from = lines.findIndex((l) => l.startsWith(`## [${version}]`));
  if (from < 0) return '';
  const to = lines.findIndex((l, i) => i > from && l.startsWith('## ['));
  return lines.slice(from + 1, to < 0 ? undefined : to).join('\n').trim();
}

/** Puts what is under Unreleased under the version, and leaves Unreleased empty. */
export function release(changelog: string, version: string, day: string): string {
  if (section(changelog, version) !== '') return changelog;
  if (section(changelog, 'Unreleased') === '') throw new Error('CHANGELOG.md has nothing under Unreleased: say what is new first.');
  return changelog.replace(/## \[Unreleased\]/, `## [Unreleased]\n\n## [${version}] - ${day}`);
}

export function current(): string {
  const all = PLACES.map(([f, at]) => [f, at.exec(read(f))?.[2] ?? 'none'] as const);
  for (const m of read('Cargo.lock').matchAll(LOCKED)) all.push(['Cargo.lock', m[2] ?? 'none']);
  const versions = new Set(all.map(([, v]) => v));
  if (versions.size !== 1) throw new Error(`The versions differ:\n${all.map(([f, v]) => `  ${f}: ${v}`).join('\n')}`);
  return [...versions][0] as string;
}

function main(arg: string | undefined): void {
  if (arg === undefined) console.log(current());
  else if (arg === '--notes') {
    const notes = section(read('CHANGELOG.md'), current());
    if (notes === '') throw new Error(`CHANGELOG.md has no section for ${current()}.`);
    console.log(notes);
  } else if (VERSION.test(arg)) {
    const log = release(read('CHANGELOG.md'), arg, new Date().toISOString().slice(0, 10));
    for (const [f, at] of PLACES) writeFileSync(path.join(ROOT, f), read(f).replace(at, `$1${arg}$3`));
    writeFileSync(path.join(ROOT, 'Cargo.lock'), read('Cargo.lock').replace(LOCKED, `$1${arg}$3`));
    writeFileSync(path.join(ROOT, 'CHANGELOG.md'), log);
    console.log(`Version ${current()}`);
  } else throw new Error(`Not a version: ${arg}. It is three numbers, such as 0.2.0.`);
}

if (process.argv[1] !== undefined && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv[2]);
  } catch (e) {
    console.error(e instanceof Error ? e.message : e);
    process.exit(1);
  }
}

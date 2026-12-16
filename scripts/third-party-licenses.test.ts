// Run with: node --test scripts/third-party-licenses.test.ts
//
// Checks how licences are judged and read from the lockfiles, and that the
// checked-in THIRD-PARTY-LICENSES.md is what the lockfiles and installed
// packages produce now (the last test needs `cargo` and `pnpm install`).

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, it } from 'node:test';
import { OUTPUT, generate, judge, jsPackages, parseExpression, parseLock, render, rustPackages, splitKey } from './third-party-licenses.ts';

const item = (license: string): Parameters<typeof judge>[0] => ({ name: 'x', version: '1.0.0', license, source: '', where: 'test' });

describe('licence judgement', () => {
  it('accepts the listed licences and any choice that contains one', () => {
    for (const l of ['MIT', 'Apache-2.0', 'ISC', 'Zlib', 'BSD-3-Clause', 'Unicode-3.0', 'CC0-1.0', 'BSL-1.0', 'CDLA-Permissive-2.0', 'OFL-1.1', 'MIT OR Apache-2.0', '(MIT OR CC0-1.0)', 'MIT OR GPL-3.0-only', 'Apache-2.0 WITH LLVM-exception']) {
      assert.deepEqual(judge(item(l)).blocked, [], l);
    }
  });

  it('needs a decision for anything else, and for an AND with one unlisted part', () => {
    assert.deepEqual(judge(item('GPL-3.0-only')).blocked, ['GPL-3.0-only']);
    assert.deepEqual(judge(item('MIT AND LGPL-2.1-only')).blocked, ['LGPL-2.1-only']);
    assert.deepEqual(judge(item('LGPL-2.1-only OR GPL-3.0-only')).blocked, ['LGPL-2.1-only', 'GPL-3.0-only']);
    assert.deepEqual(judge(item('CC-BY-4.0')).blocked, ['CC-BY-4.0']);
    assert.deepEqual(judge(item('')).blocked, ['no licence stated']);
  });

  it('notes MPL-2.0 only when it is the way the package is used', () => {
    assert.deepEqual(judge(item('MPL-2.0')).noted, ['MPL-2.0']);
    assert.deepEqual(judge(item('MIT OR MPL-2.0')).noted, []);
    assert.deepEqual(judge(item('MPL-2.0 AND MIT')).noted, ['MPL-2.0']);
  });

  it('reads expressions with brackets and refuses broken ones', () => {
    assert.deepEqual(parseExpression('(MIT OR Apache-2.0) AND Unicode-3.0'), {
      op: 'AND',
      items: [{ op: 'OR', items: [{ id: 'MIT' }, { id: 'Apache-2.0' }] }, { id: 'Unicode-3.0' }],
    });
    assert.throws(() => parseExpression('(MIT'));
    assert.throws(() => parseExpression('MIT OR'));
  });
});

describe('what ships', () => {
  it('splits the rust crates by the kind of dependency that reaches them', () => {
    const pkg = (name: string, license: string | null): Record<string, unknown> => ({
      id: `${name} 1.0.0`,
      name,
      version: '1.0.0',
      license,
      license_file: null,
      repository: null,
      source: 'registry',
    });
    const meta = {
      packages: [pkg('app', 'MIT'), pkg('lib', 'MIT'), pkg('buildtool', 'MIT'), pkg('testtool', 'MIT'), pkg('sub', 'ISC')],
      workspace_members: ['app 1.0.0'],
      resolve: {
        nodes: [
          { id: 'app 1.0.0', deps: [
            { pkg: 'lib 1.0.0', dep_kinds: [{ kind: null }] },
            { pkg: 'buildtool 1.0.0', dep_kinds: [{ kind: 'build' }] },
            { pkg: 'testtool 1.0.0', dep_kinds: [{ kind: 'dev' }] },
          ] },
          { id: 'lib 1.0.0', deps: [{ pkg: 'sub 1.0.0', dep_kinds: [{ kind: null }] }] },
          { id: 'buildtool 1.0.0', deps: [] },
          { id: 'testtool 1.0.0', deps: [] },
          { id: 'sub 1.0.0', deps: [] },
        ],
      },
    } as unknown as Parameters<typeof rustPackages>[0];
    const got = Object.fromEntries(rustPackages(meta).items.map((i) => [i.name, i.where]));
    assert.deepEqual(got, { buildtool: 'build', lib: 'ships', sub: 'ships', testtool: 'test' });
  });

  it('reads the lockfile: production packages of an app, and the rest as development tools', () => {
    const lock = parseLock(
      [
        "lockfileVersion: '9.0'",
        'importers:',
        '  apps/extension:',
        '    dependencies:',
        "      '@noble/curves':",
        '        specifier: 2.5.0',
        '        version: 2.5.0',
        '    devDependencies:',
        '      svelte:',
        '        specifier: ^5.0.0',
        '        version: 5.0.0(peer@1.0.0)',
        '      vitest:',
        '        specifier: ^1.0.0',
        '        version: 1.0.0',
        '  apps/desktop:',
        '    dependencies: {}',
        'packages:',
        "  '@noble/curves@2.5.0':",
        '    resolution: {integrity: sha512-x}',
        "  '@noble/hashes@2.5.0':",
        '    resolution: {integrity: sha512-y}',
        '  svelte@5.0.0:',
        '    resolution: {integrity: sha512-z}',
        '  vitest@1.0.0:',
        '    resolution: {integrity: sha512-w}',
        '  fsevents@2.0.0:',
        '    os: [darwin]',
        'snapshots:',
        "  '@noble/curves@2.5.0':",
        '    dependencies:',
        "      '@noble/hashes': 2.5.0",
        '  svelte@5.0.0(peer@1.0.0): {}',
        '  vitest@1.0.0:',
        '    dependencies:',
        '      svelte: 5.0.0(peer@1.0.0)',
        '',
      ].join('\n'),
    );
    const set = jsPackages(lock);
    assert.deepEqual(
      (set.prod.get('apps/extension') ?? []).map((p) => `${p.name}@${p.version}`),
      ['@noble/curves@2.5.0', '@noble/hashes@2.5.0', 'svelte@5.0.0'],
    );
    assert.deepEqual(set.prod.get('apps/desktop'), []);
    assert.deepEqual(set.dev.map((p) => `${p.name}@${p.version}${p.platform ? ' (platform)' : ''}`), ['fsevents@2.0.0 (platform)', 'vitest@1.0.0']);
    assert.deepEqual(splitKey('@scope/name@1.2.3(peer@4)'), { name: '@scope/name', version: '1.2.3' });
  });
});

describe('the file', () => {
  it('puts the decisions first and leaves out dates and local paths', () => {
    const text = render({
      rust: { items: [{ name: 'gpl-thing', version: '1.0.0', license: 'GPL-3.0-only', source: 'https://example.org', where: 'ships' }] },
      jsProd: new Map(),
      jsDev: [],
      fonts: [],
    });
    assert.ok(text.indexOf('## Needs a decision') < text.indexOf('## Rust crates that ship'));
    assert.match(text, /\| gpl-thing \| 1\.0\.0 \| GPL-3\.0-only \| Rust, ships in the programs \|/);
    assert.doesNotMatch(text, /[A-Z]:\\|\/Users\/|20\d\d-\d\d-\d\d/);
  });

  it('THIRD-PARTY-LICENSES.md is up to date with Cargo.lock, pnpm-lock.yaml and the installed packages', () => {
    const have = readFileSync(OUTPUT, 'utf8').replace(/\r\n/g, '\n');
    assert.equal(have, generate(), 'Run: node scripts/third-party-licenses.ts');
  });
});

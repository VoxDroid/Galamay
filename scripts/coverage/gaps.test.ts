import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fromIstanbul, fromLlvm, inRepository, isTestFile, percent, testLines, together } from './gaps.ts';

test('a path counts from the repository, on every system', () => {
  assert.equal(inRepository('C:\\work\\Galamay\\crates\\galamay-node\\src\\ops\\files.rs'), 'crates/galamay-node/src/ops/files.rs');
  assert.equal(inRepository('/home/x/g/apps/desktop/src-tauri/src/shell.rs'), 'apps/desktop/src-tauri/src/shell.rs');
  assert.equal(inRepository('/home/x/g/apps/desktop/src/App.svelte'), 'apps/desktop/src/App.svelte');
  assert.equal(inRepository('/home/x/.cargo/registry/src/index/serde/src/lib.rs'), null);
  assert.equal(inRepository('/home/x/g/crates/galamay-node/tests/archive.rs'), null);
});

test('files that hold only tests are known by their names', () => {
  for (const f of ['tests.rs', 'core/tests/edges.rs', 'attach/rest_tests.rs', 'command_tests.rs']) assert.ok(isTestFile(`crates/a/src/${f}`), f);
  for (const f of ['core.rs', 'latest.rs', 'attestation.rs', 'contests/a.rs']) assert.ok(!isTestFile(`crates/a/src/${f}`), f);
});

test('only what is under cfg(test) is test code', () => {
  const text = [
    'fn a() {}', // 1
    '#[cfg(test)]', // 2
    'use x::Y;', // 3
    'fn b() {', // 4
    '    #[cfg(test)]', // 5
    '    if let Some(n) = tear {', // 6
    '        fail();', // 7
    '    }', // 8
    '    real();', // 9
    '}', // 10
    '#[cfg(test)]', // 11
    '#[allow(clippy::unwrap_used)]', // 12
    'mod tests {', // 13
    '    const T: &str = r#"', // 14
    ')"#;', // 15
    '    fn t() {}', // 16
    '}', // 17
    'fn c() {}', // 18
    '#[cfg(all(test, windows))]', // 19
    'mod more;', // 20
    '#[cfg(windows)]', // 21
    'fn d() {}', // 22
  ].join('\n');
  assert.deepEqual([...testLines(text)], [2, 3, 5, 6, 7, 8, 11, 12, 13, 14, 15, 16, 17, 19, 20]);
});

const rust = (yes: number, no: number, second: number): Parameters<typeof fromLlvm>[0] => ({
  data: [
    {
      files: [
        {
          filename: '/r/crates/a/src/lib.rs',
          segments: [
            [1, 1, 1, true, true, false],
            [2, 5, second, true, true, false],
            [3, 2, 0, false, false, false],
          ],
          branches: [[2, 5, 2, 9, yes, no, 0, 0, 4]],
        },
      ],
      functions: [
        {
          count: 1,
          filenames: ['/r/crates/a/src/lib.rs'],
          regions: [
            [1, 1, 3, 2, 1, 0, 0, 0],
            [2, 5, 2, 9, second, 0, 0, 0],
          ],
        },
      ],
    },
  ],
});

test('what ran in one measurement ran, and what ran in none is left', () => {
  const windows = fromLlvm(rust(1, 0, 0), () => '');
  const linux = fromLlvm(rust(0, 1, 0), () => '');
  const both = together([windows, linux]).get('crates/a/src/lib.rs');
  assert.deepEqual([...(both?.branches.values() ?? [])], [true, true]);
  assert.deepEqual([...(windows.get('crates/a/src/lib.rs')?.branches.values() ?? [])], [true, false]);
  assert.deepEqual([...(both?.regions.values() ?? [])], [true, false]);
  assert.equal(together([windows, fromLlvm(rust(0, 0, 3), () => '')]).get('crates/a/src/lib.rs')?.regions.get('2:5-2:9'), true);
});

test('the code of a test does not count', () => {
  const c = fromLlvm(rust(0, 0, 0), () => '#[cfg(test)]\nmod tests {\n}').get('crates/a/src/lib.rs');
  assert.equal(c?.regions.size, 0);
  assert.equal(c?.lines.size, 0);
  assert.equal(c?.branches.size, 0);
});

test('a measurement of Vitest counts each way of a branch', () => {
  const at = (line: number): { start: { line: number; column: number } } => ({ start: { line, column: 0 } });
  const c = fromIstanbul({
    x: {
      path: 'C:\\g\\apps\\extension\\src\\a.ts',
      statementMap: { 0: at(1), 1: at(2) },
      s: { 0: 1, 1: 0 },
      branchMap: { 0: { loc: at(1), locations: [at(1), {}] } },
      b: { 0: [1, 0] },
      fnMap: { 0: { loc: at(1) } },
      f: { 0: 2 },
    },
  }).get('apps/extension/src/a.ts');
  assert.deepEqual([...(c?.lines.values() ?? [])], [true, false]);
  assert.deepEqual([...(c?.branches.values() ?? [])], [true, false]);
  assert.deepEqual([...(c?.functions.values() ?? [])], [true]);
});

test('a hundred percent is said only when nothing is left', () => {
  assert.equal(percent(9999, 10000), '99.9');
  assert.equal(percent(5, 5), '100.0');
  assert.equal(percent(0, 0), '-');
});

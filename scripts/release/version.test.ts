import assert from 'node:assert/strict';
import { test } from 'node:test';
import { current, release, section } from './version.ts';

const LOG = '# Changelog\n\n## [Unreleased]\n\n### Added\n\n- A thing.\n\n## [0.1.0] - 2026-01-01\n\n- First.\n';

test('the files in the repository agree on the version', () => {
  assert.match(current(), /^\d+\.\d+\.\d+$/);
});

test('a section is the text under its heading only', () => {
  assert.equal(section(LOG, 'Unreleased'), '### Added\n\n- A thing.');
  assert.equal(section(LOG, '0.1.0'), '- First.');
  assert.equal(section(LOG, '9.9.9'), '');
});

test('releasing moves what is new under the version, once', () => {
  const next = release(LOG, '0.2.0', '2026-02-02');
  assert.equal(section(next, 'Unreleased'), '');
  assert.equal(section(next, '0.2.0'), '### Added\n\n- A thing.');
  assert.equal(section(next, '0.1.0'), '- First.');
  assert.equal(release(next, '0.2.0', '2026-03-03'), next);
  assert.throws(() => release(next, '0.3.0', '2026-03-03'), /nothing under Unreleased/);
});

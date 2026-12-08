// The table both apps are held to, read from the desktop app's own copy
// (apps/desktop/test/fixtures/visible-table.json) and never copied here: the
// same input shows as the same pieces, marked the same way, in the browser
// extension and in the desktop app.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { displayPath, merge, nativePathsIn, proseParts, setPathStyle, type Piece } from '../../src/ui/lib/visible.ts';

interface Row {
  name: string;
  kind: 'prose' | 'oneLine' | 'path' | 'pathsIn';
  style: 'windows' | 'posix';
  input: string;
  paths?: string[];
  pieces: [boolean, string][];
}

const TABLE = path.resolve(import.meta.dirname, '..', '..', '..', 'desktop', 'test', 'fixtures', 'visible-table.json');
const table = JSON.parse(readFileSync(TABLE, 'utf8')) as { rows: Row[] };

function shown(row: Row): Piece[] {
  switch (row.kind) {
    case 'prose':
      return proseParts(row.input);
    case 'oneLine':
      return proseParts(row.input, true);
    case 'path': {
      const d = displayPath(row.input);
      return merge([...d.head, ...d.middle, ...d.tail]);
    }
    case 'pathsIn':
      return proseParts(nativePathsIn(row.input, row.paths ?? []));
  }
}

describe('the shared display table', () => {
  afterEach(() => {
    setPathStyle('posix');
  });

  it('has rows of every kind', () => {
    expect(table.rows.length).toBeGreaterThan(40);
    expect(new Set(table.rows.map((r) => r.kind))).toEqual(new Set(['prose', 'oneLine', 'path', 'pathsIn']));
  });

  it.each(table.rows.map((r) => [r.name, r] as const))('%s', (_name, row) => {
    setPathStyle(row.style);
    expect(shown(row).map((p) => [p.escape, p.text])).toEqual(row.pieces);
  });
});

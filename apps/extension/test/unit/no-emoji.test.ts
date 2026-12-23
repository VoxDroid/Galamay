/**
 * Project rule: no emoji or decorative pictographs (sparkles, stars and the
 * like) anywhere in the extension. Status is shown with words.
 * This test fails on any such code point in the extension's own files.
 */
import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const SKIP_DIRS = new Set(['node_modules', 'dist', 'coverage', 'test-results', 'playwright-report', '.svelte-kit']);
const TEXT_EXT = new Set(['.ts', '.js', '.svelte', '.css', '.html', '.json', '.md', '.yaml', '.yml', '.txt']);

/**
 * Emoji and pictographs: Extended_Pictographic covers emoji (including
 * sparkles U+2728 and the star U+2B50); the explicit ranges add the
 * Miscellaneous Symbols and Dingbats blocks (black and white stars, check
 * marks, crosses) and the emoji presentation selector.
 */
export const FORBIDDEN = /\p{Extended_Pictographic}|[\u{2600}-\u{27BF}\u{2B00}-\u{2BFF}\u{1F000}-\u{1FAFF}]|\u{FE0F}|\u{20E3}/u;

async function* walk(dir: string): AsyncGenerator<string> {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) yield* walk(path.join(dir, entry.name));
    } else if (TEXT_EXT.has(path.extname(entry.name))) {
      yield path.join(dir, entry.name);
    }
  }
}

describe('no emoji', () => {
  it('the pattern catches emoji, sparkles and stars but not ordinary text', () => {
    for (const s of ['\u{1F600}', '\u{2728}', '\u{2B50}', '\u{2605}', '\u{2606}', '\u{2705}', '\u{274C}', '\u{2764}\u{FE0F}', '\u{1F680}']) {
      expect(FORBIDDEN.test(s), JSON.stringify(s)).toBe(true);
    }
    for (const s of ['plain text', 'ellipsis …', 'euro €', 'dash –', 'quotes “”', 'arrow ->']) {
      expect(FORBIDDEN.test(s), s).toBe(false);
    }
  });

  it('no file in the extension contains an emoji code point', async () => {
    const offenders: string[] = [];
    let files = 0;
    for await (const file of walk(ROOT)) {
      files++;
      const lines = (await readFile(file, 'utf8')).split('\n');
      lines.forEach((line, i) => {
        if (FORBIDDEN.test(line)) offenders.push(`${path.relative(ROOT, file)}:${i + 1}`);
      });
    }
    expect(files).toBeGreaterThan(20);
    expect(offenders).toEqual([]);
  });
});

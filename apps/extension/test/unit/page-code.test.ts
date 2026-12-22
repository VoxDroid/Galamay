// @vitest-environment jsdom
/** The code of a code box from the page's own data (`src/shared/page-code.ts`). The use on Qwen's page is in providers-qwen.test.ts. */
import { describe, expect, it } from 'vitest';
import { PROVIDERS } from '../../src/providers/registry.prod.ts';
import { agrees, answerForCode, askPageForCode, codeFromPage } from '../../src/shared/page-code.ts';

const props = (text: string): { memoizedProps: unknown } => ({ memoizedProps: { token: { type: 'code', text } } });

describe('the code from the page', () => {
  it('takes the longer of the two drawings React keeps, from the box or a component above it', () => {
    const box = document.createElement('pre');
    expect(codeFromPage(box)).toBeNull();
    Object.assign(box, { __reactFiber$a: { memoizedProps: {}, return: { memoizedProps: null, return: { ...props('ab'), alternate: props('abc') } } } });
    expect(codeFromPage(box)).toBe('abc');
    Object.assign(box, { __reactFiber$a: { ...props('abcd'), alternate: props('abc') } });
    expect(codeFromPage(box)).toBe('abcd');
  });

  it('takes nothing that is not the code of a box', () => {
    const box = document.createElement('pre');
    for (const token of [null, 'code', { type: 'text', text: 'x' }, { type: 'code', text: 3 }]) {
      Object.assign(box, { __reactFiber$a: { memoizedProps: { token }, return: null } });
      expect(codeFromPage(box)).toBeNull();
    }
  });

  it('answers for the named boxes only, at once, and says nothing without a script in the page', () => {
    const box = document.createElement('pre');
    const other = document.createElement('div');
    document.body.append(box, other);
    for (const el of [box, other]) Object.assign(el, { __reactFiber$a: props('const a = 1;') });
    expect(askPageForCode(box)).toBeNull();
    answerForCode(document, 'pre');
    expect(askPageForCode(box)).toBe('const a = 1;');
    expect(askPageForCode(other)).toBeNull();
  });

  it('agrees when every drawn line is in the code, white space aside; a line the editor may have cut is not compared', () => {
    expect(agrees('a = 1;\n\tb = 2;\n', ['\u00a0\u00a0\u00a0\u00a0b\u00a0=\u00a02;', 'a\u00a0=\u00a01;'])).toBe(true);
    expect(agrees('a = 1;', ['b = 2;'])).toBe(false);
    expect(agrees('a = 1;', [])).toBe(true);
    expect(agrees('x'.repeat(20_000), [`${'x'.repeat(10_000)}...`])).toBe(true);
  });

  it('only the sites named in src/page/code.ts ask for it', () => {
    expect(PROVIDERS.filter((p) => p.codeBlock?.redrawn?.fromPage === true).map((p) => p.id)).toEqual(['qwen']);
  });
});

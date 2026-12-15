// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { deepSeekProvider } from '../../src/providers/deepseek.ts';

describe('DeepSeek: the "too frequent" notice (2026-12-15)', () => {
  it('is told by its words, in the row of the refused message', () => {
    const rule = deepSeekProvider.states.messageCapText;
    expect(rule?.inRow).toBe(true);
    expect(new RegExp(rule?.pattern ?? 'x^', 'i').test('Messages too frequent. Try again later.')).toBe(true);
    expect(new RegExp(rule?.pattern ?? 'x^', 'i').test('The messages are fine.')).toBe(false);
  });
});

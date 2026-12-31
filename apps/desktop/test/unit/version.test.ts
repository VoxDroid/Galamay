import { describe, expect, it } from 'vitest';
import { older } from '../../src/lib/version.ts';

describe('older', () => {
  it('compares number by number, and nothing that is not a version is older', () => {
    expect(older('0.4.2', '0.5.0')).toBe(true);
    expect(older('0.9', '0.10.1')).toBe(true);
    expect(older('1.2', '1.2.0.1')).toBe(true);
    for (const [a, b] of [['0.5.0', '0.5.0'], ['1.2.0', '1.2'], ['0.6.0', '0.5.9'], ['1.2.0.1', '1.2'], ['', '0.5.0'], ['0.4.2', 'x']] as const) expect(older(a, b), `${a} ${b}`).toBe(false);
  });
});

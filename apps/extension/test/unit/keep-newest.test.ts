import { expect, it } from 'vitest';
import { keepNewest } from '../../src/shared/keep-newest.ts';

it('keeps the newest entries and drops the oldest first', () => {
  const m = new Map([['a', 1], ['b', 2], ['c', 3], ['d', 4]]);
  keepNewest(m, 4);
  expect(m.size).toBe(4);
  keepNewest(m, 2);
  expect([...m.keys()]).toEqual(['c', 'd']);
  keepNewest(m, 0);
  expect(m.size).toBe(0);
  keepNewest(m, 0);
  expect(m.size).toBe(0);
});

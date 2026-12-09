import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Pacer, PACING_DEFAULT_MS, pacingMs } from '../../src/background/pacing.ts';

describe('pacing between Galamay messages', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('types the first message at once and holds the next one for the gap of its site', () => {
    const gaps: Record<string, number> = { a: 2000 };
    const pacer = new Pacer((s) => gaps[s] ?? PACING_DEFAULT_MS);
    const typed: string[] = [];
    pacer.run('a', () => (typed.push('r1'), true));
    pacer.run('a', () => (typed.push('r2'), true));
    pacer.run('a', () => (typed.push('r3'), true));
    expect(typed).toEqual(['r1']);
    vi.advanceTimersByTime(1999);
    expect(typed).toEqual(['r1']);
    vi.advanceTimersByTime(1);
    expect(typed).toEqual(['r1', 'r2']);
    vi.advanceTimersByTime(2000);
    expect(typed).toEqual(['r1', 'r2', 'r3']);
  });

  it('a message that comes after the gap has passed is typed at once', () => {
    const pacer = new Pacer(() => 2000);
    const typed: number[] = [];
    pacer.run('a', () => (typed.push(Date.now()), true));
    vi.advanceTimersByTime(5000);
    pacer.run('a', () => (typed.push(Date.now()), true));
    expect(typed).toEqual([1_000_000, 1_005_000]);
  });

  it('sites do not wait for each other', () => {
    const pacer = new Pacer(() => 2000);
    const typed: string[] = [];
    pacer.run('a', () => (typed.push('a1'), true));
    pacer.run('a', () => (typed.push('a2'), true));
    pacer.run('b', () => (typed.push('b1'), true));
    expect(typed).toEqual(['a1', 'b1']);
    vi.advanceTimersByTime(2000);
    expect(typed).toEqual(['a1', 'b1', 'a2']);
  });

  it('a gap of 0 holds nothing, and a changed gap counts from the last message', () => {
    let gap = 0;
    const pacer = new Pacer(() => gap);
    const typed: string[] = [];
    pacer.run('a', () => (typed.push('1'), true));
    pacer.run('a', () => (typed.push('2'), true));
    expect(typed).toEqual(['1', '2']);
    gap = 10_000;
    pacer.run('a', () => (typed.push('3'), true));
    expect(typed).toEqual(['1', '2']);
    vi.advanceTimersByTime(10_000);
    expect(typed).toEqual(['1', '2', '3']);
  });

  it('a send skipped when its time came does not hold the next one', () => {
    const pacer = new Pacer(() => 2000);
    const typed: string[] = [];
    pacer.run('a', () => (typed.push('1'), true));
    pacer.run('a', () => false); // the page left meanwhile: nothing typed
    pacer.run('a', () => (typed.push('3'), true));
    vi.advanceTimersByTime(2000);
    expect(typed).toEqual(['1', '3']);
  });

  it('the setting is kept between 0 and 60 s, with 2 s when unset or not a number', () => {
    expect(PACING_DEFAULT_MS).toBe(2000);
    expect(pacingMs(undefined)).toBe(2000);
    expect(pacingMs('5')).toBe(2000);
    expect(pacingMs(Number.NaN)).toBe(2000);
    expect(pacingMs(-1)).toBe(0);
    expect(pacingMs(0)).toBe(0);
    expect(pacingMs(5000)).toBe(5000);
    expect(pacingMs(1234)).toBe(1200);
    expect(pacingMs(90_000)).toBe(60_000);
  });
});

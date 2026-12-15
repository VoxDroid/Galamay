import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PACING_DEFAULT_MS, PACING_SITE_DEFAULTS, PACING_SPREAD, Pacer, pacingDefaultMs, pacingFor, pacingMs } from '../../src/background/pacing.ts';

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

describe('the default gap of each site', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('is 4 s on the sites that refused fast sends and 2 s everywhere else', () => {
    expect(PACING_SITE_DEFAULTS).toEqual({ deepseek: 4000, kimi: 4000, t3chat: 4000 });
    for (const site of ['deepseek', 'kimi', 't3chat']) expect(pacingDefaultMs(site)).toBe(4000);
    for (const site of ['chatgpt', 'claudeai', 'gemini', 'aistudio', 'grok', 'mistral', 'openrouter', 'unknown-site', '']) {
      expect(pacingDefaultMs(site)).toBe(PACING_DEFAULT_MS);
    }
    // An object's own names are not sites.
    expect(pacingDefaultMs('constructor')).toBe(PACING_DEFAULT_MS);
    expect(pacingDefaultMs('__proto__')).toBe(PACING_DEFAULT_MS);
  });

  it('gives way to what the user set, 0 included, and a changed value is kept to tenths between 0 and 60 s', () => {
    expect(pacingFor('deepseek', undefined)).toBe(4000);
    expect(pacingFor('deepseek', 0)).toBe(0);
    expect(pacingFor('deepseek', 1000)).toBe(1000);
    expect(pacingFor('deepseek', 90_000)).toBe(60_000);
    expect(pacingFor('chatgpt', undefined)).toBe(2000);
    expect(pacingFor('chatgpt', 7000)).toBe(7000);
  });

  it('holds the second message of DeepSeek for 4 s, and a user setting of 0 holds nothing', () => {
    const settings: Record<string, number> = {};
    const pacer = new Pacer((site) => pacingFor(site, settings[site]));
    const typed: string[] = [];
    pacer.run('deepseek', () => (typed.push('r1'), true));
    pacer.run('deepseek', () => (typed.push('r2'), true));
    vi.advanceTimersByTime(3999);
    expect(typed).toEqual(['r1']);
    vi.advanceTimersByTime(1);
    expect(typed).toEqual(['r1', 'r2']);
    settings.deepseek = 0;
    pacer.run('deepseek', () => (typed.push('r3'), true));
    expect(typed).toEqual(['r1', 'r2', 'r3']);
  });
});

describe('the random spread', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('holds a message beyond its gap by a fraction of it, never less than the gap', () => {
    expect(PACING_SPREAD).toBe(0.25);
    for (const [draw, wait] of [
      [0, 4000],
      [0.5, 4500],
      [0.999, 4999],
    ] as const) {
      const pacer = new Pacer(() => 4000, Date.now, PACING_SPREAD, () => draw);
      const typed: string[] = [];
      pacer.run('a', () => (typed.push('1'), true));
      pacer.run('a', () => (typed.push('2'), true));
      vi.advanceTimersByTime(wait - 1);
      expect(typed, `draw ${draw}`).toEqual(['1']);
      vi.advanceTimersByTime(1);
      expect(typed, `draw ${draw}`).toEqual(['1', '2']);
      vi.advanceTimersByTime(60_000);
    }
  });

  it('draws once for each send, so the wait does not change while it is counted down', () => {
    let draws = 0;
    const pacer = new Pacer(() => 4000, Date.now, 0.25, () => (draws++, 0.5));
    pacer.run('a', () => true);
    expect(draws).toBe(1);
    expect(pacer.waitFor('a')).toBe(4500);
    vi.advanceTimersByTime(1000);
    expect(pacer.waitFor('a')).toBe(3500);
    expect(pacer.waitFor('a')).toBe(3500);
    expect(draws).toBe(1);
  });

  it('adds nothing to a gap of 0, and nothing for a send that typed nothing', () => {
    const none = new Pacer(() => 0, Date.now, 0.25, () => 0.9);
    const typed: string[] = [];
    none.run('a', () => (typed.push('1'), true));
    none.run('a', () => (typed.push('2'), true));
    expect(typed).toEqual(['1', '2']);
    const skipped = new Pacer(() => 4000, Date.now, 0.25, () => 0.9);
    skipped.run('a', () => false);
    expect(skipped.waitFor('a')).toBe(0);
  });
});

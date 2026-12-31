// The arm in the window: what its tag says, where it stays out of the way,
// and that it never lies over a question that is still open. And the ink that
// spreads when the colours change.
import { flushSync, tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/App.svelte';
import { spill } from '../../src/lib/ink.ts';
import type { CallPreview, PendingPlan, Snapshot } from '../../src/lib/types.ts';
import { HOSTILE, approval, chatLabel, injected, preview, render, scope, settle, snapshot, started } from './helpers.ts';

const T1 = 't0000000000000001';
const plan: PendingPlan = { chat: chatLabel(), seq: 1, text: 'First this, then that.', at: 0 };

/** The window measures nothing in jsdom, so the sizes are given here. */
const size = { width: 1000, height: 700, bar: 0, pageTop: 0, railEnd: 200, words: 0 };
let reduce = false;
let motionListeners: (() => void)[] = [];
let resized: (() => void)[] = [];
const rect = (left: number, top: number, width: number, height: number): DOMRect =>
  ({ left, top, width, height, right: left + width, bottom: top + height, x: left, y: top }) as DOMRect;

beforeEach(() => {
  Object.assign(size, { width: 1000, height: 700, bar: 0, pageTop: 0, railEnd: 200, words: 0 });
  reduce = true;
  motionListeners = [];
  resized = [];
  window.ResizeObserver = class {
    constructor(cb: ResizeObserverCallback) {
      resized.push(() => cb([], this));
    }
    observe(): void {}
    unobserve(): void {}
    disconnect(): void {}
  };
  vi.spyOn(window, 'matchMedia').mockImplementation(
    (media: string) =>
      ({
        media,
        get matches() {
          return media.includes('reduce') && reduce;
        },
        addEventListener: (_: string, fn: () => void) => motionListeners.push(fn),
        removeEventListener: (_: string, fn: () => void) => {
          motionListeners = motionListeners.filter((x) => x !== fn);
        },
      }) as unknown as MediaQueryList,
  );
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(() => size.width);
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(() => size.width + size.bar);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockImplementation(() => size.height);
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    if (this.tagName === 'MAIN') return rect(0, size.pageTop, size.width, 500);
    if (this.hasAttribute('data-rail-end')) return rect(0, size.railEnd, 100, 40);
    if (this.matches('[data-testid="approval-call"], [data-testid="plan"]')) return rect(120, 100, 600, 300);
    if (this.matches('[data-testid="tab-history"]')) return rect(10, 150, 100, 40);
    return rect(0, 0, 0, 0);
  });
  vi.spyOn(Range.prototype, 'getBoundingClientRect').mockImplementation(() => rect(0, 0, size.words, 20));
});

const plainResizeObserver = window.ResizeObserver;
afterEach(() => {
  vi.restoreAllMocks();
  window.ResizeObserver = plainResizeObserver;
});

async function calm(): Promise<void> {
  for (let i = 0; i < 3; i += 1) {
    await tick();
    await settle();
  }
}

async function open(calls: CallPreview[] = [preview()], over: Partial<Snapshot> = {}, screen: 'status' | 'history' | 'approvals' = 'status') {
  const approvals = calls.length > 0 ? [approval(T1, calls)] : [];
  const s = await started(snapshot({ scopes: [scope()], approvals, ...over }));
  s.app.screen = screen;
  const shown = render(App, { app: s.app });
  await calm();
  for (const cb of resized) cb();
  await calm();
  const stage = (): HTMLElement => shown.target.querySelector('[data-testid="stage"]') as HTMLElement;
  const tag = (): HTMLButtonElement => stage().querySelector('.tag') as HTMLButtonElement;
  const words = (): string => tag().textContent.replace(/\s+/g, ' ').trim();
  return { ...s, ...shown, stage, tag, words };
}

const left = (tag: HTMLElement): number => Number(/translate\(([-\d.]+)px/.exec(tag.style.transform)?.[1] ?? NaN);
const width = (tag: HTMLElement): number => parseFloat(tag.style.width);

describe('What the tag says', () => {
  it('counts the questions when there are several', async () => {
    const { words } = await open([preview(), preview({ call_id: 'c2' })]);
    expect(words()).toBe('2 questions are waiting');
  });

  it('counts a plan as a question', async () => {
    const one = await open([], { pending_plans: [plan] });
    expect(one.words()).toBe('A plan is waiting for your answer');
    one.destroy();
    document.body.replaceChildren();
    const two = await open([preview()], { pending_plans: [plan] });
    expect(two.words()).toBe('2 questions are waiting');
  });

  it('is cut short when long, and stays plain text', async () => {
    const { words, tag } = await open([preview({ summary: `${HOSTILE.script} ${'word '.repeat(60)}`, effects: [] })]);
    expect(words().endsWith('\u2026')).toBe(true);
    expect(words().length).toBeLessThan(200);
    expect(injected(tag())).toEqual([]);
  });
});

describe('Where the tag is', () => {
  it('is held beside the heading on Home, and stays out when the words leave no room', async () => {
    const { app, tag } = await open();
    expect(tag().hidden).toBe(false);
    expect(Math.abs(left(tag()) + width(tag()) / 2 - (size.width - 270))).toBeLessThan(25);
    size.words = 900;
    for (const cb of resized) cb();
    await calm();
    expect(tag().hidden).toBe(true);
    expect(app.screen).toBe('status');
  });

  it('stays out of a narrow window, where Home sets no room aside', async () => {
    vi.stubGlobal('innerWidth', 860);
    const { tag } = await open();
    expect(tag().hidden).toBe(true);
    vi.unstubAllGlobals();
  });

  it('waits under the menu on other pages, when there is room there', async () => {
    const { tag } = await open([preview()], {}, 'history');
    expect(tag().hidden).toBe(false);
    expect(left(tag())).toBe(15);
    size.railEnd = 660;
    for (const cb of resized) cb();
    await calm();
    expect(tag().hidden).toBe(true);
  });

  it('is nowhere on a page with nothing waiting', async () => {
    const home = await open([]);
    expect(home.tag().hidden).toBe(true);
    home.app.screen = 'history';
    await calm();
    expect(home.tag().hidden).toBe(true);
    home.app.screen = 'approvals';
    await calm();
    expect(home.tag().hidden).toBe(true);
  });

  it('is gone from Approvals, where the question itself is on the page', async () => {
    const { app, tag, stage } = await open();
    app.screen = 'approvals';
    await calm();
    expect(tag().hidden).toBe(true);
    expect((stage().querySelector('.layers') as HTMLElement).style.transform).toBe('');
    // Another question arriving there puts nothing over the page either.
    app.approvals = [approval(T1, [preview(), preview({ call_id: 'c2' })])];
    await calm();
    expect(tag().hidden).toBe(true);
  });

  it('comes from behind the scrollbar of Home, and is not cut on another page', async () => {
    size.bar = 10;
    const { app, stage } = await open();
    expect(stage().style.clipPath).toBe('inset(0px 10px 0px 0px)');
    app.screen = 'history';
    await calm();
    expect(stage().style.clipPath).toBe('');
  });

  it('goes under a bar that lies over the page on Home, and scrolls with it', async () => {
    size.pageTop = 40;
    const { stage, target } = await open();
    expect(stage().style.clipPath).toBe('inset(40px 0px 0px)');
    const main = target.querySelector('main') as HTMLElement;
    main.scrollTop = 25;
    main.dispatchEvent(new Event('scroll'));
    await calm();
    expect((stage().querySelector('.layers') as HTMLElement).style.transform).toBe('translateY(-25px)');
  });
});

describe('After the last answer', () => {
  async function answer(allow: boolean, calls: CallPreview[], over: Partial<Snapshot> = {}) {
    const made = await open(calls, over, 'approvals');
    const first = made.app.approvals[0];
    if (!first) throw new Error('no question');
    made.app.answered = { calls: first.calls.map((c) => c.call_id), allow, text: 'Write a.txt' };
    await calm();
    return made;
  }

  it.each([
    [true, 1, 'Allowed: Write a.txt'],
    [false, 1, 'Denied: Write a.txt'],
    [true, 2, 'Allowed: 2 changes'],
    [false, 2, 'Denied: 2 changes'],
  ])('says what became of it (allow %s, %i changes)', async (allow, n, said) => {
    const calls = Array.from({ length: n }, (_, i) => preview({ call_id: `c${String(i)}` }));
    const { words, tag, target } = await answer(allow, calls);
    expect(words()).toBe(said);
    expect(tag().dataset['tone']).toBe(allow ? 'yes' : 'no');
    await new Promise((done) => requestAnimationFrame(done));
    // Only what was allowed goes into History.
    expect(target.querySelector('[data-testid="tab-history"]')?.classList.contains('bump')).toBe(allow);
  });

  it('takes nothing away while another question is still open', async () => {
    const { words, app } = await open([preview()], { pending_plans: [plan] }, 'approvals');
    app.answered = { calls: [app.approvals[0]?.calls[0]?.call_id ?? ''], allow: true, text: 'Write a.txt' };
    await calm();
    expect(words()).not.toContain('Allowed');
  });

  it('takes nothing away for an answer whose card is not on the page', async () => {
    const { app, words } = await open([], {}, 'approvals');
    app.answered = { calls: [], allow: true, text: 'Write a.txt' };
    await calm();
    expect(words()).toBe('');
  });
});

describe('The arm follows the window', () => {
  it('takes the Windows setting for less movement as it changes, and lets go of it all when it leaves', async () => {
    reduce = false;
    const { destroy } = await open();
    expect(motionListeners).toHaveLength(1);
    reduce = true;
    for (const fn of motionListeners) fn();
    await calm();
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 5, clientY: 5 }));
    destroy();
    expect(motionListeners).toEqual([]);
    // What arrives after it left is not handled.
    for (const cb of resized) cb();
  });
});

describe('The ink', () => {
  const button = (): Element => {
    const b = document.createElement('button');
    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(() => rect(100, 10, 20, 20));
    return b;
  };
  const start = (ready: Promise<void>) => {
    const transition = vi.fn((change: () => void) => {
      change();
      return { ready };
    });
    const animate = vi.fn();
    Object.assign(document, { startViewTransition: transition });
    Object.assign(document.documentElement, { animate });
    return { transition, animate };
  };
  afterEach(() => {
    Reflect.deleteProperty(document, 'startViewTransition');
    Reflect.deleteProperty(document.documentElement, 'animate');
  });

  it('only changes the colours without movement, or where the browser cannot spread them', () => {
    const change = vi.fn();
    spill(button(), false, change);
    const { transition } = start(Promise.resolve());
    spill(button(), true, change);
    expect(change).toHaveBeenCalledTimes(2);
    expect(transition).not.toHaveBeenCalled();
  });

  it('spreads the new colours from the middle of the button until they cover the window', async () => {
    const change = vi.fn();
    const { animate } = start(Promise.resolve());
    spill(button(), false, change);
    await settle();
    expect(change).toHaveBeenCalledTimes(1);
    const [frames, how] = animate.mock.calls[0] as [{ clipPath: string[] }, KeyframeAnimationOptions];
    expect(how.pseudoElement).toBe('::view-transition-new(root)');
    // The first shape is a point in the middle of the button.
    expect(new Set(frames.clipPath[0]?.slice('polygon('.length, -1).split(','))).toEqual(new Set(['110.0px 20.0px']));
    // The last one reaches past the far corner from there.
    const far = Math.hypot(innerWidth - 110, innerHeight - 20);
    const reached = (frames.clipPath.at(-1) ?? '')
      .slice('polygon('.length, -1)
      .split(',')
      .map((p) => p.split(' ').map((v) => parseFloat(v)))
      .map(([x = 0, y = 0]) => Math.hypot(x - 110, y - 20));
    expect(Math.min(...reached)).toBeGreaterThan(far);
  });

  it('has changed the colours all the same when the browser skips the spreading', async () => {
    const change = vi.fn();
    const skipped = Promise.reject(new Error('skipped'));
    const { animate } = start(skipped);
    spill(button(), false, change);
    flushSync();
    await settle();
    expect(change).toHaveBeenCalledTimes(1);
    expect(animate).not.toHaveBeenCalled();
  });
});

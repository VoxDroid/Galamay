// The arm when the look is changed while the window is open, and when its page
// or its place is not there to be measured.
import { flushSync, tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../../src/App.svelte';
import StageLayer from '../../src/lib/components/Stage.svelte';
import { DEFAULT_LOOK } from '../../src/lib/look.ts';
import type { CallPreview, Snapshot } from '../../src/lib/types.ts';
import { approval, preview, render, scope, settle, snapshot, started } from './helpers.ts';

const T1 = 't0000000000000001';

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

const simple = { ...DEFAULT_LOOK, style: 'simple' as const };

describe('The arm after the look was changed', () => {
  it('comes when it is chosen in a window that started without it', async () => {
    const { app, tag } = await open([preview()], { look: simple });
    app.look = { ...DEFAULT_LOOK };
    flushSync();
    await calm();
    for (const cb of resized) cb();
    await calm();
    expect(tag().hidden).toBe(false);
  });
  it('comes back after it was switched off and on again', async () => {
    const { app, tag } = await open();
    expect(tag().hidden).toBe(false);
    app.look = simple;
    flushSync();
    await calm();
    app.look = { ...DEFAULT_LOOK };
    flushSync();
    await calm();
    for (const cb of resized) cb();
    await calm();
    expect(tag().hidden).toBe(false);
  });

  it('stays away quietly while it is off, whatever happens in the window', async () => {
    const { app, stage } = await open();
    app.look = simple;
    flushSync();
    await calm();
    for (const cb of resized) cb();
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: 5, clientY: 5 }));
    app.screen = 'history';
    flushSync();
    await calm();
    app.answered = { calls: ['c1'], allow: true, text: 'Write a.txt' };
    flushSync();
    await calm();
    expect(stage()).toBeNull();
  });
});

describe('The arm over a window with no page in it', () => {
  it('measures nothing it does not find, and stays out', async () => {
    const s = await started(snapshot({ approvals: [approval(T1, [preview()])] }));
    s.app.screen = 'history';
    const shown = render(StageLayer, { app: s.app, scrolled: 0, scrollNow: () => 0, onopen: () => undefined });
    await calm();
    for (const cb of resized) cb();
    await calm();
    expect(shown.target.querySelector('[data-testid="stage"]')).not.toBeNull();
    s.app.screen = 'status';
    flushSync();
    await calm();
    expect(shown.target.querySelector<HTMLElement>('.tag')?.hidden).toBe(true);
    s.app.screen = 'approvals';
    flushSync();
    await calm();
    s.app.approvals = [];
    flushSync();
    await calm();
    expect(shown.target.querySelector<HTMLElement>('.tag')?.hidden).toBe(true);
  });

  it('is taken down while it is about to take an answered card away', async () => {
    const s = await started(snapshot({ approvals: [approval(T1, [preview()])] }));
    s.app.screen = 'approvals';
    const card = document.createElement('div');
    card.dataset['call'] = 'c1';
    document.body.appendChild(card);
    const shown = render(StageLayer, { app: s.app, scrolled: 0, scrollNow: () => 0, onopen: () => undefined });
    await calm();
    s.app.approvals = [];
    s.app.answered = { calls: ['c1'], allow: true, text: 'Write a.txt' };
    flushSync();
    shown.destroy();
    await calm();
    expect(shown.target.querySelector('[data-testid="stage"]')).toBeNull();
  });

  it('is taken down before its next measure without a failure', async () => {
    const s = await started(snapshot({ approvals: [approval(T1, [preview()])] }));
    const shown = render(StageLayer, { app: s.app, scrolled: 0, scrollNow: () => 0, onopen: () => undefined });
    await calm();
    for (const cb of resized) cb();
    shown.destroy();
    await calm();
    expect(shown.target.querySelector('[data-testid="stage"]')).toBeNull();
  });
});

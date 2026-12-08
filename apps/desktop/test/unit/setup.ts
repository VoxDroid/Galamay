// Test setup: a controllable IntersectionObserver (jsdom has none), so tests
// decide when an element counts as on screen.
import { afterEach } from 'vitest';
import { setPathStyle } from '../../src/lib/text.ts';

type Callback = (entries: { isIntersecting: boolean; target: Element }[]) => void;

export const observed: { node: Element; cb: Callback; disconnected: boolean }[] = [];

class FakeIntersectionObserver {
  private readonly cb: Callback;
  private entries: { node: Element; cb: Callback; disconnected: boolean }[] = [];
  constructor(cb: Callback) {
    this.cb = cb;
  }
  observe(node: Element): void {
    const e = { node, cb: this.cb, disconnected: false };
    this.entries.push(e);
    observed.push(e);
  }
  disconnect(): void {
    for (const e of this.entries) e.disconnected = true;
  }
  unobserve(): void {}
  takeRecords(): [] {
    return [];
  }
}

// jsdom does not scroll.
Element.prototype.scrollTo = function scrollTo(): void {};
Element.prototype.scrollIntoView = function scrollIntoView(): void {};

Object.defineProperty(globalThis, 'IntersectionObserver', { value: FakeIntersectionObserver, writable: true });

/** Marks every observed element as on screen. */
export function showAll(): void {
  for (const e of observed) {
    if (!e.disconnected) e.cb([{ isIntersecting: true, target: e.node }]);
  }
}

afterEach(() => {
  observed.length = 0;
  document.body.replaceChildren();
  setPathStyle('posix');
});

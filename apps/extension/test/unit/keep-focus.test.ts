// @vitest-environment jsdom
// The focus never stays on the page body after a control goes away.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { KEEP_FOCUS_MS, keepFocus } from '../../src/ui/lib/keep-focus.ts';

let stop: () => void;
const el = (id: string): HTMLElement => document.getElementById(id) as HTMLElement;
/** Lets the watcher hear of a change and look. */
async function pass(): Promise<void> {
  await Promise.resolve();
  vi.advanceTimersByTime(KEEP_FOCUS_MS);
}

beforeEach(() => {
  vi.useFakeTimers();
  const page = document.createElement('main');
  for (const [tag, id] of [['h1', 'h'], ['button', 'a'], ['button', 'b']] as const) page.append(Object.assign(document.createElement(tag), { id, textContent: id }));
  const root = Object.assign(document.createElement('div'), { id: 'root' });
  root.append(page);
  document.body.replaceChildren(root);
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  stop = keepFocus(el('root'));
});
afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.restoreAllMocks();
  document.body.replaceChildren();
});

describe('keepFocus', () => {
  it('goes to the heading when the control with the focus is gone', async () => {
    el('a').focus();
    el('a').remove();
    await pass();
    expect(document.activeElement).toBe(el('h'));
    // Once there, a later change takes it nowhere.
    el('b').remove();
    await pass();
    expect(document.activeElement).toBe(el('h'));
  });

  it('comes back to a control that was switched off for a moment', async () => {
    const a = el('a') as HTMLButtonElement;
    a.focus();
    a.disabled = true;
    a.blur();
    await pass();
    expect(document.activeElement).toBe(document.body);
    a.disabled = false;
    await pass();
    expect(document.activeElement).toBe(a);
  });

  it('leaves the focus where a screen put it, or where the user let it go', async () => {
    el('a').focus();
    el('a').remove();
    el('b').focus();
    await pass();
    expect(document.activeElement).toBe(el('b'));
    el('b').blur();
    el('b').remove();
    await pass();
    expect(document.activeElement).toBe(document.body);
  });

  it('does nothing on a page without a heading, and once it is stopped', async () => {
    el('h').remove();
    el('a').focus();
    el('a').remove();
    await pass();
    expect(document.activeElement).toBe(document.body);
    stop();
    el('b').focus();
    el('b').remove();
    await pass();
    expect(document.activeElement).toBe(document.body);
  });
});

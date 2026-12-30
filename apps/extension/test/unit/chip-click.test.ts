// @vitest-environment jsdom
/**
 * The chip as the user can press it: it opens the side panel (or says where
 * it is, in Firefox), and while a task goes on its Stop stops it. Only the
 * user's own click counts, and nothing of the user's computer is on it.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HINT_MS, StatusChip, chipWordFor } from '../../src/content/chip.ts';
import { CLICK_ICON_WORDS } from '../../src/shared/activity.ts';
import { CHIP_WORDS, OPEN_PANEL, parseBgToContent, type ChipWord } from '../../src/shared/internal.ts';
import { chipLine, chipWord, deliver, init, posted, startContent, stopContent, tick, userClick, world } from './content-world.ts';

function captureRoots(): ShadowRoot[] {
  const roots: ShadowRoot[] = [];
  const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, opts: ShadowRootInit) {
    const root = Reflect.apply(original as (opts: ShadowRootInit) => ShadowRoot, this, [opts]);
    roots.push(root);
    return root;
  });
  return roots;
}

const part = (roots: ShadowRoot[], selector: string): HTMLElement => roots[0]?.querySelector(selector) as HTMLElement;
const press = (el: Element, button = 0): MouseEvent => {
  const e = new MouseEvent('click', { bubbles: true, cancelable: true, button });
  el.dispatchEvent(e);
  return e;
};

describe('the chip as a button', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
    document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
  });

  const chip = (trusted = true, opens = true) => {
    const roots = captureRoots();
    const onOpen = vi.fn();
    const onStop = vi.fn();
    const c = new StatusChip(window, { onOpen: opens ? onOpen : undefined, onStop, isTrusted: () => trusted });
    return { roots, c, onOpen, onStop };
  };

  it('is named for a screen reader, and at rest shows the mark alone', () => {
    const { roots, c } = chip();
    c.show('idle');
    expect(part(roots, '.open').textContent).toBe('Galamay idle');
    expect(part(roots, '.chip').hasAttribute('data-rest')).toBe(true);
    expect(part(roots, '.open').getAttribute('type')).toBe('button');
    expect(part(roots, '.open').title).toBe('Open the Galamay side panel');
    c.show('working');
    expect(part(roots, '.chip').hasAttribute('data-rest')).toBe(false);
  });

  it('is hidden while Galamay is off', () => {
    const { roots, c } = chip();
    c.show('off');
    expect(part(roots, '.chip').hidden).toBe(true);
    c.show('not in use');
    expect(part(roots, '.chip').hidden).toBe(false);
  });

  it('has Stop while a task goes on, also while the site needs the user', () => {
    const { roots, c, onStop, onOpen } = chip();
    const live: ChipWord[] = ['working', 'needs approval', 'paused'];
    for (const w of CHIP_WORDS) {
      c.show(w);
      expect(part(roots, '.stop').hidden).toBe(!live.includes(w));
    }
    c.show('working');
    c.siteState('captcha');
    expect(part(roots, '.stop').hidden).toBe(false);
    press(part(roots, '.stop'));
    expect(onStop).toHaveBeenCalledTimes(1);
    expect(onOpen).not.toHaveBeenCalled();
    expect(part(roots, '.stop').textContent).toBe('Stop');
    expect(chipWordFor('done', 'captcha')).toBe('needs you');
  });

  it('counts only the user\'s own click with the primary button, and keeps the page out of it', () => {
    const own = chip();
    own.c.show('working');
    press(part(own.roots, '.open'));
    press(part(own.roots, '.open'), 1);
    expect(own.onOpen).toHaveBeenCalledTimes(1);
    const page = vi.fn();
    document.documentElement.addEventListener('click', page);
    document.documentElement.addEventListener('keydown', page);
    document.documentElement.addEventListener('mousedown', page);
    const click = press(part(own.roots, '.open'));
    expect(click.defaultPrevented).toBe(true);
    part(own.roots, '.open').dispatchEvent(new KeyboardEvent('keydown', { key: 'a', bubbles: true }));
    // The focus stays where the user is typing.
    const down = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    part(own.roots, '.open').dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    expect(page).not.toHaveBeenCalled();
    own.c.dispose();
    document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
    vi.restoreAllMocks();
    const made = chip(false);
    made.c.show('working');
    press(part(made.roots, '.open'));
    press(part(made.roots, '.stop'));
    expect(made.onOpen).not.toHaveBeenCalled();
    expect(made.onStop).not.toHaveBeenCalled();
  });

  it('takes an event made by a script for what it is, without a stand-in', () => {
    const roots = captureRoots();
    const onStop = vi.fn();
    const c = new StatusChip(window, { onStop });
    c.show('working');
    press(part(roots, '.stop'));
    expect(onStop).not.toHaveBeenCalled();
  });

  it('says to click the toolbar button where no page can open the panel, for a while', async () => {
    vi.useFakeTimers();
    const { roots, c } = chip(true, false);
    c.show('idle');
    expect(part(roots, '.open').title).toBe(CLICK_ICON_WORDS);
    press(part(roots, '.open'));
    expect(part(roots, '.live').textContent).toBe(CLICK_ICON_WORDS);
    expect(part(roots, '.live').hidden).toBe(false);
    await vi.advanceTimersByTimeAsync(HINT_MS - 1);
    press(part(roots, '.open'));
    await vi.advanceTimersByTimeAsync(HINT_MS - 1);
    expect(part(roots, '.live').hidden).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(part(roots, '.live').hidden).toBe(true);
    press(part(roots, '.open'));
    c.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('says to open the app while it is away', () => {
    const { roots, c } = chip();
    c.show('not connected');
    expect(part(roots, '.live').textContent).toBe('Open the Galamay app.');
    c.show('idle');
    expect(part(roots, '.live').hidden).toBe(true);
  });

  it('says to pair or to update where opening the app would not help', () => {
    const { roots, c } = chip();
    const line = (): string | null => part(roots, '.live').textContent;
    c.show('not connected', null, 'pair');
    expect(line()).toBe('Pair with the Galamay app.');
    c.show('not connected', null, 'update');
    expect(line()).toBe('Galamay needs an update.');
    c.show('not connected');
    expect(line()).toBe('Open the Galamay app.');
    // Once the app is there nothing of it stays.
    c.show('idle', null, 'pair');
    expect(part(roots, '.live').hidden).toBe(true);
  });

  it('shows the counts of the to-do list, never words of it', () => {
    const { roots, c } = chip();
    c.show('working', { done: 3, total: 7 });
    expect(part(roots, '.count').textContent).toBe('3 of 7');
    expect(part(roots, '.count').hidden).toBe(false);
    c.show('idle');
    expect(part(roots, '.count').hidden).toBe(true);
    c.show('paused', { done: 1, total: 2 });
    c.extensionGone();
    expect(part(roots, '.count').hidden).toBe(true);
    expect(part(roots, '.stop').hidden).toBe(true);
  });
});

describe('the chip on a chat page', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    world.firefox = false;
  });
  afterEach(() => {
    stopContent();
    vi.useRealTimers();
    world.firefox = false;
  });

  const open = async (word = 'working'): Promise<void> => {
    await startContent();
    deliver(init());
    await tick(50);
    deliver({ k: 'chip', word, count: { done: 1, total: 3 } });
  };

  it('asks the background to open the side panel, with the click', async () => {
    await open();
    userClick('.open');
    expect(world.messages).toEqual([OPEN_PANEL]);
    expect(chipWord()).toBe('working');
  });

  it.each(['throws', 'refused'] as const)('does nothing more where the extension is gone (%s)', async (how) => {
    await open();
    world.sendFails = how;
    userClick('.open');
    await tick();
    expect(chipWord()).toBe('working');
  });

  it('posts Stop for its tab', async () => {
    await open();
    userClick('.stop');
    expect(posted('stop')).toEqual([{ k: 'stop' }]);
  });

  it('hands what the background says is needed to the chip, and takes no other word for it', async () => {
    await open();
    deliver({ k: 'chip', word: 'not connected', need: 'pair' });
    expect(chipLine()).toBe('Pair with the Galamay app.');
    deliver({ k: 'chip', word: 'not connected', need: 'update' });
    expect(chipLine()).toBe('Galamay needs an update.');
    expect(parseBgToContent({ k: 'chip', word: 'not connected', need: 'update' })).toEqual({ k: 'chip', word: 'not connected', need: 'update' });
    expect(parseBgToContent({ k: 'chip', word: 'not connected', need: 'anything' })).toBeNull();
  });

  it('says where the panel is in Firefox and sends nothing', async () => {
    world.firefox = true;
    await open('idle');
    userClick('.open');
    expect(world.messages).toEqual([]);
    expect(chipLine()).toBe(CLICK_ICON_WORDS);
  });
});

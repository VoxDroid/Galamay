// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { StatusChip, chipStyles, isChipWord } from '../../src/content/chip.ts';
import { CHIP_WORDS, parseBgToContent } from '../../src/shared/internal.ts';

/** Captures the closed shadow root the chip creates. A page cannot do this: it runs in another world. */
function captureRoots(): ShadowRoot[] {
  const roots: ShadowRoot[] = [];
  const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(original as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    roots.push(root);
    return root;
  });
  return roots;
}

afterEach(() => {
  vi.restoreAllMocks();
  document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
});

describe('status chip', () => {
  it('knows exactly four words', () => {
    expect([...CHIP_WORDS]).toEqual(['idle', 'working', 'needs approval', 'paused']);
    for (const w of CHIP_WORDS) expect(isChipWord(w)).toBe(true);
    for (const w of ['', 'Idle', 'done', 'C:/Users/me/secret.txt', 42, null, undefined, { toString: () => 'idle' }]) {
      expect(isChipWord(w)).toBe(false);
    }
  });

  it('refuses any other chip message from the background', () => {
    expect(parseBgToContent({ k: 'chip', word: 'working' })).toEqual({ k: 'chip', word: 'working' });
    expect(parseBgToContent({ k: 'chip', word: 'moved report.pdf' })).toBeNull();
    expect(parseBgToContent({ k: 'chip', word: ['idle'] })).toBeNull();
    expect(parseBgToContent({ k: 'chip' })).toBeNull();
  });

  it('shows one word in a closed shadow root and nothing in the page DOM', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    expect(chip.show('needs approval')).toBe(true);
    const host = document.documentElement.lastElementChild as HTMLElement;
    expect(host.shadowRoot).toBeNull();
    expect(host.attributes).toHaveLength(0);
    expect(host.textContent).toBe('');
    expect(roots).toHaveLength(1);
    expect(roots[0]?.mode).toBe('closed');
    expect(roots[0]?.querySelector('.chip')?.textContent).toBe('needs approval');
    chip.dispose();
  });

  it('never puts anything but a chip word into the page', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    for (const bad of ['C:/Users/me/Documents/taxes.pdf', '<img src=x onerror=alert(1)>', 'needs approval ', 'paused\nsecret']) {
      expect(chip.show(bad)).toBe(false);
    }
    expect(roots[0]?.querySelector('.chip')?.textContent).toBe('working');
    expect(document.documentElement.textContent).not.toContain('taxes');
    chip.dispose();
  });

  it('puts itself back when the page removes it', async () => {
    const chip = new StatusChip(window);
    chip.show('idle');
    const host = document.documentElement.lastElementChild as HTMLElement;
    host.remove();
    await new Promise((r) => setTimeout(r, 0));
    expect(host.parentNode).toBe(document.documentElement);
    chip.dispose();
    expect(host.isConnected).toBe(false);
  });

  it('scopes the design tokens to the chip, not to the page root', () => {
    const css = chipStyles();
    expect(css).not.toMatch(/:root\b/);
    expect(css).toContain('.chip {');
    expect(css).toContain('--color-text');
    expect(css).toMatch(/:host\s*\{[^}]*all: initial !important/);
  });
});

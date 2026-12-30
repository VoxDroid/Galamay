// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CHIP_LOOK, CHIP_TOP_MAX, StatusChip, chipStyles, chipTopBelow, chipTopFrom, isChipWord } from '../../src/content/chip.ts';
import { CHIP_WORDS, parseBgToContent } from '../../src/shared/internal.ts';
import { CHIP_FONT_FAMILY, CHIP_FONT_PATH } from '../../src/shared/assets.ts';
import { FILE_WAITING_WORDS } from '../../src/shared/activity.ts';
import { CHIP_GLYPHS } from '../../src/generated/chip-glyphs.ts';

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
  it('says when a file the user attached keeps it waiting, and why', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.fileWaiting(true);
    expect(roots).toHaveLength(0);
    const word = (): string | null | undefined => roots[0]?.querySelector('.word')?.textContent;
    const line = (): string | null | undefined => roots[0]?.querySelector('.live:not([hidden])')?.textContent;
    chip.show('working');
    expect(word()).toBe('file waiting');
    expect(line()).toBe(FILE_WAITING_WORDS);
    // The site waiting for the user, and an approval, come first.
    chip.siteState('captcha');
    expect(word()).toBe('needs you');
    chip.siteState('ready');
    chip.show('needs approval');
    expect(word()).toBe('needs approval');
    chip.show('idle');
    expect(word()).toBe('file waiting');
    chip.fileWaiting(false);
    expect(word()).toBe('idle');
    expect(line()).toBeUndefined();
    chip.dispose();
  });

  it('knows exactly eleven words', () => {
    expect([...CHIP_WORDS]).toEqual(['idle', 'working', 'needs approval', 'paused', 'not sent', 'off', 'not in use', 'not connected', 'needs you', 'file waiting', 'done', 'failed']);
    for (const w of CHIP_WORDS) expect(isChipWord(w)).toBe(true);
    for (const w of ['', 'Idle', 'finished', 'C:/Users/me/secret.txt', 42, null, undefined, { toString: () => 'idle' }]) {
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
    expect(roots[0]?.querySelector('.word')?.textContent).toBe('needs approval');
    chip.dispose();
  });

  it('starts with the Galamay mark from the extension: a fixed 16 px box, empty alt text, inside the closed root', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window, { markUrls: { x1: 'chrome-extension://x/icons/galamay-16.png', x2: 'chrome-extension://x/icons/galamay-32.png' } });
    chip.show('idle');
    const mark = roots[0]?.querySelector('.open')?.firstElementChild;
    expect(mark?.tagName).toBe('IMG');
    expect(mark?.getAttribute('alt')).toBe('');
    expect(mark?.getAttribute('aria-hidden')).toBe('true');
    expect([mark?.getAttribute('width'), mark?.getAttribute('height')]).toEqual(['16', '16']);
    expect(mark?.getAttribute('src')).toBe('chrome-extension://x/icons/galamay-16.png');
    expect(mark?.getAttribute('srcset')).toBe('chrome-extension://x/icons/galamay-16.png 1x, chrome-extension://x/icons/galamay-32.png 2x');
    expect(roots[0]?.querySelector('.word')?.textContent).toBe('idle');
    expect(document.querySelectorAll('img')).toHaveLength(0);
    chip.dispose();
  });

  it('sits where the site asks: a top of 68 is the chip\'s own top; with none, nothing is set', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window, { top: 68 });
    chip.show('idle');
    const el = roots[0]?.querySelector<HTMLElement>('.chip');
    expect(el?.style.getPropertyValue('--gm-chip-top')).toBe('68px');
    expect(chipStyles()).toContain('top: var(--gm-chip-top, var(--gm-space-4));');
    chip.dispose();
    document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
    for (const options of [{}, { top: undefined }]) {
      const plain = new StatusChip(window, options);
      plain.show('idle');
      const last = roots[roots.length - 1]?.querySelector<HTMLElement>('.chip');
      expect(last?.getAttribute('style')).toBeNull();
      expect(last?.style.getPropertyValue('--gm-chip-top')).toBe('');
      plain.dispose();
    }
  });

  it('moves just below a notice of the site it would cover, and back when the notice goes', () => {
    vi.useFakeTimers();
    const roots = captureRoots();
    let there: Element | null = null;
    const chip = new StatusChip(window, { top: 72, avoid: () => there });
    chip.show('idle');
    const el = roots[0]?.querySelector<HTMLElement>('.chip');
    if (!el) throw new Error('no chip');
    el.getBoundingClientRect = () => new DOMRect(780, Number.parseInt(el.style.getPropertyValue('--gm-chip-top'), 10), 340, 28);
    const top = (): string => el.style.getPropertyValue('--gm-chip-top');
    const banner = document.createElement('div');
    document.body.append(banner);
    let y = 20;
    banner.getBoundingClientRect = () => new DOMRect(719, y, 768, 72);
    there = banner;
    chip.siteState('message_cap');
    expect(top()).toBe('100px');
    // The banner slides in: read once more when it has settled.
    y = 52;
    vi.advanceTimersByTime(500);
    expect(top()).toBe('132px');
    // The same state again does not make it jump back.
    chip.siteState('message_cap');
    chip.show('working');
    expect(top()).toBe('132px');
    there = null;
    chip.siteState('ready');
    expect(top()).toBe('72px');
    // A button the site draws late is seen as well.
    vi.advanceTimersByTime(60_000);
    there = banner;
    chip.keepClear();
    expect(top()).toBe('132px');
    there = null;
    chip.keepClear();
    expect(top()).toBe('72px');
    there = banner;
    chip.keepClear();
    chip.dispose();
    vi.useRealTimers();
  });

  it('stays in its place for a notice elsewhere, a tall one, or one that would push it too far down', () => {
    const at = { left: 780, right: 1120, top: 72, bottom: 100 };
    expect(chipTopBelow(at, { left: 719, right: 1487, top: 52, bottom: 123.2 })).toBe(132);
    expect(chipTopBelow(at, { left: 719, right: 1487, top: 700, bottom: 760 })).toBeNull();
    expect(chipTopBelow(at, { left: 0, right: 780, top: 52, bottom: 124 })).toBeNull();
    expect(chipTopBelow(at, { left: 0, right: 1900, top: 0, bottom: 900 })).toBeNull();
    expect(chipTopBelow(at, { left: 0, right: 0, top: 80, bottom: 80 })).toBeNull();
    expect(chipTopBelow({ ...at, top: 390, bottom: 418 }, { left: 719, right: 1487, top: 380, bottom: 440 })).toBeNull();
  });

  it('takes only a finite top from 0 to 400, else the usual place', () => {
    expect(chipTopFrom(0)).toBe(0);
    expect(chipTopFrom(68)).toBe(68);
    expect(chipTopFrom(CHIP_TOP_MAX)).toBe(400);
    for (const bad of [-1, 401, Number.NaN, Number.POSITIVE_INFINITY, '68', null, undefined, {}]) expect(chipTopFrom(bad)).toBeNull();
    const roots = captureRoots();
    const chip = new StatusChip(window, { top: 9000 });
    chip.show('idle');
    expect(roots[0]?.querySelector<HTMLElement>('.chip')?.getAttribute('style')).toBeNull();
    chip.dispose();
  });

  it('never puts anything but a chip word into the page', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    for (const bad of ['C:/Users/me/Documents/taxes.pdf', '<img src=x onerror=alert(1)>', 'needs approval ', 'paused\nsecret']) {
      expect(chip.show(bad)).toBe(false);
    }
    expect(roots[0]?.querySelector('.word')?.textContent).toBe('working');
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
    expect(css).toContain('--gm-text:');
    expect(css).toContain('--gm-status-approval-bg:');
    // Dark follows the browser, inside the chip only.
    expect(css).toMatch(/@media \(prefers-color-scheme: dark\)\s*\{\s*\.chip:not\(\[data-theme\]\)/);
    expect(css).toMatch(/:host\s*\{[^}]*all: initial !important/);
    // The word is set in the chip's own font family, which only the chip registers.
    expect(css).toContain(`'${CHIP_FONT_FAMILY}'`);
  });

  it('takes the pointer on the chip alone: the host lets every click through', () => {
    const css = chipStyles().replace(/\/\*[\s\S]*?\*\//g, '');
    expect(/:host \{[^}]*\}/.exec(css)?.[0]).toContain('pointer-events: none !important;');
    expect(/\n\.chip \{[^}]*all: initial[^}]*\}/.exec(css)?.[0]).toContain('pointer-events: auto;');
    // Only the chip turns it on again.
    expect(css.match(/pointer-events: auto/g)).toHaveLength(1);
    // Every part that resets with `all: initial` takes the status colour back.
    for (const part of ['.glyph', '.word', '.count', '.live']) expect(css).toMatch(new RegExp(`\\${part} \\{[^}]*color: inherit`));
  });

  it('draws the glyph and the word of each state, with its palette', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    const seen = new Set<string>();
    for (const w of CHIP_WORDS) {
      chip.show(w);
      const el = roots[0]?.querySelector('.chip');
      const d = el?.querySelector('svg path')?.getAttribute('d') ?? '';
      expect(el?.getAttribute('data-palette')).toBe(CHIP_LOOK[w].palette);
      expect(d).toBe(CHIP_GLYPHS[CHIP_LOOK[w].glyph]);
      expect(el?.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true');
      expect(el?.querySelector('.word')?.textContent).toBe(w);
      seen.add(d);
    }
    expect(seen.size).toBe(6);
    chip.dispose();
  });

  it('registers its font from the given extension URL once, under its own family name', () => {
    const added: Array<{ family: string; src: string }> = [];
    class FakeFace {
      family: string;
      src: string;
      constructor(family: string, src: string) {
        this.family = family;
        this.src = src;
      }
      load(): Promise<this> {
        return Promise.resolve(this);
      }
    }
    vi.stubGlobal('FontFace', FakeFace);
    Object.defineProperty(document, 'fonts', { configurable: true, value: { add: (f: FakeFace) => added.push(f) } });
    const url = 'chrome-extension://abc/fonts/atkinson-hyperlegible-next/AtkinsonHyperlegibleNext-VF.woff2';
    const chip = new StatusChip(window, { fontUrl: url });
    chip.show('idle');
    chip.show('working');
    expect(added).toEqual([{ family: CHIP_FONT_FAMILY, src: `url("${url}") format("woff2")` }]);
    chip.dispose();
    vi.unstubAllGlobals();
    Reflect.deleteProperty(document, 'fonts');
  });

  it('loads only the font the manifest exposes', () => {
    expect(CHIP_FONT_PATH).toMatch(/^fonts\/atkinson-hyperlegible-next\/[A-Za-z-]+\.woff2$/);
  });
});

describe('the Galamay mark in chat pages', () => {
  /** The chunk types of a PNG, in order. */
  const chunks = (png: Buffer): string[] => {
    const out: string[] = [];
    for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) out.push(png.toString('latin1', at + 4, at + 8));
    return out;
  };

  it('the 16 and 32 px icons the chips load carry only what draws them: no text, time, EXIF, offset or resolution', async () => {
    const { readFileSync } = await import('node:fs');
    const { join } = await import('node:path');
    const { CHIP_MARK_PATHS } = await import('../../src/shared/assets.ts');
    const { PNG_KEPT_CHUNKS } = await import('../../scripts/sync-assets.ts');
    for (const file of [CHIP_MARK_PATHS.x1, CHIP_MARK_PATHS.x2]) {
      const png = readFileSync(join(import.meta.dirname, '../../src/generated/public', file));
      const types = chunks(png);
      expect(types[0]).toBe('IHDR');
      expect(types.at(-1)).toBe('IEND');
      for (const t of types) expect(PNG_KEPT_CHUNKS).toContain(t);
      for (const t of ['tEXt', 'iTXt', 'zTXt', 'tIME', 'eXIf', 'oFFs', 'pHYs']) expect(types).not.toContain(t);
    }
  });

  it('dropping chunks keeps the image itself byte for byte', async () => {
    const { readFileSync } = await import('node:fs');
    const { join } = await import('node:path');
    const { pngDrawingOnly } = await import('../../scripts/sync-assets.ts');
    const source = readFileSync(join(import.meta.dirname, '../../../../design/icon/out/galamay-16.png'));
    const kept = pngDrawingOnly(source);
    const idat = (png: Buffer): Buffer => {
      for (let at = 8; at < png.length; at += 12 + png.readUInt32BE(at)) {
        if (png.toString('latin1', at + 4, at + 8) === 'IDAT') return png.subarray(at, at + 12 + png.readUInt32BE(at));
      }
      throw new Error('no IDAT');
    };
    expect(idat(kept).equals(idat(source))).toBe(true);
    expect(() => pngDrawingOnly(Buffer.from('not a png'))).toThrow();
  });
});

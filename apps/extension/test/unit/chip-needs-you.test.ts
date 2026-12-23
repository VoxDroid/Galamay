// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { CHIP_LOOK, CHIP_TOP_MAX, StatusChip, chipStyles, chipWordFor } from '../../src/content/chip.ts';
import { NEEDS_YOU_WORDS, needsYouWords, RELOAD_WORDS } from '../../src/shared/activity.ts';
import { ADAPTER_STATES, type AdapterState } from '../../src/shared/protocol.ts';
import { CHIP_WORDS, parseBgToContent, type ChipWord } from '../../src/shared/internal.ts';
import { adapterStateText } from '../../src/ui/lib/text.ts';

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

const WORDS = {
  captcha: 'The site is checking that you are a person',
  needs_user: 'The site is asking something',
  message_cap: "The site's message limit is reached",
  signed_out: 'Signed out of the site',
} as const;
const NEEDING = Object.keys(WORDS) as Array<keyof typeof WORDS>;

/** The chip's pieces as the page shows them. */
function parts(root: ShadowRoot | undefined): { word: string; palette: string | null; live: string; liveHidden: boolean; noteHidden: boolean } {
  const chip = root?.querySelector('.chip');
  const live = chip?.querySelector<HTMLElement>('.live');
  return {
    word: chip?.querySelector('.word')?.textContent ?? '',
    palette: chip?.getAttribute('data-palette') ?? null,
    live: live?.textContent ?? '',
    liveHidden: live?.hidden !== false,
    noteHidden: chip?.querySelector<HTMLElement>('.note')?.hidden !== false,
  };
}

describe('the chip when the extension is gone from an open page', () => {
  it.each(['idle', 'working', 'needs approval', 'paused', 'not connected'] as const)('stays after `%s` and says to reload the page', (word) => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show(word);
    chip.siteState('captcha');
    chip.fileWaiting(true);
    chip.activity({ kind: 'running', call: 'fs.list' });
    chip.extensionGone();
    expect(parts(roots[0])).toEqual({ word: 'not connected', palette: 'paused', live: RELOAD_WORDS, liveHidden: false, noteHidden: true });
    chip.dispose();
  });

  it.each(['off', 'not in use', null] as const)('goes away after `%s`: Galamay was not used there', (word) => {
    const chip = new StatusChip(window);
    if (word !== null) chip.show(word);
    chip.extensionGone();
    expect(document.documentElement.children).toHaveLength(2);
  });
});

describe('the chip says when the site needs the user', () => {
  it('keeps the four reasons in one table, in these words', () => {
    expect({ ...NEEDS_YOU_WORDS }).toEqual(WORDS);
    for (const s of ADAPTER_STATES) {
      expect(needsYouWords(s)).toBe(NEEDING.includes(s as keyof typeof WORDS) ? WORDS[s as keyof typeof WORDS] : null);
    }
    expect(needsYouWords(null)).toBeNull();
    expect(needsYouWords('constructor' as AdapterState)).toBeNull();
  });

  it('has the word `needs you` with the look of paused', () => {
    expect(CHIP_WORDS).toContain('needs you');
    expect(CHIP_LOOK['needs you']).toEqual(CHIP_LOOK.paused);
    expect(parseBgToContent({ k: 'chip', word: 'needs you' })).toEqual({ k: 'chip', word: 'needs you' });
  });

  it.each(NEEDING)('shows the word and the reason for %s, over idle, working and paused', (state) => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    for (const bg of ['idle', 'working', 'paused'] as const) {
      chip.siteState('ready');
      chip.show(bg);
      chip.siteState(state);
      const p = parts(roots[0]);
      expect(p.word).toBe('needs you');
      expect(p.palette).toBe('paused');
      expect(p.live).toBe(WORDS[state]);
      expect(p.liveHidden).toBe(false);
    }
    chip.dispose();
  });

  it('puts its reason in place of the background\'s line, and the slim line goes while it shows', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    chip.activity({ kind: 'running', call: 'fs.list' });
    expect(parts(roots[0]).live).toBe('Running: fs.list');
    expect(parts(roots[0]).noteHidden).toBe(false);
    chip.siteState('captcha');
    expect(parts(roots[0])).toMatchObject({ word: 'needs you', live: WORDS.captcha, liveHidden: false, noteHidden: true });
    // The background's line goes on changing underneath: not shown while the site needs the user.
    chip.activity({ kind: 'running', call: 'fs.read' });
    expect(parts(roots[0]).live).toBe(WORDS.captcha);
    chip.dispose();
  });

  it('puts the earlier word and line back when the state leaves', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    chip.activity({ kind: 'ai' });
    const before = parts(roots[0]);
    expect(before).toMatchObject({ word: 'working', palette: 'running', live: 'Waiting for the AI' });
    for (const state of NEEDING) {
      chip.siteState(state);
      expect(parts(roots[0]).word).toBe('needs you');
      chip.siteState('busy');
      expect(parts(roots[0])).toEqual(before);
    }
    // From one reason to another: the new reason.
    chip.siteState('captcha');
    chip.siteState('signed_out');
    expect(parts(roots[0])).toMatchObject({ word: 'needs you', live: WORDS.signed_out });
    chip.siteState('ready');
    expect(parts(roots[0])).toEqual(before);
    // With no line from the background, none is left behind.
    chip.activity(null);
    chip.siteState('needs_user');
    chip.siteState('ready');
    expect(parts(roots[0])).toMatchObject({ word: 'working', live: '', liveHidden: true });
    chip.dispose();
  });

  it('follows a change of the background\'s word while the site needs the user', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    chip.siteState('message_cap');
    chip.show('working');
    expect(parts(roots[0]).word).toBe('needs you');
    chip.show('paused');
    chip.siteState('ready');
    expect(parts(roots[0]).word).toBe('paused');
    chip.dispose();
  });

  it('leaves the words that matter more alone: needs approval, not sent, off, not in use, not connected', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    for (const bg of ['needs approval', 'not sent', 'off', 'not in use', 'not connected'] as const) {
      chip.show(bg);
      for (const state of NEEDING) {
        chip.siteState(state);
        const p = parts(roots[0]);
        expect(p.word).toBe(bg);
        expect(p.live).not.toBe(WORDS[state]);
      }
      chip.siteState('ready');
    }
    // Needs approval keeps its own line from the background.
    chip.show('needs approval');
    chip.activity({ kind: 'approval' });
    chip.siteState('captcha');
    expect(parts(roots[0])).toMatchObject({ word: 'needs approval', live: 'Waiting for your answer' });
    chip.dispose();
  });

  it('chooses the word the same way for every pair', () => {
    const yields: ChipWord[] = ['idle', 'working', 'paused'];
    for (const bg of CHIP_WORDS) {
      for (const state of [null, ...ADAPTER_STATES]) {
        const expected = yields.includes(bg) && state !== null && NEEDING.includes(state as keyof typeof WORDS) ? 'needs you' : bg;
        expect(chipWordFor(bg, state)).toBe(expected);
      }
    }
  });

  it('shows nothing before the background has given a word, then shows it at once', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.siteState('captcha');
    expect(document.documentElement.querySelector('div')).toBeNull();
    expect(roots).toHaveLength(0);
    chip.show('idle');
    expect(parts(roots[0])).toMatchObject({ word: 'needs you', live: WORDS.captcha });
    chip.dispose();
  });

  it('puts only fixed words into the page: the reasons are the table\'s, whatever the state says', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    chip.siteState('C:/Users/me/secret.txt' as AdapterState);
    expect(parts(roots[0])).toMatchObject({ word: 'idle', live: '', liveHidden: true });
    chip.dispose();
  });

  it('the side panel words the same four states with the same table', () => {
    for (const state of NEEDING) expect(adapterStateText(state)).toBe(WORDS[state]);
    expect(adapterStateText('ready')).toBe('Ready');
  });
});

describe('the chip fades and returns', () => {
  const fade = (root: ShadowRoot | undefined): string | null => root?.querySelector('.chip')?.getAttribute('data-fade') ?? null;
  const hover = (root: ShadowRoot | undefined): boolean => root?.querySelector('.chip')?.hasAttribute('data-hover') ?? false;
  /** What the browser fires when the chip's own animation is done. */
  const faded = (root: ShadowRoot | undefined): void => {
    root?.querySelector('.chip')?.dispatchEvent(new Event('animationend'));
  };
  const rect = (root: ShadowRoot | undefined): void => {
    const el = root?.querySelector<HTMLElement>('.chip');
    if (el) el.getBoundingClientRect = () => ({ left: 100, right: 200, top: 16, bottom: 36, width: 100, height: 20, x: 100, y: 16, toJSON: () => ({}) });
  };
  const move = (x: number, y: number): void => {
    window.dispatchEvent(new MouseEvent('pointermove', { clientX: x, clientY: y }));
  };

  it('starts the fade with its first word, restarts it (the twin animation) on each change of word, and not on the same word again', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    const first = fade(roots[0]);
    expect(first).toMatch(/^[ab]$/);
    chip.show('idle');
    expect(fade(roots[0])).toBe(first);
    chip.show('working');
    const second = fade(roots[0]);
    expect(second).not.toBe(first);
    chip.activity({ kind: 'ai' });
    expect(fade(roots[0])).toBe(second);
    chip.show('paused');
    expect(fade(roots[0])).toBe(first);
    chip.dispose();
  });

  it('counts the chip\'s own change to `needs you` and back as changes of word', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('working');
    const a = fade(roots[0]);
    chip.siteState('captcha');
    const b = fade(roots[0]);
    expect(b).not.toBe(a);
    chip.siteState('captcha');
    expect(fade(roots[0])).toBe(b);
    chip.siteState('ready');
    expect(fade(roots[0])).toBe(a);
    chip.dispose();
  });

  it('is full while the pointer is over the faded chip, and fades again once it leaves', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    rect(roots[0]);
    // Before the fade is over nothing watches the pointer.
    move(150, 20);
    expect(hover(roots[0])).toBe(false);
    faded(roots[0]);
    move(500, 20);
    expect(hover(roots[0])).toBe(false);
    move(150, 20);
    expect(hover(roots[0])).toBe(true);
    const during = fade(roots[0]);
    move(160, 25);
    expect(hover(roots[0])).toBe(true);
    move(500, 500);
    expect(hover(roots[0])).toBe(true);
    move(500, 20);
    expect(hover(roots[0])).toBe(false);
    expect(fade(roots[0])).not.toBe(during);
    // After the new fade is over the pointer is watched again.
    faded(roots[0]);
    move(150, 20);
    expect(hover(roots[0])).toBe(true);
    chip.dispose();
  });

  it('goes back to full on a change of word, also while the pointer is over it', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    rect(roots[0]);
    faded(roots[0]);
    move(150, 20);
    expect(hover(roots[0])).toBe(true);
    chip.show('working');
    expect(hover(roots[0])).toBe(false);
    // And the pointer is not watched until the next fade is over.
    move(150, 20);
    expect(hover(roots[0])).toBe(false);
    chip.dispose();
  });

  it('reads the chip\'s box only when the pointer is near the top, and stops watching when the chip goes', () => {
    const roots = captureRoots();
    const chip = new StatusChip(window);
    chip.show('idle');
    const el = roots[0]?.querySelector<HTMLElement>('.chip');
    const read = vi.fn(() => ({ left: 0, right: 10, top: 0, bottom: 10 }) as DOMRect);
    if (el) el.getBoundingClientRect = read;
    faded(roots[0]);
    move(5, CHIP_TOP_MAX + 200);
    expect(read).not.toHaveBeenCalled();
    move(5, 5);
    expect(read).toHaveBeenCalledTimes(1);
    chip.dispose();
    move(5, 5);
    expect(read).toHaveBeenCalledTimes(1);
  });

  it('has the rules in the stylesheet: solid look, shadow from the tokens, 55 percent after 4 s, the twin animations, hover, reduced motion', () => {
    const css = chipStyles().replace(/\/\*[\s\S]*?\*\//g, '');
    const chipRule = /\n\.chip \{[^}]*all: initial[^}]*\}/.exec(css)?.[0] ?? '';
    // Solid: the status background (every one is an opaque colour), never a see-through value.
    expect(chipRule).toContain('background: var(--st-bg);');
    expect(chipRule).toContain('box-shadow: var(--gm-elev-raised);');
    expect(css).toMatch(/--gm-elev-raised:/);
    for (const m of css.matchAll(/--gm-status-[a-z]+-bg:\s*([^;]+);/g)) expect(m[1]).toMatch(/^#[0-9A-Fa-f]{6}$/);
    for (const name of ['a', 'b']) {
      expect(css).toMatch(new RegExp(`\\.chip\\[data-fade='${name}'\\]\\s*\\{\\s*animation: gm-chip-fade-${name} 4200ms linear forwards;`));
      expect(css).toMatch(new RegExp(`@keyframes gm-chip-fade-${name} \\{\\s*0%,\\s*95\\.2% \\{\\s*opacity: 1;\\s*\\}\\s*100% \\{\\s*opacity: 0\\.55;`));
    }
    // 4 s of 4.2 s is 95.2 percent: the fade down takes the last 200 ms.
    expect(4000 / 4200).toBeCloseTo(0.952, 3);
    expect(css).toMatch(/\.chip\[data-fade\]\[data-hover\]\s*\{\s*animation: none;\s*opacity: 1;/);
    const reduced = /@media \(prefers-reduced-motion: reduce\) \{\s*\.chip\[data-fade='a'\][\s\S]*$/.exec(css)?.[0] ?? '';
    expect(reduced).toMatch(/gm-chip-fade-a 4000ms step-end forwards/);
    expect(reduced).toMatch(/gm-chip-fade-b 4000ms step-end forwards/);
    expect(reduced).toMatch(/\.chip\[data-fade\]\[data-hover\]\s*\{\s*animation: none;/);
    // Nothing in the chip's sheet moves it or times it by script.
    expect(css).not.toMatch(/transition:[^;]*opacity/);
  });
});

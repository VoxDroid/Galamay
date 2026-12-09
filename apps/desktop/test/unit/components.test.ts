import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import PathText from '../../src/lib/components/PathText.svelte';
import SafeText from '../../src/lib/components/SafeText.svelte';
import Chip from '../../src/lib/components/Chip.svelte';
import HoldButton from '../../src/lib/components/HoldButton.svelte';
import Confirm from '../../src/lib/components/Confirm.svelte';
import Glyph from '../../src/lib/components/Glyph.svelte';
import Alert from '../../src/lib/components/Alert.svelte';
import CopyButton from '../../src/lib/components/CopyButton.svelte';
import { COPIED_SHOWN_MS } from '../../src/lib/clipboard.ts';
import { GLYPHS } from '../../src/generated/glyphs.ts';
import { PATH_SHOWN_WHOLE, setPathStyle } from '../../src/lib/text.ts';
import { HOSTILE, buttonByText, byTestId, click, fakeClipboard, injected, render, settle } from './helpers.ts';

declare global {
  interface Window {
    __pwned?: number;
  }
}

describe('PathText', () => {
  it.each(Object.entries(HOSTILE))('renders %s as text only', (_name, value) => {
    const { target } = render(PathText, { value });
    expect(injected(target)).toEqual([]);
    expect(window.__pwned).toBeUndefined();
    const shown = byTestId(target, 'path').textContent;
    expect(shown).not.toMatch(/[\u{202A}-\u{202E}\u{2066}-\u{2069}\u{200B}\n]|\u{200D}/u);
  });

  it('shows HTML characters literally', () => {
    const { target } = render(PathText, { value: HOSTILE.html });
    expect(byTestId(target, 'path').textContent).toBe(HOSTILE.html);
  });

  it('cuts a 10,000-character path in the middle and can show it whole', () => {
    const { target } = render(PathText, { value: HOSTILE.longPath, max: 64 });
    const p = byTestId(target, 'path');
    expect(p.dataset['cut']).toBe('true');
    expect(Array.from(p.textContent)).toHaveLength(64);
    expect(p.textContent.endsWith('/final.txt')).toBe(true);
    expect(HOSTILE.longPath.length).toBe(10_008);
    click(buttonByText(target, 'Show all 10,008 characters'));
    expect(byTestId(target, 'path').textContent).toBe(HOSTILE.longPath);
    expect(byTestId(target, 'path').classList.contains('whole')).toBe(true);
    click(buttonByText(target, 'Show less'));
    expect(byTestId(target, 'path').dataset['cut']).toBe('true');
  });

  it('shows an ordinary path whole and cuts only a truly long one', () => {
    const to = 'C:/Users/Public/galamay-hands-on/Downloads/Text/Kelvin letter.txt';
    const whole = render(PathText, { value: to });
    expect(byTestId(whole.target, 'path').dataset['cut']).toBeUndefined();
    expect(byTestId(whole.target, 'path').textContent).toBe(to);
    const atLimit = `C:/${'a'.repeat(PATH_SHOWN_WHOLE - 3)}`;
    expect(byTestId(render(PathText, { value: atLimit }).target, 'path').dataset['cut']).toBeUndefined();
    const over = `${atLimit}b`;
    const cut = render(PathText, { value: over });
    expect(byTestId(cut.target, 'path').dataset['cut']).toBe('true');
    expect(Array.from(byTestId(cut.target, 'path').textContent)).toHaveLength(PATH_SHOWN_WHOLE);
    click(buttonByText(cut.target, `Show all ${String(PATH_SHOWN_WHOLE + 1)} characters`));
    expect(byTestId(cut.target, 'path').textContent).toBe(over);
  });

  it('isolates the direction of the path from the text around it', () => {
    const { target } = render(PathText, { value: HOSTILE.rtl });
    const p = byTestId(target, 'path');
    expect(p.classList.contains('untrusted-path')).toBe(true);
    expect(p.textContent).toContain('\\u{202E}');
  });
});

describe('SafeText', () => {
  it.each([HOSTILE.html, HOSTILE.script])('never turns %s into elements', (value) => {
    const { target } = render(SafeText, { value });
    expect(injected(target)).toEqual([]);
    expect(target.textContent).toContain(value);
  });

  it('keeps line breaks in prose, or flattens them on one line', () => {
    const multi = render(SafeText, { value: 'first\nsecond' });
    expect(multi.target.querySelector('.multi')?.textContent).toBe('first\nsecond');
    const flat = render(SafeText, { value: 'first\n\nsecond', oneLine: true });
    expect(flat.target.querySelector('.safe')?.textContent).toBe('first second');
  });

  it('cuts very long prose and shows it all on request', () => {
    const value = 'word '.repeat(400);
    const { target } = render(SafeText, { value, max: 100 });
    expect(Array.from(target.querySelector('.safe')?.textContent ?? '')).toHaveLength(100);
    click(buttonByText(target, 'Show all 2,000 characters'));
    expect(target.querySelector('.safe')?.textContent).toBe(value);
  });

  it('makes a right-to-left override visible', () => {
    const { target } = render(SafeText, { value: 'Rename to gpj.\u{202E}exe' });
    expect(target.textContent).toContain('\\u{202E}');
  });

  it('marks escapes in prose as the path box does, and only real ones', () => {
    const { target } = render(SafeText, { value: 'Rename a\\u{202E}b, c\u{200B}d and the file named \\u{41}' });
    const escs = [...target.querySelectorAll('.safe .esc')].map((e) => e.textContent);
    expect(escs).toEqual(['\\u{202E}', '\\u{200B}', '\\u{5C}']);
    expect(target.querySelector('.safe')?.textContent).toBe('Rename a\\u{202E}b, c\\u{200B}d and the file named \\u{5C}u{41}');
  });

  it('never cuts through an escape', () => {
    const value = `${'x'.repeat(8)}\u{202E}${'y'.repeat(20)}`;
    const { target } = render(SafeText, { value, max: 10 });
    expect(target.querySelector('.safe')?.textContent).toBe(`${'x'.repeat(8)}\\u{202E}\u{2026}`);
    expect(target.querySelector('.safe .esc')?.textContent).toBe('\\u{202E}');
  });
});

describe('Chip and Glyph', () => {
  it('always shows the word next to the glyph', () => {
    const { target } = render(Chip, { look: { palette: 'blocked', glyph: 'blocked', word: 'blocked' } });
    const chip = target.querySelector('.chip');
    expect(chip?.getAttribute('data-palette')).toBe('blocked');
    expect(chip?.textContent.trim()).toBe('blocked');
    expect(chip?.querySelector('svg')).not.toBeNull();
  });

  it('draws the 16 px drawing at 16 px and the full one above', () => {
    const small = render(Glyph, { name: 'done', size: 16 });
    expect(small.target.querySelector('path')?.getAttribute('d')).toBe(GLYPHS.done.d16);
    expect(small.target.querySelector('svg')?.getAttribute('aria-hidden')).toBe('true');
    const big = render(Glyph, { name: 'done', size: 24, label: 'done' });
    expect(big.target.querySelector('path')?.getAttribute('d')).toBe(GLYPHS.done.d);
    expect(big.target.querySelector('svg')?.getAttribute('aria-label')).toBe('done');
  });

  it('has every glyph in both drawings', () => {
    for (const [name, g] of Object.entries(GLYPHS)) {
      expect(g.d.length, name).toBeGreaterThan(10);
      expect(g.d16.length, name).toBeGreaterThan(10);
    }
  });
});

describe('HoldButton', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  const pointer = (el: Element, type: string): void => {
    const e = new MouseEvent(type, { bubbles: true, button: 0 });
    el.dispatchEvent(e);
    flushSync();
  };
  const key = (el: Element, type: string, k: string, repeat = false): void => {
    el.dispatchEvent(new KeyboardEvent(type, { key: k, bubbles: true, repeat }));
    flushSync();
  };

  it('never confirms on a click', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Delete', onconfirm, testid: 'hb' });
    click(byTestId(target, 'hb'));
    vi.advanceTimersByTime(2000);
    expect(onconfirm).not.toHaveBeenCalled();
    expect(byTestId(target, 'hb').textContent).toContain('Hold to delete');
  });

  it('confirms after a full hold and cancels when released early', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Delete', onconfirm, testid: 'hb' });
    const b = byTestId(target, 'hb');
    pointer(b, 'pointerdown');
    vi.advanceTimersByTime(300);
    pointer(b, 'pointerup');
    vi.advanceTimersByTime(1000);
    expect(onconfirm).not.toHaveBeenCalled();
    pointer(b, 'pointerdown');
    expect(b.classList.contains('holding')).toBe(true);
    vi.advanceTimersByTime(600);
    expect(onconfirm).toHaveBeenCalledTimes(1);
  });

  it('cancels when the pointer leaves', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Delete', onconfirm, testid: 'hb' });
    const b = byTestId(target, 'hb');
    pointer(b, 'pointerdown');
    vi.advanceTimersByTime(200);
    pointer(b, 'pointerleave');
    vi.advanceTimersByTime(1000);
    expect(onconfirm).not.toHaveBeenCalled();
  });

  it('needs Enter held, not pressed', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Replace file', onconfirm, testid: 'hb' });
    const b = byTestId(target, 'hb');
    key(b, 'keydown', 'Enter');
    key(b, 'keyup', 'Enter');
    vi.advanceTimersByTime(1000);
    expect(onconfirm).not.toHaveBeenCalled();
    key(b, 'keydown', 'Enter');
    vi.advanceTimersByTime(200);
    key(b, 'keydown', 'Enter', true);
    vi.advanceTimersByTime(400);
    expect(onconfirm).toHaveBeenCalledTimes(1);
  });

  it('does nothing while disabled', () => {
    const onconfirm = vi.fn();
    const { target } = render(HoldButton, { label: 'Delete', onconfirm, disabled: true, testid: 'hb' });
    const b = byTestId(target, 'hb');
    pointer(b, 'pointerdown');
    vi.advanceTimersByTime(1000);
    expect(onconfirm).not.toHaveBeenCalled();
  });
});

describe('Confirm', () => {
  it('focuses the safe choice and confirms only on the confirm button', () => {
    const onconfirm = vi.fn();
    const oncancel = vi.fn();
    const { target } = render(Confirm, {
      question: 'Unpair this browser?',
      confirmLabel: 'Unpair',
      cancelLabel: 'Keep paired',
      onconfirm,
      oncancel,
      testid: 'c',
    });
    expect(document.activeElement?.textContent).toBe('Keep paired');
    click(buttonByText(target, 'Keep paired'));
    expect(oncancel).toHaveBeenCalledTimes(1);
    expect(onconfirm).not.toHaveBeenCalled();
    click(byTestId(target, 'c-yes'));
    expect(onconfirm).toHaveBeenCalledTimes(1);
  });

  it('uses madder only when the action changes files', () => {
    const plain = render(Confirm, { question: 'q', confirmLabel: 'Unpair', onconfirm: vi.fn(), oncancel: vi.fn(), testid: 'a' });
    expect(byTestId(plain.target, 'a-yes').classList.contains('btn-ink')).toBe(true);
    const files = render(Confirm, {
      question: 'q',
      confirmLabel: 'Undo',
      changesFiles: true,
      onconfirm: vi.fn(),
      oncancel: vi.fn(),
      testid: 'b',
    });
    expect(byTestId(files.target, 'b-yes').classList.contains('btn-accent')).toBe(true);
  });
});

describe('CopyButton', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('copies its text, says so, and the word goes away', async () => {
    const written = fakeClipboard();
    const { target } = render(CopyButton, { text: '482913', what: 'Copy the pairing code', testid: 'c' });
    const b = byTestId<HTMLButtonElement>(target, 'c');
    expect(b.textContent).toBe('Copy');
    expect(b.getAttribute('aria-label')).toBe('Copy the pairing code');
    expect(byTestId(target, 'c-said').getAttribute('role')).toBe('status');
    expect(byTestId(target, 'c-said').textContent).toBe('');
    click(b);
    await settle();
    expect(written).toEqual(['482913']);
    expect(byTestId(target, 'c-said').textContent).toBe('Copied');
    vi.advanceTimersByTime(COPIED_SHOWN_MS + 1);
    await settle();
    expect(byTestId(target, 'c-said').textContent).toBe('');
  });

  it('says when the system did not let it copy', async () => {
    fakeClipboard(true);
    const { target } = render(CopyButton, { text: 'x', what: 'Copy it', testid: 'c' });
    click(byTestId(target, 'c'));
    await settle();
    expect(byTestId(target, 'c-said').textContent).toBe('Not copied');
  });

  it('copies a path as shown whole: escapes as text, never the hidden character', async () => {
    const written = fakeClipboard();
    const { target } = render(PathText, { value: HOSTILE.rtl, copy: 'Copy the path', copyTestid: 'p' });
    click(byTestId(target, 'p'));
    await settle();
    expect(written).toEqual([byTestId(target, 'path').textContent]);
    expect(written[0]).toContain('\\u{202E}');
    expect(written[0]).not.toContain('\u{202E}');
  });

  it('copies a long path whole although it is shown cut', async () => {
    const written = fakeClipboard();
    const { target } = render(PathText, { value: HOSTILE.longPath, max: 64, copy: 'Copy the path', copyTestid: 'p' });
    expect(byTestId(target, 'path').dataset['cut']).toBe('true');
    click(byTestId(target, 'p'));
    await settle();
    expect(written).toEqual([HOSTILE.longPath]);
  });

  it('has no Copy button unless asked', () => {
    const { target } = render(PathText, { value: '/a/b' });
    expect(target.querySelector('button')).toBeNull();
  });
});

describe('Confirm and Escape', () => {
  const esc = (el: Element): void => {
    el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  };

  it('cancels on Escape while the focus is in it, and not otherwise', () => {
    const oncancel = vi.fn();
    const outside = document.createElement('button');
    document.body.appendChild(outside);
    render(Confirm, { question: 'q', confirmLabel: 'Unpair', onconfirm: vi.fn(), oncancel, testid: 'c' });
    esc(outside);
    expect(oncancel).not.toHaveBeenCalled();
    esc(document.activeElement ?? document.body);
    expect(oncancel).toHaveBeenCalledTimes(1);
  });

  it('does not cancel on Escape while its action runs', () => {
    const oncancel = vi.fn();
    const { target } = render(Confirm, { question: 'q', confirmLabel: 'Unpair', busy: true, onconfirm: vi.fn(), oncancel, testid: 'c' });
    esc(byTestId(target, 'c-yes'));
    expect(oncancel).not.toHaveBeenCalled();
  });
});

describe('Alert', () => {
  it('starts errors with words, not only colour, and renders text only', () => {
    const { target } = render(Alert, { text: HOSTILE.script, kind: 'failed' });
    expect(target.textContent).toContain('Not done.');
    expect(target.querySelector('[role="alert"]')).not.toBeNull();
    expect(injected(target)).toEqual([]);
  });

  it('takes its glyph and word from its kind, and puts no glyph beside a plain note', () => {
    const glyphOf = (kind: 'failed' | 'done' | 'note'): { word: string; paths: number } => {
      const { target } = render(Alert, { text: 'Something happened.', kind });
      const alert = target.querySelector('.alert');
      return { word: alert?.querySelector('p')?.textContent ?? '', paths: alert?.querySelectorAll('svg path').length ?? -1 };
    };
    expect(glyphOf('failed')).toEqual({ word: 'Not done. Something happened.', paths: 1 });
    expect(glyphOf('done')).toEqual({ word: 'Done. Something happened.', paths: 1 });
    expect(glyphOf('note')).toEqual({ word: 'Something happened.', paths: 0 });
  });
});

describe('PathText on Windows', () => {
  const BS = String.fromCharCode(92);
  const win = (s: string): string => s.split('/').join(BS);

  beforeEach(() => {
    setPathStyle('windows');
  });
  afterEach(() => {
    setPathStyle('posix');
  });

  it('shows backslashes and marks escapes apart from the path', () => {
    const { target } = render(PathText, { value: HOSTILE.rtl });
    const p = byTestId(target, 'path');
    expect(p.textContent).toBe(win('C:/Users/me/Downloads/invoice') + `${BS}u{202E}txt.exe`);
    const escs = [...p.querySelectorAll('.esc')].map((e) => e.textContent);
    expect(escs).toEqual([`${BS}u{202E}`]);
    expect(p.textContent).not.toContain('\u{202E}');
  });

  it('still cuts a long path and shows it whole on request', () => {
    const { target } = render(PathText, { value: HOSTILE.longPath, max: 64 });
    const p = byTestId(target, 'path');
    expect(p.dataset['cut']).toBe('true');
    expect(Array.from(p.textContent)).toHaveLength(64);
    expect(p.textContent.endsWith(win('/final.txt'))).toBe(true);
    click(buttonByText(target, 'Show all 10,008 characters'));
    expect(byTestId(target, 'path').textContent).toBe(win(HOSTILE.longPath));
  });

  it('says when the engine shortened a path, and keeps the note out of the path', () => {
    const shown = `C:/Users/me/${'deep/'.repeat(20)}\u{2026}/end.txt (shortened: 32,011 characters in full)`;
    const { target } = render(PathText, { value: shown, max: 64 });
    expect(byTestId(target, 'path-shortened').textContent).toBe('Shortened by Galamay; the full path has 32,011 characters.');
    const p = byTestId(target, 'path');
    expect(p.textContent).not.toContain('shortened');
    expect(p.textContent.endsWith(win('/end.txt'))).toBe(true);
    click(buttonByText(target, 'Show all 121 characters'));
    expect(byTestId(target, 'path').textContent).toBe(win(`C:/Users/me/${'deep/'.repeat(20)}\u{2026}/end.txt`));
  });

  it('marks an escaped backslash as an escape', () => {
    const { target } = render(PathText, { value: `C:/x/a${BS}u{5C}u{202E}b` });
    const escs = [...byTestId(target, 'path').querySelectorAll('.esc')].map((e) => e.textContent);
    expect(escs).toEqual([`${BS}u{5C}`]);
  });

  it('renders hostile paths as text only', () => {
    for (const value of Object.values(HOSTILE)) {
      const { target } = render(PathText, { value });
      expect(injected(target)).toEqual([]);
    }
  });
});

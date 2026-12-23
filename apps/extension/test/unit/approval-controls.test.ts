// @vitest-environment jsdom
/**
 * The buttons that let something happen on the user's computer: a held button
 * never fires on a click or a tap, and a confirmation never confirms by
 * accident.
 */
import { createRawSnippet, flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import Confirm from '../../src/ui/components/Confirm.svelte';
import HoldButton from '../../src/ui/components/HoldButton.svelte';
import { button, clear, click, key, one, pointer, send, show, words } from './component-fake.svelte.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  clear();
  vi.useRealTimers();
});

function hold(extra: Partial<{ label: string; holdLabel: string; glyph: 'delete'; disabled: boolean; holdMs: number }> = {}) {
  const confirmed = vi.fn();
  const props = show(HoldButton, { label: 'Delete', testid: 'hold', onconfirm: confirmed, ...extra });
  return { confirmed, props, b: button('hold') };
}

const after = (ms: number): void => {
  vi.advanceTimersByTime(ms);
  flushSync();
};

describe('press and hold', () => {
  it('says to hold, in its words or the ones it was given', () => {
    expect(hold().b.textContent.trim()).toBe('Hold to delete');
    clear();
    expect(hold({ holdLabel: 'Hold to allow all 2 changes', glyph: 'delete' }).b.textContent.trim()).toBe('Hold to allow all 2 changes');
  });

  it('a click or a tap does not confirm', () => {
    const { confirmed, b } = hold();
    b.click();
    send(b, pointer('pointerdown'));
    send(b, pointer('pointerup'));
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it('confirms once when held for the whole time, and not a moment before', () => {
    const { confirmed, b } = hold();
    send(b, pointer('pointerdown'));
    expect(b.classList.contains('holding')).toBe(true);
    after(599);
    expect(confirmed).not.toHaveBeenCalled();
    after(1);
    expect(confirmed).toHaveBeenCalledTimes(1);
    expect(b.classList.contains('holding')).toBe(false);
    after(5000);
    expect(confirmed).toHaveBeenCalledTimes(1);
  });

  it('only the main mouse button holds it', () => {
    const { confirmed, b } = hold();
    send(b, pointer('pointerdown', 2));
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it.each(['pointerup', 'pointerleave', 'pointercancel', 'blur'])('letting go early cancels: %s', (type) => {
    const { confirmed, b } = hold();
    send(b, pointer('pointerdown'));
    after(300);
    send(b, pointer(type));
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
    // The next hold starts from the beginning.
    send(b, pointer('pointerdown'));
    after(599);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it.each(['Enter', ' '])('holding the key "%s" confirms, and the key repeating does not shorten or restart it', (name) => {
    const { confirmed, b } = hold();
    const down = send(b, key('keydown', name));
    // The key never becomes a click.
    expect(down.defaultPrevented).toBe(true);
    after(300);
    send(b, key('keydown', name, true));
    after(300);
    expect(confirmed).toHaveBeenCalledTimes(1);
  });

  it('one short press of Enter does not confirm', () => {
    const { confirmed, b } = hold();
    send(b, key('keydown', 'Enter'));
    after(100);
    expect(send(b, key('keyup', 'Enter')).defaultPrevented).toBe(true);
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it('a second way of holding while it is held does not start a second count', () => {
    const { confirmed, b } = hold();
    send(b, pointer('pointerdown'));
    after(400);
    send(b, key('keydown', 'Enter'));
    send(b, key('keyup', 'Enter'));
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it('other keys do nothing, and keep what the browser does with them', () => {
    const { confirmed, b } = hold();
    send(b, pointer('pointerdown'));
    expect(send(b, key('keydown', 'Tab')).defaultPrevented).toBe(false);
    expect(send(b, key('keyup', 'Tab')).defaultPrevented).toBe(false);
    after(600);
    expect(confirmed).toHaveBeenCalledTimes(1);
  });

  it('a locked button cannot be held', () => {
    const { confirmed, b } = hold({ disabled: true });
    expect(b.disabled).toBe(true);
    send(b, pointer('pointerdown'));
    send(b, key('keydown', 'Enter'));
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });

  it('locked while it is held, it confirms nothing, also before the screen caught up', () => {
    const drawn = hold({ disabled: false });
    send(drawn.b, pointer('pointerdown'));
    drawn.props.disabled = true;
    flushSync();
    after(5000);
    expect(drawn.confirmed).not.toHaveBeenCalled();
    clear();

    const late = hold({ disabled: false });
    send(late.b, pointer('pointerdown'));
    late.props.disabled = true;
    // The time ends before anything was drawn again.
    vi.advanceTimersByTime(600);
    expect(late.confirmed).not.toHaveBeenCalled();
  });

  it('taken off the screen while held, it confirms nothing', () => {
    const { confirmed, b } = hold({ holdMs: 100 });
    send(b, pointer('pointerdown'));
    clear();
    after(5000);
    expect(confirmed).not.toHaveBeenCalled();
  });
});

function confirm(extra: Partial<{ busy: boolean; changesFiles: boolean; cancelLabel: string; testid: string; detail: string }> = {}) {
  const yes = vi.fn();
  const no = vi.fn();
  const { detail, ...rest } = extra;
  const children = detail === undefined ? undefined : createRawSnippet(() => ({ render: () => `<span>${detail}</span>` }));
  const props = show(Confirm, { question: 'Remove it?', confirmLabel: 'Remove', testid: 'q', onconfirm: yes, oncancel: no, ...(children ? { children } : {}), ...rest });
  const buttons = [...document.querySelectorAll('button')] as [HTMLButtonElement, HTMLButtonElement];
  return { yes, no, props, cancel: buttons[0], accept: buttons[1] };
}

describe('an inline confirmation', () => {
  it('asks the question and puts the focus on the safe choice', () => {
    const c = confirm({ detail: 'It cannot be undone.' });
    expect(document.querySelector('[role="group"]')?.getAttribute('aria-label')).toBe('Remove it?');
    expect(words('q')).toContain('It cannot be undone.');
    expect(c.cancel.textContent).toBe('Cancel');
    expect(document.activeElement).toBe(c.cancel);
    expect(c.yes).not.toHaveBeenCalled();
  });

  it('calls the one that was pressed', () => {
    const c = confirm({ cancelLabel: 'Keep it' });
    expect(c.cancel.textContent).toBe('Keep it');
    c.cancel.click();
    expect(c.no).toHaveBeenCalledTimes(1);
    expect(c.yes).not.toHaveBeenCalled();
    click('q-yes');
    expect(c.yes).toHaveBeenCalledTimes(1);
  });

  it('takes the colour of a change of files only where it changes files', () => {
    expect(confirm().accept.className).toContain('btn-ink');
    clear();
    expect(confirm({ changesFiles: true }).accept.className).toContain('btn-accent');
  });

  it('Escape from inside it is the safe choice; from elsewhere on the page it is not its business', () => {
    const c = confirm();
    send(document.body, key('keydown', 'Escape'));
    send(window, key('keydown', 'Escape'));
    send(c.accept, key('keydown', 'a'));
    expect(c.no).not.toHaveBeenCalled();
    expect(send(c.accept, key('keydown', 'Escape')).defaultPrevented).toBe(true);
    expect(c.no).toHaveBeenCalledTimes(1);
    expect(c.yes).not.toHaveBeenCalled();
  });

  it('while the answer is being carried out, neither button nor Escape does anything', () => {
    const c = confirm({ busy: true });
    expect(c.cancel.disabled).toBe(true);
    expect(c.accept.disabled).toBe(true);
    send(c.accept, key('keydown', 'Escape'));
    expect(c.no).not.toHaveBeenCalled();
  });

  it('works without a test id', () => {
    const yes = vi.fn();
    show(Confirm, { question: 'Sure?', confirmLabel: 'Yes', onconfirm: yes, oncancel: vi.fn() });
    expect(one('q-yes')).toBeNull();
    [...document.querySelectorAll('button')].at(-1)?.click();
    expect(yes).toHaveBeenCalledTimes(1);
  });
});

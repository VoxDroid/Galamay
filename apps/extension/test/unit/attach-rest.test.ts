// @vitest-environment jsdom
/**
 * The general ways of handing files to a site (src/content/attach.ts) where a
 * page behaves oddly: file fields that cannot take the files, notices that are
 * no refusal, a site that types the name instead, and a chat that is changed
 * between two ways or while a file goes in.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { accepts, attachGeneric, pickInput, type AttachEnv, type AttachOutcome, type AttachTimes } from '../../src/content/attach.ts';

const TIMES: AttachTimes = { noEffectMs: 500, perFileMs: 2000, perMiBMs: 0, pollMs: 10 };
const png = new File(['x'], 'shot.png', { type: 'image/png' });
const txt = new File(['hello'], 'notes.txt', { type: 'text/plain' });

interface Page {
  form: HTMLFormElement;
  chips: HTMLElement;
  env: AttachEnv;
  box(): HTMLElement;
  /** The ways the page was offered a file by, in order. */
  offered: string[];
}

function page(over: Partial<AttachEnv> = {}, editable = false): Page {
  const form = document.createElement('form');
  const chips = document.createElement('div');
  const box = document.createElement(editable ? 'div' : 'textarea');
  box.id = 'composer';
  form.append(chips, box);
  document.body.replaceChildren(form);
  const offered: string[] = [];
  for (const type of ['paste', 'drop']) box.addEventListener(type, () => offered.push(type));
  const now = (): HTMLElement | null => document.getElementById('composer');
  const read = (): string => {
    const el = now();
    return el instanceof HTMLTextAreaElement ? el.value : (el?.textContent ?? '');
  };
  const env: AttachEnv = {
    win: window,
    composer: now,
    readComposer: read,
    clearComposer: () => {
      const el = now();
      if (el instanceof HTMLTextAreaElement) el.value = '';
      return Promise.resolve();
    },
    visible: (el) => el.closest('[hidden]') === null,
    ...over,
  };
  return { form, chips, env, box: () => box, offered };
}

/** A card of the site that names a file, with a control that takes it out again. */
function card(name: string, control: string): HTMLElement {
  const el = document.createElement('div');
  const label = document.createElement('span');
  label.textContent = name;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.textContent = control;
  btn.addEventListener('click', () => el.remove());
  el.append(label, btn);
  return el;
}

function notice(text: string): void {
  const el = document.createElement('div');
  el.setAttribute('role', 'alert');
  el.textContent = text;
  document.body.append(el);
}

function field(more: Partial<Pick<HTMLInputElement, 'multiple' | 'disabled' | 'accept'>> = {}): HTMLInputElement {
  const input = document.createElement('input');
  input.type = 'file';
  Object.assign(input, more);
  return input;
}

async function handOver(p: Page, files: readonly File[], times = TIMES): Promise<AttachOutcome> {
  const out = attachGeneric(p.env, files, times);
  await vi.advanceTimersByTimeAsync(30_000);
  return out;
}

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  document.body.replaceChildren();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('the file field', () => {
  it('may name the kind of file exactly', () => {
    expect(accepts(field({ accept: 'text/plain' }), txt)).toBe(true);
    expect(accepts(field({ accept: 'text/html' }), txt)).toBe(false);
  });

  it('is passed over when it is switched off, or takes one file and there are two', () => {
    const p = page();
    const [off, single, right] = [field({ disabled: true, multiple: true }), field(), field({ multiple: true })];
    p.form.append(off, single, right);
    expect(pickInput(window, p.box(), [txt, png])).toBe(right);
    expect(pickInput(window, p.box(), [txt])).toBe(single);
    right.remove();
    expect(pickInput(window, p.box(), [txt, png])).toBeNull();
  });
});

describe('what the site says', () => {
  it('a notice that names the file is a refusal, in its own words', async () => {
    const p = page();
    p.box().addEventListener('paste', () => notice('We had trouble with notes.txt'));
    expect(await handOver(p, [txt])).toEqual({ ok: false, tried: ['paste'], refusal: 'We had trouble with notes.txt' });
  });

  it('any other notice is none, nor is an empty one: the file counts once it shows', async () => {
    const p = page();
    p.box().addEventListener('paste', () => {
      notice('');
      notice('Conversation saved');
      setTimeout(() => p.chips.append(card('notes.txt', 'x')), 300);
    });
    expect(await handOver(p, [txt])).toMatchObject({ ok: true, via: 'paste' });
  });

  it('a very long one is cut', async () => {
    const p = page();
    p.box().addEventListener('paste', () => notice(`This file type is not supported. ${'Please read the help. '.repeat(20)}`));
    const out = await handOver(p, [txt]);
    expect(out.ok).toBe(false);
    expect(!out.ok && out.refusal).toMatch(/^This file type is not supported\. .*…$/);
    expect(!out.ok && out.refusal?.length).toBe(160);
  });
});

describe('a site that does something else with the file', () => {
  it('that only touches its own message box had no effect: the next way is tried soon, not after the whole wait', async () => {
    const p = page({}, true);
    const mark = document.createElement('i');
    p.box().addEventListener('paste', () => p.box().append(mark));
    const began = Date.now();
    let dropAt = 0;
    p.box().addEventListener('drop', () => (dropAt = Date.now() - began));
    expect(await handOver(p, [txt])).toEqual({ ok: false, tried: ['paste', 'drop'], refusal: null });
    expect(dropAt).toBeLessThan(TIMES.noEffectMs + 100);
  });

  it('a browser whose drag event carries no files gets them all the same', async () => {
    vi.stubGlobal('DragEvent', class extends Event {});
    const p = page();
    p.box().addEventListener('drop', (e) => {
      const files = (e as unknown as { dataTransfer?: { files: readonly File[] } }).dataTransfer?.files ?? [];
      for (const f of files) p.chips.append(card(f.name, 'x'));
    });
    expect(await handOver(p, [txt])).toMatchObject({ ok: true, via: 'drop' });
  });

  it('a card is taken out by its mark when that has no other name', async () => {
    const p = page();
    p.box().addEventListener('paste', () => p.chips.append(card('notes.txt', '\u00d7')));
    const out = await handOver(p, [txt]);
    expect(out.ok).toBe(true);
    if (out.ok) void out.remove();
    await vi.advanceTimersByTimeAsync(1000);
    expect(p.chips.children).toHaveLength(0);
  });

  it('also when the message box is not on the page at that moment', async () => {
    const p = page();
    p.box().addEventListener('paste', () => p.chips.append(card('notes.txt', '\u00d7')));
    const out = await handOver(p, [txt]);
    p.box().remove();
    if (out.ok) void out.remove();
    await vi.advanceTimersByTimeAsync(1000);
    expect(p.chips.children).toHaveLength(0);
  });
});

describe('another chat is opened', () => {
  it('while what the last way left is taken out: no other way is tried', async () => {
    let gone = false;
    const p = page({
      gone: () => gone,
      clearComposer: () => {
        gone = true;
        return Promise.resolve();
      },
    });
    // The site types the name instead of taking the file.
    p.box().addEventListener('paste', () => ((p.box() as HTMLTextAreaElement).value = 'notes.txt'));
    expect(await handOver(p, [txt])).toEqual({ ok: false, tried: ['paste'], refusal: null });
    expect(p.offered).toEqual(['paste']);
  });

  it('whose page has no message box: nothing of it is touched', async () => {
    let gone = false;
    const p = page({ gone: () => gone });
    const theirs = card('notes.txt', '\u00d7');
    p.box().addEventListener('paste', () => {
      gone = true;
      p.box().remove();
      p.chips.append(theirs);
    });
    expect(await handOver(p, [txt])).toEqual({ ok: false, tried: ['paste'], refusal: null });
    expect(theirs.isConnected).toBe(true);
  });
});

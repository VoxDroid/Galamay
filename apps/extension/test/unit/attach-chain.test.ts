// @vitest-environment jsdom
/**
 * The generic attach chain (src/content/attach.ts) against small pages that
 * take files one way each, type a file name instead, show an error toast, or
 * take only part of what was given.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { accepts, attachGeneric, pickInput, type AttachEnv, type AttachTimes } from '../../src/content/attach.ts';

const TIMES: AttachTimes = { noEffectMs: 500, perFileMs: 800, perMiBMs: 0, pollMs: 10 };

/** A composer in a form, a file input the page may listen to, and where its file chips go. */
function page(accept = ''): { composer: HTMLTextAreaElement; input: HTMLInputElement; chips: HTMLElement; env: AttachEnv } {
  document.body.replaceChildren();
  const form = document.createElement('form');
  const chips = document.createElement('div');
  const input = document.createElement('input');
  input.type = 'file';
  input.multiple = true;
  input.accept = accept;
  input.hidden = true;
  const composer = document.createElement('textarea');
  composer.id = 'composer';
  const send = document.createElement('button');
  send.type = 'button';
  send.textContent = 'Send';
  form.append(chips, input, composer, send);
  document.body.append(form);
  // jsdom takes only its own FileList; the page reads whatever was set.
  Object.defineProperty(input, 'files', { value: null, writable: true });
  const env: AttachEnv = {
    win: window,
    composer: () => document.getElementById('composer'),
    readComposer: () => composer.value,
    clearComposer: () => {
      composer.value = '';
      return Promise.resolve();
    },
    visible: (el) => !(el as HTMLElement).hidden && el.closest('[hidden]') === null,
  };
  return { composer, input, chips, env };
}

/** The page shows a chip with the file's name and a Remove button, a moment later, as an upload does. */
function chip(chips: HTMLElement, name: string, delay = 30): void {
  setTimeout(() => {
    const el = document.createElement('div');
    el.className = 'chip';
    const label = document.createElement('span');
    label.textContent = name;
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.setAttribute('aria-label', `Remove ${name}`);
    remove.textContent = 'x';
    remove.addEventListener('click', () => el.remove());
    el.append(label, remove);
    chips.append(el);
  }, delay);
}

const filesOf = (e: Event, key: 'clipboardData' | 'dataTransfer'): File[] => Array.from((e as unknown as Record<string, DataTransfer>)[key]?.files ?? []);
const png = new File([new Uint8Array([137, 80, 78, 71])], 'shot.png', { type: 'image/png' });
const txt = new File(['hello'], 'notes.txt', { type: 'text/plain' });

afterEach(() => {
  document.body.replaceChildren();
});

describe('choosing a file input', () => {
  it('takes one whose accept admits every file, and passes over one for images only when a file is not an image', () => {
    const { input, composer } = page('image/*');
    expect(accepts(input, png)).toBe(true);
    expect(accepts(input, txt)).toBe(false);
    expect(pickInput(window, composer, [png])).toBe(input);
    expect(pickInput(window, composer, [png, txt])).toBeNull();
    input.accept = '.txt,.md';
    expect(accepts(input, txt)).toBe(true);
  });
});

describe('the three ways', () => {
  it('1. the file input: files set, input and change fired, taken when a chip names the file', async () => {
    const { input, chips, env } = page();
    const events: string[] = [];
    input.addEventListener('input', () => events.push('input'));
    input.addEventListener('change', () => {
      events.push('change');
      for (const f of Array.from((input.files ?? []) as ArrayLike<File>)) chip(chips, f.name);
    });
    const out = await attachGeneric(env, [txt], TIMES);
    expect(out).toMatchObject({ ok: true, via: 'input' });
    expect(events).toEqual(['input', 'change']);
  });

  it('2. a paste when the input does nothing: the chain moves on and the paste is taken', async () => {
    const { composer, chips, env } = page();
    composer.addEventListener('paste', (e) => {
      e.preventDefault();
      for (const f of filesOf(e, 'clipboardData')) chip(chips, f.name);
    });
    const out = await attachGeneric(env, [txt], TIMES);
    expect(out).toMatchObject({ ok: true, via: 'paste' });
  });

  it('3. a drop when neither input nor paste does anything; an image counts by its preview too', async () => {
    const { composer, chips, env } = page();
    composer.addEventListener('drop', (e) => {
      e.preventDefault();
      for (const f of filesOf(e, 'dataTransfer')) {
        const img = document.createElement('img');
        img.src = `blob:https://site.example/${f.name.length}`;
        chips.append(img);
      }
    });
    const out = await attachGeneric(env, [png], TIMES);
    expect(out).toMatchObject({ ok: true, via: 'drop' });
  });

  it('a site that takes no way: every way tried once, in order, and nothing left behind', async () => {
    const { composer, env } = page();
    const out = await attachGeneric(env, [txt], TIMES);
    expect(out).toEqual({ ok: false, tried: ['input', 'paste', 'drop'], refusal: null });
    expect(composer.value).toBe('');
  });
});

describe('what does not count', () => {
  it('a paste that types the file name into the composer: a failure, and the name is taken out again', async () => {
    const { composer, env } = page('image/*');
    composer.addEventListener('paste', (e) => {
      e.preventDefault();
      composer.value = filesOf(e, 'clipboardData')
        .map((f) => f.name)
        .join(' ');
    });
    const out = await attachGeneric(env, [txt], TIMES);
    // No input for a text file (images only), the paste typed the name, the drop did nothing.
    expect(out).toEqual({ ok: false, tried: ['paste', 'drop'], refusal: null });
    expect(composer.value).toBe('');
  });

  it('an error toast that turns the file down: the chain stops with the site\'s own words, and what was added is removed', async () => {
    const { input, chips, env } = page();
    input.addEventListener('change', () => {
      chip(chips, 'notes.txt', 5);
      setTimeout(() => {
        const toast = document.createElement('div');
        toast.setAttribute('role', 'alert');
        toast.textContent = 'notes.txt is too large for your plan.';
        document.body.append(toast);
      }, 10);
    });
    const out = await attachGeneric(env, [txt], { ...TIMES, perFileMs: 2000 });
    expect(out).toEqual({ ok: false, tried: ['input'], refusal: 'notes.txt is too large for your plan.' });
    expect(chips.querySelectorAll('.chip')).toHaveLength(0);
  });

  it.each([
    ['role', 'status', 'Processing notes.txt', { ok: true, via: 'input' }],
    ['aria-live', 'polite', 'Processing notes.txt', { ok: true, via: 'input' }],
    ['role', 'status', 'notes.txt is too large', { ok: false, refusal: 'notes.txt is too large' }],
  ])('a line for a screen reader (%s=%s) that says "%s"', async (name, value, words, outcome) => {
    const { input, chips, env } = page();
    input.addEventListener('change', () => {
      const line = document.createElement('div');
      line.setAttribute(name, value);
      line.textContent = words;
      document.body.append(line);
      chip(chips, 'notes.txt');
    });
    expect(await attachGeneric(env, [txt], TIMES)).toMatchObject(outcome);
  });

  it('a toast that was already shown before is not this attempt\'s refusal', async () => {
    const { input, chips, env } = page();
    const old = document.createElement('div');
    old.setAttribute('role', 'alert');
    old.textContent = 'Upgrade your plan for more messages.';
    document.body.append(old);
    input.addEventListener('change', () => chip(chips, 'notes.txt'));
    expect(await attachGeneric(env, [txt], TIMES)).toMatchObject({ ok: true, via: 'input' });
  });

  it('part of the files taken is not taken: what was added is removed before the next way, and in the end nothing is left', async () => {
    const { input, composer, chips, env } = page();
    // The page takes only the first file of any way.
    input.addEventListener('change', () => chip(chips, 'shot.png'));
    composer.addEventListener('paste', () => chip(chips, 'shot.png'));
    composer.addEventListener('drop', (e) => {
      e.preventDefault();
      chip(chips, 'shot.png');
    });
    const out = await attachGeneric(env, [png, txt], TIMES);
    expect(out).toEqual({ ok: false, tried: ['input', 'paste', 'drop'], refusal: null });
    expect(chips.querySelectorAll('.chip')).toHaveLength(0);
  });

  it('waits for an upload shown as progress to end before the file counts', async () => {
    const { input, chips, env } = page();
    input.addEventListener('change', () => {
      const bar = document.createElement('div');
      bar.setAttribute('role', 'progressbar');
      chips.append(bar);
      chip(chips, 'notes.txt', 5);
      setTimeout(() => bar.remove(), 120);
    });
    const start = Date.now();
    expect(await attachGeneric(env, [txt], TIMES)).toMatchObject({ ok: true, via: 'input' });
    expect(Date.now() - start).toBeGreaterThanOrEqual(100);
  });

  it('a taken file can be taken out again with its own remove control (the text after it did not go)', async () => {
    const { input, chips, env } = page();
    input.addEventListener('change', () => chip(chips, 'notes.txt'));
    const out = await attachGeneric(env, [txt], TIMES);
    expect(out.ok).toBe(true);
    if (out.ok) await out.remove();
    expect(chips.querySelectorAll('.chip')).toHaveLength(0);
  });
});

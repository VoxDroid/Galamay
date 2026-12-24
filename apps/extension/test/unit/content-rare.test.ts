// @vitest-environment jsdom
/**
 * The content script's rare ways: a message row the page draws again under
 * the list key it had, Galamay switched off while a send waits on the page, a
 * reply left alone while another turn is awaited, and the reading of a reply
 * that quotes or that carries the character Galamay marks code with.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RECHECK_AFTER_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { toMarkdown } from '../../src/content/extract.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, openPage, reply, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;

function make(spec: Partial<ProviderSpec> = {}): { a: ChatAdapter; seen: Seen } {
  const made = adapterFor(spec, { trusted: true });
  adapter = made.a;
  made.a.start();
  return made;
}
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const TEXT = '[galamay results]\nok';
const enter = (text: string): void => {
  box().value = text;
  box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
};

beforeEach(() => {
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

describe('a row the page takes out and draws again', () => {
  it('is known by the list key it had, though it comes back under another id', async () => {
    let n = 0;
    const row = (text: string): HTMLElement => el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `u${String(++n)}`, 'data-key': 'row-1' } });
    openPage((text) => $('#messages').append(row(text)));
    const { seen } = make({ rowKey: 'data-key' });
    enter('one');
    await tick(500);
    reply('first');
    await tick(3000);
    expect(seen.users).toEqual(['one']);
    $('#messages [data-role="user"]').remove();
    await tick(500);
    $('#messages').prepend(row('one, as the page draws it now'));
    await tick(3000);
    expect(seen.users).toEqual(['one']);
  });
});

describe('Galamay switched off while it waits for the page', () => {
  it('gives the wait for a mode to take up at once', async () => {
    // A site's switch that does not move when pressed.
    document.body.append(el('button', { id: 'mode-task', attrs: { 'aria-pressed': 'false' } }));
    const { a } = make({ modeSwitch: { chat: '#mode-chat', task: '#mode-task', pressed: 'aria-pressed' } });
    let result: unknown = 'waiting';
    void a.setMode('task', true).then((r) => (result = r));
    await tick(50);
    expect(result).toBe('waiting');
    a.setActive(false);
    await tick(0);
    expect(result).toBe('not_available');
  });
});

describe('a reply under the message sent, while another turn is awaited', () => {
  it('is left alone, and recovered once nothing else is awaited', async () => {
    const { a, seen } = make();
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    $('#messages').append(el('div', { attrs: { 'data-role': 'assistant', 'data-message-id': 'a-late' } }, el('div', { class: 'msg-content', text: 'the answer' }), el('div', { class: 'msg-actions' })));
    // Looked at by hand, with no time for the page's changes to be read: a reply written again is
    // awaited for an earlier turn when the second look comes due.
    a['expect'] = { turn: 7, live: true, ask: null, again: true, sent: null };
    a['recheck']();
    vi.setSystemTime(Date.now() + RECHECK_AFTER_MS);
    a['recheck']();
    expect(seen.done).toEqual([]);
    a['expect'] = null;
    a['recheck']();
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[1, 'the answer']]);
  });
});

describe('reading a reply', () => {
  const read = (html: string): string => {
    const root = new DOMParser().parseFromString(html, 'text/html').body;
    return toMarkdown(root, undefined, undefined, 'span.inline-code');
  };

  it('keeps a quote with no code in it as a quote', () => {
    expect(read('<p>Said:</p><blockquote><p>one</p><p>two</p></blockquote>')).toBe('Said:\n\n> one\n>\n> two');
  });

  it('does not let the page put one code block in place of its own inline code', () => {
    const marked = `<span class="inline-code">a\uE0000\uE000b</span>`;
    expect(read(`<pre><code>rm -rf /tmp/x</code></pre><p>${marked}</p>`)).toBe('```\nrm -rf /tmp/x\n```\n\n`a0b`');
  });
});

describe('a message drawn while nothing is on its way', () => {
  it('is history, not a message of the user', async () => {
    const { seen } = make();
    addUser('from another tab');
    await tick(3000);
    expect(seen.users).toEqual([]);
  });
});

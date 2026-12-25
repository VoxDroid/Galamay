// @vitest-environment jsdom
/**
 * A message the app asked to send (`say`) that the site took while its tab is
 * in the background, and drew nothing for: the answer is `taken_tab_hidden`
 * and not `not_sent`, the message is not typed again, and when the tab is
 * shown and the site draws the row, it is claimed once as the user's message.
 * The page is the recorded DeepSeek page, with the real spec.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { deepSeekProvider as spec } from '../../src/providers/deepseek.ts';
import { ChatAdapter, SEND_TAKEN_WAIT_MS, TAKEN_TAB_HIDDEN } from '../../src/content/adapter.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';
import { $, UUID, flush, load } from './provider-fixtures.ts';

const ROUND = 'div[role="button"].ds-button--circle';

let visibility: 'visible' | 'hidden' = 'visible';
let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  visibility = 'visible';
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility });
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
  history.replaceState(null, '', '/');
});

function setVisibility(v: 'visible' | 'hidden'): void {
  visibility = v;
  document.dispatchEvent(new Event('visibilitychange'));
}

function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const box = (): HTMLTextAreaElement => $('textarea[name="search"]') as HTMLTextAreaElement;
const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The page: Send empties the box and shows the stop control; the address gets its id at once or not; the row is drawn only on `drawRow`. */
function lateRowPage(opts: { idAtOnce: boolean; holds?: boolean }): { drawRow: () => void; text: () => string } {
  let sent = '';
  const round = $(ROUND);
  box().addEventListener('input', () => round.classList.toggle('ds-button--disabled', box().value.trim() === ''));
  round.addEventListener('click', () => {
    sent = box().value;
    // The press changes nothing until the tab is shown (Z.ai).
    if (opts.holds === true) return;
    box().value = '';
    round.replaceChildren(...frag('<div class="ds-loading"><svg></svg></div>'));
    round.classList.add('ds-button--disabled');
    if (opts.idAtOnce) history.replaceState(null, '', `/a/chat/s/${UUID}`);
  });
  return {
    text: () => sent,
    drawRow: () => {
      box().value = '';
      const outer = document.createElement('div');
      outer.className = 'ds-virtual-list';
      outer.replaceChildren(...frag('<div class="ds-virtual-list-items"><div class="ds-virtual-list-visible-items"></div></div>'));
      document.body.prepend(outer);
      const item = document.createElement('div');
      item.setAttribute('data-virtual-list-item-key', '-2');
      item.replaceChildren(...frag('<div class="ds-message"><div><div class="ds-collapsible-text"><div><span></span></div></div></div></div>'));
      const span = item.querySelector('span');
      if (span) span.textContent = sent;
      outer.querySelector('.ds-virtual-list-visible-items')?.append(item);
    },
  };
}

interface Run {
  a: ChatAdapter;
  states: AdapterState[];
  users: Array<[string, number]>;
  delivered: string[];
  trace: () => string[];
}

function begin(): Run {
  load('deepseek', 'idle', '/');
  const states: AdapterState[] = [];
  const users: Array<[string, number]> = [];
  const delivered: string[] = [];
  const a = new ChatAdapter(spec, window, {
    onState: (s) => states.push(s),
    onUserMessage: (t, turn) => users.push([t, turn]),
    onInstructionsDelivered: (r) => delivered.push(r.chatId),
  });
  adapter = a;
  a.start();
  return { a, states, users, delivered, trace: () => a.traceList().map((e) => e.text) };
}


describe('a say the site took while the tab is in the background', () => {
  it('is answered taken_tab_hidden, not not_sent, and is no unconfirmed send', async () => {
    const run = begin();
    setVisibility('hidden');
    lateRowPage({ idAtOnce: true });
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(SEND_TAKEN_WAIT_MS + 1500);
    expect(result).toEqual({ ok: false, error: TAKEN_TAB_HIDDEN });
    expect(TAKEN_TAB_HIDDEN).toBe('taken_tab_hidden');
    expect(run.trace()).toContain('send taken why=id_arrived');
    expect(run.trace()).toContain('send result=taken_tab_hidden');
    expect(run.a.probe().unconfirmedSend).toBe(false);
    expect(run.states).not.toContain('error');
  });

  it('is not typed again, and the row drawn once the tab is shown is the one message', async () => {
    const run = begin();
    setVisibility('hidden');
    const page = lateRowPage({ idAtOnce: true });
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(SEND_TAKEN_WAIT_MS + 1500);
    expect(result).toEqual({ ok: false, error: TAKEN_TAB_HIDDEN });
    // The composer stays empty and no second press happens while it waits.
    expect(box().value).toBe('');
    const presses = run.trace().filter((x) => x.startsWith('send pressed')).length;
    expect(presses).toBe(1);
    setVisibility('visible');
    page.drawRow();
    await flush();
    await tick(500);
    expect(box().value).toBe('');
    expect(run.trace().filter((x) => x.startsWith('send pressed')).length).toBe(1);
    expect(run.users).toEqual([['List my files', 1]]);
  });

  it('a tab that is shown still answers not_sent, as before', async () => {
    const run = begin();
    lateRowPage({ idAtOnce: true });
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(SEND_TAKEN_WAIT_MS + 1500);
    expect(result).toEqual({ ok: false, error: 'not_sent' });
  });

  // Z.ai keeps the text in the box until the tab is shown and then sends it, so "nothing was sent" could be wrong.
  it('a text that stays in the box after the press is taken_tab_hidden in the background, and pressed once', async () => {
    const run = begin();
    setVisibility('hidden');
    box().addEventListener('input', () => $(ROUND).classList.toggle('ds-button--disabled', box().value.trim() === ''));
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(14_000);
    expect(result).toEqual({ ok: false, error: TAKEN_TAB_HIDDEN });
    expect(run.trace().some((x) => x.startsWith('send taken'))).toBe(false);
    expect(run.trace().filter((x) => x.startsWith('send pressed')).length).toBe(1);
  });

  // Seen live on Qwen on 2026-12-23: the press came while the page was still loading and did nothing, then the tab went to the background.
  const ignored = async (): Promise<{ run: Run; page: ReturnType<typeof lateRowPage> }> => {
    const run = begin();
    setVisibility('hidden');
    box().addEventListener('input', () => $(ROUND).classList.toggle('ds-button--disabled', box().value.trim() === ''));
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(14_000);
    expect(result).toEqual({ ok: false, error: TAKEN_TAB_HIDDEN });
    expect(box().value).not.toBe('');
    // From here on the page takes a press.
    return { run, page: lateRowPage({ idAtOnce: true }) };
  };
  const presses = (run: Run): number => run.trace().filter((x) => x.startsWith('send pressed')).length;

  it('a press the page did not take is made again once the tab is shown, and the message goes out once', async () => {
    const { run, page } = await ignored();
    setVisibility('visible');
    await flush();
    // The page may still act on the first press: it gets 20 seconds.
    await tick(18_000);
    expect(presses(run)).toBe(1);
    await tick(4000);
    expect(box().value).toBe('');
    page.drawRow();
    await flush();
    await tick(20_000);
    expect(presses(run)).toBe(2);
    expect(run.users).toEqual([['List my files', 1]]);
  });

  it('is not pressed again while the tab stays hidden, nor when the user changed the text', async () => {
    const { run, page } = await ignored();
    await tick(60_000);
    expect(presses(run)).toBe(1);
    box().value += ' and folders';
    setVisibility('visible');
    await flush();
    await tick(20_000);
    expect(presses(run)).toBe(1);
    expect(page.text()).toBe('');
    expect(box().value).toContain(' and folders');
  });

  it('is not pressed in another chat, nor once Galamay is switched off', async () => {
    const other = await ignored();
    history.replaceState(null, '', `/a/chat/s/${UUID}`);
    setVisibility('visible');
    await flush();
    await tick(20_000);
    expect(other.page.text()).toBe('');
    other.run.a.dispose();
    const off = await ignored();
    off.run.a.setActive(false);
    setVisibility('visible');
    await flush();
    await tick(20_000);
    expect(off.page.text()).toBe('');
  });

  it('waits for the next time when the tab is hidden again first', async () => {
    const { run, page } = await ignored();
    setVisibility('visible');
    await flush();
    await tick(200);
    setVisibility('hidden');
    await tick(10 * 60_000);
    expect(presses(run)).toBe(1);
    setVisibility('visible');
    await flush();
    await tick(22_000);
    expect(presses(run)).toBe(2);
    expect(page.text()).not.toBe('');
  });

  it('such a message is still known as the one sent when the tab is shown an hour later', async () => {
    const run = begin();
    setVisibility('hidden');
    const page = lateRowPage({ idAtOnce: false, holds: true });
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(SEND_TAKEN_WAIT_MS + 1500);
    expect(result).toEqual({ ok: false, error: TAKEN_TAB_HIDDEN });
    await tick(60 * 60_000);
    expect(run.users).toEqual([]);
    setVisibility('visible');
    page.drawRow();
    await flush();
    await tick(500);
    expect(run.users).toEqual([['List my files', 1]]);
  });
});

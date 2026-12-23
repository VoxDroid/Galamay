// @vitest-environment jsdom
/**
 * A first message the site took (the composer is empty, the address got its
 * chat id at once, the stop control showed) but drew only many seconds later
 * (seen live on DeepSeek, 2026-12-15, 22 s). The send is not answered as not
 * sent at the usual 10 s; it waits on, up to SEND_TAKEN_WAIT_MS, and when the
 * row comes it is claimed as Galamay's own message. The page is built the way
 * the recorded DeepSeek page is, with the real spec.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { deepSeekProvider as spec } from '../../src/providers/deepseek.ts';
import { ChatAdapter, SEND_TAKEN_WAIT_MS } from '../../src/content/adapter.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';
import { $, UUID, flush, load } from './provider-fixtures.ts';

const ROUND = 'div[role="button"].ds-button--circle';
const BLOCK = ['[galamay instructions]', 'Use tools.', '[/galamay instructions]'].join('\n');

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
  history.replaceState(null, '', '/');
});

let adapter: ChatAdapter | null = null;

function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const box = (): HTMLTextAreaElement => $('textarea[name="search"]') as HTMLTextAreaElement;
const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The page: Send empties the box and shows the stop control; the address gets its id at once or not; the row is drawn only on `drawRow`. */
function lateRowPage(opts: { idAtOnce: boolean }): { drawRow: () => void; text: () => string } {
  let sent = '';
  const round = $(ROUND);
  box().addEventListener('input', () => round.classList.toggle('ds-button--disabled', box().value.trim() === ''));
  round.addEventListener('click', () => {
    sent = box().value;
    box().value = '';
    round.replaceChildren(...frag('<div class="ds-loading"><svg></svg></div>'));
    round.classList.add('ds-button--disabled');
    if (opts.idAtOnce) history.replaceState(null, '', `/a/chat/s/${UUID}`);
  });
  return {
    text: () => sent,
    drawRow: () => {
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

describe('a message the site took and drew late', () => {
  it('say: the id came with the press, the row 22 s later: ok, claimed as the message sent, no error on the way', async () => {
    const run = begin();
    const page = lateRowPage({ idAtOnce: true });
    run.a.holdInstructions(BLOCK);
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(11_000);
    // Past the usual limit: not answered, and the page never showed an error.
    expect(result).toBeNull();
    expect(run.states).not.toContain('error');
    const t = run.trace();
    expect(t).toContain('send taken why=id_arrived');
    expect(t).toContain('chat_switched kept=true why=id_arrived_send_pending');
    expect(t.some((x) => x.startsWith('problem '))).toBe(false);
    await tick(11_000);
    page.drawRow();
    await flush();
    await tick(200);
    expect(result).toEqual({ ok: true });
    expect(run.states).not.toContain('error');
    expect(run.trace()).toContain('user_claimed how=say turn=1 match=exact');
    expect(run.users).toEqual([['List my files', 1]]);
    expect(run.delivered).toEqual([UUID]);
    expect(run.trace().some((x) => x.startsWith('send result=not_sent'))).toBe(false);
  });

  it('send: Galamay own text, the stop control showed and the address did not change: waits and is claimed', async () => {
    const run = begin();
    const page = lateRowPage({ idAtOnce: false });
    let result: unknown = null;
    void run.a.send('[galamay results]\nok').then((r) => (result = r));
    await flush();
    await tick(15_000);
    expect(result).toBeNull();
    expect(run.trace()).toContain('send taken why=stop_shown');
    page.drawRow();
    await flush();
    await tick(200);
    expect(result).toEqual({ ok: true });
    expect(run.trace().some((x) => x.startsWith('user_claimed how=send'))).toBe(true);
    // Galamay's own text is never reported as the user's.
    expect(run.users).toEqual([]);
  });

  it('no row within SEND_TAKEN_WAIT_MS of the start: not_sent, as before', async () => {
    const run = begin();
    lateRowPage({ idAtOnce: true });
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(SEND_TAKEN_WAIT_MS - 1000);
    expect(result).toBeNull();
    await tick(1500);
    expect(result).toEqual({ ok: false, error: 'not_sent' });
    // Shorter than the engine's 30 s for an answer.
    expect(SEND_TAKEN_WAIT_MS).toBeLessThan(30_000);
  });

  it('a send whose text stays in the composer is not taken: not_sent at the usual limit', async () => {
    const run = begin();
    // The page enables Send for the text and does nothing at all with the press.
    box().addEventListener('input', () => $(ROUND).classList.toggle('ds-button--disabled', box().value.trim() === ''));
    let result: unknown = null;
    void run.a.say('List my files').then((r) => (result = r));
    await flush();
    await tick(14_000);
    expect(result).toEqual({ ok: false, error: 'not_sent' });
    expect(run.trace().some((x) => x.startsWith('send taken'))).toBe(false);
  });

  it('while a send is pending, an id with no pending send is another chat the user opened (nothing_sent)', async () => {
    const run = begin();
    history.replaceState(null, '', `/a/chat/s/${UUID}`);
    await flush();
    run.a.evaluate();
    expect(run.trace()).toContain('chat_switched kept=false why=id_arrived_nothing_sent');
  });
});

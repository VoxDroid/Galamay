// @vitest-environment jsdom
/**
 * A send again after a short speed limit (src/content/cap-retry.ts). The real
 * adapter and the real DeepSeek spec run on a copy of the recorded page whose
 * send button adds a row the way the site does: the first message is refused
 * with "Messages too frequent" under its bubble (seen live, 2026-12-15).
 *
 * - The notice shows right after Galamay's own message: Galamay waits 20 s,
 *   then 40 s, then 80 s (at most three tries), and types the same message
 *   again only when the notice is gone, or when the site's own retry control
 *   is shown and enabled. It never presses that control.
 * - Nothing is sent again when a reply came, when the user spoke, when the
 *   notice came long after the message, when the site's limit is no short one
 *   (no `retry` in the spec), or when the page shows something else.
 * - After the last try the state is `message_cap` as before.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { CapRetry, FILE_WAIT_MS, RECENT_MS, type CapRetryPage, type Waiting } from '../../src/content/cap-retry.ts';
import { chatGptProvider } from '../../src/providers/chatgpt.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';
import { deepSeekProvider } from '../../src/providers/deepseek.ts';
import { mistralProvider } from '../../src/providers/mistral.ts';
import { openRouterProvider } from '../../src/providers/openrouter.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { parseContentMessage } from '../../src/shared/internal.ts';
import { deriveActivity, activityText, pageActivity, readActivity, ticks } from '../../src/shared/activity.ts';
import { $, UUID, flush, load } from './provider-fixtures.ts';

const ROUND = 'div[role="button"].ds-button--circle';
const LIST = '.ds-virtual-list-visible-items';
const NOTICE = 'Messages too frequent. Try again later.';
const RESULT = '[galamay results] c1 ok';

let adapter: ChatAdapter | null = null;
let cap: CapRetry | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(2_000_000);
});

afterEach(() => {
  cap?.dispose();
  adapter?.dispose();
  cap = null;
  adapter = null;
  vi.useRealTimers();
  history.replaceState(null, '', '/');
});

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

function user(key: string, text: string, notice?: string): HTMLElement {
  const bubble = h('div', { class: 'ds-message' }, [h('div', {}, [h('div', { class: 'ds-collapsible-text' }, [h('div', {}, [h('span', {}, [text])])])])]);
  return h('div', { 'data-virtual-list-item-key': key }, notice === undefined ? [bubble] : [bubble, h('div', {}, [h('span', {}, [notice])])]);
}

function reply(key: string, text: string): HTMLElement {
  return h('div', { 'data-virtual-list-item-key': key }, [
    h('div', { class: 'ds-message' }, [h('div', { class: 'ds-markdown' }, [h('p', {}, [h('span', {}, [text])])])]),
    h('div', { class: 'ds-flex' }, [h('div', { 'aria-label': 'Read aloud', role: 'button' })]),
  ]);
}

const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The wait is `delay` ms long from some moment in the last `within` ms (typing a message takes a few seconds of the fake clock). */
function isWait(w: Waiting | null | undefined, attempt: number, delay: number, within = 8000): boolean {
  return w !== null && w !== undefined && w.attempt === attempt && w.of === 3 && w.at >= Date.now() - within + delay && w.at <= Date.now() + delay;
}

interface Site {
  /** The messages the page took, in order. */
  sent: string[];
  /** Whether the next message is refused with the notice (a function of the count so far). */
  refuse: (n: number) => boolean;
  /** Clicks on the site's own retry control. */
  retryClicks: number;
  /** The notice written under the last refused message. */
  notice: () => HTMLElement | null;
  /** The page answers the last message. */
  answer: (text: string) => void;
}

/** The recorded page with one earlier exchange; Send adds a row, with the notice when `refuse` says so. */
function site(refuse: (n: number) => boolean, withControl = false): Site {
  load('deepseek', 'finished-plain', `/a/chat/s/${UUID}`);
  const list = $(LIST);
  list.replaceChildren(user('-2', 'First question'), reply('2', 'First answer'));
  const round = $(ROUND);
  const box = $('textarea[name="search"]') as HTMLTextAreaElement;
  round.classList.add('ds-button--disabled');
  box.addEventListener('input', () => round.classList.toggle('ds-button--disabled', box.value.trim() === ''));
  const s: Site = {
    sent: [],
    refuse,
    retryClicks: 0,
    notice: () => list.querySelector<HTMLElement>('[data-virtual-list-item-key] > div:last-child > span'),
    answer: (text) => list.append(reply(String(100 + s.sent.length), text)),
  };
  round.addEventListener('click', () => {
    if (round.classList.contains('ds-button--disabled')) return;
    const text = box.value;
    box.value = '';
    round.classList.add('ds-button--disabled');
    s.sent.push(text);
    list.append(user(String(-2 * (s.sent.length + 1)), text, s.refuse(s.sent.length) ? NOTICE : undefined));
  });
  if (withControl) {
    const retry = h('button', { class: 'retry' }, ['Retry']);
    retry.addEventListener('click', () => s.retryClicks++);
    document.body.append(retry);
  }
  return s;
}

interface Run {
  a: ChatAdapter;
  c: CapRetry;
  waits: Array<Waiting | null>;
  states: string[];
  done: number[];
}

function begin(spec: ProviderSpec = deepSeekProvider): Run {
  const waits: Array<Waiting | null> = [];
  const states: string[] = [];
  const done: number[] = [];
  const a = new ChatAdapter(spec, window, {
    onState: (s) => {
      states.push(s);
      cap?.state(s);
    },
    onDone: (r) => {
      done.push(r.turn);
      cap?.replyCame();
    },
    onUserMessage: () => cap?.forget(),
  });
  const c = new CapRetry(a, { waiting: (w) => waits.push(w) });
  adapter = a;
  cap = c;
  a.start();
  return { a, c, waits, states, done };
}

/** Galamay's result goes out as `send_text` does in the page: through the adapter, then the controller is told. */
async function sendResult(run: Run, text = RESULT): Promise<unknown> {
  let result: unknown = null;
  void run.a.send(text, 'k1').then((r) => {
    result = r;
    if (r.ok) run.c.sent({ text, key: 'k1', files: [] });
  });
  await flush();
  await tick(3500);
  return result;
}

const withRetry = (control?: string, whileShown = false): ProviderSpec => {
  const rule = deepSeekProvider.states.messageCapText;
  if (rule === undefined) throw new Error('no rule');
  return { ...deepSeekProvider, states: { messageCapText: { ...rule, retry: { afterMs: 20_000, times: 3, ...(control !== undefined ? { control } : {}), ...(whileShown ? { whileShown } : {}) } } } };
};

describe('the spec marks only short speed limits', () => {
  it('DeepSeek and OpenRouter have a retry rule: 20 s, three tries, and the notice stays in the refused row', () => {
    for (const spec of [deepSeekProvider, openRouterProvider]) {
      expect(spec.states.messageCapText?.retry).toEqual({ afterMs: 20_000, times: 3, whileShown: true });
    }
  });

  it('the quotas of Mistral, claude.ai and ChatGPT have none, so the adapter gives no rule', () => {
    for (const spec of [mistralProvider, claudeAiProvider, chatGptProvider]) {
      expect(spec.states.messageCapText?.retry).toBeUndefined();
      load('deepseek', 'idle', '/');
      const a = new ChatAdapter(spec, window);
      expect(a.capRetry()).toBeNull();
      a.dispose();
    }
  });

  it('the adapter reads the rule with its defaults and limits', () => {
    load('deepseek', 'idle', '/');
    const make = (retry: { afterMs?: number; times?: number; whileShown?: boolean }): ReturnType<ChatAdapter['capRetry']> => {
      const rule = deepSeekProvider.states.messageCapText;
      if (rule === undefined) throw new Error('no rule');
      const a = new ChatAdapter({ ...deepSeekProvider, states: { messageCapText: { ...rule, retry } } }, window);
      const r = a.capRetry();
      a.dispose();
      return r;
    };
    expect(make({})).toEqual({ afterMs: 20_000, times: 3, whileShown: false });
    expect(make({ whileShown: true })).toEqual({ afterMs: 20_000, times: 3, whileShown: true });
    expect(make({ afterMs: 1, times: 99 })).toEqual({ afterMs: 1000, times: 5, whileShown: false });
    expect(make({ afterMs: 99_999_999, times: 0 })).toEqual({ afterMs: 600_000, times: 1, whileShown: false });
  });
});

describe('a speed limit notice right after Galamay own message', () => {
  it('waits 20 s, 40 s and 80 s, sends nothing while the notice stays (a site without whileShown), and ends as message_cap', async () => {
    const s = site(() => true);
    const run = begin(withRetry());
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(s.sent).toEqual([RESULT]);
    expect(run.a.state()).toBe('message_cap');
    // The first wait began: 20 s from now, try 1 of 3, and the controller holds the page's state.
    expect(run.waits).toHaveLength(1);
    expect(isWait(run.waits[0], 1, 20_000)).toBe(true);
    expect(run.c.holding()).toBe(true);
    const first = run.waits[0]?.at ?? 0;
    await tick(first - Date.now() - 100);
    expect(s.sent).toHaveLength(1);
    await tick(200);
    // The notice is still there and the site offers nothing: the next wait, twice as long.
    expect(s.sent).toHaveLength(1);
    expect(run.waits.at(-1)).toEqual({ at: first + 40_000, attempt: 2, of: 3 });
    await tick(40_000);
    expect(run.waits.at(-1)).toEqual({ at: first + 120_000, attempt: 3, of: 3 });
    expect(run.c.holding()).toBe(true);
    await tick(80_000);
    // After the last try: nothing was sent again, the wait is over, and the page's state is message_cap.
    expect(s.sent).toHaveLength(1);
    expect(run.waits.at(-1)).toBeNull();
    expect(run.c.holding()).toBe(false);
    expect(run.a.state()).toBe('message_cap');
    await tick(600_000);
    expect(s.sent).toHaveLength(1);
  });

  it('types the same message again when the notice is gone after the wait, once, and the wait ends', async () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.c.holding()).toBe(true);
    // The site takes its notice away (it shows a short while).
    s.notice()?.remove();
    await tick(20_000);
    await tick(3500);
    expect(s.sent).toEqual([RESULT, RESULT]);
    expect(run.waits.at(-1)).toBeNull();
    expect(run.c.holding()).toBe(false);
    // The page's own state is shown again: the second message was taken without a notice.
    expect(run.a.state()).not.toBe('message_cap');
    // And nothing more, however long it takes.
    await tick(300_000);
    expect(s.sent).toHaveLength(2);
  });

  it('a second refusal starts the second wait, 40 s, and the third message goes out after it', async () => {
    const s = site((n) => n <= 2);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    s.notice()?.remove();
    await tick(20_000);
    await tick(3500);
    // The second message was refused too: the wait is the second of three.
    expect(s.sent).toHaveLength(2);
    expect(isWait(run.waits.at(-1), 2, 40_000)).toBe(true);
    expect(run.c.holding()).toBe(true);
    s.notice()?.remove();
    await tick(40_000);
    await tick(3500);
    expect(s.sent).toEqual([RESULT, RESULT, RESULT]);
    expect(run.c.holding()).toBe(false);
  });

  it('with the site retry control shown and enabled, the message is typed again though the notice stays, and the control is never pressed', async () => {
    const s = site((n) => n === 1, true);
    const run = begin(withRetry('button.retry'));
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.a.state()).toBe('message_cap');
    await tick(20_000);
    await tick(3500);
    expect(s.sent).toEqual([RESULT, RESULT]);
    expect(s.retryClicks).toBe(0);
  });

  it('a retry control that is disabled or not there does not count', async () => {
    const s = site(() => true, true);
    $('button.retry').setAttribute('disabled', '');
    const run = begin(withRetry('button.retry'));
    expect(await sendResult(run)).toEqual({ ok: true });
    await tick(20_000 + 40_000 + 80_000 + 3500);
    expect(s.sent).toHaveLength(1);
    expect(s.retryClicks).toBe(0);
    expect(run.c.holding()).toBe(false);
  });

  it('no double send: a reply that came for the message ends the wait, and nothing is typed again', async () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.c.holding()).toBe(true);
    // The site answered after all (and took the notice away).
    s.notice()?.remove();
    s.answer('Here is the answer');
    await tick(8000);
    expect(run.done).not.toEqual([]);
    expect(run.c.holding()).toBe(false);
    expect(run.waits.at(-1)).toBeNull();
    await tick(300_000);
    expect(s.sent).toEqual([RESULT]);
  });

  it('a reply being written when the wait ends is not a refusal: nothing is typed again', async () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    s.notice()?.remove();
    // The site shows its stop control: a reply is being written.
    const round = $(ROUND);
    round.classList.remove('ds-button--disabled');
    await tick(20_000);
    await tick(3500);
    expect(s.sent).toHaveLength(1);
    expect(run.c.holding()).toBe(false);
  });

  it('a bot check at the end of the wait is not a speed limit: nothing is typed again', async () => {
    const s = site(() => true);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    const situation = vi.spyOn(run.a, 'capSituation').mockReturnValue('other');
    await tick(20_000);
    await tick(3500);
    expect(situation).toHaveBeenCalled();
    expect(s.sent).toHaveLength(1);
    expect(run.c.holding()).toBe(false);
    expect(run.waits.at(-1)).toBeNull();
  });

  it('the user speaking ends it', async () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.c.holding()).toBe(true);
    run.c.forget();
    expect(run.c.holding()).toBe(false);
    s.notice()?.remove();
    await tick(300_000);
    expect(s.sent).toHaveLength(1);
  });

  it('a notice more than RECENT_MS after the message is not its refusal', async () => {
    const s = site(() => false);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.c.holding()).toBe(false);
    await tick(RECENT_MS + 1000);
    // A notice appears now, under the last row.
    $(LIST).lastElementChild?.append(h('div', {}, [h('span', {}, [NOTICE])]));
    await tick(100);
    expect(run.a.state()).toBe('message_cap');
    expect(run.c.holding()).toBe(false);
    await tick(300_000);
    expect(s.sent).toHaveLength(1);
  });

  it('a notice with no message of Galamay before it (the user own refused message) is left alone', async () => {
    const s = site(() => false);
    const run = begin();
    await tick(100);
    $(LIST).lastElementChild?.append(h('div', {}, [h('span', {}, [NOTICE])]));
    await tick(100);
    expect(run.a.state()).toBe('message_cap');
    expect(run.c.holding()).toBe(false);
    await tick(300_000);
    expect(s.sent).toEqual([]);
  });

  it('a site without a retry rule never waits and never types again', async () => {
    const s = site(() => true);
    const spec = { ...deepSeekProvider, states: { messageCapText: { ...(deepSeekProvider.states.messageCapText ?? { selector: 'span', pattern: '^messages too frequent' }) } } };
    delete (spec.states.messageCapText as { retry?: unknown }).retry;
    const run = begin(spec);
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.a.state()).toBe('message_cap');
    expect(run.c.holding()).toBe(false);
    expect(run.waits).toEqual([]);
    await tick(600_000);
    expect(s.sent).toHaveLength(1);
  });

  it('every message of Galamay gets its own three tries', async () => {
    const s = site(() => true);
    const run = begin(withRetry());
    expect(await sendResult(run)).toEqual({ ok: true });
    await tick(20_000 + 40_000 + 80_000);
    expect(s.sent).toHaveLength(1);
    expect(run.c.holding()).toBe(false);
    // The user sends a message by hand and the AI answers; the next result is a new send.
    run.c.forget();
    s.notice()?.remove();
    s.answer('An answer');
    await tick(8000);
    const second = '[galamay results] c2 ok';
    expect(await sendResult(run, second)).toEqual({ ok: true });
    expect(s.sent).toEqual([RESULT, second]);
    expect(isWait(run.waits.at(-1), 1, 20_000)).toBe(true);
  });
});

describe('a notice that stays in the row of the refused message (whileShown)', () => {
  it('types the message again at the end of each wait, though the notice is still shown, and ends as message_cap after the last try', async () => {
    const s = site(() => true);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    expect(run.a.state()).toBe('message_cap');
    expect(isWait(run.waits[0], 1, 20_000)).toBe(true);
    await tick(20_000);
    await tick(3500);
    // The same text again, refused again: the notice of the new message starts the longer wait.
    expect(s.sent).toEqual([RESULT, RESULT]);
    expect(isWait(run.waits.at(-1), 2, 40_000)).toBe(true);
    expect(run.c.holding()).toBe(true);
    await tick(40_000);
    await tick(8000);
    expect(s.sent).toHaveLength(3);
    expect(isWait(run.waits.at(-1), 3, 80_000, 20_000)).toBe(true);
    await tick(80_000);
    await tick(8000);
    // The third resend is the last: its notice starts no wait, and the page's state is message_cap.
    expect(s.sent).toHaveLength(4);
    expect(run.waits.at(-1)).toBeNull();
    expect(run.c.holding()).toBe(false);
    expect(run.a.state()).toBe('message_cap');
    await tick(600_000);
    expect(s.sent).toHaveLength(4);
  });

  it('one resend is enough when the new message is taken', async () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    await tick(20_000);
    await tick(3500);
    expect(s.sent).toEqual([RESULT, RESULT]);
    expect(run.c.holding()).toBe(false);
    expect(run.a.state()).not.toBe('message_cap');
    await tick(300_000);
    expect(s.sent).toHaveLength(2);
  });

  it('a reply that came ends it: no double send while the notice is shown', async () => {
    const s = site(() => true);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    s.answer('Here is the answer');
    await tick(8000);
    expect(run.done).not.toEqual([]);
    expect(run.c.holding()).toBe(false);
    await tick(300_000);
    expect(s.sent).toEqual([RESULT]);
  });

  it('the user speaking, a reply being written and a bot check end it as before', async () => {
    const forgot = site(() => true);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    run.c.forget();
    await tick(300_000);
    expect(forgot.sent).toHaveLength(1);
    run.c.dispose();
    run.a.dispose();

    const writing = site(() => true);
    const run2 = begin();
    expect(await sendResult(run2)).toEqual({ ok: true });
    // A reply row is being written under the refused message (the notice is no longer in the last row) and the stop control shows.
    $(LIST).append(reply('900', 'Writing'));
    $(ROUND).classList.remove('ds-button--disabled');
    await tick(20_000);
    await tick(3500);
    expect(writing.sent).toHaveLength(1);
    expect(run2.c.holding()).toBe(false);
    run2.c.dispose();
    run2.a.dispose();

    const check = site(() => true);
    const run3 = begin();
    expect(await sendResult(run3)).toEqual({ ok: true });
    vi.spyOn(run3.a, 'capSituation').mockReturnValue('other');
    await tick(20_000);
    await tick(3500);
    expect(check.sent).toHaveLength(1);
    expect(run3.c.holding()).toBe(false);
  });

  it('never presses the site retry control', async () => {
    const s = site(() => true, true);
    const run = begin(withRetry('button.retry', true));
    expect(await sendResult(run)).toEqual({ ok: true });
    await tick(20_000 + 40_000 + 80_000 + 20_000);
    expect(s.sent.length).toBeGreaterThan(1);
    expect(s.retryClicks).toBe(0);
  });
});

describe('the adapter sends again only when asked to', () => {
  it('a plain send while the notice is shown is still refused', async () => {
    const s = site(() => true);
    const run = begin();
    expect(await sendResult(run)).toEqual({ ok: true });
    let result: unknown = null;
    void run.a.send('another', 'k2').then((r) => (result = r));
    await flush();
    await tick(3500);
    expect(result).toEqual({ ok: false, error: 'provider_message_cap' });
    expect(s.sent).toHaveLength(1);
  });

  it('capSituation tells the notice, a clear page and anything else', () => {
    const s = site((n) => n === 1);
    const run = begin();
    expect(run.a.capSituation()).toBe('clear');
    $(LIST).append(user('-8', 'x', NOTICE));
    expect(run.a.capSituation()).toBe('cap');
    expect(s.sent).toEqual([]);
    history.replaceState(null, '', '/settings/other');
    expect(run.a.capSituation()).toBe('other');
  });
});

describe('what the chip and the side panel say while it waits', () => {
  const resend = { at: 10_000 + 18_000, attempt: 1, of: 3 };
  const input = { state: 'running' as const, reason: null, cards: [], runningSince: new Map<string, number>(), typing: false, held: false };

  it('the activity is the held kind with the wait, never needs you', () => {
    const a = deriveActivity({ ...input, resend });
    expect(a).toEqual({ kind: 'held', resend });
    expect(a !== null && activityText(a, 10_000)).toBe('Waiting to send the results again, in 18 s: the site limits how fast messages come (try 1 of 3)');
    expect(a !== null && activityText(a, 10_000 + 17_500)).toContain('in 0 s');
    expect(ticks(a)).toBe(true);
  });

  it('without a wait the activity is as before', () => {
    expect(deriveActivity({ ...input })).toEqual({ kind: 'ai' });
    expect(deriveActivity({ ...input, held: true })).toEqual({ kind: 'held' });
    expect(ticks({ kind: 'held' })).toBe(false);
  });

  it('the page may show it: only numbers, and it survives the page filter and the reader', () => {
    const a = deriveActivity({ ...input, resend });
    const page = pageActivity(a);
    expect(page).toEqual({ kind: 'held', resend });
    expect(readActivity(JSON.parse(JSON.stringify(page)))).toEqual({ kind: 'held', resend });
    expect(readActivity({ kind: 'held', resend: { at: 'x', attempt: 1, of: 3 } })).toEqual({ kind: 'held' });
    expect(readActivity({ kind: 'ai', resend })).toEqual({ kind: 'ai' });
  });

  it('the page tells the background with a checked message', () => {
    expect(parseContentMessage({ k: 'resend', at: 123, attempt: 1, of: 3 })).toEqual({ k: 'resend', at: 123, attempt: 1, of: 3 });
    expect(parseContentMessage({ k: 'resend', at: null, attempt: 0, of: 0 })).toBeNull();
    expect(parseContentMessage({ k: 'resend', at: null, attempt: 0, of: 3 })).toEqual({ k: 'resend', at: null, attempt: 0, of: 3 });
    for (const bad of [{ at: 'x', attempt: 1, of: 3 }, { at: -1, attempt: 1, of: 3 }, { at: 1, attempt: 4, of: 3 }, { at: 1, attempt: 1, of: 99 }, { at: 1, attempt: 1.5, of: 3 }, { at: Number.NaN, attempt: 1, of: 3 }, {}]) {
      expect(parseContentMessage({ k: 'resend', ...bad })).toBeNull();
    }
  });

  it('a task that is not running shows no wait', () => {
    expect(deriveActivity({ ...input, state: 'done', resend })).toBeNull();
  });
});

describe('the controller on its own', () => {
  type Stub = CapRetryPage & { sends: string[]; seen: 'cap' | 'clear' | 'other' };

  function stub(over: Partial<CapRetryPage> = {}): Stub {
    const p: Stub = {
      sends: [],
      seen: 'cap',
      capRetry: () => ({ afterMs: 20_000, times: 3, whileShown: false }),
      capSituation: () => p.seen,
      capRetryOffered: () => false,
      pageFileWaiting: () => false,
      send: (text: string) => {
        p.sends.push(text);
        return Promise.resolve({ ok: true });
      },
      ...over,
    };
    return p;
  }

  it('waits, using no try, while a page file of the user may be in the message box', async () => {
    let waiting = true;
    const p = stub({ pageFileWaiting: () => waiting });
    const told: Array<number | null> = [];
    const c = new CapRetry(p, { waiting: (w) => told.push(w?.attempt ?? null) });
    c.sent({ text: 'results', key: 'k', files: [] });
    await vi.advanceTimersByTimeAsync(120_000);
    expect(p.sends).toEqual([]);
    expect(c.holding()).toBe(true);
    waiting = false;
    p.seen = 'clear';
    await vi.advanceTimersByTimeAsync(FILE_WAIT_MS);
    expect(p.sends).toEqual(['results']);
    expect(told).toContain(1);
    expect(told).not.toContain(2);
    c.dispose();
  });

  it('waits 20, 40 and 80 s, whatever the clock does between', async () => {
    const page = stub();
    const waits: Array<Waiting | null> = [];
    const c = new CapRetry(page, { waiting: (w) => waits.push(w) });
    c.sent({ text: 'r', key: null, files: [] });
    expect(waits).toEqual([{ at: 2_020_000, attempt: 1, of: 3 }]);
    await tick(20_000);
    expect(waits.at(-1)).toEqual({ at: 2_060_000, attempt: 2, of: 3 });
    await tick(40_000);
    expect(waits.at(-1)).toEqual({ at: 2_140_000, attempt: 3, of: 3 });
    await tick(80_000);
    expect(waits.at(-1)).toBeNull();
    expect(page.sends).toEqual([]);
    c.dispose();
  });

  it('sends the same text, key and files again when the page is clear, then ends', async () => {
    const page = stub();
    const waits: Array<Waiting | null> = [];
    const c = new CapRetry(page, { waiting: (w) => waits.push(w) });
    const file = new File(['x'], 'a.txt');
    const sent: unknown[] = [];
    page.send = (text, key, files, resend) => {
      sent.push([text, key, files, resend]);
      return Promise.resolve({ ok: true });
    };
    c.sent({ text: 'result', key: 'k9', files: [file] });
    page.seen = 'clear';
    await tick(20_000);
    expect(sent).toEqual([['result', 'k9', [file], true]]);
    expect(waits.at(-1)).toBeNull();
    expect(c.holding()).toBe(false);
    c.dispose();
  });

  it('a failed send ends it and keeps nothing to send again', async () => {
    const page = stub();
    const c = new CapRetry(page, { waiting: () => undefined });
    page.send = () => Promise.resolve({ ok: false, error: 'not_sent' });
    c.sent({ text: 'result', key: null, files: [] });
    page.seen = 'clear';
    await tick(20_000);
    expect(c.holding()).toBe(false);
    page.seen = 'cap';
    c.state('message_cap');
    expect(c.holding()).toBe(false);
    c.dispose();
  });

  it('a send that throws is a failed send', async () => {
    const page = stub();
    const c = new CapRetry(page, { waiting: () => undefined });
    page.send = () => Promise.reject(new Error('page gone'));
    c.sent({ text: 'result', key: null, files: [] });
    page.seen = 'clear';
    await tick(20_000);
    expect(c.holding()).toBe(false);
    c.dispose();
  });

  it('with whileShown it sends at the end of each wait although the notice is shown', async () => {
    const page = stub({ capRetry: () => ({ afterMs: 20_000, times: 3, whileShown: true }) });
    const c = new CapRetry(page, { waiting: () => undefined });
    c.sent({ text: 'r', key: null, files: [] });
    await tick(20_000);
    expect(page.sends).toEqual(['r']);
    c.dispose();
  });

  it('without whileShown it does not send while the notice is shown', async () => {
    const page = stub();
    const c = new CapRetry(page, { waiting: () => undefined });
    c.sent({ text: 'r', key: null, files: [] });
    await tick(140_000);
    expect(page.sends).toEqual([]);
    c.dispose();
  });

  it('after a resend the notice shown again starts the next wait, and after the third resend there is none', async () => {
    const page = stub();
    const waits: Array<Waiting | null> = [];
    const c = new CapRetry(page, { waiting: (w) => waits.push(w) });
    c.sent({ text: 'r', key: null, files: [] });
    page.seen = 'clear';
    // Each resend is refused again as soon as it is typed.
    page.send = (text) => {
      page.sends.push(text);
      page.seen = 'cap';
      return Promise.resolve({ ok: true });
    };
    await tick(20_000);
    expect(waits.at(-1)).toEqual({ at: Date.now() + 40_000, attempt: 2, of: 3 });
    page.seen = 'clear';
    await tick(40_000);
    expect(waits.at(-1)).toEqual({ at: Date.now() + 80_000, attempt: 3, of: 3 });
    page.seen = 'clear';
    await tick(80_000);
    expect(page.sends).toHaveLength(3);
    expect(waits.at(-1)).toBeNull();
    expect(c.holding()).toBe(false);
    c.dispose();
  });

  it('a page that is not on the speed limit when the notice state comes does nothing', () => {
    const page = stub({ capRetry: () => null });
    const waits: Array<Waiting | null> = [];
    const c = new CapRetry(page, { waiting: (w) => waits.push(w) });
    c.sent({ text: 'r', key: null, files: [] });
    c.state('message_cap');
    c.state('busy');
    expect(waits).toEqual([]);
    expect(c.holding()).toBe(false);
    c.dispose();
  });
});

// @vitest-environment jsdom
/**
 * A chat tab that is not the one in front (2026-12-15, seen live): several
 * sites stop drawing, a sent message and a reply do not show until the tab is
 * looked at, and everything goes on by itself when it comes to the front.
 * While the tab is hidden the adapter must not take that for a broken page
 * (the stall rule, a send not seen sent, a part of the page not found), and
 * when it is shown again it clears the stall, reads the page at once and
 * judges the state again. `document.visibilityState` is set by hand here.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, PROBLEM_HOLD_MS, SHOWN_RECHECK_MS, type AdapterHooks, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { answerFrom } from '../../src/shared/probe.ts';
import { parseContentMessage } from '../../src/shared/internal.ts';
import { pageNoteText } from '../../src/ui/lib/text.ts';

const PROMPT = '[galamay results] go on';
const REPLY = 'Here is the answer to your question.';

let nextMsg = 1;
/** What the page draws for a sent text; an empty text draws nothing. */
let render: (text: string) => string = (t) => t;
let visibility: 'visible' | 'hidden' = 'visible';

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

function buildPage(path: string): void {
  document.body.replaceChildren();
  const list = document.createElement('main');
  list.id = 'messages';
  const composer = document.createElement('textarea');
  composer.id = 'composer';
  const send = document.createElement('button');
  send.id = 'send';
  const stop = document.createElement('button');
  stop.id = 'stop';
  stop.hidden = true;
  document.body.append(list, composer, send, stop);
  send.addEventListener('click', () => {
    const c = $('#composer') as HTMLTextAreaElement;
    if (c.value.trim() === '') return;
    const shown = render(c.value);
    c.value = '';
    if (shown !== '') addUser(shown);
  });
  history.replaceState(null, '', path);
}

function addUser(text: string): HTMLElement {
  const m = document.createElement('div');
  m.dataset['role'] = 'user';
  m.dataset['messageId'] = `u${nextMsg++}`;
  m.textContent = text;
  $('#messages').append(m);
  return m;
}

function startReply(): HTMLElement {
  $('#stop').hidden = false;
  const m = document.createElement('div');
  m.dataset['role'] = 'assistant';
  m.dataset['messageId'] = `a${nextMsg++}`;
  const c = document.createElement('div');
  c.className = 'msg-content';
  m.append(c);
  $('#messages').append(m);
  return m;
}

function stream(m: HTMLElement, text: string): void {
  const c = m.querySelector('.msg-content');
  if (!c) throw new Error('no content');
  c.replaceChildren();
  const p = document.createElement('p');
  p.textContent = text;
  c.append(p);
}

function finishReply(m: HTMLElement): void {
  $('#stop').hidden = true;
  const a = document.createElement('div');
  a.className = 'msg-actions';
  m.append(a);
}

const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

/** The tab goes to the background, or comes to the front. */
function setVisibility(v: 'visible' | 'hidden'): void {
  visibility = v;
  document.dispatchEvent(new Event('visibilitychange'));
}

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
  visibility = 'visible';
  render = (t) => t;
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility });
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
  Reflect.deleteProperty(document, 'visibilityState');
});

interface Run {
  a: ChatAdapter;
  done: Reply[];
  states: string[];
}

function open(hooks: AdapterHooks = {}, path = '/c/chat1', spec: ProviderSpec = mockProvider): Run {
  buildPage(path);
  const done: Reply[] = [];
  const states: string[] = [];
  const a = new ChatAdapter(spec, window, { onDone: (r) => done.push(r), onState: (s) => states.push(s), ...hooks });
  adapter = a;
  a.start();
  return { a, done, states };
}

/** Galamay's own message goes out and is seen sent; a reply is now awaited. */
async function sent(a: ChatAdapter): Promise<void> {
  const res = a.send(PROMPT);
  await tick(50);
  await expect(res).resolves.toEqual({ ok: true });
}

const texts = (a: ChatAdapter): string[] => a.traceList().map((e) => e.text);
const stallMs = mockProvider.stallMs;

describe('the state of a chat page at the start', () => {
  it('traces whether the tab is shown or hidden when the adapter starts', () => {
    const { a } = open();
    expect(texts(a)).toContain('tab shown at=start');
    a.dispose();
    visibility = 'hidden';
    const b = open();
    expect(texts(b.a)).toContain('tab hidden at=start');
  });

  it('a page that is not told its visibility (the default of the test window) is not hidden', () => {
    Reflect.deleteProperty(document, 'visibilityState');
    const { a } = open();
    expect(a.isHidden()).toBe(false);
  });

  it('traces a tab that goes to the background and comes back', () => {
    const { a } = open();
    setVisibility('hidden');
    setVisibility('visible');
    const t = texts(a).filter((x) => x.startsWith('tab '));
    expect(t).toEqual(['tab shown at=start', 'tab hidden', 'tab shown aside=false']);
  });
});

describe('the stall rule in a background tab', () => {
  it('a reply that does not move for the whole wait is not a stalled reply while the tab is hidden', async () => {
    const { a, states } = open();
    await sent(a);
    expect(a.state()).toBe('busy');
    setVisibility('hidden');
    await tick(stallMs + 100);
    expect(a.state()).toBe('busy');
    expect(states).not.toContain('needs_user');
    expect(texts(a)).toContain('aside stall why=tab_hidden');
    // Said to the side panel, so the user can open the tab.
    expect(a.notes()).toEqual(['background']);
  });

  it('shown again: the wait starts anew, so a reply that really stops after that is a stall, and not before', async () => {
    const { a, states } = open();
    await sent(a);
    setVisibility('hidden');
    await tick(stallMs + 100);
    setVisibility('visible');
    expect(a.notes()).toEqual([]);
    expect(a.state()).toBe('busy');
    await tick(stallMs - 100);
    expect(a.state()).toBe('busy');
    await tick(200);
    expect(a.state()).toBe('needs_user');
    expect(states.filter((s) => s === 'needs_user')).toHaveLength(1);
  });

  it('a stall that was reported while the tab was shown is cleared when it comes back after a time hidden', async () => {
    const { a } = open();
    await sent(a);
    await tick(stallMs + 100);
    expect(a.state()).toBe('needs_user');
    setVisibility('hidden');
    setVisibility('visible');
    expect(a.state()).toBe('busy');
  });

  it('the state is judged again when the tab is shown, and told to the app through the usual hook', async () => {
    const { a, states } = open();
    await sent(a);
    await tick(stallMs + 100);
    expect(states.at(-1)).toBe('needs_user');
    setVisibility('hidden');
    setVisibility('visible');
    expect(states.at(-1)).toBe('busy');
  });
});

describe('a reply drawn while the tab was hidden', () => {
  it('is reported at once when the tab is shown, by the recheck and not at its timer, and only once', async () => {
    const { a, done } = open();
    await sent(a);
    // The expectation is lost, as in the live trace; only the recheck can still report the reply.
    const inner = a as unknown as { expect: unknown; current: unknown };
    inner.expect = null;
    inner.current = null;
    setVisibility('hidden');
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    // The timed recheck at 3 s notes the reply and, at 6 s, would report it; the tab is shown before that.
    await tick(5600);
    expect(done).toEqual([]);
    setVisibility('visible');
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
    expect(texts(a).filter((x) => x.startsWith('reply_recovered'))).toHaveLength(1);
    await tick(60_000);
    expect(done).toHaveLength(1);
  });

  it('a reply the page drew a moment ago, read for the first time at the return, is reported after the second reading and once', async () => {
    const { a, done } = open();
    await tick(6000);
    await sent(a);
    const inner = a as unknown as { expect: unknown; current: unknown };
    inner.expect = null;
    inner.current = null;
    setVisibility('hidden');
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    // The message is older than 5 s by now, but no reading of the reply has been made yet.
    await tick(5200);
    setVisibility('visible');
    await tick(SHOWN_RECHECK_MS + 20);
    expect(done).toHaveLength(1);
    await tick(60_000);
    expect(done).toHaveLength(1);
  });

  it('the normal way: the reply the page draws on return is reported once, with the expectation open', async () => {
    const { a, done } = open();
    await sent(a);
    setVisibility('hidden');
    await tick(stallMs + 100);
    setVisibility('visible');
    const m = startReply();
    await tick(50);
    stream(m, REPLY);
    await tick(50);
    finishReply(m);
    await tick(1500);
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
    await tick(60_000);
    expect(done).toHaveLength(1);
  });
});

describe('a site that draws a reply only while its tab is shown (Qwen)', () => {
  const spec: ProviderSpec = { ...mockProvider, settleAfterDone: true, settleMs: 1500, drawsOnlyShown: true };
  const PART = REPLY.slice(0, 11);

  it.each([
    ['the normal way', false],
    ['by the recheck, with the expectation lost', true],
  ] as const)('a reply that ended in the background half drawn waits for the tab and is read whole, once: %s', async (_name, lost) => {
    const { a, done } = open({}, '/c/chat1', spec);
    await sent(a);
    const m = startReply();
    stream(m, PART);
    await tick(50);
    setVisibility('hidden');
    finishReply(m);
    if (lost) {
      const inner = a as unknown as { expect: unknown; current: unknown };
      inner.expect = null;
      inner.current = null;
    }
    await tick(60_000);
    expect(done).toEqual([]);
    setVisibility('visible');
    // The site goes on drawing a moment after the tab is shown.
    await tick(700);
    expect(done).toEqual([]);
    stream(m, REPLY);
    await tick(20_000);
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
  });

  it('a reply that ended a moment before the tab was hidden waits too, and a shown tab waits for nothing more', async () => {
    const { a, done } = open({}, '/c/chat1', spec);
    await sent(a);
    const m = startReply();
    stream(m, PART);
    finishReply(m);
    await tick(500);
    setVisibility('hidden');
    await tick(10_000);
    expect(done).toEqual([]);
    setVisibility('visible');
    await tick(1600);
    expect(done).toEqual([{ turn: 1, text: PART, complete: true }]);
  });
});

describe('a part of the page not found, and a send not seen, in a background tab', () => {
  it('a missing message list is no problem while hidden, however long, and is held again when shown if it is still missing', async () => {
    const { a } = open();
    await tick(100);
    $('#messages').remove();
    setVisibility('hidden');
    await tick(PROBLEM_HOLD_MS + 500);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('ready');
    expect(texts(a)).toContain('aside problem why=tab_hidden');
    setVisibility('visible');
    await tick(PROBLEM_HOLD_MS + 500);
    expect(a.problems()).toEqual(['messages']);
    expect(a.state()).toBe('error');
  });

  it('a send the page draws as something else is no unconfirmed send while hidden: the check does not fail, and the words are there', async () => {
    const { a } = open();
    render = (t) => `Sent: ${t.toUpperCase()}`;
    setVisibility('hidden');
    const res = a.send(PROMPT, 'k1');
    await tick(15_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    const reading = a.probe();
    expect(reading.unconfirmedSend).toBe(false);
    expect(reading.hidden).toBe(true);
    expect(answerFrom(reading).ok).toBe(true);
    expect(texts(a)).toContain('aside unconfirmed_send why=tab_hidden');
    expect(a.notes()).toEqual(['background']);
  });

  it('the same send while the tab is shown is flagged as before', async () => {
    const { a } = open();
    render = (t) => `Sent: ${t.toUpperCase()}`;
    const res = a.send(PROMPT, 'k1');
    await tick(15_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    expect(a.probe().unconfirmedSend).toBe(true);
    expect(a.probe().hidden).toBe(false);
    expect(answerFrom(a.probe()).ok).toBe(false);
  });
});

describe("Galamay's own message pressed in a background tab", () => {
  /** Z.ai: a press in the background does nothing until the tab is shown; then the message goes out. */
  function lazySite(): { clicks: () => number } {
    let clicks = 0;
    const pending: Array<() => void> = [];
    $('#send').addEventListener(
      'click',
      (e) => {
        clicks++;
        if (visibility === 'visible') return;
        e.stopImmediatePropagation();
        pending.push(() => $('#send').click());
      },
      { capture: true },
    );
    document.addEventListener('visibilitychange', () => {
      if (visibility === 'visible') for (const go of pending.splice(0)) setTimeout(go, 200);
    });
    return { clicks: () => clicks };
  }

  it('waits for the tab, is pressed once, and is seen sent when the tab is shown', async () => {
    const parked: Array<[string, boolean]> = [];
    const { a } = open({ onSendParked: (key, on) => parked.push([key, on]) });
    const site = lazySite();
    setVisibility('hidden');
    let result: unknown = null;
    void a.send(PROMPT, 'k1').then((r) => (result = r));
    await tick(15_000);
    expect(parked).toEqual([['k1', true]]);
    await tick(20 * 60_000);
    expect(result).toBeNull();
    expect(site.clicks()).toBe(1);
    expect(a.notes()).toEqual(['background']);
    expect(a.state()).not.toBe('error');
    setVisibility('visible');
    await tick(1000);
    expect(result).toEqual({ ok: true });
    expect(parked).toEqual([
      ['k1', true],
      ['k1', false],
    ]);
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(1);
  });

  it('waits also when the site draws the row at once but leaves it empty until the tab is shown (Qwen)', async () => {
    const parked: Array<[string, boolean]> = [];
    const { a } = open({ onSendParked: (key, on) => parked.push([key, on]) });
    let row: Element | null = null;
    let text = '';
    $('#send').addEventListener(
      'click',
      (e) => {
        if (visibility === 'visible') return;
        e.stopImmediatePropagation();
        const box = $('#composer') as HTMLTextAreaElement;
        text = box.value;
        box.value = '';
        row = addUser('');
      },
      { capture: true },
    );
    setVisibility('hidden');
    let result: unknown = null;
    void a.send(PROMPT, 'k3').then((r) => (result = r));
    await tick(10 * 60_000);
    expect(row).not.toBeNull();
    expect(result).toBeNull();
    expect(parked).toEqual([['k3', true]]);
    setVisibility('visible');
    (row as unknown as Element).textContent = text;
    await tick(1000);
    expect(result).toEqual({ ok: true });
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(1);
  });

  it('is pressed again once the tab is shown when the site had ignored the press', async () => {
    const { a } = open();
    let ignore = true;
    $('#send').addEventListener('click', (e) => (ignore ? e.stopImmediatePropagation() : undefined), { capture: true });
    setVisibility('hidden');
    let result: unknown = null;
    void a.send(PROMPT, 'k1').then((r) => (result = r));
    await tick(60_000);
    expect(result).toBeNull();
    ignore = false;
    setVisibility('visible');
    await tick(22_000);
    expect(result).toEqual({ ok: true });
    expect(document.querySelectorAll('[data-role="user"]')).toHaveLength(1);
  });

  it('ends as not_sent when Galamay is switched off meanwhile', async () => {
    const parked: boolean[] = [];
    const { a } = open({ onSendParked: (_key, on) => parked.push(on) });
    lazySite();
    setVisibility('hidden');
    let result: unknown = null;
    void a.send(PROMPT, 'k1').then((r) => (result = r));
    await tick(15_000);
    a.setActive(false);
    await tick(500);
    expect(result).toEqual({ ok: false, error: 'not_sent' });
    expect(parked).toEqual([true, false]);
  });
});

describe('the words for the user', () => {
  it('the note reaches the side panel through the page notes, in plain words, and passes the checks of a page message', () => {
    expect(pageNoteText('background', 'DeepSeek')).toBe("This chat's page is not on screen: its tab is in the background, or another window covers the browser. Show it so the site goes on.");
    const m = parseContentMessage({ k: 'state', chatId: null, session: 'abcdefghijklmnopqrstuv', state: 'busy', notes: ['background'] });
    expect(m).toMatchObject({ k: 'state', notes: ['background'] });
  });

  it('no note while the tab is in the background and nothing waits for the page', () => {
    const { a } = open();
    setVisibility('hidden');
    expect(a.notes()).toEqual([]);
  });
});

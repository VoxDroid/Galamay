// @vitest-environment jsdom
/**
 * The tolerant match (src/shared/own-text.ts) in the adapter: the last
 * resort, after the normal rule has failed, for a message of Galamay's that
 * is on its way or tracked. It confirms a send the page draws its own way,
 * says so in the trace (`match=alike`) and in the probe (`looseMatch`, page
 * only; `probeOk` does not change), and it never takes a message that nothing
 * was sent for. Run on the mock chat page with fake timers.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, OWN_TEXT_CUT_MIN_CHARS, RECHECK_MS, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { answerFrom } from '../../src/shared/probe.ts';

/** Made-up lines, each long enough (12 letters and digits) to be counted. */
const LINES = Array.from({ length: 16 }, (_, i) => `Line ${String(i)}: the grey ferry crosses the bay at number ${String(i * 7)}.`);
const LONG = LINES.join('\n');
/** The same text as a markdown page draws it: list markers in front of the lines, no line breaks, the colons gone, a label word added. */
const ALIKE = ['Galamay', ...LINES.map((l) => `* ${l.replace(':', '')}`)].join(' ');

let render: (text: string) => string;
let adapter: ChatAdapter | null = null;
let n = 0;
let expects: number[] = [];
let users: string[] = [];
let done: Reply[] = [];

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

function addUser(text: string): HTMLElement {
  const m = document.createElement('div');
  m.dataset['role'] = 'user';
  m.dataset['messageId'] = `u${n++}`;
  m.textContent = text;
  $('#messages').append(m);
  return m;
}

function buildPage(): void {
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
  history.replaceState(null, '', '/c/chat1');
  send.addEventListener('click', () => {
    const c = $('#composer') as HTMLTextAreaElement;
    if (c.value.trim() === '') return;
    const shown = render(c.value);
    c.value = '';
    addUser(shown);
  });
}

beforeEach(() => {
  vi.useFakeTimers();
  buildPage();
  render = (t) => t;
  expects = [];
  users = [];
  done = [];
  adapter = new ChatAdapter(mockProvider, window, {
    onExpect: (t) => expects.push(t),
    onUserMessage: (t) => users.push(t),
    onDone: (r) => done.push(r),
  });
  adapter.start();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

const a = (): ChatAdapter => adapter as ChatAdapter;
const texts = (): string[] => a().traceList().map((e) => e.text);
const claimed = (): string[] => texts().filter((x) => x.startsWith('user_claimed'));

async function finish<T>(p: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(15_000);
  return p;
}

describe('a send of Galamay\'s that the page draws its own way', () => {
  it('the text is long enough for the tolerant rule, and the page text is not the sent text by the normal rule', () => {
    expect(LONG.length).toBeGreaterThan(200);
    expect(ALIKE.replace(/\s+/g, '')).not.toBe(LONG.replace(/\s+/g, ''));
  });

  it('send: confirmed, claimed as alike, never reported as the user\'s, and the probe says the site has drifted', async () => {
    render = () => ALIKE;
    const r = await finish(a().send(LONG, 'k1'));
    expect(r).toEqual({ ok: true });
    expect(claimed()).toEqual(['user_claimed how=send turn=1 match=alike']);
    expect(expects).toEqual([1]);
    expect(users).toEqual([]);
    const reading = a().probe();
    expect(reading.looseMatch).toBe(true);
    // The verdict does not change for it, and it is not on the wire.
    expect(reading.unconfirmedSend).toBe(false);
    expect(answerFrom(reading).ok).toBe(true);
    expect(Object.keys(answerFrom(reading))).not.toContain('looseMatch');
  });

  it('send: drawn as it was typed, the normal rule takes it and the flag stays down', async () => {
    const r = await finish(a().send(LONG, 'k1'));
    expect(r).toEqual({ ok: true });
    expect(claimed()).toEqual(['user_claimed how=send turn=1 match=exact']);
    expect(a().probe().looseMatch).toBe(false);
  });

  it('say: claimed as alike and reported once as the user\'s message, with the text as typed', async () => {
    render = () => ALIKE;
    const r = await finish(a().say(LONG));
    expect(r).toEqual({ ok: true });
    expect(claimed()).toEqual(['user_claimed how=say turn=1 match=alike']);
    expect(users).toEqual([LONG]);
    expect(a().probe().looseMatch).toBe(true);
  });

  it('a short text is never taken by the tolerant rule: as before, not sent, and the page is flagged as unconfirmed', async () => {
    const short = LINES.slice(0, 2).join('\n');
    render = (t) => `Sent: ${t.toUpperCase()}`;
    const r = await finish(a().send(short, 'k1'));
    expect(r).toEqual({ ok: false, error: 'not_sent' });
    expect(claimed()).toEqual([]);
    const reading = a().probe();
    expect(reading.looseMatch).toBe(false);
    expect(reading.unconfirmedSend).toBe(true);
    expect(answerFrom(reading).ok).toBe(false);
  });

  it('a long text drawn as another text is not taken either', async () => {
    render = () => LINES.slice(0, 5).map((l) => l.toUpperCase().split('').reverse().join('')).join(' ');
    const r = await finish(a().send(LONG, 'k1'));
    expect(r).toEqual({ ok: false, error: 'not_sent' });
    expect(claimed()).toEqual([]);
    expect(a().probe().looseMatch).toBe(false);
  });
});

describe('a message that nothing was sent for is never taken by the tolerant rule', () => {
  it('a long message that looks like the one sent a minute ago is not Galamay\'s and not claimed', async () => {
    const r = await finish(a().send(LONG, 'k1'));
    expect(r).toEqual({ ok: true });
    expect(expects).toEqual([1]);
    await vi.advanceTimersByTimeAsync(70_000);
    addUser(ALIKE);
    await vi.advanceTimersByTimeAsync(1000);
    expect(expects).toEqual([1]);
    expect(claimed()).toHaveLength(1);
    expect(a().probe().looseMatch).toBe(false);
  });
});

describe('the recheck compares the last user message with what was sent', () => {
  const REPLY = 'Here is the answer to your question.';

  function startReply(): HTMLElement {
    $('#stop').hidden = false;
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    m.dataset['messageId'] = `a${n++}`;
    const c = document.createElement('div');
    c.className = 'msg-content';
    const p = document.createElement('p');
    p.textContent = REPLY;
    c.append(p);
    m.append(c);
    $('#messages').append(m);
    return m;
  }

  function finishReply(m: HTMLElement): void {
    $('#stop').hidden = true;
    const marker = document.createElement('div');
    marker.className = 'msg-actions';
    m.append(marker);
  }

  async function lost(userText: string): Promise<void> {
    const r = await finish(a().send(LONG, 'k1'));
    expect(r).toEqual({ ok: true });
    // The page draws the message again its own way, and the expectation is lost.
    const last = [...document.querySelectorAll('#messages [data-role="user"]')].at(-1);
    if (last) last.textContent = userText;
    const inner = a() as unknown as { expect: unknown; current: unknown };
    inner.expect = null;
    inner.current = null;
    finishReply(startReply());
    await vi.advanceTimersByTimeAsync(RECHECK_MS * 4);
  }

  it('the last user message drawn another way still is the message sent: the reply is recovered, and the flag is raised', async () => {
    await lost(ALIKE);
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
    expect(texts().some((x) => x.startsWith('reply_recovered turn=1'))).toBe(true);
    expect(a().probe().looseMatch).toBe(true);
  });

  it('the last user message is another text: nothing is recovered', async () => {
    await lost('A different question, asked in the meantime, about the weather in the north.');
    expect(done).toEqual([]);
    expect(a().probe().looseMatch).toBe(false);
  });
});

describe('the fold\'s recognition of a cut first message', () => {
  const SENT = Array.from({ length: 80 }, (_, i) => `Entry ${String(i)} says that the lamp near gate number ${String(i * 3)} is lit.`).join('\n');
  const cutOwn = (shown: string, sent: string | null): boolean => (a() as unknown as { cutOwn(s: string, t: string | null): boolean }).cutOwn(shown, sent);

  it('the start of the sent text counts as before, from OWN_TEXT_CUT_MIN_CHARS on', () => {
    expect(cutOwn(SENT.slice(0, OWN_TEXT_CUT_MIN_CHARS + 500), SENT)).toBe(true);
  });

  it('a start that the page drew its own way (markers instead of line starts, a label word) counts through the tolerant rule', () => {
    const start = SENT.split('\n').slice(0, 40).map((l) => `- ${l}`).join('\n');
    expect(cutOwn(`Galamay\n${start}`, SENT)).toBe(true);
  });

  it('another text does not count, and without the sent text only the length is told, as before', () => {
    const other = Array.from({ length: 60 }, (_, i) => `Another line ${String(i)} about nothing the sender wrote at all here.`).join('\n');
    expect(cutOwn(other, SENT)).toBe(false);
    expect(cutOwn(other, null)).toBe(true);
  });
});

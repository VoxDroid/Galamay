// @vitest-environment jsdom
/**
 * The recheck of a finished reply that was missed (the safety net of the
 * adapter): every `RECHECK_MS`, a reply that sits on the page after the
 * message last sent and was never reported is reported, under the rules
 * of `recheck` in src/content/adapter.ts. Run on the mock chat page with
 * fake timers.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, RECHECK_AFTER_MS, RECHECK_MS, type Reply } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';

const PROMPT = '[galamay results] go on';
const REPLY = 'Here is the answer to your question.';

let nextMsg = 1;
/** While true, the send button does nothing: the page takes the press and shows no message. */
let sendIdle = false;

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

function buildPage(path: string): void {
  document.body.replaceChildren();
  sendIdle = false;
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
    if (sendIdle || c.value.trim() === '') return;
    addUser(c.value);
    c.value = '';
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

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

interface Run {
  a: ChatAdapter;
  done: Reply[];
}

/** An adapter on a chat page (or `/`), ready. */
function open(path = '/c/chat1'): Run {
  buildPage(path);
  const done: Reply[] = [];
  const a = new ChatAdapter(mockProvider, window, { onDone: (r) => done.push(r) });
  adapter = a;
  a.start();
  return { a, done };
}

/** Galamay's own message goes out and is seen sent. */
async function sent(a: ChatAdapter): Promise<void> {
  const res = a.send(PROMPT);
  await tick(50);
  await expect(res).resolves.toEqual({ ok: true });
}

/** The state the live trace showed: the reply is written while no reply is awaited (the expectation was lost). */
function loseExpectation(a: ChatAdapter): void {
  const inner = a as unknown as { expect: unknown; current: unknown };
  inner.expect = null;
  inner.current = null;
}

const texts = (a: ChatAdapter): string[] => a.traceList().map((e) => e.text);
const recovered = (a: ChatAdapter): string[] => texts(a).filter((x) => x.startsWith('reply_recovered'));

describe('the recheck of a finished reply that was missed', () => {
  it('the constants', () => {
    expect(RECHECK_MS).toBe(3000);
    expect(RECHECK_AFTER_MS).toBe(5000);
  });

  it('a reply that finished while no expectation was open is recovered once, after two rechecks and 5 s', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    await tick(100);
    stream(m, REPLY);
    await tick(100);
    finishReply(m);
    await tick(100);
    // Nothing went out the normal way: nobody awaits it.
    expect(done).toEqual([]);
    expect(texts(a)).toContain('reply_dropped turn=0 why=no_expect');
    // The first recheck (3 s) only notes the reply; the second (6 s) finds it unchanged and 5 s old.
    await tick(RECHECK_MS);
    expect(done).toEqual([]);
    await tick(RECHECK_MS - 400);
    expect(done).toEqual([]);
    await tick(400);
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
    expect(recovered(a)).toEqual([`reply_recovered turn=1 chars=${REPLY.length} why=no_expect`]);
    // Once only, however long the page stays as it is.
    await tick(60_000);
    expect(done).toHaveLength(1);
    expect(recovered(a)).toHaveLength(1);
  });

  it('not before the message is 5 s old', async () => {
    const { a, done } = open();
    await tick(RECHECK_MS - 100);
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    // Rechecks at 3 s and 6 s of the page: the message is 0.1 s and 3.1 s old. The third (9 s) is 6.1 s old.
    await tick(150);
    await tick(RECHECK_MS);
    expect(done).toEqual([]);
    await tick(RECHECK_MS);
    expect(done).toHaveLength(1);
  });

  it('not while the page is writing (the stop control shows), and then after it stops', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    // A marker on the reply but the stop control still shows.
    const marker = document.createElement('div');
    marker.className = 'msg-actions';
    m.append(marker);
    await tick(30_000);
    expect(done).toEqual([]);
    expect(recovered(a)).toEqual([]);
    $('#stop').hidden = true;
    await tick(RECHECK_MS * 2 + 100);
    expect(done).toHaveLength(1);
  });

  it('not before the reply has its done marker', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    $('#stop').hidden = true;
    await tick(30_000);
    expect(done).toEqual([]);
    const marker = document.createElement('div');
    marker.className = 'msg-actions';
    m.append(marker);
    await tick(RECHECK_MS * 2 + 100);
    expect(done).toHaveLength(1);
  });

  it('not while the reply still changes: its text must be the same on two rechecks in a row', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, 'first part');
    finishReply(m);
    await tick(RECHECK_MS * 2 - 100);
    // Changes between rechecks: the count starts again.
    stream(m, 'first part and the second');
    await tick(RECHECK_MS);
    expect(done).toEqual([]);
    await tick(RECHECK_MS);
    expect(done).toEqual([{ turn: 1, text: 'first part and the second', complete: true }]);
  });

  it('not when the last user message is someone else\'s text, however finished the reply after it is', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(100);
    // Another message by someone else comes last (history the page loaded, another person), with its own reply.
    addUser('A different question that Galamay never sent.');
    const other = startReply();
    stream(other, 'Another answer.');
    finishReply(other);
    await tick(60_000);
    expect(done).toEqual([]);
    expect(recovered(a)).toEqual([]);
  });

  it('never a reply that comes before the message: only after it, in document order', async () => {
    const { a, done } = open();
    // A finished reply is already on the page, then the message is sent.
    const old = startReply();
    stream(old, 'An old answer.');
    finishReply(old);
    await tick(100);
    await sent(a);
    loseExpectation(a);
    await tick(60_000);
    expect(done).toEqual([]);
    expect(recovered(a)).toEqual([]);
  });

  it('not twice: once reported, and not when the turn was already reported', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(RECHECK_MS * 3);
    expect(done).toHaveLength(1);
    // The record is lost again (as if the message had never been marked): the adapter's own check stops it.
    const inner = a as unknown as { lastSent: { reported: boolean } | null };
    if (inner.lastSent !== null) inner.lastSent.reported = false;
    await tick(RECHECK_MS * 4);
    expect(done).toHaveLength(1);
    expect(texts(a).filter((x) => x === 'recheck skip why=already_reported')).toHaveLength(1);
    expect(recovered(a)).toHaveLength(1);
    await tick(RECHECK_MS * 10);
    expect(texts(a).filter((x) => x === 'recheck skip why=already_reported')).toHaveLength(1);
  });

  it('a reply that ended the normal way is reported by the normal path, and the recheck then does nothing', async () => {
    const { a, done } = open();
    await sent(a);
    const m = startReply();
    await tick(100);
    stream(m, REPLY);
    await tick(100);
    finishReply(m);
    await tick(1000);
    expect(done).toEqual([{ turn: 1, text: REPLY, complete: true }]);
    expect(texts(a)).toContain(`reply_reported turn=1 chars=${REPLY.length} complete=true waited=0`);
    const inner = a as unknown as { lastSent: { reported: boolean; turn: number } | null };
    expect(inner.lastSent).toMatchObject({ turn: 1, reported: true });
    await tick(60_000);
    expect(done).toHaveLength(1);
    expect(recovered(a)).toEqual([]);
    expect(texts(a).some((x) => x.startsWith('recheck'))).toBe(false);
  });

  it('after a real change of chat nothing is recovered', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(100);
    // The user opens another chat; the page still holds the same rows (the other chat's own, drawn alike).
    history.replaceState(null, '', '/c/chat2');
    $('#messages').append(document.createElement('i'));
    await tick(60_000);
    expect(texts(a)).toContain('chat_switched kept=false why=other_chat');
    expect(done).toEqual([]);
    expect(recovered(a)).toEqual([]);
  });

  it('an id that arrives for the same chat does not clear it', async () => {
    const { a, done } = open('/');
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(100);
    const inner = a as unknown as { lastSent: unknown };
    expect(inner.lastSent).not.toBeNull();
    // The id arrives; the message sent is on the page, so the chat is simply the same one.
    history.replaceState(null, '', '/c/chat1');
    $('#messages').append(document.createElement('i'));
    await tick(100);
    expect(inner.lastSent).not.toBeNull();
    await tick(RECHECK_MS * 3);
    expect(done).toHaveLength(1);
    expect(recovered(a)).toHaveLength(1);
  });

  it('switched off: nothing is recovered, and it is forgotten', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(100);
    a.setActive(false);
    await tick(60_000);
    expect(done).toEqual([]);
    a.setActive(true);
    await tick(60_000);
    expect(done).toEqual([]);
    expect(recovered(a)).toEqual([]);
  });

  it('not while a send of Galamay\'s is under way', async () => {
    const { a, done } = open();
    await sent(a);
    loseExpectation(a);
    const m = startReply();
    stream(m, REPLY);
    finishReply(m);
    await tick(100);
    // A second send that the page takes no notice of: it is under way for up to 10 s.
    sendIdle = true;
    const second = a.send('[galamay results] again');
    await tick(RECHECK_MS * 3 - 200);
    expect(done).toEqual([]);
    // The send ends as not sent; the reply is then recovered like any other.
    await tick(5000);
    await expect(second).resolves.toEqual({ ok: false, error: 'not_sent' });
    await tick(RECHECK_MS * 2);
    expect(done).toHaveLength(1);
  });
});

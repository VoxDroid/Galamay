// @vitest-environment jsdom
/**
 * The trace for developers: what the page adapter saw and decided, as short
 * lines of fixed words and numbers and never a word of the page; the ring
 * that holds them; how a probe carries them and how the background adds its
 * own and checks them again.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, ID_BLANK_MS, ID_JUDGEMENT_MS } from '../../src/content/adapter.ts';
import { TRACE_MAX, TRACE_TEXT_MAX, Trace, shortId } from '../../src/content/trace.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { PROBE_TRACE_MAX, PROBE_TRACE_TEXT_MAX } from '../../src/shared/protocol.ts';
import { cleanTrace, mergeTrace } from '../../src/shared/probe.ts';
import { parseBgToContent, parseContentMessage } from '../../src/shared/internal.ts';
import { validateEngineMessage, validateExtensionMessage } from '../../src/shared/validate.ts';
import { BG_TRACE_MAX, ProbeRouter, TabTraces } from '../../src/background/probes.ts';
import { CALL } from './provider-fixtures.ts';

// ---- the ring ------------------------------------------------------------------

describe('Trace', () => {
  it('keeps the last 200 entries, oldest first', () => {
    expect(TRACE_MAX).toBe(200);
    expect(TRACE_MAX).toBe(PROBE_TRACE_MAX);
    expect(TRACE_TEXT_MAX).toBe(160);
    expect(TRACE_TEXT_MAX).toBe(PROBE_TRACE_TEXT_MAX);
    const t = new Trace();
    for (let i = 0; i < 250; i++) t.add(`line ${i}`);
    const list = t.list();
    expect(list).toHaveLength(200);
    expect(list[0]?.text).toBe('line 50');
    expect(list.at(-1)?.text).toBe('line 249');
  });

  it('stamps each entry with the time it was added', () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_700_000_000_000);
    const t = new Trace();
    t.add('one');
    vi.setSystemTime(1_700_000_000_500);
    t.add('two');
    expect(t.list()).toEqual([
      { at: 1_700_000_000_000, text: 'one' },
      { at: 1_700_000_000_500, text: 'two' },
    ]);
    vi.useRealTimers();
  });

  it('lower-cases, replaces every other character with an underscore, cuts to 160 and drops an empty text', () => {
    const t = new Trace();
    t.add('Reply_Seen N=3 Id=ABC123');
    t.add('a\nb\tc "quoted" <tag> {x} [y] a@b.c');
    // A letter with an accent, a Greek letter, and a letter outside the first plane (two UTF-16 units).
    t.add(`caf${String.fromCodePoint(0xe9)} ${String.fromCodePoint(0x3bb)} ${String.fromCodePoint(0x1d4b3)}`);
    t.add('');
    t.add('x'.repeat(500));
    t.add('A'.repeat(160) + 'tail');
    const texts = t.list().map((e) => e.text);
    expect(texts[0]).toBe('reply_seen n=3 id=abc123');
    expect(texts[1]).toBe('a_b_c _quoted_ <tag> _x_ _y_ a_b.c');
    // A character outside the set is one underscore for each UTF-16 unit.
    expect(texts[2]).toBe('caf_ _ __');
    expect(texts).toHaveLength(5);
    expect(texts[3]).toBe('x'.repeat(160));
    expect(texts[4]).toBe('a'.repeat(160));
    for (const x of texts) expect(x).toMatch(/^[a-z0-9 _:+\-=><.,()/#]{1,160}$/);
  });

  it('keeps the allowed characters as they are', () => {
    const t = new Trace();
    const all = 'abc xyz 019 _:+-=><.,()/#';
    t.add(all);
    expect(t.list()[0]?.text).toBe(all);
  });

  it('hands out copies and can be cleared', () => {
    const t = new Trace();
    t.add('one');
    const first = t.list();
    const head = first[0];
    if (head !== undefined) head.text = 'changed';
    first.push({ at: 1, text: 'more' });
    expect(t.list()).toHaveLength(1);
    expect(t.list()[0]?.text).toBe('one');
    t.clear();
    expect(t.list()).toEqual([]);
  });

  it('a smaller ring keeps fewer (the background uses 100)', () => {
    expect(BG_TRACE_MAX).toBe(100);
    const t = new Trace(BG_TRACE_MAX);
    for (let i = 0; i < 130; i++) t.add(`n ${i}`);
    expect(t.list()).toHaveLength(100);
    expect(t.list()[0]?.text).toBe('n 30');
  });
});

describe('shortId', () => {
  it('is none for null', () => {
    expect(shortId(null)).toBe('none');
  });

  it('is six lower-case hex characters, stable, and differs for different ids', () => {
    const a = shortId('00000000-0000-4000-8000-0000000000a1');
    expect(a).toMatch(/^[0-9a-f]{6}$/);
    expect(shortId('00000000-0000-4000-8000-0000000000a1')).toBe(a);
    expect(shortId('00000000-0000-4000-8000-0000000000b2')).not.toBe(a);
    expect(shortId('')).toMatch(/^[0-9a-f]{6}$/);
    for (const s of ['x', 'chat1', 'a'.repeat(300), String.fromCodePoint(0xe9, 0x3bb)]) expect(shortId(s)).toMatch(/^[0-9a-f]{6}$/);
  });

  it('does not show the id', () => {
    expect(shortId('chat-secret-id')).not.toContain('secret');
  });
});

// ---- the adapter -----------------------------------------------------------------

const PROMPT = 'zebra giraffe prompt';
const REPLY = 'quokka platypus answer';
const BLOCK = '[galamay instructions]\nWombat tools.\n[/galamay instructions]';
/** Words of the messages used here: none of them may be in any entry. */
const WORDS = /zebra|giraffe|quokka|platypus|wombat|prompt|answer|tools/i;

let nextMsg = 1;

function $(sel: string): HTMLElement {
  const e = document.querySelector<HTMLElement>(sel);
  if (!e) throw new Error(`missing ${sel}`);
  return e;
}

function buildPage(path = '/'): void {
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

async function flush(): Promise<void> {
  for (let i = 0; i < 5; i++) await Promise.resolve();
}

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

/** The kind of an entry: its first word, and for the sends and folds the second. */
function kind(text: string): string {
  const w = text.split(' ');
  return ['send', 'fold', 'expect', 'user_claimed'].includes(w[0] ?? '') && w[0] !== 'user_claimed' ? `${w[0]} ${(w[1] ?? '').split('=')[0]}` : (w[0] ?? '');
}

function texts(a: ChatAdapter): string[] {
  return a.traceList().map((e) => e.text);
}

describe('the adapter trace of a first exchange', () => {
  async function firstExchange(): Promise<{ a: ChatAdapter; users: number; done: number }> {
    buildPage('/');
    const seen = { users: 0, done: 0 };
    const a = new ChatAdapter(mockProvider, window, {
      onUserMessage: () => seen.users++,
      onDone: () => seen.done++,
    });
    adapter = a;
    a.start();
    a.holdInstructions(BLOCK);
    const said = a.say(PROMPT);
    await flush();
    await expect(said).resolves.toEqual({ ok: true });
    const m = startReply();
    await flush();
    stream(m, 'quokka');
    await flush();
    // The page gives the chat its address while the reply is written.
    history.replaceState(null, '', '/c/chat9');
    stream(m, REPLY);
    await flush();
    finishReply(m);
    await flush();
    return { a, users: seen.users, done: seen.done };
  }

  it('records the moments of a first exchange in order, in the fixed words', async () => {
    const { a, users, done } = await firstExchange();
    expect(users).toBe(1);
    expect(done).toBe(1);
    // The tab's own lines (`tab shown at=start`) are not part of this exchange; hidden-tab.test.ts has them.
    const t = texts(a).filter((x) => !x.startsWith('tab '));
    expect(t.map(kind)).toEqual([
      'start',
      'stop',
      'state',
      'send start',
      'send typed',
      'send pressed',
      'user_seen',
      'user_claimed',
      'expect set',
      'user_reported',
      'state',
      'send result',
      'stop',
      'reply_seen',
      'reply_followed',
      'address',
      'chat_switched',
      'stop',
      'done_marker',
      'expect cleared',
      'reply_reported',
      'state',
    ]);
    expect(t[0]).toMatch(/^start provider=mock path=new id=none$/);
    expect(t[1]).toBe('stop shown=false');
    expect(t[2]).toBe('state none->ready');
    expect(t[3]).toBe(`send start kind=say chars=${PROMPT.length} first=true`);
    expect(t[4]).toBe('send typed via=value ok=true');
    expect(t[5]).toBe('send pressed n=1');
    expect(t[6]).toMatch(/^user_seen n=1 el=new id=[0-9a-f]{6} own=pending turn=1$/);
    expect(t[7]).toBe('user_claimed how=say turn=1 match=exact');
    expect(t[8]).toBe('expect set turn=1 by=say');
    expect(t[9]).toBe('user_reported turn=1');
    expect(t[10]).toBe('state ready->busy');
    expect(t[11]).toBe('send result=ok');
    expect(t[12]).toBe('stop shown=true');
    expect(t[17]).toBe('stop shown=false');
    expect(t.find((x) => x.startsWith('reply_seen'))).toMatch(/^reply_seen n=1 el=new id=[0-9a-f]{6} turn=1 history=false$/);
    expect(t).toContain('reply_followed turn=1');
    expect(t.find((x) => x.startsWith('address'))).toMatch(/^address id=none->[0-9a-f]{6} path=chat$/);
    expect(t).toContain('chat_switched kept=true why=id_arrived_followed_shown');
    expect(t).toContain(`done_marker turn=1 chars=${REPLY.length} in=reply`);
    expect(t).toContain(`reply_reported turn=1 chars=${REPLY.length} complete=true waited=0`);
    expect(t).toContain('expect cleared why=reported');
    expect(t).toContain('state ready->busy');
    expect(t).toContain('state busy->ready');
    // The chat was kept: no reset.
    expect(t.some((x) => x.startsWith('reset_conversation'))).toBe(false);
  });

  it('holds none of the words of the messages, and only the allowed characters', async () => {
    const { a } = await firstExchange();
    const all = texts(a);
    expect(all.length).toBeGreaterThan(10);
    for (const line of all) {
      expect(line).not.toMatch(WORDS);
      expect(line).toMatch(/^[a-z0-9 _:+\-=><.,()/#]{1,160}$/);
    }
    // Nor the address: the chat id is only a short id.
    expect(all.join('\n')).not.toContain('chat9');
    expect(JSON.stringify(a.traceList())).not.toMatch(WORDS);
  });

  it('adds nothing for page changes that decide nothing', async () => {
    const { a } = await firstExchange();
    const before = a.traceList().length;
    for (let i = 0; i < 40; i++) {
      const note = document.createElement('i');
      note.textContent = `noise ${i}`;
      $('#messages').append(note);
      await flush();
    }
    expect(a.traceList().length).toBe(before);
  });

  it('a long reply does not flood the ring: only the changes are noted', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    const said = a.send('[galamay results]\nok');
    await flush();
    await said;
    const m = startReply();
    await flush();
    const before = a.traceList().length;
    for (let i = 0; i < 100; i++) {
      stream(m, `text ${'w '.repeat(i)}`);
      await flush();
    }
    expect(a.traceList().length).toBe(before);
    finishReply(m);
    await flush();
    expect(texts(a).filter((x) => x.startsWith('reply_reported'))).toHaveLength(1);
  });

  it('notes a send of Galamay as send, not as a message of the user', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    const res = a.send('[galamay results]\nzebra');
    await flush();
    await res;
    const t = texts(a);
    expect(t).toContain(`send start kind=send chars=${'[galamay results]\nzebra'.length} first=false`);
    expect(t).toContain('user_claimed how=send turn=1 match=exact');
    expect(t).toContain('expect set turn=1 by=send');
    expect(t).toContain('send result=ok');
    expect(t.some((x) => x.startsWith('user_reported'))).toBe(false);
    expect(t.join('\n')).not.toMatch(/zebra/);
  });

  it('notes the reasons a send did not go: not inserted, busy, not sent', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    // The send button does nothing: typed, pressed, never seen sent.
    $('#send').addEventListener('click', (e) => e.stopImmediatePropagation(), true);
    const res = a.send('[galamay results] stuck');
    await flush();
    await vi.advanceTimersByTimeAsync(12_000);
    await expect(res).resolves.toEqual({ ok: false, error: 'not_sent' });
    const t = texts(a);
    expect(t).toContain('send result=not_sent');
    expect(t.filter((x) => x.startsWith('send pressed')).length).toBeGreaterThanOrEqual(1);
    // A busy chat: said at once.
    $('#composer').remove();
    const busy = await a.say('now');
    expect(busy.ok).toBe(false);
    expect(texts(a).at(-1)).toMatch(/^send result=[a-z_]+$/);
  });
});

describe('the fold notes what it collapses', () => {
  it('a first message with the instruction block and a reply with a request', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    a.holdInstructions(BLOCK);
    // The mock page draws the message in one `.msg-text`.
    const said = a.say(PROMPT);
    await flush();
    await said;
    const user = $('[data-role="user"]');
    const text = user.textContent;
    user.replaceChildren();
    const body = document.createElement('div');
    body.className = 'msg-text';
    body.textContent = text;
    user.append(body);
    const m = startReply();
    await flush();
    const pre = document.createElement('pre');
    const code = document.createElement('code');
    code.className = 'language-galamay';
    code.textContent = CALL;
    pre.append(code);
    m.querySelector('.msg-content')?.append(pre);
    finishReply(m);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    const t = texts(a);
    expect(t).toContain('fold user kind=instructions cut=false');
    expect(t).toContain('fold request n=1');
    expect(t.join('\n')).not.toMatch(/fs\.list|downloads|wombat/i);
  });
});

describe('a reply that is dropped is told with a reason', () => {
  function adapterOn(path: string, hooks: ConstructorParameters<typeof ChatAdapter>[2] = {}): ChatAdapter {
    buildPage(path);
    const a = new ChatAdapter(mockProvider, window, hooks);
    adapter = a;
    a.start();
    return a;
  }

  const dropped = (a: ChatAdapter): string[] => texts(a).filter((x) => x.startsWith('reply_dropped'));

  it('history: a reply first seen already finished', async () => {
    const a = adapterOn('/c/chat1');
    // The page was loaded again while the background still waited for turn 1.
    const u = addUser('old question');
    const m = document.createElement('div');
    m.dataset['role'] = 'assistant';
    m.dataset['messageId'] = 'a-old';
    const c = document.createElement('div');
    c.className = 'msg-content';
    c.textContent = 'old answer';
    m.append(c);
    $('#messages').append(m);
    finishReply(m);
    expect(u.isConnected).toBe(true);
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    await flush();
    expect(texts(a)).toContain('expect set turn=1 by=restore');
    expect(texts(a).find((x) => x.startsWith('reply_seen'))).toMatch(/history=true$/);
    expect(dropped(a)).toEqual(['reply_dropped turn=1 why=history']);
    expect(texts(a)).toContain('expect cleared why=history');
    expect(texts(a).some((x) => x.startsWith('reply_reported'))).toBe(false);
  });

  it('already_reported: the background says this turn was reported while the page waits for it', async () => {
    const a = adapterOn('/c/chat1');
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    // The page was loaded again and the background knows turn 1 was reported.
    a.restore({ instructions: null, delivered: {}, expect: null, reported: { chat1: 1 } });
    await flush();
    expect(dropped(a)).toEqual(['reply_dropped turn=1 why=already_reported']);
    expect(texts(a)).toContain('expect cleared why=already_reported');
  });

  it('no_expect: a reply is written that nobody asked for, noted once', async () => {
    const a = adapterOn('/c/chat1');
    const m = startReply();
    await flush();
    for (let i = 0; i < 20; i++) {
      stream(m, `text ${i}`);
      await flush();
    }
    expect(dropped(a)).toEqual(['reply_dropped turn=0 why=no_expect']);
    // The next reply written without a reason is a new note.
    finishReply(m);
    await flush();
    const n = startReply();
    await flush();
    stream(n, 'more');
    await flush();
    expect(dropped(a)).toEqual(['reply_dropped turn=0 why=no_expect', 'reply_dropped turn=0 why=no_expect']);
  });

  it('chat_changed: the page shows another chat while a reply is awaited', async () => {
    const a = adapterOn('/c/chat1');
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    history.replaceState(null, '', '/c/other');
    $('#messages').append(document.createElement('i'));
    await flush();
    const t = texts(a);
    expect(t).toContain('chat_switched kept=false why=other_chat');
    expect(t.find((x) => x.startsWith('reset_conversation'))).toMatch(/^reset_conversation users=1 replies=0 session=[0-9a-f]{6}$/);
    expect(dropped(a)).toEqual(['reply_dropped turn=1 why=chat_changed']);
    expect(t).toContain('expect cleared why=reset');
  });

  it('switched_off: Galamay is switched off while a reply is awaited', async () => {
    const a = adapterOn('/c/chat1');
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    a.setActive(false);
    await flush();
    expect(dropped(a)).toEqual(['reply_dropped turn=1 why=switched_off']);
    expect(texts(a)).toContain('expect cleared why=switched_off');
  });

  it('superseded: the user sends a message while a reply is awaited', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {}, { isTrusted: () => true });
    adapter = a;
    a.start();
    const res = a.send('[galamay results] one');
    await flush();
    await res;
    // The user types and presses Enter; the page puts the message in the list.
    ($('#composer') as HTMLTextAreaElement).value = 'hello';
    $('#composer').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    addUser('hello');
    ($('#composer') as HTMLTextAreaElement).value = '';
    await flush();
    const t = texts(a);
    expect(dropped(a)).toEqual(['reply_dropped turn=1 why=superseded']);
    expect(t).toContain('expect cleared why=superseded');
    expect(t).toContain('user_claimed how=enter turn=2 match=exact');
    expect(t).toContain('expect set turn=2 by=enter');
    expect(t.join('\n')).not.toMatch(/hello/);
  });

  it('same_text_again: a reply written again with the same text is not reported twice', async () => {
    const reports: number[] = [];
    const a = adapterOn('/c/chat1', { onDone: (r) => reports.push(r.turn) });
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'same text');
    finishReply(m);
    await flush();
    expect(reports).toEqual([1]);
    // The user regenerates: the page writes the same reply again for the same turn.
    m.remove();
    const n = startReply();
    await flush();
    stream(n, 'same text');
    await flush();
    finishReply(n);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    expect(reports).toEqual([1]);
    expect(dropped(a)).toContain('reply_dropped turn=1 why=same_text_again');
  });
});

describe('the reply followed changes its id', () => {
  it('is noted when the page draws the reply again as another element', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    const m = startReply();
    stream(m, 'part');
    await flush();
    // Same element, another id.
    m.dataset['messageId'] = 'a-renewed';
    stream(m, 'part two');
    await flush();
    const t = texts(a);
    const change = t.find((x) => x.startsWith('reply_id_changed'));
    expect(change).toMatch(/^reply_id_changed [0-9a-f]{6}->[0-9a-f]{6}$/);
    // Noted once, not for each change of its text.
    stream(m, 'part three');
    await flush();
    expect(texts(a).filter((x) => x.startsWith('reply_id_changed'))).toHaveLength(1);
  });
});

describe('the chat-switch decision', () => {
  it('an id where nothing was sent is another chat the user opened (nothing_sent)', async () => {
    buildPage('/');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    history.replaceState(null, '', '/c/chat7');
    $('#messages').append(document.createElement('i'));
    await flush();
    expect(texts(a)).toContain('chat_switched kept=false why=id_arrived_nothing_sent');
  });

  it('an id for a chat whose sent message is not found is kept for now, and judged later (id_arrived_judgement_pending)', async () => {
    buildPage('/');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    $('#messages').replaceChildren();
    history.replaceState(null, '', '/c/chat7');
    $('#messages').append(document.createElement('i'));
    await flush();
    const t = texts(a);
    expect(t).toContain('chat_switched kept=true why=id_arrived_judgement_pending');
    expect(t.some((x) => x.startsWith('reset_conversation'))).toBe(false);
    // A page with no message text at all proves nothing: the conversation stays.
    await vi.advanceTimersByTimeAsync(ID_JUDGEMENT_MS);
    expect(texts(a).some((x) => x.startsWith('chat_judged'))).toBe(false);
    await vi.advanceTimersByTimeAsync(ID_BLANK_MS - ID_JUDGEMENT_MS);
    const after = texts(a);
    expect(after.some((x) => /^chat_judged same why=nothing_to_compare ms=\d+$/.test(x))).toBe(true);
    expect(after.some((x) => x.startsWith('reset_conversation'))).toBe(false);
  });

  it('with other messages on the page, the same id is judged another conversation after 4 s (followed_gone as before, now late)', async () => {
    buildPage('/');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    const res = a.send('[galamay results] go');
    await flush();
    await res;
    $('#messages').replaceChildren();
    history.replaceState(null, '', '/c/chat7');
    addUser('An older question of another chat.');
    await flush();
    expect(texts(a).some((x) => x.startsWith('reset_conversation'))).toBe(false);
    await vi.advanceTimersByTimeAsync(ID_JUDGEMENT_MS);
    const t = texts(a);
    expect(t.some((x) => /^chat_judged other ms=\d+$/.test(x))).toBe(true);
    expect(t.some((x) => x.startsWith('reset_conversation'))).toBe(true);
    expect(t).toContain('reply_dropped turn=1 why=chat_changed');
  });

  it('leaving a chat for a page without an id is told as left_chat', async () => {
    buildPage('/c/chat1');
    const a = new ChatAdapter(mockProvider, window, {});
    adapter = a;
    a.start();
    history.replaceState(null, '', '/');
    $('#messages').append(document.createElement('i'));
    await flush();
    expect(texts(a)).toContain('chat_switched kept=false why=left_chat');
  });
});

// ---- the wire and the background ---------------------------------------------------

const OKTRACE = [
  { at: 1_700_000_000_000, text: 'start provider=mock path=new id=none' },
  { at: 1_700_000_000_100, text: 'reply_reported turn=1 chars=22 complete=true' },
];

const PROBE_RESULT = {
  v: 3,
  type: 'probe_result',
  id: 'x35',
  re: 'e40',
  tab: 1742,
  provider: 'chatgpt',
  ok: true,
  checks: [{ name: 'composer', found: 1 }],
  busy: false,
  composer_chars: 0,
};

describe('probe and probe_result on the wire', () => {
  it('a probe may ask for the trace', () => {
    const base = { v: 3, type: 'probe', id: 'e40', tab: 1742 };
    expect(validateEngineMessage(base)).toMatchObject({ ok: true, value: { type: 'probe', tab: 1742 } });
    const plain = validateEngineMessage(base);
    expect(plain.ok && 'trace' in plain.value).toBe(false);
    expect(validateEngineMessage({ ...base, trace: true })).toMatchObject({ ok: true, value: { trace: true } });
    expect(validateEngineMessage({ ...base, trace: false })).toMatchObject({ ok: true, value: { trace: false } });
    expect(validateEngineMessage({ ...base, trace: 'yes' }).ok).toBe(false);
    expect(validateEngineMessage({ ...base, trace: 1 }).ok).toBe(false);
  });

  it('a probe_result without a trace has none; with one it is taken whole', () => {
    const plain = validateExtensionMessage(PROBE_RESULT);
    expect(plain.ok && 'trace' in plain.value).toBe(false);
    expect(validateExtensionMessage({ ...PROBE_RESULT, trace: [] })).toMatchObject({ ok: true, value: { trace: [] } });
    expect(validateExtensionMessage({ ...PROBE_RESULT, trace: OKTRACE })).toMatchObject({ ok: true, value: { trace: OKTRACE } });
    const edge = [{ at: Number.MAX_SAFE_INTEGER, text: 'x'.repeat(160) }, { at: 0, text: 'a b_c:d+e-f=g>h<i.j,k(l)m/n#o' }];
    expect(validateExtensionMessage({ ...PROBE_RESULT, trace: edge })).toMatchObject({ ok: true, value: { trace: edge } });
  });

  it.each([
    ['not a list', 'text'],
    ['an empty text', [{ at: 1, text: '' }]],
    ['a text over 160 characters', [{ at: 1, text: 'x'.repeat(161) }]],
    ['an upper-case letter', [{ at: 1, text: 'Start' }]],
    ['a character outside the set', [{ at: 1, text: 'a;b' }]],
    ['a quote', [{ at: 1, text: 'say "hi"' }]],
    ['a new line', [{ at: 1, text: 'a\nb' }]],
    ['a letter with an accent', [{ at: 1, text: 'café' }]],
    ['a text that is not a string', [{ at: 1, text: 5 }]],
    ['a missing text', [{ at: 1 }]],
    ['a negative time', [{ at: -1, text: 'a' }]],
    ['a time that is not whole', [{ at: 1.5, text: 'a' }]],
    ['a time past 2^53-1', [{ at: Number.MAX_SAFE_INTEGER + 1, text: 'a' }]],
    ['a time that is a string', [{ at: '1', text: 'a' }]],
    ['another field', [{ at: 1, text: 'a', page: 'x' }]],
    ['an entry that is not an object', ['a']],
    ['more than 200 entries', Array.from({ length: 201 }, (_, i) => ({ at: i, text: 'a' }))],
  ])('refuses a trace with %s', (_why, trace) => {
    expect(validateExtensionMessage({ ...PROBE_RESULT, trace }).ok).toBe(false);
  });

  it('takes exactly 200 entries', () => {
    const trace = Array.from({ length: 200 }, (_, i) => ({ at: i, text: `n ${i}` }));
    expect(validateExtensionMessage({ ...PROBE_RESULT, trace }).ok).toBe(true);
  });
});

describe('the trace between the page and the background', () => {
  it('a page answer carries the trace when it has one, checked again entry by entry', () => {
    const msg = {
      k: 'probe_result',
      rid: 'r1',
      ok: true,
      checks: [],
      busy: false,
      composerChars: 0,
      trace: [...OKTRACE, { at: 5, text: 'Not Allowed' }, { at: 6, text: 'x'.repeat(161) }, { at: 7, text: '' }, { at: 1.5, text: 'a' }, { at: 8, text: 'a', extra: 1 }, 'a', null],
    };
    const m = parseContentMessage(msg);
    expect(m).toMatchObject({ k: 'probe_result', trace: OKTRACE });
    // Without a trace there is none.
    const plain = parseContentMessage({ ...msg, trace: undefined });
    expect(plain !== null && 'trace' in plain).toBe(false);
    // Not a list: no entries.
    expect(parseContentMessage({ ...msg, trace: 'x' })).toMatchObject({ k: 'probe_result', trace: [] });
  });

  it('keeps at most the newest 200', () => {
    const many = Array.from({ length: 260 }, (_, i) => ({ at: i, text: `n ${i}` }));
    const m = cleanTrace(many);
    expect(m).toHaveLength(200);
    expect(m[0]?.text).toBe('n 60');
    expect(m.at(-1)?.text).toBe('n 259');
  });

  it('the background asks for the trace of the page only when told to', () => {
    expect(parseBgToContent({ k: 'probe', rid: 'r1' })).toEqual({ k: 'probe', rid: 'r1' });
    expect(parseBgToContent({ k: 'probe', rid: 'r1', trace: true })).toEqual({ k: 'probe', rid: 'r1', trace: true });
    expect(parseBgToContent({ k: 'probe', rid: 'r1', trace: false })).toEqual({ k: 'probe', rid: 'r1' });
  });

  it('the router passes the request for the trace on, and the answer with it', () => {
    const asked: Array<[number, string, boolean]> = [];
    let n = 0;
    const router = new ProbeRouter((tab, rid, trace) => (asked.push([tab, rid, trace]), true), () => `r${++n}`);
    let got: unknown = null;
    router.ask(4, (a) => (got = a), true);
    router.ask(5, () => undefined);
    expect(asked).toEqual([
      [4, 'r1', true],
      [5, 'r2', false],
    ]);
    router.answered(4, 'r1', { ok: true, checks: [], busy: false, composerChars: 0, trace: OKTRACE });
    expect(got).toMatchObject({ trace: OKTRACE });
  });
});

describe('mergeTrace and the background ring', () => {
  it('puts the entries of both in time order', () => {
    const page = [
      { at: 10, text: 'p one' },
      { at: 30, text: 'p two' },
    ];
    const bg = [
      { at: 20, text: 'bg one' },
      { at: 40, text: 'bg two' },
    ];
    expect(mergeTrace(page, bg).map((e) => e.text)).toEqual(['p one', 'bg one', 'p two', 'bg two']);
    expect(mergeTrace([], bg)).toEqual(bg);
    expect(mergeTrace([], [])).toEqual([]);
  });

  it('keeps the order of entries at the same time, and at most 200 of the newest', () => {
    const page = [{ at: 5, text: 'p' }];
    const bg = [{ at: 5, text: 'bg' }];
    expect(mergeTrace(page, bg).map((e) => e.text)).toEqual(['p', 'bg']);
    const a = Array.from({ length: 150 }, (_, i) => ({ at: i * 2, text: `a ${i}` }));
    const b = Array.from({ length: 150 }, (_, i) => ({ at: i * 2 + 1, text: `b ${i}` }));
    const m = mergeTrace(a, b);
    expect(m).toHaveLength(200);
    expect(m.at(-1)?.text).toBe('b 149');
    expect(m[0]?.at).toBe(100);
  });

  it('keeps a ring of 100 per tab and forgets a tab', () => {
    const t = new TabTraces();
    for (let i = 0; i < 130; i++) t.add(7, `bg expect turn=${i}`);
    t.add(8, 'bg expect turn=1');
    expect(t.list(7)).toHaveLength(100);
    expect(t.list(7)[0]?.text).toBe('bg expect turn=30');
    expect(t.list(8)).toHaveLength(1);
    expect(t.list(9)).toEqual([]);
    t.forget(7);
    expect(t.list(7)).toEqual([]);
    expect(t.list(8)).toHaveLength(1);
  });

  it('cleans what it is given like the page does: an error code from the app cannot carry other characters', () => {
    const t = new TabTraces();
    t.add(1, 'bg error code=Turn Used; "x"');
    expect(t.list(1)[0]?.text).toBe('bg error code=turn used_ _x_');
  });

  it('only a tab\'s own entries are in its list', () => {
    const t = new TabTraces();
    t.add(1, 'bg user_message turn=1 chat=aaaaaa');
    t.add(2, 'bg user_message turn=1 chat=bbbbbb');
    expect(t.list(1).map((e) => e.text)).toEqual(['bg user_message turn=1 chat=aaaaaa']);
  });
});

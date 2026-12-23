// @vitest-environment jsdom
/**
 * The adapter at the awkward moments of a chat: Galamay switched off and on
 * while a message is on its way, a new chat that gets its address late, a tab
 * in the background, a page that draws a message late or twice. A message is
 * reported once, to the right chat, and never one the user did not send.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ID_BLANK_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, finishReply, openPage, reply, sendButton, startReply, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;
let visibility: 'visible' | 'hidden' = 'visible';
Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility });

function make(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean; off?: boolean } = {}): { a: ChatAdapter; seen: Seen } {
  const made = adapterFor(spec, { trusted: opts.trusted ?? true });
  adapter = made.a;
  if (opts.off === true) made.a.setActive(false);
  made.a.start();
  return made;
}
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const TEXT = '[galamay results]\nok';
const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
const traced = (a: ChatAdapter): string[] => a.traceList().map((t) => t.text);
const show = (v: 'visible' | 'hidden'): void => {
  visibility = v;
  document.dispatchEvent(new Event('visibilitychange'));
};
const enter = (text: string): void => {
  box().value = text;
  box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
};
/** The page takes a message and draws it only when `draw` is called. */
function lateSite(): { taken: string[]; draw: () => HTMLElement } {
  const taken: string[] = [];
  openPage((t) => void taken.push(t));
  return { taken, draw: () => addUser(taken.at(-1) ?? '') };
}

beforeEach(() => {
  visibility = 'visible';
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('Galamay switched off and on', () => {
  it('while a message with the instructions is on its way: it is seen sent, then the page is let go', async () => {
    const site = lateSite();
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    enter('hello');
    a.setActive(false);
    // Asked again: still the one wait.
    a.setActive(true);
    a.setActive(false);
    show('hidden');
    show('visible');
    await tick(1000);
    site.draw();
    await tick(500);
    expect(site.taken).toEqual([`${BLOCK}\n\nhello`]);
    expect(seen.users).toEqual(['hello']);
    // Let go: what comes now is not reported.
    addUser('while off');
    reply('nobody asked Galamay');
    await tick(10_000);
    expect(seen.users).toEqual(['hello']);
    expect(seen.done).toEqual([]);
  });

  it('a message with the instructions that never shows does not keep it on the page', async () => {
    lateSite();
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    enter('hello');
    a.setActive(false);
    // While it waits, the page goes on changing.
    for (let i = 0; i < 5; i++) {
      $('#banners').append(el('i'));
      await tick(1000);
    }
    await tick(120_000);
    addUser('while off');
    await tick(500);
    expect(seen.users).toEqual([]);
  });

  it('a message sent as the user while it is off goes out as it is, and nothing is reported', async () => {
    const { a, seen } = make({}, { off: true });
    a.holdInstructions(BLOCK);
    show('hidden');
    show('visible');
    const said = a.say('good morning');
    await tick(1000);
    expect(await said).toEqual({ ok: true });
    expect($('#messages').textContent).toBe('good morning');
    expect(seen.users).toEqual([]);
  });

  it('off, a message sent as the user into a box that takes no text, or without a send button', async () => {
    const { a } = make({ composer: { ...mockProvider.composer, insert: [{ via: 'paste', maxChars: 1 }] } }, { off: true });
    const none = a.say('good morning');
    await tick(1000);
    expect(await none).toEqual({ ok: false, error: 'not_inserted' });
    a.dispose();
    openPage();
    const other = make({}, { off: true });
    sendButton().disabled = true;
    const said = other.a.say('good morning');
    await tick(5000);
    expect(await said).toEqual({ ok: false, error: 'send_button_unavailable' });
    expect(box().value).toBe('');
  });

  it('off, in a background tab whose site waits for the tab: pressed again when it is shown', async () => {
    openPage();
    const { a } = make({}, { off: true });
    let takes = false;
    const fresh = el('button', { id: 'send' });
    sendButton().replaceWith(fresh);
    fresh.addEventListener('click', () => {
      if (!takes) return;
      addUser(box().value);
      box().value = '';
    });
    show('hidden');
    const said = a.say('good morning');
    await tick(60_000);
    expect(await said).toMatchObject({ ok: false, error: expect.stringMatching(/^taken_tab_hidden/) as string });
    // Shown for a moment only, then for good.
    show('visible');
    await tick(100);
    show('hidden');
    await tick(20_000);
    takes = true;
    show('visible');
    await tick(10_000);
    expect($('#messages').textContent).toBe('good morning');
  });
});

describe('what the background remembers of a chat', () => {
  const none = { instructions: null, delivered: {}, expect: null, reported: {} };

  it('older turns than the page knows already change nothing, and no nonsense is taken', async () => {
    const { a, seen } = make();
    a.turnsUsed({ chat1: 7 });
    a.turnsUsed({ chat1: 3, other: Number.NaN });
    a.restore({ ...none, reported: { chat1: 6 } });
    a.restore({ ...none, reported: { chat1: 2 } });
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    reply('first');
    await tick(2000);
    expect(seen.done.map((d) => d.turn)).toEqual([8]);
  });

  it.each<[string, { key: string; turn: number } | null, number]>([
    ['the reply waited for is the one being written: it is reported for that turn', { key: 'chat1', turn: 5 }, 5],
    ['nothing was waited for: it stays the reply of the last turn', null, 4],
    ['one of another chat was waited for: the same', { key: 'elsewhere', turn: 5 }, 4],
  ])('a reply being written when the page loads; %s', async (_, expectOf, turn) => {
    addUser('asked before');
    const { a, seen } = make();
    a.restore({ ...none, reported: { chat1: 4 } });
    const m = startReply('writing');
    await tick(200);
    a.restore({ ...none, reported: { chat1: 4 }, expect: expectOf });
    await tick(200);
    finishReply(m);
    await tick(3000);
    expect(seen.done.map((d) => d.turn)).toEqual([turn]);
  });
});

describe('texts of Galamay\'s that did not go out', () => {
  it('a prompt is not put over one that stands in the box', async () => {
    const { a } = make();
    sendButton().replaceWith(el('button', { id: 'send' }));
    const sent = a.send(TEXT);
    await tick(30_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(box().value).toBe(TEXT);
    expect(await a.insertPrompt({ name: 'x', text: 'Do it' })).toBe(false);
    expect(box().value).toBe(TEXT);
  });

  it('a message sent as the user that cannot be taken out again is known as Galamay\'s when it goes out later', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    let locked = false;
    box().addEventListener('input', () => {
      if (locked) box().value = 'good morning';
    });
    const own = vi.fn();
    (a as unknown as { hooks: { onUserMessage: unknown } }).hooks.onUserMessage = own;
    const said = a.say('good morning');
    await tick(100);
    locked = true;
    await tick(5000);
    expect(await said).toEqual({ ok: false, error: 'send_button_unavailable' });
    locked = false;
    sendButton().disabled = false;
    sendButton().click();
    await tick(500);
    expect(own).toHaveBeenCalledExactlyOnceWith('good morning', 1, true);
    expect(seen.done).toEqual([]);
  });
});

describe('the site\'s own card', () => {
  const skipCard = (text: string): Partial<ProviderSpec> => ({ skipCard: { card: '.card', button: 'button', text } });
  const card = (): { pressed: () => number } => {
    let n = 0;
    const b = el('button', { text: 'Skip' });
    b.addEventListener('click', () => n++);
    $('#banners').append(el('div', { class: 'card' }, b));
    return { pressed: () => n };
  };

  it('one that stays after the press is pressed once, and the reply is not held for ever', async () => {
    const { a, seen } = make(skipCard('^skip$'));
    const sent = a.send(TEXT);
    await tick(500);
    await sent;
    const c = card();
    reply('one of two');
    await tick(3000);
    expect(seen.done).toEqual([]);
    await tick(10_000);
    expect(c.pressed()).toBe(1);
    expect(seen.done.map((d) => d.text)).toEqual(['one of two']);
  });

  it('a word that cannot be read presses nothing', async () => {
    make(skipCard('('));
    const c = card();
    await tick(10_000);
    expect(c.pressed()).toBe(0);
  });
});

describe('one control for send and stop', () => {
  it('is the send button only while it does not say stop', async () => {
    const { a } = make({ stopButton: '#send', stopText: '^Stop$' });
    sendButton().textContent = 'Stop';
    await tick(100);
    expect(a.state()).toBe('busy');
    expect(a.sendTyped()).toBe(false);
    expect(a.probe().checks).toContainEqual({ name: 'send_button', found: 0 });
    sendButton().textContent = 'Run';
    await tick(100);
    expect(a.state()).toBe('ready');
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
  });
});

describe('a new chat that gets its address late', () => {
  const start = (spec: Partial<ProviderSpec> = {}): { a: ChatAdapter; seen: Seen } => {
    history.replaceState(null, '', '/');
    return make(spec);
  };
  const address = async (a: ChatAdapter, path = '/c/new1'): Promise<void> => {
    history.replaceState(null, '', path);
    a.evaluate();
    await tick(50);
  };
  const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('[data-role="user"]')];

  it('after the row was taken away: the same chat once the row is drawn again, and its reply is reported', async () => {
    const { a, seen } = start();
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    const text = rows()[0]?.textContent ?? '';
    rows()[0]?.remove();
    await address(a);
    await tick(500);
    addUser(text);
    await tick(500);
    reply('hi');
    await tick(5000);
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[1, 'hi']]);
    expect(traced(a).filter((t) => t.startsWith('chat_judged'))).toEqual([expect.stringMatching(/^chat_judged same why=text_matched ms=\d+$/)]);
  });

  it('while it is judged the page leaves the chats of the site: it is let go', async () => {
    const { a, seen } = start({ paths: '^/($|c/)' });
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    rows()[0]?.remove();
    await address(a);
    await address(a, '/settings');
    expect(traced(a).some((t) => t.startsWith('chat_judged ended'))).toBe(true);
    await address(a, '/c/new1');
    addUser('something old');
    reply('an old reply');
    await tick(10_000);
    expect(seen.done).toEqual([]);
  });

  it('the user sends another message while it is judged: it counts once the chat is known', async () => {
    const { a, seen } = start();
    enter('hello');
    await tick(200);
    rows()[0]?.remove();
    await address(a);
    enter('and this');
    await tick(1000);
    reply('to the second');
    await tick(5000);
    // The first message is not shown: this may be another chat, still loading.
    expect(seen.users).toEqual(['hello']);
    await tick(ID_BLANK_MS);
    expect(seen.users).toEqual(['hello', 'and this']);
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[2, 'to the second']]);
  });

  it('a reply written again after Galamay was off, with the question gone when the address comes', async () => {
    const { a, seen } = start();
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    reply('first');
    await tick(3000);
    a.setActive(false);
    a.setActive(true);
    document.querySelector('[data-role="assistant"]')?.remove();
    const again = startReply('second');
    await tick(500);
    const text = rows()[0]?.textContent ?? '';
    rows()[0]?.remove();
    await address(a);
    await tick(300);
    $('#messages').prepend(el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': 'again' } }));
    await tick(300);
    finishReply(again);
    await tick(5000);
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[1, 'first'], [1, 'second']]);
  });

  it('a site without ids: leaving the chat pages and coming back is another chat', async () => {
    const spec: Partial<ProviderSpec> = { paths: '^/chat' };
    history.replaceState(null, '', '/chat');
    const made = adapterFor(spec, { trusted: true });
    adapter = made.a;
    const { a, seen } = made;
    a.start();
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    await address(a, '/settings');
    await address(a, '/chat');
    $('#messages').replaceChildren();
    enter('hello again');
    await tick(200);
    // Another chat: it needs the instructions as well.
    expect(rows().at(-1)?.textContent).toBe(`${BLOCK}\n\nhello again`);
    expect(seen.users).toEqual(['hello', 'hello again']);
  });
});

describe('what the user presses', () => {
  const click = (sel: string): boolean => $(sel).dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));

  it('the stop button: the reply is reported as cut off', async () => {
    const { a, seen } = make();
    enter('hello');
    await tick(200);
    const m = startReply('half a');
    await tick(200);
    click('#stop');
    finishReply(m);
    await tick(3000);
    expect(seen.done).toMatchObject([{ text: 'half a', complete: false }]);
    expect(a.state()).toBe('ready');
  });

  it('New chat: the next message gets the instructions again', async () => {
    history.replaceState(null, '', '/');
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    click('#new-chat');
    $('#messages').replaceChildren();
    await tick(200);
    enter('hello');
    await tick(200);
    expect($('#messages').textContent).toBe(`${BLOCK}\n\nhello`);
    expect(seen.users).toEqual(['hello', 'hello']);
  });

  it('Enter outside the message box, and send without a message box, are nothing of Galamay\'s', async () => {
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    $('#banners').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    box().remove();
    sendButton().replaceWith(el('button', { id: 'send' }));
    click('#send');
    await tick(500);
    expect(seen.users).toEqual([]);
    expect(seen.failed).toEqual([]);
  });

  it('a message the user starts with the very instructions goes out with one copy', async () => {
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    enter(`${BLOCK}\n\nhello`);
    await tick(300);
    expect($('#messages').textContent).toBe(`${BLOCK}\n\nhello`);
    expect(seen.users).toEqual(['hello']);
  });

  it('two messages in a row before the first is drawn: one copy of the instructions', async () => {
    const taken: string[] = [];
    openPage((t) => void taken.push(t));
    const { a, seen } = make();
    a.holdInstructions(BLOCK);
    enter('one');
    await tick(100);
    enter('two');
    await tick(100);
    expect(taken).toEqual([`${BLOCK}\n\none`, 'two']);
    expect(await a.say('three')).toEqual({ ok: false, error: 'chat_busy' });
    for (const t of taken) addUser(t);
    await tick(300);
    expect(seen.users).toEqual(['one', 'two']);
  });
});

describe('a page that fills in its messages late', () => {
  /** The row comes with its sign only, its text `ms` later. */
  const slow = (ms: number): void => openPage((t) => {
    const m = addUser('');
    setTimeout(() => (m.textContent = t), ms);
  });

  it.each([
    ['of Galamay\'s', (a: ChatAdapter) => void a.send(TEXT), []],
    ['of the user\'s', () => enter('hello'), ['hello']],
  ])('a message %s is known once its text is there', async (_, go, users) => {
    slow(700);
    const { a, seen } = make();
    go(a);
    await tick(2000);
    reply('ok');
    await tick(3000);
    expect(seen.users).toEqual(users);
    expect(seen.done.map((d) => d.text)).toEqual(['ok']);
    expect(traced(a).filter((t) => t.startsWith('user_claimed'))).toHaveLength(1);
  });

  it.each([
    ['of Galamay\'s', (a: ChatAdapter) => void a.send(TEXT), TEXT, []],
    ['of the user\'s', () => enter('hello'), 'hello', ['hello']],
  ])('a message %s that gets its text only after another row was read is still known', async (_, go, text, users) => {
    openPage(() => undefined);
    const { a, seen } = make();
    go(a);
    await tick(100);
    const m = addUser('');
    await tick(100);
    addUser('an old one the site draws below for a moment').remove();
    const old = addUser('an old one');
    await tick(100);
    m.textContent = 'he';
    await tick(100);
    m.textContent = text;
    await tick(200);
    old.remove();
    expect(seen.users).toEqual(users);
    expect(traced(a).some((t) => t.startsWith('user_claimed how=late'))).toBe(true);
  });

  it('other rows drawn meanwhile are looked at as well, the newest of them, and are never taken for it', async () => {
    openPage(() => undefined);
    const { a, seen } = make();
    enter('hello');
    const others = Array.from({ length: 30 }, () => addUser(''));
    await tick(200);
    for (const [i, o] of others.entries()) o.textContent = `old ${i}`;
    await tick(200);
    expect(seen.users).toEqual([]);
    addUser('hello');
    await tick(200);
    expect(seen.users).toEqual(['hello']);
    expect(a.conv().chatId).toBe('chat1');
  });

  it('a text that looks changed but is the same is not read again', async () => {
    openPage(() => undefined);
    const { seen } = make();
    enter('hello');
    const other = addUser('old');
    await tick(200);
    other.textContent = 'old ';
    await tick(200);
    expect(seen.users).toEqual([]);
  });
});

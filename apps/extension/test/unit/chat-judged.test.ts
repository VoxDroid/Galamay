// @vitest-environment jsdom
/**
 * The user opens a saved chat from a new chat that has no address yet: the
 * page's address changes just as it does when the new chat gets its own.
 * Until it is known which of the two it was (`judgePending` in
 * src/content/adapter.ts), nothing of the first chat reaches the second:
 * nothing is typed or sent, no reply is reported, and nobody is told the
 * address.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ID_BLANK_MS, ID_JUDGEMENT_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, finishReply, openPage, reply, sendButton, startReply, type Seen } from './adapter-page.ts';

const TEXT = '[galamay results]\nok';
const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
let adapter: ChatAdapter | null = null;

function make(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}, at = '/'): { a: ChatAdapter; seen: Seen } {
  history.replaceState(null, '', at);
  const made = adapterFor(spec, opts);
  adapter = made.a;
  made.a.start();
  return made;
}
/** A new chat in which Galamay typed results and the AI answered. */
async function working(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}): Promise<{ a: ChatAdapter; seen: Seen }> {
  const made = make(spec, opts);
  const sent = made.a.send(TEXT);
  await tick(500);
  expect(await sent).toEqual({ ok: true });
  reply('Done.');
  await tick(3000);
  expect(made.seen.done).toHaveLength(1);
  return made;
}
/** The address and the messages of the chat `id`; none yet when it is still loading. */
function open(id: string, ...users: string[]): void {
  history.replaceState(null, '', `/c/${id}`);
  $('#messages').replaceChildren(...users.map((text, i) => el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `${id}-${i}` } })));
}
const firstRow = (): HTMLElement => $('#messages > [data-role="user"]');
const userEnter = (text: string): void => {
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
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('a saved chat opened from a new chat with work in it', () => {
  it('is told to nobody and gets nothing while it loads; then it is another chat', async () => {
    const { a, seen } = await working();
    const before = a.conv();
    open('old');
    await tick(100);
    expect(a.conv()).toEqual({ chatId: 'old', session: before.session });
    expect(a.told()).toEqual(before);
    expect(a.isFree()).toBe(false);
    expect(await a.send(TEXT)).toEqual({ ok: false, error: 'chat_busy' });
    expect(await a.say('good morning')).toEqual({ ok: false, error: 'chat_busy' });
    // Longer than a judgement takes with messages on the page: an empty page proves nothing.
    await tick(ID_JUDGEMENT_MS * 2);
    expect(a.told()).toEqual(before);
    expect(seen.chats).toEqual([]);
    open('old', 'a question from last week');
    await tick(300);
    expect(a.told()).toEqual(a.conv());
    expect(a.conv().session).not.toBe(before.session);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(await a.send(TEXT, 'k', [], false, before.session)).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    // It works as any other chat from here on.
    const next = a.send(TEXT);
    await tick(1000);
    expect(await next).toEqual({ ok: true });
  });

  it('its last reply is not taken for the answer awaited in the first one', async () => {
    const { a, seen } = make();
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    open('old');
    reply('A request from last week.');
    await tick(ID_JUDGEMENT_MS - 1000);
    expect(seen.done).toEqual([]);
    $('#messages').prepend(el('div', { text: 'a question from last week', attrs: { 'data-role': 'user', 'data-message-id': 'old-0' } }));
    await tick(60_000);
    expect(seen.done).toEqual([]);
    expect(seen.chats).toEqual([[null, 'old', false]]);
  });

  it('a new chat that gets its own address is the same chat, and its answer is reported once', async () => {
    const { a, seen } = make({}, { trusted: true });
    const before = a.conv();
    userEnter('list my files');
    await tick(500);
    expect(seen.users).toEqual(['list my files']);
    // The page draws its rows again with the address, the text a moment later.
    open('new', '');
    const answer = startReply('All good.');
    finishReply(answer);
    await tick(2000);
    expect(seen.done).toEqual([]);
    expect(seen.expects).toEqual([]);
    firstRow().textContent = 'list my files';
    await tick(3000);
    expect(a.told()).toEqual({ chatId: 'new', session: before.session });
    expect(seen.chats).toEqual([[null, 'new', true]]);
    // The turn awaited is told under the address.
    expect(seen.expects).toEqual([1]);
    expect(seen.done.map((d) => d.text)).toEqual(['All good.']);
  });

  it('a message the user sends there does not prove it to be the first chat', async () => {
    const { a, seen } = await working({}, { trusted: true });
    const before = a.conv();
    open('old', 'a question from last week');
    await tick(100);
    expect(a.told()).toEqual(before);
    userEnter('and what about now?');
    await tick(300);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(seen.users).toEqual(['and what about now?']);
    expect(a.told().session).not.toBe(before.session);
    reply('An answer in the old chat.');
    await tick(3000);
    expect(seen.done.map((d) => d.text)).toEqual(['Done.', 'An answer in the old chat.']);
  });

  it('a message the user sends beside the one looked for does not end the chat', async () => {
    const { a, seen } = await working({}, { trusted: true });
    const { session } = a.conv();
    open('new', '');
    await tick(100);
    firstRow().textContent = TEXT;
    userEnter('go on');
    await tick(1000);
    expect(a.told()).toEqual({ chatId: 'new', session });
    expect(seen.users).toEqual(['go on']);
  });

  it('switched off meanwhile: whatever comes later belongs to neither', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    userEnter('list my files');
    await tick(500);
    expect(seen.users).toEqual(['list my files']);
    const { session } = a.conv();
    open('old');
    await tick(100);
    expect(a.gate.pending('old')).toBeNull();
    a.setActive(false);
    expect(a.conv().session).not.toBe(session);
    // The block went into the first chat, not into this one.
    expect(seen.delivered).toEqual([]);
    expect(a.gate.pending('old')).not.toBeNull();
    await tick(ID_BLANK_MS * 2);
    expect(seen.chats).toEqual([]);
  });

  it('an empty page is taken for the same chat in the end', async () => {
    const { a, seen } = await working();
    const { session } = a.conv();
    open('new');
    await tick(ID_BLANK_MS + 500);
    expect(a.told()).toEqual({ chatId: 'new', session });
    expect(seen.chats).toEqual([[null, 'new', false]]);
  });
});

describe('a saved chat opened from a new chat with nothing in it', () => {
  it('is another chat at once', async () => {
    const { a, seen } = make();
    const { session } = a.conv();
    open('old', 'a question from last week');
    await tick(100);
    expect(a.conv().session).not.toBe(session);
    expect(seen.chats).toEqual([[null, 'old', false]]);
  });
});

describe('typed when the chat changes', () => {
  it('results stand in the box while the address is judged, and are taken out of another chat', async () => {
    const { a } = await working();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    expect(box().value).toBe(TEXT);
    open('old');
    sendButton().disabled = false;
    await tick(5000);
    // Not pressed yet: which chat this is, is not known.
    expect($('#messages').children).toHaveLength(0);
    open('old', 'a question from last week');
    await tick(500);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect($('#messages').textContent).toBe('a question from last week');
  });

  it('a message sent as the user the same', async () => {
    const { a, seen } = await working();
    sendButton().disabled = true;
    const said = a.say('good morning', a.conv());
    await tick(200);
    open('old', 'a question from last week');
    sendButton().disabled = false;
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(await said).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect(seen.users).toEqual([]);
  });

  it('a message for a chat known without an address still goes there once it has one', async () => {
    const { a } = await working();
    const to = a.conv();
    history.replaceState(null, '', '/c/new');
    await tick(300);
    const said = a.say('good morning', to);
    await tick(1000);
    expect(await said).toEqual({ ok: true });
  });

  it('no second way of putting the text in is tried in another chat', async () => {
    const { a } = make({ composer: { ...mockProvider.composer, insert: [{ via: 'value' }, { via: 'value' }] } }, {}, '/c/chat1');
    // The user opens another chat at that moment, and its message box is empty.
    const typed = vi.fn(() => {
      open('other', 'something else');
      box().value = '';
    });
    box().addEventListener('input', typed);
    const sent = a.send(TEXT);
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(typed).toHaveBeenCalledTimes(1);
    expect(box().value).toBe('');
  });

  it('results left in the box by a site that did not take them are not sent into another chat', async () => {
    openPage(() => undefined);
    const { a } = make({}, {}, '/c/chat1');
    const presses = vi.fn();
    sendButton().addEventListener('click', (e) => {
      presses();
      e.stopImmediatePropagation();
    }, { capture: true });
    const sent = a.send(TEXT);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(box().value).toBe(TEXT);
    presses.mockClear();
    open('other', 'something else');
    expect(a.sendTyped()).toBe(false);
    expect(presses).not.toHaveBeenCalled();
  });

  it('what the user wrote is given back without the instructions when they open another chat', async () => {
    const { a, seen } = make({}, { trusted: true }, '/c/chat1');
    a.holdInstructions(BLOCK);
    sendButton().disabled = true;
    userEnter('list my files');
    await tick(200);
    expect(box().value).toBe(`${BLOCK}\n\nlist my files`);
    open('other', 'something else');
    await tick(5000);
    expect(box().value).toBe('list my files');
    expect(seen.users).toEqual([]);
    expect($('#messages').textContent).toBe('something else');
  });
});

describe('a prompt the user picks', () => {
  const prompt = { name: 'fix', text: 'Fix this: {input}' };

  it('leaves the draft in the box when another chat has just been opened, or may have been', async () => {
    const { a } = await working();
    box().value = 'my long draft';
    open('old');
    // The page has not been looked at since.
    expect(await a.insertPrompt(prompt)).toBe(false);
    await tick(200);
    expect(await a.insertPrompt(prompt)).toBe(false);
    expect(box().value).toBe('my long draft');
    open('old', 'a question from last week');
    await tick(ID_JUDGEMENT_MS + 1000);
    const done = a.insertPrompt(prompt);
    await tick(500);
    expect(await done).toBe(true);
    expect(box().value).toBe('Fix this: my long draft');
  });
});

describe('files handed over when the chat changes', () => {
  const file = (): File => new File(['x'], 'report.txt', { type: 'text/plain' });
  /** The site's place for files, with one of the user's own in it. */
  const card = (name: string, gone: () => void): HTMLElement => {
    const b = el('button', { attrs: { 'aria-label': 'Remove file' } });
    const c = el('div', { class: 'file' }, el('span', { text: name }), b);
    b.addEventListener('click', () => {
      c.remove();
      gone();
    });
    return c;
  };
  beforeEach(() => {
    class Transfer {
      readonly files: File[] = [];
      readonly items = { add: (f: File): void => void this.files.push(f) };
    }
    vi.stubGlobal('DataTransfer', Transfer);
    vi.stubGlobal('ClipboardEvent', Event);
  });

  it('by the recorded way: the user\'s own file in the other chat stays', async () => {
    const { a } = make({ attach: { via: ['paste'], added: '.file', remove: '.file button', verified: true } }, {}, '/c/chat1');
    const ours = vi.fn();
    const theirs = vi.fn();
    box().addEventListener('paste', () => setTimeout(() => $('#banners').append(card('report.txt', ours)), 2000));
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(500);
    open('other', 'something else');
    $('#banners').append(card('holiday.jpg', theirs));
    await tick(20_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(ours).toHaveBeenCalledTimes(1);
    expect(theirs).not.toHaveBeenCalled();
    expect($('#banners').textContent).toBe('holiday.jpg');
    expect(box().value).toBe('');
  });

  it('by the general ways: no further way is tried, and a draft in the other chat stays', async () => {
    const { a } = make({ attach: 'generic' }, {}, '/c/chat1');
    const drops = vi.fn();
    box().addEventListener('drop', drops);
    box().addEventListener('paste', () =>
      setTimeout(() => {
        open('other', 'something else');
        box().value = 'a draft';
      }, 100),
    );
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(drops).not.toHaveBeenCalled();
    expect(box().value).toBe('a draft');
  });

  it('by the general ways: a file the site shows only then is taken out of the other chat', async () => {
    const { a } = make({ attach: 'generic' }, {}, '/c/chat1');
    const ours = vi.fn();
    const form = el('form', {}, el('div', { id: 'files' }), box());
    document.body.append(form);
    box().addEventListener('paste', () => {
      setTimeout(() => open('other', 'something else'), 100);
      setTimeout(() => $('#files').append(card('report.txt', ours), card('holiday.jpg', vi.fn())), 2000);
    });
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(ours).toHaveBeenCalledTimes(1);
    expect($('#files').textContent).toBe('holiday.jpg');
  });

  it('a page the user attaches goes in where Galamay is not in use, in a chat with an address too', async () => {
    const { a } = make({ attach: { via: ['paste'], added: '.file', remove: '.file button', verified: true } }, {}, '/c/chat1');
    a.setActive(false);
    box().value = 'have a look at this';
    let got = 0;
    box().addEventListener('paste', () => {
      got++;
      $('#banners').append(el('div', { class: 'file', text: 'a.txt' }));
    });
    const done = a.attachForUser([new File(['x'], 'a.txt')]);
    await tick(10_000);
    expect(await done).toBeNull();
    expect(got).toBe(1);
    expect(box().value).toBe('have a look at this');
  });

  it('a page the user attaches: said in words, and nothing of the other chat is touched', async () => {
    const { a } = make({ attach: { via: ['paste'], added: '.file', remove: '.file button', verified: true } }, {}, '/c/chat1');
    const attached = a.attachForUser([file()]);
    await tick(200);
    open('other', 'something else');
    await tick(20_000);
    expect(await attached).toBe(ATTACH_WORDS.page);
    addUser('hello');
    expect($('#messages').textContent).toContain('hello');
  });
});

describe('what is no proof that it is the same chat', () => {
  const LONG = `[galamay instructions]\n${Array.from({ length: 12 }, (_, i) => `Rule ${i}: this line of the instructions is the same in every chat.`).join('\n')}\n[/galamay instructions]`;

  it('a message the user sends before the other chat has drawn its messages', async () => {
    const { a, seen } = await working({}, { trusted: true });
    const before = a.conv();
    open('old');
    await tick(100);
    userEnter('and what about now?');
    await tick(500);
    // Not known yet whose message it is: told to nobody.
    expect(a.told()).toEqual(before);
    expect(seen.users).toEqual([]);
    reply('An answer in the old chat.');
    await tick(500);
    $('#messages').prepend(el('div', { text: 'a question from last week', attrs: { 'data-role': 'user', 'data-message-id': 'old-0' } }));
    await tick(ID_JUDGEMENT_MS);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(a.told().session).not.toBe(before.session);
    expect(seen.users).toEqual(['and what about now?']);
    await tick(3000);
    expect(seen.done.map((d) => d.text)).toEqual(['Done.', 'An answer in the old chat.']);
  });

  it('the same when the page draws that message again with its history', async () => {
    const { seen } = await working({}, { trusted: true });
    open('old');
    await tick(100);
    userEnter('and what about now?');
    await tick(500);
    open('old', 'a question from last week', 'and what about now?');
    await tick(ID_JUDGEMENT_MS);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(seen.users).toEqual(['and what about now?']);
  });

  it('and with nothing else on the page it is taken in when the time is over', async () => {
    const { a, seen } = await working({}, { trusted: true });
    const { session } = a.conv();
    open('new');
    await tick(100);
    userEnter('go on');
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(seen.users).toEqual([]);
    await tick(ID_BLANK_MS);
    expect(a.told()).toEqual({ chatId: 'new', session });
    expect(seen.users).toEqual(['go on']);
  });

  it('a first message still waiting for its send button: it is not sent in the other chat', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    sendButton().disabled = true;
    userEnter('list my files');
    await tick(200);
    expect(box().value).toBe(`${BLOCK}\n\nlist my files`);
    // The message box keeps its text; the other chat's messages are not there yet.
    open('old');
    sendButton().disabled = false;
    await tick(ID_BLANK_MS + 2000);
    expect($('#messages').children).toHaveLength(0);
    expect(box().value).toBe('list my files');
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(seen.users).toEqual([]);
  });

  it('results standing in the box: the user\'s Enter does not send them there either', async () => {
    const { a, seen } = await working({}, { trusted: true });
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    open('old');
    await tick(100);
    for (let i = 0; i < 2; i++) box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await tick(500);
    expect($('#messages').children).toHaveLength(0);
    open('old', 'a question from last week');
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect(seen.chats).toEqual([[null, 'old', false]]);
  });

  it('a message still waiting in the box, although the other chat holds one with the same words', async () => {
    const { a, seen } = await working();
    sendButton().disabled = true;
    const said = a.say('continue', a.conv());
    await tick(200);
    open('old', 'a question from last week', 'continue');
    sendButton().disabled = false;
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(await said).toEqual({ ok: false, error: 'chat_changed' });
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(box().value).toBe('');
  });

  it('nor results still waiting there, which the other chat got once too', async () => {
    const { a, seen } = await working();
    sendButton().disabled = true;
    const again = '[galamay results]\nthe second ones';
    const sent = a.send(again);
    await tick(200);
    open('old', 'a question from last week', again);
    sendButton().disabled = false;
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(seen.chats).toEqual([[null, 'old', false]]);
  });

  it('an earlier chat that began with the same instructions and another question', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(LONG);
    userEnter('list my files');
    await tick(500);
    expect(seen.users).toEqual(['list my files']);
    open('old', `${LONG}\n\nwhat is the weather like`);
    await tick(ID_JUDGEMENT_MS + 500);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(seen.delivered).toEqual([]);
  });

  it('while a first message that ends with a link counts, which the site shows as its words', async () => {
    openPage((text) => addUser(text.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')));
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(LONG);
    userEnter('Read [the notes](https://example.com/a/long/address) first');
    await tick(500);
    expect(seen.users).toEqual(['Read [the notes](https://example.com/a/long/address) first']);
  });

  it('while the same one drawn another way still counts', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(LONG);
    userEnter('3. list my files');
    await tick(500);
    // The site draws the list number as a marker and drops a line.
    open('new', `${LONG.replace(/Rule 4.*\n/, '')}\n\nlist my files`);
    await tick(500);
    expect(seen.chats).toEqual([[null, 'new', true]]);
    expect(seen.delivered).toEqual(['new']);
  });
});

describe('two chats opened one after the other', () => {
  it('neither is left marked as having the instructions', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    userEnter('list my files');
    await tick(500);
    open('one');
    await tick(200);
    open('two', 'something else');
    await tick(ID_JUDGEMENT_MS + 500);
    expect(a.gate.pending('one')).toBe(BLOCK);
    expect(a.gate.pending('two')).toBe(BLOCK);
    expect(seen.delivered).toEqual([]);
  });

  it('nor is one that was left for a new chat before it was known which it was', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    userEnter('list my files');
    await tick(500);
    open('one');
    await tick(200);
    history.replaceState(null, '', '/');
    await tick(500);
    expect(a.gate.pending('one')).toBe(BLOCK);
    expect(seen.delivered).toEqual([]);
  });
});

describe('where Galamay is not in use', () => {
  it('a message for a new chat does not go into a saved one opened meanwhile', async () => {
    const { a } = make();
    a.setActive(false);
    const to = a.conv();
    open('old', 'a question from last week');
    expect(await a.say('good morning', to)).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
  });

  it('nor when it is opened while the message goes in, or before it is pressed again', async () => {
    const { a } = make();
    a.setActive(false);
    sendButton().disabled = true;
    const said = a.say('good morning', a.conv());
    await tick(200);
    open('old');
    sendButton().disabled = false;
    await tick(60_000);
    expect(await said).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect($('#messages').children).toHaveLength(0);
  });

  it('a prompt the user picks goes in with what they had typed, in a chat with an address too', async () => {
    const { a } = make({}, {}, '/c/chat1');
    a.setActive(false);
    box().value = 'my long draft';
    const done = a.insertPrompt({ name: 'fix', text: 'Fix this: {input}' });
    await tick(500);
    expect(await done).toBe(true);
    expect(box().value).toBe('Fix this: my long draft');
  });

  it('a new chat gets it, and its address with it', async () => {
    openPage((text) => {
      history.replaceState(null, '', '/c/new');
      addUser(text);
    });
    const { a } = make();
    a.setActive(false);
    const said = a.say('good morning', a.conv());
    await tick(2000);
    expect(await said).toEqual({ ok: true });
  });
});

describe('the other chat is opened while the message box is being emptied', () => {
  it('its draft is not touched, and no other way is tried', async () => {
    const { a } = make({ composer: { selector: '#composer', kind: 'contenteditable', insert: [{ via: 'execCommand' }, { via: 'execCommand' }] } }, {}, '/c/chat1');
    const ed = el('div', { id: 'composer', attrs: { contenteditable: 'true' } });
    box().replaceWith(ed);
    let inserts = 0;
    Reflect.set(document, 'execCommand', (command: string) => {
      if (command === 'insertText') {
        inserts++;
        ed.textContent = 'half';
        // Between the two tries of emptying it.
        setTimeout(() => {
          open('other', 'something else');
          ed.textContent = '';
          setTimeout(() => (ed.textContent = 'a draft'), 400);
        }, 100);
      }
      return true;
    });
    const sent = a.send(TEXT);
    await tick(5000);
    Reflect.deleteProperty(document, 'execCommand');
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(inserts).toBe(1);
    expect(ed.textContent).toBe('a draft');
  });
});

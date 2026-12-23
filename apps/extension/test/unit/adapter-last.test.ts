// @vitest-environment jsdom
/**
 * The adapter in the rarer turns of a chat: a message drawn only after the
 * user attached a page, a site that drifted from its recorded parts, another
 * chat opened half way through typing, and a reply the page hides, redraws or
 * marks as finished without saying so. What the user wrote stays theirs, and a
 * reply is reported for the question it answers, once.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ChatAdapter, ID_JUDGEMENT_MS, PROBLEM_HOLD_MS, RECHECK_MS } from '../../src/content/adapter.ts';
import { FOLD_ATTR } from '../../src/content/fold.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { AUTOMATIC_LINES } from '../../src/shared/automatic.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, adapterFor, addUser, box, el, finishReply, openPage, reply, sendButton, startReply, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;
let visibility: 'visible' | 'hidden' = 'visible';
Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => visibility });

const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const TEXT = '[galamay results]\nok';
const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';

/** `at` null: the address the page was opened with (chat1). */
function make(spec: Partial<ProviderSpec> = {}, at: string | null = null): { a: ChatAdapter; seen: Seen } {
  if (at !== null) history.replaceState(null, '', at);
  const made = adapterFor(spec, { trusted: true });
  adapter = made.a;
  made.a.start();
  return made;
}
const enter = (text: string): void => {
  box().value = text;
  box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
};
const show = (v: 'visible' | 'hidden'): void => {
  visibility = v;
  document.dispatchEvent(new Event('visibilitychange'));
};
/** The page takes a message and draws nothing: the test draws it when it likes. */
function lateSite(): string[] {
  const taken: string[] = [];
  openPage((t) => void taken.push(t));
  return taken;
}
const userRow = (text: string, id: string): HTMLElement => el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': id } });
/** Another chat of the site, with these messages of the user. */
function otherChat(...users: string[]): void {
  history.replaceState(null, '', '/c/other');
  $('#messages').replaceChildren(...users.map((text, i) => userRow(text, `other-${i}`)));
}
const file = (): File => new File(['x'], 'report.txt', { type: 'text/plain' });
/** The browser's file transfer and paste event, which jsdom lacks. */
function stubFileEvents(): void {
  class Transfer {
    readonly files: File[] = [];
    readonly items = { add: (f: File): void => void this.files.push(f) };
  }
  vi.stubGlobal('DataTransfer', Transfer);
  vi.stubGlobal('ClipboardEvent', Event);
}
const recorded = (more: { verified?: boolean; remove?: string; waitMs?: number } = {}): Partial<ProviderSpec> => ({ attach: { via: ['paste'], added: '.file', verified: true, ...more } });

beforeEach(() => {
  visibility = 'visible';
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  Reflect.deleteProperty(document, 'execCommand');
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('a site that folds long messages in one of its designs only', () => {
  it('shows Galamay\'s own message collapsed there', async () => {
    openPage((text) => $('#messages').append(el('div', { attrs: { 'data-role': 'user', 'data-message-id': 'u' } }, el('div', { class: 'msg-text', text }))));
    $('#banners').append(el('div', { class: 'new-design' }));
    const spec: Partial<ProviderSpec> = { variants: [{ id: 'new', when: '#banners .new-design', spec: { fold: { body: '.msg-text' } } }] };
    const plain: ProviderSpec = { ...mockProvider, ...spec };
    delete plain.fold;
    const a = new ChatAdapter(plain, window);
    adapter = a;
    a.start();
    a.setCollapse(true);
    const results = '[galamay results]\n[result id=c1 tool=fs.list status=ok]\na.png\n[/result]\n[/galamay results]';
    const sent = a.send(results);
    await tick(2000);
    expect(await sent).toEqual({ ok: true });
    expect($('.msg-text').getAttribute(FOLD_ATTR)).toBe('closed');
  });
});

describe('a chat the site shows as empty while a reply is still expected from before a reload', () => {
  const EMPTY: Partial<ProviderSpec> = { emptyChat: '#banners .welcome' };
  function restored(): { a: ChatAdapter; seen: Seen } {
    $('#banners').append(el('div', { class: 'welcome', text: 'How can I help?' }));
    const made = make(EMPTY);
    made.a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    return made;
  }

  it('is free again after a short look, however much the page changes meanwhile', async () => {
    const { a } = restored();
    expect(a.state()).toBe('busy');
    await tick(PROBLEM_HOLD_MS - 500);
    $('#banners').append(el('span'));
    await tick(400);
    expect(a.state()).toBe('busy');
    await tick(200);
    expect(a.state()).toBe('ready');
  });

  it('leaves nothing running when the page is taken down during that look', async () => {
    const { a } = restored();
    await tick(100);
    a.dispose();
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('a page file attached while a message is sent but not drawn yet', () => {
  /** An earlier message on the page, so the adapter knows where the new ones begin. */
  function lateChat(spec: Partial<ProviderSpec> = {}): { a: ChatAdapter; seen: Seen; taken: string[] } {
    stubFileEvents();
    const taken = lateSite();
    addUser('an earlier question', 'earlier');
    const made = make({ ...recorded(), ...spec });
    box().addEventListener('paste', () => $('#banners').append(el('div', { class: 'file', text: 'report.txt' })));
    return { ...made, taken };
  }
  /** The site put the file into the message box, and it is still there. */
  async function attach(a: ChatAdapter): Promise<void> {
    const done = a.attachForUser([file()]);
    await tick(500);
    expect(await done).toBeNull();
  }

  it('the message drawn afterwards did not take the file with it', async () => {
    const { a, seen } = lateChat();
    enter('what is this');
    await tick(200);
    await attach(a);
    addUser('what is this');
    await tick(500);
    expect(seen.users).toEqual(['what is this']);
    expect(a.pageFileWaiting()).toBe(true);
    expect(await a.send(TEXT)).toEqual({ ok: false, error: 'composer_not_empty' });
    // The next message of the user's takes it.
    enter('and this file');
    await tick(200);
    addUser('and this file');
    await tick(500);
    expect(a.pageFileWaiting()).toBe(false);
    expect(seen.files).toEqual([true, false]);
  });

  it('nor does its row, drawn empty first', async () => {
    const { a, seen } = lateChat();
    enter('what is this');
    await tick(200);
    await attach(a);
    const row = addUser('');
    await tick(500);
    expect(a.pageFileWaiting()).toBe(true);
    row.textContent = 'what is this';
    await tick(500);
    expect(seen.users).toEqual(['what is this']);
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('nor does a text of Galamay\'s that the page draws only then', async () => {
    const { a } = lateChat();
    const sent = a.send(TEXT);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    await attach(a);
    const row = addUser('');
    await tick(500);
    expect(a.pageFileWaiting()).toBe(true);
    row.textContent = TEXT;
    await tick(500);
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('nor a message the app sent at a set time', async () => {
    const { a } = lateChat();
    await attach(a);
    addUser(`${AUTOMATIC_LINES[0]}\nRead the news.`);
    await tick(500);
    expect(a.pageFileWaiting()).toBe(true);
  });
});

describe('a notice told by its words, on a site that drifted from its recorded parts', () => {
  const capped = (more: Partial<ProviderSpec>): Partial<ProviderSpec> => ({
    states: { ...mockProvider.states, messageCapText: { selector: '.notice', pattern: 'limit reached', inRow: true } },
    ...more,
  });
  const notice = (): HTMLElement => el('p', { class: 'notice', text: 'Message limit reached' });

  it('without a separate place for a reply\'s text, a reply that says those words is no limit', () => {
    const spec: ProviderSpec = { ...mockProvider, ...capped({}) };
    delete spec.assistantContent;
    const a = new ChatAdapter(spec, window);
    adapter = a;
    a.start();
    addUser('what is a limit');
    const answer = el('div', { attrs: { 'data-role': 'assistant', 'data-message-id': 'a' } }, notice());
    $('#messages').append(answer);
    expect(a.state()).toBe('ready');
    answer.after(notice());
    expect(a.state()).toBe('message_cap');
  });

  it('when the place of a reply\'s text cannot be read, the whole messages are left out', () => {
    const { a } = make(capped({ assistantContent: '::not a selector(' }));
    addUser('what is a limit').append(notice());
    expect(a.state()).toBe('ready');
    $('#messages').append(notice());
    expect(a.state()).toBe('message_cap');
  });

  it('a sign-in notice is still seen when the replies cannot be told', () => {
    const { a } = make({ assistantMessage: '::not a selector(', states: { ...mockProvider.states, signedOutText: { selector: '.gate', pattern: 'please sign in' } } });
    addUser('it said').append(el('p', { class: 'gate', text: 'Please sign in' }));
    expect(a.state()).toBe('ready');
    $('#banners').append(el('p', { class: 'gate', text: 'Please sign in' }));
    expect(a.state()).toBe('signed_out');
  });
});

describe('controls of the site that are not as recorded', () => {
  it('a send button that now says stop is never pressed', async () => {
    const { a } = make({ stopText: '^stop$' });
    const pressed = vi.fn();
    sendButton().addEventListener('click', pressed);
    box().addEventListener('input', () => (sendButton().textContent = 'stop'));
    const sent = a.send(TEXT);
    await tick(10_000);
    expect(await sent).toEqual({ ok: false, error: 'send_button_unavailable' });
    expect(pressed).not.toHaveBeenCalled();
    expect(box().value).toBe('');
  });

  it('a pasted text that became an attachment with no button to press is told, and nothing is sent', async () => {
    const { a } = make({ composer: { ...mockProvider.composer, attachment: '.chip', attachmentRemove: '.chip svg' } });
    box().addEventListener('input', () => {
      if (box().value !== TEXT) return;
      const chip = el('div', { class: 'chip' });
      chip.append(document.createElementNS('http://www.w3.org/2000/svg', 'svg'));
      $('#banners').append(chip);
    });
    const sent = a.send(TEXT);
    await tick(10_000);
    expect(await sent).toEqual({ ok: false, error: 'pasted_as_attachment' });
    expect($('#messages').children).toHaveLength(0);
    expect(box().value).toBe('');
  });

  it('a message emptied from the box and never drawn is not called sent, and nothing is pressed', async () => {
    const { a } = make();
    const pressed = vi.fn();
    sendButton().addEventListener('click', pressed);
    sendButton().disabled = true;
    box().addEventListener('input', () => {
      if (box().value !== '') setTimeout(() => (box().value = ''), 100);
    });
    const sent = a.send(TEXT);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(pressed).not.toHaveBeenCalled();
  });

  it('a site that sends by itself once its hidden tab has the message: that is the send', async () => {
    const taken = lateSite();
    const { a } = make();
    // A press does nothing while the tab is hidden: the box keeps the text.
    sendButton().addEventListener('click', (e) => e.stopImmediatePropagation(), { capture: true });
    show('hidden');
    const sent = a.send(TEXT);
    await tick(60_000);
    addUser(TEXT);
    box().value = '';
    await tick(100);
    expect(await sent).toEqual({ ok: true });
    expect(taken).toEqual([]);
  });

  it('a message the site draws line by line with breaks is known as the one sent', async () => {
    openPage((text) => {
      const bubble = el('div', { class: 'bubble' });
      text.split('\n').forEach((line, i) => bubble.append(...(i > 0 ? [el('br')] : []), document.createTextNode(line)));
      $('#messages').append(el('div', { attrs: { 'data-role': 'user', 'data-message-id': 'u' } }, bubble));
    });
    const { a } = make({ userText: { selector: '.bubble', breaks: true } });
    const sent = a.send(TEXT);
    await tick(2000);
    expect(await sent).toEqual({ ok: true });
  });

  it.each<[string, Partial<ProviderSpec>]>([
    ['with code boxes of its own', { codeBlock: { block: '.codebox' } }],
    ['with plain code blocks', {}],
  ])('a message the site draws as markdown, %s, is read with its code and known as the one said', async (_, code) => {
    openPage(() => {
      const bubble = el(
        'div',
        { class: 'bubble' },
        el('p', {}, document.createTextNode('Run '), el('span', { class: 'ic', text: 'npm test' }), document.createTextNode(' now:')),
        el('div', { class: 'codebox' }, el('pre', {}, el('code', { text: 'npm test' }))),
      );
      $('#messages').append(el('div', { attrs: { 'data-role': 'user', 'data-message-id': 'u' } }, bubble));
    });
    const { a, seen } = make({ userText: { selector: '.bubble', markdown: true }, inlineCode: '.ic', ...code });
    const words = 'Run `npm test` now:\n\n```\nnpm test\n```';
    const said = a.say(words);
    await tick(20_000);
    expect(await said).toEqual({ ok: true });
    expect(seen.users).toEqual([words]);
  });

  it('a code box with no code element in it yet holds the reply until it has one', async () => {
    const { a, seen } = make({ codeBlock: { block: '.codebox' } });
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    const answer = startReply('Here:');
    const codebox = el('div', { class: 'codebox' });
    answer.querySelector('.msg-content')?.append(codebox);
    finishReply(answer);
    await tick(2000);
    expect(seen.done).toEqual([]);
    codebox.append(el('pre', {}, el('code', { text: 'ls' })));
    await tick(3000);
    expect(seen.done.map((d) => d.text)).toEqual(['Here:\n\n```\nls\n```']);
  });
});

describe('a site whose list keys or designs cannot be used', () => {
  it('rows with an empty list key are told apart all the same', async () => {
    let n = 0;
    openPage((text) => $('#messages').append(el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `u${String(n++)}`, 'data-key': '' } })));
    const { seen } = make({ rowKey: 'data-key' });
    enter('one');
    await tick(500);
    reply('first');
    await tick(3000);
    enter('two');
    await tick(500);
    expect(seen.users).toEqual(['one', 'two']);
  });

  it('a design whose messages cannot be picked out: switching Galamay on again throws nothing and starts afresh', async () => {
    const { a, seen } = make({ variants: [{ id: 'new', when: '#banners .new-design', spec: { userMessage: '::not a selector(' } }] }, '/');
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(500);
    reply('hi');
    await tick(3000);
    const before = a.conv().session;
    $('#banners').append(el('div', { class: 'new-design' }));
    await tick(500);
    a.setActive(false);
    expect(() => a.setActive(true)).not.toThrow();
    expect(a.conv().session).not.toBe(before);
    expect(seen.chats).toEqual([[null, null, false]]);
  });
});

describe('another chat opened while something is on its way into the message box', () => {
  it('a text the site turned into an attachment there is to be tried again, not given up', async () => {
    const { a } = make({ composer: { ...mockProvider.composer, attachment: '.chip', attachmentRemove: '.chip button' } });
    box().addEventListener('input', () => {
      if (box().value !== TEXT) return;
      const remove = el('button');
      const chip = el('div', { class: 'chip' }, remove);
      remove.addEventListener('click', () => {
        otherChat('something else');
        chip.remove();
      });
      $('#banners').append(chip);
    });
    const sent = a.send(TEXT);
    await tick(10_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
  });

  it('a new chat that turns into a saved one still loading: no second way is tried', async () => {
    const { a, seen } = make({ composer: { ...mockProvider.composer, insert: [{ via: 'value' }, { via: 'value' }] } }, '/');
    const first = a.send(TEXT);
    await tick(500);
    expect(await first).toEqual({ ok: true });
    reply('Done.');
    await tick(3000);
    const typed = vi.fn(() => {
      history.replaceState(null, '', '/c/old');
      $('#messages').replaceChildren();
      box().value = '';
    });
    box().addEventListener('input', typed);
    const second = a.send(TEXT);
    await tick(5000);
    expect(await second).toEqual({ ok: false, error: 'chat_busy' });
    expect(typed).toHaveBeenCalledTimes(1);
    expect(seen.done).toHaveLength(1);
  });

  it('while a draft is put back after a prompt that did not fit: the draft of the other chat stays', async () => {
    const { a } = make();
    box().value = 'my draft';
    box().addEventListener('input', () => {
      // The site cuts the long text short, and the user opens another chat as the draft comes back.
      if (box().value.startsWith('Fix this')) box().value = 'Fix';
      else if (box().value === 'my draft') {
        otherChat('something else');
        box().value = 'their draft';
      }
    });
    const done = a.insertPrompt({ name: 'fix', text: 'Fix this: {input}' });
    await tick(5000);
    expect(await done).toBe(false);
    expect(box().value).toBe('their draft');
  });

  it('while a draft is put back into a message box the site keeps: what the user typed is not lost', async () => {
    const { a } = make();
    box().value = 'my draft';
    box().addEventListener('input', () => {
      if (box().value.startsWith('Fix this')) box().value = 'Fix';
      else if (box().value === 'my draft') otherChat('something else');
    });
    const done = a.insertPrompt({ name: 'fix', text: 'Fix this: {input}' });
    await tick(5000);
    expect(await done).toBe(false);
    expect(box().value).toBe('my draft');
  });

  it('while a rich message box is emptied after the last way: to be tried again', async () => {
    const { a } = make({ composer: { selector: '#composer', kind: 'contenteditable', insert: [{ via: 'execCommand' }] } });
    const ed = el('div', { id: 'composer', attrs: { contenteditable: 'true' } });
    box().replaceWith(ed);
    // The editor puts in half of the text and takes a deletion only as an input event, a moment later.
    Reflect.set(document, 'execCommand', (command: string) => {
      if (command === 'insertText') ed.textContent = 'half';
      return true;
    });
    ed.addEventListener('beforeinput', (e) => {
      if (e.inputType !== 'deleteContentBackward') return;
      setTimeout(() => {
        otherChat('something else');
        ed.textContent = '';
      }, 100);
    });
    const sent = a.send(TEXT);
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(ed.textContent).toBe('');
  });

  it('where Galamay is not in use: the same words in that chat do not count as sent', async () => {
    openPage(() => undefined);
    const { a } = make();
    a.setActive(false);
    sendButton().addEventListener('click', () => otherChat('a question', 'good morning'));
    const said = a.say('good morning');
    await tick(60_000);
    expect(await said).toEqual({ ok: false, error: 'not_sent' });
  });
});

describe('a file handed to a site whose recorded parts no longer fit', () => {
  beforeEach(stubFileEvents);

  it.each<[string, string, string]>([
    ['is left where the user\'s own words stand', 'my words', 'my words report.txt'],
    ['is taken out of an empty box again', '', ''],
  ])('a text the site typed for it %s', async (_, draft, left) => {
    const { a } = make({ attach: 'generic' });
    box().value = draft;
    box().addEventListener('paste', () => (box().value += ' report.txt'));
    const done = a.attachForUser([file()]);
    await tick(60_000);
    expect(await done).toContain(mockProvider.name);
    expect(box().value).toBe(left);
  });

  it('the message box is gone by the time the recorded way gave up: said, and nothing stays held', async () => {
    const { a, seen } = make(recorded({ waitMs: 1000 }));
    box().addEventListener('paste', () => box().remove());
    const done = a.attachForUser([file()]);
    await tick(60_000);
    expect(await done).toBe(ATTACH_WORDS.notTaken(mockProvider.name, ['the recorded paste']));
    expect(seen.files).toEqual([true, false]);
  });

  it.each<[string, () => HTMLElement, string | undefined]>([
    ['the site records no way to remove one', () => el('button'), undefined],
    ['the remove mark is no button that can be pressed', () => document.createElementNS('http://www.w3.org/2000/svg', 'svg') as unknown as HTMLElement, '.file svg'],
  ])('followed into another chat, where %s: nothing there is pressed', async (_, control, remove) => {
    const { a } = make(recorded(remove === undefined ? {} : { remove }));
    const pressed = vi.fn();
    box().addEventListener('paste', () =>
      setTimeout(() => {
        const mark = control();
        mark.addEventListener('click', pressed);
        $('#banners').append(el('div', { class: 'file' }, el('span', { text: 'report.txt' }), mark));
      }, 2000),
    );
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(500);
    otherChat('something else');
    await tick(30_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(pressed).not.toHaveBeenCalled();
    expect(box().value).toBe('');
  });
});

describe('a new chat that gets its address', () => {
  const LONG = Array.from({ length: 8 }, (_, i) => `Line number ${String(i)} of a long question about the parser and its tests.`).join('\n');

  it('a site without message ids that draws the question another way: the same chat, and noted as drift', async () => {
    const spec: ProviderSpec = { ...mockProvider };
    delete spec.messageId;
    history.replaceState(null, '', '/');
    const done: string[] = [];
    const chats: Array<[string | null, string | null, boolean]> = [];
    const a = new ChatAdapter(spec, window, { onDone: (d) => done.push(d.text), onChatChanged: (from, to, carried) => chats.push([from, to, carried]) }, { isTrusted: () => true });
    adapter = a;
    a.start();
    a.holdInstructions(BLOCK);
    enter(LONG);
    await tick(500);
    const shown = $('#messages > [data-role="user"]').textContent;
    history.replaceState(null, '', '/c/new');
    $('#messages').replaceChildren(userRow(`${shown}\nShow less`, 'again'));
    await tick(500);
    expect(chats).toEqual([[null, 'new', true]]);
    expect(a.probe().looseMatch).toBe(true);
    reply('All good.');
    await tick(10_000);
    expect(done).toEqual(['All good.']);
  });

  it('while a reply is written again and the page rebuilds its rows: reported under the address', async () => {
    const { a, seen } = make({}, '/');
    enter('hello');
    await tick(200);
    reply('first');
    await tick(3000);
    $('#messages > [data-role="assistant"]').remove();
    const again = startReply('second');
    await tick(500);
    const row = $('#messages > [data-role="user"]');
    // The page empties the row before it takes it out.
    row.textContent = '';
    row.remove();
    history.replaceState(null, '', '/c/new1');
    await tick(300);
    $('#messages').prepend(userRow('hello', 'rebuilt'));
    await tick(300);
    finishReply(again);
    await tick(10_000);
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[1, 'first'], [1, 'second']]);
    expect(a.told().chatId).toBe('new1');
  });

  it('after the user sent a file with no words, with a reply still awaited from the background', async () => {
    const { a, seen } = make({}, '/');
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 3 }, reported: {} });
    // Only a file: the message box holds no text when the user presses send.
    sendButton().click();
    history.replaceState(null, '', '/c/new');
    // The page draws the row of the file, with no text.
    addUser('');
    await tick(300);
    expect(seen.expects).toEqual([3]);
    const answer = startReply('About your file.');
    await tick(200);
    finishReply(answer);
    await tick(10_000);
    expect(seen.done.map((d) => [d.turn, d.text])).toEqual([[3, 'About your file.']]);
  });

  it('a press of New chat before the chat is told apart takes the delivery record back', async () => {
    const { a, seen } = make({}, '/');
    a.holdInstructions(BLOCK);
    enter('hello');
    await tick(200);
    $('#messages').replaceChildren();
    history.replaceState(null, '', '/c/new1');
    await tick(300);
    $('#new-chat').click();
    await tick(ID_JUDGEMENT_MS);
    expect(seen.delivered).toEqual([]);
    // Back in that chat, the next message gets the instructions again.
    history.replaceState(null, '', '/');
    await tick(300);
    history.replaceState(null, '', '/c/new1');
    await tick(300);
    enter('once more');
    await tick(200);
    expect($('#messages').textContent).toBe(`${BLOCK}\n\nonce more`);
  });
});

describe('a site without chat ids, where Galamay is used only when asked', () => {
  it('leaving the chat pages lets the page go at once, and what is typed afterwards is the user\'s alone', async () => {
    const spec: ProviderSpec = { ...mockProvider, paths: '^/chat' };
    delete spec.chatIdPattern;
    history.replaceState(null, '', '/chat');
    const users: string[] = [];
    const a: ChatAdapter = new ChatAdapter(spec, window, { onChatChanged: () => a.setActive(false), onUserMessage: (t) => users.push(t) }, { isTrusted: () => true });
    adapter = a;
    a.start();
    a.holdInstructions(BLOCK);
    history.replaceState(null, '', '/settings');
    $('#banners').append(el('span'));
    await tick(300);
    expect(a.active).toBe(false);
    history.replaceState(null, '', '/chat');
    enter('my own message');
    await tick(1000);
    expect($('#messages').textContent).toBe('my own message');
    expect(users).toEqual([]);
  });
});

describe('the reply the site changes under Galamay', () => {
  async function asked(spec: Partial<ProviderSpec> = {}): Promise<{ a: ChatAdapter; seen: Seen }> {
    const made = make(spec);
    const sent = made.a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    return made;
  }

  it('a version put out of sight is not reported, the one shown instead is', async () => {
    const { seen } = await asked({ assistantIgnoreWithin: '.kept-aside' });
    const first = startReply('the first version');
    await tick(500);
    const aside = el('div', { class: 'kept-aside' });
    $('#messages').append(aside);
    aside.append(first);
    await tick(500);
    reply('the second version');
    await tick(10_000);
    expect(seen.done.map((d) => d.text)).toEqual(['the second version']);
  });

  it('an answer to a message that came from elsewhere is not taken for the awaited one', async () => {
    const { seen } = await asked();
    addUser('sent from another device');
    reply('an answer to that');
    await tick(10_000);
    expect(seen.done).toEqual([]);
    const own = startReply('the answer awaited');
    $('#messages > [data-role="user"]').after(own);
    finishReply(own);
    await tick(10_000);
    expect(seen.done.map((d) => d.text)).toEqual(['the answer awaited']);
  });

  // The stall rule, which would look at the page too, is put far off: only the safety net is left.
  const quiet = { stallMs: 600_000 };

  it('an end mark set in a way the page is not watched for is found by the next looks', async () => {
    const { seen } = await asked({ ...quiet, replyDone: '.msg-content[data-done]' });
    // No stop button was seen: only the mark says the reply is finished.
    const content = el('div', { class: 'msg-content', text: 'quietly done' });
    $('#messages').append(el('div', { attrs: { 'data-role': 'assistant', 'data-message-id': 'a' } }, content));
    await tick(RECHECK_MS * 3);
    expect(seen.done).toEqual([]);
    content.setAttribute('data-done', '');
    await tick(RECHECK_MS * 3);
    expect(seen.done.map((d) => d.text)).toEqual(['quietly done']);
  });

  it('a row the page marks as a reply only later is found by the next looks', async () => {
    const { seen } = await asked({ ...quiet, assistantMessage: '#messages [data-kind="reply"]' });
    const row = el('div', { attrs: { 'data-message-id': 'a' } }, el('div', { class: 'msg-content', text: 'marked late' }), el('div', { class: 'msg-actions' }));
    $('#messages').append(row);
    await tick(1000);
    row.setAttribute('data-kind', 'reply');
    await tick(RECHECK_MS * 3);
    expect(seen.done.map((d) => d.text)).toEqual(['marked late']);
  });
});

describe('a second message sent before the page filled in the row of the first', () => {
  /** The first message is taken and its row drawn empty; the second is drawn whole; then the first gets its text. */
  async function lateFirstRow(at: string, then: () => Promise<void> | void): Promise<{ a: ChatAdapter; seen: Seen }> {
    const taken = lateSite();
    const made = make({}, at);
    enter('first question');
    await tick(200);
    const first = addUser('', 'first');
    await tick(200);
    await then();
    enter('second question');
    await tick(200);
    addUser(taken[1] ?? '', 'second');
    await tick(200);
    first.textContent = 'first question';
    await tick(500);
    return made;
  }
  it('the answer to the second is reported', async () => {
    const { seen } = await lateFirstRow('/c/chat1', () => undefined);
    reply('about the second');
    await tick(20_000);
    expect(seen.done.map((d) => d.text)).toEqual(['about the second']);
  });
  it('the answer to the second is reported when the first is Galamay\'s own, drawn another way, in a new chat', async () => {
    const taken = lateSite();
    const { a, seen } = make({ ownTextMatch: 'letters' }, '/');
    const sent = a.send('[galamay results]\nThe parser test ran, see [the report](https://example.test/r/7) for the rest of it.');
    await tick(500);
    const first = addUser('', 'first');
    await tick(200);
    history.replaceState(null, '', '/c/new');
    $('#banners').append(el('span'));
    await tick(300);
    enter('second question');
    await tick(200);
    addUser(taken[1] ?? '', 'second');
    await tick(200);
    // The site shows the link as its words.
    first.textContent = '[galamay results]\nThe parser test ran, see the report for the rest of it.';
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    reply('about the second');
    await tick(20_000);
    expect(seen.done.map((d) => d.text)).toEqual(['about the second']);
  });
  it('the answer to the second is reported in a new chat too', async () => {
    const { seen } = await lateFirstRow('/', async () => {
      history.replaceState(null, '', '/c/new');
      $('#banners').append(el('span'));
      await tick(300);
    });
    reply('about the second');
    await tick(20_000);
    expect(seen.done.map((d) => d.text)).toEqual(['about the second']);
  });
});

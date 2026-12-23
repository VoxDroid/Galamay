// @vitest-environment jsdom
/**
 * The adapter at the edges of a send: a message box that will not empty, a
 * site that sends or draws late, a tab in the background, a chat that changes
 * in the middle, and page files and replies on sites that say little. What
 * is answered must be true, and nothing may go out twice or stay behind.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ChatAdapter, ID_JUDGEMENT_MS, OWN_TEXT_CUT_MIN_CHARS, PROBLEM_HOLD_MS, RECHECK_MS } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, finishReply, openPage, reply, sendButton, startReply, type Seen } from './adapter-page.ts';

const TEXT = '[galamay results]\nok';
const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
let adapter: ChatAdapter | null = null;
let hidden = false;

function make(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}, at = '/c/chat1'): { a: ChatAdapter; seen: Seen } {
  history.replaceState(null, '', at);
  const made = adapterFor(spec, opts);
  adapter = made.a;
  made.a.start();
  return made;
}
const setHidden = (on: boolean): void => {
  hidden = on;
  document.dispatchEvent(new Event('visibilitychange'));
};
function open(id: string, ...users: string[]): void {
  history.replaceState(null, '', `/c/${id}`);
  $('#messages').replaceChildren(...users.map((text, i) => el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `${id}-${i}` } })));
}
const userEnter = (text: string): void => {
  box().value = text;
  box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
};
const trace = (a: ChatAdapter): string[] => a.traceList().map((e) => e.text);
const file = (name = 'report.txt', type = 'text/plain'): File => new File(['x'], name, { type });
function stubTransfer(): void {
  class Transfer {
    readonly files: File[] = [];
    readonly items = { add: (f: File): void => void this.files.push(f) };
  }
  vi.stubGlobal('DataTransfer', Transfer);
  vi.stubGlobal('ClipboardEvent', Event);
  vi.stubGlobal('DragEvent', Event);
}
/** A file card near the message box with the site's remove button. */
function card(name: string): HTMLElement {
  const b = el('button', { attrs: { 'aria-label': 'Remove file' } });
  const c = el('div', { class: 'file' }, el('span', { text: name }), b);
  b.addEventListener('click', () => c.remove());
  return c;
}

beforeEach(() => {
  vi.useFakeTimers();
  hidden = false;
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (hidden ? 'hidden' : 'visible') });
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  Reflect.deleteProperty(document, 'visibilityState');
  Reflect.deleteProperty(document, 'execCommand');
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('a site that sends or draws at an odd moment', () => {
  it('sends what is put in the box by itself: it went out once, and nothing is pressed', async () => {
    const { a } = make();
    const presses = vi.fn();
    sendButton().addEventListener('click', presses);
    box().addEventListener('input', () => {
      const text = box().value;
      if (text === '') return;
      box().value = '';
      addUser(text);
    });
    const sent = a.send(TEXT);
    await tick(3000);
    expect(await sent).toEqual({ ok: true });
    expect(presses).not.toHaveBeenCalled();
    expect($('#messages').children).toHaveLength(1);
  });

  it('empties the box and draws the results seconds later: they count as sent', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    box().value = '';
    await tick(5000);
    addUser(TEXT);
    await tick(200);
    expect(await sent).toEqual({ ok: true });
  });

  it('empties the box, writes its reply and draws the results only then', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    box().value = '';
    await tick(4000);
    $('#stop').hidden = false;
    await tick(9000);
    addUser(TEXT);
    await tick(200);
    expect(await sent).toEqual({ ok: true });
  });

  it('while the clock of the computer jumps: the press loop ends, and the text is not pressed again', async () => {
    openPage(() => undefined);
    const { a } = make();
    const presses = vi.fn();
    sendButton().replaceWith(el('button', { id: 'send' }));
    sendButton().addEventListener('click', presses);
    const sent = a.send(TEXT);
    await tick(500);
    expect(presses).toHaveBeenCalledTimes(1);
    vi.setSystemTime(Date.now() + 60_000);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(presses).toHaveBeenCalledTimes(1);
  });

  it('two messages of the app that were left in the box and go out later are not the user\'s writing', async () => {
    openPage(() => undefined);
    const { a, seen } = make({}, { trusted: true });
    const sayLost = async (text: string): Promise<void> => {
      const said = a.say(text);
      await tick(60_000);
      expect(await said).toEqual({ ok: false, error: 'not_sent' });
    };
    await sayLost('good morning');
    await sayLost('and again');
    expect(box().value).toBe('');
    expect(seen.users).toEqual([]);
  });
});

describe('a message box that will not do as asked', () => {
  /** A rich editor: a contenteditable box that does only what `does` does with a command. */
  function rich(does: (command: string, value: string | undefined, ed: HTMLElement) => boolean): HTMLElement {
    const ed = el('div', { id: 'composer', attrs: { contenteditable: 'true' } });
    box().replaceWith(ed);
    // The plain page's own button reads a plain box.
    sendButton().replaceWith(el('button', { id: 'send' }));
    Reflect.set(document, 'execCommand', (command: string, _ui: boolean, value?: string) => does(command, value, ed));
    return ed;
  }
  const spec: Partial<ProviderSpec> = { composer: { selector: '#composer', kind: 'contenteditable' } };

  it('keeps half a text and will not let go of it: said, and nothing is sent', async () => {
    const ed = rich((command, value, box_) => {
      if (command === 'insertText') box_.textContent = (value ?? '').slice(0, 5);
      return true;
    });
    const { a, seen } = make(spec);
    const sent = a.send(TEXT);
    await tick(10_000);
    expect(await sent).toEqual({ ok: false, error: 'not_inserted' });
    expect(ed.textContent).toBe(TEXT.slice(0, 5));
    expect($('#messages').children).toHaveLength(0);
    expect(seen.users).toEqual([]);
  });

  it('takes a paste without a word: the text is in, and it is sent', async () => {
    stubTransfer();
    vi.stubGlobal('DataTransfer', class { setData(): void { /* the page reads its own copy below */ } });
    const ed = rich(() => false);
    ed.addEventListener('paste', () => (ed.textContent = TEXT));
    sendButton().addEventListener('click', () => {
      const text = ed.textContent;
      ed.textContent = '';
      addUser(text);
    });
    const { a } = make({ composer: { selector: '#composer', kind: 'contenteditable', insert: [{ via: 'paste' }] } });
    const sent = a.send(TEXT);
    await tick(2000);
    expect(await sent).toEqual({ ok: true });
  });

  it('a window without a selection is written to all the same', async () => {
    vi.spyOn(window, 'getSelection').mockReturnValue(null);
    const ed = rich((command, value, box_) => {
      box_.textContent = command === 'insertText' ? (value ?? '') : '';
      return true;
    });
    sendButton().addEventListener('click', () => {
      const text = ed.textContent;
      ed.textContent = '';
      addUser(text);
    });
    const { a } = make(spec);
    const sent = a.send(TEXT);
    await tick(2000);
    expect(await sent).toEqual({ ok: true });
  });
});

describe('a tab in the background', () => {
  it('results not named for a task wait there too, and count once the page shows them', async () => {
    let held = '';
    openPage((text) => (held = text));
    const { a } = make();
    setHidden(true);
    const sent = a.send(TEXT);
    await tick(40_000);
    setHidden(false);
    addUser(held);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
  });

  it('results the site still does not take once the tab is shown: said, after a last try', async () => {
    openPage(() => undefined);
    const { a } = make();
    let presses = 0;
    sendButton().replaceWith(el('button', { id: 'send' }));
    sendButton().addEventListener('click', () => presses++);
    setHidden(true);
    const sent = a.send(TEXT, 't1:1');
    await tick(40_000);
    expect(presses).toBe(1);
    setHidden(false);
    await tick(60_000);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(presses).toBeGreaterThan(1);
  });

  it('a reply that is empty there is waited for as long as nobody can see the page', async () => {
    const { a, seen } = make();
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    setHidden(true);
    const m = startReply('');
    finishReply(m);
    await tick(120_000);
    expect(seen.done).toEqual([]);
    setHidden(false);
    (m.firstElementChild as HTMLElement).textContent = 'All good.';
    await tick(5000);
    expect(seen.done.map((d) => d.text)).toEqual(['All good.']);
  });
});

describe('the chat changes in the middle', () => {
  it('the text is still in the box of the other chat: only that is taken out', async () => {
    const { a } = make();
    box().addEventListener('input', () => {
      if (box().value === TEXT) open('other', 'something else');
    });
    const sent = a.send(TEXT);
    await tick(2000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
  });

  it('the box of the other chat holds a draft: it stays', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    open('other', 'something else');
    box().value = 'a draft';
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('a draft');
  });

  it('a message of the app the same, also where Galamay is not in use', async () => {
    for (const on of [true, false]) {
      const { a, seen } = make();
      a.setActive(on);
      const change = (): void => {
        if (box().value === 'good morning') open('other', 'something else', 'good morning');
      };
      box().addEventListener('input', change);
      const said = a.say('good morning');
      await tick(60_000);
      // The other chat happens to end with the same words: that is not this message.
      expect(await said).toEqual({ ok: false, error: 'chat_changed' });
      expect(box().value).toBe('');
      expect(seen.users).toEqual([]);
      box().removeEventListener('input', change);
      a.dispose();
      openPage();
    }
  });

  it('a message of the app that cannot be taken out of the box again is remembered as the app\'s', async () => {
    const { a, seen } = make({}, { trusted: true });
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(200);
    open('other', 'something else');
    // The site puts it back each time.
    box().addEventListener('input', () => (box().value = 'good morning'));
    await tick(5000);
    expect(await said).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('good morning');
    expect(seen.users).toEqual([]);
  });

  it('what the user wrote comes back when they change the chat as the instructions go in', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    box().addEventListener('input', () => {
      if (box().value.startsWith(BLOCK)) open('other', 'something else');
    });
    userEnter('list my files');
    await tick(3000);
    expect(box().value).toBe('list my files');
    expect(seen.users).toEqual([]);
  });

  it('is not put over what the other chat\'s box holds, and nowhere when there is no box', async () => {
    const { a } = make({}, { trusted: true });
    a.holdInstructions(BLOCK);
    let left = false;
    box().addEventListener('input', () => {
      if (left || !box().value.startsWith(BLOCK)) return;
      left = true;
      open('other', 'something else');
      box().value = 'a draft';
    });
    userEnter('list my files');
    await tick(3000);
    expect(box().value).toBe('a draft');
    a.dispose();
    openPage();
    const next = make({}, { trusted: true });
    next.a.holdInstructions(BLOCK);
    box().addEventListener('input', () => {
      open('other', 'something else');
      $('#composer').remove();
    });
    userEnter('list my files');
    await tick(3000);
    expect($('#messages').textContent).toBe('something else');
  });

  it('to one Galamay is not used in: the page is let go at once', async () => {
    history.replaceState(null, '', '/c/chat1');
    const seen: string[] = [];
    const a: ChatAdapter = new ChatAdapter(mockProvider, window, {
      onChatChanged: () => a.setActive(false),
      onUserMessage: (t) => seen.push(t),
    });
    adapter = a;
    a.start();
    open('other', 'something else');
    await tick(1000);
    addUser('hello');
    await tick(1000);
    expect(seen).toEqual([]);
    expect(await a.send(TEXT)).toMatchObject({ ok: false });
  });

  it('and leaves the chat pages while the address is being judged: it was another chat', async () => {
    // The chat's own settings page keeps the chat id in the address.
    const { a, seen } = make({ paths: '^/(c/[^/]+)?$' }, {}, '/');
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    reply('Done.');
    await tick(2000);
    const before = a.conv().session;
    open('old');
    await tick(100);
    expect(a.told().chatId).toBeNull();
    history.replaceState(null, '', '/c/old/settings');
    $('#messages').append(el('i'));
    await tick(100);
    expect(a.conv().session).not.toBe(before);
    expect(seen.chats).toEqual([[null, 'old', false]]);
    expect(trace(a).some((x) => x.startsWith('chat_judged ended why=left_route'))).toBe(true);
  });
});

describe('files on their way when something goes wrong', () => {
  const recorded: Partial<ProviderSpec> = { attach: { via: ['paste', 'drop'], added: '.file', remove: '.file button', verified: true, waitMs: 2000 } };

  it('the text cannot go out: the files are taken out again', async () => {
    stubTransfer();
    const { a } = make(recorded);
    box().addEventListener('paste', () => $('#banners').append(card('report.txt')));
    sendButton().disabled = true;
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(180_000);
    expect(await sent).toMatchObject({ ok: false });
    expect($('#banners').children).toHaveLength(0);
    expect(box().value).toBe('');
  });

  it('the chat changes while the text goes in: by its name, whichever way the file went in', async () => {
    stubTransfer();
    for (const spec of [recorded, { attach: 'generic' } as Partial<ProviderSpec>]) {
      const { a } = make(spec);
      const form = el('form', {}, el('div', { id: 'files' }), box());
      document.body.append(form);
      box().addEventListener('paste', () => $('#files').append(card('report.txt')));
      sendButton().disabled = true;
      const sent = a.send(TEXT, 'k', [file()]);
      await tick(1000);
      expect($('#files').textContent).toBe('report.txt');
      open('other', 'something else');
      $('#files').append(card('holiday.jpg'));
      await tick(200_000);
      expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
      expect($('#files').textContent).toBe('holiday.jpg');
      a.dispose();
      openPage();
    }
  });

  it('the first way did not work and the chat changes: the second is not tried', async () => {
    stubTransfer();
    const { a } = make(recorded);
    const drops = vi.fn();
    box().addEventListener('drop', drops);
    // The site takes only a part of it.
    box().addEventListener('paste', () => $('#banners').append(el('div', { class: 'file' }, el('span', { text: 'report.txt' }), el('button'))));
    const sent = a.send(TEXT, 'k', [file(), file('two.txt')]);
    await tick(2200);
    open('other', 'something else');
    await tick(20_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(drops).not.toHaveBeenCalled();
  });

  it('a remove control that is a picture is left alone', async () => {
    stubTransfer();
    const { a } = make({ attach: { via: ['paste'], added: '.file', remove: '.file svg', verified: true, waitMs: 2000 } });
    const pressed = vi.fn();
    box().addEventListener('paste', () => {
      const c = el('div', { class: 'file' }, el('span', { text: 'report.txt' }));
      const picture = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
      picture.addEventListener('click', pressed);
      c.append(picture);
      $('#banners').append(c);
    });
    sendButton().disabled = true;
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(180_000);
    expect(await sent).toMatchObject({ ok: false });
    const again = a.send(TEXT, 'k', [file()]);
    await tick(500);
    open('other', 'something else');
    await tick(180_000);
    expect(await again).toMatchObject({ ok: false });
    expect(pressed).not.toHaveBeenCalled();
  });

  it('a page the user attaches: what they wrote stays, whatever the site does with the file', async () => {
    const { a } = make();
    box().value = 'have a look at this';
    // The site types the file's name instead of taking it.
    box().addEventListener('paste', () => (box().value += ' report.txt'));
    const attached = a.attachForUser([file()]);
    await tick(60_000);
    expect(await attached).toContain('did not take a file');
    expect(box().value).toContain('have a look at this');
  });

  it('the site says no in a notice: its words are passed on', async () => {
    const { a } = make();
    box().addEventListener('paste', () => document.body.append(el('div', { text: 'This file type is not supported.', attrs: { role: 'alert' } })));
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(30_000);
    expect(await sent).toEqual({ ok: false, error: ATTACH_WORDS.refused(mockProvider.name, 'This file type is not supported.') });
  });

  it('the message box goes away meanwhile: said', async () => {
    const { a } = make();
    box().addEventListener('paste', () => $('#composer').remove());
    const sent = a.send(TEXT, 'k', [file()]);
    await tick(60_000);
    expect(await sent).toMatchObject({ ok: false });
  });

  it('nothing is held after a page file is said to be gone, also when none was there', () => {
    const { a, seen } = make();
    a.pageFileGone();
    expect(seen.files).toEqual([]);
    expect(a.pageFileWaiting()).toBe(false);
  });
});

describe('a file of the user\'s in the message box', () => {
  async function attached(spec: Partial<ProviderSpec> = {}, before: () => void = () => undefined): Promise<{ a: ChatAdapter; seen: Seen }> {
    stubTransfer();
    const made = make({ attach: { via: ['paste'], added: '.file', remove: '.file button', verified: true }, ...spec }, { trusted: true });
    before();
    await tick(100);
    box().addEventListener('paste', () => $('#banners').append(card('report.txt')));
    const done = made.a.attachForUser([file()]);
    await tick(500);
    expect(await done).toBeNull();
    expect(made.a.pageFileWaiting()).toBe(true);
    return made;
  }

  it('a row without its text yet, or a message the app sent by itself, says nothing about it', async () => {
    const { a } = await attached();
    addUser('[galamay results]\nold');
    await tick(3000);
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('a list that runs from the bottom up, scrolled away from its end, may hold newer messages', async () => {
    const list = (top: number) => (): void => {
      const m = $('#messages');
      m.style.overflowY = 'auto';
      m.style.flexDirection = 'column-reverse';
      for (const [name, value] of [['scrollHeight', 2000], ['clientHeight', 500], ['scrollTop', top]] as const) {
        Object.defineProperty(m, name, { configurable: true, get: () => value });
      }
      addUser('one');
    };
    const away = await attached({}, list(-900));
    addUser('two');
    await tick(200);
    // Not known what was new before: the file is still taken to be there.
    expect(away.a.pageFileWaiting()).toBe(true);
    away.a.dispose();
    openPage();
    const end = await attached({}, list(0));
    addUser('two');
    await tick(3000);
    expect(end.a.pageFileWaiting()).toBe(false);
  });

  it('a wrapper that does not scroll is passed over', async () => {
    const { a } = await attached({}, () => {
      const m = $('#messages');
      Object.defineProperty(m, 'scrollHeight', { configurable: true, get: () => 2000 });
      Object.defineProperty(m, 'clientHeight', { configurable: true, get: () => 500 });
      addUser('one');
    });
    addUser('two');
    await tick(3000);
    expect(a.pageFileWaiting()).toBe(false);
  });
});

describe('one button for sending and stopping', () => {
  it('is not pressed as the send button while it reads Stop', async () => {
    openPage(() => undefined);
    const { a } = make({ stopButton: '#send', stopText: '^Stop$' });
    const sent = a.send(TEXT);
    await tick(60_000);
    expect(await sent).toMatchObject({ ok: false });
    box().value = TEXT;
    sendButton().textContent = 'Stop';
    const presses = vi.fn();
    sendButton().addEventListener('click', presses);
    expect(a.sendTyped()).toBe(false);
    expect(presses).not.toHaveBeenCalled();
  });
});

describe('a reply awaited since before the page was loaded', () => {
  it('is given up when the chat stays empty, also when the page is left at that moment', async () => {
    const { a } = make({}, {}, '/');
    const { session } = a.conv();
    a.restore({ instructions: null, delivered: {}, expect: { key: `session:${session}`, turn: 1 }, reported: {} });
    const key = trace(a).some((x) => x.startsWith('expect set turn=1 by=restore'));
    if (!key) {
      // A chat with an address: the same, by its id.
      history.replaceState(null, '', '/c/chat1');
      await tick(100);
      a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    }
    await tick(100);
    $('#messages').append(el('i'));
    await tick(100);
    a.dispose();
    await tick(PROBLEM_HOLD_MS * 2);
    expect(vi.getTimerCount()).toBe(0);
  });
});

describe('a site that shows only the start of a long message', () => {
  const cutSpec: Partial<ProviderSpec> = { userText: { selector: '.t', cut: '.more' } };
  const row = (text: string, more = true): HTMLElement =>
    el('div', { attrs: { 'data-role': 'user', 'data-message-id': `long-${text.length}` } }, el('div', { class: 't', text }), ...(more ? [el('button', { class: 'more', text: 'Show more' })] : []));

  it('its start is enough to know the app\'s message where Galamay is not in use', async () => {
    openPage((text) => $('#messages').append(row(text.slice(0, OWN_TEXT_CUT_MIN_CHARS + 1500))));
    const { a } = make(cutSpec);
    a.setActive(false);
    const long = 'words and more words. '.repeat(300).trim();
    const said = a.say(long);
    await tick(2000);
    expect(await said).toEqual({ ok: true });
  });

  it('and to know the chat again after it got its address', async () => {
    const long = `[galamay results]\n${'words and more words. '.repeat(300)}`.trim();
    openPage((text) => $('#messages').append(row(text.slice(0, OWN_TEXT_CUT_MIN_CHARS + 1500))));
    const { a } = make(cutSpec, {}, '/');
    const { session } = a.conv();
    const sent = a.send(long);
    await tick(1000);
    expect(await sent).toEqual({ ok: true });
    history.replaceState(null, '', '/c/new');
    $('#messages').replaceChildren(row(long.slice(0, OWN_TEXT_CUT_MIN_CHARS + 1400)));
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(a.told()).toEqual({ chatId: 'new', session });
  });
});

describe('the reply on a site that says little', () => {
  const sendOk = async (a: ChatAdapter): Promise<void> => {
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
  };

  it('no mark for a finished reply: one that was there before the page was read is old', async () => {
    const { a, seen } = make({ replyDone: undefined } as unknown as Partial<ProviderSpec>);
    addUser('hello');
    $('#messages').append(el('div', { attrs: { 'data-role': 'assistant', 'data-message-id': 'a-old' } }, el('div', { class: 'msg-content', text: 'An old answer.' })));
    a.restore({ instructions: null, delivered: {}, expect: { key: 'chat1', turn: 1 }, reported: {} });
    await tick(10_000);
    expect(seen.done).toEqual([]);
    expect(trace(a).some((x) => x.includes('why=history'))).toBe(true);
  });

  it('the place of its end mark cannot be read: the mark in the reply still counts', async () => {
    const { a, seen } = make({ replyDoneScope: '::not a selector(' });
    await sendOk(a);
    const m = startReply('All good.');
    await tick(1000);
    expect(seen.done).toEqual([]);
    finishReply(m);
    await tick(3000);
    expect(seen.done.map((d) => d.text)).toEqual(['All good.']);
  });

  it('a finished reply that has no text yet is not reported by the safety net either', async () => {
    const { a, seen } = make();
    await sendOk(a);
    (a as unknown as { expect: null; current: null }).expect = null;
    (a as unknown as { expect: null; current: null }).current = null;
    const m = startReply('');
    finishReply(m);
    $('#stop').hidden = true;
    await tick(RECHECK_MS * 5);
    expect(seen.done).toEqual([]);
    (m.firstElementChild as HTMLElement).textContent = 'All good.';
    await tick(RECHECK_MS * 5);
    expect(seen.done.map((d) => d.text)).toEqual(['All good.']);
  });
});

describe('the last corners', () => {
  const LONG = `[galamay instructions]\n${Array.from({ length: 12 }, (_, i) => `Rule ${i}: this line of the instructions is the same in every chat.`).join('\n')}\n[/galamay instructions]`;

  it('a first message the site draws in its own way, with the address: the same chat', async () => {
    openPage(() => undefined);
    const { a, seen } = make({}, { trusted: true }, '/');
    const { session } = a.conv();
    a.holdInstructions(LONG);
    userEnter('list my files');
    await tick(500);
    open('new', '[galamay instructions] 13 lines hidden list my files');
    await tick(500);
    expect(a.told()).toEqual({ chatId: 'new', session });
    expect(seen.users).toEqual(['list my files']);
    expect(trace(a).some((x) => x.startsWith('chat_judged same why=message_claimed'))).toBe(true);
  });

  it('a first message not drawn yet is not taken for the one of an earlier chat with the same instructions', async () => {
    openPage(() => undefined);
    const { a, seen } = make({}, { trusted: true }, '/');
    const { session } = a.conv();
    a.holdInstructions(LONG);
    userEnter('list my files');
    await tick(500);
    open('old', `${LONG}\n\nwhat is the weather like`);
    await tick(ID_JUDGEMENT_MS + 500);
    expect(a.told().session).not.toBe(session);
    expect(seen.users).toEqual([]);
  });

  it('a send that breaks off does not keep the next one from going out', async () => {
    history.replaceState(null, '', '/c/chat1');
    let breaks = true;
    openPage((text) => {
      if (!breaks) addUser(text);
    });
    const a = new ChatAdapter(mockProvider, window, {
      onSendParked: () => {
        if (breaks) throw new Error('gone');
      },
    });
    adapter = a;
    a.start();
    setHidden(true);
    const first = a.send(TEXT, 't1:1').catch((e: unknown) => String(e));
    await tick(60_000);
    expect(await first).toBe('Error: gone');
    breaks = false;
    setHidden(false);
    box().value = '';
    const next = a.send(TEXT, 't1:2');
    await tick(2000);
    expect(await next).toEqual({ ok: true });
  });

  it('results that were not seen sent and are sent again with the same words count for the second time', async () => {
    let lost = true;
    openPage((text) => {
      if (!lost) addUser(text);
    });
    const { a } = make();
    const first = a.send(TEXT, 't1:1');
    await tick(120_000);
    expect(await first).toEqual({ ok: false, error: 'not_sent' });
    lost = false;
    const again = a.send(TEXT, 't1:2');
    await tick(2000);
    expect(await again).toEqual({ ok: true });
  });

  it('a message sent while the chat is judged that the page then drops is told to nobody', async () => {
    const { a, seen } = make({}, { trusted: true }, '/');
    userEnter('hello');
    await tick(300);
    open('old');
    await tick(100);
    userEnter('and this');
    await tick(300);
    open('old', 'something else');
    await tick(ID_JUDGEMENT_MS + 500);
    expect(seen.users).toEqual(['hello']);
    expect(a.told().chatId).toBe('old');
  });

  it('nor when the other chat is one Galamay is not used in', async () => {
    history.replaceState(null, '', '/');
    const users: string[] = [];
    const a: ChatAdapter = new ChatAdapter(mockProvider, window, { onChatChanged: () => a.setActive(false), onUserMessage: (t) => users.push(t) }, { isTrusted: () => true });
    adapter = a;
    a.start();
    userEnter('hello');
    await tick(300);
    open('old');
    await tick(100);
    userEnter('and this');
    await tick(300);
    $('#messages').prepend(el('div', { text: 'something else', attrs: { 'data-role': 'user', 'data-message-id': 'old-0' } }));
    await tick(ID_JUDGEMENT_MS + 500);
    expect(users).toEqual(['hello']);
  });

  it('a second Enter while the block goes in and the chat is judged sends nothing', async () => {
    const { a } = make({}, { trusted: true }, '/');
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    a.holdInstructions(BLOCK);
    sendButton().disabled = true;
    userEnter('list my files');
    await tick(200);
    open('old');
    await tick(100);
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await tick(500);
    expect($('#messages').children).toHaveLength(0);
    open('old', 'something else');
    await tick(ID_JUDGEMENT_MS + 1000);
    expect(box().value).toBe('list my files');
    expect($('#messages').textContent).toBe('something else');
  });

  it('the text became an attachment and the other chat is opened as it is taken out: its draft stays', async () => {
    const { a } = make({ composer: { ...mockProvider.composer, attachment: '.pasted', attachmentRemove: '.pasted button' } });
    box().addEventListener('input', () => {
      if (box().value !== TEXT) return;
      box().value = '';
      $('#banners').append(el('div', { class: 'pasted' }, el('button')));
      setTimeout(() => {
        open('other', 'something else');
        $('#banners').replaceChildren();
        box().value = 'a draft';
      }, 200);
    });
    const sent = a.send(TEXT);
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('a draft');
  });

  it('the state of a page let go while something is typed: whoever waits is told', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    a.dispose();
    await tick(20_000);
    expect((await sent).ok).toBe(false);
    expect(box().value).toBe('');
  });
});

// @vitest-environment jsdom
/**
 * The adapter where the page or a site's data file is not as expected: a
 * selector the browser cannot read, a page that changes while something is
 * typed, parts that are missing, and asking for things at the wrong moment.
 * Whatever happens, nothing is thrown into the page, nothing of the user's is
 * lost, and what is answered is true.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ID_BLANK_MS, PROBLEM_HOLD_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, adapterFor, addUser, box, el, finishReply, openPage, reply, sendButton, startReply, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;
function make(spec: Partial<ProviderSpec> = {}, opts: { trusted?: boolean } = {}): { a: ChatAdapter; seen: Seen } {
  const made = adapterFor(spec, opts);
  adapter = made.a;
  made.a.start();
  return made;
}
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const TEXT = '[galamay results]\nok';
const composer = (more: Partial<ProviderSpec['composer']>): Partial<ProviderSpec> => ({ composer: { ...mockProvider.composer, ...more } });
const states = (more: Partial<ProviderSpec['states']>): Partial<ProviderSpec> => ({ states: { ...mockProvider.states, ...more } });

beforeEach(() => {
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('a selector of the site\'s data the browser cannot read', () => {
  const BAD = '::not a selector(';
  /** What must still work with it: a reply that is followed and reported, or at least a page that is left alone. */
  it.each<[string, Partial<ProviderSpec>, 'reported' | 'left alone']>([
    ['the message box', composer({ selector: BAD }), 'left alone'],
    ['the send button', { sendButton: BAD }, 'left alone'],
    ['the user\'s messages', { userMessage: BAD }, 'left alone'],
    ['the replies', { assistantMessage: BAD }, 'left alone'],
    ['the text of a reply', { assistantContent: BAD }, 'left alone'],
    ['the end mark of a reply', { replyDone: BAD }, 'left alone'],
    ['the place of the end mark', { replyDone: '.elsewhere', replyDoneScope: BAD }, 'left alone'],
    ['the mark of a reply cut off', { replyCutOff: BAD }, 'reported'],
    ['the stop button', { stopButton: BAD }, 'reported'],
    ['the page shown now', { root: BAD }, 'reported'],
    ['the new chat button', { newChatButton: BAD }, 'reported'],
    ['the lines of a message', { userText: { selector: '*', lines: BAD } }, 'left alone'],
    ['the text of a message', { userText: { selector: BAD } }, 'left alone'],
    ['the cut mark of a message', { userText: { selector: '*', cut: BAD } }, 'reported'],
    ['the control below the chip', { chipBelow: BAD }, 'reported'],
    ['the limit notice', states({ messageCap: BAD, captcha: BAD, signedOut: BAD, needsUser: BAD, error: BAD }), 'reported'],
    ['the code blocks', { codeBlock: { block: BAD } }, 'reported'],
    ['the site\'s own cards', { skipCard: { card: '#banners', button: BAD, text: '^skip$' } }, 'reported'],
    ['what is never pressed', { neverPress: BAD }, 'reported'],
  ])('%s: nothing is thrown', async (_, spec, outcome) => {
    const { a, seen } = make(spec);
    $('#banners').append(el('button', { text: 'Skip' }));
    const sent = a.send(TEXT);
    await tick(30_000);
    const r = await sent;
    if (outcome === 'reported') {
      expect(r).toEqual({ ok: true });
      reply('All good.');
      await tick(10_000);
      expect(seen.done.map((d) => d.text)).toEqual(['All good.']);
    }
    // Every question the content script asks is answered.
    a.underChip();
    a.capSituation();
    a.newChat();
    expect(a.probe().checks.length).toBeGreaterThan(0);
    await tick(PROBLEM_HOLD_MS);
  });
});

describe('asked at the wrong moment', () => {
  it('before the start and after the end nothing is done', async () => {
    const { a } = adapterFor();
    adapter = a;
    expect(await a.send(TEXT)).toEqual({ ok: false, error: 'adapter_stopped' });
    expect(await a.say('hi')).toEqual({ ok: false, error: 'adapter_stopped' });
    expect(await a.insertPrompt({ name: 'fix', text: 'Fix it' })).toBe(false);
    expect(await a.attachForUser([])).toBe(ATTACH_WORDS.page);
    a.setActive(false);
    a.setActive(true);
    a.start();
    a.start();
    expect(a.state()).toBe('ready');
    a.dispose();
    expect(await a.send(TEXT)).toEqual({ ok: false, error: 'adapter_stopped' });
  });

  it('off the chat pages of the site nothing is touched', async () => {
    const { a } = make({ paths: '^/c/' }, { trusted: true });
    history.replaceState(null, '', '/settings');
    await tick(3000);
    expect(a.capSituation()).toBe('other');
    expect(a.underChip()).toBeNull();
    expect(await a.insertPrompt({ name: 'fix', text: 'Fix it' })).toBe(false);
    expect(await a.attachForUser([])).toBe(ATTACH_WORDS.page);
    box().value = 'mine';
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    sendButton().click();
    expect((await a.say('hi')).ok).toBe(false);
  });

  it('without a message box: said, and a prompt is not put anywhere', async () => {
    const { a } = make();
    $('#composer').remove();
    expect(await a.send(TEXT)).toEqual({ ok: false, error: 'composer_not_found' });
    expect(await a.say('hi')).toEqual({ ok: false, error: 'composer_not_found' });
    expect(await a.insertPrompt({ name: 'fix', text: 'Fix it' })).toBe(false);
    expect(await a.attachForUser([])).toBe(ATTACH_WORDS.page);
  });

  it('a new chat button that is not there, not shown or not one of the site', () => {
    const { a } = make();
    $('#new-chat').hidden = true;
    expect(a.newChat()).toBe(false);
    $('#new-chat').remove();
    expect(a.newChat()).toBe(false);
    a.dispose();
    const other = make({ newChatButton: '' });
    expect(other.a.newChat()).toBe(false);
  });
});

describe('a saved prompt put into the message box', () => {
  it('takes what the user typed as its input, and nothing is sent', async () => {
    const { a, seen } = make();
    box().value = 'the parser';
    expect(await a.insertPrompt({ name: 'fix', text: 'Fix this: {input}' })).toBe(true);
    expect(box().value).toBe('Fix this: the parser');
    expect(seen.users).toEqual([]);
  });

  it('is not put over a text of Galamay\'s that waits there', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(100);
    expect(await a.insertPrompt({ name: 'fix', text: 'Fix it' })).toBe(false);
    expect(box().value).toBe(TEXT);
    await tick(5000);
    expect(await sent).toEqual({ ok: false, error: 'send_button_unavailable' });
    expect(box().value).toBe('');
  });

  it('the user\'s `/name` goes out as the prompt', async () => {
    const { a, seen } = make({}, { trusted: true });
    a.setPrompts([{ name: 'fix', text: 'Fix this: {input}' }]);
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'x', bubbles: true }));
    box().value = '/fix the parser';
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await tick(500);
    expect(seen.users).toEqual(['Fix this: the parser']);
  });
});

describe('the instructions asked for again', () => {
  it('go in front of the next message of that chat only', async () => {
    const { a, seen } = make({}, { trusted: true });
    const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
    a.holdInstructions(BLOCK);
    const say = async (text: string): Promise<string> => {
      box().value = text;
      box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
      await tick(500);
      const shown = $('#messages').lastElementChild?.textContent ?? '';
      reply('ok');
      await tick(2000);
      return shown;
    };
    expect(await say('one')).toContain(BLOCK);
    expect(await say('two')).toBe('two');
    expect(a.instructionsAgain()).toBe('chat1');
    expect(await say('three')).toContain(BLOCK);
    expect(seen.users).toEqual(['one', 'two', 'three']);
  });
});

describe('the page changes while Galamay types', () => {
  it('the user writes something else before it goes out: theirs stays, ours is not sent', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    box().value = 'wait, this instead';
    sendButton().disabled = false;
    await tick(3000);
    expect(await sent).toEqual({ ok: false, error: 'composer_changed' });
    const said = a.say('good morning');
    await tick(100);
    expect(await said).toEqual({ ok: false, error: 'chat_busy' });
    expect(box().value).toBe('wait, this instead');
    expect(seen.users).toEqual([]);
  });

  it('the same for a message sent as the user', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(200);
    box().value = 'wait, this instead';
    await tick(3000);
    expect(await said).toEqual({ ok: false, error: 'composer_changed' });
    expect(box().value).toBe('wait, this instead');
  });

  it('the box empties without a message: ours counts as sent only once the page shows it', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(200);
    box().value = '';
    await tick(4000);
    addUser('good morning');
    await tick(200);
    expect(await said).toEqual({ ok: true });
    expect(seen.users).toEqual(['good morning']);
    reply('Morning.');
    await tick(2000);
    const never = a.say('and again');
    await tick(200);
    box().value = '';
    await tick(60_000);
    expect(await never).toEqual({ ok: false, error: 'not_sent' });
  });

  it('the box is taken away: nothing went out', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(200);
    $('#composer').remove();
    await tick(60_000);
    expect(await said).toEqual({ ok: false, error: 'not_sent' });
  });

  it('another chat is opened before it goes out: it is taken out again', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const to = a.conv();
    const said = a.say('good morning', to);
    await tick(200);
    history.replaceState(null, '', '/c/chat2');
    sendButton().disabled = false;
    await tick(3000);
    expect(await said).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect(await a.say('good morning', to)).toEqual({ ok: false, error: 'chat_changed' });
    expect(seen.users).toEqual([]);
  });

  /** The user opens another chat of the site: its messages show, and the message box keeps what it holds. */
  const openOther = (): void => {
    history.replaceState(null, '', '/c/chat2');
    $('#messages').replaceChildren(el('div', { text: 'something else', attrs: { 'data-role': 'user', 'data-message-id': 'other1' } }));
  };
  const shownInOther = (): string => $('#messages').textContent;

  it.each([
    ['results', (a: ChatAdapter) => a.send(TEXT)],
    ['a message without a chat named', (a: ChatAdapter) => a.say('good morning')],
  ])('%s never go into another chat the user opened meanwhile', async (_, start) => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const sent = start(a);
    await tick(200);
    openOther();
    sendButton().disabled = false;
    await tick(30_000);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(shownInOther()).toBe('something else');
    expect(box().value).toBe('');
    expect(seen.done).toEqual([]);
    // The chat now shown works as any other.
    const next = a.send(TEXT);
    await tick(1000);
    expect(await next).toEqual({ ok: true });
  });

  it('files that were still uploading are taken out again by their name, and nothing else is touched or sent', async () => {
    class Transfer {
      readonly files: File[] = [];
      readonly items = { add: (f: File): void => void this.files.push(f) };
    }
    vi.stubGlobal('DataTransfer', Transfer);
    vi.stubGlobal('ClipboardEvent', Event);
    try {
      const { a } = make({ attach: { via: ['paste'], added: '.file', remove: '.file button', verified: true } });
      const gone = vi.fn(() => $('#banners').replaceChildren());
      box().addEventListener('paste', () =>
        setTimeout(() => {
          const b = el('button');
          b.addEventListener('click', gone);
          $('#banners').append(el('div', { class: 'file' }, el('span', { text: 'a.txt' }), b));
        }, 3000),
      );
      const sent = a.send(TEXT, 'k', [new File(['x'], 'a.txt')]);
      await tick(1000);
      openOther();
      await tick(20_000);
      expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
      expect(gone).toHaveBeenCalledTimes(1);
      expect(shownInOther()).toBe('something else');
      expect(box().value).toBe('');
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('results pressed on a site that did not take the press are not pressed again in another chat', async () => {
    openPage(() => undefined);
    const { a } = make();
    let presses = 0;
    sendButton().replaceWith(el('button', { id: 'send' }));
    sendButton().addEventListener('click', () => presses++);
    const sent = a.send(TEXT);
    await tick(500);
    expect(presses).toBe(1);
    openOther();
    await tick(60_000);
    expect(presses).toBe(1);
    expect(await sent).toEqual({ ok: false, error: 'not_sent' });
    expect(box().value).toBe('');
  });

  it('results that waited in line for another chat than the one shown now are not typed', async () => {
    const { a } = make();
    const { session } = a.conv();
    openOther();
    expect(await a.send(TEXT, 'k', [], false, session)).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
  });

  it('an address that comes before anything was sent is another chat\'s: what was typed is taken out', async () => {
    history.replaceState(null, '', '/');
    const { a } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    history.replaceState(null, '', '/c/new1');
    sendButton().disabled = false;
    // A new chat gets its address from a message sent in it, and none was.
    await tick(ID_BLANK_MS);
    expect(await sent).toEqual({ ok: false, error: 'chat_changed' });
    expect(box().value).toBe('');
    expect($('#messages').children).toHaveLength(0);
  });

  it('a send button that never comes back: the text is taken out again', async () => {
    const { a } = make();
    sendButton().disabled = true;
    const said = a.say('good morning');
    await tick(4000);
    expect(await said).toEqual({ ok: false, error: 'send_button_unavailable' });
    expect(box().value).toBe('');
  });

  it('a text longer than the site takes is not typed', async () => {
    const { a } = make(composer({ maxChars: 10 }));
    for (const r of [await a.say('x'.repeat(11)), await a.send(`[galamay ${'x'.repeat(11)}`)]) {
      expect(r).toMatchObject({ ok: false, error: expect.stringContaining('takes at most 10 in one message. Nothing was typed.') as string });
    }
    expect(box().value).toBe('');
  });

  it('switched off while it types: it finishes, and then nothing more is read', async () => {
    const { a, seen } = make();
    sendButton().disabled = true;
    const sent = a.send(TEXT);
    await tick(200);
    a.setActive(false);
    sendButton().disabled = false;
    await tick(1000);
    expect(await sent).toEqual({ ok: true });
    reply('Unread.');
    await tick(5000);
    expect(seen.done).toEqual([]);
    a.setActive(true);
    a.setActive(true);
    expect(a.state()).toBe('ready');
  });
});

describe('what the page shows for a send again after a limit', () => {
  it.each([
    ['a limit notice', states({}), 'message-cap-banner', 'cap'],
    ['a bot check', states({}), 'captcha-challenge', 'other'],
    ['a sign-in', states({}), 'signin-required', 'other'],
    ['a question of the site', states({}), 'needs-user', 'other'],
    ['an error', states({}), 'error-banner', 'other'],
    ['nothing', states({}), 'something-else', 'clear'],
  ] as const)('%s', (_, spec, id, situation) => {
    const { a } = make(spec);
    $('#banners').append(el('div', { id }));
    expect(a.capSituation()).toBe(situation);
  });

  it('a check or a sign-in told by the address, a sign-in told by its words, and a reply being written', () => {
    const { a } = make({ paths: '^/', ...states({ captchaUrl: '^/check', signedOutUrl: '^/login', signedOutText: { selector: '#banners p', pattern: '^please sign in$' } }) });
    history.replaceState(null, '', '/check?x');
    expect(a.capSituation()).toBe('other');
    history.replaceState(null, '', '/login');
    expect(a.capSituation()).toBe('other');
    history.replaceState(null, '', '/c/chat1');
    expect(a.capSituation()).toBe('clear');
    $('#banners').append(el('p', { text: 'Please sign in' }));
    expect(a.capSituation()).toBe('other');
    $('#banners').replaceChildren();
    $('#stop').hidden = false;
    expect(a.capSituation()).toBe('other');
  });

  it('a notice in the last row counts, one in an older row or of a wrong pattern does not', () => {
    const inRow = states({ messageCapText: { selector: '.notice', pattern: '^limit reached', inRow: true } });
    const { a } = make({ ...inRow, assistantContent: '.msg-content', userText: { selector: '.said' } });
    const older = addUser('one');
    older.append(el('p', { class: 'notice', text: 'Limit reached' }));
    expect(a.capSituation()).toBe('cap');
    expect(a.underChip()?.className).toBe('notice');
    const newer = addUser('two');
    expect(a.capSituation()).toBe('clear');
    newer.append(el('p', { class: 'said' }, el('span', { class: 'notice', text: 'limit reached, they said' })));
    expect(a.capSituation()).toBe('clear');
    a.dispose();
    const broken = make({ ...inRow, assistantContent: '::bad(' });
    expect(broken.a.capSituation()).toBe('clear');
    broken.a.dispose();
    $('#messages').replaceChildren();
    $('#banners').append(el('p', { class: 'notice', text: 'Limit reached' }), el('p', { class: 'notice', text: `Limit reached ${'x'.repeat(300)}` }));
    expect(make(inRow).a.capSituation()).toBe('cap');
    adapter?.dispose();
    expect(make(states({ messageCapText: { selector: '.notice', pattern: '(' } })).a.capSituation()).toBe('clear');
  });
});

describe('a site with modes', () => {
  const modes = { modeSwitch: { chat: '#chat-mode', task: '#task-mode', pressed: 'aria-pressed' } };
  const draw = (works = true): void => {
    for (const id of ['chat-mode', 'task-mode']) {
      const b = el('button', { id, attrs: { 'aria-pressed': String(id === 'chat-mode') } });
      if (works) b.addEventListener('click', () => document.querySelectorAll('[aria-pressed]').forEach((x) => x.setAttribute('aria-pressed', String(x === b))));
      $('#banners').append(b);
    }
  };
  const wait = async <T>(p: Promise<T>): Promise<T> => {
    await tick(20_000);
    return p;
  };

  it('is switched on an empty new chat, and said as not done otherwise', async () => {
    draw();
    const { a } = make(modes);
    expect(a.pageMode()).toBe('chat');
    // This chat has an address of its own already.
    expect(await wait(a.setMode('task', false))).toBe('not_start_page');
    history.replaceState(null, '', '/');
    expect(await wait(a.setMode('task', false))).toBe('ok');
    expect(await wait(a.setMode('task', false))).toBe('already');
    addUser('hello');
    expect(await wait(a.setMode('chat', false))).toBe('not_start_page');
    expect(await wait(a.setMode('chat', true))).toBe('ok');
    $('#stop').hidden = false;
    await tick(100);
    expect(await wait(a.setMode('task', true))).toBe('not_ready');
  });

  it('a switch that does nothing, is not shown or is not one of the site', async () => {
    draw(false);
    history.replaceState(null, '', '/');
    const { a } = make(modes);
    expect(await wait(a.setMode('task', false))).toBe('not_available');
    $('#task-mode').hidden = true;
    expect(await wait(a.setMode('task', false))).toBe('not_available');
    a.setActive(false);
    expect(await wait(a.setMode('task', false))).toBe('not_available');
    a.dispose();
    const without = make();
    expect(without.a.pageMode()).toBeNull();
    expect(await wait(without.a.setMode('task', false))).toBe('not_available');
  });

  it('is not switched while Galamay types or waits for a reply', async () => {
    draw();
    const { a } = make(modes);
    const sent = a.send(TEXT);
    await tick(1000);
    expect(await sent).toEqual({ ok: true });
    expect(await wait(a.setMode('task', true))).toBe('not_ready');
    expect(await wait(a.setMode('task', false))).toBe('not_start_page');
  });
});

describe('the site\'s own card in front of a reply', () => {
  const skipCard = { skipCard: { card: '.card', button: 'button', text: '^skip$' } };

  it('is skipped once when it has exactly one such control, and left alone otherwise', async () => {
    const { a } = make(skipCard);
    const pressed: string[] = [];
    const card = (...words: string[]): HTMLElement =>
      el('div', { class: 'card' }, ...words.map((w) => {
        const b = el('button', { text: w });
        b.addEventListener('click', () => pressed.push(w));
        return b;
      }));
    $('#banners').append(card('Skip', 'Better'));
    await tick(2000);
    expect(pressed).toEqual(['Skip']);
    $('#banners').replaceChildren(card('Skip', 'skip'));
    await tick(2000);
    $('#banners').replaceChildren(card('Skip it'));
    await tick(2000);
    expect(pressed).toEqual(['Skip']);
    a.setSkipCard(true);
    a.setSkipCard(false);
    $('#banners').replaceChildren(card('Skip'));
    await tick(2000);
    expect(pressed).toEqual(['Skip']);
    a.setSkipCard(true);
    await tick(2000);
    expect(pressed).toEqual(['Skip', 'Skip']);
  });
});

describe('a long session', () => {
  it('keeps only the newest of the messages it has seen, and still knows a new one', async () => {
    for (let i = 0; i < 5005; i++) addUser(`old ${String(i)}`, `old${String(i)}`);
    const { a, seen } = make();
    const sent = a.send(TEXT);
    await tick(500);
    expect(await sent).toEqual({ ok: true });
    reply('Done.');
    await tick(2000);
    expect(seen.done.map((d) => d.text)).toEqual(['Done.']);
  }, 60_000);

  it('follows many sends one after another', async () => {
    const { a, seen } = make();
    for (let i = 0; i < 205; i++) {
      const sent = a.send(`[galamay results] ${String(i)}`);
      await tick(50);
      expect(await sent).toEqual({ ok: true });
      finishReply(startReply(`reply ${String(i)}`));
      await tick(50);
    }
    expect(seen.done).toHaveLength(205);
    expect(new Set(seen.done.map((d) => d.turn)).size).toBe(205);
  }, 60_000);
});

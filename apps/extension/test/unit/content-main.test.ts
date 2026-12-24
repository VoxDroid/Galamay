// @vitest-environment jsdom
/**
 * The content script as a whole: what it tells the background about the chat
 * page, what it does with each message of the background, and that nothing
 * the page itself does passes for the user or for Galamay.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { PROBE_SELF_DELAY_MS } from '../../src/shared/probe.ts';
import { CONTENT_PORT, SWITCHED_OFF } from '../../src/shared/internal.ts';
import { REPLY_MAX_CHARS } from '../../src/shared/protocol.ts';
import { RELOAD_WORDS } from '../../src/shared/activity.ts';
import { $, box, el, finishReply, reply, sendButton, startReply } from './adapter-page.ts';
import {
  chipLine,
  chipShown,
  chipWord,
  deliver,
  forgetPosted,
  init,
  last,
  pageEnter,
  port,
  posted,
  startContent,
  stopContent,
  tick,
  userEnter,
  world,
  type Start,
} from './content-world.ts';

const BLOCK = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
const RESULTS = '[galamay results]\nok';

async function start(o: Start = {}, over: Record<string, unknown> = {}): Promise<void> {
  await startContent(o);
  deliver(init(over));
  await tick(100);
}

/** The background has Galamay type `text`; returns once the send is over. */
async function sendText(key: string, text = RESULTS, more: Record<string, unknown> = {}): Promise<void> {
  deliver({ k: 'send_text', rid: `r-${key}`, key, text, ...more });
  await tick(1000);
}

const probes = (): number => posted('probe_result').filter((p) => p.rid === null).length;
const banner = (id: string): void => $('#banners').append(el('div', { id, text: 'Something is wrong' }));
/** The trace of the page, as a probe of the background asks for it. */
function trace(): string[] {
  deliver({ k: 'probe', rid: 'trace', trace: true });
  return (last('probe_result')?.trace ?? []).map((e) => e.text);
}
/** A button of the site that takes no click: it has lost its listener. */
const deadSendButton = (): void => sendButton().replaceWith(sendButton().cloneNode(true));

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  stopContent();
  vi.useRealTimers();
});

describe('a connection that closes while the script greets the background', () => {
  it('is replaced once, and the next one gets the greeting', async () => {
    await start();
    let broke = false;
    world.postFails = (m) => {
      if (broke || m.k !== 'hello') return false;
      broke = true;
      // The worker goes away in the middle of the post: the browser says so first, then the post fails.
      port().drop();
      return true;
    };
    port().drop();
    await tick(20_000);
    expect(world.ports).toHaveLength(3);
    expect(world.ports.map((p) => p.sent.filter((m) => m.k === 'hello').length)).toEqual([1, 0, 1]);
    expect(port().open).toBe(true);
  });
});

describe('where the content script runs', () => {
  it('says hello to the background on its own port, with the conversation the page shows', async () => {
    await startContent();
    expect(world.ports.map((p) => p.name)).toEqual([CONTENT_PORT]);
    expect(port().sent[0]).toEqual({
      k: 'hello',
      chatId: 'chat1',
      session: expect.stringMatching(/^[A-Za-z0-9_-]{16,64}$/) as string,
      state: 'ready',
      problems: [],
      notes: [],
      inflight: [],
      lost: 0,
    });
  });

  it('does nothing on a page of no chat site it knows', async () => {
    await startContent({ url: 'https://example.com/c/chat1' });
    await tick(10_000);
    expect(world.tries).toEqual([]);
    expect(chipShown()).toBe(false);
  });

  it('does nothing inside a frame, where another page may hold the chat site', async () => {
    const framed = window;
    await startContent({ prepare: () => vi.stubGlobal('window', Object.create(framed, { top: { value: {} } })) });
    await tick(10_000);
    expect(world.tries).toEqual([]);
  });

  it('opens no port when the extension is already gone, and shows nothing', async () => {
    await startContent({ prepare: () => (world.gone = 'no_id') });
    await tick(10_000);
    expect(world.tries).toEqual([]);
    expect(chipShown()).toBe(false);
  });
});

describe('before the background has said whether Galamay is used in this chat', () => {
  it('keeps what the user says, and passes it on once Galamay is used here', async () => {
    await startContent();
    await userEnter('hello');
    expect(posted('user_message')).toEqual([]);
    deliver(init());
    expect(posted('user_message')).toMatchObject([{ chatId: 'chat1', text: 'hello', turn: 1 }]);
  });

  it('drops it when the chat is one Galamay is not used in', async () => {
    await startContent();
    await userEnter('something private');
    deliver(init({ mode: 'ask' }));
    await tick(5000);
    expect(world.ports.flatMap((p) => p.sent).map((m) => JSON.stringify(m)).filter((s) => s.includes('something private'))).toEqual([]);
    expect(posted('user_message')).toEqual([]);
    expect(trace()).toContain('report_dropped kind=user_message why=not_in_use');
  });

  it('keeps no more than 100 reports while it waits', async () => {
    await startContent();
    for (let i = 0; i < 102; i++) await userEnter(`message ${String(i)}`);
    deliver(init());
    expect(posted('user_message')).toHaveLength(100);
    expect(posted('user_message')[0]).toMatchObject({ text: 'message 0' });
    expect(trace().some((t) => t.startsWith('report_dropped') && t.includes('why=early_full'))).toBe(true);
  });
});

describe('a message of the background that is not as the protocol says', () => {
  it('changes nothing on the page and gets no answer', async () => {
    await start();
    forgetPosted();
    const junk: unknown[] = [
      null,
      'send_text',
      [],
      { k: 'nothing_of_ours' },
      { k: 'send_text', rid: 'r1', text: 'no key' },
      { k: 'send_text', rid: 'r1', key: 'k1', text: 7 },
      { k: 'send_text', rid: 'r1', key: 'k1', text: 'x', files: 0 },
      { k: 'say', rid: 'r1', text: '' },
      { k: 'attach', rid: 'r1', name: '../secret.txt', text: 'x' },
      { k: 'chip', word: 'moved report.pdf' },
      { k: 'mode', mode: 'always' },
      { k: 'set_mode', rid: 'r1', mode: 'root', anyChat: true },
      { k: 'insert', prompt: 'text' },
      { k: 'probe', rid: '' },
    ];
    for (const m of junk) deliver(m);
    await tick(1000);
    expect(port().sent).toEqual([]);
    expect(box().value).toBe('');
    expect(world.taken).toEqual([]);
    expect(chipShown()).toBe(false);
  });
});

describe('the page cannot act as the user or as Galamay', () => {
  it('its made-up Enter gets no instruction block and is not reported as delivered', async () => {
    await start({}, { instructions: BLOCK });
    await pageEnter('do it');
    expect(world.taken).toEqual(['do it']);
    expect(posted('instructions_delivered')).toEqual([]);
  });

  it('its own messages and events are not taken as the background\'s', async () => {
    await start();
    forgetPosted();
    const order = { k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS };
    window.postMessage(order, '*');
    window.dispatchEvent(new CustomEvent('galamay-content', { detail: order }));
    document.dispatchEvent(new MessageEvent('message', { data: order }));
    await tick(2000);
    expect(world.taken).toEqual([]);
    // Only the page's usual looks: no result, no state, nothing typed.
    expect(port().sent.filter((m) => m.k !== 'page' && m.k !== 'title')).toEqual([]);
  });
});

describe('the instruction block', () => {
  it('goes in front of the next message of the user, and the background is told it went', async () => {
    await start();
    deliver({ k: 'instructions', text: BLOCK });
    await userEnter('hello');
    expect(world.taken).toEqual([`${BLOCK}\n\nhello`]);
    expect(last('user_message')).toMatchObject({ text: 'hello' });
    expect(last('instructions_delivered')).toMatchObject({ chatId: 'chat1' });
  });

  it('goes in once more when the user asks for it again in the side panel', async () => {
    await start({}, { instructions: BLOCK });
    await userEnter('one');
    reply('Fine.');
    await tick(5000);
    deliver({ k: 'again' });
    expect(last('instructions_again')).toEqual({ k: 'instructions_again', chatId: 'chat1' });
    await userEnter('two');
    expect(world.taken.at(-1)).toBe(`${BLOCK}\n\ntwo`);
  });

  it('is not asked for again in a chat Galamay is not used in', async () => {
    await start({}, { instructions: BLOCK, mode: 'ask' });
    deliver({ k: 'again' });
    expect(posted('instructions_again')).toEqual([]);
  });

  it('has no record to take back in a new chat that has no address yet', async () => {
    await start({ path: '/' }, { instructions: BLOCK });
    deliver({ k: 'again' });
    expect(posted('instructions_again')).toEqual([]);
  });
});

describe('a text of Galamay\'s', () => {
  it('is typed and sent once, and its result is told', async () => {
    await start();
    await sendText('k1');
    expect(world.taken).toEqual([RESULTS]);
    expect(last('delivery')).toEqual({ k: 'delivery', rid: 'r-k1', key: 'k1', ok: true });
    reply('Done.');
    await tick(5000);
    expect(last('assistant_done')).toMatchObject({ chatId: 'chat1', turn: 1, text: 'Done.', chars: 5, complete: true });
    // The same key again: the answer is repeated and nothing is typed.
    deliver({ k: 'send_text', rid: 'r2', key: 'k1', text: RESULTS });
    await tick(1000);
    expect(world.taken).toHaveLength(1);
    expect(last('delivery')).toEqual({ k: 'delivery', rid: 'r2', key: 'k1', ok: true });
  });

  it('asked for twice while it is being typed is typed once and answered once', async () => {
    await start();
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    deliver({ k: 'send_text', rid: 'r2', key: 'k1', text: RESULTS });
    await tick(2000);
    expect(world.taken).toEqual([RESULTS]);
    expect(posted('delivery').map((d) => d.rid)).toEqual(['r1']);
  });

  it('for another conversation than the one shown is not typed', async () => {
    await start();
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    await sendText('k1', RESULTS, { session: 'a-session-of-another-chat' });
    expect(world.taken).toEqual([]);
    expect(last('delivery')).toMatchObject({ ok: false, error: 'chat_changed' });
    expect(probes()).toBe(before);
  });

  it('for a busy chat waits, is given up as busy, and can be typed later under the same key', async () => {
    await start();
    box().value = 'a draft of the user';
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS, task: 't1' });
    await tick(5000);
    expect(posted('held')).toEqual([
      { k: 'held', key: 'k1', on: true },
      { k: 'held', key: 'k1', on: false },
    ]);
    expect(last('delivery')).toEqual({ k: 'delivery', rid: 'r1', key: 'k1', ok: false, error: 'chat_busy' });
    expect(box().value).toBe('a draft of the user');
    box().value = '';
    await sendText('k1');
    expect(world.taken).toEqual([RESULTS]);
    expect(last('delivery')).toMatchObject({ ok: true });
  });

  it('that fails for a reason on the page makes the page look at itself', async () => {
    await start({ spec: { composer: { selector: '#composer', kind: 'textarea', maxChars: 5 } } });
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    await sendText('k1');
    expect(last('delivery')?.error).toContain('takes at most 5');
    expect(probes()).toBe(before + 1);
    // A second failure right after: one look in five seconds is enough.
    await sendText('k2');
    expect(probes()).toBe(before + 1);
  });

  it('typed but not sent goes out when the user presses Send now', async () => {
    await start();
    const good = sendButton();
    deadSendButton();
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    await tick(60_000);
    expect(last('delivery')).toMatchObject({ ok: false, error: 'not_sent' });
    expect(world.taken).toEqual([]);
    sendButton().replaceWith(good);
    deliver({ k: 'send_typed' });
    await tick(500);
    expect(world.taken).toEqual([RESULTS]);
  });

  it('is stopped with the reply when the user stops the task', async () => {
    await start();
    let stops = 0;
    $('#stop').addEventListener('click', () => stops++);
    startReply('Working');
    deliver({ k: 'stop_reply' });
    expect(stops).toBe(1);
  });
});

describe('files of a result', () => {
  const file = (index: number, name: string, over: Record<string, unknown> = {}): Record<string, unknown> => ({
    k: 'file',
    key: 'k1',
    index,
    name,
    mime: 'text/plain',
    b64: btoa(`content of ${name}`),
    ...over,
  });

  it('go into the message box with their content before the text is typed', async () => {
    await start();
    deliver(file(0, 'one.txt'));
    deliver(file(1, 'two.txt'));
    await sendText('k1', RESULTS, { files: 2 });
    await tick(5000);
    expect(world.files.map((f) => [f.name, f.type, f.size])).toEqual([
      ['one.txt', 'text/plain', 'content of one.txt'.length],
      ['two.txt', 'text/plain', 'content of two.txt'.length],
    ]);
    expect(world.taken).toEqual([RESULTS]);
    expect(last('delivery')).toMatchObject({ ok: true });
  });

  it.each([
    ['none arrived', []],
    ['one is missing at the end', [file(0, 'one.txt')]],
    ['one is not base64', [file(0, 'one.txt'), file(1, 'two.txt', { b64: '***' })]],
  ])('are all or nothing: when %s, nothing is typed', async (_why, sent) => {
    await start();
    for (const m of sent) deliver(m);
    await sendText('k1', RESULTS, { files: 2 });
    expect(world.taken).toEqual([]);
    expect(world.files).toEqual([]);
    expect(last('delivery')).toEqual({ k: 'delivery', rid: 'r-k1', key: 'k1', ok: false, error: ATTACH_WORDS.page });
  });

  it('are all or nothing: when the first of two is missing, nothing is typed', async () => {
    await start();
    // A name over the limit: the message is refused and ignored.
    deliver(file(0, `${'n'.repeat(200)}.txt`));
    deliver(file(1, 'two.txt'));
    await sendText('k1', RESULTS, { files: 2 });
    await tick(5000);
    expect(world.taken).toEqual([]);
    expect(last('delivery')).toMatchObject({ ok: false, error: ATTACH_WORDS.page });
  });

  it('are kept for the newest few sends only', async () => {
    await start();
    for (let i = 1; i <= 5; i++) deliver(file(0, `f${String(i)}.txt`, { key: `k${String(i)}` }));
    await sendText('k1', RESULTS, { files: 1 });
    expect(last('delivery')).toMatchObject({ key: 'k1', ok: false, error: ATTACH_WORDS.page });
    await sendText('k5', RESULTS, { files: 1 });
    await tick(5000);
    expect(world.files.map((f) => f.name)).toEqual(['f5.txt']);
    expect(last('delivery')).toMatchObject({ key: 'k5', ok: true });
  });
});

describe('a page the user attaches', () => {
  const attach = { k: 'attach', rid: 'a1', name: 'pages.txt', text: 'the pages' };

  it('goes into the message box, is not sent, and is waited for until the user says it is gone', async () => {
    await start();
    deliver(attach);
    await tick(10_000);
    expect(world.files.map((f) => f.name)).toEqual(['pages.txt']);
    expect(world.taken).toEqual([]);
    expect(last('attach_result')).toEqual({ k: 'attach_result', rid: 'a1', error: null });
    expect(posted('page_file')).toEqual([{ k: 'page_file', waiting: true }]);
    await sendText('k1');
    await tick(5000);
    expect(world.taken).toEqual([]);
    expect(last('delivery')).toMatchObject({ ok: false, error: 'chat_busy' });
    deliver({ k: 'file_gone' });
    expect(last('page_file')).toEqual({ k: 'page_file', waiting: false });
  });

  it('shows on the chip that a file waits', async () => {
    await start();
    deliver({ k: 'chip', word: 'idle' });
    deliver(attach);
    await tick(10_000);
    expect(chipWord()).toBe('file waiting');
    await userEnter('here it is');
    await tick(3000);
    expect(chipWord()).toBe('idle');
    expect(last('page_file')).toEqual({ k: 'page_file', waiting: false });
  });

  it('is refused while a result of Galamay\'s waits for the chat', async () => {
    await start();
    box().value = 'a draft';
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    await tick(100);
    deliver(attach);
    expect(last('attach_result')).toEqual({ k: 'attach_result', rid: 'a1', error: ATTACH_WORDS.waiting });
    expect(world.files).toEqual([]);
    await tick(10_000);
  });

  it('that fails in an unforeseen way is still answered', async () => {
    await start();
    const { ChatAdapter } = await import('../../src/content/adapter.ts');
    vi.spyOn(ChatAdapter.prototype, 'attachForUser').mockRejectedValue(new Error('the page broke'));
    deliver(attach);
    await tick(100);
    expect(last('attach_result')).toEqual({ k: 'attach_result', rid: 'a1', error: ATTACH_WORDS.page });
  });
});

describe('the app speaking as the user', () => {
  it('has its message sent and reported as a message in the chat', async () => {
    await start();
    deliver({ k: 'say', rid: 's1', text: 'good morning' });
    await tick(1000);
    expect(world.taken).toEqual(['good morning']);
    expect(last('say_result')).toEqual({ k: 'say_result', rid: 's1', ok: true });
    expect(last('user_message')).toMatchObject({ text: 'good morning' });
    expect(last('user_message')?.own).toBeUndefined();
  });

  it('by itself is marked as not the user\'s act', async () => {
    await start();
    deliver({ k: 'say', rid: 's1', text: 'good morning', now: true });
    await tick(1000);
    expect(last('user_message')).toMatchObject({ text: 'good morning', own: true });
  });

  it('into a chat the page no longer shows sends nothing', async () => {
    await start();
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    deliver({ k: 'say', rid: 's1', text: 'hi', conv: { chatId: 'chat2', session: 'a-session-of-another-chat' } });
    await tick(1000);
    expect(world.taken).toEqual([]);
    expect(last('say_result')).toEqual({ k: 'say_result', rid: 's1', ok: false, error: 'chat_changed' });
    expect(probes()).toBe(before);
  });

  it('on a page that cannot take it says why, cut to a length the background takes, and looks at the page', async () => {
    await start({ spec: { name: 'N'.repeat(600), composer: { selector: '#composer', kind: 'textarea', maxChars: 2 } } });
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    deliver({ k: 'say', rid: 's1', text: 'too long' });
    await tick(1000);
    const result = last('say_result');
    expect(result?.ok).toBe(false);
    expect(result?.error).toHaveLength(500);
    expect(probes()).toBe(before + 1);
  });
});

describe('how Galamay works in this chat', () => {
  it('"Only when I ask": nothing is read until the user chooses the chat, and the choice is told', async () => {
    await start({}, { mode: 'ask', instructions: BLOCK });
    expect(last('in_use')).toEqual({ k: 'in_use', on: false, chatId: 'chat1', remember: false });
    await userEnter('before');
    expect(world.taken).toEqual(['before']);
    expect(posted('user_message')).toEqual([]);
    deliver({ k: 'use', on: true });
    expect(posted('in_use')).toContainEqual({ k: 'in_use', on: true, chatId: 'chat1', remember: true });
    await userEnter('after');
    expect(world.taken.at(-1)).toBe(`${BLOCK}\n\nafter`);
    expect(posted('user_message').map((m) => m.text)).toEqual(['after']);
  });

  it('follows a choice made in another tab', async () => {
    await start({}, { mode: 'ask' });
    deliver({ k: 'chosen', ids: ['chat1'] });
    expect(last('in_use')).toMatchObject({ on: true, chatId: 'chat1' });
    await userEnter('hello');
    expect(posted('user_message')).toHaveLength(1);
    deliver({ k: 'chosen', ids: [] });
    expect(last('in_use')).toMatchObject({ on: false });
  });

  it('switched off: types nothing, reads nothing, and says it is off', async () => {
    await start();
    deliver({ k: 'mode', mode: 'off' });
    await userEnter('private');
    expect(posted('user_message')).toEqual([]);
    await sendText('k1');
    expect(world.taken).toEqual(['private']);
    expect(last('delivery')).toMatchObject({ ok: false, error: SWITCHED_OFF });
  });
});

describe('the chip on the page', () => {
  it('shows the background\'s word and what Galamay does', async () => {
    await start();
    deliver({ k: 'chip', word: 'working' });
    expect(chipShown()).toBe(true);
    expect(chipWord()).toBe('working');
    deliver({ k: 'activity', a: { kind: 'running', what: 'command', since: Date.now() } });
    expect(chipLine()).not.toBeNull();
    deliver({ k: 'activity', a: null });
    expect(chipLine()).toBeNull();
  });

  it('is drawn again in the user\'s language', async () => {
    await start();
    deliver({ k: 'chip', word: 'working' });
    deliver({ k: 'language', code: 'de', texts: { working: 'arbeitet' } });
    expect(chipWord()).toBe('arbeitet');
    expect(world.roots.some((r) => r.querySelector<HTMLElement>('.chip')?.lang === 'de')).toBe(true);
    deliver({ k: 'language', code: 'en', texts: {} });
    expect(chipWord()).toBe('working');
  });

  it('says the site needs the user while a bot check shows', async () => {
    await start();
    deliver({ k: 'chip', word: 'idle' });
    banner('captcha-challenge');
    await tick(100);
    expect(last('state')?.state).toBe('captcha');
    expect(chipWord()).toBe('needs you');
  });
});

describe('the user\'s settings and requests from the side panel', () => {
  it('collapses Galamay\'s text in the chat only while that is wanted', async () => {
    await start({ spec: { fold: { body: '.text' } }, prepare: () => $('#messages').append(el('div', { attrs: { 'data-role': 'user', 'data-message-id': 'm0' } }, el('div', { class: 'text', text: `${RESULTS}\n[/galamay results]` }))) });
    const collapsed = (): number => world.roots.filter((r) => r.host.isConnected && r.host.parentElement?.dataset['role'] === 'user').length;
    expect(collapsed()).toBe(0);
    deliver({ k: 'collapse', on: true });
    await tick(100);
    expect(collapsed()).toBe(1);
    deliver({ k: 'collapse', on: false });
    await tick(100);
    expect(collapsed()).toBe(0);
  });

  it('presses Skip on the site\'s question about two replies only while the user wants that', async () => {
    let skipped = 0;
    await start({ spec: { skipCard: { card: '#which', button: 'button', text: 'skip' } } });
    const skip = el('button', { text: 'Skip' });
    skip.addEventListener('click', () => skipped++);
    $('#banners').append(el('div', { id: 'which' }, skip));
    await tick(10_000);
    expect(skipped).toBe(0);
    deliver({ k: 'skip_card', on: true });
    await tick(10_000);
    expect(skipped).toBe(1);
  });

  it('puts a saved prompt into the message box and sends nothing', async () => {
    await start();
    box().value = 'the report';
    deliver({ k: 'insert', prompt: { name: 'sum', text: 'Summarise:' } });
    await tick(1000);
    expect(box().value).toBe('Summarise:\n\nthe report');
    expect(world.taken).toEqual([]);
    expect(posted('insert_failed')).toEqual([]);
  });

  it('tells the panel when the prompt could not be put in', async () => {
    await start();
    box().remove();
    deliver({ k: 'insert', prompt: { name: 'sum', text: 'Summarise:' } });
    await tick(1000);
    expect(posted('insert_failed')).toEqual([{ k: 'insert_failed' }]);
  });

  it('sends a saved prompt the user calls by its name', async () => {
    await start();
    deliver({ k: 'prompts', list: [{ name: 'sum', text: 'Summarise:' }] });
    await userEnter('/sum the report');
    expect(world.taken).toEqual(['Summarise:\n\nthe report']);
  });

  it('keeps a new chat above the turns already used in it', async () => {
    await start();
    deliver({ k: 'turns', turns: { chat1: 7 } });
    await userEnter('hello');
    expect(last('user_message')).toMatchObject({ turn: 8 });
  });

  it('switches the site\'s own mode, and answers with the mode the page then shows', async () => {
    await start({
      path: '/',
      spec: { modeSwitch: { chat: '#mode-chat', task: '#mode-task', pressed: 'aria-pressed' } },
      prepare: () => {
        const chat = el('button', { id: 'mode-chat', attrs: { 'aria-pressed': 'true' } });
        const task = el('button', { id: 'mode-task', attrs: { 'aria-pressed': 'false' } });
        task.addEventListener('click', () => {
          chat.setAttribute('aria-pressed', 'false');
          task.setAttribute('aria-pressed', 'true');
        });
        document.body.append(chat, task);
      },
    });
    await tick(2000);
    expect(last('page')).toMatchObject({ mode: 'chat' });
    deliver({ k: 'set_mode', rid: 'm1', mode: 'task', anyChat: false });
    await tick(100);
    expect(last('mode_result')).toEqual({ k: 'mode_result', rid: 'm1', result: 'ok', mode: 'task' });
    expect(last('page')).toMatchObject({ mode: 'task' });
  });

  it('answers that a site without modes has none', async () => {
    await start();
    deliver({ k: 'set_mode', rid: 'm1', mode: 'task', anyChat: true });
    await tick(100);
    expect(last('mode_result')).toEqual({ k: 'mode_result', rid: 'm1', result: 'not_available', mode: null });
  });
});

describe('what the page reports', () => {
  it('tells a new state, and looks at itself when the page shows an error', async () => {
    await start();
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    banner('error-banner');
    await tick(100);
    expect(last('state')).toMatchObject({ chatId: 'chat1', state: 'error' });
    expect(probes()).toBe(before + 1);
  });

  it('looks at itself when the site waits for the user', async () => {
    await start();
    await tick(PROBE_SELF_DELAY_MS + 6000);
    const before = probes();
    banner('needs-user');
    await tick(100);
    expect(last('state')?.state).toBe('needs_user');
    expect(probes()).toBe(before + 1);
  });

  it('looks at itself once shortly after it starts, and answers when the background asks', async () => {
    await start();
    expect(probes()).toBe(0);
    await tick(PROBE_SELF_DELAY_MS);
    expect(probes()).toBe(1);
    expect(last('probe_result')?.trace).toBeUndefined();
    deliver({ k: 'probe', rid: 'p1' });
    expect(last('probe_result')).toMatchObject({ rid: 'p1', ok: true });
    expect(last('probe_result')?.trace).toBeUndefined();
    deliver({ k: 'probe', rid: 'p2', trace: true });
    expect(last('probe_result')?.trace?.length).toBeGreaterThan(0);
  });

  it('does not look at a page of the site that is no chat page, and looks once it becomes one', async () => {
    await start({ path: '/settings', spec: { paths: '^/c/' } });
    await tick(PROBE_SELF_DELAY_MS + 6000);
    expect(probes()).toBe(0);
    history.pushState(null, '', '/c/chat2');
    $('#messages').append(el('div', {}));
    await tick(100);
    expect(probes()).toBe(0);
    await tick(PROBE_SELF_DELAY_MS);
    expect(probes()).toBe(1);
  });

  it('a reply too long to pass on is told by its length only', async () => {
    await start();
    await userEnter('hello');
    reply('x'.repeat(REPLY_MAX_CHARS + 1));
    await tick(10_000);
    expect(last('assistant_done')).toMatchObject({ text: null, chars: REPLY_MAX_CHARS + 1 });
  });

  it('a reply written again for the same message is told as a replacement', async () => {
    await start();
    await userEnter('hello');
    const first = startReply('first answer');
    finishReply(first);
    await tick(5000);
    first.querySelector('.msg-actions')?.remove();
    $('#stop').hidden = false;
    $('.msg-content').textContent = 'second answer';
    await tick(100);
    finishReply(first);
    await tick(10_000);
    expect(posted('assistant_done').map((d) => [d.turn, d.text, d.again])).toEqual([
      [1, 'first answer', undefined],
      [1, 'second answer', true],
    ]);
  });

  it('a reply with a code block that cannot be read whole is not passed on, and that is told', async () => {
    await start({ spec: { codeBlock: { block: 'pre', code: 'code', language: [], redrawn: { editor: '.editor', writing: '.writing' } } } });
    await userEnter('list the files');
    const m = startReply('');
    m.querySelector('.msg-content')?.append(el('pre', {}, el('div', { class: 'editor', text: 'drawn lines' })));
    finishReply(m);
    await tick(60_000);
    expect(posted('assistant_done')).toEqual([]);
    expect(posted('reply_unread')).toMatchObject([{ chatId: 'chat1', turn: 1 }]);
  });

  it('a message of the user the site would not take with the block is put back, and that is told', async () => {
    await start({}, { instructions: BLOCK });
    // The message box takes no text from a script: it empties itself again.
    box().addEventListener('input', () => {
      if (box().value.startsWith('[galamay')) box().value = '';
    });
    await userEnter('hello');
    await tick(10_000);
    expect(last('send_blocked')).toEqual({ k: 'send_blocked', reason: 'not_inserted' });
    expect(world.taken).toEqual([]);
    expect(box().value).toBe('hello');
    expect(probes()).toBeGreaterThan(0);
  });

  it('tells the title once it holds, without the site\'s name, and again when the background starts over', async () => {
    await start({ spec: { name: 'Mock' } });
    document.title = 'Shopping list - Mock';
    await tick(1000);
    expect(posted('title')).toEqual([]);
    await tick(1500);
    expect(posted('title')).toEqual([{ k: 'title', title: 'Shopping list' }]);
    await tick(5000);
    expect(posted('title')).toHaveLength(1);
    deliver(init());
    await tick(2500);
    expect(posted('title')).toHaveLength(2);
  });

  it('tells when the tab goes to the background at once, and the model when it changes', async () => {
    await start({ prepare: () => document.body.append(el('div', { id: 'model-name', text: 'Model A' })) });
    await tick(2000);
    expect(posted('page')).toEqual([{ k: 'page', hidden: false, mode: null, model: null }]);
    await tick(6000);
    expect(last('page')).toMatchObject({ model: 'Model A' });
    const count = posted('page').length;
    await tick(10_000);
    expect(posted('page')).toHaveLength(count);
    world.hidden = true;
    document.dispatchEvent(new Event('visibilitychange'));
    expect(last('page')).toMatchObject({ hidden: true, model: 'Model A' });
  });

  it('reads the model anew in another chat, and keeps it for a new chat that got its address', async () => {
    await start({ path: '/', prepare: () => document.body.append(el('div', { id: 'model-name', text: 'Model A' })) });
    await tick(8000);
    expect(last('page')).toMatchObject({ model: 'Model A' });
    await userEnter('hello');
    history.pushState(null, '', '/c/fresh');
    $('#messages').append(el('div', {}));
    await tick(2500);
    expect(last('page')).toMatchObject({ model: 'Model A' });
    expect(last('state')).toMatchObject({ chatId: 'fresh' });
    history.pushState(null, '', '/c/other');
    $('#messages').replaceChildren();
    await tick(2500);
    expect(last('page')).toMatchObject({ model: null });
    expect(last('state')).toMatchObject({ chatId: 'other' });
  });
});

describe('a new chat whose address is still being judged', () => {
  /** A new chat in which Galamay typed results and the AI answered. */
  async function worked(): Promise<void> {
    await start({ path: '/' });
    await sendText('k1');
    reply('Done.');
    await tick(5000);
  }
  const open = (id: string, ...users: string[]): void => {
    history.pushState(null, '', `/c/${id}`);
    $('#messages').replaceChildren(...users.map((text, i) => el('div', { text, attrs: { 'data-role': 'user', 'data-message-id': `${id}-${String(i)}` } })));
  };

  it('tells nobody the address or the title until that is over', async () => {
    await worked();
    await tick(3000);
    forgetPosted();
    open('old');
    document.title = 'A chat of last week';
    await tick(2500);
    const told = world.ports.flatMap((p) => p.sent).filter((m) => 'chatId' in m && m.chatId !== null);
    expect(told).toEqual([]);
    expect(posted('title')).toEqual([]);
    open('old', 'a question from last week');
    await tick(10_000);
    expect(last('state')).toMatchObject({ chatId: 'old' });
    expect(last('title')).toEqual({ k: 'title', title: 'A chat of last week' });
  });

  it('records nothing about the instruction block for a chat that turns out to be another one', async () => {
    await start({ path: '/' }, { instructions: BLOCK });
    await userEnter('hello');
    open('old');
    await tick(1000);
    expect(posted('instructions_delivered')).toEqual([]);
    open('old', 'a question from last week');
    await tick(10_000);
    expect(last('state')).toMatchObject({ chatId: 'old' });
    expect(posted('instructions_delivered')).toEqual([]);
  });

  it('tells the record of the instruction block once the chat proves to be the same', async () => {
    await start({ path: '/' }, { instructions: BLOCK });
    await userEnter('hello');
    history.pushState(null, '', '/c/fresh');
    const row = $('#messages [data-role="user"]');
    row.remove();
    await tick(1000);
    expect(posted('instructions_delivered')).toEqual([]);
    $('#messages').append(row);
    await tick(1000);
    expect(last('instructions_delivered')).toMatchObject({ chatId: 'fresh' });
  });

  it('says nothing about the model of a chat it has not judged', async () => {
    await start({ path: '/', prepare: () => document.body.append(el('div', { id: 'model-name', text: 'Model A' })) });
    await sendText('k1');
    reply('Done.');
    await tick(8000);
    expect(last('page')).toMatchObject({ model: 'Model A' });
    open('old');
    $('#model-name').textContent = 'Model of another chat';
    await tick(2500);
    world.hidden = true;
    document.dispatchEvent(new Event('visibilitychange'));
    expect(last('page')).toMatchObject({ hidden: true, model: 'Model A' });
  });

  it('knows no model yet when the first look comes while the chat is judged', async () => {
    await start({ path: '/', prepare: () => document.body.append(el('div', { id: 'model-name', text: 'Model A' })) });
    await userEnter('hello');
    history.pushState(null, '', '/c/fresh');
    $('#messages').replaceChildren();
    await tick(2000);
    expect(posted('page')).toEqual([{ k: 'page', hidden: false, mode: null, model: null }]);
  });

  it('tells the reply awaited under the address once the chat is the same', async () => {
    await start({ path: '/' });
    await userEnter('hello');
    history.pushState(null, '', '/c/fresh');
    const row = $('#messages [data-role="user"]');
    row.remove();
    await tick(1000);
    forgetPosted();
    $('#messages').append(row);
    await tick(1000);
    expect(last('expect')).toMatchObject({ chatId: 'fresh', turn: 1 });
  });
});

describe('the extension is reloaded under the page', () => {
  it('stops reading and typing, and the chip says to reload the page', async () => {
    await start({}, { instructions: BLOCK });
    deliver({ k: 'chip', word: 'idle' });
    world.gone = 'throws';
    port().drop();
    await tick(10_000);
    expect(world.tries).toHaveLength(1);
    expect(chipWord()).toBe('not connected');
    expect(chipLine()).toBe(RELOAD_WORDS);
    await userEnter('still mine');
    expect(world.taken).toEqual(['still mine']);
    window.dispatchEvent(new Event('pageshow'));
    await tick(10_000);
    expect(world.tries).toHaveLength(1);
    expect(chipWord()).toBe('not connected');
  });
});

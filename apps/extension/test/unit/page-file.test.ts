// @vitest-environment jsdom
/**
 * A page file the user attached is never sent with a message of Galamay's
 * own: until a message the user sends is seen, the user says the file is gone,
 * or the chat is another one, results, say, "Send now" and retries wait.
 * On ChatGPT, whose page shows no mark for a waiting file, and on claude.ai,
 * whose page does.
 */
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { attachRefusal } from '../../src/content/hold.ts';
import { PAGE_FILE_HELD, notTyped } from '../../src/shared/internal.ts';
import { chatGptProvider } from '../../src/providers/chatgpt.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';
import { AUTOMATIC_LINES } from '../../src/shared/automatic.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { $, UUID, flush, load, proseMirror } from './provider-fixtures.ts';

const file = (): File => new File(['text'], 'page.txt', { type: 'text/plain' });
const OTHER = '99999999-2222-4333-8444-555555555555';
const RESULTS = '[galamay results]\n[result id=c1 tool=fs.list status=ok]\na.txt\n[/result]\n[/galamay results]';

/** jsdom lacks DataTransfer and a ClipboardEvent that carries data: small stand-ins. */
beforeAll(() => {
  if (!('DataTransfer' in window)) {
    class FakeDataTransfer {
      readonly files: File[] = [];
      readonly items = { add: (f: File): void => void this.files.push(f) };
      setData(): void {}
      getData(): string {
        return '';
      }
    }
    Object.defineProperty(window, 'DataTransfer', { value: FakeDataTransfer, configurable: true });
  }
  class FakeClipboardEvent extends Event {
    readonly clipboardData: DataTransfer | null;
    constructor(type: string, init: ClipboardEventInit = {}) {
      super(type, init);
      this.clipboardData = init.clipboardData ?? null;
    }
  }
  Object.defineProperty(window, 'ClipboardEvent', { value: FakeClipboardEvent, configurable: true });
});

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  Reflect.deleteProperty(document, 'execCommand');
  document.body.replaceChildren();
  vi.useRealTimers();
});

function start(spec: ProviderSpec): { a: ChatAdapter; told: boolean[]; users: string[]; own: boolean[] } {
  const told: boolean[] = [];
  const users: string[] = [];
  const own: boolean[] = [];
  const a = new ChatAdapter(spec, window, {
      onPageFile: (w) => told.push(w),
      onUserMessage: (t, _turn, mine) => {
        users.push(t);
        own.push(mine === true);
      },
    }, { isTrusted: () => true });
  a.start();
  adapter = a;
  return { a, told, users, own };
}

function el(tag: string, attrs: Record<string, string> = {}, text = ''): HTMLElement {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  if (text !== '') e.textContent = text;
  return e;
}

/** Attaching takes a while on a page: the timers are run until it answers. */
async function attach(a: ChatAdapter): Promise<string | null> {
  const out = a.attachForUser([file()]);
  await vi.advanceTimersByTimeAsync(60_000);
  return out;
}

async function send(a: ChatAdapter, text = RESULTS): Promise<unknown> {
  const out = a.send(text);
  await vi.advanceTimersByTimeAsync(30_000);
  return out;
}

/** ChatGPT's new chat, with an editor and a send button that draws the user's turn. */
function chatGpt(opts: { takes?: boolean; dead?: boolean } = {}): { lines: string[]; sent: string[]; type: (text: string) => void; press: () => void } {
  load('chatgpt', 'idle', '/');
  const editor = $('form[data-chatgpt-composer] .ProseMirror');
  const trailing = $('[data-composer-trailing-controls]');
  const sent: string[] = [];
  let button: HTMLElement | null = null;
  const ed = proseMirror(editor, (text) => {
    if (text.trim() !== '' && button === null) {
      button = el('button', { type: 'button', 'aria-label': 'Send' });
      button.setAttribute('type', 'submit');
      button.addEventListener('click', (e) => {
        e.preventDefault();
        if (opts.dead === true) return;
        const words = ed.lines.join('\n');
        sent.push(words);
        const turn = el('div', { 'data-virtualized-turn': '' });
        const bubble = el('div', { 'data-user-message-bubble': 'true' });
        bubble.append(el('div', { dir: 'auto' }, words));
        turn.append(bubble);
        $('main').append(turn);
        ed.lines.splice(0, ed.lines.length, '');
        editor.replaceChildren(el('p'));
        button?.remove();
        button = null;
      });
      trailing.append(button);
    } else if (text.trim() === '') {
      button?.remove();
      button = null;
    }
  });
  // The page takes a pasted file and shows nothing Galamay could know it by afterwards.
  editor.addEventListener('paste', () => {
    if (opts.takes === false) return;
    const chip = el('div', {}, 'page.txt');
    chip.append(el('button', { type: 'button', 'aria-label': 'Remove page.txt' }));
    editor.closest('form')?.prepend(chip);
    setTimeout(() => chip.remove(), 2000);
  });
  return {
    lines: ed.lines,
    sent,
    // eslint-disable-next-line @typescript-eslint/no-deprecated
    type: (text) => void document.execCommand('insertText', false, text),
    press: () => button?.click(),
  };
}

describe('a site that shows no mark for a waiting file (ChatGPT)', () => {
  it('sends nothing of its own while the file waits: results, say, Send now', async () => {
    const page = chatGpt();
    const { a, told } = start(chatGptProvider);
    expect(await attach(a)).toBeNull();
    expect(a.pageFileWaiting()).toBe(true);
    expect(told).toEqual([true]);
    expect(await send(a)).toEqual({ ok: false, error: 'composer_not_empty' });
    expect(a.isFree()).toBe(false);
    expect(await a.say('Run the tests')).toEqual({ ok: false, error: PAGE_FILE_HELD });
    expect(a.sendTyped()).toBe(false);
    expect(page.sent).toEqual([]);
    expect(page.lines).toEqual(['']);
  });

  it('a message that must go at once is told that the chat is busy', async () => {
    const page = chatGpt();
    const { a } = start(chatGptProvider);
    await attach(a);
    expect(await a.say('Run the tests', undefined, true)).toEqual({ ok: false, error: 'chat_busy' });
    expect(page.sent).toEqual([]);
  });

  it('tells a message it typed for the app from the same words typed by the user', async () => {
    const page = chatGpt();
    const { a, users, own } = start(chatGptProvider);
    const text = `${AUTOMATIC_LINES[0]}\nRun the tests.`;
    const said = a.say(text, undefined, true);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(await said).toEqual({ ok: true });
    page.type(`${AUTOMATIC_LINES[0]}\nstop`);
    page.press();
    await vi.advanceTimersByTimeAsync(1000);
    expect(users).toEqual([text, `${AUTOMATIC_LINES[0]}\nstop`]);
    expect(own).toEqual([true, false]);
  });

  it('a copied line of the app with words of the user ends the wait like any message', async () => {
    const page = chatGpt();
    const { a, told } = start(chatGptProvider);
    await attach(a);
    page.type(`${AUTOMATIC_LINES[0]}\nstop`);
    page.press();
    await vi.advanceTimersByTimeAsync(1000);
    expect(a.pageFileWaiting()).toBe(false);
    expect(told).toEqual([true, false]);
  });

  it('a message the user sends takes the file with it, and Galamay goes on', async () => {
    const page = chatGpt();
    const { a, told, users } = start(chatGptProvider);
    await attach(a);
    page.type('what does this page say');
    page.press();
    await vi.advanceTimersByTimeAsync(1000);
    expect(users).toEqual(['what does this page say']);
    expect(a.pageFileWaiting()).toBe(false);
    expect(told).toEqual([true, false]);
  });

  it('"The file is gone" lets it send again', async () => {
    const page = chatGpt();
    const { a, told } = start(chatGptProvider);
    await attach(a);
    a.pageFileGone();
    expect(told).toEqual([true, false]);
    expect(await send(a)).toEqual({ ok: true });
    expect(page.sent).toEqual([RESULTS]);
  });

  it('a message the user had sent before attaching does not end the wait', async () => {
    const page = chatGpt();
    const { a } = start(chatGptProvider);
    // The site takes the press and draws the message only later.
    const later: Array<() => void> = [];
    page.type('first');
    const button = $('button[aria-label="Send"]');
    const real = button.cloneNode(true) as HTMLElement;
    button.replaceWith(real);
    real.addEventListener('click', () => {
      later.push(() => {
        const bubble = el('div', { 'data-user-message-bubble': 'true' });
        bubble.append(el('div', { dir: 'auto' }, 'first'));
        const turn = el('div', { 'data-virtualized-turn': '' });
        turn.append(bubble);
        $('main').prepend(turn);
      });
      page.lines.splice(0, page.lines.length, '');
      $('form[data-chatgpt-composer] .ProseMirror').replaceChildren(el('p'));
    });
    real.click();
    await attach(a);
    for (const draw of later) draw();
    await vi.advanceTimersByTimeAsync(1000);
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('a file the site did not seem to take is still waited for', async () => {
    chatGpt({ takes: false });
    const { a } = start(chatGptProvider);
    expect(await attach(a)).toEqual(expect.any(String));
    expect(a.pageFileWaiting()).toBe(true);
    expect(await send(a)).toEqual({ ok: false, error: 'composer_not_empty' });
  });

  it('is refused while a message of Galamay’s sits typed in the box', async () => {
    // The press does nothing: the text stays typed.
    const page = chatGpt({ dead: true });
    const { a } = start(chatGptProvider);
    const out = a.send(RESULTS);
    await vi.advanceTimersByTimeAsync(120_000);
    expect(await out).toEqual({ ok: false, error: 'not_sent' });
    expect(page.lines.join('\n')).toBe(RESULTS);
    expect(await attach(a)).toBe(ATTACH_WORDS.waiting);
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('is refused while a reply is being written', async () => {
    load('chatgpt', 'streaming', `/c/${UUID}`);
    const { a } = start(chatGptProvider);
    expect(await attach(a)).toBe(ATTACH_WORDS.replying);
    expect(a.pageFileWaiting()).toBe(false);
  });
});

/** A user message as the page draws it; `text` null: a file and no text. */
function userRow(text: string | null): HTMLElement {
  const turn = el('div', { 'data-virtualized-turn': '' });
  const bubble = el('div', { 'data-user-message-bubble': 'true' });
  bubble.append(text === null ? el('div', {}, 'page.txt') : el('div', { dir: 'auto' }, text));
  turn.append(bubble);
  return turn;
}

const draw = (text: string | null): void => {
  $('main').append(userRow(text));
};
const rows = (): Element[] => Array.from(document.querySelectorAll('[data-virtualized-turn]'));

/** The page goes to `path` and shows `texts` there, as a site does without loading anew. */
async function open(a: ChatAdapter, path: string, texts: readonly string[]): Promise<void> {
  history.pushState(null, '', path);
  for (const r of rows()) r.remove();
  for (const t of texts) draw(t);
  a.evaluate();
  await vi.advanceTimersByTimeAsync(10_000);
}

async function after(ms = 10_000): Promise<void> {
  await vi.advanceTimersByTimeAsync(ms);
}

describe('one hold for the page, until a new message of the user is seen', () => {
  /** An existing chat with a message in it, and a page file attached. */
  async function held(path = `/c/${UUID}`, before: readonly string[] = ['earlier question']) {
    const page = chatGpt();
    history.replaceState(null, '', path);
    for (const t of before) draw(t);
    const s = start(chatGptProvider);
    await flush();
    expect(await attach(s.a)).toBeNull();
    expect(s.a.pageFileWaiting()).toBe(true);
    return { ...s, page };
  }

  it('another chat, coming back and New chat clear nothing', async () => {
    const { a, told } = await held();
    await open(a, `/c/${OTHER}`, ['old one', 'old two']);
    expect(a.pageFileWaiting()).toBe(true);
    await open(a, '/', []);
    expect(a.pageFileWaiting()).toBe(true);
    await open(a, `/c/${UUID}`, ['earlier question']);
    expect(a.pageFileWaiting()).toBe(true);
    expect(told).toEqual([true]);
  });

  it('a message with a file and no text ends it, and the panel is told', async () => {
    const { a, told } = await held();
    draw(null);
    await after();
    expect(told).toEqual([true, false]);
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('also one sent while Galamay was off', async () => {
    const { a } = await held();
    a.setActive(false);
    expect(a.pageFileWaiting()).toBe(true);
    draw('sent while off');
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('old messages of a chat opened while Galamay was off never end it', async () => {
    const { a } = await held();
    a.setActive(false);
    history.pushState(null, '', `/c/${OTHER}`);
    for (const r of rows()) r.remove();
    draw('old one');
    draw('earlier question');
    draw('old two');
    for (let i = 0; i < 20; i++) {
      expect(a.pageFileWaiting()).toBe(true);
      await after(1000);
    }
    a.setActive(true);
    await after();
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('a new message in a chat opened later ends it, once that chat has settled', async () => {
    const { a } = await held();
    await open(a, `/c/${OTHER}`, ['old one']);
    draw('a new one');
    await after();
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('several messages at once where none were known are a chat being opened, not a send', async () => {
    chatGpt();
    const { a } = start(chatGptProvider);
    await attach(a);
    // The list is drawn before the address changes.
    draw('old one');
    draw('old two');
    expect(a.pageFileWaiting()).toBe(true);
    history.pushState(null, '', `/c/${OTHER}`);
    a.evaluate();
    await after();
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('the first message after New chat ends it', async () => {
    const { a } = await held();
    await open(a, '/', []);
    draw(null);
    await after();
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('Galamay’s own results drawn after the attaching do not end it', async () => {
    const { a } = await held();
    draw(RESULTS);
    await after();
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('history loaded above and rows drawn again do not end it', async () => {
    const { a } = await held(`/c/${UUID}`, ['first', 'second']);
    $('main').prepend(userRow('much earlier'));
    await after();
    for (const r of rows()) r.replaceWith(r.cloneNode(true));
    await after();
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('when the last message known is gone from the page, it cannot tell and stays', async () => {
    const { a } = await held(`/c/${UUID}`, ['first', 'second']);
    rows().at(-1)?.remove();
    draw('something else');
    await after();
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('attached while scrolled away from the newest message, rows that come into view do not end it', async () => {
    const main = (): HTMLElement => $('main');
    const page = chatGpt();
    history.replaceState(null, '', `/c/${UUID}`);
    draw('an old one');
    main().style.overflowY = 'auto';
    for (const [name, value] of [['scrollHeight', 5000], ['clientHeight', 500], ['scrollTop', 100]] as const) {
      Object.defineProperty(main(), name, { value, configurable: true });
    }
    const { a } = start(chatGptProvider);
    await flush();
    await attach(a);
    draw('the newest one, sent before');
    await after();
    expect(a.pageFileWaiting()).toBe(true);
    expect(page.sent).toEqual([]);
  });

  it('a new chat that gets its address after a send with only a file keeps the list', async () => {
    chatGpt();
    const { a } = start(chatGptProvider);
    await attach(a);
    $('form[data-chatgpt-composer] .ProseMirror').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    history.pushState(null, '', `/c/${UUID}`);
    a.evaluate();
    draw(null);
    await after();
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('a chat opened from the new chat page, with nothing sent, does not end it', async () => {
    chatGpt();
    const { a } = start(chatGptProvider);
    await attach(a);
    await open(a, `/c/${OTHER}`, ['the one old message']);
    expect(a.pageFileWaiting()).toBe(true);
  });
});

describe('an attach that failed', () => {
  const verified: ProviderSpec = { ...claudeAiProvider, attach: { via: ['paste'], added: '[data-testid="file-thumbnail"]', verified: true, waitMs: 1000 } };

  it('holds nothing when nothing can have been added: a site that takes no files', async () => {
    chatGpt();
    const { a } = start({ ...chatGptProvider, attach: 'none' });
    expect(await attach(a)).toEqual(expect.any(String));
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('holds nothing when the site is known to show its files and shows none', async () => {
    load('claudeai', 'idle', '/new');
    proseMirror($('div[data-testid="chat-input"]'), () => undefined);
    const { a } = start(verified);
    expect(await attach(a)).toEqual(expect.any(String));
    expect(a.pageFileWaiting()).toBe(false);
  });

  it('holds when the mark is only assumed, as on claude.ai today', async () => {
    load('claudeai', 'idle', '/new');
    proseMirror($('div[data-testid="chat-input"]'), () => undefined);
    const { a } = start(claudeAiProvider);
    expect(await attach(a)).toEqual(expect.any(String));
    expect(a.pageFileWaiting()).toBe(true);
  });

  it('leaves an earlier hold in place', async () => {
    chatGpt();
    const { a } = start(chatGptProvider);
    await attach(a);
    Object.defineProperty(a, 'spec', { value: { ...chatGptProvider, attach: 'none' }, configurable: true });
    await attach(a);
    expect(a.pageFileWaiting()).toBe(true);
  });
});

describe('a site that shows the file (claude.ai)', () => {
  function claude(): { lines: string[]; sent: string[]; thumbnails: () => number; press: () => void; type: (text: string) => void } {
    load('claudeai', 'idle', '/new');
    const editor = $('div[data-testid="chat-input"]');
    const sent: string[] = [];
    const ed = proseMirror(editor, () => undefined);
    editor.addEventListener('paste', (e) => {
      const data = (e as unknown as { clipboardData: { files?: File[] } }).clipboardData;
      if (!data.files?.length) return;
      e.preventDefault();
      const thumb = el('div', { 'data-testid': 'file-thumbnail' }, 'page.txt');
      const remove = el('button', { type: 'button', 'aria-label': 'Remove page.txt' });
      remove.addEventListener('click', () => thumb.remove());
      thumb.append(remove);
      editor.parentElement?.prepend(thumb);
    });
    let button = document.querySelector<HTMLElement>('button[data-testid="chat-input-send"]');
    if (button === null) {
      button = el('button', { type: 'button', 'data-testid': 'chat-input-send' });
      editor.parentElement?.append(button);
    }
    button.removeAttribute('disabled');
    button.addEventListener('click', () => {
      sent.push(ed.lines.join('\n'));
    });
    return {
      lines: ed.lines,
      sent,
      thumbnails: () => document.querySelectorAll('[data-testid="file-thumbnail"]').length,
      press: () => button.click(),
      // eslint-disable-next-line @typescript-eslint/no-deprecated
      type: (text) => void document.execCommand('insertText', false, text),
    };
  }

  it('waits after attaching, also once the file is taken out, until the user says so', async () => {
    const page = claude();
    const { a } = start(claudeAiProvider);
    expect(await attach(a)).toBeNull();
    expect(page.thumbnails()).toBe(1);
    expect(await send(a)).toEqual({ ok: false, error: 'composer_not_empty' });
    $('button[aria-label="Remove page.txt"]').click();
    expect(await send(a)).toEqual({ ok: false, error: 'composer_not_empty' });
    expect(a.isFree()).toBe(false);
    a.pageFileGone();
    expect(a.isFree()).toBe(true);
  });

  it('the instruction block goes in front of the user’s message and the file stays', async () => {
    const page = claude();
    const { a } = start(claudeAiProvider);
    await attach(a);
    a.holdInstructions('[galamay instructions]\nrules\n[/galamay instructions]');
    page.type('summarise it');
    page.press();
    await vi.advanceTimersByTimeAsync(5000);
    expect(page.thumbnails()).toBe(1);
    expect(page.lines.join('\n')).toContain('rules');
    expect(page.lines.join('\n')).toContain('summarise it');
    // It is the user's own send, so it is not held back.
    expect(page.sent).toHaveLength(1);
  });
});

describe('why nothing is sent, seen without the side panel', () => {
  it('a message from the app is answered with the reason, which the app shows as it is', () => {
    expect(PAGE_FILE_HELD.length).toBeLessThanOrEqual(120);
    expect(PAGE_FILE_HELD).toContain('The file is gone');
    expect(notTyped(PAGE_FILE_HELD)).toBe(true);
  });
});

describe('attaching while Galamay still has a message to type', () => {
  it('is refused while one is held for a free chat or waits to be typed again', () => {
    expect(attachRefusal(0, false)).toBeNull();
    expect(attachRefusal(1, false)).toBe(ATTACH_WORDS.waiting);
    expect(attachRefusal(0, true)).toBe(ATTACH_WORDS.waiting);
  });
});

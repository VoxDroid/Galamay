// @vitest-environment jsdom
/**
 * T3 Chat, against sanitized copies of the pages recorded on 2026-12-09
 * (test/fixtures/providers/t3chat). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { t3ChatProvider as spec } from '../../src/providers/t3chat.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, UNTAGGED, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const box = (): HTMLTextAreaElement => $('textarea#chat-input') as HTMLTextAreaElement;
const actions = (): HTMLElement => $('#chat-input-form [aria-label="Message actions"] > div');

/** Elements from markup, through the parser (the page's own HTML is never written here). */
function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}

function submitButton(label: string): void {
  actions().replaceChildren(...frag(`<button type="submit" aria-label="${label}"${label === 'Send message' ? '' : ' disabled=""'}></button>`));
}

/** The page as it behaves live: the submit button follows the composer; Enter or Send adds the row and the id comes into the address. */
function livePage(): { sent: string[] } {
  const sent: string[] = [];
  const sync = (): void => {
    submitButton(box().value.trim() === '' ? 'Message requires text' : 'Send message');
  };
  box().addEventListener('input', sync);
  const submit = (e?: Event): void => {
    e?.preventDefault();
    if (document.querySelector('button[aria-label="Send message"]') === null) return;
    const text = box().value;
    sent.push(text);
    const log = $('#chat-scroll-container > div[role="log"]');
    if (sent.length === 1) log.replaceChildren(...frag('<h1 class="sr-only">Chat messages</h1>'));
    const row = document.createElement('div');
    const id = `bbbbbbbb-0000-4000-8000-00000000000${String(sent.length)}`;
    row.setAttribute('data-message-id', id);
    row.replaceChildren(...frag('<div role="article" aria-label="Your message"><h2 class="sr-only">Your message</h2><form><div class="prose"><p></p></div></form></div>'));
    const p = row.querySelector('p');
    text.split('\n').forEach((line, i) => {
      if (i > 0) p?.append(document.createElement('br'));
      p?.append(line);
    });
    log.append(row);
    box().value = '';
    actions().replaceChildren(...frag('<button type="button" aria-label="Cancel message"></button>'));
    history.pushState(null, '', `/chat/${UUID}`);
  };
  $('#chat-input-form').addEventListener('submit', submit);
  actions().addEventListener('click', (e) => {
    if (e.target instanceof Element && e.target.closest('button[type="submit"]')) submit(e);
  });
  box().addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) submit(e);
  });
  return { sent };
}

describe('T3 Chat', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://t3.chat']);
    expect(spec.matches).toEqual(['https://t3.chat/*']);
  });

  it.each([
    ['/', null, true],
    [`/chat/${UUID}`, UUID, true],
    ['/chat/not-an-id', null, true],
    ['/settings/customization', null, false],
    [`/share/${UUID}`, null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('t3chat', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new chat is ready, its welcome block is no message; Cancel is busy; finished is ready', () => {
    load('t3chat', 'idle', '/');
    const idle = start(spec);
    expect(idle.a.state()).toBe('ready');
    expect(idle.a.problems()).toEqual([]);
    expect(document.querySelectorAll(`${spec.userMessage}, ${spec.assistantMessage}`)).toHaveLength(0);
    stop();
    load('t3chat', 'streaming', `/chat/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('t3chat', 'finished-galamay', `/chat/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('finds the message list and the rows when the log sits one level deeper (seen 2026-12-15)', () => {
    load('t3chat', 'finished-galamay', `/chat/${UUID}`);
    const log = $('#chat-scroll-container > div[role="log"]');
    const wrap = document.createElement('div');
    log.replaceWith(wrap);
    wrap.append(log);
    expect(document.querySelectorAll(spec.messageList)).toHaveLength(1);
    expect(document.querySelectorAll(spec.messageList)[0]).toBe(log);
    const a = start(spec).a;
    expect(a.probe().checks.find((c) => c.name === 'assistant_message')?.found).toBe(1);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the galamay block exactly, without the empty last line Shiki draws; hidden headings, label and buttons are not read', () => {
    load('t3chat', 'finished-galamay', `/chat/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check and an untagged block (label "text") exactly', () => {
    load('t3chat', 'finished-plain', `/chat/${UUID}`);
    expect(replies(spec)).toEqual([
      `Here is the first short paragraph.\n\nHere is the second one.\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\nThat is all.`,
      UNTAGGED,
    ]);
  });

  it('user and reply rows are told apart by their article; the user text keeps the line breaks drawn as br', async () => {
    load('t3chat', 'idle', '/');
    const page = livePage();
    const users: string[] = [];
    const a = new ChatAdapter(spec, window, { onUserMessage: (t) => users.push(t) }, { isTrusted: () => true });
    a.start();
    box().value = 'one\ntwo';
    box().dispatchEvent(new Event('input', { bubbles: true }));
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(50);
    expect(page.sent).toEqual(['one\ntwo']);
    expect(users).toEqual(['one\ntwo']);
    a.dispose();
  });

  it('a reply ends once Cancel is gone and the text was quiet for 0.3 s', async () => {
    load('t3chat', 'streaming', `/chat/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const article = document.querySelector('[role="article"][aria-label="Assistant message"]');
    if (!article) throw new Error('fixture has no reply');
    article.replaceChildren(...frag('<p>Here is the whole answer.</p>'));
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    expect(done).toEqual([]);
    submitButton('Message requires text');
    await flush();
    await vi.advanceTimersByTimeAsync(299);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay sets the textarea value and clicks Send; it never pastes', async () => {
    load('t3chat', 'idle', '/');
    const page = livePage();
    let pasted = false;
    document.addEventListener(
      'paste',
      () => {
        pasted = true;
      },
      true,
    );
    const { a, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\nlast`;
    const res = a.send(text);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(page.sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect(pasted).toBe(false);
  });

  it("the user's own message gets the instruction block in front, as text, and counts as delivered", async () => {
    load('t3chat', 'idle', '/');
    const page = livePage();
    const users: Array<[string, number]> = [];
    const a = new ChatAdapter(spec, window, { onUserMessage: (t, turn) => users.push([t, turn]) }, { isTrusted: () => true });
    a.start();
    const block = ['[galamay instructions]', 'Use tools.', '[/galamay instructions]'].join('\n');
    a.holdInstructions(block);
    box().value = 'List my downloads';
    box().dispatchEvent(new Event('input', { bubbles: true }));
    box().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(50);
    expect(page.sent).toEqual([`${block}\n\nList my downloads`]);
    expect(users).toEqual([['List my downloads', 1]]);
    expect(a.chatId()).toBe(UUID);
    expect(a.gate.pending(UUID)).toBeNull();
    a.dispose();
  });
});

// @vitest-environment jsdom
/**
 * OpenRouter's chat, against sanitized copies of the pages recorded on
 * 2026-12-09 (test/fixtures/providers/openrouter). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { openRouterProvider as spec } from '../../src/providers/openrouter.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, NUMBERS, UNTAGGED, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

/** A room id in the recorded form, made up. */
const ROOM = 'orc-1765000000-AbCdEfGhIjKlMnOpQrSt';
const box = (): HTMLTextAreaElement => $('textarea[data-testid="composer-input"]') as HTMLTextAreaElement;
const button = (): HTMLButtonElement => $('button[data-testid="send-button"]') as HTMLButtonElement;

/** Elements from markup, through the parser (the page's own HTML is never written here). */
function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}

/** The page as it behaves live: the button follows the composer; Send or Enter adds the turn, and the room comes into the address. */
function livePage(): { sent: string[] } {
  const sent: string[] = [];
  const sync = (): void => {
    button().disabled = box().value.trim() === '';
  };
  box().addEventListener('input', sync);
  // A long paste becomes a file, as recorded.
  box().addEventListener('paste', (e) => {
    if ((e.clipboardData?.getData('text/plain') ?? '').length > 4000) e.preventDefault();
  });
  const submit = (): void => {
    if (button().disabled || button().getAttribute('aria-label') !== 'Send message') return;
    const text = box().value;
    sent.push(text);
    let list = document.querySelector('[data-testid="message-list-content"]');
    if (list === null) {
      const outer = document.createElement('div');
      outer.setAttribute('data-testid', 'playground-message-list');
      outer.replaceChildren(...frag('<div data-testid="message-list-scroll"><div data-testid="message-list-content"></div></div>'));
      $('[data-testid="playground-chat-pane"]').prepend(outer);
      list = outer.querySelector('[data-testid="message-list-content"]');
    }
    const turn = document.createElement('div');
    turn.setAttribute('data-testid', 'user-message');
    turn.replaceChildren(...frag('<div data-message-bubble="user"><div data-message-collapse-region="true"><p></p></div></div>'));
    const p = turn.querySelector('p');
    text.split('\n').forEach((line, i) => {
      if (i > 0) p?.append(document.createElement('br'), '\n');
      p?.append(line);
    });
    list?.append(turn);
    box().value = '';
    button().setAttribute('aria-label', 'Stop');
    button().disabled = false;
    history.pushState(null, '', `/chat?room=${ROOM}`);
  };
  button().addEventListener('click', submit);
  box().addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) submit();
  });
  return { sent };
}

describe('OpenRouter', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://openrouter.ai']);
    expect(spec.matches).toEqual(['https://openrouter.ai/*']);
  });

  it.each([
    ['/chat', null, true],
    [`/chat?room=${ROOM}`, ROOM, true],
    [`/chat?view=list&room=${ROOM}`, ROOM, true],
    [`/chat?room=${ROOM}#end`, ROOM, true],
    ['/chat?room=not-a-room', null, true],
    ['/models', null, false],
    [`/settings?room=${ROOM}`, null, false],
    ['/', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('openrouter', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new room is ready without a list; "Stop" is busy; finished is ready', () => {
    load('openrouter', 'idle', '/chat');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('openrouter', 'streaming', `/chat?room=${ROOM}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('openrouter', 'finished-galamay', `/chat?room=${ROOM}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the galamay block exactly, without the line break the page puts at its end; the model name and cost line are not read', () => {
    load('openrouter', 'finished-galamay', `/chat?room=${ROOM}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check, 120 lines drawn as br, and an untagged block without a header exactly', () => {
    load('openrouter', 'finished-plain', `/chat?room=${ROOM}`);
    expect(replies(spec)).toEqual([
      `Here is the first short paragraph.\n\nHere is the second one.\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\nThat is all.`,
      NUMBERS,
      UNTAGGED,
    ]);
  });

  it('user text keeps its line breaks once each', () => {
    load('openrouter', 'finished-plain', `/chat?room=${ROOM}`);
    const users: string[] = [];
    const a = new ChatAdapter(spec, window, { onUserMessage: (t) => users.push(t) }, { isTrusted: () => true });
    a.start();
    const last = document.querySelectorAll(spec.userMessage)[2];
    expect(last?.querySelector('[data-message-collapse-region="true"]')?.textContent.trim()).toBe(
      'Repeat these three lines back to me exactly, inside a code block:\nalpha\n[galamay results]\nomega',
    );
    a.dispose();
  });

  it('a reply ends once the cost line is there and the button reads Send, after 1500 ms of quiet', async () => {
    load('openrouter', 'streaming', `/chat?room=${ROOM}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const item = document.querySelectorAll(spec.assistantMessage)[0];
    const bubble = item?.querySelector('[data-message-bubble="assistant"] > div');
    if (!item || !bubble) throw new Error('fixture has no reply');
    bubble.replaceChildren(...frag('<p>Here is the whole</p>'));
    button().setAttribute('aria-label', 'Send message');
    button().disabled = true;
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    // Stop is gone, but without the cost line the reply is not over.
    expect(done).toEqual([]);
    const cost = document.createElement('div');
    cost.setAttribute('data-testid', 'generation-cost-line');
    cost.textContent = '$0';
    item.append(cost);
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    // The page still types out the end.
    bubble.replaceChildren(...frag('<p>Here is the whole answer.</p>'));
    await flush();
    await vi.advanceTimersByTimeAsync(1499);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay sets the textarea value and clicks Send; it never pastes', async () => {
    load('openrouter', 'idle', '/chat');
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
    load('openrouter', 'idle', '/chat');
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
    // The room came into the address with the first message: the block counts for it.
    expect(a.chatId()).toBe(ROOM);
    expect(a.gate.pending(ROOM)).toBeNull();
    a.dispose();
  });
});

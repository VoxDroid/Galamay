// @vitest-environment jsdom
/**
 * DeepSeek, against sanitized copies of the pages recorded on 2026-12-09
 * (test/fixtures/providers/deepseek). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { deepSeekProvider as spec } from '../../src/providers/deepseek.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, NUMBERS, UNTAGGED, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const ROUND = 'div[role="button"].ds-button--circle';

/** Elements from markup, through the parser (the page's own HTML is never written here). */
function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const box = (): HTMLTextAreaElement => $('textarea[name="search"]') as HTMLTextAreaElement;

/** The page as it behaves live: the round control follows the composer, and Send or Enter adds the turn. */
function livePage(): { sent: string[] } {
  const sent: string[] = [];
  const round = $(ROUND);
  const sync = (): void => {
    round.classList.toggle('ds-button--disabled', box().value.trim() === '');
  };
  box().addEventListener('input', sync);
  const submit = (): void => {
    if (round.classList.contains('ds-button--disabled')) return;
    const text = box().value;
    sent.push(text);
    let list = document.querySelector('.ds-virtual-list-visible-items');
    if (list === null) {
      const outer = document.createElement('div');
      outer.className = 'ds-virtual-list ds-virtual-list--printable';
      outer.replaceChildren(...frag('<div class="ds-virtual-list-items"><div class="ds-virtual-list-visible-items"></div></div>'));
      document.body.prepend(outer);
      list = outer.querySelector('.ds-virtual-list-visible-items');
    }
    const n = String(sent.length * 2);
    const item = document.createElement('div');
    item.setAttribute('data-virtual-list-item-key', `-${n}`);
    item.replaceChildren(...frag('<div class="ds-message"><div><div class="ds-collapsible-text"><div><span></span></div></div></div></div>'));
    const span = item.querySelector('span');
    if (span) span.textContent = text;
    list?.append(item);
    box().value = '';
    // Waiting for the first words: disabled, with the spinner.
    round.replaceChildren(...frag('<div class="ds-loading"><svg viewBox="0 0 36 36"></svg></div>'));
    round.classList.add('ds-button--disabled');
  };
  round.addEventListener('click', submit);
  box().addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey) submit();
  });
  return { sent };
}

describe('DeepSeek', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://chat.deepseek.com']);
    expect(spec.matches).toEqual(['https://chat.deepseek.com/*']);
  });

  it.each([
    ['/', null, true],
    [`/a/chat/s/${UUID}`, UUID, true],
    ['/a/chat/s/not-a-uuid', null, true],
    // Pages that were not visited.
    ['/sign_in', null, false],
    ['/a/settings', null, false],
    // Read nothing there, whatever the address names.
    [`/a/chat/s/${UUID}/share`, UUID, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('deepseek', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new chat is ready without a list; while a reply is written it is busy; finished is ready', () => {
    load('deepseek', 'idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('deepseek', 'streaming', `/a/chat/s/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('deepseek', 'finished-galamay', `/a/chat/s/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('the round control is stop only with an empty composer, or while it shows the spinner', () => {
    load('deepseek', 'idle', '/');
    const { a } = start(spec);
    const round = $(ROUND);
    // Text in the composer: the control is enabled, and it is Send.
    box().value = 'hello';
    round.classList.remove('ds-button--disabled');
    expect(a.state()).toBe('ready');
    // Sent, waiting for the first words: disabled, with the spinner.
    box().value = '';
    round.classList.add('ds-button--disabled');
    round.replaceChildren(...frag('<div class="ds-loading"><svg></svg></div>'));
    expect(a.state()).toBe('busy');
    // Writing: enabled with an empty composer.
    round.classList.remove('ds-button--disabled');
    round.replaceChildren(...frag('<svg></svg>'));
    expect(a.state()).toBe('busy');
    // Done: disabled, no spinner.
    round.classList.add('ds-button--disabled');
    expect(a.state()).toBe('ready');
  });

  it('reads the galamay block exactly; the banner text is the tag; Copy and Download are left out', () => {
    load('deepseek', 'finished-galamay', `/a/chat/s/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check, 120 lines kept as br, an untagged block (banner "text") and lists exactly', () => {
    load('deepseek', 'finished-plain', `/a/chat/s/${UUID}`);
    const r = replies(spec);
    expect(r.slice(0, 3)).toEqual([`\`\`\`json\n${ESCAPES}\n\`\`\``, NUMBERS, UNTAGGED]);
    expect(r[3]).toBe('- Apple\n- Banana\n\n1. Red\n2. Blue\n\nYou can list the current directory contents with `ls`.');
  });

  it('the outline on the right is never read: only items of the main list are messages', () => {
    load('deepseek', 'finished-plain', `/a/chat/s/${UUID}`);
    // Five user messages are in the outline, four in the list (the first left the virtualised list).
    expect(document.querySelectorAll('.outline > div')).toHaveLength(5);
    expect(document.querySelectorAll(spec.userMessage)).toHaveLength(4);
    expect(document.querySelectorAll(spec.assistantMessage)).toHaveLength(4);
    expect(document.querySelectorAll(spec.userMessage)[2]?.querySelector(spec.userText?.selector ?? '')?.textContent).toBe(
      'Repeat these three lines back to me exactly, inside a code block:\nalpha\n[galamay results]\nomega',
    );
  });

  it('a reply ends once its action bar is there and the control is back to Send, after 1200 ms of quiet', async () => {
    load('deepseek', 'streaming', `/a/chat/s/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const item = document.querySelectorAll(spec.assistantMessage)[0];
    const md = item?.querySelector('.ds-markdown');
    if (!item || !md) throw new Error('fixture has no reply');
    // The user types into the composer while the reply is written: the control reads as Send,
    // but without the action bar the reply is not over.
    box().value = 'next question';
    md.replaceChildren(...frag('<p class="ds-markdown-paragraph"><span>Here is the whole answer.</span></p>'));
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    expect(done).toEqual([]);
    // The page: the key turns positive, the action bar comes, the control goes back to disabled Send.
    item.setAttribute('data-virtual-list-item-key', '2');
    const bar = document.createElement('div');
    bar.replaceChildren(...frag('<div aria-label="Read aloud" role="button"></div>'));
    item.append(bar);
    $(ROUND).classList.add('ds-button--disabled');
    await flush();
    await vi.advanceTimersByTimeAsync(1199);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay sets the textarea value and clicks Send; it never pastes', async () => {
    load('deepseek', 'idle', '/');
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
    load('deepseek', 'idle', '/');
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
    expect(a.gate.pending(null)).toBeNull();
    a.dispose();
  });

  it('a text longer than the site takes is refused before anything is typed', async () => {
    load('deepseek', 'idle', '/');
    const page = livePage();
    const { a } = start(spec);
    const res = await a.send(`[galamay results]\n${'x'.repeat(40_000)}`);
    expect(res).toEqual({ ok: false, error: 'The message is 40018 characters long; DeepSeek takes at most 40000 in one message. Nothing was typed.' });
    expect(box().value).toBe('');
    expect(page.sent).toEqual([]);
  });

  it("the page's web search is a note while on, whatever its label; Galamay never clicks it", () => {
    load('deepseek', 'idle', '/');
    const { a } = start(spec);
    const toggle = $('div.ds-toggle-button--selected');
    let clicks = 0;
    toggle.addEventListener('click', () => clicks++);
    expect(a.notes()).toEqual(['web_search']);
    // The state is still ready: a note is not a problem.
    expect(a.state()).toBe('ready');
    toggle.lastChild?.replaceWith('Smart Search');
    expect(a.notes()).toEqual(['web_search']);
    toggle.setAttribute('aria-pressed', 'false');
    expect(a.notes()).toEqual([]);
    // DeepThink on alone is no web search.
    const think = document.querySelectorAll('div.ds-toggle-button')[0];
    think?.setAttribute('aria-pressed', 'true');
    expect(a.notes()).toEqual([]);
    expect(clicks).toBe(0);
    stop();
    load('deepseek', 'finished-galamay', `/a/chat/s/${UUID}`);
    expect(start(spec).a.notes()).toEqual([]);
  });

  it('a change of the switch alone is reported to the background', async () => {
    load('deepseek', 'finished-galamay', `/a/chat/s/${UUID}`);
    const states: string[] = [];
    const a = new ChatAdapter(spec, window, { onState: () => states.push(a.notes().join(',')) });
    a.start();
    await flush();
    states.length = 0;
    document.querySelectorAll('div.ds-toggle-button')[1]?.setAttribute('aria-pressed', 'true');
    await flush();
    await vi.advanceTimersByTimeAsync(50);
    expect(states).toContain('web_search');
    a.dispose();
  });
});

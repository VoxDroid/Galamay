// @vitest-environment jsdom
/**
 * The notices four sites put up when they refuse or hold the chat, seen live
 * on 2026-12-15 and told by the adapter as a state (made-up words around the
 * recorded structure; the notices are in English only, unconfirmed in other
 * languages). Each case drives the real adapter with the real spec of the
 * site, on a copy of a recorded page whose message list is replaced.
 *
 * - DeepSeek and OpenRouter: `message_cap`, from the words of a notice that
 *   sits in a row (`messageCapText` with `inRow`). The words inside the text of
 *   a message do not count, nor a notice in an older row.
 * - Kimi: `needs_user`, while the site's own dialog is shown; never pressed.
 * - T3 Chat: `captcha`, while one of the page's many frames is shown, also
 *   when only the `aria-hidden` attribute of a frame's ancestor changes.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { deepSeekProvider } from '../../src/providers/deepseek.ts';
import { kimiProvider } from '../../src/providers/kimi.ts';
import { openRouterProvider } from '../../src/providers/openrouter.ts';
import { t3ChatProvider } from '../../src/providers/t3chat.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import type { AdapterState } from '../../src/shared/protocol.ts';
import { $, UUID, flush, load } from './provider-fixtures.ts';

let adapter: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

/** The adapter on the page as it is now; `states` is every state it told, in order. */
function open(spec: ProviderSpec): { a: ChatAdapter; states: AdapterState[] } {
  const states: AdapterState[] = [];
  const a = new ChatAdapter(spec, window, { onState: (s) => states.push(s) });
  adapter = a;
  a.start();
  return { a, states };
}

const NOTICE = 'Messages too frequent. Try again later.';

// ---- DeepSeek ----------------------------------------------------------------

const DS_LIST = '.ds-virtual-list-visible-items';

/** A user row; `notice` is written under its bubble, in the row, as the site does for a refused message. */
function dsUser(key: string, text: string, notice?: string): HTMLElement {
  const bubble = h('div', { class: 'ds-message' }, [h('div', {}, [h('div', { class: 'ds-collapsible-text' }, [h('div', {}, [h('span', {}, [text])])])])]);
  return h('div', { 'data-virtual-list-item-key': key }, notice === undefined ? [bubble] : [bubble, h('div', {}, [h('span', {}, [notice])])]);
}

/** A finished reply row: its text, then the action bar with the finished marker. */
function dsReply(key: string, text: string): HTMLElement {
  return h('div', { 'data-virtual-list-item-key': key }, [
    h('div', { class: 'ds-message' }, [h('div', { class: 'ds-markdown' }, [h('p', {}, [h('span', {}, [text])])])]),
    h('div', { class: 'ds-flex' }, [h('div', { 'aria-label': 'Read aloud', role: 'button' })]),
  ]);
}

function dsPage(...rows: HTMLElement[]): void {
  load('deepseek', 'finished-plain', `/a/chat/s/${UUID}`);
  $(DS_LIST).replaceChildren(...rows);
}

describe('DeepSeek: "Messages too frequent" under the refused message', () => {
  it('the page without a notice is ready', () => {
    dsPage(dsUser('-2', 'First question'), dsReply('2', 'First answer'), dsUser('-4', 'Second question'));
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('a notice under the last user message is message_cap, told through the state hook', () => {
    dsPage(dsUser('-2', 'First question'), dsReply('2', 'First answer'), dsUser('-4', 'Second question', NOTICE));
    const { a, states } = open(deepSeekProvider);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('message_cap');
    expect(states).toEqual(['message_cap']);
  });

  it('is read in any letter case, and with words after it', () => {
    dsPage(dsUser('-2', 'Question', 'MESSAGES TOO FREQUENT, wait a minute'));
    expect(open(deepSeekProvider).a.state()).toBe('message_cap');
  });

  it('a notice in the last row counts when that row is a reply row, outside the reply text', () => {
    const reply = dsReply('4', 'Partial answer');
    reply.querySelector('.ds-markdown')?.after(h('div', {}, [h('span', {}, [NOTICE])]));
    dsPage(dsUser('-2', 'Question'), reply);
    expect(open(deepSeekProvider).a.state()).toBe('message_cap');
  });

  it('a notice after the last row, outside any row, counts', () => {
    dsPage(dsUser('-2', 'Question'), dsReply('2', 'Answer'));
    $(DS_LIST).append(h('div', {}, [h('span', {}, [NOTICE])]));
    expect(open(deepSeekProvider).a.state()).toBe('message_cap');
  });

  it("the same words in the user's own message are not a notice", () => {
    dsPage(dsUser('-2', 'First question'), dsReply('2', 'First answer'), dsUser('-4', NOTICE));
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it("the same words in a reply's text are not a notice", () => {
    dsPage(dsUser('-2', 'What does the site say?'), dsReply('2', NOTICE));
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('a notice in an older row, with a message after it, does not hold the state', () => {
    dsPage(dsUser('-2', 'First question', NOTICE), dsUser('-4', 'Second question'));
    const { a } = open(deepSeekProvider);
    expect(a.state()).toBe('ready');
    // And an older notice with a reply after it.
    dsPage(dsUser('-2', 'First question', NOTICE), dsReply('2', 'An answer after all'));
    adapter?.dispose();
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('the notice holds the state again when the later rows leave the page and it is the last one', () => {
    dsPage(dsUser('-2', 'First question', NOTICE), dsUser('-4', 'Second question'));
    const { a } = open(deepSeekProvider);
    expect(a.state()).toBe('ready');
    // The list takes the newer row out of the page, as it does for rows scrolled away.
    $(DS_LIST).lastElementChild?.remove();
    expect(a.state()).toBe('message_cap');
  });

  it('a hidden notice is not one', () => {
    dsPage(dsUser('-2', 'Question', NOTICE));
    $(`${DS_LIST} > div > div:last-child > span`).hidden = true;
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('a notice inside a hidden part of the page is not one', () => {
    dsPage(dsUser('-2', 'Question', NOTICE));
    $(`${DS_LIST} > div > div:last-child`).setAttribute('aria-hidden', 'true');
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('a long element that starts with the words is not a notice', () => {
    dsPage(dsUser('-2', 'Question', `${NOTICE} ${'More words. '.repeat(40)}`));
    expect(open(deepSeekProvider).a.state()).toBe('ready');
  });

  it('without `inRow` the whole row of a message is left out, so the same notice is not told: the option is what makes it work', () => {
    const plain: ProviderSpec = { ...deepSeekProvider, states: { messageCapText: { selector: 'span', pattern: '^messages too frequent' } } };
    dsPage(dsUser('-2', 'Question', NOTICE));
    expect(open(plain).a.state()).toBe('ready');
  });
});

// ---- OpenRouter --------------------------------------------------------------

const OR_LIST = '[data-testid="message-list-content"]';
const ROOM = 'orc-1765000000-AbCdEfGhIjKlMnOpQrSt';
const RATE = 'Rate limit exceeded. Please try again shortly.';

/** A user row; `inside` is put in the text of the message. */
function orUser(text: string, inside?: string): HTMLElement {
  const words = h('div', {}, [h('p', {}, inside === undefined ? [text] : [text, ' ', h('span', {}, [inside])])]);
  const region = h('div', { 'data-message-collapse-region': 'true' }, [words]);
  const bubble = h('div', { 'data-message-bubble': 'user' }, [h('div', {}, [region])]);
  return h('div', { 'data-testid': 'user-message' }, [h('div', {}, [h('div', { 'data-dd-privacy': 'hidden' }, [bubble])])]);
}

/** A finished reply row: the model name, the bubble with its words, the cost line. `inside` is put in the words. */
function orReply(text: string, inside?: string): HTMLElement {
  const words = h('p', {}, inside === undefined ? [text] : [text, ' ', h('span', {}, [inside])]);
  const bubble = h('div', { 'data-message-bubble': 'assistant' }, [h('div', {}, [words])]);
  return h('div', { 'data-testid': 'assistant-message' }, [
    h('div', {}, ['A free model']),
    h('div', { 'data-dd-privacy': 'hidden' }, [bubble]),
    h('div', { 'data-testid': 'generation-cost-line' }, ['$0']),
  ]);
}

/** The refused reply: the notice is in the row, outside the bubble (there is none), and the reply never finishes. */
function orRefused(notice: string): HTMLElement {
  return h('div', { 'data-testid': 'assistant-message' }, [h('div', {}, ['A free model']), h('div', { 'data-dd-privacy': 'hidden' }, [h('div', {}, [h('span', {}, [notice])])])]);
}

function orPage(...rows: HTMLElement[]): void {
  load('openrouter', 'finished-plain', `/chat?room=${ROOM}`);
  $(OR_LIST).replaceChildren(...rows);
}

describe('OpenRouter: "Rate limit exceeded" in the reply row', () => {
  it('the page without a notice is ready', () => {
    orPage(orUser('First question'), orReply('First answer'), orUser('Second question'));
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it('a notice in the last reply row, outside the bubble, is message_cap, told through the state hook', () => {
    orPage(orUser('First question'), orReply('First answer'), orUser('Second question'), orRefused(RATE));
    const { a, states } = open(openRouterProvider);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('message_cap');
    expect(states).toEqual(['message_cap']);
  });

  it('is read in any letter case', () => {
    orPage(orUser('Question'), orRefused('RATE LIMIT EXCEEDED'));
    expect(open(openRouterProvider).a.state()).toBe('message_cap');
  });

  it("the same words in the user's own message are not a notice", () => {
    orPage(orUser('First question'), orReply('First answer'), orUser('The site said', RATE));
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it("the same words in a reply's text are not a notice", () => {
    orPage(orUser('What does the site say?'), orReply('It says', RATE));
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it('a notice in an older row, with a message after it, does not hold the state', () => {
    orPage(orUser('First question'), orRefused(RATE), orUser('Second question'), orReply('An answer'));
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it('a notice in an older row followed only by a user message does not hold the state either', () => {
    orPage(orUser('First question'), orRefused(RATE), orUser('Second question'));
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it('a hidden notice is not one', () => {
    orPage(orUser('Question'), orRefused(RATE));
    $('[data-testid="assistant-message"] span').hidden = true;
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });

  it('a notice inside a hidden part of the page is not one', () => {
    orPage(orUser('Question'), orRefused(RATE));
    $('[data-testid="assistant-message"] [data-dd-privacy="hidden"]').setAttribute('aria-hidden', 'true');
    expect(open(openRouterProvider).a.state()).toBe('ready');
  });
});

// ---- Kimi --------------------------------------------------------------------

const KIMI_ID = '1a2b3c4d-0000-81b9-8000-0123456789ab';
const MASK = '.modal-mask';

/** The site's own dialog for a crowded site, with its two controls. */
function kimiDialog(): HTMLElement {
  return h('div', { class: 'modal-mask' }, [
    h('div', { class: 'modal-wrap' }, [
      h('div', { 'data-testid': 'confirm-dialog' }, [
        h('p', {}, ['Too many people are chatting right now.']),
        h('button', { type: 'button', class: 'got-it' }, ['Got it']),
        h('button', { type: 'button', class: 'upgrade' }, ['Upgrade']),
      ]),
    ]),
  ]);
}

function kimiPage(withDialog: boolean): void {
  load('kimi', 'finished-plain', `/chat/${KIMI_ID}`);
  if (withDialog) document.body.append(kimiDialog());
}

/** Counts every click that lands inside the dialog or on the composer's control. */
function clickCounter(sel: string): { clicks: () => number } {
  let n = 0;
  document.addEventListener(
    'click',
    (e) => {
      if (e.target instanceof Element && e.target.closest(sel) !== null) n++;
    },
    true,
  );
  return { clicks: () => n };
}

describe('Kimi: the site\'s own dialog for a crowded site', () => {
  it('names the dialog as a state of the page and never pressed', () => {
    expect(kimiProvider.states.needsUser).toBe('.modal-mask [data-testid="confirm-dialog"]');
    expect(kimiProvider.neverPress).toBe(MASK);
  });

  it('the page without the dialog is ready', () => {
    kimiPage(false);
    const { a } = open(kimiProvider);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('ready');
  });

  it('the dialog shown makes the chat need the user, and its going ends that', async () => {
    kimiPage(false);
    const { a, states } = open(kimiProvider);
    document.body.append(kimiDialog());
    await flush();
    expect(a.state()).toBe('needs_user');
    $(MASK).remove();
    await flush();
    expect(a.state()).toBe('ready');
    expect(states.at(-1)).toBe('ready');
  });

  it('a dialog that is hidden does not count', () => {
    kimiPage(true);
    $(MASK).hidden = true;
    expect(open(kimiProvider).a.state()).toBe('ready');
  });

  it('a mask without the dialog in it is not the site asking', () => {
    kimiPage(false);
    document.body.append(h('div', { class: 'modal-mask' }, [h('div', { class: 'modal-wrap' })]));
    expect(open(kimiProvider).a.state()).toBe('ready');
  });

  it('a press on a control inside the mask is refused, and a press elsewhere still goes through', () => {
    kimiPage(true);
    // The stop control of the spec, drawn inside the dialog by mistake of the page: the one place that presses must refuse it.
    $('.got-it').className = 'send-button-container stop';
    const inside = clickCounter(MASK);
    const { a } = open(kimiProvider);
    expect(a.state()).toBe('needs_user');
    expect(a.stop()).toBe(true);
    expect(inside.clicks()).toBe(0);
    expect(a.traceList().map((e) => e.text)).toContain('press refused why=never_press');
    // Without the dialog the same stop control is pressed.
    $(MASK).remove();
    const composerControl = $('.send-button-container');
    composerControl.className = 'send-button-container stop';
    const outside = clickCounter('.send-button-container');
    expect(a.stop()).toBe(true);
    expect(outside.clicks()).toBe(1);
  });
});

// ---- T3 Chat -----------------------------------------------------------------

const FRAME = 'iframe[title="hCaptcha challenge"]';

/** One of the frames the page keeps: hidden by `aria-hidden` on an ancestor, which also hides it with CSS. */
function frame(shown: boolean, title = 'hCaptcha challenge'): HTMLElement {
  const wrap = h('div', { class: 'captcha-wrap' }, [h('div', {}, [h('iframe', { title })])]);
  if (!shown) wrap.setAttribute('aria-hidden', 'true');
  return wrap;
}

/** The recorded chat page, and after it the page's frames, in the order given (true: shown). */
function t3Page(frames: boolean[]): HTMLElement[] {
  load('t3chat', 'finished-plain', `/chat/${UUID}`);
  const style = h('style', {}, ['[aria-hidden="true"] { visibility: hidden; }']);
  const wraps = frames.map((shown) => frame(shown));
  document.body.append(style, h('div', { id: 'captcha-frames' }, wraps));
  return wraps;
}

describe('T3 Chat: the bot check among many hidden frames', () => {
  it('names the frame as the state of the page, never pressed, and the attribute that shows it as watched', () => {
    expect(t3ChatProvider.states.captcha).toBe(FRAME);
    expect(t3ChatProvider.neverPress).toBe('iframe[title*="hCaptcha"]');
    expect(t3ChatProvider.observe).toContain('aria-hidden');
  });

  it('no frame at all is ready', () => {
    load('t3chat', 'finished-plain', `/chat/${UUID}`);
    expect(open(t3ChatProvider).a.state()).toBe('ready');
  });

  it('several hidden frames are not a bot check', () => {
    t3Page([false, false, false]);
    const { a } = open(t3ChatProvider);
    expect(a.problems()).toEqual([]);
    expect(a.state()).toBe('ready');
  });

  it('one shown frame, with hidden ones before and after it, is captcha', () => {
    t3Page([false, false, true, false]);
    const { a, states } = open(t3ChatProvider);
    expect(a.state()).toBe('captcha');
    expect(states).toEqual(['captcha']);
  });

  it('a shown frame that is the first of its kind is captcha as well', () => {
    t3Page([true, false]);
    expect(open(t3ChatProvider).a.state()).toBe('captcha');
  });

  it('a frame with another title is not the bot check', () => {
    t3Page([false]);
    $('#captcha-frames').append(frame(true, 'Payment'));
    expect(open(t3ChatProvider).a.state()).toBe('ready');
  });

  it('a frame hidden by the attribute and by CSS together, then shown by removing the attribute alone, is seen at once and goes again', async () => {
    const wraps = t3Page([false, false, false]);
    const { a, states } = open(t3ChatProvider);
    expect(states).toEqual(['ready']);
    const second = wraps[1];
    if (second === undefined) throw new Error('no frame');
    // Only the attribute of an ancestor of a frame that is already in the page changes.
    second.removeAttribute('aria-hidden');
    await flush();
    expect(a.state()).toBe('captcha');
    expect(states).toEqual(['ready', 'captcha']);
    second.setAttribute('aria-hidden', 'true');
    await flush();
    expect(a.state()).toBe('ready');
    expect(states).toEqual(['ready', 'captcha', 'ready']);
    // The value "false" shows it as well.
    second.setAttribute('aria-hidden', 'false');
    await flush();
    expect(states.at(-1)).toBe('captcha');
  });

  it('without `aria-hidden` among the watched attributes that change would go unseen: the spec needs it', async () => {
    const unwatched: ProviderSpec = { ...t3ChatProvider, observe: [] };
    const wraps = t3Page([false, false]);
    const { states } = open(unwatched);
    expect(states).toEqual(['ready']);
    wraps[0]?.removeAttribute('aria-hidden');
    await flush();
    expect(states).toEqual(['ready']);
  });
});

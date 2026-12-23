// @vitest-environment jsdom
/**
 * Perplexity, against sanitized copies of the pages recorded on 2026-12-22
 * (test/fixtures/providers/perplexity). Ids and texts are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { perplexityProvider as spec } from '../../src/providers/perplexity.ts';
import { readReply } from '../../src/content/extract.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, LONG_CALL, UUID, flush, lexical, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

const RECORDED = '2026-12-22';
const page = (state: string, path = `/session/${UUID}`): void => load('perplexity', state, path, RECORDED);
const EDITOR = 'div[data-lexical-editor="true"]';
const element = (html: string): HTMLElement => {
  const el = new DOMParser().parseFromString(html, 'text/html').body.firstElementChild;
  if (!el) throw new Error('no element');
  return document.importNode(el, true) as HTMLElement;
};

/** The page as it behaves live: Submit follows the editor, and a click on it adds the question. */
function livePage(): { sent: string[]; seen: string[] } {
  const sent: string[] = [];
  const button = $('button[aria-label="Submit"]') as HTMLButtonElement;
  const ed = lexical($(EDITOR), (text) => {
    button.disabled = text.trim() === '';
  });
  button.addEventListener('click', () => {
    const text = ed.text();
    sent.push(text);
    const turn = element('<div><div class="group/user-bubble"><div class="whitespace-pre-wrap"><div><p class="my-2"></p></div></div></div></div>');
    const p = turn.querySelector('p');
    if (p) p.textContent = text;
    $('.composer').before(turn);
    $(EDITOR).dispatchEvent(new InputEvent('beforeinput', { inputType: 'deleteContentBackward', bubbles: true, cancelable: true }));
  });
  return { sent, seen: ed.seen };
}

describe('Perplexity', () => {
  it('is served on www.perplexity.ai only, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://www.perplexity.ai']);
    expect(spec.matches).toEqual(['https://www.perplexity.ai/*']);
  });

  it.each([
    ['/', null, true],
    [`/session/${UUID}`, UUID, true],
    // The address between the question and the chat: another uuid, no id.
    ['/search/new/22222222-3333-4444-8555-666666666666', null, true],
    ['/library', null, false],
    ['/search', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    page('finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: the start page is ready; the stop button is busy; finished is ready', () => {
    page('idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    page('streaming');
    expect(start(spec).a.state()).toBe('busy');
    stop();
    page('finished-galamay');
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the long request byte for byte; the caption and its buttons are left out', () => {
    page('finished-galamay');
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${LONG_CALL}\n\`\`\``]);
  });

  it('reads inline code, the escape check, a box captioned "text" and a list exactly', () => {
    page('finished-plain');
    expect(replies(spec)).toEqual([
      `\`\`\`galamay\n${CALL}\n\`\`\``,
      `The \`npm test\` command:\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\n\`\`\`\nalpha\n    indented by four\n\`\`\`\n\n1. first\n2. second`,
    ]);
  });

  it('the user text is read as it is drawn, without the buttons around it', () => {
    page('finished-plain');
    const users = document.querySelectorAll(spec.userMessage);
    expect(users).toHaveLength(2);
    const text = users[1]?.querySelector(spec.userText?.selector ?? '');
    if (!text) throw new Error('fixture without the user text');
    expect(readReply(text, { extract: 'markdown' })).toBe('Repeat the escape check, then show `npm test` in ticks.\n\nAnd two lines without a language.');
  });

  it('the site\'s own web search is a note while on, and it is never pressed', () => {
    page('idle', '/');
    let pressed = 0;
    const search = $('button[aria-label="Search"]');
    search.addEventListener('click', () => (pressed += 1));
    const { a } = start(spec);
    expect(a.notes()).toEqual(['web_search']);
    search.setAttribute('aria-pressed', 'false');
    expect(a.notes()).toEqual([]);
    expect(pressed).toBe(0);
  });

  it('no model is named: the button says "Model" when the site chooses', () => {
    page('idle', '/');
    expect(start(spec).a.modelName()).toBe('');
  });

  it('the sign-in dialog is told as signed out, by its line; another dialog is not', () => {
    page('signed-out');
    expect(start(spec).a.state()).toBe('signed_out');
    stop();
    $('[role="dialog"] h2').textContent = 'Share this answer';
    expect(start(spec).a.state()).toBe('ready');
  });

  it('a used up free limit is told by the dialog and by the line over the message box; other lines there are not', () => {
    page('finished-plain');
    const { a } = start(spec);
    const dialog = element('<div role="dialog"><h2>You\u2019ve reached your free search limit</h2><p>Your access will reset in a few hours.</p><button>Upgrade</button></div>');
    document.body.append(dialog);
    expect(a.state()).toBe('message_cap');
    expect(a.underChip()).toBe(dialog);
    dialog.remove();
    expect(a.state()).toBe('ready');
    const slot = element('<div data-upsell-slot="ask.input"><div><button><div><div>Your free searches will reset in a few hours. Upgrade to keep going.</div></div></button></div></div>');
    $('main').append(slot);
    expect(a.state()).toBe('message_cap');
    slot.querySelectorAll('div').forEach((d) => {
      if (d.children.length === 0) d.textContent = 'Try Perplexity Pro free for a month.';
    });
    expect(a.state()).toBe('ready');
  });

  it('a question or a reply that quotes the line does not read as signed out', () => {
    page('finished-plain');
    const p = document.querySelector('.prose p');
    if (!p) throw new Error('fixture without a paragraph');
    p.textContent = 'Sign in to continue using Perplexity';
    expect(start(spec).a.state()).toBe('ready');
  });

  it('a reply ends once the stop button is gone and the text was quiet for 2 s', async () => {
    page('streaming');
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const prose = $('.prose');
    prose.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'Here is the whole answer.' }));
    await flush();
    await vi.advanceTimersByTimeAsync(5000);
    expect(done).toEqual([]);
    $('button[aria-label="Stop response (Esc)"]').replaceWith(element('<button type="button" aria-label="Submit" disabled></button>'));
    await flush();
    await vi.advanceTimersByTimeAsync(1999);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay types with an insertText input event, line breaks kept, and clicks Submit', async () => {
    page('idle', '/');
    const live = livePage();
    const { a, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\nlast`;
    const res = a.send(text);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res).resolves.toEqual({ ok: true });
    expect(live.sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect(live.seen).toContain('beforeinput:insertText');
    expect(live.seen).not.toContain('paste');
  });
});

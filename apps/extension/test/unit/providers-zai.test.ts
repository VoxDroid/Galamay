// @vitest-environment jsdom
/**
 * Z.ai, against sanitized copies of the pages recorded on 2026-12-22
 * (test/fixtures/providers/zai). Ids and texts are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { readReply } from '../../src/content/extract.ts';
import { zaiProvider as spec } from '../../src/providers/zai.ts';
import { pageTitle } from '../../src/shared/client.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, LONG_CALL, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
});

afterEach(() => {
  stop();
  vi.useRealTimers();
});

const RECORDED = '2026-12-22';
const page = (state: string, path = `/c/${UUID}`): void => load('zai', state, path, RECORDED);
const box = (): HTMLTextAreaElement => $('textarea#chat-input') as HTMLTextAreaElement;
const element = (html: string): Element => {
  const el = new DOMParser().parseFromString(html, 'text/html').body.firstElementChild;
  if (!el) throw new Error('no element');
  return document.importNode(el, true);
};
const awaiting = (a: ReturnType<typeof start>['a']): void => {
  a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
};

/** The page as it behaves live: the send button follows the composer, and a click on it adds the turn. */
function livePage(): { sent: string[] } {
  const sent: string[] = [];
  const button = $('#send-message-button') as HTMLButtonElement;
  box().addEventListener('input', () => {
    button.disabled = box().value === '';
  });
  button.addEventListener('click', (e) => {
    e.preventDefault();
    sent.push(box().value);
    let list = document.querySelector('#messages-container');
    if (list === null) {
      list = Object.assign(document.createElement('div'), { id: 'messages-container' });
      $('main').append(list);
    }
    const row = element(
      '<div class="user-message" id="message-aaaaaaaa-0000-4000-8000-000000000001"><div class="chat-user"><div data-user-bubble="true"></div></div></div>',
    );
    const bubble = row.querySelector('[data-user-bubble]');
    if (bubble) bubble.textContent = box().value;
    // As seen live: a long message gets its button inside the bubble, after the whole text.
    if (bubble && box().value.length > 500) bubble.append(element('<div class="fade"></div>'), element('<button type="button">Show full message</button>'));
    list.append(row);
    box().value = '';
    button.disabled = true;
  });
  return { sent };
}

describe('Z.ai', () => {
  it('is served on chat.z.ai only, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://chat.z.ai']);
    expect(spec.matches).toEqual(['https://chat.z.ai/*']);
  });

  it('reads a reply that goes on after a tool of the site, and not that tool nor the thinking', () => {
    const row = element(
      '<div id="message-aaaaaaaa-0000-4000-8000-000000000002"><div class="chat-assistant"><div class="markdown-prose">' +
        '<div class="not-prose"><button>Thought Process</button><div class="chat-markdown"><p>a thought</p></div></div>' +
        '<div class="chat-markdown"><p>I will look in both folders:</p></div>' +
        '<div class="not-prose"><button>Ran 1 command</button></div>' +
        '<div class="chat-markdown"><div class="relative" dir="ltr"><div class="absolute">galamay</div><div class="language-galamay"><div class="app-code" data-code-view="" data-lang="galamay"><pre class="app-code-pre"><code>{"calls":[]}</code></pre></div></div></div></div>' +
        '</div></div></div>',
    );
    expect(readReply(row, spec)).toBe('I will look in both folders:\n\n```galamay\n{"calls":[]}\n```');
  });

  it.each([
    ['/', null, true],
    [`/c/${UUID}`, UUID, true],
    ['/c/not-an-id', null, true],
    ['/settings', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    page('finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new chat is ready without a list; the Stop button is busy; finished is ready', () => {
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

  it('reads the long request byte for byte; the label, the Copy button and the thinking are left out', () => {
    page('finished-galamay');
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${LONG_CALL}\n\`\`\``]);
  });

  it('reads inline code, the escape check, a box without a language and a list exactly', () => {
    page('finished-plain');
    expect(replies(spec)).toEqual([
      `\`\`\`galamay\n${CALL}\n\`\`\``,
      `The \`npm test\` command:\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\n\`\`\`\nalpha\n    indented by four\n\`\`\`\n\n1. first\n2. second`,
    ]);
  });

  it('user rows are told from reply rows, the empty start mark is neither, and the text is as typed', () => {
    page('finished-plain');
    expect(document.querySelectorAll(spec.userMessage)).toHaveLength(2);
    expect(document.querySelectorAll(spec.assistantMessage)).toHaveLength(2);
    expect(document.querySelectorAll('#messages-container [id^="message-"]')).toHaveLength(8);
    expect(document.querySelectorAll(spec.userMessage)[1]?.querySelector('[data-user-bubble]')?.textContent).toBe(
      'Repeat the escape check, then show two lines in a code block without a language.\n* and keep **these** signs',
    );
  });

  it('the model is the first line of its button; the effort under it is left out', () => {
    page('finished-galamay');
    expect(start(spec).a.modelName()).toBe('GLM-5.3-Flash');
  });

  it('the site\'s page names are no title; a named chat loses the site\'s tail', () => {
    const tail = 'Z.ai - Advanced AI Chatbot & Agent powered by GLM-5.3-Flash';
    const title = (doc: string): string =>
      pageTitle(doc, [spec.name], { noTitle: spec.noTitle, noTitlePattern: spec.noTitlePattern, titleTail: spec.titleTail }, true, UUID);
    expect(title(tail)).toBe('');
    expect(title(`New Chat | ${tail}`)).toBe('');
    expect(title(`Sorting the photos - by year | ${tail}`)).toBe('Sorting the photos - by year');
  });

  it('a reply ends when its row gets the actions and the send button is back', async () => {
    page('streaming');
    const { a, done } = start(spec);
    awaiting(a);
    await flush();
    const text = document.querySelector('.chat-markdown p');
    if (!text) throw new Error('fixture without reply');
    text.textContent = 'Here is the whole answer.';
    await flush();
    await vi.advanceTimersByTimeAsync(5000);
    expect(done).toEqual([]);
    $('form button[aria-label="Stop"]').replaceWith(element('<button type="submit" id="send-message-button" disabled></button>'));
    const row = document.querySelector('.chat-assistant')?.parentElement;
    row?.append(element('<div><button aria-label="Copy"></button><button aria-label="Regenerate"></button></div>'));
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('no capacity: the message limit is told, the row is never a reply, and nothing is pressed', async () => {
    page('capacity');
    let pressed = 0;
    for (const b of Array.from(document.querySelectorAll('button'))) b.addEventListener('click', () => (pressed += 1));
    const { a, done } = start(spec);
    awaiting(a);
    await flush();
    expect(a.state()).toBe('message_cap');
    await vi.advanceTimersByTimeAsync(300_000);
    expect(done).toEqual([]);
    expect(a.state()).toBe('message_cap');
    expect(pressed).toBe(0);
    expect($('[role="dialog"] button').matches(`${spec.neverPress ?? ''} *`)).toBe(true);
  });

  it('the limit is told while the site\'s own dialog covers the page, but not when the page itself hides the notice', async () => {
    page('capacity');
    const { a } = start(spec);
    awaiting(a);
    await flush();
    // As seen live on 2026-12-22 ("Quota exhausted"): the open dialog marks the page behind it.
    $('main').setAttribute('aria-hidden', 'true');
    expect(a.state()).not.toBe('message_cap');
    $('main').setAttribute('data-aria-hidden', 'true');
    expect(a.state()).toBe('message_cap');
  });

  it('a refused message that is no longer the last one does not hold the state', () => {
    page('capacity');
    $('#messages-container').append(
      element('<div class="user-message" id="message-aaaaaaaa-0000-4000-8000-000000000003"><div class="chat-user"><div data-user-bubble="true">again</div></div></div>'),
    );
    expect(start(spec).a.state()).toBe('ready');
  });

  it('Galamay sets the textarea value, line breaks kept, and clicks the send button', async () => {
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
    // The words of the site's button are no part of the message.
    expect(a.traceList().some((e) => e.text.includes('match=alike'))).toBe(false);
  });
});

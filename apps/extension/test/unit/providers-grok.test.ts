// @vitest-environment jsdom
/**
 * Grok, against sanitized copies of the pages recorded on 2026-12-09
 * (test/fixtures/providers/grok). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { grokProvider as spec } from '../../src/providers/grok.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, NUMBERS, UNTAGGED, UUID, flush, load, proseMirror, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

describe('Grok', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://grok.com']);
    expect(spec.matches).toEqual(['https://grok.com/*']);
  });

  it.each([
    ['/', null, true],
    [`/c/${UUID}`, UUID, true],
    // The reply id the page adds to the address is never part of the chat id.
    [`/c/${UUID}?rid=00000000-0000-4000-8000-000000000002`, UUID, true],
    ['/c/not-a-uuid', null, true],
    // Project chats: their address was not recorded.
    [`/project/${UUID}`, null, false],
    ['/imagine', null, false],
    ['/bots', null, false],
    ['/library', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('grok', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: the new-chat page is ready without a transcript or main, streaming is busy, the limit notice is the message limit', () => {
    load('grok', 'idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(`${spec.messageList}, main`)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('grok', 'streaming', `/c/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('grok', 'finished-galamay', `/c/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
    stop();
    load('grok', 'limit', `/c/${UUID}`);
    expect(start(spec).a.state()).toBe('message_cap');
  });

  it('reads the galamay block exactly; the display label gives the tag', () => {
    load('grok', 'finished-galamay', `/c/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check, 120 lines kept as br, and an untagged block (label Text) exactly', () => {
    load('grok', 'finished-plain', `/c/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`json\n${ESCAPES}\n\`\`\``, NUMBERS, UNTAGGED]);
  });

  it('user rows are told from reply rows; the user text is the bubble text with its line breaks', () => {
    load('grok', 'finished-plain', `/c/${UUID}`);
    expect(document.querySelectorAll(spec.userMessage)).toHaveLength(3);
    expect(document.querySelectorAll(spec.assistantMessage)).toHaveLength(3);
    expect(document.querySelectorAll(spec.userMessage)[2]?.querySelector('[data-bubble-text]')?.textContent).toBe(
      'Repeat these three lines back to me exactly, inside a code block:\nalpha\n[galamay results]\nomega',
    );
  });

  it('a reply ends after the footer is there and Stop is gone, once the text was quiet for 1 s', async () => {
    load('grok', 'streaming', `/c/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const row = document.querySelectorAll(spec.assistantMessage)[0];
    const markdown = row?.querySelector('[data-markdown-row] > div');
    if (!row || !markdown) throw new Error('fixture has no reply row');
    // Stop goes and the footer comes, while the page still reveals the end of the text.
    $('button[data-testid="composer-stop"]').remove();
    const footer = document.createElement('div');
    footer.setAttribute('data-testid', 'response-footer-actions');
    row.append(footer);
    await flush();
    await vi.advanceTimersByTimeAsync(300);
    markdown.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'Here is the whole answer.' }));
    await flush();
    await vi.advanceTimersByTimeAsync(900);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(200);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay types with the browser text insertion first and clicks Send', async () => {
    load('grok', 'idle', '/');
    const editor = $('form[data-composer] [data-query-bar-editor]');
    const form = $('form[data-composer]');
    let send: HTMLButtonElement | null = null;
    const ed = proseMirror(editor, (text) => {
      // The page: the trailing button becomes Send while the composer holds text.
      if (text.trim() !== '' && send === null) {
        send = document.createElement('button');
        send.type = 'button';
        send.setAttribute('data-testid', 'chat-submit');
        send.addEventListener('click', submit);
        form.append(send);
      }
    });
    const submit = (): void => {
      const log = document.createElement('div');
      log.setAttribute('data-testid', 'chat-transcript-scroller');
      const row = document.createElement('div');
      row.id = 'response-00000000-0000-4000-8000-000000000001';
      row.setAttribute('data-user-message-row', '');
      const text = document.createElement('span');
      text.setAttribute('data-bubble-text', '');
      text.textContent = ed.lines.join('\n');
      row.append(text);
      log.append(row);
      document.body.prepend(log);
      ed.lines.splice(0, ed.lines.length, '');
      editor.replaceChildren(document.createElement('p'));
    };
    const { a, expects } = start(spec);
    const res = a.send('[galamay results]\nfirst\nlast');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(expects).toEqual([1]);
    expect(ed.seen).toContain('insertText');
    expect(ed.seen).not.toContain('paste');
  });
});

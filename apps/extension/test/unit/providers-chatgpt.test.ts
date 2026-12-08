// @vitest-environment jsdom
/**
 * ChatGPT, against sanitized copies of the pages recorded on 2026-12-09
 * (test/fixtures/providers/chatgpt). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatGptProvider as spec } from '../../src/providers/chatgpt.ts';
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

describe('ChatGPT', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://chatgpt.com']);
    expect(spec.matches).toEqual(['https://chatgpt.com/*']);
  });

  it.each([
    ['/', null, true],
    [`/c/${UUID}`, UUID, true],
    [`/c/${UUID}?model=x`, UUID, true],
    [`/c/${UUID}#settings`, UUID, true],
    // The temporary id the page shows for half a second after the first send.
    [`/c/local-chatgpt%3A${UUID}`, null, true],
    [`/c/ABCDEF01-2222-4333-8444-555555555555`, null, true],
    // GPT and project chats were not recorded.
    [`/g/g-abc123/c/${UUID}`, null, false],
    ['/gpts', null, false],
    ['/library', null, false],
    ['/codex', null, false],
    ['/images', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('chatgpt', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: the new-chat page is ready without a transcript, streaming is busy, a finished reply is ready', () => {
    load('chatgpt', 'idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('chatgpt', 'streaming', `/c/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('chatgpt', 'finished-galamay', `/c/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('finds the composer by its form, class and role, not by its label (which follows the language)', () => {
    load('chatgpt', 'idle', '/');
    expect(document.querySelector('#prompt-textarea, textarea')).toBeNull();
    $('.ProseMirror').setAttribute('aria-label', 'Pregunta a ChatGPT');
    const { a } = start(spec);
    expect(a.problems()).toEqual([]);
  });

  it('reads the galamay block of the plain renderer exactly, with its tag', () => {
    load('chatgpt', 'finished-galamay', `/c/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check, 120 lines and an untagged block exactly; an unmounted turn is no reply', () => {
    load('chatgpt', 'finished-plain', `/c/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`json\n${ESCAPES}\n\`\`\``, NUMBERS, UNTAGGED]);
  });

  it('the highlighted renderer: the exact code comes from its attribute, not from the drawn text', () => {
    load('chatgpt', 'finished-plain', `/c/${UUID}`);
    $('[data-chatgpt-copy-code] pre > code').textContent = 'drawn differently';
    expect(replies(spec)[0]).toBe(`\`\`\`json\n${ESCAPES}\n\`\`\``);
  });

  it('a reply ends with the response body, not when its text is complete', async () => {
    load('chatgpt', 'streaming', `/c/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    // The text is complete while the page still reveals it, and Stop is still there.
    const content = $('[data-dil-response]');
    const p = document.createElement('p');
    p.textContent = 'Here is the whole answer.';
    content.replaceChildren(p);
    await flush();
    await vi.advanceTimersByTimeAsync(1300);
    expect(done).toEqual([]);
    // One change: the body wrapper, the final-response flag, the reveal flag gone, Stop gone.
    const response = $('[data-chatgpt-assistant-response]');
    response.setAttribute('data-final-response', '');
    content.removeAttribute('data-d-streaming-reveal');
    const wrapper = content.closest('[data-chatgpt-assistant-response] > div');
    wrapper?.setAttribute('data-response-body', '00000000-0000-4000-8000-000000000501');
    $('form[data-chatgpt-composer] button[aria-label="Stop"]').remove();
    await flush();
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay types with the browser text insertion only, never a paste, and clicks Send', async () => {
    load('chatgpt', 'idle', '/');
    const editor = $('form[data-chatgpt-composer] .ProseMirror');
    const trailing = $('[data-composer-trailing-controls]');
    let send: HTMLButtonElement | null = null;
    const ed = proseMirror(editor, (text) => {
      // The page: Send replaces Start Voice while the composer holds text.
      if (text.trim() !== '' && send === null) {
        send = document.createElement('button');
        send.type = 'submit';
        send.setAttribute('aria-label', 'Send');
        send.addEventListener('click', submit);
        trailing.append(send);
      } else if (text.trim() === '' && send !== null) {
        send.remove();
        send = null;
      }
    });
    const submit = (): void => {
      const text = ed.lines.join('\n');
      const turn = document.createElement('div');
      turn.setAttribute('data-virtualized-turn', '');
      const bubble = document.createElement('div');
      bubble.setAttribute('data-user-message-bubble', 'true');
      const body = document.createElement('div');
      body.dir = 'auto';
      body.textContent = text;
      bubble.append(body);
      turn.append(bubble);
      $('main').prepend(turn);
      ed.lines.splice(0, ed.lines.length, '');
      editor.replaceChildren(document.createElement('p'));
    };
    const { a, expects } = start(spec);
    const res = a.send('[galamay results]\nfirst\n\n  indented\nlast');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(expects).toEqual([1]);
    expect(ed.seen).not.toContain('paste');
    expect(ed.seen).not.toContain('beforeinput');
  });
});

// @vitest-environment jsdom
/**
 * Qwen, against sanitized copies of the pages recorded on 2026-12-22
 * (test/fixtures/providers/qwen). Ids and texts are made up. What a box
 * drawn again must do in general is in code-redrawn.test.ts.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { qwenProvider as spec } from '../../src/providers/qwen.ts';
import { ChatAdapter, type Reply } from '../../src/content/adapter.ts';
import { readCodeBox, readReply } from '../../src/content/extract.ts';
import { answerForCode } from '../../src/shared/page-code.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, LONG_CALL, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

let own: ChatAdapter | null = null;

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] });
});

afterEach(() => {
  own?.dispose();
  own = null;
  stop();
  vi.useRealTimers();
});

const RECORDED = '2026-12-22';
const page = (state: string, path = `/c/${UUID}`): void => load('qwen', state, path, RECORDED);
const box = (): HTMLTextAreaElement => $('textarea.message-input-textarea') as HTMLTextAreaElement;
const element = (html: string): HTMLElement => {
  const el = new DOMParser().parseFromString(html, 'text/html').body.firstElementChild;
  if (!el) throw new Error('no element');
  return document.importNode(el, true) as HTMLElement;
};
const galamay = `\`\`\`galamay\n${LONG_CALL}\n\`\`\``;

/** An adapter on the page being written, waiting for turn 1. */
async function awaiting(): Promise<{ done: Reply[]; unread: number[] }> {
  page('streaming');
  const done: Reply[] = [];
  const unread: number[] = [];
  own = new ChatAdapter(spec, window, { onDone: (d) => done.push(d), onUnreadCode: (turn) => unread.push(turn) });
  own.start();
  own.restore({ instructions: null, delivered: {}, expect: { key: chatKey(own.conv()), turn: 1 }, reported: {}, turns: {} });
  await flush();
  return { done, unread };
}

/** The box gets all its code. */
function writeAll(): void {
  $('pre.qwen-markdown-code code').textContent = LONG_CALL;
}

/** The reply ends: the send button is back and the footer comes. The box keeps its `code` element. */
function end(): void {
  $('button.stop-button').replaceWith(element('<button type="button" class="send-button disabled" disabled></button>'));
  $('.chat-response-message-right').append(element('<div class="message-hoc-container"><div class="response-message-footer"></div></div>'));
}

/** Some seconds later the site puts its editor where the `code` element was. */
function redraw(): void {
  $('.qwen-markdown-code-body').replaceChildren(
    element(
      '<div class="qwen-markdown-code-editor-viewport"><section><div class="monaco-editor" role="code"><div class="view-lines"><div class="view-line">{"id":"x1","tool":"fs.wri</div></div></div></section></div>',
    ),
  );
}

describe('Qwen', () => {
  it('is served on chat.qwen.ai only, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://chat.qwen.ai']);
    expect(spec.matches).toEqual(['https://chat.qwen.ai/*']);
  });

  it.each([
    ['/', null, true],
    // The address for a second or two after the first send.
    ['/c/new-chat', null, true],
    [`/c/${UUID}`, UUID, true],
    ['/settings', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    page('finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: the start page is ready without a send button; the stop button is busy; finished is ready', () => {
    page('idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector('button.send-button')).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    page('streaming');
    expect(start(spec).a.state()).toBe('busy');
    stop();
    page('finished-galamay');
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the long request byte for byte from the code element; the header and the thinking card are left out', () => {
    page('finished-galamay');
    expect(replies(spec)).toEqual([galamay]);
  });

  it('reads inline code, the escape check, a box without a language and a list exactly', () => {
    page('finished-plain');
    expect(replies(spec)).toEqual([
      `\`\`\`galamay\n${CALL}\n\`\`\``,
      `The \`npm test\` command:\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\n\`\`\`\nalpha\n    indented by four\n\`\`\`\n\n1. first\n2. second`,
    ]);
  });

  it('a box already drawn as an editor is not read from its lines, nor as a plain pre', () => {
    page('redrawn');
    let unread = false;
    const reply = $(spec.assistantMessage);
    const text = readReply(reply, spec, () => {
      unread = true;
    });
    expect(unread).toBe(true);
    expect(text).toBe('```galamay\n\n```');
    expect(readCodeBox($('pre.qwen-markdown-code'), spec.codeBlock)).toBeNull();
  });

  it('the reply is reported with the exact code; the editor that comes later changes nothing', async () => {
    const { done, unread } = await awaiting();
    writeAll();
    await flush();
    end();
    await flush();
    await vi.advanceTimersByTimeAsync(1600);
    expect(done).toEqual([{ turn: 1, text: galamay, complete: true }]);
    await vi.advanceTimersByTimeAsync(7000);
    redraw();
    await flush();
    await vi.advanceTimersByTimeAsync(20_000);
    expect(done).toHaveLength(1);
    expect(unread).toEqual([]);
    // The fold reads the box again and gets the same code.
    expect(readCodeBox($('pre.qwen-markdown-code'), spec.codeBlock)).toEqual({ code: LONG_CALL, language: 'galamay' });
  });

  it('an editor that comes before the report does not lose the code', async () => {
    const { done, unread } = await awaiting();
    writeAll();
    end();
    await flush();
    await vi.advanceTimersByTimeAsync(500);
    redraw();
    await flush();
    await vi.advanceTimersByTimeAsync(1600);
    expect(done).toEqual([{ turn: 1, text: galamay, complete: true }]);
    expect(unread).toEqual([]);
  });

  it('an editor that comes while the code is still written: nothing is passed on', async () => {
    const { done, unread } = await awaiting();
    redraw();
    await flush();
    end();
    await flush();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(done).toEqual([]);
    expect(unread).toEqual([1]);
  });

  describe('an editor that comes while the code is still written (seen live with a quick model)', () => {
    /** The site's own data for the box, as React keeps it on the element: the drawing before it is one step behind. */
    function pageData(code: string): void {
      const token = (text: string): unknown => ({ memoizedProps: { token: { type: 'code', raw: `\`\`\`galamay\n${text}\n\`\`\``, text, lang: 'galamay' } } });
      const component = { ...(token(code.slice(0, -1)) as object), alternate: token(code) };
      Object.assign($('pre.qwen-markdown-code'), { __reactFiber$x1: { memoizedProps: { className: 'x' }, return: component } });
    }
    let stopAnswers = (): void => undefined;
    beforeEach(() => {
      const on = document.addEventListener.bind(document);
      const spy = vi.spyOn(document, 'addEventListener').mockImplementation((type: string, fn: unknown, opts?: unknown) => {
        on(type, fn as EventListener, opts as AddEventListenerOptions);
        stopAnswers = () => document.removeEventListener(type, fn as EventListener, opts as AddEventListenerOptions);
      });
      answerForCode(document, spec.codeBlock?.block ?? '');
      spy.mockRestore();
    });
    afterEach(() => stopAnswers());

    /** The editor stands beside a `code` element that has only the start, and draws the whole line. */
    function editorBesideStart(drawn: string): void {
      $('pre.qwen-markdown-code code').textContent = LONG_CALL.slice(0, 40);
      $('.qwen-markdown-code-body').classList.remove('qwen-markdown-code-body-streaming');
      const editor = element('<div class="qwen-markdown-code-editor-viewport"><div class="monaco-editor"><div class="view-lines"><div class="view-line"></div></div></div></div>');
      const line = editor.querySelector('.view-line');
      if (line) line.textContent = drawn.replace(/ /g, '\u00a0');
      $('.qwen-markdown-code-body').append(editor);
    }

    it("the code comes from the page's own data, byte for byte, not from the start left in `code`", async () => {
      const { done, unread } = await awaiting();
      editorBesideStart(LONG_CALL);
      pageData(LONG_CALL);
      await flush();
      end();
      await flush();
      await vi.advanceTimersByTimeAsync(1600);
      expect(done).toEqual([{ turn: 1, text: galamay, complete: true }]);
      expect(unread).toEqual([]);
    });

    it('nothing is passed on when the page data is not what the editor draws', async () => {
      const { done, unread } = await awaiting();
      editorBesideStart(LONG_CALL);
      pageData(LONG_CALL.slice(0, 60));
      await flush();
      end();
      await flush();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(done).toEqual([]);
      expect(unread).toEqual([1]);
    });

    it('nothing is passed on when the page has no such data: the start in `code` is never taken for the whole', async () => {
      const { done, unread } = await awaiting();
      editorBesideStart(LONG_CALL);
      await flush();
      end();
      await flush();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(done).toEqual([]);
      expect(unread).toEqual([1]);
    });
  });

  it('the thinking card and its Skip control are never pressed', () => {
    page('streaming');
    const card = $('.qwen-chat-thinking-tool-status-card-wraper');
    card.append(element('<button type="button">Skip</button>'));
    expect(card.querySelector('button')?.closest(spec.neverPress ?? 'none')).toBe(card);
  });

  it('the model is read from the picker', () => {
    page('finished-galamay');
    expect(start(spec).a.modelName()).toBe('Qwen3.7-Plus');
  });

  it('Galamay sets the textarea value and clicks the send button that comes with it; a long message of which the page keeps the start is taken as sent', async () => {
    page('idle', '/');
    const sent: string[] = [];
    const side = $('.message-input-right-button-send');
    box().addEventListener('input', () => {
      if (box().value === '' || side.querySelector('button') !== null) return;
      const button = element('<button type="button" class="send-button"></button>');
      button.addEventListener('click', () => {
        sent.push(box().value);
        const list = element(
          '<div id="chat-message-container"><div class="qwen-chat-message qwen-chat-message-user"><div class="chunked-text-renderer-root is-collapsed"><p class="user-message-content"></p><button class="chat-user-message-expand-toggle"></button></div></div></div>',
        );
        // As the site draws it: the first two pieces of 5,120 characters, whatever comes after them.
        const p = list.querySelector('p');
        p?.append(box().value.slice(0, 5120), box().value.slice(5120, 10_240));
        $('.message-input').before(list);
        box().value = '';
        button.remove();
      });
      side.append(button);
    });
    const { a, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\nlast`;
    const res = a.send(text);
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    await expect(res).resolves.toEqual({ ok: true });
    expect(sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect($('p.user-message-content').textContent).toHaveLength(10_240);
  });
});

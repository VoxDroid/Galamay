// @vitest-environment jsdom
/**
 * A site that draws a finished code block again with a code editor
 * (`codeBlock.redrawn`): the text read from the plain `code` element is the
 * only one that counts, and a reply with a block that has none is not passed
 * on. The page here is a small stand-in; the editor's lines hold other text
 * than the code, so a test fails if they are ever read.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, type Reply } from '../../src/content/adapter.ts';
import { keepWholeCode, readCodeBox, readReply } from '../../src/content/extract.ts';
import type { CodeBlockRule, ProviderSpec } from '../../src/providers/spec.ts';
import { chatKey, parseContentMessage } from '../../src/shared/internal.ts';
import { CALL, ESCAPES, flush } from './provider-fixtures.ts';

const rule: CodeBlockRule = {
  block: 'pre.box',
  code: '.body > code',
  language: [{ text: '.head' }],
  redrawn: { editor: '.editor', writing: '.writing' },
};

const spec: ProviderSpec = {
  id: 'redraws',
  name: 'Redraws',
  matches: ['https://redraws.example/*'],
  origins: ['https://redraws.example'],
  paths: '^/$',
  newChatUrl: 'https://redraws.example/',
  composer: { selector: 'textarea', kind: 'textarea', insert: [{ via: 'value' }] },
  attach: 'generic',
  sendButton: 'button.send',
  stopButton: 'button.stop',
  messageList: '#list',
  userMessage: '.user',
  assistantMessage: '.reply',
  assistantContent: '.answer',
  replyDone: '.footer',
  settleAfterDone: true,
  codeBlock: rule,
  states: {},
  extract: 'markdown',
  settleMs: 1000,
  stallMs: 600_000,
};

const fenced = (language: string, code: string): string => `\`\`\`${language}\n${code}\n\`\`\``;

/** A block as the site draws it while it is written: a plain `code` element. */
function block(language: string, code: string, writing = true): HTMLElement {
  const pre = Object.assign(document.createElement('pre'), { className: 'box' });
  const head = Object.assign(document.createElement('div'), { className: 'head', textContent: language });
  const body = Object.assign(document.createElement('div'), { className: writing ? 'body writing' : 'body' });
  body.append(Object.assign(document.createElement('code'), { textContent: code }));
  pre.append(head, body);
  return pre;
}

/** The site draws the block again with its editor: the `code` element goes, drawn lines come. */
function redraw(pre: Element): void {
  const body = q(pre, '.body');
  body.className = 'body';
  const editor = Object.assign(document.createElement('div'), { className: 'editor' });
  editor.append(Object.assign(document.createElement('div'), { className: 'line', textContent: 'drawn\u00a0line' }));
  body.replaceChildren(editor);
}

/** A reply element holding `parts` in its answer. */
function reply(...parts: Element[]): HTMLElement {
  const el = Object.assign(document.createElement('div'), { className: 'reply', id: 'reply-1' });
  const answer = Object.assign(document.createElement('div'), { className: 'answer' });
  answer.append(...parts);
  el.append(answer);
  return el;
}

/** The element under `el` that `sel` names; the test fails without one. */
function q(el: Element, sel: string): Element {
  const found = el.querySelector(sel);
  if (!found) throw new Error(`missing ${sel}`);
  return found;
}

const paragraph = (text: string): HTMLElement => Object.assign(document.createElement('p'), { textContent: text });

/** What `readReply` says, and whether it said a block could not be read. */
function read(el: Element): { text: string; unread: boolean } {
  let unread = false;
  const text = readReply(el, spec, () => {
    unread = true;
  });
  return { text, unread };
}

describe('reading a block that is drawn again', () => {
  it('keeps the text of the code element, byte for byte, and uses it once the editor stands there', () => {
    const pre = block('json', ESCAPES, false);
    const el = reply(pre);
    expect(read(el)).toEqual({ text: fenced('json', ESCAPES), unread: false });
    redraw(pre);
    expect(read(el)).toEqual({ text: fenced('json', ESCAPES), unread: false });
    expect(readCodeBox(pre, rule)).toEqual({ code: ESCAPES, language: 'json' });
  });

  it('never reads the editor: a block first seen redrawn is unread, not read from its lines or as a pre', () => {
    const pre = block('galamay', CALL, false);
    redraw(pre);
    const got = read(reply(pre));
    expect(got).toEqual({ text: '```galamay\n\n```', unread: true });
    expect(readCodeBox(pre, rule)).toBeNull();
  });

  it('a text read only while the block was written is not whole', () => {
    const pre = block('galamay', CALL.slice(0, 20));
    const el = reply(pre);
    expect(read(el).unread).toBe(false);
    redraw(pre);
    expect(read(el)).toEqual({ text: '```galamay\n\n```', unread: true });
  });

  it('it is whole once read with the writing mark gone, or at the end of the reply', () => {
    for (const end of ['mark_gone', 'reply_ended'] as const) {
      const pre = block('galamay', CALL.slice(0, 20));
      const el = reply(pre);
      read(el);
      q(pre, 'code').textContent = CALL;
      if (end === 'mark_gone') {
        q(pre, '.body').className = 'body';
        read(el);
      } else {
        read(el);
        keepWholeCode(el, rule);
        // Read again with the mark still on: the same text stays whole.
        read(el);
      }
      redraw(pre);
      expect(read(el), end).toEqual({ text: fenced('galamay', CALL), unread: false });
    }
  });

  it('a code element emptied before the editor comes does not replace what was read', () => {
    const pre = block('galamay', CALL, false);
    const el = reply(pre);
    read(el);
    q(pre, 'code').textContent = '';
    expect(read(el).unread).toBe(true);
    redraw(pre);
    expect(read(el)).toEqual({ text: fenced('galamay', CALL), unread: false });
  });

  it('an element used again for another message, or for another language, is not given the kept text', () => {
    const pre = block('galamay', CALL, false);
    const el = reply(pre);
    read(el);
    redraw(pre);
    el.id = 'reply-2';
    expect(read(el).unread).toBe(true);
    el.id = 'reply-1';
    q(pre, '.head').textContent = 'json';
    expect(read(el).unread).toBe(true);
  });
});

let adapter: ChatAdapter | null = null;

/** A page with the message asked, the site writing, and the adapter waiting for turn 1. */
async function writing(...parts: Element[]): Promise<{ el: HTMLElement; done: Reply[]; unread: number[] }> {
  const list = Object.assign(document.createElement('div'), { id: 'list' });
  const el = reply(...parts);
  list.append(Object.assign(document.createElement('div'), { className: 'user', textContent: 'list the files' }), el);
  const send = Object.assign(document.createElement('button'), { className: 'send', disabled: true });
  const stop = Object.assign(document.createElement('button'), { className: 'stop' });
  document.body.replaceChildren(list, document.createElement('textarea'), send, stop);
  history.replaceState(null, '', '/');
  const done: Reply[] = [];
  const unread: number[] = [];
  adapter = new ChatAdapter(spec, window, { onDone: (d) => done.push(d), onUnreadCode: (turn) => unread.push(turn) });
  adapter.start();
  adapter.restore({ instructions: null, delivered: {}, expect: { key: chatKey(adapter.conv()), turn: 1 }, reported: {}, turns: {} });
  await flush();
  return { el, done, unread };
}

/** The site is finished: the stop control goes and the row under the reply comes. */
function end(el: Element): void {
  document.querySelector('button.stop')?.remove();
  el.append(Object.assign(document.createElement('div'), { className: 'footer' }));
}

describe('the reply of a site that draws blocks again', () => {
  beforeEach(() => vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date', 'performance'] }));
  afterEach(() => {
    adapter?.dispose();
    adapter = null;
    vi.useRealTimers();
  });

  it('is passed on with the exact code although the editor came before the report', async () => {
    const pre = block('galamay', CALL);
    const { el, done, unread } = await writing(pre);
    end(el);
    await flush();
    redraw(pre);
    await flush();
    await vi.advanceTimersByTimeAsync(1100);
    expect(done).toEqual([{ turn: 1, text: fenced('galamay', CALL), complete: true }]);
    expect(unread).toEqual([]);
  });

  it('a block redrawn while later parts are still written keeps its whole text', async () => {
    const pre = block('galamay', CALL);
    const { el, done } = await writing(pre);
    // The block is finished (its mark goes), more is written, then the editor comes.
    q(pre, '.body').className = 'body';
    await flush();
    const answer = q(el, '.answer');
    answer.append(paragraph('And now the rest'));
    await flush();
    redraw(pre);
    await flush();
    q(answer, 'p:last-child').textContent = 'And now the rest of it.';
    await flush();
    end(el);
    await flush();
    await vi.advanceTimersByTimeAsync(1100);
    expect(done).toEqual([{ turn: 1, text: `${fenced('galamay', CALL)}\n\nAnd now the rest of it.`, complete: true }]);
  });

  it('is not passed on when the block was redrawn before it was read whole', async () => {
    const pre = block('galamay', CALL.slice(0, 20));
    const { el, done, unread } = await writing(pre);
    redraw(pre);
    q(el, '.answer').append(paragraph('And now the rest.'));
    await flush();
    end(el);
    await flush();
    await vi.advanceTimersByTimeAsync(1100);
    expect(done).toEqual([]);
    expect(unread).toEqual([1]);
    // Nothing later passes it on: not the recheck, not another change of the page.
    q(el, '.answer').append(paragraph('More.'));
    await flush();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(done).toEqual([]);
    expect(unread).toEqual([1]);
  });

  it('a background tab where the last words, the end and the editor come in one step: not passed on', async () => {
    Object.defineProperty(document, 'visibilityState', { value: 'hidden', configurable: true });
    try {
      const pre = block('galamay', CALL.slice(0, 20));
      const { el, done, unread } = await writing(pre);
      q(pre, 'code').textContent = CALL;
      redraw(pre);
      end(el);
      await flush();
      await vi.advanceTimersByTimeAsync(1100);
      expect(done).toEqual([]);
      expect(unread).toEqual([1]);
    } finally {
      Reflect.deleteProperty(document, 'visibilityState');
    }
  });

  it('a row drawn anew, already with editors, is not passed on; drawn anew with its code, it is', async () => {
    for (const redrawn of [true, false]) {
      const { el, done, unread } = await writing(block('galamay', CALL));
      const fresh = block('galamay', CALL, false);
      if (redrawn) redraw(fresh);
      const again = reply(fresh);
      el.replaceWith(again);
      await flush();
      end(again);
      await flush();
      await vi.advanceTimersByTimeAsync(1100);
      expect(done.map((d) => d.text), String(redrawn)).toEqual(redrawn ? [] : [fenced('galamay', CALL)]);
      expect(unread).toEqual(redrawn ? [1] : []);
      adapter?.dispose();
    }
  });

  it('the worker takes the note only with its chat and turn', () => {
    const conv = { chatId: null, session: 'abcdefghijklmnop' };
    expect(parseContentMessage({ k: 'reply_unread', ...conv, turn: 1 })).toEqual({ k: 'reply_unread', ...conv, turn: 1 });
    expect(parseContentMessage({ k: 'reply_unread', ...conv })).toBeNull();
    expect(parseContentMessage({ k: 'reply_unread', turn: 1 })).toBeNull();
  });
});

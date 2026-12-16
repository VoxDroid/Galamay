// @vitest-environment jsdom
/**
 * ChatGPT (2026-12-15): after Galamay sent a tool result, the page showed for
 * about a second the words of an EARLIER reply (one holding a tool call) in the
 * place of the new reply, with its end marker there and the stop button gone.
 * The same call ran again, and again. A finished reply whose words are the same
 * as the last reply reported in this chat (for another turn) is therefore held
 * for `SAME_REPLY_WAIT_MS`; after that it is reported whatever it says. The page
 * is built the way the recorded ChatGPT page is, with the real spec; the cause
 * on the page is not known, only the defence is tested.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatGptProvider as spec } from '../../src/providers/chatgpt.ts';
import { REPLY_SETTLE_MS, SAME_REPLY_WAIT_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { $, UUID, flush, load, proseMirror, start, stop } from './provider-fixtures.ts';

const UUID2 = '11111111-2222-4333-8444-666666666666';
const OLD = 'Here is the call.';
const NEW = 'The folder holds three files.';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
  history.replaceState(null, '', '/');
});

function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};
const trailing = (): HTMLElement => $('[data-composer-trailing-controls]');

interface Reply {
  setText: (text: string) => void;
  /** The page writes again: the end marker goes, the stop button comes. */
  resume: () => void;
  /** The end marker comes, and the stop button goes. */
  finish: () => void;
}

interface Page {
  /** The reply of the exchange last sent; `finished` shows its end marker and no stop button from the start. */
  addReply: (text: string, finished: boolean) => Reply;
  /** The page of another chat: the address changes and the transcript is empty. */
  openChat: (id: string) => void;
}

/** The page as it behaves live: Send adds the user's turn (in the list above the composer) and the stop button shows. */
function livePage(): Page {
  const editor = $('form[data-chatgpt-composer] .ProseMirror');
  const layout = $('.thread-layout');
  const list = document.createElement('div');
  layout.prepend(list);
  let send: HTMLButtonElement | null = null;
  let turn: Element | null = null;
  const submit = (): void => {
    const text = ed.lines.join('\n');
    turn = document.createElement('div');
    turn.setAttribute('data-virtualized-turn', '');
    const bubble = document.createElement('div');
    bubble.setAttribute('data-user-message-bubble', 'true');
    const body = document.createElement('div');
    body.dir = 'auto';
    body.textContent = text;
    bubble.append(body);
    turn.append(bubble);
    list.append(turn);
    ed.lines.splice(0, ed.lines.length, '');
    editor.replaceChildren(document.createElement('p'));
    send?.remove();
    send = null;
    trailing().replaceChildren(...frag('<button type="button" aria-label="Stop" data-state="closed"></button>'));
  };
  const ed = proseMirror(editor, (text) => {
    if (text.trim() !== '' && send === null) {
      send = document.createElement('button');
      send.type = 'submit';
      send.setAttribute('aria-label', 'Send');
      send.addEventListener('click', submit);
      trailing().append(send);
    } else if (text.trim() === '' && send !== null) {
      send.remove();
      send = null;
    }
  });
  const idle = (): void => trailing().replaceChildren(...frag('<button type="button" aria-label="Start Voice" data-state="closed"></button>'));
  return {
    addReply: (text, finished) => {
      const row = document.createElement('div');
      row.replaceChildren(
        ...frag(
          '<span hidden=""></span><div data-chatgpt-assistant-response=""><h4 data-conversation-role="assistant"><span>ChatGPT said:</span></h4><div><div dir="auto"><div data-markdown-copy="contents"><div data-theme="dark"><div dir="auto" data-dil-response=""><p></p></div></div></div></div></div></div>',
        ),
      );
      const p = row.querySelector('p');
      if (p) p.textContent = text;
      const wrapper = row.querySelector('[data-chatgpt-assistant-response] > div');
      const finish = (): void => {
        wrapper?.setAttribute('data-response-body', '00000000-0000-4000-8000-000000000501');
        idle();
      };
      if (finished) finish();
      turn?.append(row);
      return {
        setText: (t) => {
          if (p) p.textContent = t;
        },
        resume: () => {
          wrapper?.removeAttribute('data-response-body');
          trailing().replaceChildren(...frag('<button type="button" aria-label="Stop" data-state="closed"></button>'));
        },
        finish,
      };
    },
    openChat: (id) => {
      history.pushState(null, '', `/c/${id}`);
      list.replaceChildren();
      turn = null;
      idle();
    },
  };
}

function begin(path: string): { a: ChatAdapter; done: Array<{ turn: number; text: string; complete: boolean }>; trace: () => string[]; page: Page } {
  load('chatgpt', 'idle', path);
  const page = livePage();
  const { a, done } = start(spec);
  return { a, done, page, trace: () => a.traceList().map((e) => e.text) };
}

async function sendOne(a: ChatAdapter, text: string): Promise<void> {
  const res = a.send(text);
  await flush();
  await tick(100);
  await expect(res).resolves.toEqual({ ok: true });
}

/** A first exchange: the reply `OLD` is written and reported. */
async function firstTurn(a: ChatAdapter, page: Page, done: unknown[]): Promise<void> {
  await sendOne(a, 'List the folder');
  const r = page.addReply(OLD, false);
  await flush();
  await tick(300);
  r.finish();
  await flush();
  expect(done).toEqual([{ turn: 1, text: OLD, complete: true }]);
}

describe('ChatGPT: a reply that shows the words of the last reply is held', () => {
  it('shows the earlier words for 800 ms, then its own: one report, with the new words, before the full wait is over', async () => {
    const { a, done, trace, page } = begin(`/c/${UUID}`);
    await firstTurn(a, page, done);
    await sendOne(a, '[galamay results]\nok');
    const r = page.addReply(OLD, true);
    await flush();
    await tick(800);
    expect(done).toHaveLength(1);
    expect(trace()).toContain('reply_held why=same_as_last');
    r.setText(NEW);
    await flush();
    // The usual rule for a text that changed: the same words for the settle time.
    await tick(REPLY_SETTLE_MS - 100);
    expect(done).toHaveLength(1);
    await tick(200);
    expect(done).toEqual([
      { turn: 1, text: OLD, complete: true },
      { turn: 2, text: NEW, complete: true },
    ]);
    // 800 + REPLY_SETTLE_MS is less than the wait for a reply the same as the last one.
    expect(800 + REPLY_SETTLE_MS).toBeLessThan(SAME_REPLY_WAIT_MS);
    await tick(30_000);
    expect(done).toHaveLength(2);
    expect(trace().filter((x) => x.startsWith('reply_reported turn=2'))).toHaveLength(1);
    expect(trace().filter((x) => x === 'reply_held why=same_as_last')).toHaveLength(1);
  });

  it('a reply that truly repeats the earlier words and never changes is reported once, after the wait, not before', async () => {
    const { a, done, trace, page } = begin(`/c/${UUID}`);
    await firstTurn(a, page, done);
    await sendOne(a, '[galamay results]\nok');
    page.addReply(OLD, true);
    await flush();
    await tick(SAME_REPLY_WAIT_MS - 100);
    expect(done).toHaveLength(1);
    expect(trace()).toContain('reply_held why=same_as_last');
    await tick(200);
    expect(done).toEqual([
      { turn: 1, text: OLD, complete: true },
      { turn: 2, text: OLD, complete: true },
    ]);
    await tick(30_000);
    expect(done).toHaveLength(2);
    const reported = trace().find((x) => x.startsWith('reply_reported turn=2')) ?? '';
    const waited = Number(/waited=(\d+)$/.exec(reported)?.[1]);
    expect(waited).toBeGreaterThanOrEqual(SAME_REPLY_WAIT_MS - 100);
    expect(waited).toBeLessThanOrEqual(SAME_REPLY_WAIT_MS + 100);
  });

  it('a reply with different words is reported at once, with no hold', async () => {
    const { a, done, trace, page } = begin(`/c/${UUID}`);
    await firstTurn(a, page, done);
    await sendOne(a, '[galamay results]\nok');
    page.addReply(NEW, true);
    await flush();
    await tick(50);
    expect(done).toEqual([
      { turn: 1, text: OLD, complete: true },
      { turn: 2, text: NEW, complete: true },
    ]);
    expect(trace().some((x) => x.startsWith('reply_held'))).toBe(false);
    expect(trace().find((x) => x.startsWith('reply_reported turn=2'))).toMatch(/waited=0$/);
  });

  it('the page then writes the real reply: it is reported when it ends, with no wait of the earlier hold', async () => {
    const { a, done, trace, page } = begin(`/c/${UUID}`);
    await firstTurn(a, page, done);
    await sendOne(a, '[galamay results]\nok');
    const r = page.addReply(OLD, true);
    await flush();
    await tick(800);
    r.resume();
    r.setText('The folder');
    await flush();
    await tick(6000);
    expect(done).toHaveLength(1);
    r.setText(NEW);
    r.finish();
    await flush();
    await tick(50);
    expect(done).toEqual([
      { turn: 1, text: OLD, complete: true },
      { turn: 2, text: NEW, complete: true },
    ]);
    expect(trace().find((x) => x.startsWith('reply_reported turn=2'))).toMatch(/waited=0$/);
  });

  it('the hold is per chat: the same words in another chat are not held', async () => {
    const { a, done, trace, page } = begin(`/c/${UUID}`);
    await firstTurn(a, page, done);
    // A second reply in this chat, so that the last turn here is not turn 1.
    await sendOne(a, '[galamay results]\nok');
    const second = page.addReply(NEW, false);
    await flush();
    await tick(300);
    second.finish();
    await flush();
    expect(done).toHaveLength(2);
    // Another chat: its first reply has the words of this chat's last one.
    page.openChat(UUID2);
    await flush();
    expect(a.chatId()).toBe(UUID2);
    await sendOne(a, 'List the folder again');
    page.addReply(NEW, true);
    await flush();
    await tick(50);
    expect(done).toHaveLength(3);
    expect(done[2]).toEqual({ turn: 1, text: NEW, complete: true });
    expect(trace().some((x) => x.startsWith('reply_held'))).toBe(false);
    expect(trace().find((x) => x.startsWith('reply_reported turn=1') && x.endsWith('waited=0'))).toBeDefined();
  });
});

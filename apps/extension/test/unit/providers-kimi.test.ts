// @vitest-environment jsdom
/**
 * Kimi, against sanitized copies of the pages recorded on 2026-12-09
 * (test/fixtures/providers/kimi). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { kimiProvider as spec } from '../../src/providers/kimi.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { chatKey } from '../../src/shared/internal.ts';
import { $, CALL, ESCAPES, UNTAGGED, flush, load, replies, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

/** A Kimi-style chat id: hex in the uuid layout, not a standard version. */
const ID = '1a2b3c4d-0000-81b9-8000-0123456789ab';
const EDITOR = '.chat-input-editor[data-lexical-editor="true"]';

/**
 * A Lexical stand-in, as recorded: an `insertText` input event is taken
 * with its line breaks (one paragraph, `<br>` between lines); the browser's
 * own insertion loses the line breaks; a paste over 4,000 bytes becomes a
 * file card and leaves the editor empty.
 */
function lexical(editor: HTMLElement, onChange: (text: string) => void): { text: () => string; seen: string[] } {
  let text = '';
  const seen: string[] = [];
  const render = (): void => {
    const p = document.createElement('p');
    if (text === '') p.append(document.createElement('br'));
    text.split('\n').forEach((line, i) => {
      if (i > 0) p.append(document.createElement('br'));
      if (line !== '') p.append(Object.assign(document.createElement('span'), { textContent: line }));
    });
    editor.replaceChildren(p);
    onChange(text);
  };
  editor.addEventListener('beforeinput', (e) => {
    seen.push(`beforeinput:${e.inputType}`);
    e.preventDefault();
    if (e.inputType === 'insertText') text = e.data ?? '';
    else if (e.inputType === 'deleteContentBackward') text = '';
    render();
  });
  editor.addEventListener('paste', (e) => {
    seen.push('paste');
    e.preventDefault();
    const pasted = e.clipboardData?.getData('text/plain') ?? '';
    if (new TextEncoder().encode(pasted).length > 4000) return;
    text = pasted;
    render();
  });
  const exec = (cmd: string, _ui?: boolean, value?: string): boolean => {
    seen.push(cmd);
    if (cmd === 'insertText') text = (value ?? '').replace(/\n/g, '');
    else if (cmd === 'delete') text = '';
    else return false;
    render();
    return true;
  };
  Object.defineProperty(document, 'execCommand', { value: exec, configurable: true });
  return { text: () => text, seen };
}

/** The page as it behaves live: the control follows the editor, and a click on it adds the turn. */
function livePage(): { sent: string[]; seen: string[] } {
  const sent: string[] = [];
  const control = $('.send-button-container');
  const ed = lexical($(EDITOR), (text) => {
    control.className = text.trim() === '' ? 'send-button-container disabled' : 'send-button-container';
  });
  control.addEventListener('click', () => {
    if (control.classList.contains('disabled')) return;
    const text = ed.text();
    sent.push(text);
    let main = document.querySelector('.chat-detail-main');
    if (main === null) {
      main = Object.assign(document.createElement('div'), { className: 'chat-detail-main' });
      document.body.prepend(main);
    }
    const turn = Object.assign(document.createElement('div'), { className: 'segment segment-user' });
    turn.append(Object.assign(document.createElement('span'), { className: 'user-content__text', textContent: text }));
    main.append(turn);
    $(EDITOR).dispatchEvent(new InputEvent('beforeinput', { inputType: 'deleteContentBackward', bubbles: true, cancelable: true }));
    control.className = 'send-button-container loading';
  });
  return { sent, seen: ed.seen };
}

describe('Kimi', () => {
  it('is served on www.kimi.ai only, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://www.kimi.ai']);
    expect(spec.matches).toEqual(['https://www.kimi.ai/*']);
  });

  it.each([
    ['/', null, true],
    [`/chat/${ID}`, ID, true],
    [`/chat/${ID}?chat_enter_method=home`, ID, true],
    // The pending id the page shows first is not hex: no chat id yet, the same conversation.
    ['/chat/pa1b2c3d-0000-4000-8000-0123456789ab', null, true],
    ['/settings', null, false],
    ['/kimiplus', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('kimi', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new chat is ready without a scroller; stop is busy; finished is ready', () => {
    load('kimi', 'idle', '/');
    const idle = start(spec).a;
    expect(document.querySelector(spec.messageList)).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('kimi', 'streaming', `/chat/${ID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('kimi', 'finished-galamay', `/chat/${ID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('reads the galamay block exactly; the tag comes from the class; the thinking flow is never read', () => {
    load('kimi', 'finished-galamay', `/chat/${ID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check with its paragraphs, and an untagged block (language-plain) exactly', () => {
    load('kimi', 'finished-plain', `/chat/${ID}`);
    expect(replies(spec)).toEqual([`Here is the requested JSON payload.\n\nIt is kept exactly.\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\nDone.`, UNTAGGED]);
  });

  it('user turns are told from replies; the user text keeps its line breaks', () => {
    load('kimi', 'finished-plain', `/chat/${ID}`);
    expect(document.querySelectorAll(spec.userMessage)).toHaveLength(2);
    expect(document.querySelectorAll(spec.assistantMessage)).toHaveLength(2);
    expect(document.querySelectorAll(spec.userMessage)[1]?.querySelector('.user-content__text')?.textContent).toBe(
      'Repeat these three lines back to me exactly, inside a code block:\nalpha\n[galamay results]\nomega',
    );
  });

  it('a reply ends once the control leaves "stop" and the text was quiet for 0.5 s', async () => {
    load('kimi', 'streaming', `/chat/${ID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const md = document.querySelector('.segment-assistant .markdown');
    if (!md) throw new Error('fixture without reply');
    md.replaceChildren(Object.assign(document.createElement('div'), { className: 'paragraph', textContent: 'Here is the whole answer.' }));
    await flush();
    await vi.advanceTimersByTimeAsync(2000);
    expect(done).toEqual([]);
    $('.send-button-container').className = 'send-button-container disabled';
    await flush();
    await vi.advanceTimersByTimeAsync(499);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('Galamay types with an insertText input event, line breaks kept, and clicks the control; never the browser insertion', async () => {
    load('kimi', 'idle', '/');
    const page = livePage();
    const { a, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\nlast`;
    const res = a.send(text);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(page.sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect(page.seen).toContain('beforeinput:insertText');
    expect(page.seen).not.toContain('insertText');
    expect(page.seen).not.toContain('paste');
  });

  it('a long text is never pasted: if the input event does not take it, nothing is sent', async () => {
    load('kimi', 'idle', '/');
    const page = livePage();
    // The editor ignores input events this time.
    $(EDITOR).addEventListener('beforeinput', (e) => e.stopImmediatePropagation(), { capture: true });
    const { a } = start(spec);
    const res = await a.send(`[galamay results]\n${'x'.repeat(5000)}`);
    expect(res).toEqual({ ok: false, error: 'not_inserted' });
    expect(page.sent).toEqual([]);
    expect(page.seen).not.toContain('paste');
  });

  it("the user's own message gets the instruction block in front, as text, and counts as delivered", async () => {
    load('kimi', 'idle', '/');
    const page = livePage();
    const users: Array<[string, number]> = [];
    const a = new ChatAdapter(spec, window, { onUserMessage: (t, turn) => users.push([t, turn]) }, { isTrusted: () => true });
    a.start();
    const block = ['[galamay instructions]', 'Use tools.', '[/galamay instructions]'].join('\n');
    a.holdInstructions(block);
    $(EDITOR).dispatchEvent(new InputEvent('beforeinput', { inputType: 'insertText', data: 'List my downloads', bubbles: true, cancelable: true }));
    $('.send-button-container').dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(1100);
    expect(page.sent).toEqual([`${block}\n\nList my downloads`]);
    expect(users).toEqual([['List my downloads', 1]]);
    expect(a.gate.pending(null)).toBeNull();
    a.dispose();
  });
});

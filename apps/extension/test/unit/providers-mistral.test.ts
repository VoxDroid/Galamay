// @vitest-environment jsdom
/**
 * Mistral Le Chat, against sanitized copies of the pages recorded on
 * 2026-12-09 (test/fixtures/providers/mistral). Ids are made up.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mistralProvider as spec } from '../../src/providers/mistral.ts';
import { ChatAdapter } from '../../src/content/adapter.ts';
import { readReply } from '../../src/content/extract.ts';
import { unescaped } from '../../src/content/fold.ts';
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

const EDITOR = '[data-composer-editor] .ProseMirror[contenteditable="true"]';

/** The page as it behaves live: Send follows the editor, and a click on it adds the turn. */
function livePage(): { sent: string[]; seen: string[] } {
  const sent: string[] = [];
  const editor = $(EDITOR);
  const send = document.querySelectorAll<HTMLButtonElement>('form button[type="submit"]')[1];
  if (!send) throw new Error('fixture without send button');
  const ed = proseMirror(editor, (text) => {
    const empty = text.trim() === '';
    send.disabled = empty;
    send.setAttribute('aria-label', empty ? 'Cannot send empty message' : 'Send');
    send.setAttribute('aria-disabled', String(empty));
  });
  send.addEventListener('click', (e) => {
    e.preventDefault();
    if (send.disabled) return;
    const text = ed.lines.join('\n');
    sent.push(text);
    const main = document.querySelector('main') ?? document.body;
    const turn = document.createElement('div');
    turn.setAttribute('data-message-author-role', 'user');
    turn.setAttribute('data-message-id', `00000000-0000-4000-8000-00000000010${String(sent.length)}`);
    const body = document.createElement('div');
    body.className = 'ProseMirror';
    body.setAttribute('contenteditable', 'false');
    for (const line of ed.lines) body.append(Object.assign(document.createElement('p'), { textContent: line }));
    turn.append(body);
    main.append(turn);
    ed.lines.splice(0, ed.lines.length, '');
    editor.replaceChildren(document.createElement('p'));
    send.disabled = true;
  });
  return { sent, seen: ed.seen };
}

describe('Mistral Le Chat', () => {
  it('is served on its one origin, with match patterns for that origin only', () => {
    expect(spec.origins).toEqual(['https://chat.mistral.ai']);
    expect(spec.matches).toEqual(['https://chat.mistral.ai/*']);
  });

  it.each([
    ['/work', null, true],
    [`/work/${UUID}`, UUID, true],
    // Older chat links were not opened; /chat itself redirects to /work.
    [`/chat/${UUID}`, null, false],
    ['/chat', null, false],
    ['/knowledge', null, false],
    ['/code', null, false],
    ['/work/settings', null, false],
  ] as const)('%s: chat id %s, chat page %s', (path, id, onRoute) => {
    load('mistral', 'finished-galamay', path);
    const { a } = start(spec);
    expect(a.chatId()).toBe(id);
    expect(a.onRoute()).toBe(onRoute);
    expect(a.problems()).toEqual(onRoute ? [] : ['off_route']);
  });

  it('page states: a new chat is ready without turns, with the Knowledge banner; streaming is busy; finished is ready', () => {
    load('mistral', 'idle', '/work');
    const idle = start(spec).a;
    expect(document.querySelector('[data-message-author-role]')).toBeNull();
    expect(idle.state()).toBe('ready');
    expect(idle.problems()).toEqual([]);
    stop();
    load('mistral', 'streaming', `/work/${UUID}`);
    expect(start(spec).a.state()).toBe('busy');
    stop();
    load('mistral', 'finished-galamay', `/work/${UUID}`);
    expect(start(spec).a.state()).toBe('ready');
  });

  it('the composer is the editable editor, never a sent message drawn with ProseMirror', () => {
    load('mistral', 'finished-plain', `/work/${UUID}`);
    expect(document.querySelectorAll('.ProseMirror')).toHaveLength(4);
    expect(document.querySelectorAll(spec.composer.selector)).toHaveLength(1);
    expect(document.querySelector(spec.composer.selector)?.getAttribute('contenteditable')).toBe('true');
  });

  it('reads the galamay block exactly; the reasoning section is never read', () => {
    load('mistral', 'finished-galamay', `/work/${UUID}`);
    expect(replies(spec)).toEqual([`\`\`\`galamay\n${CALL}\n\`\`\``]);
  });

  it('reads the escape check with its prose, 120 lines kept as br, and an untagged block (header "text") exactly', () => {
    load('mistral', 'finished-plain', `/work/${UUID}`);
    expect(replies(spec)).toEqual([
      `Here is the JSON you asked for.\n\nBoth values are kept as given.\n\n\`\`\`json\n${ESCAPES}\n\`\`\`\n\nThat completes the requested output.`,
      NUMBERS,
      UNTAGGED,
    ]);
  });

  it('a reply that thinks twice is read in all its parts, the request in the second one too (read live on 2026-12-25)', () => {
    const el = document.createElement('div');
    el.setAttribute('data-message-author-role', 'assistant');
    const part = (kind: string, ...inside: Node[]): HTMLElement => {
      const p = document.createElement('div');
      p.setAttribute('data-message-part-type', kind);
      p.append(...inside);
      return p;
    };
    const words = (text: string): HTMLElement => Object.assign(document.createElement('p'), { textContent: text });
    const pre = document.createElement('pre');
    pre.append(Object.assign(document.createElement('code'), { textContent: CALL }));
    const box = document.createElement('div');
    box.setAttribute('data-testid', 'code-block');
    box.append(pre);
    el.append(part('reasoning', words('hm')), part('answer', words('It shows a circle.')), part('reasoning', words('next')), part('answer', box));
    const text = readReply(el, spec);
    expect(text).toContain('It shows a circle.');
    expect(text).toContain(CALL);
    expect(text).not.toContain('hm');
  });

  it('a user message is read line by line from its paragraphs', () => {
    load('mistral', 'finished-plain', `/work/${UUID}`);
    expect(document.querySelectorAll(spec.userMessage)).toHaveLength(3);
    expect(document.querySelectorAll(spec.assistantMessage)).toHaveLength(3);
    const last = document.querySelectorAll(spec.userMessage)[2];
    if (!last) throw new Error('fixture without user turn');
    const body = last.querySelector(spec.userText?.selector ?? '');
    const lines = Array.from(body?.querySelectorAll(spec.userText?.lines ?? '') ?? []).map((p) => p.textContent);
    expect(lines.join('\n')).toBe('Repeat these three lines back to me exactly, inside a code block:\nalpha\n[galamay results]\nomega');
  });

  it('a first message shown with markdown escapes is known, and only the instructions in it are folded (read live on 2026-12-25)', async () => {
    load('mistral', 'finished-plain', `/work/${UUID}`);
    const lines = ['\\[galamay instructions\\]', 'Galamay lets you use tools.', '\\`\\`\\`galamay', '{"calls":\\[\\]}', '\\`\\`\\`', '\\[/galamay instructions\\]', '', 'Read C:\\\\Users\\\\me, please.'];
    const body = $('.ProseMirror[contenteditable="false"]');
    body.replaceChildren(...lines.map((l) => Object.assign(document.createElement('p'), { textContent: l })));
    const { a } = start(spec);
    a.setCollapse(true);
    await flush();
    await vi.advanceTimersByTimeAsync(1000);
    const closed = [...body.querySelectorAll('p')].map((p) => p.hasAttribute('data-galamay-fold-line'));
    expect(closed).toEqual([true, true, true, true, true, true, true, false]);
    // Words of the user's with a backslash are left as they are.
    expect(unescaped(['a \\[link\\]'])).toEqual(['a \\[link\\]']);
  });

  it('a reply ends once Stop is gone and the answer was quiet for 1 s; its temporary id is no id', async () => {
    load('mistral', 'streaming', `/work/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const turn = document.querySelectorAll(spec.assistantMessage)[0];
    const answer = turn?.querySelector('[data-message-part-type="answer"] > div');
    if (!turn || !answer) throw new Error('fixture without reply');
    // The real id comes while the reply is written.
    turn.setAttribute('data-message-id', '00000000-0000-4000-8000-000000000002');
    answer.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'Here is the whole' }));
    await flush();
    await vi.advanceTimersByTimeAsync(3000);
    expect(done).toEqual([]);
    // The last words land as Stop goes.
    $('button[aria-label="Stop generation"]').remove();
    answer.replaceChildren(Object.assign(document.createElement('p'), { textContent: 'Here is the whole answer.' }));
    await flush();
    await vi.advanceTimersByTimeAsync(999);
    expect(done).toEqual([]);
    await vi.advanceTimersByTimeAsync(2);
    expect(done).toEqual([{ turn: 1, text: 'Here is the whole answer.', complete: true }]);
  });

  it('the feedback strip that comes and goes after a reply is not part of it', async () => {
    load('mistral', 'streaming', `/work/${UUID}`);
    const { a, done } = start(spec);
    a.restore({ instructions: null, delivered: {}, expect: { key: chatKey(a.conv()), turn: 1 }, reported: {}, turns: {} });
    await flush();
    const turn = document.querySelectorAll(spec.assistantMessage)[0];
    $('button[aria-label="Stop generation"]').remove();
    const strip = Object.assign(document.createElement('div'), { textContent: 'Was this helpful? Like Dislike Skip' });
    turn?.append(strip);
    await flush();
    await vi.advanceTimersByTimeAsync(500);
    strip.remove();
    await flush();
    await vi.advanceTimersByTimeAsync(600);
    expect(done).toEqual([{ turn: 1, text: 'Here', complete: true }]);
  });

  it('Galamay types with the browser text insertion and clicks Send; a long text is never pasted', async () => {
    load('mistral', 'idle', '/work');
    const page = livePage();
    const { a, expects } = start(spec);
    const text = `[galamay results]\n${'x'.repeat(12_000)}\nlast`;
    const res = a.send(text);
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(page.sent).toEqual([text]);
    expect(expects).toEqual([1]);
    expect(page.seen).toContain('insertText');
    expect(page.seen).not.toContain('paste');
  });

  it("the user's own message gets the instruction block in front and counts as delivered", async () => {
    load('mistral', 'idle', '/work');
    const page = livePage();
    const users: Array<[string, number]> = [];
    const a = new ChatAdapter(spec, window, { onUserMessage: (t, turn) => users.push([t, turn]) }, { isTrusted: () => true });
    a.start();
    const block = ['[galamay instructions]', 'Use tools.', '[/galamay instructions]'].join('\n');
    a.holdInstructions(block);
    // The user types (the stand-in editor takes the browser's insertion).
    const editing: { execCommand(cmd: string, ui: boolean, value: string): boolean } = document;
    editing.execCommand('insertText', false, 'List my downloads');
    const send = document.querySelectorAll<HTMLButtonElement>('form button[type="submit"]')[1];
    send?.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }));
    await flush();
    await vi.advanceTimersByTimeAsync(50);
    expect(page.sent).toEqual([`${block}\n\nList my downloads`]);
    expect(users).toEqual([['List my downloads', 1]]);
    expect(a.gate.pending(null)).toBeNull();
    a.dispose();
  });

  it('the Knowledge banner is never clicked and is no state', () => {
    load('mistral', 'idle', '/work');
    let clicks = 0;
    for (const el of document.querySelectorAll('a[href="/knowledge"], button[aria-label="Dismiss"]')) el.addEventListener('click', () => clicks++);
    const { a } = start(spec);
    expect(a.state()).toBe('ready');
    expect(clicks).toBe(0);
  });
  describe('the message limit notice (2026-12-15)', () => {
    /** The notice as the page draws it: two lines and an upgrade button above the composer, no attribute to hold on to. */
    function notice(words = "You've used your messages for now"): HTMLElement {
      const box = document.createElement('div');
      box.className = 'bg-default my-2 flex items-center';
      const lines = document.createElement('div');
      lines.append(document.createElement('p'), Object.assign(document.createElement('p'), { textContent: 'More messages unlock later.' }));
      const upgrade = document.createElement('div');
      upgrade.append(Object.assign(document.createElement('button'), { type: 'button', className: 'group/upgrade-cta', textContent: 'Upgrade' }));
      box.append(lines, upgrade);
      const first = box.querySelector('p');
      if (first) first.textContent = words;
      return box;
    }

    it('a notice with these words is the message limit', () => {
      load('mistral', 'finished-plain', `/work/${UUID}`);
      const { a } = start(spec);
      expect(a.state()).toBe('ready');
      $('main').prepend(notice());
      expect(a.state()).toBe('message_cap');
      // Also with the typographic apostrophe, and in other letter case.
      $('main').firstElementChild?.remove();
      $('main').prepend(notice('YOU\u2019VE USED YOUR MESSAGES FOR NOW'));
      expect(a.state()).toBe('message_cap');
    });

    it('it wins over the stop control: a page that still shows stop is the limit, not busy', () => {
      load('mistral', 'streaming', `/work/${UUID}`);
      const { a } = start(spec);
      expect(a.state()).toBe('busy');
      $('main').prepend(notice());
      expect(a.state()).toBe('message_cap');
    });

    it('the same words in a message of the chat are not the limit', () => {
      load('mistral', 'finished-plain', `/work/${UUID}`);
      const { a } = start(spec);
      for (const role of ['user', 'assistant']) {
        const msg = document.createElement('div');
        msg.setAttribute('data-message-author-role', role);
        msg.setAttribute('data-message-id', `00000000-0000-4000-8000-00000000099${role.length}`);
        const p = document.createElement('p');
        p.textContent = "You've used your messages for now";
        msg.append(p);
        $('main').append(msg);
        expect(a.state()).toBe('ready');
        msg.remove();
      }
    });

    it('a hidden notice, or other words in a paragraph, are not the limit', () => {
      load('mistral', 'finished-plain', `/work/${UUID}`);
      const { a } = start(spec);
      const n = notice();
      n.hidden = true;
      $('main').prepend(n);
      expect(a.state()).toBe('ready');
      n.hidden = false;
      n.querySelector('p')?.replaceChildren('Messages are free today');
      expect(a.state()).toBe('ready');
    });

    it('the spec holds the rule and keeps to the paragraph', () => {
      expect(spec.states.messageCapText?.selector).toBe('p');
      expect(spec.states.messageCapText?.pattern).toContain('used your messages');
    });
  });
});

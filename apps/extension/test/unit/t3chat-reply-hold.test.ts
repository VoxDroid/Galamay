// @vitest-environment jsdom
/**
 * T3 Chat (2026-12-15):
 * - a reply has no done marker, so the stop control alone says it is over; a
 *   reply whose code box exists but holds no code yet (a highlighter draws the
 *   code a moment later) is not reported until the code is there;
 * - the user's own text is drawn as markdown (paragraphs, a code box with its
 *   label, lists with no markers), and Galamay's first message, with the
 *   instruction block in front, is taken as the one sent by the normal rule.
 * The page is made by hand in the shape of a saved page, with made-up words.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { t3ChatProvider as spec } from '../../src/providers/t3chat.ts';
import { ChatAdapter, REPLY_SETTLE_MS, type Reply } from '../../src/content/adapter.ts';
import { $, UUID, flush, load } from './provider-fixtures.ts';

const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/work"}}]}';
const BLOCK = [
  '[galamay instructions]',
  'Galamay is connected to this chat.',
  '',
  'To call tools, write one code block tagged galamay, like this:',
  '',
  '```galamay',
  CALL,
  '```',
  '',
  '- "calls" holds 1 to 50 calls.',
  '- Use a forward slash in every path you write.',
  '',
  'Tools:',
  '- fs.list(path: path): List a folder.',
  '[/galamay instructions]',
].join('\n');

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
  history.replaceState(null, '', '/');
});

let adapter: ChatAdapter | null = null;

function frag(html: string): Node[] {
  const body = new DOMParser().parseFromString(html, 'text/html').body;
  return Array.from(body.childNodes).map((n) => document.importNode(n, true));
}
const box = (): HTMLTextAreaElement => $('textarea#chat-input') as HTMLTextAreaElement;
const actions = (): HTMLElement => $('#chat-input-form [aria-label="Message actions"] > div');
const tick = async (ms: number): Promise<void> => {
  await vi.advanceTimersByTimeAsync(ms);
};

function submitButton(label: string): void {
  actions().replaceChildren(...frag(`<button type="submit" aria-label="${label}"${label === 'Send message' ? '' : ' disabled=""'}></button>`));
}

/** The site's code box: a label, buttons, and the highlighted code (`code` empty until it is drawn). */
function codeBox(code: string | null): HTMLElement {
  const wrap = document.createElement('div');
  wrap.className = 'group';
  wrap.replaceChildren(
    ...frag(
      '<div class="relative mt-2 flex"><div class="absolute inset-x-0 top-0"><span data-language-id="galamay">galamay</span><div><button type="button" aria-label="Download code"></button></div></div><div class="sticky"><button type="button" aria-label="Copy code to clipboard"></button></div><div class="-mb-1.5"></div><div class="shiki not-prose"><pre class="shiki"><code></code></pre></div></div>',
    ),
  );
  if (code !== null) fillCode(wrap, code);
  return wrap;
}

function fillCode(root: Element, code: string): void {
  const el = root.querySelector('pre > code');
  if (el === null) return;
  el.replaceChildren(
    ...code.split('\n').map((l) => {
      const line = document.createElement('span');
      line.className = 'line';
      line.append(Object.assign(document.createElement('span'), { textContent: l }));
      return line;
    }),
    Object.assign(document.createElement('span'), { className: 'line' }),
  );
}

/** The text as the site draws the user's own message: paragraphs (br for line breaks), a code box, lists with no markers. */
function drawUser(text: string): HTMLElement {
  const prose = document.createElement('div');
  prose.className = 'prose';
  const blocks = text.split(/\n\n+/);
  let i = 0;
  while (i < blocks.length) {
    const b = blocks[i] ?? '';
    i++;
    if (b.startsWith('```')) {
      // A fenced block may hold no blank line here: it is one block.
      const lines = b.split('\n');
      prose.append(codeBox(lines.slice(1, -1).join('\n')));
    } else if (b.startsWith('- ')) {
      const ul = document.createElement('ul');
      for (const l of b.split('\n')) ul.append(Object.assign(document.createElement('li'), { textContent: l.replace(/^- /, '') }));
      prose.append(ul);
    } else {
      const p = document.createElement('p');
      b.split('\n').forEach((l, n) => {
        if (n > 0) p.append(document.createElement('br'));
        p.append(l);
      });
      prose.append(p);
    }
  }
  const row = document.createElement('div');
  row.replaceChildren(...frag('<div role="article" aria-label="Your message"><h2 class="sr-only">Your message</h2><form></form></div>'));
  row.querySelector('form')?.append(prose);
  return row;
}

let rows = 0;

interface Page {
  sent: string[];
  reply: () => { fill: (code: string) => void; stop: () => void; row: HTMLElement };
}

/** The page as it behaves live: Enter or Send adds the user's row, the id comes into the address, Cancel shows. */
function livePage(): Page {
  const sent: string[] = [];
  rows = 0;
  box().addEventListener('input', () => submitButton(box().value.trim() === '' ? 'Message requires text' : 'Send message'));
  const submit = (e?: Event): void => {
    e?.preventDefault();
    if (document.querySelector('button[aria-label="Send message"]') === null) return;
    const text = box().value;
    sent.push(text);
    const log = $('#chat-scroll-container > div[role="log"]');
    if (sent.length === 1) log.replaceChildren(...frag('<h1 class="sr-only">Chat messages</h1>'));
    const row = document.createElement('div');
    row.setAttribute('data-message-id', `bbbbbbbb-0000-4000-8000-0000000001${String(rows++).padStart(2, '0')}`);
    row.append(...Array.from(drawUser(text).childNodes));
    log.append(row);
    box().value = '';
    actions().replaceChildren(...frag('<button type="button" aria-label="Cancel message"></button>'));
    history.pushState(null, '', `/chat/${UUID}`);
  };
  $('#chat-input-form').addEventListener('submit', submit);
  actions().addEventListener('click', (e) => {
    if (e.target instanceof Element && e.target.closest('button[type="submit"]')) submit(e);
  });
  return {
    sent,
    reply: () => {
      const log = $('#chat-scroll-container div[role="log"]');
      const row = document.createElement('div');
      row.setAttribute('data-message-id', `bbbbbbbb-0000-4000-8000-0000000001${String(rows++).padStart(2, '0')}`);
      row.replaceChildren(...frag('<div><h2 class="sr-only">Assistant reply</h2><div role="article" aria-label="Assistant message" class="prose"></div></div>'));
      row.querySelector('[role="article"]')?.append(codeBox(''));
      log.append(row);
      return {
        row,
        fill: (code) => fillCode(row, code),
        stop: () => actions().replaceChildren(...frag('<button type="submit" aria-label="Message requires text" disabled=""></button>')),
      };
    },
  };
}

function begin(): { a: ChatAdapter; done: Reply[]; users: Array<[string, number]>; trace: () => string[] } {
  load('t3chat', 'idle', '/');
  const done: Reply[] = [];
  const users: Array<[string, number]> = [];
  const a = new ChatAdapter(spec, window, { onDone: (d) => done.push(d), onUserMessage: (t, turn) => users.push([t, turn]) });
  adapter = a;
  a.start();
  return { a, done, users, trace: () => a.traceList().map((e) => e.text) };
}

describe('T3 Chat: a reply with a code box that holds no code yet', () => {
  it('Cancel goes, the box is empty, the code is drawn 2 s later: one reply, with the whole call', async () => {
    const { a, done, trace } = begin();
    const page = livePage();
    const res = a.send('[galamay results]\nok');
    await flush();
    await tick(100);
    await expect(res).resolves.toEqual({ ok: true });
    const r = page.reply();
    await flush();
    await tick(500);
    r.stop();
    await flush();
    await tick(2000);
    expect(done).toEqual([]);
    expect(trace()).toContain('reply_held why=empty_block');
    r.fill(CALL);
    await flush();
    await tick(REPLY_SETTLE_MS - 100);
    expect(done).toEqual([]);
    await tick(300);
    expect(done).toEqual([{ turn: 1, text: `\`\`\`galamay\n${CALL}\n\`\`\``, complete: true }]);
    await tick(30_000);
    expect(done).toHaveLength(1);
    expect(trace().filter((x) => x.startsWith('reply_reported'))).toHaveLength(1);
    // The site has no done marker: none is noted.
    expect(trace().some((x) => x.startsWith('done_marker'))).toBe(false);
  });

  it('a reply whose code was there from the start is reported after the settle time alone', async () => {
    const { a, done, trace } = begin();
    const page = livePage();
    const res = a.send('[galamay results]\nok');
    await flush();
    await tick(100);
    await expect(res).resolves.toEqual({ ok: true });
    const r = page.reply();
    r.fill(CALL);
    await flush();
    await tick(300);
    r.stop();
    await flush();
    await tick(spec.settleMs - 50);
    expect(done).toEqual([]);
    await tick(100);
    expect(done).toHaveLength(1);
    expect(trace().some((x) => x.startsWith('reply_held'))).toBe(false);
  });
});

describe('T3 Chat: the user text is drawn as markdown', () => {
  it('the first message with the instruction block is claimed by the normal rule (exact), not the tolerant one', async () => {
    const { a, users, trace } = begin();
    livePage();
    a.holdInstructions(BLOCK);
    const res = a.say('Count the boxes\nin the garden');
    await flush();
    await tick(100);
    await expect(res).resolves.toEqual({ ok: true });
    expect(trace()).toContain('user_claimed how=say turn=1 match=exact');
    expect(users).toEqual([['Count the boxes\nin the garden', 1]]);
  });

  it("the drawn text reads back as markdown, with the fence and its language", async () => {
    const { a } = begin();
    livePage();
    a.holdInstructions(BLOCK);
    const res = a.say('Words');
    await flush();
    await tick(100);
    await expect(res).resolves.toEqual({ ok: true });
    const row = $('[data-message-id]');
    const read = (a as unknown as { userTextOf(el: Element): string }).userTextOf(row);
    expect(read.startsWith('[galamay instructions]')).toBe(true);
    expect(read).toContain(`\`\`\`galamay\n${CALL}\n\`\`\``);
    expect(read.endsWith('Words')).toBe(true);
  });

  it('the spec reads the text as markdown, by letters, and every child of the text is a line of the fold', () => {
    expect(spec.userText?.markdown).toBe(true);
    expect(spec.ownTextMatch).toBe('letters');
    expect(spec.fold?.lines).toBe(':scope > *');
  });
});

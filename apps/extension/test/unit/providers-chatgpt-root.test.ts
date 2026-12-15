// @vitest-environment jsdom
/**
 * ChatGPT keeps the page left behind alive in the document (2026-12-15): two
 * `div[data-app-shell-active-page]`, "true" the one shown and "false" the kept
 * one with `display: none` wrappers, each with its own message box and old
 * messages. Galamay looks only inside the one shown (`root`). The page here
 * is written by hand in that shape (the saved page was read for structure
 * only).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ChatAdapter, type Reply } from '../../src/content/adapter.ts';
import { chatGptProvider } from '../../src/providers/chatgpt.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { answerFrom } from '../../src/shared/probe.ts';

const ATTR = 'data-app-shell-active-page';
const OLD_UUID = '66666666-7777-4888-8999-aaaaaaaaaaaa';

function turn(user: string, reply: string): HTMLElement {
  const t = document.createElement('div');
  t.setAttribute('data-virtualized-turn', '');
  const u = document.createElement('div');
  u.setAttribute('data-user-message-bubble', '');
  const text = document.createElement('div');
  text.setAttribute('dir', 'auto');
  text.textContent = user;
  u.append(text);
  t.append(u, replyEl(reply, true));
  return t;
}

function replyEl(text: string, done: boolean): HTMLElement {
  const r = document.createElement('div');
  r.setAttribute('data-chatgpt-assistant-response', '');
  const body = document.createElement('div');
  body.setAttribute('data-dil-response', '');
  const p = document.createElement('p');
  p.textContent = text;
  body.append(p);
  r.append(body);
  if (done) {
    const d = document.createElement('div');
    d.setAttribute('data-response-body', '');
    r.append(d);
  }
  return r;
}

interface Shell {
  page(which: 'old' | 'new'): HTMLElement;
  main(which: 'old' | 'new'): HTMLElement;
  editor(which: 'old' | 'new'): HTMLElement;
  /** Makes `which` the page shown. */
  show(which: 'old' | 'new'): void;
}

/** The sidebar, the kept page first (hidden, with an old chat), then the page shown (a new chat). */
function build(withAttribute = true): Shell {
  document.body.replaceChildren();
  const aside = document.createElement('aside');
  const side = document.createElement('button');
  side.setAttribute('aria-label', 'New chat');
  aside.append(side);
  const mk = (id: string, hidden: boolean): HTMLElement => {
    const page = document.createElement('div');
    page.id = id;
    page.className = 'contents';
    let inner: HTMLElement = page;
    if (hidden) {
      const wrap = document.createElement('div');
      wrap.style.display = 'none';
      page.append(wrap);
      inner = wrap;
    }
    const main = document.createElement('main');
    const form = document.createElement('form');
    form.setAttribute('data-chatgpt-composer', '');
    const ed = document.createElement('div');
    ed.className = 'ProseMirror';
    ed.setAttribute('contenteditable', 'true');
    ed.setAttribute('role', 'textbox');
    ed.append(document.createElement('p'));
    form.append(ed);
    inner.append(main, form);
    return page;
  };
  const old = mk('old', true);
  const fresh = mk('new', false);
  document.body.append(aside, old, fresh);
  const sh: Shell = {
    page: (w) => document.getElementById(w) as HTMLElement,
    main: (w) => sh.page(w).querySelector('main') as HTMLElement,
    editor: (w) => sh.page(w).querySelector('.ProseMirror') as HTMLElement,
    show: (w) => {
      const other = w === 'old' ? 'new' : 'old';
      sh.page(other).setAttribute(ATTR, 'false');
      sh.page(w).setAttribute(ATTR, 'true');
      const wrap = sh.page(w).firstElementChild as HTMLElement;
      if (wrap.tagName === 'DIV' && wrap.style.display === 'none') wrap.style.display = '';
      const away = sh.page(other).firstElementChild as HTMLElement;
      if (away.tagName === 'DIV') away.style.display = 'none';
    },
  };
  if (withAttribute) {
    old.setAttribute(ATTR, 'false');
    fresh.setAttribute(ATTR, 'true');
  }
  sh.main('old').append(turn('An older question from the kept page.', 'An older answer from the kept page.'));
  history.replaceState(null, '', '/');
  return sh;
}

/**
 * The page's editors and send: the browser's text insertion goes to the box
 * the adapter selected, a send button appears in that box's form, and a click
 * draws the message in the `main` of that box's page and empties the box.
 */
function pageBehaviour(onSend: (el: HTMLElement) => void): void {
  Object.defineProperty(document, 'execCommand', {
    configurable: true,
    value: (cmd: string, _ui?: boolean, value?: string): boolean => {
      const node = window.getSelection()?.anchorNode;
      const ed = (node instanceof Element ? node : node?.parentElement)?.closest<HTMLElement>('.ProseMirror');
      if (!ed) return false;
      const p = document.createElement('p');
      if (cmd === 'insertText' && value) p.textContent = value;
      else if (cmd === 'delete') p.append(document.createElement('br'));
      else return false;
      ed.replaceChildren(p);
      const form = ed.closest('form') as HTMLFormElement;
      form.querySelector('button[type="submit"]')?.remove();
      if (cmd === 'insertText') {
        const b = document.createElement('button');
        b.type = 'submit';
        b.addEventListener('click', (e) => {
          e.preventDefault();
          const turnEl = document.createElement('div');
          turnEl.setAttribute('data-virtualized-turn', '');
          const u = document.createElement('div');
          u.setAttribute('data-user-message-bubble', '');
          const t = document.createElement('div');
          t.setAttribute('dir', 'auto');
          t.textContent = ed.textContent;
          u.append(t);
          turnEl.append(u);
          ed.closest('div[id]')?.querySelector('main')?.append(turnEl);
          ed.replaceChildren(document.createElement('p'));
          b.remove();
          onSend(turnEl);
        });
        form.append(b);
      }
      return true;
    },
  });
}

interface Rec {
  users: Array<[string, number]>;
  expects: number[];
  done: Reply[];
}

let adapter: ChatAdapter | null = null;

function start(spec: ProviderSpec = chatGptProvider): { a: ChatAdapter; r: Rec } {
  const r: Rec = { users: [], expects: [], done: [] };
  const a = new ChatAdapter(spec, window, {
    onUserMessage: (t, n) => r.users.push([t, n]),
    onExpect: (n) => r.expects.push(n),
    onDone: (d) => r.done.push(d),
  });
  a.start();
  adapter = a;
  return { a, r };
}

const flush = async (): Promise<void> => {
  await vi.advanceTimersByTimeAsync(20);
};

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  adapter?.dispose();
  adapter = null;
  Reflect.deleteProperty(document, 'execCommand');
  vi.useRealTimers();
});

const found = (a: ChatAdapter, name: string): number => a.probe().checks.find((c) => c.name === name)?.found ?? -1;

describe('ChatGPT: only the page shown is looked at', () => {
  it('the probe finds one message box and counts only the messages of the page shown', () => {
    const sh = build();
    sh.main('new').append(turn('A new question.', 'A new answer.'), turn('Another question.', 'Another answer.'));
    const { a } = start();
    expect(found(a, 'composer')).toBe(1);
    expect(found(a, 'user_message')).toBe(2);
    expect(found(a, 'assistant_message')).toBe(2);
    expect(answerFrom(a.probe()).ok).toBe(true);
    // The kept page alone would have been found twice over.
    expect(document.querySelectorAll('form[data-chatgpt-composer]')).toHaveLength(2);
    expect(document.querySelectorAll('[data-user-message-bubble]')).toHaveLength(3);
  });

  it('types into the message box shown, reads it back there, and the kept box stays empty', async () => {
    const sh = build();
    pageBehaviour(() => undefined);
    const { a, r } = start();
    const res = a.send('Hello there from Galamay.', 'k1');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(sh.editor('new').textContent).toBe('');
    expect(sh.editor('old').textContent).toBe('');
    expect(sh.main('new').textContent).toContain('Hello there from Galamay.');
    expect(sh.main('old').textContent).not.toContain('Hello there');
    // Galamay's own text, seen sent: a reply is awaited, no user message reported.
    expect(r.expects).toEqual([1]);
    expect(r.users).toEqual([]);
  });

  it('the turn counts only the shown page\'s replies, and the kept page\'s old messages are never reported', async () => {
    const sh = build();
    pageBehaviour((user) => {
      user.append(replyEl('', false));
    });
    const { a, r } = start();
    const res = a.send('Hello there from Galamay.', 'k1');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    const reply = sh.main('new').querySelector('[data-chatgpt-assistant-response]') as HTMLElement;
    reply.querySelector('p')?.replaceChildren('The answer.');
    reply.append(Object.assign(document.createElement('div'), {}));
    reply.lastElementChild?.setAttribute('data-response-body', '');
    await vi.advanceTimersByTimeAsync(1500);
    // Turn 1: the kept page's old reply is not one of the replies before this message.
    expect(r.done).toEqual([{ turn: 1, text: 'The answer.', complete: true }]);
    expect(r.expects).toEqual([1]);
    expect(r.users).toEqual([]);
  });

  it('something drawn into the kept page while it is hidden is not reported', async () => {
    const sh = build();
    const { a, r } = start();
    sh.main('old').append(turn('A question drawn while hidden.', 'An answer drawn while hidden.'));
    const live = replyEl('', false);
    sh.main('old').lastElementChild?.append(live);
    await flush();
    live.querySelector('p')?.replaceChildren('Still writing.');
    await vi.advanceTimersByTimeAsync(2000);
    expect(r.users).toEqual([]);
    expect(r.expects).toEqual([]);
    expect(r.done).toEqual([]);
    expect(found(a, 'user_message')).toBe(0);
  });

  it('follows when the marks swap: the kept page is shown, its box is typed into, its old messages are history', async () => {
    const sh = build();
    pageBehaviour(() => undefined);
    const { a, r } = start();
    expect(found(a, 'user_message')).toBe(0);
    // The user opens the old chat: the marks swap, the address gets its id, and the page draws.
    sh.show('old');
    history.replaceState(null, '', `/c/${OLD_UUID}`);
    await flush();
    expect(found(a, 'composer')).toBe(1);
    expect(found(a, 'user_message')).toBe(1);
    expect(found(a, 'chat_id')).toBe(1);
    expect(r.users).toEqual([]);
    expect(r.expects).toEqual([]);
    const res = a.send('A word in the old chat.', 'k2');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(sh.main('old').textContent).toContain('A word in the old chat.');
    expect(sh.main('new').textContent).not.toContain('A word in the old chat.');
    // Turn 2: the old chat already holds one reply.
    expect(r.expects).toEqual([2]);
    // And back to the new chat page.
    sh.show('new');
    history.replaceState(null, '', '/');
    await flush();
    expect(found(a, 'user_message')).toBe(0);
    expect(found(a, 'composer')).toBe(1);
  });

  it('notices a swap of the marks that changes nothing else', async () => {
    const sh = build();
    const { a } = start();
    expect(found(a, 'user_message')).toBe(0);
    sh.show('old');
    await flush();
    // The adapter looked at the page when the mark moved (the spec's `observe`).
    expect(found(a, 'user_message')).toBe(1);
    expect(chatGptProvider.observe).toContain(ATTR);
  });

  it('the root is looked up again each time: a page drawn later is found', () => {
    const sh = build(false);
    const { a } = start();
    // No mark anywhere: the whole document, as without `root` (both boxes are found).
    expect(found(a, 'composer')).toBe(2);
    sh.page('old').setAttribute(ATTR, 'false');
    sh.page('new').setAttribute(ATTR, 'true');
    expect(found(a, 'composer')).toBe(1);
  });

  it('the New chat button of the sidebar is still found, outside the page shown', () => {
    build();
    const { a } = start();
    const side = document.querySelector('aside button') as HTMLButtonElement;
    const click = vi.fn();
    side.addEventListener('click', click);
    expect(a.newChat()).toBe(true);
    expect(click).toHaveBeenCalledTimes(1);
  });
});

describe('a page without the mark works as before', () => {
  it('a spec with no `root` finds the whole document', () => {
    build();
    const plain: ProviderSpec = { ...chatGptProvider };
    delete plain.root;
    const { a } = start(plain);
    expect(found(a, 'composer')).toBe(2);
    expect(found(a, 'user_message')).toBe(1);
  });

  it('a `root` that matches nothing uses the whole document', () => {
    const sh = build(false);
    sh.page('old').remove();
    const { a } = start();
    expect(found(a, 'composer')).toBe(1);
  });

  it('a single page without the mark sends and reports as ever', async () => {
    const sh = build(false);
    sh.page('old').remove();
    pageBehaviour(() => undefined);
    const { a, r } = start();
    const res = a.send('Hello there from Galamay.', 'k1');
    await flush();
    await expect(res).resolves.toEqual({ ok: true });
    expect(r.expects).toEqual([1]);
  });
});

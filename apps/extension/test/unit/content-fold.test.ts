// @vitest-environment jsdom
/**
 * The less common turns of the collapsing of Galamay's own text
 * (src/content/fold.ts): pages that change under it, styles the page will not
 * take, selectors that no longer work and messages filled in late. Display
 * only: whatever happens, nothing of the user's may stay hidden by mistake.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  FOLD_ATTR,
  FOLD_BOX_ATTR,
  FOLD_LINE_ATTR,
  FOLD_ROW_ATTR,
  FOLD_TAG,
  Fold,
  parseRequest,
  resultsLabel,
  userWords,
  type FoldReaders,
} from '../../src/content/fold.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';

const BLOCK = ['[galamay instructions]', 'Galamay is connected to this chat.', '[/galamay instructions]'].join('\n');
const FIRST = `${BLOCK}\n\nSort my downloads`;
const RESULTS = ['[galamay results]', '[result id=c1 tool=fs.list status=ok]', 'a.png', '[/result]', '[/galamay results]'].join('\n');
const CALL = '{"calls":[{"tool":"fs.list","args":{}}]}';

const roots = new Map<Element, ShadowRoot>();
const made: Fold[] = [];

beforeEach(() => {
  vi.useFakeTimers();
  roots.clear();
  const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(original as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    roots.set(this, root);
    return root;
  });
  document.body.replaceChildren(el('main', { id: 'messages' }));
});

afterEach(() => {
  for (const f of made.splice(0)) f.dispose();
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.adoptedStyleSheets = [];
  for (const s of document.querySelectorAll('style')) s.remove();
});

function el(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

const messages = (): Element => document.querySelector('#messages') as Element;

/** A sent message of the mock chat: its body is one text. */
function sent(text: string): HTMLElement {
  const msg = el('div', { class: 'msg', 'data-role': 'user' }, [el('div', { class: 'msg-text' }, [text])]);
  messages().append(msg);
  return msg;
}

/** A finished reply holding one code block. */
function replied(code: string): HTMLElement {
  const msg = el('div', { class: 'msg', 'data-role': 'assistant' }, [el('pre', {}, [el('code', { class: 'language-galamay' }, [code])])]);
  messages().append(msg);
  return msg;
}

const body = (msg: Element): Element => msg.querySelector('.msg-text') as Element;

const READERS: FoldReaders = {
  text: (e) => e.querySelector('.msg-text')?.textContent ?? e.textContent,
  line: (e) => e.textContent,
  code: (box) => ({ code: box.textContent, language: 'galamay' }),
};

function fold(spec: ProviderSpec = mockProvider, readers: Partial<FoldReaders> = {}, on = true): Fold {
  const f = new Fold(window, spec, { ...READERS, ...readers });
  made.push(f);
  if (on) f.setEnabled(true);
  return f;
}

function chip(at: Element): { word: string; button: HTMLButtonElement; root: ShadowRoot } | null {
  const host = at.querySelector(FOLD_TAG) ?? (at.previousElementSibling?.tagName.toLowerCase() === FOLD_TAG ? at.previousElementSibling : null);
  const root = host === null ? undefined : roots.get(host);
  if (root === undefined) return null;
  return { word: root.querySelector('.word')?.textContent ?? '', button: root.querySelector('button') as HTMLButtonElement, root };
}

const spec = (change: Partial<ProviderSpec>): ProviderSpec => ({ ...mockProvider, ...change });

describe('whether collapsing is on', () => {
  it('says so, and does nothing on a site without folding', () => {
    const plain: ProviderSpec = { ...mockProvider };
    delete plain.fold;
    const msg = sent(RESULTS);
    const f = fold(plain, {}, false);
    expect(f.active).toBe(false);
    f.setEnabled(true);
    f.setEnabled(true);
    expect(f.active).toBe(true);
    expect(chip(msg)).toBeNull();
    expect(document.adoptedStyleSheets).toHaveLength(0);
    f.setEnabled(false);
    expect(f.active).toBe(false);
  });

  it('looks again for a new design of the page, not for the same one', () => {
    const f = fold();
    f.setSpec(mockProvider);
    expect(vi.getTimerCount()).toBe(0);
    const msg = el('div', { class: 'msg', 'data-role': 'user' }, [el('div', { class: 'new-text' }, [RESULTS])]);
    messages().append(msg);
    f.setSpec(spec({ fold: { body: '.new-text' } }));
    vi.advanceTimersByTime(250);
    expect(msg.querySelector('.new-text')?.getAttribute(FOLD_ATTR)).toBe('closed');
  });
});

describe('a site whose selectors no longer work', () => {
  it.each([
    ['for the user messages', spec({ userMessage: '!!' })],
    ['for the body of a message', spec({ fold: { body: '!!' } })],
  ])('leaves every message whole when the one %s is broken', (_name, broken) => {
    const msg = sent(RESULTS);
    fold(broken);
    expect(chip(msg)).toBeNull();
    expect(body(msg).hasAttribute(FOLD_ATTR)).toBe(false);
  });

  it.each([
    ['for the replies', spec({ assistantMessage: '!!' })],
    ['for the code boxes', spec({ fold: { body: '.msg-text', request: '!!' } })],
  ])('still collapses the user messages when the one %s is broken', (_name, broken) => {
    const msg = sent(RESULTS);
    const reply = replied(CALL);
    fold(broken);
    expect(body(msg).getAttribute(FOLD_ATTR)).toBe('closed');
    expect(reply.querySelector(`[${FOLD_ATTR}]`)).toBeNull();
  });

  it('shows the words after the block itself when the one for the lines is broken', () => {
    const msg = sent(FIRST);
    fold(spec({ fold: { body: '.msg-text', lines: '!!' } }));
    expect(body(msg).getAttribute(FOLD_ATTR)).toBe('closed');
    expect(chip(msg)?.root.querySelector('.rest')?.textContent).toBe('Sort my downloads');
  });
});

describe('a message filled in late', () => {
  it('is left alone while empty and collapsed once its text is there', () => {
    const msg = sent('  ');
    const f = fold();
    expect(chip(msg)).toBeNull();
    body(msg).textContent = RESULTS;
    f.run();
    expect(body(msg).getAttribute(FOLD_ATTR)).toBe('closed');
  });

  it('is read again while it is new, and left as it is after that', () => {
    const early = sent('[galamay results]');
    const late = sent('[galamay results]');
    const f = fold();
    f.run();
    expect(chip(early)).toBeNull();
    vi.advanceTimersByTime(1000);
    body(early).textContent = RESULTS;
    f.run();
    expect(chip(early)?.word).toBe('Galamay: 1 result, List a folder: done');
    vi.advanceTimersByTime(5000);
    body(late).textContent = RESULTS;
    f.run();
    expect(chip(late)).toBeNull();
    // Unless the site puts a new body in: that is a new message to look at.
    const fresh = el('div', { class: 'msg-text' }, [RESULTS]);
    body(late).replaceWith(fresh);
    f.run();
    expect(fresh.getAttribute(FOLD_ATTR)).toBe('closed');
  });
});

describe("Galamay's record of what it sent", () => {
  const cut: Partial<FoldReaders> = { cut: () => true, cutOwn: () => true };

  it('puts the words the user wrote after the chip of a message the site shows only the start of', () => {
    const msg = sent('[galamay instructions] Galamay is');
    const f = fold(mockProvider, cut);
    expect(chip(msg)?.root.querySelector('.rest')).toBeNull();
    f.note(msg, FIRST);
    vi.advanceTimersByTime(250);
    expect(chip(msg)?.root.querySelector('.rest')?.textContent).toBe('Sort my downloads');
    expect(msg.querySelectorAll(FOLD_TAG)).toHaveLength(1);
  });

  it('looks at such a message again when it read as neither before', () => {
    const msg = sent('[galamay instructions] Galamay is');
    let own = false;
    const f = fold(mockProvider, { cut: () => true, cutOwn: () => own });
    expect(chip(msg)).toBeNull();
    own = true;
    f.note(msg, BLOCK);
    vi.advanceTimersByTime(250);
    expect(chip(msg)?.word).toBe('Galamay instructions');
    // The block alone: there are no words of the user to show.
    expect(chip(msg)?.root.querySelector('.rest')).toBeNull();
  });

  it('keeps the chip of a whole instruction message as it is', () => {
    const msg = sent(BLOCK);
    const f = fold();
    f.note(msg, BLOCK);
    expect(chip(msg)?.word).toBe('Galamay instructions');
    expect(chip(msg)?.button.textContent).toBe('Show');
  });

  it('finds no words of the user when the block has no end, or nothing follows it', () => {
    expect(userWords('[galamay instructions] Galamay is')).toBeNull();
    expect(userWords(`${BLOCK}\n \n`)).toBeNull();
  });
});

describe('words for every state of a result', () => {
  const results = (...statuses: string[]): string => statuses.map((s, i) => `[result id=c${i} tool=- status=${s}]`).join('\n');

  it('says each state of a short list', () => {
    expect(resultsLabel(results('denied', 'blocked'))).toBe('Galamay: 2 results, denied, blocked');
  });

  it('counts them when the list is long', () => {
    const all = results('ok', 'error', 'denied', 'denied', 'blocked', 'skipped', 'running');
    expect(resultsLabel(all)).toBe('Galamay: 7 results, 1 done, 1 failed, 2 denied, 1 blocked, 1 skipped, 1 running');
  });

  it('takes no list of calls with something else than a call in it', () => {
    for (const call of ['1', 'null', '[]', '"fs.list"']) expect(parseRequest(`{"calls":[${call}]}`, 'galamay')).toBeNull();
  });
});

describe('the look of the words shown by Galamay', () => {
  it('takes over what the message looks like, and nothing that cannot be read', () => {
    const msg = sent(FIRST);
    const real = window.getComputedStyle.bind(window);
    vi.spyOn(window, 'getComputedStyle').mockImplementation((e) => {
      const style = real(e);
      if (e !== body(msg)) return style;
      const got: Partial<CSSStyleDeclaration> = { getPropertyValue: (p: string) => (p === 'color' ? 'rgb(1, 2, 3)' : '') };
      return got as CSSStyleDeclaration;
    });
    fold();
    const rest = chip(msg)?.root.querySelector<HTMLElement>('.rest');
    expect(rest?.style.color).toBe('rgb(1, 2, 3)');
    expect(rest?.style.fontFamily).toBe('');
  });

  it('still shows the words when the style of the page cannot be read at all', () => {
    const msg = sent(FIRST);
    const real = window.getComputedStyle.bind(window);
    vi.spyOn(window, 'getComputedStyle').mockImplementation((e) => {
      if (e === body(msg)) throw new Error('not now');
      return real(e);
    });
    fold();
    expect(chip(msg)?.root.querySelector('.rest')?.textContent).toBe('Sort my downloads');
  });
});

describe('a page that takes no constructed style sheets', () => {
  beforeEach(() => {
    vi.spyOn(window.CSSStyleSheet.prototype, 'replaceSync').mockImplementation(() => {
      throw new Error('refused');
    });
  });

  it('gets the rule and the chip styles as style elements, put back if taken, gone when switched off', () => {
    const msg = sent(RESULTS);
    const f = fold();
    const rule = (): HTMLStyleElement[] => Array.from(document.querySelectorAll('style'));
    expect(rule()).toHaveLength(1);
    expect(rule()[0]?.textContent).toContain(`[${FOLD_ATTR}="closed"]`);
    expect(chip(msg)?.root.querySelector('style')?.textContent).toContain('.chip');
    f.run();
    expect(rule()).toHaveLength(1);
    rule()[0]?.remove();
    f.run();
    expect(rule()).toHaveLength(1);
    f.setEnabled(false);
    expect(rule()).toHaveLength(0);
    expect(body(msg).hasAttribute(FOLD_ATTR)).toBe(false);
  });
});

describe('the rule the page holds', () => {
  it('is put back when the site replaces its style sheets', () => {
    sent(RESULTS);
    const f = fold();
    expect(document.adoptedStyleSheets).toHaveLength(1);
    document.adoptedStyleSheets = [];
    f.run();
    expect(document.adoptedStyleSheets).toHaveLength(1);
  });

  it('switching off shows the message whole even when the sheet cannot be taken out', () => {
    const msg = sent(RESULTS);
    const f = fold();
    vi.spyOn(document, 'adoptedStyleSheets', 'set').mockImplementation(() => {
      throw new Error('refused');
    });
    f.setEnabled(false);
    expect(body(msg).hasAttribute(FOLD_ATTR)).toBe(false);
    expect(msg.querySelector(FOLD_TAG)).toBeNull();
    vi.restoreAllMocks();
  });
});

describe('where the chip goes', () => {
  it('lets a row wrap around it, and stops asking for it when the message becomes a column', () => {
    const msg = sent(RESULTS);
    msg.style.display = 'flex';
    const f = fold();
    const host = msg.querySelector(FOLD_TAG) as HTMLElement;
    expect(host.hasAttribute(FOLD_ROW_ATTR)).toBe(true);
    expect(msg.hasAttribute(FOLD_ROW_ATTR)).toBe(true);
    msg.style.flexDirection = 'column';
    f.run();
    expect(host.hasAttribute(FOLD_ROW_ATTR)).toBe(false);
  });

  it('works on a message that is its own body and has no parent element', () => {
    const shadow = messages().attachShadow({ mode: 'open' });
    const msg = el('div', { 'data-role': 'user', class: 'msg-text' }, [RESULTS]);
    shadow.append(msg);
    const f = fold(spec({ userMessage: '[data-role="user"]', fold: { body: '.msg-text' } }), { root: () => shadow, text: (e) => e.textContent });
    expect(msg.getAttribute(FOLD_ATTR)).toBe('closed');
    expect(msg.previousElementSibling?.tagName.toLowerCase()).toBe(FOLD_TAG);
    f.setEnabled(false);
    expect(msg.hasAttribute(FOLD_ATTR)).toBe(false);
    expect(shadow.querySelector(FOLD_TAG)).toBeNull();
  });
});

describe('what the site takes away before Galamay does', () => {
  it('switching off removes the chip from a message the site already cleared', () => {
    const msg = sent(RESULTS);
    const f = fold();
    body(msg).removeAttribute(FOLD_ATTR);
    f.setEnabled(false);
    expect(msg.querySelector(FOLD_TAG)).toBeNull();
    expect(msg.hasAttribute(FOLD_BOX_ATTR)).toBe(false);
  });

  it('a code box that is no request stays as drawn, look after look', () => {
    const reply = replied('echo hello');
    const note = vi.fn();
    const code = vi.fn((box: Element) => ({ code: box.textContent, language: 'sh' }));
    const f = new Fold(window, mockProvider, { ...READERS, code }, { note });
    made.push(f);
    f.setEnabled(true);
    f.run();
    expect(reply.querySelector(FOLD_TAG)).toBeNull();
    expect(reply.querySelector(`[${FOLD_ATTR}], [${FOLD_LINE_ATTR}]`)).toBeNull();
    expect(note).not.toHaveBeenCalled();
  });

  it('switching off removes the chip from a message whose folded lines the site already cleared', () => {
    const lines = [...BLOCK.split('\n'), 'Sort my downloads'].map((l) => el('div', { class: 'msg-line' }, [l]));
    const msg = el('div', { class: 'msg', 'data-role': 'user' }, [el('div', { class: 'msg-text' }, lines)]);
    messages().append(msg);
    const f = fold();
    expect(msg.querySelectorAll(`[${FOLD_LINE_ATTR}]`)).toHaveLength(3);
    lines[0]?.removeAttribute(FOLD_LINE_ATTR);
    f.setEnabled(false);
    expect(msg.querySelectorAll(`[${FOLD_LINE_ATTR}]`)).toHaveLength(0);
    expect(msg.querySelector(FOLD_TAG)).toBeNull();
    expect(msg.textContent).toContain('Sort my downloads');
  });

  it('a code box that becomes a request after it was left alone is collapsed', () => {
    const reply = replied('{"calls": [');
    const f = fold();
    expect(reply.querySelector(FOLD_TAG)).toBeNull();
    (reply.querySelector('code') as Element).textContent = CALL;
    f.run();
    expect(reply.querySelector('pre')?.getAttribute(FOLD_ATTR)).toBe('closed');
    expect(chip(reply)?.word).toBe('Galamay request: List a folder');
  });
});

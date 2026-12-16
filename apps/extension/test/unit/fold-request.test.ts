// @vitest-environment jsdom
/**
 * The AI's request blocks collapsed into a chip (src/content/fold.ts): on
 * the recorded finished replies of the five sites that hold a galamay block
 * (test/fixtures/providers/<site>/2026-12-09-finished-galamay.html) and on
 * the mock chat. Display only: a reply reads the same, collapsed or not.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { FOLD_ATTR, FOLD_TAG, Fold, parseRequest, requestLabel } from '../../src/content/fold.ts';
import { aiStudioProvider } from '../../src/providers/aistudio.ts';
import { chatGptProvider } from '../../src/providers/chatgpt.ts';
import { claudeAiProvider } from '../../src/providers/claudeai.ts';
import { geminiProvider } from '../../src/providers/gemini.ts';
import { grokProvider } from '../../src/providers/grok.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import type { ProviderSpec } from '../../src/providers/spec.ts';
import { CALL, UUID, flush, load, replies, start, stop } from './provider-fixtures.ts';

interface Site {
  name: string;
  spec: ProviderSpec;
  page(): void;
}

function h(name: string, attrs: Record<string, string> = {}, children: Array<Node | string> = []): HTMLElement {
  const e = document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

/** A mock chat reply as test/mock-chat draws one: prose, then `pre > code.language-<tag>`. */
function mockReply(id: string, lang: string, code: string, prose = 'Listing your downloads now.'): HTMLElement {
  return h('div', { class: 'msg', 'data-role': 'assistant', 'data-message-id': id }, [
    h('div', { class: 'msg-text' }, [h('p', {}, [prose]), h('pre', {}, [h('code', lang ? { class: `language-${lang}` } : {}, [code])])]),
  ]);
}

function mockPage(): void {
  document.body.replaceChildren(
    h('main', { id: 'messages' }, [
      h('div', { class: 'msg', 'data-role': 'user', 'data-message-id': 'u0' }, [h('div', { class: 'msg-text' }, ['List my downloads'])]),
      mockReply('a0', 'galamay', CALL),
    ]),
    h('textarea', { id: 'composer' }),
    h('button', { id: 'send' }),
  );
  history.replaceState(null, '', '/c/chat1');
}

const SITES: Site[] = [
  { name: 'mock chat', spec: mockProvider, page: mockPage },
  { name: 'Gemini', spec: geminiProvider, page: () => load('gemini', 'finished-galamay', '/app/0123456789abcdef') },
  { name: 'claude.ai', spec: claudeAiProvider, page: () => load('claudeai', 'finished-galamay', `/chat/${UUID}`) },
  { name: 'ChatGPT', spec: chatGptProvider, page: () => load('chatgpt', 'finished-galamay', `/c/${UUID}`) },
  { name: 'Grok', spec: grokProvider, page: () => load('grok', 'finished-galamay', `/c/${UUID}`) },
  { name: 'AI Studio', spec: aiStudioProvider, page: () => load('aistudio', 'finished-galamay', '/prompts/new_chat') },
];

const roots = new Map<Element, ShadowRoot>();

beforeEach(() => {
  vi.useFakeTimers();
  roots.clear();
  const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(original as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    roots.set(this, root);
    return root;
  });
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function settle(): Promise<void> {
  await flush();
  await vi.advanceTimersByTimeAsync(250);
  await flush();
}

function boxes(spec: ProviderSpec): Element[] {
  return Array.from(document.querySelectorAll(`${spec.assistantMessage} ${spec.fold?.request ?? 'nothing'}`));
}

function chipBefore(box: Element): { word: string; button: HTMLButtonElement; root: ShadowRoot } | null {
  const host = box.previousElementSibling;
  if (host?.tagName.toLowerCase() !== FOLD_TAG) return null;
  const root = roots.get(host);
  const button = root?.querySelector<HTMLButtonElement>('button.toggle');
  if (!root || !button) throw new Error('chip without its control');
  return { word: root.querySelector('.word')?.textContent ?? '', button, root };
}

describe.each(SITES)('$name', (site) => {
  it('every site names its whole code box as the request', () => {
    expect(site.spec.fold?.request).toBeTruthy();
    site.page();
    expect(boxes(site.spec)).toHaveLength(1);
  });

  it("collapses the finished reply's request block, header and all, and leaves the prose as drawn", async () => {
    site.page();
    const before = replies(site.spec);
    const [box] = boxes(site.spec);
    if (!box) throw new Error('no code box');
    const reply = box.closest(site.spec.assistantMessage);
    start(site.spec);
    await settle();
    const chip = chipBefore(box);
    expect(chip?.word).toBe('Galamay request: List a folder');
    expect(box.getAttribute(FOLD_ATTR)).toBe('closed');
    // Only the code box carries the attribute: nothing else in the reply is hidden.
    expect(reply?.querySelectorAll(`[${FOLD_ATTR}]`)).toHaveLength(1);
    expect(chip?.button.textContent).toBe('Show');
    expect(chip?.button.getAttribute('aria-label')).toBe('Show Galamay request: List a folder');
    expect(replies(site.spec)).toEqual(before);
  });

  it('Show reveals it, Hide collapses it again; reading the reply never changes', async () => {
    site.page();
    const before = replies(site.spec);
    const [box] = boxes(site.spec);
    if (!box) throw new Error('no code box');
    start(site.spec);
    await settle();
    const chip = chipBefore(box);
    chip?.button.click();
    expect(box.getAttribute(FOLD_ATTR)).toBe('open');
    expect(chip?.button.textContent).toBe('Hide');
    expect(chip?.button.getAttribute('aria-expanded')).toBe('true');
    expect(replies(site.spec)).toEqual(before);
    chip?.button.click();
    expect(box.getAttribute(FOLD_ATTR)).toBe('closed');
    expect(replies(site.spec)).toEqual(before);
  });

  it('the setting off shows it whole at once, and on collapses it again', async () => {
    site.page();
    const [box] = boxes(site.spec);
    if (!box) throw new Error('no code box');
    const { a } = start(site.spec);
    await settle();
    a.setCollapse(false);
    await settle();
    expect(box.hasAttribute(FOLD_ATTR)).toBe(false);
    expect(chipBefore(box)).toBeNull();
    a.setCollapse(true);
    await settle();
    expect(chipBefore(box)?.word).toBe('Galamay request: List a folder');
  });

  it('a code box that is not a request (another tag) is not collapsed', async () => {
    site.page();
    const [box] = boxes(site.spec);
    if (!box) throw new Error('no code box');
    // Turn the request into something else, as a reply with an ordinary code block.
    const notCalls = '{"calls":[{"id":"c1","args":{}}]}';
    for (const c of Array.from(box.querySelectorAll('code'))) c.textContent = notCalls;
    // ChatGPT keeps the exact code in its copy button's attribute.
    for (const c of Array.from(box.querySelectorAll('[data-chatgpt-copy-code]'))) c.setAttribute('data-chatgpt-copy-code', notCalls);
    expect(box.querySelectorAll('code').length + box.querySelectorAll('[data-chatgpt-copy-code]').length).toBeGreaterThan(0);
    start(site.spec);
    await settle();
    expect(chipBefore(box)).toBeNull();
    expect(box.hasAttribute(FOLD_ATTR)).toBe(false);
  });
});

describe('the finished-plain recordings', () => {
  it.each([
    ['chatgpt', chatGptProvider, `/c/${UUID}`],
    ['claudeai', claudeAiProvider, `/chat/${UUID}`],
    ['gemini', geminiProvider, '/app/0123456789abcdef'],
    ['grok', grokProvider, `/c/${UUID}`],
    ['aistudio', aiStudioProvider, '/prompts/new_chat'],
  ] as const)('%s: a json block and an untagged block that is not JSON are never collapsed', async (name, spec, path) => {
    load(name, 'finished-plain', path);
    start(spec);
    await settle();
    expect(document.querySelectorAll(FOLD_TAG)).toHaveLength(0);
    expect(document.querySelectorAll(`[${FOLD_ATTR}]`)).toHaveLength(0);
  });
});

describe('the adapter on the mock chat', () => {
  it('leaves the last reply whole while the site shows its stop button, and collapses it once the button goes', async () => {
    mockPage();
    const stopBtn = h('button', { id: 'stop' }, ['Stop']);
    document.body.append(stopBtn);
    const box = document.querySelector('pre') as Element;
    start(mockProvider);
    await settle();
    expect(chipBefore(box)).toBeNull();
    stopBtn.remove();
    await settle();
    expect(chipBefore(box)?.word).toBe('Galamay request: List a folder');
  });

  it('an earlier finished reply stays collapsed while a new one is written', async () => {
    mockPage();
    const first = document.querySelector('pre') as Element;
    start(mockProvider);
    await settle();
    expect(chipBefore(first)).not.toBeNull();
    document.querySelector('#messages')?.append(mockReply('a1', 'galamay', '{"calls":[{"tool":"fs.read"}'));
    document.body.append(h('button', { id: 'stop' }));
    await settle();
    expect(chipBefore(first)?.word).toBe('Galamay request: List a folder');
    const second = document.querySelectorAll('pre')[1] as Element;
    expect(chipBefore(second)).toBeNull();
  });
});

describe('while the reply is being written', () => {
  /** A Fold on the mock page whose busy reader the test controls. */
  function fold(busy: { on: boolean }): Fold {
    const f = new Fold(window, mockProvider, {
      text: (el) => el.textContent,
      line: (el) => el.textContent,
      code: (box) => ({ code: box.querySelector('code')?.textContent ?? '', language: (box.querySelector('code')?.className ?? '').replace(/^language-/, '') }),
      busy: () => busy.on,
    });
    f.setEnabled(true);
    return f;
  }

  it('nothing is collapsed until the reply is finished, so nothing flickers', () => {
    mockPage();
    const busy = { on: true };
    const f = fold(busy);
    const box = document.querySelector('pre') as Element;
    f.run();
    expect(chipBefore(box)).toBeNull();
    busy.on = false;
    f.run();
    expect(chipBefore(box)?.word).toBe('Galamay request: List a folder');
    f.dispose();
  });

  it('a reply written again is shown whole until it is finished again, then looked at anew', () => {
    mockPage();
    const busy = { on: false };
    const f = fold(busy);
    const box = document.querySelector('pre') as Element;
    f.run();
    expect(box.getAttribute(FOLD_ATTR)).toBe('closed');
    busy.on = true;
    f.run();
    expect(chipBefore(box)).toBeNull();
    expect(box.hasAttribute(FOLD_ATTR)).toBe(false);
    (box.querySelector('code') as Element).textContent = '{"calls":[{"tool":"fs.read"},{"tool":"fs.write"}]}';
    busy.on = false;
    f.run();
    expect(chipBefore(box)?.word).toBe('Galamay request: 2 calls (Read a file, Write a file)');
    f.dispose();
  });

  it('code that changes to something that is not a request is shown again', () => {
    mockPage();
    const f = fold({ on: false });
    const box = document.querySelector('pre') as Element;
    f.run();
    expect(chipBefore(box)).not.toBeNull();
    (box.querySelector('code') as Element).textContent = '{"calls": [';
    f.run();
    expect(chipBefore(box)).toBeNull();
    expect(box.hasAttribute(FOLD_ATTR)).toBe(false);
    f.dispose();
  });

  it('a box the site takes away takes its chip with it', () => {
    mockPage();
    const f = fold({ on: false });
    const box = document.querySelector('pre') as Element;
    f.run();
    const host = box.previousElementSibling;
    box.remove();
    f.run();
    expect(host?.isConnected).toBe(false);
    f.dispose();
  });

  it('shows the Galamay mark first when the extension gives its URLs', () => {
    mockPage();
    const f = new Fold(
      window,
      mockProvider,
      { text: (el) => el.textContent, line: (el) => el.textContent, code: () => ({ code: CALL, language: 'galamay' }), busy: () => false },
      { markUrls: { x1: 'chrome-extension://x/icons/galamay-16.png', x2: 'chrome-extension://x/icons/galamay-32.png' } },
    );
    f.setEnabled(true);
    f.run();
    const chip = chipBefore(document.querySelector('pre') as Element);
    const mark = chip?.root.querySelector('.chip')?.firstElementChild;
    expect(mark?.tagName).toBe('IMG');
    expect(mark?.getAttribute('alt')).toBe('');
    expect([mark?.getAttribute('width'), mark?.getAttribute('height')]).toEqual(['16', '16']);
    expect(chip?.root.querySelector('svg')).toBeNull();
    f.dispose();
  });
});

describe('what a request is', () => {
  it('a galamay or untagged block of one JSON object whose calls each name a tool', () => {
    expect(parseRequest(CALL, 'galamay')).toEqual(['fs.list']);
    expect(parseRequest(CALL, 'Galamay')).toEqual(['fs.list']);
    expect(parseRequest(`${CALL}\n`, '')).toEqual(['fs.list']);
    expect(parseRequest(CALL, 'json')).toBeNull();
    expect(parseRequest('{"calls": [', 'galamay')).toBeNull();
    expect(parseRequest('[{"tool":"fs.list"}]', 'galamay')).toBeNull();
    // The one-call shorthand is no longer taught but still read (protocol section 4).
    expect(parseRequest('{"tool":"fs.read","args":{"path":"~/notes.txt"}}', 'galamay')).toEqual(['fs.read']);
    expect(parseRequest('{"tool":"fs.list"}', '')).toEqual(['fs.list']);
    expect(parseRequest('{"tool":"fs.list"}', 'json')).toBeNull();
    expect(parseRequest('{"tool":"fs list"}', 'galamay')).toBeNull();
    expect(parseRequest('{"tool":7}', 'galamay')).toBeNull();
    expect(parseRequest('{"tool":"fs.list","calls":[{"tool":"fs.list"}]}', 'galamay')).toBeNull();
    expect(parseRequest('{"calls":[]}', 'galamay')).toBeNull();
    expect(parseRequest('{"calls":[{"id":"c1"}]}', 'galamay')).toBeNull();
    expect(parseRequest('{"calls":[{"tool":"fs list"}]}', 'galamay')).toBeNull();
    const many = JSON.stringify({ calls: Array.from({ length: 51 }, () => ({ tool: 'fs.list' })) });
    expect(parseRequest(many, 'galamay')).toBeNull();
  });

  it('chip words name the tool, or count the calls and name them when short', () => {
    expect(requestLabel(['fs.list'])).toBe('Galamay request: List a folder');
    expect(requestLabel(['fs.read', 'fs.write', 'fs.move'])).toBe('Galamay request: 3 calls');
    const long = ['fs.read', 'fs.write', 'fs.move', 'fs.list', 'fs.delete'];
    expect(requestLabel(long)).toBe('Galamay request: 5 calls');
    expect(requestLabel(['x'.repeat(64)])).toBe('Galamay request: 1 call');
    for (const l of [requestLabel(long), requestLabel(['fs.read', 'fs.write', 'fs.move'])]) expect(l.length).toBeLessThanOrEqual(60);
  });
});

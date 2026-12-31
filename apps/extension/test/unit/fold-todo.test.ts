// @vitest-environment jsdom
/** A request block that only writes the to-do list, folded in a chat reply. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockProvider } from '../../src/providers/mock.ts';
import { flush, start, stop } from './provider-fixtures.ts';

const roots: ShadowRoot[] = [];

beforeEach(() => {
  vi.useFakeTimers();
  roots.length = 0;
  const original: unknown = Reflect.get(Element.prototype, 'attachShadow');
  vi.spyOn(Element.prototype, 'attachShadow').mockImplementation(function (this: Element, init: ShadowRootInit) {
    const root = Reflect.apply(original as (init: ShadowRootInit) => ShadowRoot, this, [init]);
    roots.push(root);
    return root;
  });
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('a to-do request in a reply', () => {
  it('reads as the list and the item being done', async () => {
    const code = JSON.stringify({ calls: [{ tool: 'todo.write', args: { items: [{ text: 'Look', status: 'done' }, { text: 'Sort', status: 'doing' }] } }] });
    const div = (cls: string, attrs: Record<string, string> = {}): HTMLDivElement => {
      const e = document.createElement('div');
      e.className = cls;
      for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
      return e;
    };
    const reply = div('msg', { 'data-role': 'assistant', 'data-message-id': 'a0' });
    const text = div('msg-text');
    const pre = document.createElement('pre');
    const inner = document.createElement('code');
    inner.className = 'language-galamay';
    inner.textContent = code;
    pre.append(inner);
    text.append(pre);
    reply.append(text);
    const main = document.createElement('main');
    main.id = 'messages';
    main.append(reply);
    const composer = document.createElement('textarea');
    composer.id = 'composer';
    document.body.replaceChildren(main, composer);
    history.replaceState(null, '', '/c/chat1');
    start(mockProvider);
    await flush();
    await vi.advanceTimersByTimeAsync(250);
    await flush();
    expect(roots.map((r) => r.querySelector('.word')?.textContent)).toContain('To-do list: 1 of 2, Sort');
  });
});

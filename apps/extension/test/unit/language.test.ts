// @vitest-environment jsdom
/**
 * The language on the chat page (src/content): what Galamay draws there is
 * translated, and drawn again when the language arrives; what is typed into
 * the chat stays English.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { StatusChip } from '../../src/content/chip.ts';
import { FOLD_TAG } from '../../src/content/fold.ts';
import { setLanguage } from '../../src/generated/i18n/tr.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { flush, start, stop } from './provider-fixtures.ts';

/** A few made-up entries: enough to see which words are looked up. */
const GERMAN = {
  working: 'arbeitet',
  done: 'fertig',
  Show: 'Zeigen',
  'Show {words}': '{words} zeigen',
  'Galamay: {n} results': ['Galamay: {n} Ergebnis', 'Galamay: {n} Ergebnisse'],
};

const RESULTS = ['[galamay results]', '[result id=c1 tool=- status=ok]', 'a.png', '[/result]', '[/galamay results]'].join('\n');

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
  setLanguage('en', {});
  vi.restoreAllMocks();
  vi.useRealTimers();
  document.documentElement.replaceChildren(document.createElement('head'), document.createElement('body'));
});

/** The mock chat: what is in the composer is sent as a message when the send button is clicked. */
function mockPage(): void {
  const list = document.createElement('main');
  list.id = 'messages';
  const composer = document.createElement('textarea');
  composer.id = 'composer';
  const send = document.createElement('button');
  send.id = 'send';
  send.addEventListener('click', () => {
    const message = document.createElement('div');
    message.className = 'msg';
    message.dataset['role'] = 'user';
    message.dataset['messageId'] = 'u1';
    const text = document.createElement('div');
    text.className = 'msg-text';
    text.textContent = composer.value;
    message.append(text);
    list.append(message);
    composer.value = '';
  });
  document.body.replaceChildren(list, composer, send);
  history.replaceState(null, '', '/c/chat1');
}

describe('the status chip', () => {
  it('shows its word in the language, and draws it again when the language changes', () => {
    const chip = new StatusChip(window);
    chip.show('working');
    const word = (): string | null | undefined => [...roots.values()][0]?.querySelector('.word')?.textContent;
    expect(word()).toBe('working');
    setLanguage('de', GERMAN);
    chip.redraw();
    expect(word()).toBe('arbeitet');
    chip.dispose();
  });
});

describe("Galamay's own text in the chat", () => {
  it('is typed in English, and its chip is in the language', async () => {
    mockPage();
    setLanguage('de', GERMAN);
    const { a } = start(mockProvider);
    a.setCollapse(true);
    const sent = a.send(RESULTS);
    await flush();
    await expect(sent).resolves.toEqual({ ok: true });
    await vi.advanceTimersByTimeAsync(1000);
    expect(document.querySelector('.msg-text')?.textContent).toBe(RESULTS);
    const host = document.querySelector(FOLD_TAG);
    const chip = host === null ? undefined : roots.get(host);
    const word = (): string | null | undefined => chip?.querySelector('.word')?.textContent;
    const button = chip?.querySelector('button.toggle');
    expect(word()).toBe('Galamay: 1 Ergebnis, fertig');
    expect(button?.textContent).toBe('Zeigen');
    expect(button?.getAttribute('aria-label')).toBe('Galamay: 1 Ergebnis, fertig zeigen');
    setLanguage('en', {});
    a.redraw();
    expect(word()).toBe('Galamay: 1 result, done');
    expect(button?.textContent).toBe('Show');
  });
});

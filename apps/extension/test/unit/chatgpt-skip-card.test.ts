// @vitest-environment jsdom
/**
 * ChatGPT (2026-12-15, seen live and in a saved page, not yet confirmed live
 * with Galamay): now and then the site writes two versions of a reply and asks
 * "Which option do you prefer?" on a card with the tabs Option 1 and Option 2,
 * "I prefer this option" and "Skip". Galamay presses "Skip" by itself once the
 * card has been shown for 1.5 s, while it is in use in the tab and the user's
 * setting is on, and presses nothing else in the card. The version not shown
 * (inert, aria-hidden) is never read as the reply, and a finished reply is held
 * while the Skip is still to come. The page is built the way the saved page is,
 * with the real spec and the real adapter.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatGptProvider as spec } from '../../src/providers/chatgpt.ts';
import { REPLY_SETTLE_MS, SKIP_CARD_AFTER_MS, SKIP_CARD_GONE_MS, type ChatAdapter } from '../../src/content/adapter.ts';
import { $, UUID, flush, load, proseMirror, start, stop } from './provider-fixtures.ts';

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(document, 'execCommand');
  Reflect.deleteProperty(document, 'visibilityState');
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

/** One version of a reply, as the page draws it. */
function version(text: string): string {
  return `<div data-chatgpt-assistant-response=""><h4 data-conversation-role="assistant"><span>ChatGPT said:</span></h4><div><div dir="auto"><div data-markdown-copy="contents"><div dir="auto" data-dil-response=""><p>${text}</p></div></div></div></div></div>`;
}

/** The layer of the saved page: the card (tabs, "I prefer this option", "Skip") and the two versions, the second inert and hidden. */
function layerHtml(shown: string, hidden: string, words: { skip: string | null; hiddenFirst: boolean }): string {
  const skip = words.skip === null ? '' : `<button type="button">${words.skip}</button>`;
  const cardHtml = `<div><div aria-hidden="false" class="sticky"><div data-paragen-exit-chrome=""><h2>Which option do you prefer?</h2><div role="radiogroup" aria-label="Choose a response to review"><button type="button" role="radio" aria-checked="true">Option 1</button><button type="button" role="radio" aria-checked="false">Option 2</button></div><button type="button">I prefer this option</button>${skip}</div></div></div>`;
  const a = `<div role="region" data-version="shown">${version(shown)}</div>`;
  const b = `<div role="region" aria-hidden="true" inert="" class="invisible absolute" data-version="hidden">${version(hidden)}</div>`;
  return `<div data-paragen-layer="true"><section>${cardHtml}<div><div class="contents"><div data-paragen-response-start="true">${words.hiddenFirst ? b + a : a + b}</div></div></div></section></div>`;
}

interface Choice {
  layer: HTMLElement;
  /** The texts of the buttons of the card that were clicked, in order. */
  clicks: string[];
  /** The site answers: the card goes, with the version dropped; `keep` is the version that stays. */
  resolve: (keep: 'shown' | 'hidden') => void;
  /** Only the card goes; both versions stay on the page as they are. */
  dismissCard: () => void;
  /** The end marker on both versions, and the stop button gone. */
  finish: () => void;
}

interface Page {
  /** A turn with a card and two versions of the reply, below the user's message. */
  addChoice: (shown: string, hidden: string, opts?: { skip?: string | null; hiddenFirst?: boolean }) => Choice;
}

/** The page as it behaves live: Send adds the user's turn and the stop button shows. */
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
  return {
    addChoice: (shown, hidden, opts = {}) => {
      // Without a message sent first the layer sits in a turn of its own.
      if (turn === null) {
        turn = document.createElement('div');
        turn.setAttribute('data-virtualized-turn', '');
        list.append(turn);
      }
      const layer = document.createElement('div');
      layer.replaceChildren(...frag(layerHtml(shown, hidden, { skip: opts.skip === undefined ? 'Skip' : opts.skip, hiddenFirst: opts.hiddenFirst === true })));
      const clicks: string[] = [];
      for (const b of layer.querySelectorAll('button')) b.addEventListener('click', () => clicks.push(b.textContent.trim()));
      turn.append(layer);
      return {
        layer,
        clicks,
        resolve: (keep) => {
          // The card goes, the version dropped goes, and the one kept is shown.
          layer.querySelector('section > div')?.remove();
          layer.querySelector(`[data-version="${keep === 'shown' ? 'hidden' : 'shown'}"]`)?.remove();
          const stays = layer.querySelector(`[data-version="${keep}"]`);
          stays?.removeAttribute('aria-hidden');
          stays?.removeAttribute('inert');
          layer.firstElementChild?.removeAttribute('data-paragen-layer');
        },
        dismissCard: () => layer.querySelector('section > div')?.remove(),
        finish: () => {
          for (const wrapper of layer.querySelectorAll('[data-chatgpt-assistant-response] > div')) wrapper.setAttribute('data-response-body', '00000000-0000-4000-8000-000000000501');
          trailing().replaceChildren(...frag('<button type="button" aria-label="Start Voice" data-state="closed"></button>'));
        },
      };
    },
  };
}

function begin(path = `/c/${UUID}`): { a: ChatAdapter; done: Array<{ turn: number; text: string; complete: boolean }>; trace: () => string[]; page: Page } {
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

/** The page's visibility as the browser tells it. */
function tab(visible: boolean): void {
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => (visible ? 'visible' : 'hidden') });
  document.dispatchEvent(new Event('visibilitychange'));
}

describe('ChatGPT: Skip on the which-reply-is-better card', () => {
  it('the card puts the state at needs_user; Skip is pressed once, 1500 ms after the card shows, and nothing else in it', async () => {
    const { a, page, trace } = begin();
    const c = page.addChoice('Version A', 'Version B');
    await flush();
    expect(a.state()).toBe('needs_user');
    await tick(SKIP_CARD_AFTER_MS - 1);
    expect(c.clicks).toEqual([]);
    expect(a.state()).toBe('needs_user');
    await tick(1);
    await flush();
    expect(c.clicks).toEqual(['Skip']);
    expect(trace()).toContain('site_card skip pressed');
    // The card stays (the site has not answered): still the user's state, and no second press, ever.
    await tick(SKIP_CARD_GONE_MS - 100);
    expect(a.state()).toBe('needs_user');
    await tick(60_000);
    expect(c.clicks).toEqual(['Skip']);
    expect(a.state()).toBe('needs_user');
    expect(trace().filter((x) => x === 'site_card skip pressed')).toHaveLength(1);
  });

  it('the word is matched in full and in any case: "skip" is pressed, "Skip this" and "Skipped" are not', async () => {
    const lower = begin();
    const c = lower.page.addChoice('Version A', 'Version B', { skip: ' skip ' });
    await flush();
    await tick(SKIP_CARD_AFTER_MS);
    expect(c.clicks).toEqual(['skip']);
    stop();
    for (const words of ['Skip this', 'Skipped']) {
      const { page, trace } = begin();
      const d = page.addChoice('Version A', 'Version B', { skip: words });
      await flush();
      await tick(20_000);
      expect(d.clicks).toEqual([]);
      expect(trace()).toContain('site_card skip none');
      stop();
    }
  });

  it('the tabs and "I prefer this option" are never pressed; asked to press them directly, the adapter refuses', async () => {
    const { a, page, trace } = begin();
    const c = page.addChoice('Version A', 'Version B');
    await flush();
    await tick(30_000);
    expect(c.clicks).toEqual(['Skip']);
    const press = (el: Element | null): boolean => (a as unknown as { press: (e: HTMLElement) => boolean }).press(el as HTMLElement);
    for (const word of ['Option 1', 'Option 2', 'I prefer this option', 'Skip']) {
      const btn = Array.from(c.layer.querySelectorAll('button')).find((b) => b.textContent === word) ?? null;
      expect(btn).not.toBeNull();
      expect(press(btn)).toBe(false);
    }
    expect(c.clicks).toEqual(['Skip']);
    expect(trace().filter((x) => x === 'press refused why=never_press')).toHaveLength(4);
  });

  it('with the setting off nothing is pressed; turned off while the wait runs, nothing is pressed either', async () => {
    const off = begin();
    off.a.setSkipCard(false);
    const c = off.page.addChoice('Version A', 'Version B');
    await flush();
    await tick(30_000);
    expect(c.clicks).toEqual([]);
    expect(off.a.state()).toBe('needs_user');
    expect(off.a.notes()).toEqual(['site_asks']);
    stop();
    const { a, page } = begin();
    const d = page.addChoice('Version A', 'Version B');
    await flush();
    await tick(SKIP_CARD_AFTER_MS - 500);
    a.setSkipCard(false);
    await tick(30_000);
    expect(d.clicks).toEqual([]);
  });

  it('when Galamay is not in use in the tab nothing is pressed', async () => {
    const { a, page } = begin();
    a.setActive(false);
    const c = page.addChoice('Version A', 'Version B');
    await flush();
    await tick(30_000);
    expect(c.clicks).toEqual([]);
    // Switched off while the wait runs: no press either.
    stop();
    const second = begin();
    const d = second.page.addChoice('Version A', 'Version B');
    await flush();
    await tick(SKIP_CARD_AFTER_MS - 500);
    second.a.setActive(false);
    await tick(30_000);
    expect(d.clicks).toEqual([]);
  });

  it('without a Skip button nothing is pressed, once is noted, and the state stays needs_user', async () => {
    const { a, page, trace } = begin();
    const c = page.addChoice('Version A', 'Version B', { skip: null });
    await flush();
    await tick(30_000);
    expect(c.clicks).toEqual([]);
    expect(a.state()).toBe('needs_user');
    expect(a.notes()).toEqual(['site_asks']);
    expect(trace().filter((x) => x === 'site_card skip none')).toHaveLength(1);
    expect(trace()).not.toContain('site_card skip pressed');
  });

  it('a disabled Skip, or two controls with the word, is not pressed', async () => {
    const { page, trace } = begin();
    const c = page.addChoice('Version A', 'Version B');
    await flush();
    const skip = Array.from(c.layer.querySelectorAll('button')).find((b) => b.textContent === 'Skip');
    skip?.setAttribute('disabled', '');
    await tick(20_000);
    expect(c.clicks).toEqual([]);
    expect(trace()).toContain('site_card skip none');
    stop();
    const two = begin();
    const d = two.page.addChoice('Version A', 'Version B');
    const extra = document.createElement('button');
    extra.type = 'button';
    extra.textContent = 'Skip';
    d.layer.querySelector('[data-paragen-exit-chrome]')?.append(extra);
    await flush();
    await tick(20_000);
    expect(d.clicks).toEqual([]);
  });

  it('a Skip outside the card is not pressed', async () => {
    const { page } = begin();
    const c = page.addChoice('Version A', 'Version B', { skip: null });
    const stray = document.createElement('button');
    stray.type = 'button';
    stray.textContent = 'Skip';
    const clicked: string[] = [];
    stray.addEventListener('click', () => clicked.push('stray'));
    c.layer.append(stray);
    await flush();
    await tick(20_000);
    expect(clicked).toEqual([]);
  });

  it('the card going puts the state back at ready; a second card later is skipped once too', async () => {
    const { a, page, trace } = begin();
    const first = page.addChoice('Version A', 'Version B');
    await flush();
    await tick(SKIP_CARD_AFTER_MS);
    expect(first.clicks).toEqual(['Skip']);
    first.resolve('shown');
    await flush();
    expect(a.state()).toBe('ready');
    expect(a.notes()).toEqual([]);
    await tick(10_000);
    expect(first.clicks).toEqual(['Skip']);
    const second = page.addChoice('Version C', 'Version D');
    await flush();
    expect(a.state()).toBe('needs_user');
    await tick(SKIP_CARD_AFTER_MS - 1);
    expect(second.clicks).toEqual([]);
    await tick(1);
    await flush();
    expect(second.clicks).toEqual(['Skip']);
    await tick(30_000);
    expect(first.clicks).toEqual(['Skip']);
    expect(second.clicks).toEqual(['Skip']);
    expect(trace().filter((x) => x === 'site_card skip pressed')).toHaveLength(2);
  });

  it('a card shown in a hidden tab is pressed 1500 ms after the tab is shown, not before', async () => {
    const { a, page } = begin();
    tab(false);
    const c = page.addChoice('Version A', 'Version B');
    await flush();
    await tick(60_000);
    expect(c.clicks).toEqual([]);
    expect(a.state()).toBe('needs_user');
    tab(true);
    await flush();
    await tick(SKIP_CARD_AFTER_MS - 1);
    expect(c.clicks).toEqual([]);
    await tick(1);
    await flush();
    expect(c.clicks).toEqual(['Skip']);
  });

  it('the setting is on in a new adapter, and the spec names the card by its layer, its controls and the word', () => {
    expect(spec.skipCard).toEqual({ card: '[data-paragen-layer="true"] [data-paragen-exit-chrome]', button: 'button[type="button"]', text: '^skip$' });
    expect(spec.neverPress).toContain('[data-paragen-layer="true"]');
    expect(spec.assistantIgnoreWithin).toBe('[inert], [aria-hidden="true"]');
  });
});

describe('ChatGPT: the version not shown is never the reply', () => {
  it('a version drawn first and hidden is skipped over: the reply is the one shown, and its tool call is the only one reported', async () => {
    const { a, done, page, trace } = begin();
    a.setSkipCard(false);
    await sendOne(a, 'List the folder');
    const c = page.addChoice('The shown version.', '{"calls":[{"id":"c9","tool":"fs.delete","args":{"path":"x"}}]}', { hiddenFirst: true });
    await flush();
    await tick(300);
    c.finish();
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    expect(done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    expect(trace().find((x) => x.startsWith('reply_seen'))).toMatch(/^reply_seen n=1 /);
  });

  it('the version shown last is the reply too, and the hidden one counts for no turn', async () => {
    const { a, done, page } = begin();
    a.setSkipCard(false);
    await sendOne(a, 'List the folder');
    const c = page.addChoice('The shown version.', 'The other version.');
    await flush();
    c.finish();
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    expect(done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    // The next message gets turn 2, not 3: the version not shown is not a reply, even if the site leaves it on the page.
    c.dismissCard();
    await flush();
    await sendOne(a, '[galamay results]\nok');
    expect(a.traceList().map((e) => e.text)).toContain('expect set turn=2 by=send');
  });
});

describe('ChatGPT: a finished reply is held while Skip is still to come', () => {
  it('is reported after the card is gone, with the version that stayed (the one shown)', async () => {
    const { a, done, page, trace } = begin();
    await sendOne(a, 'List the folder');
    const c = page.addChoice('The shown version.', 'The other version.');
    await flush();
    await tick(300);
    c.finish();
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    // Finished, settled, and the card is there with Skip still to be pressed: nothing is reported.
    expect(done).toEqual([]);
    expect(trace()).toContain('reply_held why=site_card');
    expect(a.notes()).toEqual([]);
    await tick(SKIP_CARD_AFTER_MS);
    await flush();
    expect(c.clicks).toEqual(['Skip']);
    expect(done).toEqual([]);
    c.resolve('shown');
    await flush();
    await tick(50);
    expect(done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    expect(a.state()).toBe('ready');
  });

  it('is reported with the other version when that is the one the site keeps, never the one that was dropped', async () => {
    const { a, done, page } = begin();
    await sendOne(a, 'List the folder');
    const c = page.addChoice('The first version.', 'The second version.');
    await flush();
    await tick(300);
    c.finish();
    await flush();
    await tick(SKIP_CARD_AFTER_MS + 100);
    expect(c.clicks).toEqual(['Skip']);
    expect(done).toEqual([]);
    c.resolve('hidden');
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    expect(done).toEqual([{ turn: 1, text: 'The second version.', complete: true }]);
  });

  it('is reported when the card is still there SKIP_CARD_GONE_MS after the press, and the state stays needs_user', async () => {
    const { a, done, page } = begin();
    await sendOne(a, 'List the folder');
    const c = page.addChoice('The shown version.', 'The other version.');
    await flush();
    await tick(300);
    c.finish();
    await flush();
    await tick(SKIP_CARD_AFTER_MS + SKIP_CARD_GONE_MS - 400);
    expect(c.clicks).toEqual(['Skip']);
    expect(done).toEqual([]);
    await tick(500);
    await flush();
    expect(done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    expect(a.state()).toBe('needs_user');
    expect(a.notes()).toEqual(['site_asks']);
    expect(c.clicks).toEqual(['Skip']);
  });

  it('is not held when there is no Skip button, or the setting is off', async () => {
    const none = begin();
    await sendOne(none.a, 'List the folder');
    const c = none.page.addChoice('The shown version.', 'The other version.', { skip: null });
    await flush();
    await tick(300);
    c.finish();
    await flush();
    await tick(SKIP_CARD_AFTER_MS + 100);
    expect(none.done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    stop();
    const off = begin();
    off.a.setSkipCard(false);
    await sendOne(off.a, 'List the folder');
    const d = off.page.addChoice('The shown version.', 'The other version.');
    await flush();
    await tick(300);
    d.finish();
    await flush();
    await tick(REPLY_SETTLE_MS + 100);
    expect(off.done).toEqual([{ turn: 1, text: 'The shown version.', complete: true }]);
    expect(d.clicks).toEqual([]);
  });
});

// @vitest-environment jsdom
/**
 * A page that takes the newest exchange out for a moment and draws it again
 * as new elements, without ids (ChatGPT, seen live on 2026-12-25): the reply
 * of the message before is never reported as the new one, and a call the AI
 * made earlier is not carried out twice.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ChatAdapter } from '../../src/content/adapter.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { $, adapterFor, addUser, box, openPage, reply, sendButton, type Seen } from './adapter-page.ts';

let adapter: ChatAdapter | null = null;
const tick = (ms = 0): Promise<unknown> => vi.advanceTimersByTimeAsync(ms);
const texts = (seen: Seen): string[] => seen.done.map((d) => d.text);
const users = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>(mockProvider.userMessage)];

function make(): { a: ChatAdapter; seen: Seen } {
  // No ids on this page's messages.
  const made = adapterFor({ messageId: '' });
  adapter = made.a;
  made.a.start();
  return made;
}
async function exchange(a: ChatAdapter, sent: string, answer: string): Promise<void> {
  const r = a.send(sent);
  await tick(5000);
  expect(await r).toEqual({ ok: true });
  reply(answer);
  await tick(5000);
}
/** The page takes its newest user message out; it is drawn again as a new element. */
const takeOut = (): (() => void) => {
  const el = users().at(-1) as HTMLElement;
  const text = el.textContent;
  el.remove();
  return () => void addUser(text);
};

beforeEach(() => {
  vi.useFakeTimers();
  openPage();
});
afterEach(() => {
  adapter?.dispose();
  adapter = null;
  vi.useRealTimers();
});

describe('a page that is slow to act on the send button', () => {
  /** Each press sends the text `after` ms later; until then it stays in the box (Gemini, seen live on 2026-12-25). */
  const slowSite = (after: number): { presses: () => number } => {
    let presses = 0;
    sendButton().addEventListener('click', (e) => {
      presses++;
      e.stopImmediatePropagation();
      const text = box().value;
      setTimeout(() => {
        addUser(text);
        box().value = '';
      }, after);
    }, { capture: true });
    return { presses: () => presses };
  };
  const begin = (after: number): { sent: Promise<unknown>; site: { presses: () => number } } => {
    const made = adapterFor();
    adapter = made.a;
    made.a.start();
    const site = slowSite(after);
    return { sent: made.a.send('[galamay results] one'), site };
  };

  it('is pressed once while it is frozen now and then, and the message goes out once', async () => {
    const { sent, site } = begin(15_000);
    await tick(100);
    expect(site.presses()).toBe(1);
    // The page gets to run a second late.
    vi.setSystemTime(Date.now() + 1000);
    await tick(20_000);
    expect(await sent).toEqual({ ok: true });
    expect(site.presses()).toBe(1);
    expect(users()).toHaveLength(1);
  });

  it('is pressed again after a long while when nothing came of it', async () => {
    const { site } = begin(60_000);
    await tick(100);
    vi.setSystemTime(Date.now() + 1000);
    await tick(18_000);
    expect(site.presses()).toBe(1);
    await tick(3000);
    expect(site.presses()).toBe(2);
  });

  it('is pressed again soon when the page runs well and ignored the press', async () => {
    const { site } = begin(60_000);
    // A new chat on Gemini took 2.9 seconds to show the message, with the text in the box until then.
    await tick(4500);
    expect(site.presses()).toBe(1);
    await tick(1500);
    expect(site.presses()).toBe(2);
    // Never more than that.
    await tick(60_000);
    expect(site.presses()).toBe(2);
  });
});

describe('a page that freezes while it draws a reply', () => {
  /** The quiet time passes by the clock, but the page gets to run only `late` ms after it. */
  const freeze = async (late: number): Promise<void> => {
    vi.setSystemTime(Date.now() + late);
    await tick(1500);
  };
  const begin = async (): Promise<{ seen: Seen; words: HTMLElement }> => {
    const made = adapterFor({ settleAfterDone: true, settleMs: 1500 });
    adapter = made.a;
    made.a.start();
    const r = made.a.send('[galamay results] one');
    await tick(1000);
    expect(await r).toEqual({ ok: true });
    reply('Here is the description');
    await tick(1);
    return { seen: made.seen, words: $('.msg-content') };
  };

  it('is not quiet only because the time went by: the rest of the reply is waited for', async () => {
    const { seen, words } = await begin();
    await freeze(2500);
    expect(texts(seen)).toEqual([]);
    words.textContent = 'Here is the description of the picture.';
    await tick(1600);
    expect(texts(seen)).toEqual(['Here is the description of the picture.']);
  });

  it('is not waited for without end', async () => {
    const { seen } = await begin();
    for (let i = 0; i < 2; i++) {
      await freeze(2500);
      expect(texts(seen)).toEqual([]);
    }
    await freeze(2500);
    expect(texts(seen)).toEqual(['Here is the description']);
  });
});

describe('a page that draws the newest exchange again', () => {
  it('while the message is out, the reply before it is not taken for the new one', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] one', 'write the file');
    const r = a.send('[galamay results] two');
    await tick(5000);
    expect(await r).toEqual({ ok: true });
    const back = takeOut();
    await tick(3000);
    expect(texts(seen)).toEqual(['write the file']);
    back();
    reply('read the file');
    await tick(5000);
    expect(texts(seen)).toEqual(['write the file', 'read the file']);
  });

  it('the same results sent twice: the reply belongs to the newest of them', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] it exists already', 'write the file');
    const r = a.send('[galamay results] it exists already');
    await tick(5000);
    expect(await r).toEqual({ ok: true });
    const back = takeOut();
    await tick(3000);
    back();
    await tick(3000);
    expect(texts(seen)).toEqual(['write the file']);
    reply('read the file');
    await tick(5000);
    expect(texts(seen)).toEqual(['write the file', 'read the file']);
  });

  it('also when the page draws the older messages again meanwhile', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] one', 'write the file');
    const r = a.send('[galamay results] two');
    await tick(5000);
    expect(await r).toEqual({ ok: true });
    const back = takeOut();
    const first = users()[0] as HTMLElement;
    first.replaceWith(first.cloneNode(true));
    await tick(3000);
    expect(texts(seen)).toEqual(['write the file']);
    back();
    reply('read the file');
    await tick(5000);
    expect(texts(seen)).toEqual(['write the file', 'read the file']);
  });

  it('the same results twice, and the older message drawn again: its reply is known and not taken again', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] it exists already', 'write the file');
    const r = a.send('[galamay results] it exists already');
    await tick(5000);
    expect(await r).toEqual({ ok: true });
    const back = takeOut();
    const first = users()[0] as HTMLElement;
    first.replaceWith(first.cloneNode(true));
    await tick(3000);
    expect(texts(seen)).toEqual(['write the file']);
    back();
    reply('read the file');
    await tick(5000);
    expect(texts(seen)).toEqual(['write the file', 'read the file']);
  });

  it('the same words in a new reply are a new reply', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] one', 'again');
    await exchange(a, '[galamay results] two', 'again');
    expect(texts(seen)).toEqual(['again', 'again']);
    expect($('#composer')).not.toBeNull();
  });
});

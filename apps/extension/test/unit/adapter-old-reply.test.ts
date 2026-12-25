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
import { $, adapterFor, addUser, openPage, reply, type Seen } from './adapter-page.ts';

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

  it('the same words in a new reply are a new reply', async () => {
    const { a, seen } = make();
    await exchange(a, '[galamay results] one', 'again');
    await exchange(a, '[galamay results] two', 'again');
    expect(texts(seen)).toEqual(['again', 'again']);
    expect($('#composer')).not.toBeNull();
  });
});

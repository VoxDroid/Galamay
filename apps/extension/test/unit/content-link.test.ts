// @vitest-environment jsdom
/**
 * The content script's connection to the background worker, which the browser
 * stops and starts again at will: what is kept for it meanwhile, what it is
 * told anew, and what happens when it does not come back. Also a send that
 * waits: for the tab to be shown, or for a site's short limit to pass.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';
import { mockProvider } from '../../src/providers/mock.ts';
import { parseContentMessage } from '../../src/shared/internal.ts';
import { $, box, el, reply, sendButton } from './adapter-page.ts';
import { chipWord, deliver, init, last, port, posted, startContent, stopContent, tick, userEnter, world, type Start } from './content-world.ts';

const RESULTS = '[galamay results]\nok';

async function start(o: Start = {}, over: Record<string, unknown> = {}): Promise<void> {
  await startContent(o);
  deliver(init(over));
  await tick(100);
}

const kinds = (): string[] => port().sent.map((m) => m.k);
/** The worker is stopped, and cannot be reached until `back`. */
function goAway(): void {
  world.refuses = true;
  port().drop();
}
async function back(): Promise<void> {
  world.refuses = false;
  await tick(5000);
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  stopContent();
  vi.useRealTimers();
});

describe('a background worker that is started again', () => {
  it('is greeted anew, then told what happened while it was gone, in order', async () => {
    await start();
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    goAway();
    await tick(2000);
    reply('Done.');
    await tick(5000);
    await back();
    expect(world.ports).toHaveLength(2);
    expect(port().sent[0]).toMatchObject({ k: 'hello', chatId: 'chat1', inflight: ['k1'], lost: 0 });
    const told = kinds().filter((k) => k === 'delivery' || k === 'assistant_done');
    expect(told).toEqual(['delivery', 'assistant_done']);
    // The send is over and told: the next hello names it no more.
    goAway();
    await back();
    expect(port().sent[0]).toMatchObject({ inflight: [] });
  });

  it('knows which sends the page is still typing', async () => {
    await start();
    box().value = 'a draft';
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    await tick(100);
    port().drop();
    await tick(100);
    expect(world.ports).toHaveLength(2);
    expect(port().sent[0]).toMatchObject({ k: 'hello', inflight: ['k1'] });
    await tick(10_000);
    expect(last('delivery')).toMatchObject({ key: 'k1', error: 'chat_busy' });
  });

  it('gets the page\'s next message at once when the port breaks under it', async () => {
    await start();
    const broken = port();
    world.postFails = (m) => m.k === 'user_message' && port() === broken;
    await userEnter('hello');
    await tick(1000);
    expect(world.ports).toHaveLength(2);
    expect(posted('user_message').map((m) => m.text)).toEqual(['hello']);
    expect(broken.sent.filter((m) => m.k === 'user_message')).toEqual([]);
  });

  it('is connected to again also when it closed the port itself', async () => {
    await start();
    port().drop(true);
    await tick(1000);
    expect(world.ports).toHaveLength(2);
    expect(port().sent[0]).toMatchObject({ k: 'hello', chatId: 'chat1' });
  });

  it('is not left for the old port when that one reports its end late', async () => {
    await start();
    const broken = port();
    world.postFails = (m) => m.k === 'user_message' && port() === broken;
    await userEnter('hello');
    await tick(1000);
    expect(world.ports).toHaveLength(2);
    broken.drop();
    await tick(10_000);
    expect(world.ports).toHaveLength(2);
    await userEnter('again');
    expect(port().sent.filter((m) => m.k === 'user_message')).toHaveLength(2);
  });

  it('is asked for less and less often, but at least every five seconds', async () => {
    await start();
    // The first title and the first look at the page are told: nothing else is said from here on.
    await tick(5000);
    const tried = world.tries.length;
    const from = Date.now();
    goAway();
    await tick(20_000);
    const waits = world.tries.slice(tried).map((t, i, all) => t - (i === 0 ? from : (all[i - 1] as number)));
    expect(waits.slice(0, 6)).toEqual([100, 200, 400, 800, 1600, 3200]);
    expect(Math.max(...waits)).toBe(5000);
    await back();
    // Connected again: the next loss is retried quickly.
    port().drop();
    await tick(100);
    expect(world.ports).toHaveLength(3);
  });

  it('is tried again when the greeting does not get through', async () => {
    await start();
    world.postFails = (m) => m.k === 'hello';
    port().drop();
    await tick(100);
    expect(port().sent).toEqual([]);
    world.postFails = () => false;
    await tick(10_000);
    expect(port().sent[0]).toMatchObject({ k: 'hello', chatId: 'chat1' });
  });

  it('is connected to at once when the user comes back to a page kept by the browser', async () => {
    await start();
    goAway();
    await tick(20_000);
    world.refuses = false;
    const before = world.ports.length;
    window.dispatchEvent(new Event('pageshow'));
    expect(world.ports).toHaveLength(before + 1);
    // Connected: another such event opens no second port.
    window.dispatchEvent(new Event('pageshow'));
    await tick(10_000);
    expect(world.ports).toHaveLength(before + 1);
  });

  it('is told how many messages did not fit while it was gone, once', async () => {
    await start();
    goAway();
    // Each change of what the site shows is one message kept for the worker.
    for (let i = 0; i < 520; i++) {
      if (i % 2 === 0) $('#banners').append(el('div', { id: 'captcha-challenge', text: 'check' }));
      else $('#banners').replaceChildren();
      await tick(1);
    }
    await back();
    const hello = port().sent[0];
    expect(hello?.k).toBe('hello');
    const lost = hello?.k === 'hello' ? hello.lost : 0;
    expect(lost).toBeGreaterThan(0);
    expect(port().sent.length).toBeGreaterThan(500);
    // Not all of them: the oldest went.
    expect(port().sent.length).toBeLessThan(515);
    deliver({ k: 'probe', rid: 'p', trace: true });
    expect(last('probe_result')?.trace?.some((t) => t.text.startsWith('report_dropped') && t.text.includes('why=outbox_full'))).toBe(true);
    goAway();
    await back();
    expect(port().sent[0]).toMatchObject({ k: 'hello', lost: 0 });
  });

  it('still gets a kept message that could not be posted the first time', async () => {
    await start();
    goAway();
    await userEnter('hello');
    let failed = false;
    world.postFails = (m) => {
      if (m.k !== 'user_message' || failed) return false;
      failed = true;
      return true;
    };
    await back();
    await tick(10_000);
    expect(failed).toBe(true);
    expect(posted('user_message').map((m) => m.text)).toEqual(['hello']);
  });
});

describe('a send pressed while the tab is in the background', () => {
  /** The site takes no press, as one that waits for its tab to be shown. */
  async function parked(): Promise<() => void> {
    await start();
    const good = sendButton();
    good.replaceWith(good.cloneNode(true));
    world.hidden = true;
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    await tick(60_000);
    return () => sendButton().replaceWith(good);
  }
  const show = async (): Promise<void> => {
    world.hidden = false;
    document.dispatchEvent(new Event('visibilitychange'));
    await tick(30_000);
  };

  it('waits for the tab, and a worker started meanwhile is told it does', async () => {
    const works = await parked();
    expect(posted('parked')).toEqual([{ k: 'parked', key: 'k1', on: true }]);
    expect(posted('delivery')).toEqual([]);
    port().drop();
    await tick(100);
    expect(port().sent.filter((m) => m.k === 'parked')).toEqual([{ k: 'parked', key: 'k1', on: true }]);
    works();
    await show();
    expect(world.taken).toEqual([RESULTS]);
    expect(last('parked')).toEqual({ k: 'parked', key: 'k1', on: false });
    expect(last('delivery')).toMatchObject({ key: 'k1', ok: true });
    port().drop();
    await tick(100);
    expect(port().sent.filter((m) => m.k === 'parked')).toEqual([]);
  });
});

/** The word that a wait is over, as main.ts writes it now: the background refuses it (see the test that says so). */
const refusedEndOfWait = (m: unknown): boolean => JSON.stringify(m) === JSON.stringify({ k: 'resend', at: null, attempt: 0, of: 0 });

describe('a site\'s short limit on messages', () => {
  // Kept out of the check of `stopContent`, so that the one fault is told by one test.
  afterEach(() => {
    world.invalid = world.invalid.filter((m) => !refusedEndOfWait(m));
  });
  const spec = {
    states: { ...mockProvider.states, messageCapText: { selector: '#nowhere', pattern: 'x', retry: { afterMs: 2000, times: 2 } } },
  };
  const limit = async (): Promise<void> => {
    $('#banners').append(el('div', { id: 'message-cap-banner', text: 'Too frequent' }));
    await tick(100);
  };
  /** A result of Galamay's went out and the site then refused it for the limit. */
  async function refused(): Promise<void> {
    await start({ spec });
    deliver({ k: 'chip', word: 'working' });
    deliver({ k: 'send_text', rid: 'r1', key: 'k1', text: RESULTS });
    await tick(1000);
    await limit();
  }

  it('is waited out: the panel hears when, the user is not asked, and the message is typed again once', async () => {
    const before = Date.now();
    await refused();
    const resend = last('resend');
    expect(resend).toMatchObject({ attempt: 1, of: 2 });
    expect(resend?.at).toBeGreaterThan(before + 2000);
    expect(last('state')?.state).toBe('busy');
    expect(chipWord()).toBe('working');
    $('#banners').replaceChildren();
    await tick(5000);
    expect(world.taken).toEqual([RESULTS, RESULTS]);
    expect(last('resend')?.at).toBeNull();
  });

  it('tells the background the wait is over in words it takes', async () => {
    await refused();
    $('#banners').replaceChildren();
    await tick(5000);
    const end = last('resend');
    expect(end?.at).toBeNull();
    expect(parseContentMessage(end)).not.toBeNull();
  });

  it('keeps a page the user attaches out of the box until the message has gone', async () => {
    await refused();
    deliver({ k: 'attach', rid: 'a1', name: 'pages.txt', text: 'the pages' });
    expect(last('attach_result')).toEqual({ k: 'attach_result', rid: 'a1', error: ATTACH_WORDS.waiting });
    expect(world.files).toEqual([]);
  });

  it('is shown as needing the user once the last try was refused too', async () => {
    await refused();
    await tick(30_000);
    expect(posted('resend').filter((r) => r.at !== null).map((r) => r.attempt)).toEqual([1, 2]);
    expect(last('resend')?.at).toBeNull();
    expect(last('state')?.state).toBe('message_cap');
    expect(chipWord()).toBe('needs you');
    expect(world.taken).toEqual([RESULTS]);
  });

  it('is waited out no more once the user writes in the chat', async () => {
    await refused();
    await userEnter('never mind');
    expect(last('resend')?.at).toBeNull();
    $('#banners').replaceChildren();
    await tick(30_000);
    expect(world.taken).toEqual([RESULTS, 'never mind']);
  });

  it('is waited out no more once another chat is open', async () => {
    await refused();
    history.pushState(null, '', '/c/chat2');
    $('#banners').replaceChildren();
    await tick(30_000);
    expect(last('resend')?.at).toBeNull();
    expect(world.taken).toEqual([RESULTS]);
  });
});

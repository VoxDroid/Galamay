/**
 * The background worker in the last of its turns, as a whole
 * (test/unit/worker-world.ts): a message the app wants typed at once while
 * another is still being typed, a chat page that is there before it has said
 * anything, and what the side panel is told about the files a site takes.
 */
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { mockProvider } from '../../src/providers/mock.ts';
import { answerTo, app, endWorker, openChat, openPanel, page, pass, resetWorld, snapshot, startWorker, told } from './worker-world.ts';

beforeEach(() => {
  vi.useFakeTimers();
  resetWorld();
});
afterEach(() => {
  endWorker();
  vi.doUnmock('#providers');
  vi.restoreAllMocks();
  vi.useRealTimers();
});
afterAll(() => vi.unstubAllGlobals());

describe('a message the app wants typed at once or not at all', () => {
  it('is answered busy while another one is still being typed on that page, and only on that page', async () => {
    await startWorker();
    const first = await openChat(1);
    const second = await openChat(2);
    app({ type: 'say', tab: 1, text: 'the first one' });
    // Long past the site's pause between messages: only the page's missing answer stands in the way.
    await pass(120_000);
    expect(first.of('say')).toHaveLength(1);
    const refused = app({ type: 'say', tab: 1, text: 'the second one', now: true });
    await pass(50);
    expect(answerTo(refused)).toMatchObject({ ok: false, error: 'chat_busy' });
    expect(first.of('say')).toHaveLength(1);
    app({ type: 'say', tab: 2, text: 'for the other chat', now: true });
    await pass(50);
    expect(second.of('say')).toMatchObject([{ text: 'for the other chat', now: true }]);
  });
});

describe('a chat page that has not said anything yet', () => {
  it('gets no settings of a chat, while the page beside it does', async () => {
    await startWorker();
    const known = await openChat(1);
    const silent = page(2);
    await pass();
    const side = await openPanel();
    side.say({ k: 'mode', mode: 'every' });
    await pass(200);
    expect(known.of('mode').at(-1)).toEqual({ k: 'mode', mode: 'every' });
    expect(silent.of('mode')).toEqual([]);
  });

  it('and goes again: the app is told of no chat that closed', async () => {
    await startWorker();
    const silent = page(2);
    await pass();
    silent.close();
    await pass(60_000);
    expect(told('chat_closed')).toEqual([]);
  });
});

describe('what the side panel is told about files', () => {
  it('says for each site whether it takes none, was seen to take them, or is not confirmed', async () => {
    const recorded = (verified: boolean) => ({ via: ['paste' as const], added: '.file', verified });
    vi.doMock('#providers', async (original) => ({
      ...(await original<typeof import('../../src/providers/registry.dev.ts')>()),
      PROVIDERS: [
        { ...mockProvider, id: 'none', attach: 'none' },
        { ...mockProvider, id: 'seen', attach: recorded(true) },
        { ...mockProvider, id: 'recorded', attach: recorded(false) },
        { ...mockProvider, id: 'general', attach: 'generic' },
      ],
    }));
    await startWorker();
    const side = await openPanel();
    expect((snapshot(side)['providers'] as Array<{ id: string; attach: string }>).map((p) => [p.id, p.attach])).toEqual([
      ['none', 'none'],
      ['seen', 'verified'],
      ['recorded', 'unconfirmed'],
      ['general', 'unconfirmed'],
    ]);
  });
});

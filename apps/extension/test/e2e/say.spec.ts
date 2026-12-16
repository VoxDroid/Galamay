/**
 * `say`: the app asks for a message to be typed and sent as the user's own.
 * It arrives at the app as an ordinary `user_message` (with the instruction
 * block put in front on the first message of a chat in use, as for a typed
 * one), never as a result of Galamay's; the mock chat's reply is read as
 * usual. While the AI writes, or the message box holds a draft, it is
 * refused at once with `chat_busy` and nothing is typed.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, userSends, INSTRUCTIONS } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

type Mock = { mockChat: { enqueue(r: Record<string, unknown>): void; sent(): string[] } };

const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as Mock).mockChat.sent());
const enqueue = (page: Page, r: Record<string, unknown>): Promise<void> => page.evaluate((x) => (window as unknown as Mock).mockChat.enqueue(x), r);

async function say(engine: FakeEngine, tab: number, text: string) {
  const id = engine.send({ type: 'say', tab, text });
  return engine.waitFor('delivery', (m) => m.re === id, 20_000);
}

test.describe('say', () => {
  test('into an empty ready chat: sent, reported as a user message, the reply read as usual', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const d = await say(engine, tab, 'Please run the tests again.');
    expect(d).toMatchObject({ ok: true });
    expect(await sent(page)).toEqual(['Please run the tests again.']);
    const user = await engine.waitFor('user_message');
    expect(user.text).toBe('Please run the tests again.');
    const done = await engine.waitFor('assistant_done', (m) => m.turn === 1);
    expect(done.complete).toBe(true);
    // Not a result of Galamay's: no message of its own was typed, so nothing was marked or counted.
    expect(engine.all('user_message')).toHaveLength(1);
    expect((await sent(page)).filter((t) => t.startsWith('[galamay'))).toEqual([]);
  });

  test('for a chat the tab shows no more: chat_changed, nothing typed', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const id = engine.send({ type: 'say', tab, text: 'for another chat', chat: 'another-chat' });
    expect(await engine.waitFor('delivery', (m) => m.re === id, 20_000)).toMatchObject({ ok: false, error: 'chat_changed' });
    expect(await sent(page)).toEqual([]);
    const chat = engine.all('chat_ready').at(-1)?.chat;
    const own = engine.send({ type: 'say', tab, text: 'for this one', chat });
    expect(await engine.waitFor('delivery', (m) => m.re === own, 20_000)).toMatchObject({ ok: true });
  });

  test('a text with the [galamay marker is the user\'s message too', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    expect(await say(engine, tab, '[galamay results] not a result')).toMatchObject({ ok: true });
    expect((await engine.waitFor('user_message')).text).toBe('[galamay results] not a result');
  });

  test('while the AI is writing: chat_busy at once, nothing typed', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await enqueue(page, { text: 'slow reply '.repeat(90), chunks: 90, delayMs: 100 });
    await userSends(page, 'a question');
    await expect(page.locator('#stop')).toBeVisible();
    const started = Date.now();
    const d = await say(engine, tab, 'now');
    expect(d).toMatchObject({ ok: false, error: 'chat_busy' });
    // Answered at once, not held for the few seconds a result is.
    expect(Date.now() - started).toBeLessThan(2500);
    expect(await sent(page)).toEqual(['a question']);
  });

  test('a draft in the message box: chat_busy and the draft is untouched', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await page.locator('#composer').click();
    await page.keyboard.insertText('my unfinished draft');
    const d = await say(engine, tab, 'now');
    expect(d).toMatchObject({ ok: false, error: 'chat_busy' });
    await expect(page.locator('#composer')).toHaveValue('my unfinished draft');
    expect(await sent(page)).toEqual([]);
    // The draft still goes out as the user's own message afterwards.
    await page.keyboard.press('Enter');
    expect((await engine.waitFor('user_message')).text).toBe('my unfinished draft');
  });

  test('a tab that is not a chat page is refused', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    await openChat(context, engine);
    const d = await say(engine, 999_999, 'now');
    expect(d).toMatchObject({ ok: false });
    expect(['unknown_tab', 'tab_not_available']).toContain(d.error);
  });

  test('the first message of a chat in use gets the instruction block, and is reported as said', async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    expect(await say(engine, tab, 'Sort my files')).toMatchObject({ ok: true });
    const user = await engine.waitFor('user_message');
    expect(user.text).toBe('Sort my files');
    await engine.waitFor('assistant_done', (m) => m.turn === 1);
    const all = await sent(page);
    expect(all).toHaveLength(1);
    expect(all[0]).toBe(`${INSTRUCTIONS}\n\nSort my files`);
    // The second message of the chat carries no second block.
    expect(await say(engine, tab, 'And the next')).toMatchObject({ ok: true });
    await engine.waitFor('assistant_done', (m) => m.turn === 2);
    expect((await sent(page))[1]).toBe('And the next');
  });
});

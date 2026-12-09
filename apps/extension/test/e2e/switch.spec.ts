/**
 * Galamay on or off, from the side panel: off, the chat page is the site's
 * own (no block, no interception, nothing typed, nothing read or reported);
 * on again, a chat that never got the block gets it in front of the next
 * message, once. The setting outlives a worker restart and applies at once
 * to every open chat page.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, userSends, stopServiceWorker, INSTRUCTIONS } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

type Mock = {
  mockChat: {
    sent(): string[];
    messages(): Array<{ role: string; text: string; status: string }>;
    composerModel(): string;
  };
};

const SWITCHED_OFF = 'Galamay is switched off in the browser';

const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as Mock).mockChat.sent());
const replies = async (page: Page): Promise<number> =>
  (await page.evaluate(() => (window as unknown as Mock).mockChat.messages())).filter((m) => m.role === 'assistant' && m.status === 'done').length;

async function deliver(engine: FakeEngine, msg: { tab: number; task: string; seq: number; text: string }, timeout = 15_000) {
  const id = engine.send({ type: 'send_text', ...msg });
  return engine.waitFor('delivery', (m) => m.re === id, timeout);
}

async function switchAll(panel: Page, on: boolean): Promise<void> {
  const box = panel.getByTestId('switch-on');
  if ((await box.isChecked()) !== on) await box.click();
  await expect(box).toBeChecked({ checked: on });
  await expect(panel.getByTestId('switches')).toContainText(on ? 'Galamay is on' : 'Galamay is off');
}

test.describe('Galamay on or off', () => {
  test('on, then off: the chat is the site\'s own and nothing is reported; on again: the block goes in front of the next message, once', async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('switch-on')).toBeChecked();

    await switchAll(panel, false);
    await expect(panel.getByTestId('off-note')).toBeVisible();
    const before = engine.mark();
    await userSends(page, 'a normal chat');
    await expect.poll(() => replies(page)).toBe(1);
    await page.waitForTimeout(800);
    // Sent exactly as typed, by the page itself; nothing went to the app.
    expect(await sent(page)).toEqual(['a normal chat']);
    expect(engine.received.slice(before).filter((m) => m.type === 'user_message' || m.type === 'assistant_done')).toEqual([]);

    // A text the app asks to type is refused in plain words, and nothing is typed.
    expect(await deliver(engine, { tab, task: 'w1', seq: 1, text: '[galamay results]\nwhile off' })).toMatchObject({ ok: false, error: SWITCHED_OFF });
    await page.waitForTimeout(500);
    expect(await sent(page)).toEqual(['a normal chat']);
    expect(await page.evaluate(() => (window as unknown as Mock).mockChat.composerModel())).toBe('');

    // On again, in the same chat: the block goes in front of the next message, once.
    await switchAll(panel, true);
    await userSends(page, 'now with Galamay');
    const asked = await engine.waitFor('user_message', (m) => m.tab === tab, 10_000, before);
    expect(asked.text).toBe('now with Galamay');
    await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, before);
    await userSends(page, 'and again');
    await engine.waitFor('user_message', (m) => m.tab === tab && m.text === 'and again', 10_000, before);
    expect(await sent(page)).toEqual(['a normal chat', `${INSTRUCTIONS}\n\nnow with Galamay`, 'and again']);
    await expect.poll(() => engine.received.slice(before).filter((m) => m.type === 'assistant_done').length, { timeout: 15_000 }).toBe(2);
    // The refused text is typed once Galamay is on and the app asks again.
    expect(await deliver(engine, { tab, task: 'w1', seq: 1, text: '[galamay results]\nwhile off' })).toMatchObject({ ok: true });
  });

  test('switched off while a task goes on: the panel says how to let it go on, and the app is refused what it asks to type', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'running' });
    await expect(panel.getByTestId('task-state')).toBeVisible();
    await switchAll(panel, false);
    await expect(panel.getByTestId('switched-off-task')).toHaveText(/Galamay is switched off in the browser\. Switch it on to let the task go on\./);
    expect(await deliver(engine, { tab, task: 'k1', seq: 1, text: '[galamay results]\nr' })).toMatchObject({ ok: false, error: SWITCHED_OFF });
    // The app pauses the task with its reason; the panel still says how to let it go on.
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'paused', reason: `Galamay could not type its message into the chat ("${SWITCHED_OFF}"). Check the chat, then send a message to let the task go on.` });
    await expect(panel.getByTestId('switched-off-task')).toBeVisible();
    expect(await sent(page)).toEqual([]);
    await switchAll(panel, true);
    await expect(panel.getByTestId('switched-off-task')).toHaveCount(0);
  });

  test('off outlives a worker restart and a page reload, and applies to every open chat page at once', async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const first = await openChat(context, engine);
    const second = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, first.tab);
    await switchAll(panel, false);
    await panel.close();

    const before = engine.mark();
    await stopServiceWorker(context, extensionId);
    await engine.waitSession(before);
    await first.page.reload();
    await engine.waitFor('chat_ready', (m) => m.tab === first.tab, 15_000, before);
    await userSends(first.page, 'after the restart');
    await userSends(second.page, 'in the other tab');
    await expect.poll(() => replies(second.page)).toBe(1);
    await first.page.waitForTimeout(800);
    expect(await sent(first.page)).toEqual(['after the restart']);
    expect(await sent(second.page)).toEqual(['in the other tab']);
    expect(engine.received.slice(before).filter((m) => m.type === 'user_message')).toEqual([]);

    const again = await openPanel(context, extensionId, second.tab);
    await expect(again.getByTestId('switch-on')).not.toBeChecked();
    await switchAll(again, true);
    await userSends(second.page, 'on again');
    await engine.waitFor('user_message', (m) => m.tab === second.tab && m.text === 'on again', 10_000, before);
    expect((await sent(second.page)).at(-1)).toBe(`${INSTRUCTIONS}\n\non again`);
  });

  test('off for this site only: the chat site is left alone while Galamay stays on', async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const site = panel.getByTestId('switch-site');
    await expect(site).toBeChecked();
    await site.click();
    await expect(site).not.toBeChecked();
    await expect(panel.getByTestId('switch-on')).toBeChecked();
    const before = engine.mark();
    await userSends(page, 'site off');
    await expect.poll(() => replies(page)).toBe(1);
    await page.waitForTimeout(800);
    expect(await sent(page)).toEqual(['site off']);
    expect(engine.received.slice(before).filter((m) => m.type === 'user_message')).toEqual([]);
    await site.click();
    await expect(site).toBeChecked();
    await userSends(page, 'site on');
    await engine.waitFor('user_message', (m) => m.tab === tab && m.text === 'site on', 10_000, before);
    expect((await sent(page)).at(-1)).toBe(`${INSTRUCTIONS}\n\nsite on`);
  });
});

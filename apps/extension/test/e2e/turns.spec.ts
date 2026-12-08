/**
 * Which message is which, decided by element and never by position
 * (README, "Turns and Galamay's own text"): history the page loads above
 * is never new and never takes a reply's place; text Galamay typed is its
 * own however it goes out; a reply written again keeps the turn it replaces;
 * and a send whose record cannot be stored is not typed.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

type Mock = {
  mockChat: {
    enqueue(reply: { text: string; chunks?: number; delayMs?: number }): void;
    sent(): string[];
    composerModel(): string;
    holdSendButton(ms: number): void;
    prependHistory(pairs: number, opts?: { redraw?: boolean }): void;
    regenerate(): boolean;
  };
};

const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as Mock).mockChat.sent());
const composer = (page: Page): Promise<string> => page.evaluate(() => (window as unknown as Mock).mockChat.composerModel());
const enqueue = (page: Page, reply: { text: string; chunks?: number; delayMs?: number }): Promise<void> =>
  page.evaluate((r) => (window as unknown as Mock).mockChat.enqueue(r), reply);
const prepend = (page: Page, pairs: number, redraw = false): Promise<void> =>
  page.evaluate(([n, r]) => (window as unknown as Mock).mockChat.prependHistory(n, { redraw: r }), [pairs, redraw] as const);
const regenerate = (page: Page): Promise<boolean> => page.evaluate(() => (window as unknown as Mock).mockChat.regenerate());
const holdSend = (page: Page, ms: number): Promise<void> => page.evaluate((n) => (window as unknown as Mock).mockChat.holdSendButton(n), ms);

async function deliver(engine: FakeEngine, msg: { tab: number; task: string; seq: number; text: string }, timeout = 15_000) {
  const id = engine.send({ type: 'send_text', ...msg });
  return engine.waitFor('delivery', (m) => m.re === id, timeout);
}

test.describe('turns and history', () => {
  for (const redraw of [false, true]) {
    test(`older history loaded above while a reply streams is not reported as the new turn (${redraw ? 'whole list drawn anew' : 'put in above'})`, async ({ context, extensionId, engine }) => {
      await pair(context, extensionId, engine);
      const { page, tab } = await openChat(context, engine);
      await enqueue(page, { text: 'The new reply, written slowly.', chunks: 6, delayMs: 250 });
      const id = engine.send({ type: 'send_text', tab, task: 'h1', seq: 1, text: '[galamay results]\nh1' });
      await expect(page.locator('[data-role="assistant"][data-status="streaming"]')).toHaveCount(1);
      await prepend(page, 3, redraw);
      const done = await engine.waitFor('assistant_done', () => true, 15_000);
      expect(done).toMatchObject({ turn: 1, text: 'The new reply, written slowly.', complete: true });
      expect((await engine.waitFor('delivery', (m) => m.re === id)).ok).toBe(true);
      await page.waitForTimeout(800);
      expect(engine.all('assistant_done')).toHaveLength(1);
      expect(engine.all('user_message')).toHaveLength(0);
    });
  }

  test('history loaded above never shifts the turn of the next reply onto a used one', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    expect(await deliver(engine, { tab, task: 'h2', seq: 1, text: '[galamay results]\none' })).toMatchObject({ ok: true });
    const first = await engine.waitFor('assistant_done', () => true);
    await prepend(page, 4);
    expect(await deliver(engine, { tab, task: 'h2', seq: 2, text: '[galamay results]\ntwo' })).toMatchObject({ ok: true });
    const second = await engine.waitFor('assistant_done', (m) => m.turn !== first.turn);
    expect(second.turn).toBeGreaterThan(first.turn);
    expect(engine.all('user_message')).toHaveLength(0);
  });
});

test.describe("Galamay's own text", () => {
  test('the user presses Enter while results wait in the composer: one send, typed once, no user message', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await holdSend(page, 2500);
    const text = '[galamay results]\nsent by the user pressing Enter';
    const id = engine.send({ type: 'send_text', tab, task: 'o1', seq: 1, text });
    await expect.poll(() => composer(page)).toBe(text);
    await page.locator('#composer').press('Enter');
    expect(await engine.waitFor('delivery', (m) => m.re === id)).toMatchObject({ ok: true });
    await engine.waitFor('assistant_done', () => true);
    await page.waitForTimeout(800);
    expect((await sent(page)).filter((t) => t === text)).toHaveLength(1);
    expect(engine.all('user_message')).toHaveLength(0);
    expect(engine.all('delivery').filter((d) => d.re === id)).toHaveLength(1);
  });
});

test.describe('a reply written again', () => {
  test('a regenerated reply keeps its turn; when the app has used that turn, the panel says its calls were not run', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    expect(await deliver(engine, { tab, task: 'r1', seq: 1, text: '[galamay results]\nr1' })).toMatchObject({ ok: true });
    const first = await engine.waitFor('assistant_done', () => true);
    await enqueue(page, { text: 'A different answer.' });
    expect(await regenerate(page)).toBe(true);
    const again = await engine.waitFor('assistant_done', (m) => m.text === 'A different answer.');
    expect(again.turn).toBe(first.turn);
    engine.send({ type: 'error', re: again.id, code: 'turn_used', message: 'Turn already used.' });
    const notice = panel.getByTestId('tab-notice');
    await expect(notice).toHaveAttribute('data-kind', 'replaced');
    await expect(notice).toContainText('Nothing ran');
    await expect(notice).not.toContainText('turn_used');
  });
});

test.describe('send records', () => {
  test('a send whose record cannot be stored is not typed, and the app is told so', async ({ context, extensionId, engine, serviceWorker }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await serviceWorker.evaluate(() => {
      const area = chrome.storage.local as unknown as { set: (items: object) => Promise<void> };
      area.set = () => Promise.reject(new Error('QUOTA_BYTES quota exceeded'));
    });
    const text = '[galamay results]\nnot recorded';
    expect(await deliver(engine, { tab, task: 'n1', seq: 1, text })).toMatchObject({ ok: false, error: 'not_recorded' });
    await page.waitForTimeout(500);
    expect(await sent(page)).not.toContain(text);
    expect(await composer(page)).toBe('');
  });
});

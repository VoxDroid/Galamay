/**
 * `send_text` by `(task, seq)`: each is typed at most once, across
 * reconnects, worker restarts and page reloads; a repeat gets the earlier
 * answer. And the rich-editor composer gets exactly the text that was sent.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, stopServiceWorker, MOCK_URL } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

type Mock = {
  mockChat: {
    sent(): string[];
    composerModel(): string;
    editor(): string;
    holdSendButton(ms: number): void;
  };
};

const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as Mock).mockChat.sent());
const count = async (page: Page, text: string): Promise<number> => (await sent(page)).filter((t) => t === text).length;
const holdSend = (page: Page, ms: number): Promise<void> =>
  page.evaluate((n) => (window as unknown as Mock).mockChat.holdSendButton(n), ms);

async function deliver(engine: FakeEngine, msg: { tab: number; task: string; seq: number; text: string }, timeout = 15_000) {
  const id = engine.send({ type: 'send_text', ...msg });
  return engine.waitFor('delivery', (m) => m.re === id, timeout);
}

test.describe('send_text by (task, seq)', () => {
  test('the same text twice with a new seq is typed twice; a repeated seq is answered without typing', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nsame result twice';
    expect(await deliver(engine, { tab, task: 'q1', seq: 1, text })).toMatchObject({ ok: true });
    await engine.waitFor('assistant_done', (m) => m.turn === 1);
    expect(await deliver(engine, { tab, task: 'q1', seq: 2, text })).toMatchObject({ ok: true });
    await engine.waitFor('assistant_done', (m) => m.turn === 2);
    expect(await count(page, text)).toBe(2);

    // The engine repeats seq 2 (it did not hear back in time): same answer, nothing typed.
    expect(await deliver(engine, { tab, task: 'q1', seq: 2, text })).toMatchObject({ ok: true });
    await page.waitForTimeout(700);
    expect(await count(page, text)).toBe(2);
    expect(engine.all('assistant_done')).toHaveLength(2);
  });

  test('a repeat after a service worker restart is answered from storage, not typed again', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\ntyped before the restart';
    expect(await deliver(engine, { tab, task: 'q2', seq: 1, text })).toMatchObject({ ok: true });
    await engine.waitFor('assistant_done', (m) => m.turn === 1);

    const before = engine.mark();
    await stopServiceWorker(context, extensionId);
    await engine.waitSession(before);
    await engine.waitFor('chat_ready', (m) => m.tab === tab, 15_000, before);
    expect(await deliver(engine, { tab, task: 'q2', seq: 1, text })).toMatchObject({ ok: true });
    await page.waitForTimeout(700);
    expect(await count(page, text)).toBe(1);

    // Another task with the same seq and text is a different send.
    expect(await deliver(engine, { tab, task: 'q3', seq: 1, text })).toMatchObject({ ok: true });
    expect(await count(page, text)).toBe(2);
  });

  test('the worker stops the moment it has answered: the stored result answers the repeat', async ({ context, extensionId, engine }) => {
    // The answer goes out only once the result is stored. Were it sent first, a stop in
    // between would leave the send pending in storage, to be taken for one the page lost.
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nanswered, then stopped';
    expect(await deliver(engine, { tab, task: 'q8', seq: 1, text })).toMatchObject({ ok: true });
    const before = engine.mark();
    await stopServiceWorker(context, extensionId);
    await engine.waitSession(before);
    await engine.waitFor('chat_ready', (m) => m.tab === tab, 15_000, before);
    expect(await deliver(engine, { tab, task: 'q8', seq: 1, text })).toMatchObject({ ok: true });
    await page.waitForTimeout(700);
    expect(await count(page, text)).toBe(1);
  });

  test('the worker restarts while the text is being typed: it is typed once and the repeat gets the result', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\ntyping across a restart';
    await holdSend(page, 2500);
    engine.send({ type: 'send_text', tab, task: 'q4', seq: 1, text });
    await page.waitForTimeout(200);
    const before = engine.mark();
    await stopServiceWorker(context, extensionId);
    await engine.waitSession(before);
    expect(await deliver(engine, { tab, task: 'q4', seq: 1, text })).toMatchObject({ ok: true });
    await expect.poll(() => count(page, text)).toBe(1);
    await page.waitForTimeout(700);
    expect(await count(page, text)).toBe(1);
  });

  test('the page reloads while typing: page_left_during_send, and a repeat is never typed', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nmaybe sent, maybe not';
    await holdSend(page, 3000);
    const id = engine.send({ type: 'send_text', tab, task: 'q5', seq: 1, text });
    await expect.poll(() => page.locator('#composer').inputValue()).toBe(text);
    await page.reload();
    expect(await engine.waitFor('delivery', (m) => m.re === id)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    await expect(page.locator('#composer')).toBeVisible();

    // Against the protocol, the engine asks again: the answer stays the same and nothing is typed.
    expect(await deliver(engine, { tab, task: 'q5', seq: 1, text })).toMatchObject({ ok: false, error: 'page_left_during_send' });
    await page.waitForTimeout(1000);
    expect(await count(page, text)).toBe(0);
    await expect(page.locator('#composer')).toHaveValue('');
  });

  test('the page reloads while the worker is stopped: the lost send is not typed again', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nlost with the page and the worker';
    await holdSend(page, 3000);
    engine.send({ type: 'send_text', tab, task: 'q6', seq: 1, text });
    await expect.poll(() => page.locator('#composer').inputValue()).toBe(text);
    const before = engine.mark();
    await stopServiceWorker(context, extensionId);
    await page.reload();
    await engine.waitSession(before);
    await engine.waitFor('chat_ready', (m) => m.tab === tab && m.state === 'ready', 15_000, before);
    expect(await deliver(engine, { tab, task: 'q6', seq: 1, text })).toMatchObject({ ok: false, error: 'page_left_during_send' });
    await page.waitForTimeout(1000);
    expect(await count(page, text)).toBe(0);
  });

  test('a failure that typed nothing can be retried with the same seq', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await page.locator('#composer').click();
    await page.keyboard.insertText('draft');
    const text = '[galamay results]\nretry me';
    expect(await deliver(engine, { tab, task: 'q7', seq: 1, text })).toMatchObject({ ok: false, error: 'composer_not_empty' });
    await page.locator('#composer').fill('');
    expect(await deliver(engine, { tab, task: 'q7', seq: 1, text })).toMatchObject({ ok: true });
    expect(await count(page, text)).toBe(1);
  });
});

test.describe('rich-editor composer', () => {
  const SUPPLEMENTARY = '\u{1D11E}\u{20BB7}\u{10348}\u{1D400}';
  const twentyThousand = (): string => {
    const head = '[galamay results]\n';
    let body = '';
    let i = 0;
    while (head.length + body.length < 20_000) body += `${String(i++).padStart(5, '0')} ${'abcdefghij'.repeat(9)}\n`;
    return (head + body).slice(0, 20_000);
  };
  const CASES: Array<[string, string]> = [
    ['multi-line text', '[galamay results]\nline one\nline two\n\nline four after a blank line'],
    ['blank lines at the start of the body and at the end', '[galamay results]\n\n\n\n  indented after three blank lines\n\n\n'],
    ['20,000 characters', twentyThousand()],
    ['characters outside the basic plane', `[galamay results]\n${SUPPLEMENTARY} between ${SUPPLEMENTARY}\n${SUPPLEMENTARY}`],
  ];

  test('send_text puts exactly the sent text into the editor model', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine, `${MOCK_URL}?editor=rich`);
    expect(await page.evaluate(() => (window as unknown as Mock).mockChat.editor())).toBe('rich');
    expect(CASES[2]?.[1]).toHaveLength(20_000);
    let seq = 0;
    for (const [what, text] of CASES) {
      seq++;
      const d = await deliver(engine, { tab, task: 'rich', seq, text }, 30_000);
      expect(d, what).toMatchObject({ ok: true });
      expect((await sent(page)).at(-1), what).toBe(text);
      await engine.waitFor('assistant_done', (m) => m.turn === seq, 15_000);
      expect(await page.evaluate(() => (window as unknown as Mock).mockChat.composerModel()), what).toBe('');
    }
    expect(await sent(page)).toEqual(CASES.map(([, t]) => t));
  });

  test('a direct DOM write is not taken by the editor, and the send button stays disabled', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine, `${MOCK_URL}?editor=rich`);
    await page.evaluate(() => {
      const c = document.querySelector('#composer');
      if (c) c.textContent = 'written around the editor';
    });
    expect(await page.evaluate(() => (window as unknown as Mock).mockChat.composerModel())).toBe('');
    await expect(page.locator('#send')).toBeDisabled();
  });
});

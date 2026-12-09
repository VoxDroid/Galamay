/**
 * Link version 2 end to end: a service worker restart in the middle of the
 * session exchange, a reply too large to act on, a request that changed
 * after the user saw it, requests that come in parts, and paths drawn with
 * the app's separators.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, pageUrl, userSends, stopServiceWorker, readChanges } from './fixtures.ts';
import { REPLY_MAX_CHARS } from '../../src/shared/protocol.ts';

type Mock = { mockChat: { enqueue(r: Record<string, unknown>): void } };
const enqueue = (page: Page, reply: Record<string, unknown>): Promise<void> =>
  page.evaluate((r) => (window as unknown as Mock).mockChat.enqueue(r), reply);

const write = (id: string, path: string): Record<string, unknown> => ({
  call_id: id,
  tool: 'fs.write',
  summary: `Create ${path}`,
  risk: 'write',
  reversible: true,
  reason: 'Creating files needs your approval.',
  effects: [{ op: 'write', path }],
});

test.describe('link version 2', () => {
  test('the service worker stops in the middle of the exchange: a new exchange with fresh nonces, the pairing kept', async ({ context, extensionId, engine, serviceWorker }) => {
    await pair(context, extensionId, engine);
    const stored = await serviceWorker.evaluate(async () => (await chrome.storage.local.get('galamay.pairing'))['galamay.pairing']);
    // The app restarts and answers `prove` with nothing: the exchange stays open.
    engine.holdWelcome = true;
    await engine.stop();
    const before = engine.mark();
    await engine.start();
    await engine.waitFor('prove', () => true, 30_000, before);
    await stopServiceWorker(context, extensionId);
    engine.holdWelcome = false;
    const after = engine.mark();
    // Something wakes the extension: a panel is opened.
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await engine.waitSession(after);
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
    const hellos = engine.all('hello');
    const nonces = new Set(hellos.map((h) => h.nonce));
    expect(nonces.size).toBe(hellos.length);
    const proves = engine.all('prove');
    expect(new Set(proves.map((p) => p.proof)).size).toBe(proves.length);
    let [sw] = context.serviceWorkers();
    sw ??= await context.waitForEvent('serviceworker');
    expect(await sw.evaluate(async () => (await chrome.storage.local.get('galamay.pairing'))['galamay.pairing'])).toEqual(stored);
  });

  test('a reply over the limit is reported as too large, without its text, and the panel says so', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const text = 'a'.repeat(REPLY_MAX_CHARS + 500);
    await enqueue(page, { text, chunks: 1 });
    await userSends(page, 'write a very long answer');
    const done = await engine.waitFor('assistant_done', (m) => m.tab === tab, 30_000);
    expect('text' in done).toBe(false);
    expect('oversize' in done && done.oversize.limit).toBe(REPLY_MAX_CHARS);
    expect('oversize' in done && done.oversize.chars).toBeGreaterThan(REPLY_MAX_CHARS);
    const notice = panel.getByTestId('tab-notice');
    await expect(notice).toHaveAttribute('data-kind', 'oversize');
    await expect(notice).toContainText('too large');
    await expect(notice).toContainText('nothing in it was run');
    await panel.getByTestId('dismiss-notice').click();
    await expect(notice).toHaveCount(0);
  });

  test('a request that changed after the user saw it: nothing is decided, the panel says so and asks again', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'm1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'm1', calls: [write('c1', '/home/me/a.txt')] });
    await readChanges(panel);
    await expect(panel.getByTestId('allow-call')).toBeEnabled();
    const shown = await panel.getByTestId('effect-path').textContent();
    // The app plans again; its new request has not reached the panel yet.
    engine.changePreview('m1', 'c1');
    const before = engine.mark();
    await panel.getByTestId('allow-call').click();
    const sent = await engine.waitFor('decision', () => true, 10_000, before);
    expect(sent.calls).toHaveLength(1);
    const error = panel.getByTestId('task-error');
    await expect(error).toHaveAttribute('data-code', 'preview_mismatch');
    await expect(error).toContainText('nothing was approved or denied');
    // The request is offered again, unanswered.
    await expect(panel.getByTestId('allow-call')).toBeEnabled();
    expect(await panel.getByTestId('effect-path').textContent()).toBe(shown);
    // The app's new request arrives: it replaces the old one, the note stays until answered.
    engine.send({ type: 'approval', tab, task: 'm1', calls: [write('c1', '/home/me/b.txt')] });
    await expect(panel.getByTestId('effect-path')).toHaveText('/home/me/b.txt');
    await expect(error).toBeVisible();
    // What it will change is new: it is read before it can be answered.
    await expect(panel.getByTestId('locked-hint')).toBeVisible();
    await readChanges(panel);
    const again = engine.mark();
    await panel.getByTestId('allow-call').click();
    const d = await engine.waitFor('decision', () => true, 10_000, again);
    // The answer goes with the preview of what is shown now.
    expect(d.calls[0]?.preview).not.toBe(sent.calls[0]?.preview);
    await expect(error).toHaveCount(0);
    await panel.waitForTimeout(300);
    expect(engine.received.slice(again).filter((m) => m.type === 'decision')).toHaveLength(1);
  });

  test('a request in parts: shown together, more announced until all are in, every call answered with its own preview', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'p1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'p1', calls: [write('c1', '/home/me/1.txt'), write('c2', '/home/me/2.txt')], part: 1, parts: 3 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(2);
    await expect(panel.getByTestId('approval-parts')).toContainText('1 of 3 parts');
    engine.send({ type: 'approval', tab, task: 'p1', calls: [write('c3', '/home/me/3.txt')], part: 2, parts: 3 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(3);
    await expect(panel.getByTestId('approval-parts')).toContainText('2 of 3 parts');
    // One call can be answered before the rest arrive. The app sends every part at once, so its
    // new offer would come after the last part; this test holds it back to see the moment between.
    engine.followDecisions = false;
    await readChanges(panel);
    await panel.locator('[data-call-id="c1"]').getByTestId('allow-call').click();
    await engine.waitFor('decision', (m) => m.calls[0]?.call_id === 'c1');
    // Shown as sent, not as decided, while the app has not said what came of it.
    await expect(panel.locator('[data-call-id="c1"]').getByTestId('call-sent')).toContainText('You allowed this.');
    engine.send({ type: 'approval', tab, task: 'p1', calls: [write('c4', '/home/me/4.txt')], part: 3, parts: 3 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(4);
    await expect(panel.getByTestId('approval-parts')).toHaveCount(0);
    await expect(panel.getByTestId('allow-all')).toHaveText(/Allow all 3 changes/);
    // Every part is in: the app answers decisions again as it does.
    engine.followDecisions = true;
    await readChanges(panel);
    const before = engine.mark();
    await panel.getByTestId('allow-all').click();
    const d = await engine.waitFor('decision', () => true, 10_000, before);
    expect(d.calls.map((c) => c.call_id)).toEqual(['c2', 'c3', 'c4']);
    // Every call answered, so the app closes the request; the panel never closed it on its own.
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'running');
    // The fake app checked every preview: no error came back.
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
  });

  test('a new first part replaces an older request in parts; a stop closes all parts', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'p2', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'p2', calls: [write('c1', '/home/me/1.txt')], part: 1, parts: 2 });
    engine.send({ type: 'approval', tab, task: 'p2', calls: [write('c2', '/home/me/2.txt')], part: 2, parts: 2 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(2);
    // Sent again from the start (after a reconnect, for example).
    engine.send({ type: 'approval', tab, task: 'p2', calls: [write('c5', '/home/me/5.txt')], part: 1, parts: 2 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);
    await expect(panel.getByTestId('approval-parts')).toContainText('1 of 2 parts');
    await panel.getByTestId('stop').click();
    await engine.waitFor('stop', (m) => m.task === 'p2');
    await expect(panel.getByTestId('approval')).toHaveCount(0);
  });

  test('paths use the app system separators: backslashes for windows, for display only', async ({ context, extensionId, engine }) => {
    engine.pathStyle = 'windows';
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'w1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'w1', calls: [write('c1', 'C:/Users/Public/Documents/notes.txt')] });
    await readChanges(panel);
    await expect(panel.getByTestId('effect-path')).toHaveText('C:\\Users\\Public\\Documents\\notes.txt');
    await panel.getByTestId('allow-call').click();
    // The answer carries the preview unchanged: the fake app accepts it.
    const d = await engine.waitFor('decision');
    expect(d.calls[0]?.call_id).toBe('c1');
    await panel.waitForTimeout(300);
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
  });

  test('a card that lists its paths shows them with backslashes in its summary; the task memory is only a fallback', async ({ context, extensionId, engine }) => {
    engine.pathStyle = 'windows';
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'cp', state: 'running' });
    // The task memory knows C:/Old/x.txt from an earlier request.
    engine.send({ type: 'approval', tab, task: 'cp', calls: [write('c0', 'C:/Old/x.txt')] });
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);
    const card = (id: string, summary: string, paths?: string[]): Record<string, unknown> => ({
      id,
      call_id: id,
      tool: 'fs.move',
      summary,
      status: 'done',
      reversible: true,
      ...(paths ? { paths } : {}),
    });
    engine.send({
      type: 'cards',
      tab,
      task: 'cp',
      cards: [
        card('c1', 'Moved C:/Users/me/a.txt to C:/Users/me/b.txt (read/write), not C:/Old/x.txt', ['C:/Users/me/a.txt', 'C:/Users/me/b.txt']),
        card('c2', 'Looked at C:/Old/x.txt'),
      ],
    });
    const first = panel.locator('[data-card-id="c1"]');
    const second = panel.locator('[data-card-id="c2"]');
    // The card's own paths: exactly those, never a path only the task memory knows.
    await expect(first.getByTestId('card-summary')).toHaveText('Moved C:\\Users\\me\\a.txt to C:\\Users\\me\\b.txt (read/write), not C:/Old/x.txt');
    await expect(first).toHaveAttribute('data-paths-from', 'card');
    // No paths on the card yet: the task memory is used.
    await expect(second.getByTestId('card-summary')).toHaveText('Looked at C:\\Old\\x.txt');
    await expect(second).toHaveAttribute('data-paths-from', 'task');
  });
});

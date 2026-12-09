/**
 * What the side panel shows for an open task after the link to the app was
 * lost and a new session opened (docs/protocol.md section 3, "After
 * welcome", and section 9, "Connection lost" and "Engine restart").
 *
 * After every `welcome` the app names every task it knows and ends with
 * `synced`. Until then a request, a running state or "waiting" shown from
 * the earlier session is greyed and "being checked", and no answer can go
 * out for it. Then it is either the app's again (sent again with the same
 * previews, and answerable) or withdrawn with the reason. No decision is
 * ever sent for a request of an earlier session.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, readChanges } from './fixtures.ts';
import { FakeEngine, previewOf } from './fake-engine.ts';
import { GONE_WORDS } from '../../src/shared/internal.ts';

const call = (id: string, name: string): Record<string, unknown> => ({
  call_id: id,
  tool: 'fs.write',
  summary: `Write ${name}`,
  risk: 'write',
  reversible: true,
  reason: 'It writes a file.',
  effects: [{ op: 'write', path: `C:/Users/Public/${name}` }],
});

/**
 * Sends a decision to the background from a panel port, as a page of the
 * extension could, past the panel's disabled buttons. Resolves with the
 * background's refusal, or null when it refused nothing.
 */
async function forgeDecision(panel: Page, task: string, calls: Array<{ call_id: string; preview: string }>): Promise<string | null> {
  return panel.evaluate(
    ({ task, calls }) =>
      new Promise<string | null>((resolve) => {
        const port = chrome.runtime.connect({ name: 'galamay-panel' });
        port.onMessage.addListener((m: { k: string; what?: string; why?: string }) => {
          if (m.k === 'refused' && m.what === 'decision') resolve(m.why ?? '');
        });
        port.postMessage({ k: 'decision', task, calls, allow: true, remember: 'once' });
        setTimeout(() => resolve(null), 2000);
      }),
    { task, calls },
  );
}

/**
 * Opens a task waiting for a request of three calls sent in two parts, and
 * answers the first call. The app takes the answer and offers the two calls
 * left (section 9, "Approval"): the first is gone from the request, and its
 * step says it was approved.
 */
async function waitingTask(engine: FakeEngine, panel: Page, tab: number, task: string): Promise<Array<Record<string, unknown>>> {
  const calls = [call('c1', 'a.txt'), call('c2', 'b.txt'), call('c3', 'c.txt')];
  engine.send({ type: 'task_state', tab, task, state: 'waiting_approval' });
  engine.send({ type: 'cards', tab, task, cards: calls.map((c, i) => ({ id: `${task}:1:c${i + 1}`, call_id: c['call_id'], tool: 'fs.write', summary: c['summary'], status: 'needs_approval', reversible: true })) });
  engine.send({ type: 'approval', tab, task, calls: calls.slice(0, 2), part: 1, parts: 2 });
  engine.send({ type: 'approval', tab, task, calls: calls.slice(2), part: 2, parts: 2 });
  await expect(panel.getByTestId('approval-call')).toHaveCount(3);
  await readChanges(panel);
  await panel.getByTestId('allow-call').first().click();
  const d = await engine.waitFor('decision', (m) => m.task === task);
  expect(d.calls).toEqual([{ call_id: 'c1', preview: previewOf(task, calls[0] ?? {}) }]);
  await expect(panel.getByTestId('approval-call')).toHaveCount(2);
  await expect(panel.locator('[data-testid="approval-call"][data-call-id="c1"]')).toHaveCount(0);
  await expect(panel.locator(`[data-card-id="${task}:1:c1"]`)).toHaveAttribute('data-status', 'waiting');
  return calls;
}

test.describe('after the app reconnects', () => {
  test('the app restarted with the same data: until synced the request is checked, then withdrawn with the reason; no answer goes out', async ({
    context,
    extensionId,
    engine,
  }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const calls = await waitingTask(engine, panel, tab, 'r1');

    // The engine is killed: offline, nothing can be answered.
    engine.syncMode = 'manual';
    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    await expect(panel.getByTestId('approval-offline')).toBeVisible();
    await expect(panel.getByTestId('allow-call').first()).toBeDisabled();

    // It comes back with the same data folder: the task it was running is recorded as failed.
    engine.restartTasks('failed');
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');

    // Connected, but the app has not named its tasks yet: the request is greyed and being checked.
    await expect(panel.getByTestId('approval-checking')).toBeVisible();
    await expect(panel.getByTestId('approval')).toHaveAttribute('data-checking', 'true');
    await expect(panel.getByTestId('task')).toHaveAttribute('data-checking', 'true');
    for (const b of await panel.getByTestId('allow-call').all()) await expect(b).toBeDisabled();
    await expect(panel.getByTestId('allow-all')).toBeDisabled();
    // An answer forged past the buttons is refused, and nothing reaches the app.
    const early = await forgeDecision(panel, 'r1', [{ call_id: 'c2', preview: previewOf('r1', calls[1] ?? {}) }]);
    expect(early).toContain('Nothing was approved or denied');

    // The app names the task as failed, then says it named everything.
    engine.restate();
    await expect(panel.getByTestId('approval-withdrawn')).toHaveAttribute('data-why', 'ended');
    await expect(panel.getByTestId('approval-withdrawn')).toContainText('no longer waits for an answer. Nothing was approved or denied.');
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'failed');
    await expect(panel.getByTestId('task')).toHaveAttribute('data-checking', 'false');
    await expect(panel.getByTestId('task-reason')).toContainText('Galamay stopped before this task ended.');
    const late = await forgeDecision(panel, 'r1', [{ call_id: 'c2', preview: previewOf('r1', calls[1] ?? {}) }]);
    expect(late).toContain('already answered');

    await panel.waitForTimeout(500);
    // The one decision is the one made before the restart.
    expect(engine.all('decision').map((d) => d.calls.map((c) => c.call_id))).toEqual([['c1']]);
  });

  test('the app restarted with empty data: the task is shown as ended, "Galamay no longer has this task", and nothing goes out for it', async ({
    context,
    extensionId,
    engine,
  }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const calls = await waitingTask(engine, panel, tab, 'r2');

    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    // A fresh data folder that kept only the pairing: the app knows no task at all.
    engine.forgetTasks();
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);

    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'gone');
    await expect(panel.getByTestId('task-state')).toHaveText('Ended');
    await expect(panel.getByTestId('task-gone')).toContainText(GONE_WORDS);
    await expect(panel.getByTestId('approval-withdrawn')).toHaveAttribute('data-why', 'unknown');
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.getByTestId('stop')).toHaveCount(0);
    await expect(panel.getByTestId('undo')).toHaveCount(0);
    expect(await forgeDecision(panel, 'r2', [{ call_id: 'c2', preview: previewOf('r2', calls[1] ?? {}) }])).toContain('already answered');
    // Nor a stop: the app no longer has the task.
    const stop = await panel.evaluate(
      (task) =>
        new Promise<string | null>((resolve) => {
          const port = chrome.runtime.connect({ name: 'galamay-panel' });
          port.onMessage.addListener((m: { k: string; what?: string; why?: string }) => {
            if (m.k === 'refused' && m.what === 'stop') resolve(m.why ?? '');
          });
          port.postMessage({ k: 'stop', task });
          setTimeout(() => resolve(null), 2000);
        }),
      'r2',
    );
    expect(stop).toBe(GONE_WORDS);
    await panel.waitForTimeout(500);
    expect(engine.all('decision')).toHaveLength(1);
    expect(engine.all('stop')).toHaveLength(0);
  });

  test('the app restarted with nothing at all, not even the pairing: the request is never answerable', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const calls = await waitingTask(engine, panel, tab, 'r3');

    await engine.stop();
    engine.revokeAll();
    engine.forgetTasks();
    const before = engine.mark();
    await engine.start();
    // The extension tries and is told the app is not paired: no session opens.
    await engine.waitFor('hello', () => true, 15_000, before);
    await expect(panel.getByTestId('link-status')).not.toHaveAttribute('data-kind', 'connected');
    await expect(panel.getByTestId('approval-offline')).toBeVisible();
    for (const b of await panel.getByTestId('allow-call').all()) await expect(b).toBeDisabled();
    expect(await forgeDecision(panel, 'r3', [{ call_id: 'c2', preview: previewOf('r3', calls[1] ?? {}) }])).toContain('not connected');
    expect(engine.all('decision')).toHaveLength(1);
  });

  test('another app answers with the same pairing and knows nothing of the task: it is shown as ended', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await waitingTask(engine, panel, tab, 'r4');

    // A copy of the app's data folder runs on the next port, then the first app stops.
    const other = new FakeEngine(47616);
    other.adoptPairing(engine);
    await other.start();
    try {
      await engine.stop();
      await other.waitSession(0);
      await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
      await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'gone');
      await expect(panel.getByTestId('task-gone')).toContainText(GONE_WORDS);
      await expect(panel.getByTestId('approval-withdrawn')).toHaveAttribute('data-why', 'unknown');
      await panel.waitForTimeout(500);
      expect(other.all('decision')).toHaveLength(0);
    } finally {
      await other.stop();
    }
  });

  test('the connection was lost, the app kept running: the request comes again with its previews and is answered', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const calls = await waitingTask(engine, panel, tab, 'r5');

    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    // The app holds its tasks: it names the task waiting, and sends the two calls still undecided.
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    await expect(panel.getByTestId('task')).toHaveAttribute('data-checking', 'false');
    await expect(panel.getByTestId('approval')).toHaveAttribute('data-checking', 'false');
    await expect(panel.getByTestId('approval-checking')).toHaveCount(0);
    await expect(panel.getByTestId('approval-withdrawn')).toHaveCount(0);
    await expect(panel.getByTestId('approval-call')).toHaveCount(2);
    await expect(panel.getByTestId('call-sent')).toHaveCount(0);
    await expect(panel.getByTestId('allow-all')).toBeEnabled();
    await panel.getByTestId('allow-all').click();
    const d = await engine.waitFor('decision', () => true, 10_000, before);
    // The same previews as when the calls were first offered: the app accepts the answer.
    expect(d.calls).toEqual([
      { call_id: 'c2', preview: previewOf('r5', calls[1] ?? {}) },
      { call_id: 'c3', preview: previewOf('r5', calls[2] ?? {}) },
    ]);
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await panel.waitForTimeout(500);
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
  });
});

/** Scrolls the panel as a person does, with the wheel, until no call says "Read what will change first". */
async function scrollToRead(panel: Page): Promise<void> {
  await panel.mouse.move(180, 120);
  for (let i = 0; i < 60 && (await panel.getByTestId('locked-hint').count()) + (await panel.getByTestId('locked-hint-all').count()) > 0; i++) {
    await panel.mouse.wheel(0, 120);
    await panel.waitForTimeout(150);
  }
  await expect(panel.getByTestId('locked-hint')).toHaveCount(0, { timeout: 3_000 });
}

test.describe('the lock never leaves a request unanswerable', () => {
  test('a short panel opened after the request came, a request in parts, and the same request sent again after a reconnect', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const calls = ['a', 'b', 'c', 'd', 'e', 'f'].map((n, i) => call(`c${i + 1}`, `${n}.txt`));
    engine.send({ type: 'task_state', tab, task: 'k1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'k1', calls: calls.slice(0, 4), part: 1, parts: 2 });
    // The panel is opened after the request came, and is short: the calls' ends are below it.
    const panel = await openPanel(context, extensionId, tab);
    await panel.setViewportSize({ width: 360, height: 300 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(4);
    await expect(panel.getByTestId('locked-hint').first()).toBeAttached();
    await scrollToRead(panel);
    await expect(panel.getByTestId('allow-call').first()).toBeEnabled();

    // The rest of the request comes: only the new calls are locked, until they are read too.
    engine.send({ type: 'approval', tab, task: 'k1', calls: calls.slice(4), part: 2, parts: 2 });
    await expect(panel.getByTestId('approval-call')).toHaveCount(6);
    await expect(panel.locator('[data-call-id="c5"]').getByTestId('locked-hint')).toBeAttached();
    await expect(panel.locator('[data-call-id="c1"]').getByTestId('allow-call')).toBeEnabled();
    await panel.evaluate(() => window.scrollTo(0, 0));
    await scrollToRead(panel);

    // The connection is lost and comes back; the app sends the same request again, with the same previews.
    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    await expect(panel.getByTestId('approval')).toHaveAttribute('data-checking', 'false');
    await expect(panel.getByTestId('approval-call')).toHaveCount(6);
    await panel.evaluate(() => window.scrollTo(0, 0));
    await scrollToRead(panel);
    const all = panel.getByTestId('allow-all');
    await all.scrollIntoViewIfNeeded();
    await expect(all).toBeEnabled();
    await all.click();
    const d = await engine.waitFor('decision', () => true, 10_000, before);
    expect(d.calls.map((c) => c.call_id)).toEqual(['c1', 'c2', 'c3', 'c4', 'c5', 'c6']);
  });
});

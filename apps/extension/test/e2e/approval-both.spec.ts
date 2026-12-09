/**
 * One approval, shown in the desktop app and in the side panel, decided in
 * either (docs/protocol.md section 9, "Approval"). The app's newest
 * `approval` is the whole offer; the panel never marks a call decided on its
 * own word; an answer that comes too late (`not_waiting`) decides nothing and
 * is told as a plain note that goes once the task moves on.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, readChanges } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';
import { NOT_WAITING_WORDS } from '../../src/shared/app-error-words.ts';

const CALLS: Array<Record<string, unknown>> = [
  { call_id: 'm1', tool: 'fs.mkdir', summary: 'Create the folder /home/me/new', risk: 'write', reversible: true, reason: 'Creating folders needs your approval.', effects: [{ op: 'mkdir', path: '/home/me/new' }] },
  { call_id: 'mv1', tool: 'fs.move', summary: 'Move /home/me/a.txt to /home/me/new/a.txt', risk: 'write', reversible: true, reason: 'Moving files needs your approval.', effects: [{ op: 'move', from: '/home/me/a.txt', to: '/home/me/new/a.txt' }] },
  { call_id: 'd1', tool: 'fs.write', summary: 'Create /home/me/new/b.txt', risk: 'write', reversible: true, reason: 'Creating files needs your approval.', effects: [{ op: 'write', path: '/home/me/new/b.txt' }] },
];

/** A task waiting for the three calls, each with its step, as the app sends it. */
async function waiting(engine: FakeEngine, panel: Page, tab: number, task: string): Promise<void> {
  engine.send({ type: 'task_state', tab, task, state: 'waiting_approval' });
  engine.send({
    type: 'cards',
    tab,
    task,
    cards: CALLS.map((c) => ({ id: `${task}:1:${String(c['call_id'])}`, call_id: c['call_id'], tool: c['tool'], summary: c['summary'], status: 'needs_approval', reversible: true })),
  });
  engine.send({ type: 'approval', tab, task, calls: CALLS });
  await expect(panel.getByTestId('approval-call')).toHaveCount(3);
  await expect(panel.getByTestId('allow-all')).toHaveText(/Allow all 3 changes/);
  await readChanges(panel);
}

const offered = (panel: Page): Promise<string[]> =>
  panel.getByTestId('approval-call').evaluateAll((els) => els.map((e) => e.getAttribute('data-call-id') ?? ''));
const step = (panel: Page, task: string, id: string) => panel.locator(`[data-card-id="${task}:1:${id}"]`);

test.describe('an approval shown in the app and in the side panel', () => {
  test('calls decided in the app leave the sheet; "Allow all" and the remembered choice follow the new offer', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await waiting(engine, panel, tab, 'b1');
    await panel.getByTestId('remember-task').check();

    // The user allows two calls in the desktop app.
    expect(engine.decideInApp('b1', ['m1', 'mv1'], true)).toBe(true);
    await expect.poll(() => offered(panel)).toEqual(['d1']);
    await expect(panel.getByTestId('allow-all')).toHaveCount(0);
    await expect(panel.getByTestId('approval')).toContainText('1 change asks for your answer');
    // Their steps say what the app did; the panel adds no label of its own.
    await expect(step(panel, 'b1', 'm1')).toHaveAttribute('data-status', 'waiting');
    await expect(step(panel, 'b1', 'mv1')).toHaveAttribute('data-status', 'waiting');
    await expect(panel.getByTestId('call-sent')).toHaveCount(0);
    // The choice made before the new offer still stands.
    await expect(panel.getByTestId('remember-task')).toBeChecked();

    const before = engine.mark();
    await panel.locator('[data-call-id="d1"]').getByTestId('allow-call').click();
    const d = await engine.waitFor('decision', () => true, 10_000, before);
    expect(d.calls.map((c) => c.call_id)).toEqual(['d1']);
    expect(d.remember).toBe('task');
    // The last call decided: the app's state closes the request on both.
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'running');
    await expect(step(panel, 'b1', 'd1')).toHaveAttribute('data-status', 'waiting');
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
    expect(engine.decided.map((x) => [x.by, x.calls])).toEqual([
      ['app', ['m1', 'mv1']],
      ['extension', ['d1']],
    ]);
  });

  test('a late answer decides nothing: a plain note, no false label, and the note goes once the task moves on', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await waiting(engine, panel, tab, 'b2');

    // The user allows two calls in the app; the panel has not heard of it when the user denies m1 there.
    expect(engine.decideInApp('b2', ['m1', 'mv1'], true, true)).toBe(true);
    const before = engine.mark();
    await panel.locator('[data-call-id="m1"]').getByTestId('deny-call').click();
    await engine.waitFor('decision', () => true, 10_000, before);

    const note = panel.getByTestId('task-error');
    await expect(note).toHaveAttribute('data-code', 'not_waiting');
    await expect(note).toHaveAttribute('data-kind', 'note');
    await expect(note).toHaveAttribute('role', 'status');
    await expect(note).toHaveText(NOT_WAITING_WORDS);
    await expect(panel.getByTestId('task')).not.toContainText('Not done.');
    await expect(panel.getByTestId('task')).not.toContainText('not_waiting');
    // m1 was allowed in the app, and that is what the panel shows: never "denied".
    await expect(step(panel, 'b2', 'm1')).toHaveAttribute('data-status', 'waiting');
    await expect(step(panel, 'b2', 'm1')).toContainText('Approved.');
    await expect(panel.getByTestId('task')).not.toContainText(/denied/i);
    await expect.poll(() => offered(panel)).toEqual(['d1']);
    await expect(panel.getByTestId('call-sent')).toHaveCount(0);
    expect(engine.decided.map((x) => x.by)).toEqual(['app']);

    // The app decides the last call: the task moves on and the note goes.
    expect(engine.decideInApp('b2', ['d1'], true)).toBe(true);
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'running');
    await expect(note).toHaveCount(0);

    // Done, then the connection is lost and comes back: nothing of it returns.
    engine.send({ type: 'task_state', tab, task: 'b2', state: 'done' });
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'done');
    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    const again = engine.mark();
    await engine.start();
    await engine.waitSession(again);
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
    await panel.waitForTimeout(500);
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
    await expect(panel.getByTestId('notice')).toHaveCount(0);
  });

  test('"Deny all" that names a call decided in the app decides none of them; the rest can be answered again', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await waiting(engine, panel, tab, 'b3');

    expect(engine.decideInApp('b3', ['m1'], true, true)).toBe(true);
    const before = engine.mark();
    await panel.getByTestId('deny-all').click();
    const d = await engine.waitFor('decision', () => true, 10_000, before);
    expect(d.calls.map((c) => c.call_id)).toEqual(['m1', 'mv1', 'd1']);
    await expect(panel.getByTestId('task-error')).toHaveAttribute('data-code', 'not_waiting');
    // Nothing of that answer was decided: mv1 and d1 are offered again, unanswered.
    await expect.poll(() => offered(panel)).toEqual(['mv1', 'd1']);
    await expect(panel.getByTestId('call-sent')).toHaveCount(0);
    await expect(panel.getByTestId('allow-all')).toBeEnabled();
    await expect(step(panel, 'b3', 'mv1')).toHaveAttribute('data-status', 'needs_approval');
    expect(engine.decided.map((x) => x.by)).toEqual(['app']);

    // The user answers again: the note goes with the new answer, and this one is taken.
    const next = engine.mark();
    await panel.getByTestId('deny-all').click();
    const d2 = await engine.waitFor('decision', () => true, 10_000, next);
    expect(d2.calls.map((c) => c.call_id)).toEqual(['mv1', 'd1']);
    await expect(panel.getByTestId('task-error')).toHaveCount(0);
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(step(panel, 'b3', 'd1')).toHaveAttribute('data-status', 'denied');
    expect(engine.decided.map((x) => x.by)).toEqual(['app', 'extension']);
  });
});

test.describe('paths in the narrow side panel', () => {
  test('a path of 160 characters is shown whole and wraps inside the card; a longer one is cut with "Show all"', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await panel.setViewportSize({ width: 360, height: 900 });
    const of = (n: number, name: string): string => `/home/me/${'d'.repeat(n - '/home/me/'.length - name.length - 1)}/${name}`;
    const whole = of(160, 'whole.txt');
    const long = of(161, 'long.txt');
    expect([whole.length, long.length]).toEqual([160, 161]);
    engine.send({ type: 'task_state', tab, task: 'p1', state: 'waiting_approval' });
    engine.send({
      type: 'approval',
      tab,
      task: 'p1',
      calls: [
        { call_id: 'w1', tool: 'fs.write', summary: 'Create a file', risk: 'write', reversible: true, reason: '', effects: [{ op: 'write', path: whole }] },
        { call_id: 'w2', tool: 'fs.write', summary: 'Create another file', risk: 'write', reversible: true, reason: '', effects: [{ op: 'write', path: long }] },
      ],
    });
    const first = panel.locator('[data-call-id="w1"]').getByTestId('effect-path');
    await expect(first).toHaveText(whole);
    await expect(first).not.toHaveAttribute('data-cut', 'true');
    await expect(panel.locator('[data-call-id="w1"]').getByRole('button', { name: /Show all/ })).toHaveCount(0);
    const second = panel.locator('[data-call-id="w2"]').getByTestId('effect-path');
    await expect(second).toHaveAttribute('data-cut', 'true');
    await expect(panel.locator('[data-call-id="w2"]').getByRole('button', { name: 'Show all 161 characters' })).toBeVisible();

    // The whole path wraps over several lines, inside its card, and nothing scrolls sideways.
    const fit = await first.evaluate((el) => {
      const card = el.closest('[data-testid="approval-call"]');
      const r = el.getBoundingClientRect();
      const c = card?.getBoundingClientRect();
      const line = parseFloat(getComputedStyle(el).lineHeight);
      return { lines: Math.round(r.height / line), inside: c !== undefined && r.left >= c.left && r.right <= c.right, page: document.documentElement.scrollWidth <= document.documentElement.clientWidth };
    });
    expect(fit.lines).toBeGreaterThan(1);
    expect(fit.inside).toBe(true);
    expect(fit.page).toBe(true);
    await panel.locator('[data-call-id="w1"]').screenshot({ path: test.info().outputPath('path-160-whole.png') });
  });
});

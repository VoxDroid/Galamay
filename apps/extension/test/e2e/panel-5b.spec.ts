/**
 * The side panel's second round of fixes, in a real browser: the tab's
 * earlier tasks with Undo asked first, the deny warning, a skipped card
 * naming its cause, the toolbar badge, the Pairing link, and "Send
 * Galamay's instructions again".
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, openSettings, closeSettings, userSends, INSTRUCTIONS } from './fixtures.ts';

interface Mock {
  mockChat: { sent(): string[] };
}

async function sent(page: Page): Promise<string[]> {
  return page.evaluate(() => (window as unknown as Mock).mockChat.sent());
}

const write = (id: string): Record<string, unknown> => ({
  call_id: id,
  tool: 'fs.write',
  summary: `Create /home/me/${id}.txt`,
  risk: 'write',
  reversible: true,
  reason: 'Creating files needs your approval.',
  effects: [{ op: 'write', path: `/home/me/${id}.txt` }],
});

test.describe('the side panel, second round', () => {
  test('an earlier task of the tab keeps its Undo, and Undo asks first', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'cards', tab, task: 'e1', cards: [{ id: 'e1:1:c1', call_id: 'c1', tool: 'fs.write', summary: 'Create /home/me/a.txt', status: 'done', reversible: true }] });
    engine.send({ type: 'task_state', tab, task: 'e1', state: 'done' });
    await expect(panel.getByTestId('undo')).toBeVisible();
    // A new task starts: the earlier one moves under "Earlier in this tab".
    engine.send({ type: 'task_state', tab, task: 'e2', state: 'running' });
    await expect(panel.getByTestId('task')).toHaveAttribute('data-task-id', 'e2');
    const earlier = panel.getByTestId('earlier-tasks');
    await expect(earlier).toBeVisible();
    await earlier.locator('summary').click();
    const row = earlier.locator('[data-task-id="e1"]');
    await row.getByTestId('earlier-undo').click();
    await expect(row.getByTestId('earlier-undo-confirm')).toContainText('Undo the change this task made?');
    await expect(row.getByRole('button', { name: 'Keep the changes' })).toBeFocused();
    const before = engine.mark();
    await row.getByTestId('earlier-undo-confirm-yes').click();
    const undo = await engine.waitFor('undo', () => true, 10_000, before);
    expect(undo).toMatchObject({ task: 'e1' });
    engine.send({ type: 'undo_report', re: undo.id, task: 'e1', restored: 1, failed: [] });
    await expect(row.getByTestId('earlier-undone')).toHaveText('Restored 1 change.');
  });

  test('Deny on a call with changes after it says they will not run; a skipped card names its cause', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'd1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'd1', calls: [write('c1'), write('c2')] });
    const calls = panel.getByTestId('approval-call');
    await expect(calls).toHaveCount(2);
    await expect(calls.nth(0).getByTestId('deny-cascade')).toContainText('the change listed after it');
    await expect(calls.nth(1).getByTestId('deny-cascade')).toHaveCount(0);

    engine.send({
      type: 'cards',
      tab,
      task: 'd1',
      cards: [
        { id: 'd1:1:c1', call_id: 'c1', tool: 'fs.write', summary: 'Create /home/me/c1.txt', status: 'denied', reversible: false },
        { id: 'd1:1:c2', call_id: 'c2', tool: 'fs.write', summary: 'Create /home/me/c2.txt', status: 'skipped', reversible: false, skipped_after: 'c1', detail: { kind: 'error', text: 'Not run, because call "c1" did not succeed.' } },
      ],
    });
    engine.send({ type: 'task_state', tab, task: 'd1', state: 'running' });
    const skipped = panel.locator('[data-card-id="d1:1:c2"]');
    await expect(skipped.getByTestId('card-skipped-after')).toContainText('was denied: Create /home/me/c1.txt');
    await expect(skipped.getByText('Not run, because call')).toHaveCount(0);
  });

  test('the toolbar badge counts the changes waiting for an answer and goes when none does', async ({ context, extensionId, engine, serviceWorker }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const badge = (): Promise<string> => serviceWorker.evaluate(() => chrome.action.getBadgeText({}));
    await expect.poll(badge).toBe('');
    engine.send({ type: 'task_state', tab, task: 'b1', state: 'waiting_approval' });
    engine.send({ type: 'approval', tab, task: 'b1', calls: [write('c1'), write('c2')] });
    await expect.poll(badge).toBe('2');
    engine.send({ type: 'task_state', tab, task: 'b1', state: 'stopped' });
    await expect.poll(badge).toBe('');
  });

  test('the Pairing link is in the settings and opens the pairing page', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const opened = context.waitForEvent('page');
    await openSettings(panel);
    await panel.getByTestId('open-pairing').click();
    const page = await opened;
    await expect(page).toHaveURL(new RegExp(`chrome-extension://${extensionId}/.*pair`));
  });

  test("Send Galamay's instructions again puts the block in front of the next message once more", async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await userSends(page, 'one');
    await engine.waitFor('assistant_done', (m) => m.turn === 1);
    await userSends(page, 'two');
    await engine.waitFor('assistant_done', (m) => m.turn === 2);
    await openSettings(panel);
    await panel.getByTestId('instructions-again').click();
    await expect(panel.getByTestId('instructions-again-note')).toBeVisible();
    await page.waitForTimeout(200);
    await userSends(page, 'three');
    await engine.waitFor('assistant_done', (m) => m.turn === 3);
    await userSends(page, 'four');
    await engine.waitFor('assistant_done', (m) => m.turn === 4);
    const all = await sent(page);
    expect(all.filter((t) => t.startsWith(INSTRUCTIONS))).toHaveLength(2);
    expect(all[2]?.startsWith(`${INSTRUCTIONS}\n\n`)).toBe(true);
    expect(all[3]).toBe('four');
    // The app is told the user's own words only.
    expect(engine.all('user_message').map((m) => m.text)).toEqual(['one', 'two', 'three', 'four']);
  });

  test('the button is not offered where Galamay is not used', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine, 'ask');
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('not-in-use')).toBeVisible();
    await openSettings(panel);
    await expect(panel.getByTestId('instructions-again')).toHaveCount(0);
    await closeSettings(panel);
    await panel.getByTestId('use-chat').click();
    await openSettings(panel);
    await expect(panel.getByTestId('instructions-again')).toHaveCount(1);
  });
});

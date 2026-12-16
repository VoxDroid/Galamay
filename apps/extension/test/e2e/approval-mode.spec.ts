/**
 * The app's approval mode in the side panel (docs/protocol.md section 7,
 * "Approval modes"): shown as the app names it, stepped down only, and a
 * request the mode decides while it waits followed without stale buttons.
 */
import { test, expect, pair, openChat, openPanel, userSends } from './fixtures.ts';
import { USER_SPOKE } from './fake-engine.ts';

test.describe('what a chat may do', () => {
  test('is shown as the app names it, follows a change, and cannot be changed here', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const text = '[galamay instructions]\nTools.\n[/galamay instructions]';
    const line = panel.getByTestId('chat-limits');
    await expect(line).toHaveCount(0);
    engine.send({ type: 'instructions', tab, text, limits: { access: 'read_write', plan: false, off: ['commands', 'web'] } });
    await expect(line).toHaveAttribute('data-access', 'read_write');
    await expect(panel.getByTestId('chat-limits-name')).toHaveText('Read and write');
    await expect(panel.getByTestId('chat-limits-off')).toHaveText('Tools off in this chat: Commands, Web.');
    await expect(line.locator('button, input, select, a')).toHaveCount(0);
    engine.send({ type: 'instructions', tab, text, limits: { access: 'full', plan: true } });
    await expect(panel.getByTestId('chat-limits-name')).toHaveText('Plan mode');
    await expect(panel.getByTestId('chat-limits-off')).toHaveCount(0);
  });
});

test.describe('the approval mode', () => {
  test('shows the mode the app names; Bypass carries a warning; the panel can only step it down', async ({ context, extensionId, engine }) => {
    engine.approvalMode = 'bypass';
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const row = panel.getByTestId('approval-mode');
    await expect(row).toHaveAttribute('data-mode', 'bypass');
    await expect(panel.getByTestId('mode-warning')).toHaveAttribute('data-level', 'bypass');
    await expect(panel.getByTestId('mode-lower-manual')).toBeEnabled();

    const before = engine.mark();
    await panel.getByTestId('mode-lower-accept_edits').click();
    const asked = await engine.waitFor('set_mode', () => true, 10_000, before);
    expect(asked.mode).toBe('accept_edits');
    await expect(row).toHaveAttribute('data-mode', 'accept_edits');
    await expect(panel.getByTestId('mode-warning')).toHaveCount(0);
    await expect(panel.getByTestId('mode-lower-auto')).toHaveCount(0);
    await expect(panel.getByTestId('mode-raise-note')).toContainText('change the approval mode in the Galamay app');

    // Raised in the app: the panel follows.
    engine.setModeInApp('auto');
    await expect(row).toHaveAttribute('data-mode', 'auto');
    await expect(panel.getByTestId('mode-warning')).toHaveAttribute('data-level', 'auto');
  });

  test('a request the mode decides while it waits leaves the panel with no stale buttons and no false label', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const call = { call_id: 'c1', tool: 'fs.write', summary: 'Create /home/me/a.txt', risk: 'write', reversible: true, reason: 'Creating files needs your approval.', effects: [{ op: 'write', path: '/home/me/a.txt' }] };
    engine.send({ type: 'task_state', tab, task: 'm1', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'm1', cards: [{ id: 'm1:1:c1', call_id: 'c1', tool: 'fs.write', summary: call.summary, status: 'needs_approval', reversible: true }] });
    engine.send({ type: 'approval', tab, task: 'm1', calls: [call] });
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);

    // The mode is raised in the app: mode, then the card of the call it decided, then the task runs.
    engine.setModeInApp('accept_edits');
    engine.send({ type: 'cards', tab, task: 'm1', cards: [{ id: 'm1:1:c1', call_id: 'c1', tool: 'fs.write', summary: call.summary, status: 'waiting', reversible: true, allowed_by_mode: 'accept_edits' }] });
    engine.send({ type: 'task_state', tab, task: 'm1', state: 'running' });
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.getByTestId('card-by-mode')).toHaveText('Allowed without asking: the approval mode is Accept edits.');
    await expect(panel.getByText(/\bDenied\b/)).toHaveCount(0);
  });

  test('lowered from the panel: a call the lower mode does not allow comes back to be answered; one it allows names the lower mode', async ({ context, extensionId, engine }) => {
    engine.approvalMode = 'auto';
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const preview = (id: string, risk: 'write' | 'overwrite' | 'delete') => ({
      call_id: id,
      tool: risk === 'delete' ? 'fs.delete' : 'fs.write',
      summary: `Change /home/me/${id}.txt`,
      risk,
      reversible: true,
      reason: 'Changes need your approval.',
      effects: [{ op: risk === 'delete' ? 'delete' : 'write', path: `/home/me/${id}.txt` }],
    });
    const card = (id: string, status: string, mode?: string) => ({
      id: `m2:1:${id}`,
      call_id: id,
      tool: 'fs.write',
      summary: `Change /home/me/${id}.txt`,
      status,
      reversible: true,
      ...(mode === undefined ? {} : { allowed_by_mode: mode }),
    });
    // In auto: c1 (a new file) and c2 (a replaced file) were let through; c3 (a delete after a read) waits.
    engine.send({ type: 'task_state', tab, task: 'm2', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'm2', cards: [card('c1', 'waiting', 'auto'), card('c2', 'waiting', 'auto'), card('c3', 'needs_approval')] });
    engine.send({ type: 'approval', tab, task: 'm2', calls: [preview('c3', 'delete')] });
    engine.byMode.set('m2', [
      { card: card('c1', 'waiting', 'auto'), preview: preview('c1', 'write'), allowedFrom: 'accept_edits' },
      { card: card('c2', 'waiting', 'auto'), preview: preview('c2', 'overwrite'), allowedFrom: 'auto' },
    ]);
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);

    const before = engine.mark();
    await panel.getByTestId('mode-lower-accept_edits').click();
    await engine.waitFor('set_mode', () => true, 10_000, before);
    // mode, then cards, then the request with the call taken back.
    await expect(panel.getByTestId('approval-mode')).toHaveAttribute('data-mode', 'accept_edits');
    await expect(panel.getByTestId('approval-call')).toHaveCount(2);
    await expect(panel.locator('[data-testid="approval-call"][data-call-id="c2"]')).toHaveCount(1);
    await expect(panel.locator('[data-card-id="m2:1:c1"]').getByTestId('card-by-mode')).toHaveText('Allowed without asking: the approval mode is Accept edits.');
    await expect(panel.locator('[data-card-id="m2:1:c2"]').getByTestId('card-by-mode')).toHaveCount(0);
  });

  test('a message in the chat before the batch ran cancels it: the cards say so and nothing is left to answer', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const call = { call_id: 'c1', tool: 'fs.write', summary: 'Create /home/me/a.txt', risk: 'write', reversible: true, reason: 'r', effects: [{ op: 'write', path: '/home/me/a.txt' }] };
    engine.send({ type: 'task_state', tab, task: 'u1', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 'u1', cards: [{ id: 'u1:1:c1', call_id: 'c1', tool: 'fs.write', summary: call.summary, status: 'needs_approval', reversible: true }] });
    engine.send({ type: 'approval', tab, task: 'u1', calls: [call] });
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);

    await userSends(page, 'never mind, do something else');
    await engine.waitFor('user_message');
    await expect(panel.getByTestId('approval')).toHaveCount(0);
    await expect(panel.locator('[data-card-id="u1:1:c1"]')).toHaveAttribute('data-status', 'denied');
    await expect(panel.locator('[data-card-id="u1:1:c1"]')).toContainText(USER_SPOKE);
    expect(engine.all('decision')).toHaveLength(0);
  });
});

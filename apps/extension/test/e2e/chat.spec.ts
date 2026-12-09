/**
 * The `chat` value on `chat_ready` and `assistant_done`, for a provider that
 * has chat ids in its addresses and for one that has none; and which
 * replies are reported at all.
 */
import { test, expect, pair, openChat, openPanel, userSends, MOCK_URL } from './fixtures.ts';
import { MOCK_CHAT_NOID_ORIGIN } from '../../src/providers/mock.ts';

const NOID_URL = `${MOCK_CHAT_NOID_ORIGIN}/`;
const CHAT = /^[A-Za-z0-9_-]{1,64}$/;

test.describe('chat id, provider with chat ids in the address', () => {
  test('a new chat keeps its value when it gets an id, after a reload, and a new chat gets a new one', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine, MOCK_URL);
    const first = (await engine.waitFor('chat_ready', (m) => m.tab === tab)).chat;
    expect(first).toMatch(CHAT);

    await userSends(page, 'hello');
    const done = await engine.waitFor('assistant_done', (m) => m.tab === tab);
    expect(page.url()).toMatch(/\/c\/[A-Za-z0-9_-]+$/); // the conversation got its id
    expect(done).toMatchObject({ chat: first, turn: 1 });
    expect(engine.all('chat_ready').filter((m) => m.tab === tab).map((m) => m.chat)).toEqual(
      engine.all('chat_ready').filter((m) => m.tab === tab).map(() => first),
    );

    // Reload the same conversation: same value. The page address never goes on the wire.
    const before = engine.mark();
    await page.reload();
    await userSends(page, 'again');
    const second = await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, before);
    expect(second).toMatchObject({ chat: first, turn: 2 });
    const pageId = new URL(page.url()).pathname.split('/').pop() ?? '';
    for (const m of [...engine.all('chat_ready'), ...engine.all('assistant_done')]) expect(m.chat).not.toContain(pageId);

    // A new chat: a new value, and turns count from 1 again.
    const mark = engine.mark();
    await page.locator('#new-chat').click();
    await userSends(page, 'fresh');
    const fresh = await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, mark);
    expect(fresh.chat).toMatch(CHAT);
    expect(fresh.chat).not.toBe(first);
    expect(fresh.turn).toBe(1);
    const ready = engine.all('chat_ready').filter((m) => m.tab === tab).at(-1);
    expect(ready?.chat).toBe(fresh.chat);
  });

  test('a conversation opened by its address gets the same value on every load', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const a = await openChat(context, engine, `${MOCK_URL}c/opened-by-address`);
    const chatA = (await engine.waitFor('chat_ready', (m) => m.tab === a.tab)).chat;
    expect(chatA).toMatch(CHAT);
    expect(chatA).not.toContain('opened');
    const b = await openChat(context, engine, `${MOCK_URL}c/opened-by-address`);
    const chatB = (await engine.waitFor('chat_ready', (m) => m.tab === b.tab)).chat;
    expect(chatB).toBe(chatA);
    const c = await openChat(context, engine, `${MOCK_URL}c/another-one`);
    expect((await engine.waitFor('chat_ready', (m) => m.tab === c.tab)).chat).not.toBe(chatA);
  });

  test('replies already on the page are never reported; turns still count every reply', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine, MOCK_URL);
    await userSends(page, 'one');
    await engine.waitFor('assistant_done', (m) => m.turn === 1);
    await userSends(page, 'two');
    await engine.waitFor('assistant_done', (m) => m.turn === 2);

    // Reload: the page renders both replies again; they are history, not reported.
    const mark = engine.mark();
    await page.reload();
    await expect(page.locator('[data-role="assistant"]')).toHaveCount(2);
    await page.waitForTimeout(1200);
    expect(engine.all('assistant_done')).toHaveLength(2);

    // The next reply is turn 3: every reply in the chat counts.
    await userSends(page, 'three');
    const third = await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, mark);
    expect(third.turn).toBe(3);
    expect(engine.all('assistant_done')).toHaveLength(3);
  });
});

test.describe('chat id, provider without chat ids', () => {
  test('a new random value for each page load and each new chat, the same within one', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine, NOID_URL);
    const ready = await engine.waitFor('chat_ready', (m) => m.tab === tab);
    expect(ready.provider).toBe('mock-noid');
    const first = ready.chat;
    expect(first).toMatch(CHAT);

    await userSends(page, 'hello');
    const d1 = await engine.waitFor('assistant_done', (m) => m.tab === tab);
    expect(d1).toMatchObject({ chat: first, turn: 1 });
    await userSends(page, 'and more');
    const d2 = await engine.waitFor('assistant_done', (m) => m.tab === tab && m.turn === 2);
    expect(d2.chat).toBe(first);

    // Reload: a new value, and the replies on the page are not reported again.
    let mark = engine.mark();
    await page.reload();
    const afterReload = await engine.waitFor('chat_ready', (m) => m.tab === tab && m.chat !== first, 15_000, mark);
    expect(afterReload.chat).toMatch(CHAT);
    await page.waitForTimeout(1200);
    expect(engine.all('assistant_done')).toHaveLength(2);
    // Turns still count every reply on the page.
    await userSends(page, 'third');
    const d3 = await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, mark);
    expect(d3).toMatchObject({ chat: afterReload.chat, turn: 3 });

    // A new chat: a new value, announced before anything that belongs to it.
    mark = engine.mark();
    await page.locator('#new-chat').click();
    const fresh = await engine.waitFor('chat_ready', (m) => m.tab === tab && m.chat !== afterReload.chat, 15_000, mark);
    expect(fresh.chat).toMatch(CHAT);
    expect(fresh.chat).not.toBe(first);
    await userSends(page, 'new topic');
    const d4 = await engine.waitFor('assistant_done', (m) => m.tab === tab, 15_000, mark);
    expect(d4).toMatchObject({ chat: fresh.chat, turn: 1 });
  });
});

test('a skipped card shows its word', async ({ context, extensionId, engine }) => {
  await pair(context, extensionId, engine);
  const { tab } = await openChat(context, engine, MOCK_URL);
  const panel = await openPanel(context, extensionId, tab);
  engine.send({ type: 'task_state', tab, task: 't1', state: 'running' });
  engine.send({
    type: 'cards',
    tab,
    task: 't1',
    cards: [
      { id: 't1:3:c1', call_id: 'c1', tool: 'fs.delete', summary: 'Delete a.tmp', status: 'denied', reversible: true },
      // Only changes are skipped (reads after a denied change still run), and the card names its cause.
      { id: 't1:3:c2', call_id: 'c2', tool: 'fs.delete', summary: 'Delete b.tmp', status: 'skipped', reversible: false, skipped_after: 'c1' },
      { id: 'x', call_id: 'c3', tool: 'fs.list', summary: 'An id of another shape', status: 'done', reversible: false },
    ],
  });
  const skipped = panel.locator('[data-card-id="t1:3:c2"]');
  await expect(skipped).toHaveAttribute('data-status', 'skipped');
  await expect(skipped.getByTestId('card-status')).toHaveText('skipped');
  await expect(skipped.getByTestId('card-skipped-after')).toContainText('was denied: Delete a.tmp');
  await expect(panel.getByTestId('card')).toHaveCount(3);
});

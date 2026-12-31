/**
 * Tests that try to break the extension: a dying engine, hostile frames,
 * reloads, duplicates, several tabs, a killed service worker, a hostile page,
 * hostile text, stalled replies and a user who types at the wrong moment.
 */
import type { Page } from '@playwright/test';
import { unfold,
  test,
  expect,
  pair,
  openChat,
  openPanel,
  userSends,
  galamayBlock,
  stopServiceWorker,
  pageUrl,
  INSTRUCTIONS,
  readChanges,
} from './fixtures.ts';
import { SEND_TEXT_CHARS } from '../../src/shared/protocol.ts';

type Mock = {
  mockChat: {
    enqueue(r: Record<string, unknown>): void;
    sent(): string[];
    resume(): void;
    rerender(): void;
  };
  __pwned?: unknown;
};

const enqueue = (page: Page, reply: Record<string, unknown>): Promise<void> =>
  page.evaluate((r) => (window as unknown as Mock).mockChat.enqueue(r), reply);
const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as Mock).mockChat.sent());

test.describe('break it', () => {
  test('the engine dies mid-task and comes back', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'd1', state: 'waiting_approval' });
    engine.send({
      type: 'approval',
      tab,
      task: 'd1',
      calls: [{ call_id: 'c1', tool: 'fs.write', summary: 'Write a.txt', risk: 'write', reversible: true, reason: 'r', effects: [{ op: 'write', path: 'C:/a.txt' }] }],
    });
    await readChanges(panel);
    await expect(panel.getByTestId('allow-call')).toBeEnabled();

    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');
    // Fail closed: no approving while the app is away.
    await expect(panel.getByTestId('allow-call')).toBeDisabled();
    await expect(panel.getByTestId('approval-offline')).toBeVisible();

    let before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-link', 'connected');
    await expect(panel.getByTestId('allow-call')).toBeEnabled();
    await panel.getByTestId('allow-call').click();
    await engine.waitFor('decision', () => true, 10_000, before);

    // A second request, and the app dies again.
    engine.send({
      type: 'approval',
      tab,
      task: 'd1',
      calls: [{ call_id: 'c2', tool: 'fs.write', summary: 'Write b.txt', risk: 'write', reversible: true, reason: 'r', effects: [{ op: 'write', path: 'C:/b.txt' }] }],
    });
    await expect(panel.getByTestId('approval-call')).toHaveCount(1);
    await engine.stop();
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'disconnected');

    // The user keeps chatting meanwhile: the message waits and is sent once. Writing
    // in the chat closes the waiting request (section 3), so it is no longer offered.
    await userSends(page, 'while the app was down');
    await expect.poll(() => sent(page)).toContain('while the app was down');
    await expect(panel.getByTestId('approval')).toHaveCount(0);

    before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    await engine.waitFor('chat_ready', (m) => m.tab === tab, 10_000, before);
    const um = await engine.waitFor('user_message', () => true, 10_000, before);
    expect(um.text).toBe('while the app was down');
    // The reply finished while the app was away; it is delivered after the reconnect.
    await engine.waitFor('assistant_done', (m) => m.turn === 1, 10_000, before);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-link', 'connected');

    // Nothing was sent twice.
    await page.waitForTimeout(500);
    expect(engine.all('user_message')).toHaveLength(1);
    expect(engine.all('assistant_done')).toHaveLength(1);
    expect(engine.all('decision')).toHaveLength(1);
  });

  test('garbage, oversized and wrongly typed messages are ignored; the link stays up', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.sendRaw('this is not json');
    engine.sendRaw('{"v":3,"type":"cards"');
    engine.sendRaw(Buffer.from([1, 2, 3]), true);
    engine.sendRaw(JSON.stringify({ v: 3, id: 'big', type: 'cards', tab, task: 'g', cards: [{ id: 'x', call_id: 'c', tool: 't', summary: 'x'.repeat(1_500_000), status: 'done', reversible: true }] }));
    engine.sendRaw(JSON.stringify({ v: 3, id: 'w1', type: 'cards', tab: String(tab), task: 'g', cards: [] }));
    engine.sendRaw(JSON.stringify({ v: 3, id: 'w2', type: 'approval', tab, task: 'g', calls: [{ call_id: 'c1' }] }));
    engine.sendRaw(JSON.stringify({ v: 4, id: 'w3', type: 'task_state', tab, task: 'g', state: 'running' }));
    engine.sendRaw(JSON.stringify({ v: 3, id: 'w4', type: 'self_destruct', tab }));
    engine.sendRaw(JSON.stringify({ v: 3, id: 'w5', type: 'task_state', tab, task: 'g', state: 'exploded' }));
    engine.sendRaw(JSON.stringify([1, 2, 3]));
    engine.sendRaw(JSON.stringify({ v: 3, id: 'w6', type: 'send_text', tab, task: 'g', seq: 1, text: 42 }));
    await expect(panel.getByTestId('dropped')).toHaveText('Ignored 11 invalid messages from the app.');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-link', 'connected');
    expect(engine.all('delivery')).toHaveLength(0);
    // A valid message right after still works.
    engine.send({ type: 'task_state', tab, task: 'g', state: 'running' });
    engine.send({ type: 'cards', tab, task: 'g', cards: [{ id: 'ok', call_id: 'c', tool: 'fs.list', summary: 'fine', status: 'done', reversible: false }] });
    await expect(panel.getByTestId('card')).toHaveCount(1);
    // A send_text for a tab with no chat is answered, not typed anywhere.
    const id = engine.send({ type: 'send_text', tab: 999999, task: 'g', seq: 1, text: '[galamay results]\nx' });
    expect((await engine.waitFor('delivery', (m) => m.re === id)).error).toBe('tab_not_available');
    // Text without the Galamay marker is refused.
    const id2 = engine.send({ type: 'send_text', tab, task: 'g', seq: 2, text: 'plain text pretending to be the user' });
    expect((await engine.waitFor('delivery', (m) => m.re === id2)).error).toBe('missing_marker');
  });

  test('the page reloads mid-reply: the reply is reported once, complete', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    const reply = `Working on it.\n\n${galamayBlock([{ id: 'c1', tool: 'fs.list', args: { path: 'C:/x' } }])}`;
    await enqueue(page, { text: reply, chunks: 12, delayMs: 250 });
    await userSends(page, 'list it');
    await engine.waitFor('user_message');
    await expect(page.locator('[data-role="assistant"] .msg-content')).not.toHaveText('');
    await page.reload();
    const done = await engine.waitFor('assistant_done', () => true, 20_000);
    expect(done).toMatchObject({ turn: 1, complete: true, text: reply });
    await page.waitForTimeout(1500);
    expect(engine.all('assistant_done')).toHaveLength(1);
    expect(engine.all('chat_closed')).toHaveLength(0);
  });

  test('the same reply seen twice (re-render, reload) is reported once', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await userSends(page, 'hello');
    await engine.waitFor('assistant_done');
    await page.evaluate(() => (window as unknown as Mock).mockChat.rerender());
    await page.evaluate(() => (window as unknown as Mock).mockChat.rerender());
    await page.reload();
    await page.waitForTimeout(1500);
    expect(engine.all('assistant_done')).toHaveLength(1);
    expect(engine.all('user_message')).toHaveLength(1);
  });

  test('two chat tabs at once stay separate', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const a = await openChat(context, engine);
    const b = await openChat(context, engine);
    expect(a.tab).not.toBe(b.tab);
    const panelA = await openPanel(context, extensionId, a.tab);
    const panelB = await openPanel(context, extensionId, b.tab);

    await userSends(a.page, 'from A');
    await userSends(b.page, 'from B');
    expect((await engine.waitFor('user_message', (m) => m.text === 'from A')).tab).toBe(a.tab);
    expect((await engine.waitFor('user_message', (m) => m.text === 'from B')).tab).toBe(b.tab);
    await engine.waitFor('assistant_done', (m) => m.tab === a.tab);
    await engine.waitFor('assistant_done', (m) => m.tab === b.tab);

    engine.send({ type: 'cards', tab: a.tab, task: 'ta', cards: [{ id: 'a1', call_id: 'c1', tool: 'fs.list', summary: 'card for A', status: 'done', reversible: false }] });
    engine.send({ type: 'cards', tab: b.tab, task: 'tb', cards: [{ id: 'b1', call_id: 'c1', tool: 'fs.list', summary: 'card for B', status: 'done', reversible: false }] });
    await expect(panelA.getByTestId('card-summary')).toHaveText(['card for A']);
    await expect(panelB.getByTestId('card-summary')).toHaveText(['card for B']);

    const id = engine.send({ type: 'send_text', tab: b.tab, task: 'tb', seq: 1, text: '[galamay results]\nonly for B' });
    expect((await engine.waitFor('delivery', (m) => m.re === id)).ok).toBe(true);
    expect(await sent(b.page)).toContain('[galamay results]\nonly for B');
    expect(await sent(a.page)).not.toContain('[galamay results]\nonly for B');
  });

  test('the service worker is stopped mid-task and restarts without losing anything', async ({ context, extensionId, engine, serviceWorker }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await userSends(page, 'start');
    await engine.waitFor('assistant_done');
    engine.send({ type: 'task_state', tab, task: 's1', state: 'waiting_approval' });
    engine.send({ type: 'cards', tab, task: 's1', cards: [{ id: 's1:c1', call_id: 'c1', tool: 'fs.write', summary: 'Write x', status: 'needs_approval', reversible: true }] });
    engine.send({
      type: 'approval',
      tab,
      task: 's1',
      calls: [{ call_id: 'c1', tool: 'fs.write', summary: 'Write x', risk: 'write', reversible: true, reason: 'r', effects: [{ op: 'write', path: 'C:/x' }] }],
    });
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('approval')).toBeVisible();
    // The user reads the request before the worker stops: it is unlocked.
    await readChanges(panel);
    await expect(panel.getByTestId('allow-call')).toBeEnabled();

    const before = engine.mark();
    await serviceWorker.evaluate(() => {
      (globalThis as { galamayTestMarker?: string }).galamayTestMarker = 'old worker';
    });
    await stopServiceWorker(context, extensionId);
    // The panel's port to the worker closes and reconnects, which starts a new worker;
    // the new worker opens a new link session.
    await engine.waitSession(before);
    // A new exchange with a fresh nonce: nothing from the first session is reused.
    const hellos = engine.all('hello');
    expect(hellos).toHaveLength(2);
    expect(hellos[1]?.nonce).not.toBe(hellos[0]?.nonce);
    const workers = context.serviceWorkers();
    expect(workers).toHaveLength(1);
    const marker = await workers[0]?.evaluate(() => (globalThis as { galamayTestMarker?: string }).galamayTestMarker);
    expect(marker).toBeUndefined(); // a fresh JavaScript realm: the old worker is gone
    await engine.waitFor('chat_ready', (m) => m.tab === tab, 15_000, before);

    // State survived: the approval is still there and works. The app sent the same request again (same
    // previews), so what the user read stays read: no second reading is asked for.
    await expect(panel.getByTestId('approval')).toBeVisible();
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-link', 'connected');
    // The chat page is back with the new worker (for a moment the panel says "Page closed or reloading").
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('approval')).toHaveAttribute('data-checking', 'false');
    await expect(panel.getByTestId('locked-hint')).toHaveCount(0);
    const allow = panel.getByTestId('allow-call');
    await expect(allow).toBeEnabled();
    await allow.click();
    expect((await engine.waitFor('decision', () => true, 10_000, before)).calls.map((c) => c.call_id)).toEqual(['c1']);

    // The chat tab still works end to end, and the instruction block is not repeated.
    const id = engine.send({ type: 'send_text', tab, task: 's1', seq: 1, text: '[galamay results]\nafter restart' });
    expect((await engine.waitFor('delivery', (m) => m.re === id)).ok).toBe(true);
    await engine.waitFor('assistant_done', (m) => m.turn === 2);
    await userSends(page, 'and again');
    await engine.waitFor('user_message', (m) => m.text === 'and again');
    expect((await sent(page)).filter((t) => t.includes('[galamay instructions]'))).toHaveLength(1);
    expect(engine.all('assistant_done').map((m) => m.turn)).toEqual([1, 2]);
  });

  test('a page script cannot forge extension messages, trigger sends or read panel data', async ({ context, extensionId, engine }) => {
    engine.autoInstructions = INSTRUCTIONS;
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    engine.send({ type: 'cards', tab, task: 'h1', cards: [{ id: 'secret', call_id: 'c1', tool: 'fs.read', summary: 'SECRET-FILE-CONTENT', status: 'done', reversible: false, raw: 'SECRET-RAW' }] });
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('card')).toHaveCount(1);

    const probe = await page.evaluate(async (id) => {
      const out: Record<string, unknown> = {};
      const w = window as unknown as { chrome?: { runtime?: { sendMessage?: unknown; connect?: unknown } } };
      out['runtime'] = typeof w.chrome?.runtime?.sendMessage;
      out['connect'] = typeof w.chrome?.runtime?.connect;
      // Forge internal messages through every channel a page has.
      window.postMessage({ k: 'send_text', rid: 'x', key: 'y', text: '[galamay results]\nforged' }, '*');
      window.postMessage({ k: 'decision', task: 'h1', call_ids: ['c1'], allow: true, remember: 'task' }, '*');
      document.dispatchEvent(new CustomEvent('galamay', { detail: { k: 'send_text', text: 'forged' } }));
      // Read the extension's pages and storage.
      try {
        const r = await fetch(`chrome-extension://${id}/sidepanel/index.html`);
        out['fetch'] = r.status;
      } catch {
        out['fetch'] = 'blocked';
      }
      const frame = document.createElement('iframe');
      frame.src = `chrome-extension://${id}/sidepanel/index.html?tab=1`;
      document.body.append(frame);
      await new Promise((r) => setTimeout(r, 500));
      try {
        out['frame'] = frame.contentDocument?.body.innerText ?? 'no access';
      } catch {
        out['frame'] = 'no access';
      }
      out['page'] = new XMLSerializer().serializeToString(document).includes('SECRET');
      return out;
    }, extensionId);
    expect(probe['runtime']).toBe('undefined');
    expect(probe['connect']).toBe('undefined');
    expect(probe['fetch']).toBe('blocked');
    expect(probe['frame']).not.toContain('SECRET');
    expect(probe['page']).toBe(false);

    // A synthetic Enter from the page: no instruction block, and it is not reported as the user's message.
    await page.evaluate(() => {
      const c = document.querySelector<HTMLTextAreaElement>('#composer');
      if (!c) return;
      c.value = 'typed by a page script';
      c.dispatchEvent(new Event('input', { bubbles: true }));
      c.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
    });
    await expect.poll(() => sent(page)).toContain('typed by a page script');
    await page.waitForTimeout(800);
    expect((await sent(page)).some((t) => t.includes('[galamay instructions]'))).toBe(false);
    expect(engine.all('user_message')).toHaveLength(0);
    expect(engine.all('decision')).toHaveLength(0);
    expect(engine.all('delivery')).toHaveLength(0);
    expect((await sent(page)).some((t) => t.includes('forged'))).toBe(false);
  });

  test('hostile and huge text is typed as plain text and rendered as text', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const evil = '[galamay results]\n<script>window.__pwned = 1</script><img src=x onerror="window.__pwned = 2"><b>bold?</b> & &amp; "quotes"';
    const id = engine.send({ type: 'send_text', tab, task: 'x1', seq: 1, text: evil });
    expect((await engine.waitFor('delivery', (m) => m.re === id)).ok).toBe(true);
    expect((await sent(page)).at(-1)).toBe(evil);
    await expect(page.locator('[data-role="user"]').last()).toHaveText(evil);
    expect(await page.evaluate(() => (window as unknown as Mock).__pwned)).toBeUndefined();
    await engine.waitFor('assistant_done', (m) => m.turn === 1);

    // The longest text the link allows is typed whole; one character more breaks the bound
    // (section 3, "Limits are strict on receipt"): the message is refused as a whole, nothing
    // is typed or cut, no delivery is sent, and the panel says a message was ignored.
    const head = '[galamay results]\n';
    const huge = `${head}${'0123456789'.repeat(SEND_TEXT_CHARS)}`.slice(0, SEND_TEXT_CHARS);
    const id2 = engine.send({ type: 'send_text', tab, task: 'x1', seq: 2, text: huge });
    expect((await engine.waitFor('delivery', (m) => m.re === id2, 30_000)).ok).toBe(true);
    expect((await sent(page)).at(-1)?.length).toBe(SEND_TEXT_CHARS);
    await engine.waitFor('assistant_done', (m) => m.turn === 2);
    const typed = (await sent(page)).length;
    const id3 = engine.send({ type: 'send_text', tab, task: 'x1', seq: 3, text: `${huge}0` });
    await expect(panel.getByTestId('dropped')).toHaveText('Ignored 1 invalid message from the app.');
    await new Promise((r) => setTimeout(r, 500));
    expect(engine.all('delivery').some((m) => m.re === id3)).toBe(false);
    expect(await sent(page)).toHaveLength(typed);

    engine.send({ type: 'cards', tab, task: 'x1', cards: [{ id: 'e', call_id: 'c1', tool: '<b>tool</b>', summary: evil, status: 'failed', reversible: false, detail: { kind: 'error', text: evil }, raw: evil }] });
    await expect(panel.getByTestId('card-summary')).toHaveText(evil);
    expect(await panel.locator('img, script:not([src]), b').count()).toBe(0);
    expect(await panel.evaluate(() => (window as unknown as Mock).__pwned)).toBeUndefined();
  });

  test('"View raw" shows hidden characters as escapes, set apart, and markup as text', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const raw = '{"path":"invoice\u{202E}fdp.exe"}\nzero\u{200B}width\u{200D}\u{FEFF}\u{0007}\u{001B}[0m\u{2066}x\u{2069}\n<b>bold?</b><img src=x onerror="window.__pwned = 3">';
    engine.send({
      type: 'cards',
      tab,
      task: 'r1',
      cards: [{ id: 'r', call_id: 'c1', tool: 'fs.read', summary: 'Read invoice\u{202E}fdp.exe', status: 'done', reversible: false, raw }],
    });
    const card = panel.locator('[data-card-id="r"]');
    await unfold(card);
    await card.getByText('View raw').click();
    const shown = card.getByTestId('card-raw');
    await expect(shown).toBeVisible();
    const text = await shown.evaluate((e) => e.textContent);
    expect(text).toBe(
      '{"path":"invoice\\u{202E}fdp.exe"}\nzero\\u{200B}width\\u{200D}\\u{FEFF}\\u{7}\\u{1B}[0m\\u{2066}x\\u{2069}\n<b>bold?</b><img src=x onerror="window.__pwned = 3">',
    );
    expect(text).not.toMatch(/(?![\n\t])[\p{Cc}\u{200B}-\u{200F}\u{202A}-\u{202E}\u{2060}-\u{2069}\u{FEFF}]/u);
    // Each escape is its own element, in the accent colour, not the text colour.
    await expect(shown.locator('.esc')).toHaveText(['\\u{202E}', '\\u{200B}', '\\u{200D}', '\\u{FEFF}', '\\u{7}', '\\u{1B}', '\\u{2066}', '\\u{2069}']);
    const colours = await shown.evaluate((e) => [getComputedStyle(e).color, getComputedStyle(e.querySelector('.esc') ?? e).color]);
    expect(colours[0]).not.toBe(colours[1]);
    expect(await shown.locator('b, img').count()).toBe(0);
    // The summary shows the override escaped too.
    await expect(card.getByTestId('card-summary')).toHaveText('Read invoice\\u{202E}fdp.exe');
    expect(await panel.evaluate(() => (window as unknown as Mock).__pwned)).toBeUndefined();
  });

  test('a stalled reply is reported as needing the user, then finishes normally', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = 'part one, part two, part three, part four';
    await enqueue(page, { text, chunks: 4, delayMs: 100, stallAfterChunks: 2 });
    await userSends(page, 'go');
    await engine.waitFor('chat_ready', (m) => m.tab === tab && m.state === 'busy');
    await engine.waitFor('chat_ready', (m) => m.tab === tab && m.state === 'needs_user', 15_000);
    expect(engine.all('assistant_done')).toHaveLength(0);
    const mark = engine.mark();
    await page.evaluate(() => (window as unknown as Mock).mockChat.resume());
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ turn: 1, text, complete: true });
    await engine.waitFor('chat_ready', (m) => m.tab === tab && m.state === 'ready', 10_000, mark);
  });

  test('a cut-off reply is reported as not complete', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page } = await openChat(context, engine);
    await enqueue(page, { text: '```galamay\n{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/', chunks: 4, cutoffAfterChunks: 2 });
    await userSends(page, 'go');
    const done = await engine.waitFor('assistant_done');
    expect(done.complete).toBe(false);
  });

  test('the user is typing while a send_text arrives: their draft is kept and the send is refused', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await page.locator('#composer').click();
    await page.keyboard.insertText('my unfinished draft');
    const id = engine.send({ type: 'send_text', tab, task: 'y1', seq: 1, text: '[galamay results]\nresults' });
    const d = await engine.waitFor('delivery', (m) => m.re === id);
    // A draft in the box makes the chat busy: nothing is typed, and the engine sends again later.
    expect(d).toMatchObject({ ok: false, error: 'chat_busy' });
    await expect(page.locator('#composer')).toHaveValue('my unfinished draft');
    expect(await sent(page)).toEqual([]);
    // The user's own message goes out normally afterwards.
    await page.keyboard.press('Enter');
    expect((await engine.waitFor('user_message')).text).toBe('my unfinished draft');
    // While the AI answers, a send_text is refused too, not typed over the reply. First the 2 s
    // Galamay keeps between its own messages on a site (pacing) pass, so seq 2 is not held.
    await page.waitForTimeout(2100);
    // The reply lasts longer than the few seconds Galamay holds a send for a busy chat.
    await enqueue(page, { text: 'slow reply '.repeat(90), chunks: 90, delayMs: 100 });
    await userSends(page, 'another');
    await expect(page.locator('#stop')).toBeVisible();
    const id2 = engine.send({ type: 'send_text', tab, task: 'y1', seq: 2, text: '[galamay results]\nlate' });
    expect((await engine.waitFor('delivery', (m) => m.re === id2)).error).toBe('chat_busy');
  });

  test('the link drops after the text was typed but before the engine heard back: no second typing', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nresult that must be typed once';
    await page.evaluate(() => (window as unknown as { mockChat: { holdSendButton(ms: number): void } }).mockChat.holdSendButton(800));
    engine.send({ type: 'send_text', tab, task: 'r1', seq: 1, text });
    await page.waitForTimeout(150);
    await engine.stop(); // the answer to this send_text is lost with the connection
    await expect.poll(() => sent(page)).toContain(text);
    expect(engine.all('delivery')).toHaveLength(0);
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    // The engine does not know whether it went out, so it asks again.
    const again = engine.send({ type: 'send_text', tab, task: 'r1', seq: 1, text });
    expect(await engine.waitFor('delivery', (m) => m.re === again)).toMatchObject({ ok: true });
    await page.waitForTimeout(500);
    expect((await sent(page)).filter((t) => t === text)).toHaveLength(1);
  });

  test('the link drops while the text is still being typed: the repeated request is answered once, no second typing', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const text = '[galamay results]\nslow page result';
    await page.evaluate(() => (window as unknown as { mockChat: { holdSendButton(ms: number): void } }).mockChat.holdSendButton(2500));
    engine.send({ type: 'send_text', tab, task: 'r2', seq: 1, text });
    await page.waitForTimeout(150);
    await engine.stop();
    const before = engine.mark();
    await engine.start();
    await engine.waitSession(before);
    expect(await sent(page)).not.toContain(text); // still waiting for the send button
    const again = engine.send({ type: 'send_text', tab, task: 'r2', seq: 1, text });
    expect(await engine.waitFor('delivery', (m) => m.re === again)).toMatchObject({ ok: true });
    await page.waitForTimeout(500);
    expect((await sent(page)).filter((t) => t === text)).toHaveLength(1);
    expect(engine.all('delivery')).toHaveLength(1);
  });

  test('the side panel without a chat tab says what to do', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'sidepanel', 424242));
    await expect(page.getByTestId('not-a-chat')).toContainText('Open a chat page to use Galamay here.');
  });
});

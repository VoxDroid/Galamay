/**
 * The site probe against the mock chat: a normal page answers `ok: true`; a
 * page whose send button is gone while text waits in the box answers
 * `ok: false` with `send_button` found 0, and the side panel says so, with a
 * "Check again" that looks again without asking the app. The answer holds
 * counts only, never the text in the box.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel } from './fixtures.ts';
import { FakeEngine } from './fake-engine.ts';

const NAMES = ['composer', 'send_button', 'stop_button', 'user_message', 'assistant_message', 'chat_id'];
const DRAFT = 'KESTREL-MARKER-4410 a message I am still writing';

async function probe(engine: FakeEngine, tab: number) {
  const id = engine.send({ type: 'probe', tab });
  return engine.waitFor('probe_result', (m) => m.re === id);
}

/** The mock's send button stops being what the adapter looks for (a site that renamed it). */
const renameSend = (page: Page, to: string): Promise<void> => page.evaluate((id) => document.querySelector('#send, #send-renamed')?.setAttribute('id', id), to);

test.describe('the site probe', () => {
  test('a normal page answers ok, with the six checks in order and counts only', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const r = await probe(engine, tab);
    expect(Object.keys(r).sort()).toEqual(['busy', 'checks', 'composer_chars', 'id', 'ok', 'provider', 're', 'tab', 'type', 'v']);
    expect(r).toMatchObject({ tab, provider: 'mock', ok: true, busy: false, composer_chars: 0 });
    expect(r.checks.map((c) => c.name)).toEqual(NAMES);
    expect(Object.fromEntries(r.checks.map((c) => [c.name, c.found]))).toEqual({
      composer: 1,
      send_button: 1,
      stop_button: 0,
      user_message: 0,
      assistant_message: 0,
      chat_id: 0,
    });
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('probe-problem')).toHaveCount(0);
  });

  test('works for a chat Galamay is not used in, and changes nothing on the page', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine, 'ask');
    const { page, tab } = await openChat(context, engine);
    await page.locator('#composer').fill(DRAFT);
    const before = await page.evaluate(() => ({ html: new XMLSerializer().serializeToString(document.body), value: (document.querySelector('#composer') as HTMLTextAreaElement).value, active: document.activeElement?.id ?? '' }));
    const r = await probe(engine, tab);
    expect(r.ok).toBe(true);
    expect(r.composer_chars).toBe(DRAFT.length);
    // Counts only: the text in the message box is not in the answer, and nothing on the page moved.
    expect(JSON.stringify(r)).not.toContain('KESTREL');
    const after = await page.evaluate(() => ({ html: new XMLSerializer().serializeToString(document.body), value: (document.querySelector('#composer') as HTMLTextAreaElement).value, active: document.activeElement?.id ?? '' }));
    expect(after).toEqual(before);
  });

  test('no send button while text waits in the box: not ok, the panel says so, and Check again looks again', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await renameSend(page, 'send-renamed');
    await page.locator('#composer').fill(DRAFT);
    const r = await probe(engine, tab);
    expect(r.ok).toBe(false);
    expect(r.checks.map((c) => c.name)).toEqual(NAMES);
    expect(r.checks.find((c) => c.name === 'send_button')?.found).toBe(0);
    expect(r.checks.find((c) => c.name === 'composer')?.found).toBe(1);
    expect(r.composer_chars).toBe(DRAFT.length);
    expect(JSON.stringify(r)).not.toContain('KESTREL');

    const line = panel.getByTestId('probe-problem');
    await expect(line).toBeVisible();
    await expect(line).toContainText("This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.");
    const answers = engine.all('probe_result').length;

    // The send button is back: Check again runs the probe here, without asking the app.
    await renameSend(page, 'send');
    await panel.getByTestId('probe-again').click();
    await expect(panel.getByTestId('probe-problem')).toHaveCount(0);
    expect(engine.all('probe_result')).toHaveLength(answers);
  });

  test('the page looks at itself once, a few seconds after it starts, and tells the panel, not the app', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await renameSend(page, 'send-renamed');
    await page.locator('#composer').fill(DRAFT);
    await expect(panel.getByTestId('probe-problem')).toBeVisible({ timeout: 15_000 });
    expect(engine.all('probe_result')).toHaveLength(0);
  });

  test('a tab the extension does not know is answered not ok, by the provider "unknown"', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const r = await probe(engine, 987654);
    expect(r).toMatchObject({ tab: 987654, provider: 'unknown', ok: false, checks: [], busy: false, composer_chars: 0 });
  });
});

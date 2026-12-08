import { FakeEngine } from './fake-engine.ts';
import { test, expect, pair, pageUrl, openChat, openPanel, MOCK_URL } from './fixtures.ts';

test.describe('pairing', () => {
  test('right code: paired, token stored, session opened with the extension origin', async ({ context, extensionId, engine, serviceWorker }) => {
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'not_paired');

    const code = engine.openPairing();
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill(code);
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');

    const pairMsg = await engine.waitFor('pair');
    expect(pairMsg.code).toBe(code);
    const hello = await engine.waitFor('hello');
    expect(hello.token).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(hello.ext_version).toBe('0.1.0');

    const stored = await serviceWorker.evaluate(async () => (await chrome.storage.local.get('galamay.token'))['galamay.token']);
    expect(stored).toBe(hello.token);

    const accepted = engine.upgrades.filter((u) => u.accepted);
    expect(accepted.length).toBeGreaterThan(0);
    for (const u of accepted) {
      expect(u.path).toBe('/link');
      expect(u.host).toBe('127.0.0.1:47615');
      expect(u.origin).toBe(`chrome-extension://${extensionId}`);
    }
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
    await expect(page.getByTestId('link-status-text')).toContainText('Connected to the Galamay app');
  });

  test('wrong code: clear failure, and pairing closes after five tries', async ({ context, extensionId, engine }) => {
    engine.openPairing('111111');
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    for (let i = 1; i <= 5; i++) {
      await page.getByTestId('pair-code').fill('222222');
      await page.getByTestId('pair-submit').click();
      const expected = i < 5 ? 'bad_code' : 'pairing_closed';
      await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', expected);
    }
    await expect(page.getByTestId('pair-result')).toContainText('Start pairing again in the app');
    // The right code no longer works: the code is void.
    await page.getByTestId('pair-code').fill('111111');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'pairing_closed');
    expect(engine.all('hello')).toHaveLength(0);
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'pairing_failed');
  });

  test('app not running: says so', async ({ context, extensionId, engine }) => {
    await engine.stop();
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill('123456');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'app_not_running');
    await expect(page.getByTestId('pair-result')).toContainText('not running');
  });

  test('the code field only takes six digits', async ({ context, extensionId }) => {
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    const input = page.getByTestId('pair-code');
    await input.pressSequentially('12a3-45 6789');
    await expect(input).toHaveValue('123456');
    await expect(page.getByTestId('pair-submit')).toBeEnabled();
    await input.fill('123');
    await expect(page.getByTestId('pair-submit')).toBeDisabled();
  });

  test('finds the engine on a later port when the default one is taken', async ({ context, extensionId }) => {
    const engine = new FakeEngine(47617);
    await engine.start();
    try {
      await pair(context, extensionId, engine);
      const { tab } = await openChat(context, engine);
      const panel = await openPanel(context, extensionId, tab);
      await expect(panel.getByTestId('link-status-text')).toContainText('Connected');
    } finally {
      await engine.stop();
    }
  });

  test('a revoked token shows "pair again" and stops retrying', async ({ context, extensionId, engine, serviceWorker }) => {
    await pair(context, extensionId, engine);
    engine.revokeAll();
    await engine.stop();
    await engine.start();
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'unauthorized', { timeout: 20_000 });
    await expect(panel.getByTestId('open-pairing')).toBeVisible();
    const stored = await serviceWorker.evaluate(async () => (await chrome.storage.local.get('galamay.token'))['galamay.token']);
    expect(stored).toBeUndefined();
  });

  test('forget pairing removes the token and closes the link', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('unpair').click();
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'not_paired');
    await expect.poll(() => engine.connected).toBe(false);
  });

  test('web pages cannot open the link: the engine sees their origin and refuses', async ({ context, engine }) => {
    const page = await context.newPage();
    await page.goto(MOCK_URL);
    const outcome = await page.evaluate(
      () =>
        new Promise<string>((resolve) => {
          const ws = new WebSocket('ws://127.0.0.1:47615/link');
          ws.onopen = () => resolve('open');
          ws.onerror = () => resolve('refused');
        }),
    );
    expect(outcome).toBe('refused');
    expect(engine.upgrades.some((u) => u.origin === 'http://127.0.0.1:47690' && !u.accepted)).toBe(true);
  });
});

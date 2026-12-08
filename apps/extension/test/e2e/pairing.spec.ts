import { FakeEngine } from './fake-engine.ts';
import { test, expect, pair, pageUrl, openChat, openPanel, stopServiceWorker, userSends, MOCK_URL } from './fixtures.ts';

test.describe('pairing', () => {
  test('right code: paired by CPace, only the link key stored, session opened with the extension origin', async ({ context, extensionId, engine, serviceWorker }) => {
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'not_paired');

    const code = engine.openPairing();
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill(code);
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');

    // `pair` asks only whether pairing is open: a nonce, nothing from the code.
    const pairMsg = await engine.waitFor('pair');
    expect(Object.keys(pairMsg).sort()).toEqual(['id', 'nonce', 'type', 'v']);
    expect(pairMsg.nonce).toMatch(/^[A-Za-z0-9_-]{43}$/);
    const share = await engine.waitFor('pair_share');
    expect(Object.keys(share).sort()).toEqual(['id', 'share', 'type', 'v']);
    const confirm = await engine.waitFor('pair_confirm');
    expect(confirm.confirm).toMatch(/^[A-Za-z0-9_-]{86}$/);
    expect(engine.pairLog).toEqual(['share: taken', 'confirm: right']);
    const hello = await engine.waitFor('hello');
    expect(Object.keys(hello).sort()).toEqual(['ext_version', 'id', 'nonce', 'type', 'v']);
    expect(hello.ext_version).toBe('0.1.0');
    await engine.waitSession();

    // Both sides computed the same K; the extension keeps only K, and nothing secret went over the link.
    const key = engine.linkKeyHex;
    expect(key).toMatch(/^[0-9a-f]{64}$/);
    const stored = await serviceWorker.evaluate<Record<string, unknown>>(async () => await chrome.storage.local.get(null));
    expect(stored['galamay.pairing']).toEqual({ version: 3, link_key: key });
    expect(stored['galamay.token']).toBeUndefined();
    expect(JSON.stringify(stored)).not.toContain(code);
    expect(JSON.stringify(engine.received)).not.toContain(key ?? 'no key');
    expect(JSON.stringify(engine.received)).not.toContain(Buffer.from(key ?? '', 'hex').toString('base64url'));
    expect(JSON.stringify(engine.received)).not.toContain(code);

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
      // The fifth answer is `pairing_closed` after a tag: still a refused code (section 2).
      await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'bad_code');
      // One exchange per try: one share, one tag, never a second one of the same code.
      expect(engine.all('pair_share')).toHaveLength(i);
      expect(engine.all('pair_confirm')).toHaveLength(i);
    }
    expect(engine.codeAttempts).toBe(5);
    expect(engine.pairingOpen).toBe(false);
    // The right code no longer works: the code is void, and no share is sent for it.
    await page.getByTestId('pair-code').fill('111111');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'pairing_closed');
    await expect(page.getByTestId('pair-result')).toContainText('Start pairing again in the app');
    expect(engine.all('pair_share')).toHaveLength(5);
    expect(engine.all('hello')).toHaveLength(0);
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'pairing_failed');
  });

  test('a busy app: says so, and the same code works once it is not', async ({ context, extensionId, engine }) => {
    const code = engine.openPairing();
    engine.forceBusy = true;
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill(code);
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'busy');
    await expect(page.getByTestId('pair-result')).toContainText('the Galamay app is busy');
    expect(engine.all('pair_share')).toHaveLength(0);
    expect(engine.closes).toContain(1013);
    engine.forceBusy = false;
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');
  });

  test('an exchange cut after the share: tells the user to start a new code, and does not try the code again', async ({ context, extensionId, engine }) => {
    const code = engine.openPairing();
    engine.dropOnShare = true;
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill(code);
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete');
    await expect(page.getByTestId('pair-result')).toContainText('Start a new code in the Galamay app');
    expect(engine.all('pair_share')).toHaveLength(1);
    expect(engine.all('pair_confirm')).toHaveLength(0);
    expect(engine.codeAttempts).toBe(1);
    expect(engine.paired).toBe(false);
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'pairing_failed');
  });

  test('app not running: says so', async ({ context, extensionId, engine }) => {
    await engine.stop();
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill('123456');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'app_not_running');
    await expect(page.getByTestId('pair-result')).toContainText('no Galamay app answered');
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

  test('the app forgot the pairing: the extension keeps its own, says so and keeps looking', async ({ context, extensionId, engine, serviceWorker }) => {
    await pair(context, extensionId, engine);
    const read = async (): Promise<unknown> =>
      await serviceWorker.evaluate(async () => (await chrome.storage.local.get('galamay.pairing'))['galamay.pairing']);
    const kept = await read();
    engine.revokeAll();
    await engine.stop();
    await engine.start();
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    const status = panel.getByTestId('link-status');
    await expect(status).toHaveAttribute('data-kind', /^(app_not_found|disconnected)$/, { timeout: 20_000 });
    await expect(status).toHaveAttribute('data-found', 'other_app');
    await expect(panel.getByTestId('link-status-text')).toContainText('not the one this browser is paired with');
    await expect(panel.getByTestId('open-pairing')).toBeVisible();
    // Only the user's own unpair removes a pairing; `not_paired` from an app does not.
    expect(await read()).toEqual(kept);
    // Pairing again with that app works and opens a session.
    const before = engine.mark();
    await pair(context, extensionId, engine);
    await engine.waitSession(before);
    await expect(status).toHaveAttribute('data-kind', 'connected');
  });

  test('a Galamay app that is not paired, on a lower port, is passed over: the session is with the paired one', async ({ context, extensionId, engine }) => {
    // The engine on 47615 is not paired; the paired one is on a later port.
    const paired = new FakeEngine(47616);
    await paired.start();
    try {
      await pair(context, extensionId, paired);
      // 47615 was asked only whether pairing is open, and got only a nonce.
      expect(engine.all('pair')).toHaveLength(1);
      expect(engine.all('pair_share')).toHaveLength(0);
      const before = engine.mark();
      const pBefore = paired.mark();
      await paired.stop();
      await paired.start();
      await paired.waitSession(pBefore);
      // On each search the unpaired app gets a `hello` with a nonce and nothing else.
      expect(engine.all('hello').length).toBeGreaterThan(0);
      for (const m of engine.received.slice(before)) expect(['hello']).toContain(m.type);
      const { tab } = await openChat(context, paired);
      const panel = await openPanel(context, extensionId, tab);
      await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
      expect(engine.all('chat_ready')).toHaveLength(0);
    } finally {
      await paired.stop();
    }
  });

  test('an app paired with someone else, on the default port, gets a nonce and nothing more', async ({ context, extensionId, engine }) => {
    const paired = new FakeEngine(47616);
    await paired.start();
    try {
      await pair(context, extensionId, paired);
      engine.pairElsewhere();
      const before = engine.mark();
      const pBefore = paired.mark();
      // The paired app restarts; the search passes the other app first.
      await paired.stop();
      await paired.start();
      await paired.waitSession(pBefore);
      const { page, tab } = await openChat(context, paired);
      await userSends(page, 'private words for the paired app only');
      await paired.waitFor('user_message', (m) => m.tab === tab);
      // The other app answered `hello` with a proof made with the wrong key: the
      // extension closed it at once, without a `prove` or anything else.
      expect(engine.all('hello').length).toBeGreaterThan(0);
      const after = engine.received.slice(before);
      expect(after.map((m) => m.type).every((t) => t === 'hello')).toBe(true);
      expect(JSON.stringify(engine.received)).not.toContain('private words');
      expect(engine.closes).toHaveLength(0); // it was the extension that hung up
    } finally {
      await paired.stop();
    }
  });
  const OLD_DATA: Array<[number, Record<string, unknown>, Record<string, unknown>]> = [
    [1, { 'galamay.token': 'A'.repeat(43) }, { version: 1 }],
    [2, { 'galamay.pairing': { version: 2, link_key: 'ab'.repeat(32) } }, { version: 2 }],
  ];
  for (const [version, data, after] of OLD_DATA) {
    test(`stored pairing data of link version ${version}: asks to pair again`, async ({ context, extensionId, engine, serviceWorker }) => {
      await serviceWorker.evaluate(async (d) => {
        await chrome.storage.local.set(d);
      }, data);
      await stopServiceWorker(context, extensionId);
      const panel = await context.newPage();
      await panel.goto(pageUrl(extensionId, 'sidepanel'));
      await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'old_pairing');
      await expect(panel.getByTestId('link-status-text')).toContainText('Pair this browser with the app again');
      await expect(panel.getByTestId('open-pairing')).toBeVisible();
      let [sw] = context.serviceWorkers();
      sw ??= await context.waitForEvent('serviceworker');
      const stored = await sw.evaluate<Record<string, unknown>>(async () => await chrome.storage.local.get(null));
      // The old secret is gone; nothing was sent with it.
      expect(stored['galamay.token']).toBeUndefined();
      expect(stored['galamay.pairing']).toEqual(after);
      expect(engine.all('hello')).toHaveLength(0);
      await pair(context, extensionId, engine);
      await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
    });
  }

  test('forget pairing removes the key and closes the link', async ({ context, extensionId, engine }) => {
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

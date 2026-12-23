import type { BrowserContext, Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { FakeEngine } from './fake-engine.ts';
import { test, expect, pair, pageUrl, openChat, openPanel, stopServiceWorker, userSends, MOCK_URL } from './fixtures.ts';

const { version: VERSION } = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8')) as { version: string };

/** The same app started again on another port: it keeps its pairing. */
async function movedTo(port: number, app: FakeEngine): Promise<FakeEngine> {
  const moved = new FakeEngine(port);
  moved.adoptPairing(app);
  await app.stop();
  await moved.start();
  return moved;
}

test.describe('pairing', () => {
  test('the app works in another language: the page turns to it and still says that the browser is paired', async ({ context, extensionId, engine }) => {
    engine.appSettings.language = 'es';
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill(engine.openPairing());
    await page.getByTestId('pair-submit').click();
    await expect(page.locator('html')).toHaveAttribute('lang', 'es');
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');
    // It is said once: a page loaded later starts anew.
    await page.reload();
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
    await expect(page.getByTestId('pair-result')).toHaveCount(0);
  });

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
    // Nothing about the browser until the engine has proven that it holds the key (`client_info`, below).
    expect(Object.keys(hello).sort()).toEqual(['ext_version', 'id', 'nonce', 'say_now', 'type', 'v']);
    expect(hello.ext_version).toBe(VERSION);
    await engine.waitSession();
    // The browser's details come once the session is open, before anything else the extension sends in it.
    const info = await engine.waitFor('client_info');
    expect(Object.keys(info).sort()).toEqual(['browser', 'browser_version', 'id', 'platform', 'type', 'v']);
    expect(info.browser.length).toBeGreaterThan(0);
    expect(info.browser.length).toBeLessThanOrEqual(32);
    const order = engine.received.map((m) => m.type);
    expect(order.indexOf('client_info')).toBe(order.indexOf('prove') + 1);
    expect(engine.all('client_info')).toHaveLength(1);
    expect(JSON.stringify(engine.received.filter((m) => m.type !== 'client_info'))).not.toContain(info.browser);
    // The session exchange on the same connection confirmed the pending key: the code ended as paired.
    expect(engine.codeEnds).toEqual(['paired']);
    expect(engine.pairingPending).toBe(false);
    expect(engine.upgrades.filter((u) => u.accepted)).toHaveLength(1);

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
    const result = page.getByTestId('pair-result');
    for (let i = 1; i <= 5; i++) {
      await page.getByTestId('pair-code').fill('222222');
      await page.getByTestId('pair-submit').click();
      if (i < 5) {
        await expect(result).toHaveAttribute('data-reason', 'bad_code');
        await expect(result).toContainText('Check the code the Galamay app shows.');
      } else {
        // The fifth failed attempt voids the code: `pairing_closed` with cause `attempts`, worded for it.
        await expect(result).toHaveAttribute('data-reason', 'pairing_closed');
        await expect(result).toHaveAttribute('data-cause', 'attempts');
        await expect(result).toContainText('too many tries with this code failed, so it no longer works.');
      }
      // One exchange per try: one share, one tag, never a second one of the same code.
      expect(engine.all('pair_share')).toHaveLength(i);
      expect(engine.all('pair_confirm')).toHaveLength(i);
    }
    expect(engine.codeAttempts).toBe(5);
    expect(engine.codeFailed).toBe(5);
    expect(engine.codeEnds).toEqual(['attempts']);
    expect(engine.pairingOpen).toBe(false);
    // The right code no longer works: no code is open, and no share is sent for it.
    await page.getByTestId('pair-code').fill('111111');
    await page.getByTestId('pair-submit').click();
    await expect(result).toHaveAttribute('data-cause', 'none_open');
    await expect(result).toContainText('no Galamay app is waiting for a code. Start pairing in the Galamay app.');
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
    await expect(page.getByTestId('pair-result')).toContainText(
      'the Galamay app is handling other pairing attempts. Wait a few seconds and try again.',
    );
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
    await expect(page.getByTestId('pair-result')).toContainText(
      'pairing did not complete. Start pairing in the Galamay app again and type the new code.',
    );
    expect(engine.all('pair_share')).toHaveLength(1);
    expect(engine.all('pair_confirm')).toHaveLength(0);
    expect(engine.codeAttempts).toBe(1);
    expect(engine.codeFailed).toBe(1);
    expect(engine.paired).toBe(false);
    await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'pairing_failed');
    // Typing the same code again: that port is not asked again, so the attempt is not spent twice.
    engine.dropOnShare = false;
    const asked = engine.all('pair').length;
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete');
    expect(engine.all('pair')).toHaveLength(asked);
    expect(engine.all('pair_share')).toHaveLength(1);
    expect(engine.codeAttempts).toBe(1);
  });

  test('app not running: no app is waiting for a code', async ({ context, extensionId, engine }) => {
    await engine.stop();
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill('123456');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'pairing_closed');
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-cause', 'none_open');
    await expect(page.getByTestId('pair-result')).toContainText('no Galamay app is waiting for a code.');
  });

  test('no code open on the app: the cause it gives is worded, and no share is sent', async ({ context, extensionId, engine }) => {
    engine.openPairing('333333');
    engine.endPairing('cancelled');
    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('pair-code').fill('333333');
    await page.getByTestId('pair-submit').click();
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-cause', 'none_open');
    expect(engine.all('pair')).toHaveLength(1);
    expect(engine.all('pair_share')).toHaveLength(0);
    expect(engine.codeEnds).toEqual(['cancelled']);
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
    let paired = new FakeEngine(47616);
    await paired.start();
    try {
      await pair(context, extensionId, paired);
      // 47615 was asked only whether pairing is open, and got only a nonce.
      expect(engine.all('pair')).toHaveLength(1);
      expect(engine.all('pair_share')).toHaveLength(0);
      const before = engine.mark();
      // The extension asks the last port first, so the paired app comes back on a later one.
      paired = await movedTo(47617, paired);
      await paired.waitSession(0);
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
    let paired = new FakeEngine(47616);
    await paired.start();
    try {
      await pair(context, extensionId, paired);
      engine.pairElsewhere();
      const before = engine.mark();
      // The paired app restarts on a later port; the search passes the other app first.
      paired = await movedTo(47617, paired);
      await paired.waitSession(0);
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

/** The pairing record, read through whichever service worker is running now. */
async function storedPairing(context: BrowserContext): Promise<unknown> {
  try {
    let [sw] = context.serviceWorkers();
    sw ??= await context.waitForEvent('serviceworker', { timeout: 5_000 });
    return await sw.evaluate(async () => (await chrome.storage.local.get('galamay.pairing'))['galamay.pairing'] ?? null);
  } catch {
    return 'no worker';
  }
}

/** Starts a second pairing over an earlier one and waits until its `prove` reached the engine. */
async function pairAgainUntilProve(context: BrowserContext, extensionId: string, engine: FakeEngine): Promise<Page> {
  const code = engine.openPairing();
  const before = engine.mark();
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'pair'));
  await page.getByTestId('pair-code').fill(code);
  await page.getByTestId('pair-submit').click();
  await engine.waitFor('prove', () => true, 10_000, before);
  return page;
}

test.describe('pending pairing (section 2)', () => {
  test('the new key waits beside the earlier one until welcome; no answer: the engine kept the earlier key, and so does the extension', async ({
    context,
    extensionId,
    engine,
  }) => {
    await pair(context, extensionId, engine);
    const earlier = engine.linkKeyHex;
    engine.pendingProve = 'hold_before';
    const page = await pairAgainUntilProve(context, extensionId, engine);
    // Written before `prove`, beside the stored key, which is still the one in force on both sides.
    const during = (await storedPairing(context)) as { version: number; link_key: string; unconfirmed: string[] };
    expect(during.version).toBe(3);
    expect(during.link_key).toBe(earlier);
    expect(during.unconfirmed).toHaveLength(1);
    expect(during.unconfirmed[0]).not.toBe(earlier);
    expect(engine.linkKeyHex).toBe(earlier);
    // No `welcome` within 10 seconds: pairing did not complete.
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete', { timeout: 20_000 });
    engine.pendingProve = 'normal';
    // The engine dropped the pending key; on the next session exchange its proof settles it.
    await expect.poll(() => storedPairing(context), { timeout: 30_000 }).toEqual({ version: 3, link_key: earlier });
    expect(engine.codeEnds).toEqual(['paired', 'unfinished']);
    expect(engine.linkKeyHex).toBe(earlier);
  });

  test('cut after the engine stored the new key: the next session exchange shows it, and the extension keeps it', async ({
    context,
    extensionId,
    engine,
  }) => {
    await pair(context, extensionId, engine);
    const earlier = engine.linkKeyHex;
    engine.pendingProve = 'cut_after';
    const before = engine.mark();
    const page = await pairAgainUntilProve(context, extensionId, engine);
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete');
    engine.pendingProve = 'normal';
    const now = engine.linkKeyHex;
    expect(now).not.toBe(earlier);
    await engine.waitSession(before);
    await expect.poll(() => storedPairing(context), { timeout: 30_000 }).toEqual({ version: 3, link_key: now });
    expect(engine.codeEnds).toEqual(['paired', 'paired']);
    // The pairing page, which said that pairing did not complete, now says what the check found.
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-kept', 'true');
    await expect(page.getByTestId('pair-result')).toHaveText(
      'Paired. The connection was cut just before pairing finished, but the Galamay app kept the new pairing.',
    );
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
  });

  test('cut before the engine stored the new key: the earlier key stays in force on both sides', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const earlier = engine.linkKeyHex;
    engine.pendingProve = 'cut_before';
    const before = engine.mark();
    const page = await pairAgainUntilProve(context, extensionId, engine);
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete');
    await expect(page.getByTestId('pair-result')).toContainText('type the new code');
    engine.pendingProve = 'normal';
    await engine.waitSession(before);
    await expect.poll(() => storedPairing(context), { timeout: 30_000 }).toEqual({ version: 3, link_key: earlier });
    expect(engine.linkKeyHex).toBe(earlier);
    expect(engine.codeEnds).toEqual(['paired', 'unfinished']);
    // The earlier pairing is the one in use: "did not complete" was right, and nothing new is said.
    await page.waitForTimeout(500);
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'incomplete');
  });

  test('the app could not save the pairing it confirmed: the new key is dropped, the earlier pairing stays, and the user is told', async ({
    context,
    extensionId,
    engine,
  }) => {
    await pair(context, extensionId, engine);
    const earlier = engine.linkKeyHex;
    engine.pendingProve = 'not_saved';
    const before = engine.mark();
    const page = await pairAgainUntilProve(context, extensionId, engine);
    await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'not_saved');
    await expect(page.getByTestId('pair-result')).toContainText(
      'Galamay could not save the pairing. Start pairing in the Galamay app again. The pairing could not be written to the data folder.',
    );
    engine.pendingProve = 'normal';
    await expect.poll(() => storedPairing(context), { timeout: 30_000 }).toEqual({ version: 3, link_key: earlier });
    await engine.waitSession(before);
    expect(engine.linkKeyHex).toBe(earlier);
  });

  for (const kept of ['new', 'earlier'] as const) {
    test(`the service worker restarts between paired and welcome: the stored candidate is settled, the engine kept the ${kept} key`, async ({
      context,
      extensionId,
      engine,
    }) => {
      await pair(context, extensionId, engine);
      const earlier = engine.linkKeyHex;
      engine.pendingProve = kept === 'new' ? 'hold_after' : 'hold_before';
      const page = await pairAgainUntilProve(context, extensionId, engine);
      const during = (await storedPairing(context)) as { link_key: string; unconfirmed: string[] };
      expect(during.link_key).toBe(earlier);
      const candidate = during.unconfirmed[0];
      expect(candidate).toMatch(/^[0-9a-f]{64}$/);
      expect(engine.linkKeyHex).toBe(kept === 'new' ? candidate : earlier);

      const before = engine.mark();
      await stopServiceWorker(context, extensionId);
      await expect(page.getByTestId('pair-result')).toHaveAttribute('data-reason', 'interrupted');
      engine.pendingProve = 'normal';
      // A new worker starts with the panel and reads both keys from storage.
      const panel = await context.newPage();
      await panel.goto(pageUrl(extensionId, 'sidepanel'));
      await engine.waitSession(before);
      await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
      const settled = kept === 'new' ? candidate : earlier;
      await expect.poll(() => storedPairing(context), { timeout: 30_000 }).toEqual({ version: 3, link_key: settled });
      expect(engine.linkKeyHex).toBe(settled);
      expect(engine.codeEnds).toEqual(['paired', kept === 'new' ? 'paired' : 'unfinished']);
    });
  }
});

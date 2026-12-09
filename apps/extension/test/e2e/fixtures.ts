/**
 * Playwright fixtures: a fresh Chromium profile with the development build
 * loaded, a fake engine on the default port, and helpers for the mock chat
 * and the side panel.
 *
 * The side panel is opened as a normal tab at its own URL
 * (chrome-extension://<id>/sidepanel/index.html?tab=<tabId>). That is the
 * same page the browser shows in the side panel, bound to one chat tab with
 * the `tab` parameter, which the extension also uses for its per-tab panels.
 * Headless Chromium has no side panel UI to click.
 */
import { test as base, chromium, expect, type BrowserContext, type Page, type Worker } from '@playwright/test';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { FakeEngine } from './fake-engine.ts';
import { MOCK_CHAT_ORIGIN } from '../../src/providers/mock.ts';
import { tempDir } from '../run-root.ts';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const EXTENSION_DIR = path.join(ROOT, 'dist', 'development');
export const MOCK_URL = `${MOCK_CHAT_ORIGIN}/`;

export const INSTRUCTIONS = [
  '[galamay instructions]',
  'You can use tools on the user computer. Send one ```galamay block per reply.',
  'Tools: fs.list(path: path)',
  '[/galamay instructions]',
].join('\n');

interface Fixtures {
  engine: FakeEngine;
  context: BrowserContext;
  extensionId: string;
  serviceWorker: Worker;
}

export const test = base.extend<Fixtures>({
  // After the extension's id is known: the engine takes connections from that extension only.
  engine: async ({ extensionId }, use) => {
    FakeEngine.extensionOrigin = `chrome-extension://${extensionId}`;
    const engine = new FakeEngine(47615);
    await engine.start();
    await use(engine);
    await engine.stop();
  },
  // eslint-disable-next-line no-empty-pattern
  context: async ({}, use) => {
    // The browser profile lives under a folder without the user's name (see run-root.ts).
    const { dir, cleanup } = tempDir('profile');
    const context = await chromium.launchPersistentContext(dir, {
      channel: 'chromium',
      headless: true,
      args: [`--disable-extensions-except=${EXTENSION_DIR}`, `--load-extension=${EXTENSION_DIR}`],
    });
    await use(context);
    await context.close();
    try {
      cleanup();
    } catch {
      // The browser may still hold a file after the retries; a leftover profile does not fail the test.
    }
  },
  serviceWorker: async ({ context }, use) => {
    let [sw] = context.serviceWorkers();
    sw ??= await context.waitForEvent('serviceworker');
    await use(sw);
  },
  extensionId: async ({ serviceWorker }, use) => {
    const id = new URL(serviceWorker.url()).host;
    // Engines a test starts itself (on other ports) refuse other browsers' extensions as well.
    FakeEngine.extensionOrigin = `chrome-extension://${id}`;
    await use(id);
  },
});

export { expect };

export function pageUrl(extensionId: string, page: 'sidepanel' | 'pair', tab?: number): string {
  const base = `chrome-extension://${extensionId}/${page}/index.html`;
  return tab === undefined ? base : `${base}?tab=${tab}`;
}

/** Pairs through the pairing page, like a user would. */
export async function pair(context: BrowserContext, extensionId: string, engine: FakeEngine): Promise<void> {
  const code = engine.openPairing();
  const before = engine.mark();
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'pair'));
  await page.getByTestId('pair-code').fill(code);
  await page.getByTestId('pair-submit').click();
  await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');
  await engine.waitSession(before);
  await page.close();
}

/** Opens the mock chat in a new tab and returns it with the tab id the engine was told. */
export async function openChat(
  context: BrowserContext,
  engine: FakeEngine,
  url = MOCK_URL,
): Promise<{ page: Page; tab: number }> {
  const known = new Set(engine.all('chat_ready').map((m) => m.tab));
  const page = await context.newPage();
  await page.goto(url);
  const ready = await engine.waitFor('chat_ready', (m) => !known.has(m.tab));
  return { page, tab: ready.tab };
}

export async function openPanel(context: BrowserContext, extensionId: string, tab: number): Promise<Page> {
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'sidepanel', tab));
  await expect(page.getByTestId('sidepanel')).toBeVisible();
  return page;
}

/** Types into the mock chat as the user, with real (trusted) key events. */
export async function userSends(page: Page, text: string): Promise<void> {
  await page.locator('#composer').click();
  await page.keyboard.insertText(text);
  await page.keyboard.press('Enter');
}

export function galamayBlock(calls: unknown): string {
  return ['```galamay', JSON.stringify({ calls }), '```'].join('\n');
}

/**
 * Stops the extension's service worker the way the browser does when it is
 * idle, through the DevTools protocol. The next event starts a new one.
 */
export async function stopServiceWorker(context: BrowserContext, extensionId: string): Promise<void> {
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'pair'));
  const cdp = await context.newCDPSession(page);
  await cdp.send('ServiceWorker.enable');
  await cdp.send('ServiceWorker.stopAllWorkers');
  await cdp.detach();
  await page.close();
}

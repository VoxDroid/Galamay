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
import { test as base, chromium, expect, type BrowserContext, type Locator, type Page, type Worker } from '@playwright/test';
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

/**
 * Pairs through the pairing page, like a user would, then sets how Galamay
 * works in the side panel: "Every chat", where a new install starts, unless a
 * test asks for another position.
 */
/** Shows the field for the code: a browser that is paired already asks for another one first. */
export async function codeField(page: Page): Promise<void> {
  const another = page.getByTestId('pair-another');
  await expect(page.getByTestId('pair-code').or(another)).toBeVisible();
  if (await another.isVisible()) await another.click();
}

/** Opens every fold around and inside a step, as someone who looks closer does. */
export async function unfold(step: Locator): Promise<void> {
  await step.evaluate((e) => {
    for (const d of e.querySelectorAll('details')) d.open = true;
    for (let d = e.closest('details'); d; d = d.parentElement?.closest('details') ?? null) d.open = true;
  });
}

export async function pair(context: BrowserContext, extensionId: string, engine: FakeEngine, mode: 'every' | 'ask' | 'off' = 'every'): Promise<void> {
  const code = engine.openPairing();
  const before = engine.mark();
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'pair'));
  // The sixth digit sends the code.
  await codeField(page);
  await page.getByTestId('pair-code').fill(code);
  await expect(page.getByTestId('pair-result')).toHaveAttribute('data-ok', 'true');
  await engine.waitSession(before);
  // The page loads again in the app's language first.
  if (engine.appSettings.language !== undefined) await expect(page.locator('html')).toHaveAttribute('lang', engine.appSettings.language);
  await page.goto(pageUrl(extensionId, 'sidepanel'));
  await setMode(page, mode);
  await page.close();
}

/** Opens the settings view of an open side panel, unless it is open. Returns whether it opened it. */
export async function openSettings(panel: Page): Promise<boolean> {
  await expect(panel.getByTestId('open-settings')).toBeVisible();
  if ((await panel.getByTestId('settings').count()) > 0) return false;
  await panel.getByTestId('open-settings').click();
  await expect(panel.getByTestId('switches')).toBeVisible();
  return true;
}

/** Back from the settings view to the panel. */
export async function closeSettings(panel: Page): Promise<void> {
  await panel.getByTestId('settings-back').click();
  await expect(panel.getByTestId('settings')).toHaveCount(0);
}

/** Chooses a position of "Galamay works in", in the settings view of an open side panel. */
export async function setMode(panel: Page, mode: 'every' | 'ask' | 'off'): Promise<void> {
  const opened = await openSettings(panel);
  const radio = panel.getByTestId(`mode-${mode}`);
  await radio.check();
  await expect(radio).toBeChecked();
  await expect(panel.getByTestId('switches')).toHaveAttribute('data-mode', mode);
  if (opened) await closeSettings(panel);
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

/**
 * Reads the open request as a person does before answering: brings the end
 * of each call's list of changes on screen in turn, one frame apart, so the
 * buttons unlock 700 ms later (src/ui/lib/seen.ts). Waits until no call says
 * "Read what will change first". Call it again after a new request arrives.
 */
export async function readChanges(panel: Page): Promise<void> {
  await expect(panel.getByTestId('approval-call').first()).toBeVisible();
  await panel.evaluate(async () => {
    const frame = (): Promise<void> => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    for (const end of Array.from(document.querySelectorAll('[data-testid="approval-call"] .end'))) {
      end.scrollIntoView({ block: 'center' });
      await frame();
    }
  });
  await expect(panel.getByTestId('locked-hint')).toHaveCount(0);
  await expect(panel.getByTestId('locked-hint-all')).toHaveCount(0);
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

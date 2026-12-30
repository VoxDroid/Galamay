/**
 * About and Help: reachable from the side panel and the pairing page, the
 * version from the manifest, no network request of their own, and Back.
 */
import { test, expect, pageUrl } from './fixtures.ts';

test.describe('about and help', () => {
  test('the side panel and the pairing page show About and Help without asking the network for anything', async ({ context, extensionId }) => {
    const panel = await context.newPage();
    await panel.goto(pageUrl(extensionId, 'sidepanel'));
    await expect(panel.getByTestId('sidepanel')).toBeVisible();
    const asked: string[] = [];
    panel.on('request', (r) => {
      if (!r.url().startsWith('chrome-extension://')) asked.push(r.url());
    });

    await panel.getByTestId('open-settings').click();
    await panel.getByTestId('open-about').click();
    const about = panel.getByTestId('info-about');
    await expect(about).toContainText('About Galamay');
    const version = await panel.evaluate(() => chrome.runtime.getManifest().version);
    await expect(panel.getByTestId('about-version')).toHaveText(version);
    await expect(about).toContainText('VoxDroid');
    await expect(panel.getByTestId('about-repo')).toHaveAttribute('href', 'https://github.com/VoxDroid/Galamay');
    await expect(about).toContainText('MIT or Apache-2.0');
    await expect(panel.getByTestId('about-privacy')).toBeVisible();
    await panel.getByTestId('info-back').click();
    await expect(panel.getByTestId('info-about')).toHaveCount(0);

    await panel.getByTestId('open-help').click();
    const help = panel.getByTestId('info-help');
    for (const heading of ['Pairing', 'Where Galamay works', 'The chip on the chat page', 'Approval modes', 'When a chat site changed', 'History and Undo']) {
      await expect(help.getByRole('heading', { name: heading })).toBeVisible();
    }
    await expect(help).toContainText('Asks before every change and every command.');
    expect(asked).toEqual([]);

    const page = await context.newPage();
    await page.goto(pageUrl(extensionId, 'pair'));
    await page.getByTestId('open-about').click();
    await expect(page.getByTestId('about-version')).toHaveText(version);
    await page.getByTestId('info-back').click();
    await page.getByTestId('open-help').click();
    await expect(page.getByTestId('info-help')).toBeVisible();
  });
});

import { test, expect, pair, openChat, openPanel, pageUrl } from './fixtures.ts';

test('extension loads, pairs and reports the mock chat', async ({ context, extensionId, engine }) => {
  const page = await context.newPage();
  await page.goto(pageUrl(extensionId, 'sidepanel'));
  await expect(page.getByTestId('link-status')).toHaveAttribute('data-kind', 'not_paired');
  await pair(context, extensionId, engine);
  const { tab } = await openChat(context, engine);
  const panel = await openPanel(context, extensionId, tab);
  await expect(panel.getByTestId('link-status')).toHaveAttribute('data-kind', 'connected');
  await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'ready');
});

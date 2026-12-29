/** Saved prompts: called by `/name` in the user's message, or put into the message box from the side panel. */
import { expect, openChat, openPanel, openSettings, pair, test, userSends, INSTRUCTIONS } from './fixtures.ts';

const PROMPTS = [
  { name: 'review', text: 'Review the changes that are not committed yet.\nChange nothing.\n\n{input}' },
  { name: 'tests', text: 'Run the tests.' },
];

test('a prompt takes the place of its name, with the instructions in front', async ({ context, extensionId, engine }) => {
  engine.prompts = PROMPTS;
  engine.autoInstructions = INSTRUCTIONS;
  await pair(context, extensionId, engine);
  const { page } = await openChat(context, engine);
  await page.waitForTimeout(300);
  await userSends(page, '/review only the tests');
  const said = await engine.waitFor('user_message');
  expect(said.text).toBe('Review the changes that are not committed yet.\nChange nothing.\n\nonly the tests');
  await expect(page.locator('#messages')).toContainText('[galamay instructions]');

  // The second message has no block in front; a command that is no prompt of the user's goes out as it is.
  await expect(page.locator('#stop')).toBeHidden({ timeout: 15_000 });
  let before = engine.mark();
  await userSends(page, '/tests');
  expect((await engine.waitFor('user_message', () => true, 10_000, before)).text).toBe('Run the tests.');
  await expect(page.locator('#stop')).toBeHidden({ timeout: 15_000 });
  before = engine.mark();
  await userSends(page, '/unknown thing');
  expect((await engine.waitFor('user_message', () => true, 10_000, before)).text).toBe('/unknown thing');
});

test('a name the page wrote into the message box itself is not taken for the user calling a prompt', async ({ context, extensionId, engine }) => {
  engine.prompts = PROMPTS;
  await pair(context, extensionId, engine);
  const { page } = await openChat(context, engine);
  await page.waitForTimeout(300);
  await page.evaluate(() => {
    const box = document.querySelector<HTMLTextAreaElement>('#composer');
    if (!box) throw new Error('no message box');
    box.value = '/review';
    box.dispatchEvent(new InputEvent('input', { bubbles: true }));
  });
  await page.locator('#send').click();
  const said = await engine.waitFor('user_message');
  expect(said.text).toBe('/review');
});

test('the side panel puts a prompt into the message box around what is typed there, and sends nothing', async ({ context, extensionId, engine }) => {
  engine.prompts = PROMPTS;
  await pair(context, extensionId, engine);
  const { page, tab } = await openChat(context, engine);
  await page.locator('#composer').fill('src/a.ts');
  const before = engine.mark();
  const panel = await openPanel(context, extensionId, tab);
  await panel.setViewportSize({ width: 320, height: 900 });
  await openSettings(panel);
  await panel.getByTestId('prompts').locator('summary').click();
  const rows = panel.getByTestId('prompt');
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText('Review the changes that are not committed yet.');
  // Nothing sticks out of a narrow panel.
  expect(await panel.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  if (process.env['PROMPTS_PICTURE']) await panel.screenshot({ path: process.env['PROMPTS_PICTURE'] });
  await rows.first().getByTestId('prompt-insert').click();
  await expect(page.locator('#composer')).toHaveValue('Review the changes that are not committed yet.\nChange nothing.\n\nsrc/a.ts');
  await page.waitForTimeout(500);
  expect(engine.received.slice(before).filter((m) => m.type === 'user_message')).toHaveLength(0);
});

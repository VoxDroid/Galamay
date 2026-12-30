/**
 * OpenRouter's chat in the browser, with the development build, answered
 * only from the fixture pages (test/fixtures/providers/openrouter) served at
 * the site's real address. The page scripts the site would run are replaced
 * by a few listeners that do what the recording shows the site does.
 */
import { test, expect, pair, openPanel } from './fixtures.ts';
import { CALL, fixture, open, serve } from './sites.ts';

const ORIGIN = 'https://openrouter.ai';
const ROOM = 'orc-1765000000-AbCdEfGhIjKlMnOpQrSt';

test.describe('OpenRouter', () => {
  test('runs on /chat: ready in a new room, named off the chat page', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/chat': fixture('openrouter', 'idle'), '/models': fixture('openrouter', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/chat`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-site', 'openrouter');
    await page.goto(`${ORIGIN}/models`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter, the room in the address, and a reply that ends after its cost line', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/chat': fixture('openrouter', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/chat`);
    await page.evaluate((room) => {
      const box = document.querySelector<HTMLTextAreaElement>('textarea[data-testid="composer-input"]');
      const button = document.querySelector<HTMLButtonElement>('button[data-testid="send-button"]');
      const pane = document.querySelector('[data-testid="playground-chat-pane"]');
      if (!box || !button || !pane) throw new Error('fixture without composer');
      box.addEventListener('input', () => {
        button.disabled = box.value.trim() === '';
      });
      box.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = box.value.trim();
        if (text === '') return;
        const outer = document.createElement('div');
        outer.setAttribute('data-testid', 'playground-message-list');
        const content = document.createElement('div');
        content.setAttribute('data-testid', 'message-list-content');
        outer.append(content);
        pane.prepend(outer);
        const turn = document.createElement('div');
        turn.setAttribute('data-testid', 'user-message');
        const bubble = document.createElement('div');
        bubble.setAttribute('data-message-bubble', 'user');
        const region = document.createElement('div');
        region.setAttribute('data-message-collapse-region', 'true');
        region.append(Object.assign(document.createElement('p'), { textContent: text }));
        bubble.append(region);
        turn.append(bubble);
        content.append(turn);
        box.value = '';
        button.setAttribute('aria-label', 'Stop');
        button.disabled = false;
        setTimeout(() => window.history.pushState(null, '', `/chat?room=${room}`), 740);
      });
    }, ROOM);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');

    await page.locator('textarea[data-testid="composer-input"]').fill('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    await page.evaluate((html) => {
      const content = document.querySelector('[data-testid="message-list-content"]');
      const button = document.querySelector<HTMLButtonElement>('button[data-testid="send-button"]');
      if (!content || !button) throw new Error('page not ready');
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const source = doc.querySelector('[data-testid="assistant-message"]');
      if (!source) throw new Error('fixture without reply');
      const reply = document.importNode(source, true);
      const cost = reply.querySelector('[data-testid="generation-cost-line"]');
      cost?.remove();
      const code = reply.querySelector('pre > code');
      const full = code?.textContent ?? '';
      if (code) code.textContent = full.slice(0, 30);
      setTimeout(() => content.append(reply), 500);
      setTimeout(() => {
        button.setAttribute('aria-label', 'Send message');
        button.disabled = true;
        if (cost) reply.append(cost);
      }, 1500);
      // The page types out the end after the cost line came.
      setTimeout(() => {
        if (code) code.textContent = full;
      }, 1800);
    }, fixture('openrouter', 'finished-galamay'));
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
    expect(new Set(engine.all('chat_ready').filter((m) => m.tab === tab).map((m) => m.chat)).size).toBe(1);
  });
});

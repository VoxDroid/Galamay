/**
 * DeepSeek in the browser, with the development build, answered only from
 * the fixture pages (test/fixtures/providers/deepseek) served at the site's
 * real address. The page scripts the site would run are replaced by a few
 * listeners that do what the recording shows the site does.
 */
import { test, expect, pair, openPanel } from './fixtures.ts';
import { CALL, UUID, fixture, open, serve } from './sites.ts';

const ORIGIN = 'https://chat.deepseek.com';

test.describe('DeepSeek', () => {
  test('runs on the real origin: ready on a new chat, the web search note while Search is on, named off the chat pages', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('deepseek', 'idle'), '/a/settings': fixture('deepseek', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-site', 'deepseek');
    await expect(panel.getByTestId('page-note-web_search')).toContainText("DeepSeek's web search is on");
    // Switched off on the page by the user: the note goes. Galamay never clicks it.
    await page.locator('div.ds-toggle-button--selected').evaluate((el) => {
      el.setAttribute('aria-pressed', 'false');
      el.classList.remove('ds-toggle-button--selected');
    });
    await expect(panel.getByTestId('page-note-web_search')).toHaveCount(0);
    await page.goto(`${ORIGIN}/a/settings`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter and a reply that ends with its action bar', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('deepseek', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    await page.evaluate((id) => {
      const nodes = (html: string): Node[] => Array.from(new DOMParser().parseFromString(html, 'text/html').body.childNodes).map((n) => document.importNode(n, true));
      const box = document.querySelector<HTMLTextAreaElement>('textarea[name="search"]');
      const round = document.querySelector<HTMLElement>('div[role="button"].ds-button--circle');
      if (!box || !round) throw new Error('fixture without composer');
      box.addEventListener('input', () => round.classList.toggle('ds-button--disabled', box.value.trim() === ''));
      box.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = box.value;
        if (text.trim() === '') return;
        // The address changes straight to the chat's own; the list appears with the first message.
        window.history.pushState(null, '', `/a/chat/s/${id}`);
        const outer = document.createElement('div');
        outer.className = 'ds-virtual-list ds-virtual-list--printable';
        outer.replaceChildren(...nodes('<div class="ds-virtual-list-items"><div class="ds-virtual-list-visible-items"><div data-virtual-list-item-key="-2"><div class="ds-message"><div><div class="ds-collapsible-text"><div><span></span></div></div></div></div></div></div></div>'));
        const span = outer.querySelector('span');
        if (span) span.textContent = text;
        document.body.prepend(outer);
        box.value = '';
        round.classList.add('ds-button--disabled');
        round.replaceChildren(...nodes('<div class="ds-loading"><svg viewBox="0 0 36 36"></svg></div>'));
      });
    }, UUID);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');

    await page.locator('textarea[name="search"]').click();
    await page.keyboard.insertText('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    await page.evaluate((html) => {
      const nodes = (html: string): Node[] => Array.from(new DOMParser().parseFromString(html, 'text/html').body.childNodes).map((n) => document.importNode(n, true));
      const list = document.querySelector('.ds-virtual-list-visible-items');
      const round = document.querySelector<HTMLElement>('div[role="button"].ds-button--circle');
      if (!list || !round) throw new Error('page not ready');
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const source = doc.querySelector('[data-virtual-list-item-key="2"]');
      if (!source) throw new Error('fixture without reply');
      const reply = document.importNode(source, true);
      const bar = reply.querySelector('.ds-flex:has([aria-label="Read aloud"])');
      bar?.remove();
      reply.setAttribute('data-virtual-list-item-key', '-3');
      // Writing: the control is enabled with the composer empty.
      setTimeout(() => {
        round.classList.remove('ds-button--disabled');
        round.replaceChildren(...nodes('<svg width="16" height="16" viewBox="0 0 16 16"></svg>'));
        list.append(reply);
      }, 300);
      // Done: the key turns positive, the action bar comes, the control goes back to disabled Send.
      setTimeout(() => {
        reply.setAttribute('data-virtual-list-item-key', '2');
        if (bar) reply.append(bar);
        round.classList.add('ds-button--disabled');
      }, 900);
    }, fixture('deepseek', 'finished-galamay'));
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
  });
});

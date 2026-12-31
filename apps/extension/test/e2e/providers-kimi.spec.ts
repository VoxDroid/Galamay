/**
 * Kimi in the browser, with the development build, answered only from the
 * fixture pages (test/fixtures/providers/kimi) served at the site's real
 * address. The page scripts the site would run are replaced by a few
 * listeners that do what the recording shows the site does.
 */
import { test, expect, pair, openPanel } from './fixtures.ts';
import { CALL, fixture, open, serve } from './sites.ts';

const ORIGIN = 'https://www.kimi.ai';
const ID = '1a2b3c4d-0000-81b9-8000-0123456789ab';

test.describe('Kimi', () => {
  test('runs on www.kimi.ai: ready on a new chat, named off the chat pages', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('kimi', 'idle'), '/settings': fixture('kimi', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-site', 'kimi');
    await page.goto(`${ORIGIN}/settings`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter, a pending id then the real one, and a reply that ends after "stop"', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('kimi', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    await page.evaluate((id) => {
      const editor = document.querySelector<HTMLElement>('.chat-input-editor[data-lexical-editor="true"]');
      const control = document.querySelector<HTMLElement>('.send-button-container');
      if (!editor || !control) throw new Error('fixture without composer');
      editor.addEventListener('input', () => {
        control.className = editor.innerText.trim() === '' ? 'send-button-container disabled' : 'send-button-container';
      });
      editor.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = editor.innerText.trim();
        if (text === '') return;
        // A pending id first, the real one about 2 s later.
        window.history.pushState(null, '', '/chat/pa1b2c3d-0000-4000-8000-0123456789ab');
        setTimeout(() => window.history.pushState(null, '', `/chat/${id}?chat_enter_method=home`), 2000);
        const main = Object.assign(document.createElement('div'), { className: 'chat-detail-main' });
        const turn = Object.assign(document.createElement('div'), { className: 'segment segment-user' });
        turn.append(Object.assign(document.createElement('span'), { className: 'user-content__text', textContent: text }));
        main.append(turn);
        document.body.prepend(main);
        editor.replaceChildren(document.createElement('p'));
        control.className = 'send-button-container loading';
      });
    }, ID);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');

    // The saved page has no styles, so its message box lies at the top, under the chip: beside it, then.
    await page.locator('.chat-input-editor[data-lexical-editor="true"]').click({ position: { x: 20, y: 8 } });
    await page.keyboard.insertText('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    await page.evaluate((html) => {
      const main = document.querySelector('.chat-detail-main');
      const control = document.querySelector<HTMLElement>('.send-button-container');
      if (!main || !control) throw new Error('page not ready');
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const source = doc.querySelector('.segment-assistant');
      if (!source) throw new Error('fixture without reply');
      const reply = document.importNode(source, true);
      const code = reply.querySelector('pre > code');
      const full = code?.textContent ?? '';
      if (code) code.textContent = full.slice(0, 30);
      setTimeout(() => {
        control.className = 'send-button-container stop';
        main.append(reply);
      }, 500);
      setTimeout(() => {
        if (code) code.textContent = full;
      }, 1500);
      setTimeout(() => {
        control.className = 'send-button-container disabled';
      }, 2500);
    }, fixture('kimi', 'finished-galamay'));
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
    // One conversation: neither the pending id nor the real one started a second one.
    expect(new Set(engine.all('chat_ready').filter((m) => m.tab === tab).map((m) => m.chat)).size).toBe(1);
  });
});

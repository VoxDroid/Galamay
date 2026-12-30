/**
 * Mistral Le Chat in the browser, with the development build, answered only
 * from the fixture pages (test/fixtures/providers/mistral) served at the
 * site's real address. The page scripts the site would run are replaced by
 * a few listeners that do what the recording shows the site does.
 */
import { test, expect, pair, openPanel } from './fixtures.ts';
import { CALL, UUID, fixture, open, serve } from './sites.ts';

const ORIGIN = 'https://chat.mistral.ai';

test.describe('Mistral Le Chat', () => {
  test('runs on the real origin: ready on a new chat with the Knowledge banner, named off the chat pages', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/work': fixture('mistral', 'idle'), '/knowledge': fixture('mistral', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/work`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-site', 'mistral');
    await page.goto(`${ORIGIN}/knowledge`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter and a reply that ends a quiet second after Stop goes', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/work': fixture('mistral', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/work`);
    await page.evaluate((id) => {
      const editor = document.querySelector<HTMLElement>('[data-composer-editor] .ProseMirror[contenteditable="true"]');
      const send = document.querySelectorAll<HTMLButtonElement>('form button[type="submit"]')[1];
      if (!editor || !send) throw new Error('fixture without composer');
      editor.addEventListener('input', () => {
        send.disabled = editor.innerText.trim() === '';
      });
      editor.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = editor.innerText.trim();
        if (text === '') return;
        const main = document.querySelector('main');
        const turn = document.createElement('div');
        turn.setAttribute('data-message-author-role', 'user');
        turn.setAttribute('data-message-id', '00000000-0000-4000-8000-000000000101');
        const body = document.createElement('div');
        body.className = 'ProseMirror';
        body.setAttribute('contenteditable', 'false');
        for (const line of text.split('\n')) body.append(Object.assign(document.createElement('p'), { textContent: line }));
        turn.append(body);
        main?.append(turn);
        editor.replaceChildren(document.createElement('p'));
        // The chat's address comes about 0.7 s after the send.
        setTimeout(() => window.history.pushState(null, '', `/work/${id}`), 700);
      });
    }, UUID);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');

    await page.locator('[data-composer-editor] .ProseMirror[contenteditable="true"]').click();
    await page.keyboard.insertText('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    await page.evaluate((html) => {
      const main = document.querySelector('main');
      const form = document.querySelector('form');
      if (!main || !form) throw new Error('page not ready');
      const stop = document.createElement('button');
      stop.type = 'button';
      stop.setAttribute('aria-label', 'Stop generation');
      form.append(stop);
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const source = doc.querySelector('[data-message-author-role="assistant"]');
      if (!source) throw new Error('fixture without reply');
      const reply = document.importNode(source, true);
      reply.setAttribute('data-message-id', 'assistant-00000000-0000-4000-8000-000000000102');
      const code = reply.querySelector('pre > code');
      const full = code?.textContent ?? '';
      if (code) code.textContent = full.slice(0, 30);
      main.append(reply);
      setTimeout(() => reply.setAttribute('data-message-id', '00000000-0000-4000-8000-000000000102'), 300);
      // The last words land as Stop goes.
      setTimeout(() => {
        if (code) code.textContent = full;
        stop.remove();
      }, 900);
    }, fixture('mistral', 'finished-galamay'));
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
  });
});

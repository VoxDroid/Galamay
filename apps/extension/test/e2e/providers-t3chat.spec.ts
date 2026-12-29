/**
 * T3 Chat in the browser, with the development build, answered only from the
 * fixture pages (test/fixtures/providers/t3chat) served at the site's real
 * address. The page scripts the site would run are replaced by a few
 * listeners that do what the recording shows the site does.
 */
import { test, expect, pair, openPanel } from './fixtures.ts';
import { CALL, UUID, fixture, open, serve } from './sites.ts';

const ORIGIN = 'https://t3.chat';

test.describe('T3 Chat', () => {
  test('runs on t3.chat: ready on a new chat with its welcome block, named off the chat pages', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('t3chat', 'idle'), '/settings/customization': fixture('t3chat', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-site', 't3chat');
    await page.goto(`${ORIGIN}/settings/customization`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter, the id in the address at once, and a reply row that comes with its first words', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/': fixture('t3chat', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/`);
    await page.evaluate((id) => {
      const box = document.querySelector<HTMLTextAreaElement>('textarea#chat-input');
      const slot = document.querySelector('#chat-input-form [aria-label="Message actions"] > div');
      const log = document.querySelector('#chat-scroll-container > div[role="log"]');
      if (!box || !slot || !log) throw new Error('fixture without composer');
      const submitButton = (label: string): void => {
        const b = Object.assign(document.createElement('button'), { type: 'submit' });
        b.setAttribute('aria-label', label);
        b.disabled = label !== 'Send message';
        slot.replaceChildren(b);
      };
      box.addEventListener('input', () => {
        submitButton(box.value.trim() === '' ? 'Message requires text' : 'Send message');
      });
      box.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = box.value.trim();
        if (text === '') return;
        // The welcome block goes; the row of the message comes.
        log.replaceChildren(Object.assign(document.createElement('h1'), { className: 'sr-only', textContent: 'Chat messages' }));
        const row = document.createElement('div');
        row.setAttribute('data-message-id', 'bbbbbbbb-0000-4000-8000-000000000001');
        const article = document.createElement('div');
        article.setAttribute('role', 'article');
        article.setAttribute('aria-label', 'Your message');
        const form = document.createElement('form');
        const prose = Object.assign(document.createElement('div'), { className: 'prose' });
        prose.append(Object.assign(document.createElement('p'), { textContent: text }));
        form.append(prose);
        article.append(form);
        row.append(article);
        log.append(row);
        box.value = '';
        const cancel = Object.assign(document.createElement('button'), { type: 'button' });
        cancel.setAttribute('aria-label', 'Cancel message');
        slot.replaceChildren(cancel);
        setTimeout(() => window.history.pushState(null, '', `/chat/${id}`), 40);
        (window as unknown as { showMessageActions: (label: string) => void }).showMessageActions = submitButton;
      });
    }, UUID);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('sidepanel')).toHaveAttribute('data-chat', 'ready');

    await page.locator('textarea#chat-input').fill('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    await page.evaluate((html) => {
      const log = document.querySelector('#chat-scroll-container > div[role="log"]');
      if (!log) throw new Error('page not ready');
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const rows = doc.querySelectorAll('[data-message-id]');
      const source = rows[rows.length - 1];
      if (!source) throw new Error('fixture without reply');
      const reply = document.importNode(source, true);
      const code = reply.querySelector('pre.shiki > code');
      const full = code?.textContent ?? '';
      if (code) code.textContent = full.slice(0, 30);
      // The reply row comes only with its first words.
      setTimeout(() => log.append(reply), 1500);
      setTimeout(() => {
        if (code) code.textContent = full;
      }, 2000);
      setTimeout(() => {
        (window as unknown as { showMessageActions: (label: string) => void }).showMessageActions('Message requires text');
      }, 2500);
    }, fixture('t3chat', 'finished-galamay'));
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
    expect(new Set(engine.all('chat_ready').filter((m) => m.tab === tab).map((m) => m.chat)).size).toBe(1);
  });
});

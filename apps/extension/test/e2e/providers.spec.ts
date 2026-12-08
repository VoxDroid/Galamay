/**
 * Google AI Studio and Gemini in the browser, with the development build.
 * The fixture pages (test/fixtures/providers/) are served at each site's
 * real address by request routing, so the manifest's match patterns, the
 * origin checks and the content script run as on the site. Nothing reaches
 * the real sites: every request to their origins is answered here. The page
 * scripts the sites would run are replaced by a few listeners that do what
 * the recording shows the sites do.
 */
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import type { BrowserContext, Page } from '@playwright/test';
import { test, expect, pair, openPanel } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

const FIXTURES = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'fixtures', 'providers');
const CALL = '{"calls":[{"id":"c1","tool":"fs.list","args":{"path":"C:/Users/me/Downloads"}}]}';

function fixture(site: string, state: string): string {
  return readFileSync(path.join(FIXTURES, site, `2026-12-09-${state}.html`), 'utf8');
}

/** Answers every request to `origin` with the fixture page for its path, or an empty 404. */
async function serve(context: BrowserContext, origin: string, pages: Record<string, string>): Promise<void> {
  await context.route(`${origin}/**`, async (route) => {
    const html = pages[new URL(route.request().url()).pathname];
    await route.fulfill(
      html === undefined ? { status: 404, body: '' } : { status: 200, contentType: 'text/html; charset=utf-8', body: html },
    );
  });
}

async function open(context: BrowserContext, engine: FakeEngine, url: string): Promise<{ page: Page; tab: number }> {
  const known = new Set(engine.all('chat_ready').map((m) => m.tab));
  const page = await context.newPage();
  await page.goto(url);
  const ready = await engine.waitFor('chat_ready', (m) => !known.has(m.tab));
  return { page, tab: ready.tab };
}

test.describe('Google AI Studio', () => {
  const ORIGIN = 'https://aistudio.google.com';

  test('runs on the real origin: ready on a chat page, named off it', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, {
      '/u/5/prompts/new_chat': fixture('aistudio', 'idle'),
      '/u/5/library': fixture('aistudio', 'idle'),
    });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/u/5/prompts/new_chat`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'ready');
    await expect(panel.getByTestId('chat-state')).toContainText('Google AI Studio');
    await page.goto(`${ORIGIN}/u/5/library`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message sent with Ctrl+Enter and a reply with a galamay block, read exactly', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/u/5/prompts/new_chat': fixture('aistudio', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/u/5/prompts/new_chat`);
    // The site: Run follows the prompt box; Ctrl+Enter or Run adds the user turn. Plain Enter is a new line.
    await page.evaluate(() => {
      const box = document.querySelector<HTMLTextAreaElement>('ms-prompt-box textarea');
      const run = document.querySelector<HTMLButtonElement>('ms-run-button button');
      if (!box || !run) throw new Error('fixture without prompt box');
      const session = document.createElement('div');
      session.className = 'chat-session-content';
      document.querySelector('ms-prompt-renderer')?.prepend(session);
      const send = (): void => {
        if (box.value.trim() === '') return;
        const turn = document.createElement('ms-chat-turn');
        turn.id = 'turn-00000000-0000-4000-8000-000000000101';
        const c = document.createElement('div');
        c.className = 'chat-turn-container render user';
        const content = document.createElement('div');
        content.className = 'turn-content';
        const chunk = document.createElement('ms-prompt-chunk');
        chunk.textContent = box.value;
        content.append(chunk);
        c.append(content);
        turn.append(c);
        session.append(turn);
        box.value = '';
        run.setAttribute('aria-disabled', 'true');
      };
      box.addEventListener('input', () => run.setAttribute('aria-disabled', box.value.trim() === '' ? 'true' : 'false'));
      box.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' && e.ctrlKey) {
          e.preventDefault();
          send();
        }
      });
      run.addEventListener('click', send);
    });
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'ready');

    await page.locator('ms-prompt-box textarea').click();
    await page.keyboard.insertText('List my downloads');
    await page.keyboard.press('Enter');
    await expect(page.locator('ms-prompt-box textarea')).toHaveValue('List my downloads\n');
    expect(engine.all('user_message')).toHaveLength(0);
    await page.keyboard.press('Backspace');
    await page.keyboard.press('Control+Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    // The model writes; Run reads Stop. Then the server finishes before the text is written out.
    const finished = fixture('aistudio', 'finished-galamay');
    await page.evaluate((html) => {
      const run = document.querySelector('ms-run-button button');
      const session = document.querySelector('.chat-session-content');
      if (!run || !session) throw new Error('page not ready');
      run.textContent = 'progress_activity Stop';
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const model = doc.querySelectorAll('ms-chat-turn')[2];
      if (!model) throw new Error('fixture without model turn');
      const turn = document.importNode(model, true);
      turn.querySelector('.chat-turn-container')?.classList.remove('has-response-feedback');
      const body = turn.querySelector('.mat-expansion-panel-body code');
      const full = body?.textContent ?? '';
      if (body) body.textContent = full.slice(0, 20);
      session.append(turn);
      setTimeout(() => {
        run.textContent = ' Run  Ctrl  keyboard_return ';
        turn.querySelector('.chat-turn-container')?.classList.add('has-response-feedback');
      }, 500);
      setTimeout(() => {
        if (body) body.textContent = full;
      }, 2000);
    }, finished);
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    expect(done.text).toBe(`\`\`\`galamay\n${CALL}\n\`\`\``);
  });

  test('the Drive dialog is reported as needing the user', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/prompts/new_chat': fixture('aistudio', 'drive-dialog') });
    await pair(context, extensionId, engine);
    const { tab } = await open(context, engine, `${ORIGIN}/prompts/new_chat`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'needs_user');
  });
});

test.describe('Gemini', () => {
  const ORIGIN = 'https://gemini.google.com';
  const ID = '0123456789abcdef';

  test('runs on the real origin: ready on a chat page, named off it and without its composer', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, {
      '/u/5/app': fixture('gemini', 'idle'),
      '/u/5/mystuff': fixture('gemini', 'idle'),
    });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/u/5/app`);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'ready');
    await expect(panel.getByTestId('chat-state')).toContainText('Gemini');
    await page.evaluate(() => document.querySelector('rich-textarea')?.remove());
    await expect(panel.getByTestId('page-problem')).toContainText('cannot find the message box');
    await page.goto(`${ORIGIN}/u/5/mystuff`);
    await expect(panel.getByTestId('page-problem')).toHaveText('Not a chat page of this site. Open a chat to use Galamay here.');
  });

  test('a user message with Enter, the chat id that comes later, and a reply read exactly', async ({ context, extensionId, engine }) => {
    await serve(context, ORIGIN, { '/u/5/app': fixture('gemini', 'idle') });
    await pair(context, extensionId, engine);
    const { page, tab } = await open(context, engine, `${ORIGIN}/u/5/app`);
    // The site: Enter sends the lines of the editor as a user query, then the chat gets its id.
    await page.evaluate((id) => {
      const editor = document.querySelector<HTMLElement>('rich-textarea .ql-editor');
      const content = document.querySelector('chat-window-content');
      if (!editor || !content) throw new Error('fixture without editor');
      const list = document.createElement('infinite-scroller');
      list.className = 'chat-history';
      content.append(list);
      editor.addEventListener('keydown', (e) => {
        if (e.key !== 'Enter' || e.shiftKey) return;
        e.preventDefault();
        const text = editor.innerText.trim();
        if (text === '') return;
        const exchange = document.createElement('div');
        exchange.className = 'conversation-container';
        exchange.id = id;
        const q = document.createElement('user-query');
        const qt = document.createElement('div');
        qt.className = 'query-text';
        const h5 = document.createElement('h5');
        h5.className = 'cdk-visually-hidden screen-reader-user-query-label';
        h5.textContent = `You said ${text}`;
        qt.append(h5);
        for (const line of text.split('\n')) {
          const p = document.createElement('p');
          p.className = 'query-text-line';
          p.textContent = line;
          qt.append(p);
        }
        q.append(qt);
        exchange.append(q);
        list.append(exchange);
        editor.replaceChildren(document.createElement('p'));
        setTimeout(() => window.history.pushState(null, '', `/u/5/app/${id}`), 300);
      });
    }, ID);
    const panel = await openPanel(context, extensionId, tab);
    await expect(panel.getByTestId('chat-state')).toHaveAttribute('data-state', 'ready');

    await page.locator('rich-textarea .ql-editor').click();
    await page.keyboard.insertText('List my downloads');
    await page.keyboard.press('Enter');
    const um = await engine.waitFor('user_message');
    expect(um).toMatchObject({ tab, text: 'List my downloads' });

    const finished = fixture('gemini', 'finished-galamay');
    await page.evaluate((html) => {
      const exchange = document.querySelector('.conversation-container');
      const slot = document.querySelector('input-container');
      if (!exchange || !slot) throw new Error('page not ready');
      const stop = document.createElement('div');
      stop.className = 'send-button gem-button stop';
      const b = document.createElement('button');
      b.setAttribute('aria-label', 'Stop response');
      b.textContent = 'stop';
      stop.append(b);
      slot.append(stop);
      const doc = new DOMParser().parseFromString(html, 'text/html');
      const model = doc.querySelector('model-response');
      if (!model) throw new Error('fixture without model response');
      const reply = document.importNode(model, true);
      const actions = reply.querySelector('message-actions');
      actions?.remove();
      exchange.append(reply);
      setTimeout(() => stop.remove(), 400);
      setTimeout(() => {
        if (actions) reply.querySelector('response-container')?.append(actions);
      }, 700);
    }, finished);
    const done = await engine.waitFor('assistant_done');
    expect(done).toMatchObject({ tab, turn: 1, complete: true });
    // The site keeps no tag for an unknown language: the fence is untagged, the code exact.
    expect(done.text).toBe(`\`\`\`\n${CALL}\n\`\`\``);
    expect(page.url()).toBe(`${ORIGIN}/u/5/app/${ID}`);
  });
});

/**
 * Connected servers as the extension sees them (protocol section 3,
 * "Attachments", `external`, `settings`): files fetched part by part,
 * checked and attached before the text is typed, nothing sent when any of
 * that fails, the approval of a server's tool, and a change across files.
 */
import type { Page } from '@playwright/test';
import { test, expect, pair, openChat, openPanel, openSettings, readChanges } from './fixtures.ts';
import { ATTACH_WORDS } from '../../src/background/attachments.ts';

type MockChat = {
  sent(): string[];
  sentFiles(): Array<Array<{ name: string; mime: string; bytes: number; sha256: string }>>;
  composerFiles(): unknown[];
  refuseFiles(on: boolean): void;
  attachMode(mode: 'input' | 'paste' | 'drop' | 'paste-name'): void;
};
const attachMode = (page: Page, mode: 'input' | 'paste' | 'drop' | 'paste-name'): Promise<void> =>
  page.evaluate((m) => (window as unknown as { mockChat: MockChat }).mockChat.attachMode(m), mode);
const SITE = 'Mock chat (test build only)';
const refuseFiles = (page: Page, on: boolean): Promise<void> => page.evaluate((v) => (window as unknown as { mockChat: MockChat }).mockChat.refuseFiles(v), on);
const composerFiles = (page: Page): Promise<unknown[]> => page.evaluate(() => (window as unknown as { mockChat: MockChat }).mockChat.composerFiles());
const sent = (page: Page): Promise<string[]> => page.evaluate(() => (window as unknown as { mockChat: MockChat }).mockChat.sent());
const sentFiles = (page: Page): Promise<ReturnType<MockChat['sentFiles']>> =>
  page.evaluate(() => (window as unknown as { mockChat: MockChat }).mockChat.sentFiles());
const RESULTS = '[galamay results]\n[result id=c1 tool=mcp.browser.screenshot status=ok]\nThe server returned files; they are attached.\n[/result]\n[/galamay results]';
const bytes = (n: number, seed: number): Buffer => Buffer.from(Array.from({ length: n }, (_, i) => (i * 31 + seed) % 256));

test.describe('attachments', () => {
  test('every part of every file is fetched and checked, the files are attached, then the text is sent with them', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const small = engine.holdFile('t1', 'a1', 'shot-1.png', 'image/png', bytes(1000, 7));
    const big = engine.holdFile('t1', 'a2', 'log.txt', 'text/plain', bytes(400_000, 3));
    const id = engine.send({ type: 'send_text', tab, task: 't1', seq: 1, text: RESULTS, attachments: [small, big] });
    const d = await engine.waitFor('delivery', (m) => m.re === id);
    expect(d).toMatchObject({ ok: true });
    expect(engine.all('get_attachment').map((m) => [m.attachment, m.offset])).toEqual([
      ['a1', 0],
      ['a2', 0],
      ['a2', 393_216],
    ]);
    expect(await sent(page)).toEqual([RESULTS]);
    const files = (await sentFiles(page))[0] ?? [];
    expect(files.map((f) => [f.name, f.mime, f.bytes, f.sha256])).toEqual([
      ['shot-1.png', 'image/png', 1000, small.sha256],
      ['log.txt', 'text/plain', 400_000, big.sha256],
    ]);
  });

  test('a file that does not match, one the app no longer holds, or one the site refuses: nothing is sent', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    const file = engine.holdFile('t2', 'a1', 'shot.png', 'image/png', bytes(2000, 1));

    engine.corruptPart = { offset: 0, data: bytes(2000, 2) };
    let id = engine.send({ type: 'send_text', tab, task: 't2', seq: 1, text: RESULTS, attachments: [file] });
    expect(await engine.waitFor('delivery', (m) => m.re === id)).toMatchObject({ ok: false, error: ATTACH_WORDS.mismatch });
    engine.corruptPart = null;

    id = engine.send({ type: 'send_text', tab, task: 't2', seq: 2, text: RESULTS, attachments: [{ ...file, id: 'gone' }] });
    expect(await engine.waitFor('delivery', (m) => m.re === id)).toMatchObject({ ok: false, error: ATTACH_WORDS.fetch });

    await refuseFiles(page, true);
    id = engine.send({ type: 'send_text', tab, task: 't2', seq: 3, text: RESULTS, attachments: [file] });
    expect(await engine.waitFor('delivery', (m) => m.re === id, 20_000)).toMatchObject({ ok: false, error: ATTACH_WORDS.refused(SITE, 'shot.png is too large to upload.') });

    expect(await sent(page)).toEqual([]);
    expect(await composerFiles(page)).toEqual([]);
    await expect(page.locator('#composer')).toHaveValue('');

    // Nothing was typed, so the app's one retry is typed once the site takes the file.
    await refuseFiles(page, false);
    id = engine.send({ type: 'send_text', tab, task: 't2', seq: 3, text: RESULTS, attachments: [file] });
    expect(await engine.waitFor('delivery', (m) => m.re === id)).toMatchObject({ ok: true });
    expect(await sent(page)).toEqual([RESULTS]);
  });

  // The generic chain, one page mode at a time: each way is tried once, in order, and the first taken ends it.
  for (const mode of ['input', 'paste', 'drop'] as const) {
    test(`the generic chain attaches by ${mode} when that is the way the page takes files`, async ({ context, extensionId, engine }) => {
      await pair(context, extensionId, engine);
      const { page, tab } = await openChat(context, engine);
      await attachMode(page, mode);
      const file = engine.holdFile(`g-${mode}`, 'a1', 'report.txt', 'text/plain', bytes(3000, 5));
      const id = engine.send({ type: 'send_text', tab, task: `g-${mode}`, seq: 1, text: RESULTS, attachments: [file] });
      expect(await engine.waitFor('delivery', (m) => m.re === id, 30_000)).toMatchObject({ ok: true });
      expect(await sent(page)).toEqual([RESULTS]);
      expect(((await sentFiles(page))[0] ?? []).map((f) => [f.name, f.sha256])).toEqual([['report.txt', file.sha256]]);
    });
  }

  test('a page that types the file name instead of taking the file: nothing is sent, nothing is left typed', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { page, tab } = await openChat(context, engine);
    await attachMode(page, 'paste-name');
    const file = engine.holdFile('g-name', 'a1', 'report.txt', 'text/plain', bytes(100, 9));
    const id = engine.send({ type: 'send_text', tab, task: 'g-name', seq: 1, text: RESULTS, attachments: [file] });
    expect(await engine.waitFor('delivery', (m) => m.re === id, 30_000)).toMatchObject({
      ok: false,
      error: ATTACH_WORDS.notTaken(SITE, ['the file input', 'paste', 'drop']),
    });
    expect(await sent(page)).toEqual([]);
    await expect(page.locator('#composer')).toHaveValue('');
    expect(await composerFiles(page)).toEqual([]);
  });

  test("the panel says what the app's attachment settings mean on this site", async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    await openSettings(panel);
    await expect(panel.getByTestId('files-note')).toHaveText(
      "Files a connected server returns are attached to Galamay's messages on Mock chat (test build only). They may count against the site's upload limits. Attaching files on Mock chat (test build only) has not been confirmed yet.",
    );
    engine.send({ type: 'settings', long_results_as_file: false, ai_attachments: false });
    await expect(panel.getByTestId('files-note')).toHaveCount(0);
  });
});

test.describe('connected servers', () => {
  test("a server's tool asks with the server, the tool and the arguments in full; no \"for this task\"; held to allow", async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    const args = '{\n  "repo": "me/site",\n  "title": "Broken link‮ on the home page"\n}';
    engine.send({ type: 'task_state', tab, task: 'm1', state: 'waiting_approval' });
    engine.send({
      type: 'approval',
      tab,
      task: 'm1',
      calls: [
        {
          call_id: 'c1',
          tool: 'mcp.github.create_issue',
          summary: 'Call "create_issue" on "github"',
          risk: 'external',
          reversible: false,
          reason: 'This is a tool of "github", a server you connected. It can act outside the granted folders, and Galamay cannot undo what it does, so it needs your approval every time.',
          effects: [{ op: 'call', path: 'github/create_issue' }],
          external: { server: 'github', tool: 'create_issue', arguments: args, complete: false, read_only: false, destructive: true },
        },
      ],
    });
    await expect(panel.getByTestId('external-head')).toHaveText('Use a tool from github.');
    await expect(panel.getByTestId('external-warning')).toHaveText(
      'This tool comes from a program Galamay does not control. Galamay cannot limit it to your folders or undo it.',
    );
    await expect(panel.getByTestId('external-tool')).toHaveText('create_issue');
    await expect(panel.getByTestId('external-arguments')).toContainText('"repo": "me/site"');
    await expect(panel.getByTestId('external-arguments')).toContainText('\\u{202E}');
    await expect(panel.getByTestId('external-incomplete')).toBeVisible();
    await expect(panel.getByTestId('external-hint')).toContainText("The server's words, not Galamay's: this tool can delete or overwrite things.");
    await expect(panel.getByTestId('remember-task')).toHaveCount(0);
    await expect(panel.getByTestId('locked-hint')).toBeAttached();
    await readChanges(panel);
    const allow = panel.getByTestId('allow-call');
    await expect(allow).toHaveAttribute('data-hold', 'true');
    await allow.click();
    await panel.waitForTimeout(800);
    expect(engine.all('decision')).toHaveLength(0);
    await allow.click({ delay: 800 });
    expect(await engine.waitFor('decision')).toMatchObject({ task: 'm1', allow: true, remember: 'once' });
  });

  test('a change across files shows each file under its own heading, in one list', async ({ context, extensionId, engine }) => {
    await pair(context, extensionId, engine);
    const { tab } = await openChat(context, engine);
    const panel = await openPanel(context, extensionId, tab);
    engine.send({ type: 'task_state', tab, task: 'm2', state: 'waiting_approval' });
    engine.send({
      type: 'approval',
      tab,
      task: 'm2',
      calls: [
        {
          call_id: 'c1',
          tool: 'fs.edit',
          summary: 'Edit 2 files in /home/me/site',
          risk: 'overwrite',
          reversible: true,
          reason: 'Changes two files; undo puts them back.',
          effects: [
            { op: 'overwrite', path: '/home/me/site/a.ts' },
            { op: 'overwrite', path: '/home/me/site/b.ts' },
          ],
          content: {
            kind: 'diff',
            lines: [
              { op: 'gap', text: 'File /home/me/site/a.ts' },
              { op: 'del', old: 3, text: 'const a = 1;' },
              { op: 'add', new: 3, text: 'const a = 2;' },
              { op: 'gap', text: 'File /home/me/site/b.ts' },
              { op: 'del', old: 8, text: 'const b = 1;' },
              { op: 'add', new: 8, text: 'const b = 2;' },
            ],
            added: 2,
            removed: 2,
            complete: true,
          },
        },
      ],
    });
    await expect(panel.getByTestId('content-lines')).toHaveCount(1);
    await expect(panel.getByTestId('content-file')).toHaveText(['File /home/me/site/a.ts', 'File /home/me/site/b.ts']);
    await expect(panel.getByTestId('allow-call')).toContainText('Hold to change files');
  });
});

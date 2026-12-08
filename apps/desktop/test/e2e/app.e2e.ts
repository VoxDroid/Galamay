// The real release build, driven through tauri-driver and the Edge WebDriver,
// with a WebSocket client playing the browser extension. One app run covers
// the whole path from first start to undo, then the break-it cases that need
// a paired, connected app.

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  Extension,
  WAIT,
  answer,
  armed,
  byTestId,
  clickTestId,
  closeWindowLikeUser,
  listening,
  enginePort,
  fwd,
  groupFor,
  rowFor,
  launch,
  shots,
  sleep,
  tab,
  tempDirs,
  textOf,
  until,
  untilText,
  type App,
  type Browser,
} from './harness.ts';

// Bytes that a careless rewrite would change: a byte order mark, Windows
// line ends, accents, CJK, a tab and no final newline.
const ORIGINAL = Buffer.concat([
  Buffer.from([0xef, 0xbb, 0xbf]),
  Buffer.from('First line\r\nCaf\u{00E9} \u{6587}\u{4EF6}\tend\r\nlast', 'utf8'),
]);

describe('Galamay, from first start to undo', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  let ext: Extension;
  let token = '';
  let port = 0;
  const at = (rel: string): string => `${fwd(dirs.root)}/${rel}`;

  /** A chat in a browser tab: ready, then the user's request. */
  async function chat(tabId: number, goal: string): Promise<void> {
    await ext.chatReady(tabId);
    ext.user(tabId, goal);
  }

  async function reconnect(): Promise<void> {
    ext = await Extension.connect(port);
    await ext.hello(token);
  }

  beforeAll(async () => {
    app = await launch(dirs.data);
    b = app.browser;
  });

  afterAll(async () => {
    await ext.close().catch(() => undefined);
    await app.close();
    dirs.cleanup();
  });

  it('starts for the first time unpaired, with nothing granted', async () => {
    await untilText(b, 'status-headline', 'Pair your browser to begin.');
    expect(await textOf(b, 'connection')).toContain('Not connected');
    port = await enginePort(b);
    expect(port).toBeGreaterThanOrEqual(47615);
    expect(port).toBeLessThanOrEqual(47624);
    expect(existsSync(dirs.data)).toBe(true);
    await shots(b, '01-status-first-run');
    await tab(b, 'folders');
    await byTestId(b, 'no-folders');
    await shots(b, '02-folders-empty');
    await tab(b, 'approvals');
    await byTestId(b, 'no-approvals');
    await shots(b, '03-approvals-empty');
    await tab(b, 'history');
    await byTestId(b, 'no-history');
    await shots(b, '04-history-empty');
  });

  it('pairs with the extension using the code on screen', async () => {
    await tab(b, 'pairing');
    await shots(b, '05-pairing-start');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    expect(code).toMatch(/^\d{6}$/);
    expect(await textOf(b, 'pairing-left')).toMatch(/[12]:\d\d/);
    await shots(b, '06-pairing-code');

    const pairing = await Extension.connect(port);
    token = await pairing.pair(code);
    await pairing.close();
    await reconnect();

    await byTestId(b, 'paired');
    await until('connected', async () => (await textOf(b, 'connection')).includes('Connected'));
    await shots(b, '07-pairing-paired');
    await tab(b, 'status');
    await untilText(b, 'status-headline', 'Connected. Now grant a folder.');
  });

  it('grants a folder read and write', async () => {
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await byTestId(b, 'grant-panel');
    expect(await (await byTestId(b, 'grant')).isEnabled()).toBe(false);
    await shots(b, '08-folders-grant-panel');
    await b.$('input[value="read_write"]').click();
    expect(await textOf(b, 'grant')).toBe('Grant read and write');
    await clickTestId(b, 'grant');
    await byTestId(b, 'folder-row');
    expect(await textOf(b, 'folder-access')).toBe('Read and write');
    await shots(b, '09-folders-granted');
    await tab(b, 'status');
    await untilText(b, 'status-headline', 'Galamay is connected to your browser.');
    await shots(b, '10-status-ready');
  });

  it('shows an approval from a chat, and an allowed change happens on disk', async () => {
    writeFileSync(path.join(dirs.root, 'notes.txt'), ORIGINAL);
    await chat(1, 'Tidy my notes and start a new file');
    ext.calls(1, 1, [
      { id: 'c1', tool: 'fs.write', args: { path: at('notes.txt'), content: 'tidied', overwrite: true } },
      { id: 'c2', tool: 'fs.write', args: { path: at('new.txt'), content: 'new file' } },
    ]);
    await byTestId(b, 'approval-band');
    await shots(b, '11-status-approval-band');
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Tidy my notes');
    const first = g.$('[data-call="c1"] [data-testid="allow"]');
    expect(await first.isEnabled()).toBe(false);
    expect(await first.getText()).toBe('Hold to replace file');
    await armed(g, 'c1', 'allow');
    await armed(g, 'c2', 'allow');
    await b.execute(() => document.querySelector('main')?.scrollTo({ top: 0 }));
    await shots(b, '12-approvals-two-calls');

    // A plain click on a replace never confirms it.
    await first.click();
    await sleep(800);
    expect(readFileSync(path.join(dirs.root, 'notes.txt')).equals(ORIGINAL)).toBe(true);

    await answer(b, g, 'c1', 'allow');
    await answer(b, g, 'c2', 'allow');
    const result = await ext.deliverNext(1);
    expect(result).toContain('status=ok');
    await until('the files to change', () => existsSync(path.join(dirs.root, 'new.txt')));
    expect(readFileSync(path.join(dirs.root, 'notes.txt'), 'utf8')).toBe('tidied');
    expect(readFileSync(path.join(dirs.root, 'new.txt'), 'utf8')).toBe('new file');
    ext.send({ type: 'assistant_done', tab: 1, chat: 'chat1', turn: 2, text: 'All done.', complete: true });
    await byTestId(b, 'no-approvals');
  });

  it('lists the task in history and undoes it byte for byte', async () => {
    await tab(b, 'history');
    const row = b.$('[data-testid="history-row"]');
    await row.waitForExist({ timeout: WAIT });
    expect(await row.getText()).toContain('Tidy my notes and start a new file');
    await until('the task to be done', async () => (await row.getAttribute('data-state')) === 'done');
    await shots(b, '13-history-list');
    await row.$('.row-btn').click();
    await until('two steps', async () => (await b.$$('[data-testid="step"]')).length === 2);
    await shots(b, '14-history-task-open');
    await clickTestId(b, 'undo-task');
    await byTestId(b, 'undo-task-confirm');
    await shots(b, '15-history-undo-confirm');
    await clickTestId(b, 'undo-task-confirm-yes');
    await byTestId(b, 'undo-report');
    expect(await textOf(b, 'undo-restored')).toBe('Restored 2 changes.');
    expect(readFileSync(path.join(dirs.root, 'notes.txt')).equals(ORIGINAL)).toBe(true);
    expect(existsSync(path.join(dirs.root, 'new.txt'))).toBe(false);
    await until('steps undone', async () => {
      const states: (string | null)[] = [];
      for (const s of await b.$$('[data-testid="step"]')) states.push(await s.getAttribute('data-status'));
      return states.length === 2 && states.every((s) => s === 'undone');
    });
    await shots(b, '16-history-undone');
  });

  it('denies a delete, and the file stays', async () => {
    writeFileSync(path.join(dirs.root, 'report.pdf'), 'pdf');
    await chat(2, 'Delete the old report');
    ext.calls(2, 1, [{ id: 'c1', tool: 'fs.delete', args: { path: at('report.pdf') } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Delete the old report');
    expect(await (await armed(g, 'c1', 'allow')).getText()).toBe('Hold to delete');
    await shots(b, '17-approvals-delete');
    await answer(b, g, 'c1', 'deny');
    expect(await ext.deliverNext(2)).toContain('status=denied');
    expect(readFileSync(path.join(dirs.root, 'report.pdf'), 'utf8')).toBe('pdf');
  });

  it('shows hostile names, long paths and markup as plain text', async () => {
    const folders = 'a-long-folder-name-for-testing/'.repeat(6);
    mkdirSync(path.join(dirs.root, folders), { recursive: true });
    // The engine never creates such names, but files that already have them
    // can be moved or deleted, and the approval must show them truthfully.
    const deep = `${folders}${'x'.repeat(180)}-invoice\u{202E}fdp.exe`;
    const zw = 'l\u{200B}og\u{200D}&amp;.txt';
    writeFileSync(path.join(dirs.root, deep), 'x');
    writeFileSync(path.join(dirs.root, zw), 'x');
    await chat(
      3,
      '<script>window.__pwned=1</script><img src=x onerror="window.__pwned=2">\nRename my invoice\u{202E}gpj.exe\n\n\nand log\u{200B}s',
    );
    ext.calls(3, 1, [
      { id: 'c1', tool: 'fs.move', args: { from: at(deep), to: at(`${folders}invoice.pdf`) } },
      { id: 'c2', tool: 'fs.delete', args: { path: at(zw) } },
    ]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Rename my invoice');
    await armed(g, 'c1', 'deny');
    await b.execute(() => document.querySelector('main')?.scrollTo({ top: 0 }));
    await shots(b, '18-approvals-hostile');
    const pwned = await b.execute(() => (window as unknown as { __pwned?: number }).__pwned ?? null);
    expect(pwned).toBeNull();
    expect(await b.$$('main script, main img').length).toBe(0);
    const text = await g.getText();
    expect(text).toContain('<script>');
    expect(text).toContain('\\u{202E}');
    expect(text).not.toContain('\u{202E}');
    // The page does not scroll sideways, whatever the paths.
    const wide = await b.execute(() => {
      const m = document.querySelector('main');
      return m ? m.scrollWidth - m.clientWidth : -1;
    });
    expect(wide).toBe(0);
    // The whole path, wrapped, on request.
    const card = g.$('[data-call="c1"]');
    const toggles = await card.$$('[data-testid="effects"] button');
    await toggles[0]?.click();
    await card.$('[data-testid="effects"]').scrollIntoView({ block: 'start' });
    await shots(b, '18b-approvals-hostile-whole-path');
    expect(await card.$('[data-testid="effects"]').getText()).toContain('-invoice\\u{202E}fdp.exe');
    // The escape is marked apart from the path, so it cannot pass for a folder.
    const marked = await card.$$('[data-testid="effects"] .esc');
    expect(marked.length).toBeGreaterThan(0);
    expect(await marked[0]?.getText()).toBe('\\u{202E}');
    for (const id of ['c1', 'c2']) {
      const deny = await armed(g, id, 'deny');
      await deny.click();
    }
    await ext.deliverNext(3);
    expect(existsSync(path.join(dirs.root, deep))).toBe(true);
    expect(existsSync(path.join(dirs.root, zw))).toBe(true);
  });

  it('keeps two approvals at once apart', async () => {
    await chat(4, 'Write the first list');
    ext.calls(4, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('one.txt'), content: '1' } }]);
    await chat(5, 'Write the second list');
    ext.calls(5, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('two.txt'), content: '2' } }]);
    await tab(b, 'approvals');
    const g1 = await groupFor(b, 'Write the first list');
    const g2 = await groupFor(b, 'Write the second list');
    await armed(g1, 'c1', 'allow');
    await armed(g2, 'c1', 'allow');
    await shots(b, '19-approvals-two-tasks');
    await answer(b, g2, 'c1', 'deny');
    await answer(b, g1, 'c1', 'allow');
    await ext.deliverNext(4);
    await ext.deliverNext(5);
    await until('one.txt', () => existsSync(path.join(dirs.root, 'one.txt')));
    expect(existsSync(path.join(dirs.root, 'two.txt'))).toBe(false);
  });

  it('never applies an allow to a request that replaced a withdrawn one', async () => {
    await chat(6, 'Save a draft');
    ext.calls(6, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('first.txt'), content: '1' } }]);
    await tab(b, 'approvals');
    let g = await groupFor(b, 'Save a draft');
    const oldAllow = await armed(g, 'c1', 'allow');
    // Mark the button on screen, to tell later whether it was replaced.
    await b.execute((el: HTMLElement) => {
      el.dataset['old'] = 'yes';
    }, oldAllow as unknown as HTMLElement);

    // The user writes in the chat while looking: the request is withdrawn,
    // and the AI asks again in the same task with the same call id.
    ext.user(6, 'Actually, use another name');
    await byTestId(b, 'withdrawn');
    await shots(b, '20-approvals-withdrawn');
    ext.calls(6, 2, [{ id: 'c1', tool: 'fs.write', args: { path: at('second.txt'), content: '2' } }]);
    g = await groupFor(b, 'Save a draft');
    const card = g.$('[data-call="c1"]');
    await until('the new card', async () => (await card.getText()).includes('second.txt'));
    expect(await card.getAttribute('data-armed')).toBe('false');
    // A new card, not the old one with new text.
    expect(await b.$$('[data-old]').length).toBe(0);
    const fresh = card.$('[data-testid="allow"]');
    expect(await fresh.isEnabled()).toBe(false);
    await answer(b, g, 'c1', 'allow');
    await until('second.txt', () => existsSync(path.join(dirs.root, 'second.txt')));
    expect(existsSync(path.join(dirs.root, 'first.txt'))).toBe(false);
    await ext.deliverNext(6);
  });

  it('keeps an approval answerable when the extension disconnects', async () => {
    await chat(7, 'Write while I am away');
    ext.calls(7, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('away.txt'), content: 'x' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Write while I am away');
    await armed(g, 'c1', 'allow');
    await ext.close();
    await until('disconnected', async () => (await textOf(b, 'connection')).includes('Not connected'));
    await shots(b, '21-approvals-disconnected');
    await answer(b, g, 'c1', 'allow');
    await until('away.txt', () => existsSync(path.join(dirs.root, 'away.txt')));
    await reconnect();
    await ext.chatReady(7);
    expect(await ext.deliverNext(7)).toContain('status=ok');
    await until('connected again', async () => (await textOf(b, 'connection')).includes('Connected'));
  });

  it('decides once however fast allow is clicked', async () => {
    await chat(8, 'Write once');
    ext.calls(8, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('once.txt'), content: 'x' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Write once');
    const allow = await armed(g, 'c1', 'allow');
    await b.execute((el: HTMLElement) => {
      for (let i = 0; i < 12; i++) el.click();
    }, allow as unknown as HTMLElement);
    await until('once.txt', () => existsSync(path.join(dirs.root, 'once.txt')));
    expect(await b.$('[data-testid="approval-error"]').isExisting()).toBe(false);
    await ext.deliverNext(8);
    ext.send({ type: 'assistant_done', tab: 8, chat: 'chat8', turn: 2, text: 'Done.', complete: true });

    // And undoes once however fast undo is confirmed.
    await tab(b, 'history');
    const row = await rowFor(b, 'Write once');
    await until('the task to finish', async () => (await row.getAttribute('data-state')) === 'done');
    await row.$('.row-btn').click();
    await clickTestId(b, 'undo-task');
    const yes = await byTestId(b, 'undo-task-confirm-yes');
    await b.execute((el: HTMLElement) => {
      for (let i = 0; i < 12; i++) el.click();
    }, yes as unknown as HTMLElement);
    await byTestId(b, 'undo-report');
    expect(await textOf(b, 'undo-restored')).toBe('Restored 1 change.');
    expect(await b.$('[data-testid="undo-error"]').isExisting()).toBe(false);
    expect(existsSync(path.join(dirs.root, 'once.txt'))).toBe(false);
    // Undoing again has nothing left to do, and says so.
    expect(await b.$('[data-testid="undo-task"]').isExisting()).toBe(false);
  });

  it('shows a granted folder that disappeared as missing', async () => {
    const gone = path.join(path.dirname(dirs.root), 'will-vanish');
    mkdirSync(gone);
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(gone));
    await clickTestId(b, 'typed-next');
    await b.$('input[value="read"]').click();
    await clickTestId(b, 'grant');
    await until('two folders', async () => (await b.$$('[data-testid="folder-row"]')).length === 2);
    rmSync(gone, { recursive: true });
    await tab(b, 'status');
    await tab(b, 'folders');
    await byTestId(b, 'folder-missing');
    await shots(b, '22-folders-missing');
    const rows = await b.$$('[data-testid="folder-row"]');
    for (const r of rows) {
      if ((await r.getText()).includes('Missing.')) await r.$('[data-testid="remove-folder"]').click();
    }
    await until('one folder', async () => (await b.$$('[data-testid="folder-row"]')).length === 1);
  });

  it('unpairs once however fast it is confirmed', async () => {
    await tab(b, 'pairing');
    await clickTestId(b, 'unpair');
    const yes = await byTestId(b, 'unpair-confirm-yes');
    await shots(b, '23-pairing-unpair-confirm');
    await b.execute((el: HTMLElement) => {
      for (let i = 0; i < 12; i++) el.click();
    }, yes as unknown as HTMLElement);
    await byTestId(b, 'start-pairing');
    expect(await b.$('main [role="alert"]').isExisting()).toBe(false);
    await until('the link to close', () => ext.closed);
    await tab(b, 'status');
    await untilText(b, 'status-headline', 'Pair your browser to begin.');
  });
});

describe('A long history', () => {
  const dirs = tempDirs();
  let app: App;

  beforeAll(async () => {
    mkdirSync(dirs.data, { recursive: true });
    const tasks: Record<string, unknown> = {};
    const now = Math.floor(Date.now() / 1000);
    for (let i = 0; i < 500; i++) {
      tasks[`t${i.toString(16).padStart(16, '0')}`] = {
        goal: `Goal number ${String(i)}: sort the files in folder ${String(i)}`,
        state: i % 7 === 0 ? 'failed' : 'done',
        reason: i % 7 === 0 ? 'The folder was not granted.' : null,
        first_seen: now - (500 - i) * 3600,
        updated: now - (500 - i) * 3600,
      };
    }
    writeFileSync(path.join(dirs.data, 'desktop-tasks.json'), JSON.stringify({ tasks }));
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('shows 500 tasks newest first, a hundred at a time', async () => {
    const b = app.browser;
    await tab(b, 'history');
    await until('100 rows', async () => (await b.$$('[data-testid="history-row"]')).length === 100);
    const rows100 = await b.$$('[data-testid="history-row"]');
    expect(await rows100[0]?.getText()).toContain('Goal number 499');
    expect(await b.$('main').getText()).toContain('500 tasks, newest first.');
    await shots(b, '24-history-500');
    const started = Date.now();
    for (let i = 0; i < 4; i++) await clickTestId(b, 'show-more');
    await until('500 rows', async () => (await b.$$('[data-testid="history-row"]')).length === 500);
    expect(Date.now() - started).toBeLessThan(20_000);
    expect(await b.$('[data-testid="show-more"]').isExisting()).toBe(false);
    const rows = await b.$$('[data-testid="history-row"]');
    expect(await rows[499]?.getText()).toContain('Goal number 0');
  });
});

describe('An engine that cannot start', () => {
  const dirs = tempDirs();
  let app: App;

  beforeAll(async () => {
    // The data folder is taken by a file.
    writeFileSync(dirs.data, 'not a folder');
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('explains in plain words and offers to try again', async () => {
    const b = app.browser;
    await byTestId(b, 'start-failure');
    expect(await textOf(b, 'failure-title')).toBe('Galamay could not use its data folder.');
    expect(await textOf(b, 'failure-message')).toMatch(/Try again/);
    await shots(b, '25-start-failure');
    await b.$('summary').click();
    await shots(b, '26-start-failure-details');
    await clickTestId(b, 'retry');
    await sleep(1000);
    await byTestId(b, 'start-failure');

    // Once the cause is gone, trying again starts the engine.
    rmSync(dirs.data);
    await clickTestId(b, 'retry');
    await untilText(b, 'status-headline', 'Pair your browser to begin.');
  });
});

describe('Closing the window', () => {
  const dirs = tempDirs();
  let app: App;

  beforeAll(async () => {
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('says once that Galamay keeps running, and keeps the engine running', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    closeWindowLikeUser(dirs.data);
    await byTestId(b, 'close-notice');
    await shots(b, '27-close-notice');
    await clickTestId(b, 'close-hide');
    await until('the answer to be saved', () => {
      const f = path.join(dirs.data, 'desktop-prefs.json');
      return existsSync(f) && readFileSync(f, 'utf8').includes('true');
    });
    await sleep(500);
    expect(await listening(port)).toBe(true);
  });
});

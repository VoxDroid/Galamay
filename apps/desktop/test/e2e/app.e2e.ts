// The real release build, driven through tauri-driver and the Edge WebDriver,
// with a WebSocket client playing the browser extension. One app run covers
// the whole path from first start to undo, then the break-it cases that need
// a paired, connected app.

import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  Extension,
  WAIT,
  answer,
  appRunning,
  armed,
  byTestId,
  clickTestId,
  closeWindowLikeUser,
  listening,
  enginePort,
  engineApprovals,
  fwd,
  groupFor,
  hasNameWithUnpairedSurrogate,
  heldDecisions,
  holdApprovalRefresh,
  releaseApprovalRefresh,
  lockSeen,
  watchLock,
  removeTree,
  rowFor,
  launch,
  shots,
  showAgain,
  sleep,
  tab,
  tempDirs,
  textNow,
  textOf,
  until,
  untilText,
  viewport,
  windowShown,
  openDetails,
  recordCopies,
  copied,
  runValue,
  removeRunValue,
  writeFileWithUnpairedSurrogate,
  type App,
  type Browser,
} from './harness.ts';

// Bytes that a careless rewrite would change: a byte order mark, Windows
// line ends, accents, CJK, a tab and no final newline.
const ORIGINAL = Buffer.concat([
  Buffer.from([0xef, 0xbb, 0xbf]),
  Buffer.from('First line\r\nCaf\u{00E9} \u{6587}\u{4EF6}\tend\r\nlast', 'utf8'),
]);

/** Copies the test runner's node.exe next to the granted folder. The engine
 * resolves links, and the installed one lies under the user's home folder. */
function nodeCopy(root: string): string {
  const to = path.join(path.dirname(root), 'node.exe');
  if (!existsSync(to)) copyFileSync(process.execPath, to);
  return fwd(to);
}

describe('Galamay, from first start to undo', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  let ext: Extension;
  let linkKey: Uint8Array = new Uint8Array(0);
  let port = 0;
  const at = (rel: string): string => `${fwd(dirs.root)}/${rel}`;

  /** A chat in a browser tab: ready, then the user's request. */
  async function chat(tabId: number, goal: string): Promise<void> {
    await ext.chatReady(tabId);
    ext.user(tabId, goal);
  }

  async function reconnect(): Promise<void> {
    ext = await Extension.connect(port);
    await ext.hello(linkKey);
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

  it('keeps the mark of the open place on it when the window grows', async () => {
    const off = (): Promise<number> =>
      b.execute(() => {
        const mark = document.querySelector('.marker')?.getBoundingClientRect();
        const place = document.querySelector('[data-place="status"]')?.getBoundingClientRect();
        return mark && place ? Math.abs(mark.top - place.top) + Math.abs(mark.bottom - place.bottom) : 999;
      });
    await tab(b, 'status');
    for (const height of [700, 1100, 640]) {
      await viewport(b, { width: 1120, height });
      await until(`the mark to fit at ${String(height)}`, async () => (await off()) < 2);
    }
    await viewport(b, null);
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
    linkKey = await pairing.pairExchange(code);
    // Pending until its first session: the code stays and nothing shows as paired.
    await sleep(300);
    expect(await b.$('[data-testid="paired"]').isExisting()).toBe(false);
    expect(await b.$('[data-testid="pairing-code"]').isExisting()).toBe(true);
    await pairing.hello(linkKey);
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
    await untilText(b, 'status-headline', 'All clear');
    // Set up and nothing asked yet: the app tries by itself what it needs.
    await byTestId(b, 'self-check-lines');
    for (const [line, state] of [['storage', 'ok'], ['folders', 'ok'], ['page', 'todo']] as const) {
      expect(await (await byTestId(b, `self-check-${line}`)).getAttribute('data-state')).toBe(state);
    }
    expect(existsSync(path.join(dirs.data, 'self-check.tmp'))).toBe(false);
    await shots(b, '10-status-ready');
  });

  it('shows an approval from a chat, and an allowed change happens on disk', async () => {
    writeFileSync(path.join(dirs.root, 'notes.txt'), ORIGINAL);
    await chat(1, 'Tidy my notes and start a new file');
    ext.calls(1, 1, [
      { id: 'c1', tool: 'fs.write', args: { path: at('notes.txt'), content: 'tidied', overwrite: true } },
      { id: 'c2', tool: 'fs.write', args: { path: at('new.txt'), content: 'new file' } },
    ]);
    // Home says it in its headline, and the arm holds it up; every other page has the band.
    await untilText(b, 'status-headline', '2 questions for you');
    await byTestId(b, 'stage');
    expect(await b.$('[data-testid="approval-band"]').isExisting()).toBe(false);
    await sleep(2500);
    await shots(b, '11-home-questions');
    await tab(b, 'history');
    await byTestId(b, 'approval-band');
    await watchLock(b, 'notes.txt');
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Tidy my notes');
    const first = g.$('[data-call="c1"] [data-testid="allow"]');
    // Told by the page itself, since a look from here can come after the delay.
    await until('the request to unlock', async () => (await lockSeen(b)).some((x) => x.allow));
    expect((await lockSeen(b))[0]).toMatchObject({ armed: 'false', allow: false });
    expect(await first.getText()).toBe('Hold to replace file');
    await armed(g, 'c1', 'allow');
    await armed(g, 'c2', 'allow');
    await b.execute(() => document.querySelector('main')?.scrollTo({ top: 0 }));
    await shots(b, '12-approvals-two-calls');

    // A ticked box shows the drawn check at 16 px; unticked again before answering.
    const box = g.$('[data-call="c2"] [data-testid="remember-task"]');
    await box.click();
    expect(await box.isSelected()).toBe(true);
    const tick = await b.execute(() => {
      const el = document.querySelector('[data-call="c2"] [data-testid="remember-task"]');
      if (!el) return null;
      const s = getComputedStyle(el, '::before');
      return { width: s.width, height: s.height, mask: s.maskImage.endsWith('/glyphs/approve-16.svg")') };
    });
    expect(tick).toEqual({ width: '16px', height: '16px', mask: true });
    await box.scrollIntoView({ block: 'center' });
    await shots(b, '12b-approvals-remember-ticked');
    await box.click();
    expect(await box.isSelected()).toBe(false);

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
    // Both were allowed one by one on the Approvals screen.
    const who = await b.$$('[data-testid="step-allowed-by"]');
    expect(who).toHaveLength(2);
    for (const w of who) expect(await w.getText()).toBe('. You allowed this.');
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

  it('shows what a folder to delete holds before it can be allowed', async () => {
    const old = path.join(dirs.root, 'old-photos');
    mkdirSync(path.join(old, '2019', 'summer'), { recursive: true });
    writeFileSync(path.join(old, 'list.txt'), 'abcde');
    writeFileSync(path.join(old, '2019', 'beach.jpg'), Buffer.alloc(2048));
    writeFileSync(path.join(old, '2019', 'summer', 'boat.jpg'), Buffer.alloc(1024));
    // A name that tries to pass for another one.
    writeFileSync(path.join(old, 'holiday\u{202E}gpj.exe'), 'x');
    await chat(10, 'Clear out the old photos folder');
    ext.calls(10, 1, [{ id: 'c1', tool: 'fs.delete', args: { path: at('old-photos') } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Clear out the old photos');
    const card = g.$('[data-call="c1"]');
    await card.$('[data-testid="contents-counts"]').waitForExist({ timeout: WAIT });
    expect(await card.$('[data-testid="contents-counts"]').getText()).toBe('4 files and 2 folders, 3 KB in total.');
    expect(await card.$('[data-testid="contents-incomplete"]').isExisting()).toBe(false);
    const sample = await card.$('[data-testid="contents-sample"]').getText();
    for (const name of ['2019\\', 'list.txt', '2019\\summer\\boat.jpg']) expect(sample).toContain(name);
    expect(sample).toContain('holiday\\u{202E}gpj.exe');
    expect(sample).not.toContain('\u{202E}');
    expect(await card.$('[data-testid="contents-sample"] .esc').getText()).toBe('\\u{202E}');
    expect(await (await armed(g, 'c1', 'allow')).getText()).toBe('Hold to delete');
    await card.$('[data-testid="contents-sample"]').scrollIntoView({ block: 'center' });
    await shots(b, '17b-approvals-folder-contents');
    await answer(b, g, 'c1', 'deny');
    expect(await ext.deliverNext(10)).toContain('status=denied');
    expect(existsSync(path.join(old, '2019', 'summer', 'boat.jpg'))).toBe(true);
  });

  it('never shows a name that spells an escape like the escaped character', async () => {
    // A folder x holding a file literally named u{202E}fdp.txt, and a file
    // whose name holds the real U+202E: written with backslashes, both would
    // read x\u{202E}fdp.txt.
    const p = path.join(dirs.root, 'spelled');
    mkdirSync(path.join(p, 'x'), { recursive: true });
    writeFileSync(path.join(p, 'x', 'u{202E}fdp.txt'), 'a');
    writeFileSync(path.join(p, 'x', '\u{202E}fdp.txt'), 'b');
    const literal = 'x\\u{5C}u{202E}fdp.txt';
    const real = 'x\\\\u{202E}fdp.txt';

    // Each file on its own: the summary lines and the paths.
    await chat(14, 'Remove the two look-alike files');
    ext.calls(14, 1, [
      { id: 'c1', tool: 'fs.delete', args: { path: at('spelled/x/u{202E}fdp.txt') } },
      { id: 'c2', tool: 'fs.delete', args: { path: at('spelled/x/\u{202E}fdp.txt') } },
    ]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Remove the two look-alike files');
    const one = g.$('[data-call="c1"]');
    const two = g.$('[data-call="c2"]');
    await one.$('[data-testid="approval-summary"]').waitForExist({ timeout: WAIT });
    const s1 = await one.$('[data-testid="approval-summary"]').getText();
    const s2 = await two.$('[data-testid="approval-summary"]').getText();
    expect(s1).toContain(`spelled\\${literal}`);
    expect(s2).toContain(`spelled\\${real}`);
    expect(s1).not.toBe(s2);
    expect(await one.$('[data-testid="effects"] .esc').getText()).toBe('\\u{5C}');
    expect(await two.$('[data-testid="effects"] .esc').getText()).toBe('\\u{202E}');
    // The summary lines mark the same escapes as the path boxes.
    const inSummary: string[][] = [];
    for (const c of [one, two]) {
      const marks: string[] = [];
      for (const m of await c.$$('[data-testid="approval-summary"] .esc')) marks.push(await m.getText());
      inSummary.push(marks);
    }
    expect(inSummary).toEqual([['\\u{5C}'], ['\\u{202E}']]);
    await one.scrollIntoView({ block: 'start' });
    await shots(b, '17e-approvals-escape-in-summary');
    for (const id of ['c1', 'c2']) await (await armed(g, id, 'deny')).click();
    expect(await ext.deliverNext(14)).toContain('status=denied');

    // Both side by side in one folder-delete approval.
    await chat(15, 'Remove the spelled folder');
    ext.calls(15, 1, [{ id: 'c1', tool: 'fs.delete', args: { path: at('spelled') } }]);
    const f = await groupFor(b, 'Remove the spelled folder');
    const card = f.$('[data-call="c1"]');
    await card.$('[data-testid="contents-sample"]').waitForExist({ timeout: WAIT });
    const sample = await card.$('[data-testid="contents-sample"]').getText();
    expect(sample).toContain(literal);
    expect(sample).toContain(real);
    const marked: string[] = [];
    for (const m of await card.$$('[data-testid="contents-sample"] .esc')) marked.push(await m.getText());
    expect(marked.sort()).toEqual(['\\u{202E}', '\\u{5C}']);
    await card.$('[data-testid="contents-sample"]').scrollIntoView({ block: 'center' });
    await shots(b, '17d-approvals-spelled-escape');
    await answer(b, f, 'c1', 'deny');
    expect(await ext.deliverNext(15)).toContain('status=denied');
    expect(readFileSync(path.join(p, 'x', 'u{202E}fdp.txt'), 'utf8')).toBe('a');
    expect(readFileSync(path.join(p, 'x', '\u{202E}fdp.txt'), 'utf8')).toBe('b');
  });

  it('marks every hidden part of a name, a part that is not valid Unicode too', async () => {
    const odd = path.join(dirs.root, 'odd-names');
    mkdirSync(odd);
    // A real file whose name holds an unpaired surrogate, which Windows
    // allows; next to it the name it would turn into if it were cleaned up.
    writeFileWithUnpairedSurrogate(odd, 'bad', 'name.txt');
    expect(hasNameWithUnpairedSurrogate(odd)).toBe(true);
    writeFileSync(path.join(odd, 'bad\u{FFFD}name.txt'), 'x');
    // A blank-looking letter, a joiner, and five combining marks in a row.
    writeFileSync(path.join(odd, 'blank\u{3164}.txt'), 'x');
    writeFileSync(path.join(odd, 'join\u{200D}er.txt'), 'x');
    writeFileSync(path.join(odd, 'e\u{301}\u{302}\u{303}\u{304}\u{305}.txt'), 'x');
    try {
      await chat(13, 'Remove the odd names folder');
      ext.calls(13, 1, [{ id: 'c1', tool: 'fs.delete', args: { path: at('odd-names') } }]);
      await tab(b, 'approvals');
      const g = await groupFor(b, 'Remove the odd names');
      const card = g.$('[data-call="c1"]');
      await card.$('[data-testid="contents-counts"]').waitForExist({ timeout: WAIT });
      expect(await card.$('[data-testid="contents-counts"]').getText()).toMatch(/^5 files and 0 folders/);
      const sample = await card.$('[data-testid="contents-sample"]').getText();
      expect(sample).toContain('bad\\u{D800}name.txt');
      expect(sample).toContain('bad\u{FFFD}name.txt');
      expect(sample).toContain('blank\\u{3164}.txt');
      expect(sample).toContain('join\\u{200D}er.txt');
      expect(sample).toContain('e\u{301}\u{302}\u{303}\\u{304}\\u{305}.txt');
      const marked = await card.$$('[data-testid="contents-sample"] .esc');
      const escapes: string[] = [];
      for (const m of marked) escapes.push(await m.getText());
      expect(escapes.sort()).toEqual(['\\u{200D}', '\\u{304}', '\\u{305}', '\\u{3164}', '\\u{D800}']);
      await card.$('[data-testid="contents-sample"]').scrollIntoView({ block: 'center' });
      await shots(b, '17c-approvals-unpaired-surrogate');
      await answer(b, g, 'c1', 'deny');
      expect(await ext.deliverNext(13)).toContain('status=denied');
      expect(hasNameWithUnpairedSurrogate(odd)).toBe(true);
    } finally {
      removeTree(odd);
    }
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
    // In prose too (the request and the summaries) each escape is marked.
    const proseMarks: string[] = [];
    for (const m of await g.$$('.safe .esc')) proseMarks.push(await m.getText());
    expect(proseMarks).toContain('\\u{202E}');
    expect(proseMarks).toContain('\\u{200B}');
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
    await watchLock(b, 'second.txt');
    ext.calls(6, 2, [{ id: 'c1', tool: 'fs.write', args: { path: at('second.txt'), content: '2' } }]);
    g = await groupFor(b, 'Actually, use another name');
    const card = g.$('[data-call="c1"]');
    await until('the new card', async () => (await card.getText()).includes('second.txt'));
    // A new card, not the old one with new text.
    expect(await b.$$('[data-old]').length).toBe(0);
    // Locked when it appeared, and for the whole delay: told by the page itself, since a look from here can come after it.
    await until('the new card to unlock', async () => (await lockSeen(b)).some((x) => x.allow));
    const seen = await lockSeen(b);
    expect(seen[0]).toMatchObject({ armed: 'false', allow: false });
    // `ARM_DELAY_MS` in src/lib/approval.ts is 700.
    const unlocked = seen.find((x) => x.allow || x.armed === 'true');
    expect((unlocked?.at ?? 0) - (seen[0]?.at ?? 0)).toBeGreaterThan(600);
    await answer(b, g, 'c1', 'allow');
    await until('second.txt', () => existsSync(path.join(dirs.root, 'second.txt')));
    expect(existsSync(path.join(dirs.root, 'first.txt'))).toBe(false);
    await ext.deliverNext(6);
  });

  it('decides nothing when the request on screen changed, and shows the new one', async () => {
    await chat(11, 'Save the summary');
    ext.calls(11, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('summary-old.txt'), content: '1' } }]);
    await tab(b, 'approvals');
    let g = await groupFor(b, 'Save the summary');
    const oldAllow = await armed(g, 'c1', 'allow');

    // The window falls behind: the request is withdrawn and asked again with
    // the same call id while the old one is still on screen.
    await holdApprovalRefresh(b);
    ext.user(11, 'Call it something else');
    ext.calls(11, 2, [{ id: 'c1', tool: 'fs.write', args: { path: at('summary-new.txt'), content: '2' } }]);
    await until('the engine to hold the new request', async () => (await engineApprovals(b)).includes('summary-new.txt'));
    expect(await g.$('[data-call="c1"]').getText()).toContain('summary-old.txt');

    // The user allows what is on screen: the engine sees the old preview
    // and decides nothing.
    expect(await oldAllow.isEnabled()).toBe(true);
    await oldAllow.click();
    await until('the answer to come back', async () => (await heldDecisions(b)) === 1);
    await releaseApprovalRefresh(b);
    await until('the new request with its message', async () => {
      for (const c of await b.$$('[data-testid="request-changed"]')) if ((await c.getText()).length > 0) return true;
      return false;
    });
    g = await groupFor(b, 'Call it something else');
    const changed = g.$('[data-call="c1"] [data-testid="request-changed"]');
    expect(await changed.getText()).toContain('This request changed; nothing was decided.');
    const card = g.$('[data-call="c1"]');
    expect(await card.getText()).toContain('summary-new.txt');
    expect(await card.$('[data-testid="allow"]').isEnabled()).toBe(false);
    expect(await b.$('[data-testid="approval-error"]').isExisting()).toBe(false);
    await card.scrollIntoView({ block: 'start' });
    await shots(b, '20b-approvals-request-changed');
    await sleep(500);
    expect(existsSync(path.join(dirs.root, 'summary-old.txt'))).toBe(false);
    expect(existsSync(path.join(dirs.root, 'summary-new.txt'))).toBe(false);

    // Read again and answered again, the new request is applied.
    await answer(b, g, 'c1', 'allow');
    await until('summary-new.txt', () => existsSync(path.join(dirs.root, 'summary-new.txt')));
    expect(existsSync(path.join(dirs.root, 'summary-old.txt'))).toBe(false);
    expect(await b.$$('[data-testid="request-changed"]').length).toBe(0);
    await ext.deliverNext(11);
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

  it('tells the user when a chat reply was too long to read', async () => {
    await chat(12, 'Write me a very long story');
    ext.oversize(12, 1, 250_000);
    expect(await ext.deliverNext(12)).toContain('too large');
    await tab(b, 'status');
    await until('the notice', async () => (await textOf(b, 'notices').catch(() => '')).includes('it has 250,000 characters and the limit is 170,000'));
    expect(await textOf(b, 'notices')).toContain('A reply in a chat was too long for Galamay to read');
    await shots(b, '21b-status-reply-too-large');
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
      if ((await r.getText()).includes('Missing.')) {
        await r.$('[data-testid="remove-folder"]').click();
        await r.$('[data-testid="remove-confirm-yes"]').click();
      }
    }
    await until('one folder', async () => (await b.$$('[data-testid="folder-row"]')).length === 1);
  });

  it('raises the approval mode only after asking, and the browser can lower it live', async () => {
    await chat(16, 'Write a plan');
    ext.calls(16, 1, [{ id: 'm1', tool: 'fs.write', args: { path: at('plan.txt'), content: 'plan' } }]);
    await tab(b, 'approvals');
    await groupFor(b, 'Write a plan');
    expect(await textOf(b, 'mode-line')).toContain('Approval mode: Manual.');

    // Auto asks first, says what waits, and starts on Cancel; Escape changes nothing.
    await tab(b, 'settings');
    await clickTestId(b, 'mode-auto');
    await byTestId(b, 'mode-confirm');
    await untilText(b, 'mode-confirm-waiting', '1 change waits for your answer now. It will run at once, without asking.');
    expect(await b.execute(() => document.activeElement?.getAttribute('data-testid'))).toBe('mode-confirm-cancel');
    await shots(b, '28-mode-raise-question');
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="mode-confirm"]').isExisting()));
    expect(await (await byTestId(b, 'mode-manual')).isSelected()).toBe(true);
    await sleep(500);
    expect(existsSync(path.join(dirs.root, 'plan.txt'))).toBe(false);

    // With a change waiting, Accept edits asks too; confirmed, the waiting new file runs.
    await clickTestId(b, 'mode-accept_edits');
    await untilText(b, 'mode-confirm-waiting', '1 change waits for your answer now. It will run at once, without asking.');
    expect(await b.execute(() => document.activeElement?.getAttribute('data-testid'))).toBe('mode-confirm-cancel');
    await clickTestId(b, 'mode-confirm-yes');
    expect(await ext.deliverNext(16)).toContain('status=ok');
    await until('the file', () => existsSync(path.join(dirs.root, 'plan.txt')));
    ext.send({ type: 'assistant_done', tab: 16, chat: 'chat16', turn: 2, text: 'Done.', complete: true });
    await tab(b, 'approvals');
    expect(await textOf(b, 'mode-line')).toContain('Approval mode: Accept edits.');
    await shots(b, '28b-approvals-mode-line');

    // History says the mode let it run.
    await tab(b, 'history');
    const planRow = await rowFor(b, 'Write a plan');
    await planRow.$('.row-btn').click();
    await until('the step to say who allowed it', async () => {
      const w = await b.$('[data-testid="step-allowed-by"]');
      return (await w.isExisting()) && (await w.getText()) === '. Allowed without asking: Accept edits.';
    });

    await tab(b, 'approvals');

    // The side panel lowers it; the window follows at once.
    ext.send({ type: 'set_mode', mode: 'manual' });
    await until('the window to show Manual', async () => (await textOf(b, 'mode-line')).includes('Approval mode: Manual.'));
    expect(await textOf(b, 'mode-note')).toBe('The browser extension changed the approval mode to Manual.');
    // And it cannot raise it.
    const id = ext.send({ type: 'set_mode', mode: 'bypass' });
    const refused = await ext.expect('mode_refused', (m) => m['re'] === id);
    expect(refused['code']).toBe('mode_refused');
    expect(await textOf(b, 'mode-line')).toContain('Approval mode: Manual.');
  });

  it('keeps the arm on Home under the bar that says Bypass is on', async () => {
    await viewport(b, { width: 1000, height: 560 });
    await tab(b, 'settings');
    await clickTestId(b, 'mode-bypass');
    await clickTestId(b, 'mode-confirm-yes');
    await byTestId(b, 'bypass-band');
    await tab(b, 'status');
    // The part of the arm's picture that shows begins where the page does, below the bar.
    const gap = (): Promise<number> =>
      b.execute(() => {
        const stage = document.querySelector<HTMLElement>('[data-testid="stage"]');
        const page = document.querySelector('main')?.getBoundingClientRect();
        const bar = document.querySelector('[data-testid="bypass-band"]')?.getBoundingClientRect();
        const cut = /inset\(([\d.]+)px/.exec(stage?.style.clipPath ?? '')?.[1];
        if (!stage || !page || !bar || cut === undefined) return 999;
        const from = stage.getBoundingClientRect().top + Number(cut);
        return from < bar.bottom ? 998 : Math.abs(from - page.top);
      });
    await until('the arm to begin below the bar', async () => (await gap()) < 1);
    await b.execute(() => document.querySelector('main')?.scrollTo({ top: 90 }));
    await sleep(1500);
    expect(await gap()).toBeLessThan(1);
    await shots(b, '28c-home-bypass-scrolled');
    await clickTestId(b, 'bypass-off');
    await until('the bar to go', async () => !(await b.$('[data-testid="bypass-band"]').isExisting()));
    await viewport(b, null);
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
    // The engine's task record (protocol section 9): one line per task.
    const now = Date.now();
    const lines: string[] = [];
    for (let i = 0; i < 500; i++) {
      const started = now - (500 - i) * 3_600_000;
      const failed = i % 7 === 0;
      lines.push(
        JSON.stringify({
          task: `t${i.toString(16).padStart(16, '0')}`,
          tab: 1,
          goal: `Goal number ${String(i)}: sort the files in folder ${String(i)}`,
          state: failed ? 'failed' : 'done',
          ...(failed ? { reason: 'The folder was not granted.' } : {}),
          started_at: started,
          at: started + 60_000,
        }),
      );
    }
    writeFileSync(path.join(dirs.data, 'engine-tasks.jsonl'), `${lines.join('\n')}\n`);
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
    expect(await rows[499]?.getAttribute('data-state')).toBe('failed');
    expect(await rows[499]?.getText()).toContain('The folder was not granted.');
  });
});

describe('History after the app restarts', () => {
  const dirs = tempDirs();
  let app: App;
  // What an earlier version of the app kept; it is left alone and not read.
  const oldNotes = JSON.stringify({
    tasks: { t0000000000000old: { goal: 'From the old app', state: 'done', first_seen: 1_700_000_000, updated: 1_700_000_000 } },
  });

  beforeAll(async () => {
    mkdirSync(dirs.data, { recursive: true });
    writeFileSync(path.join(dirs.data, 'desktop-tasks.json'), oldNotes);
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('keeps each task with its state and reason', async () => {
    let b = app.browser;
    const at = (rel: string): string => `${fwd(dirs.root)}/${rel}`;
    const port = await enginePort(b);
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    const pairing = await Extension.connect(port);
    const linkKey = await pairing.pair(code);
    await pairing.close();
    const ext = await Extension.connect(port);
    await ext.hello(linkKey);
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await b.$('input[value="read_write"]').click();
    await clickTestId(b, 'grant');
    await byTestId(b, 'folder-row');

    // One task that finishes, one left waiting for an answer.
    await ext.chatReady(1);
    ext.user(1, 'Write the shopping list');
    ext.calls(1, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('list.txt'), content: 'milk' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Write the shopping list');
    await answer(b, g, 'c1', 'allow');
    await ext.deliverNext(1);
    ext.send({ type: 'assistant_done', tab: 1, chat: 'chat1', turn: 2, text: 'Done.', complete: true });
    await ext.chatReady(2);
    ext.user(2, 'Write the packing list');
    ext.calls(2, 1, [{ id: 'c1', tool: 'fs.write', args: { path: at('packing.txt'), content: 'socks' } }]);
    await groupFor(b, 'Write the packing list');
    await tab(b, 'history');
    const done = await rowFor(b, 'Write the shopping list');
    await until('the first task to finish', async () => (await done.getAttribute('data-state')) === 'done');

    // The app goes away with the second task open, and starts again.
    await ext.close();
    await app.close();
    await until('the app to be gone', () => !appRunning(dirs.data));
    app = await launch(dirs.data);
    b = app.browser;
    await untilText(b, 'status-headline', 'Paired, but your browser is not connected.');
    await tab(b, 'history');
    await until('two rows', async () => (await b.$$('[data-testid="history-row"]')).length === 2);
    const rows = await b.$$('[data-testid="history-row"]');
    expect(await rows[0]?.getText()).toContain('Write the packing list');
    const open = await rows[0]?.getAttribute('data-state');
    // Closed by the driver: an orderly stop records "stopped", a hard one "failed".
    expect(['stopped', 'failed']).toContain(open);
    expect(await rows[0]?.$('[data-testid="history-reason"]').getText()).toMatch(
      /^(Galamay stopped before this task ended\.|Galamay was closed while this task was open\.)$/,
    );
    expect(await rows[1]?.getText()).toContain('Write the shopping list');
    expect(await rows[1]?.getAttribute('data-state')).toBe('done');
    expect(await b.$('main').getText()).not.toContain('From the old app');
    await shots(b, '28-history-after-restart');
    // Its change can still be undone.
    await rows[1]?.$('.row-btn').click();
    await clickTestId(b, 'undo-task');
    await clickTestId(b, 'undo-task-confirm-yes');
    await byTestId(b, 'undo-report');
    expect(existsSync(path.join(dirs.root, 'list.txt'))).toBe(false);
    expect(readFileSync(path.join(dirs.data, 'desktop-tasks.json'), 'utf8')).toBe(oldNotes);
  });
});

describe('Data from an earlier version', () => {
  const dirs = tempDirs();
  let app: App;

  beforeAll(async () => {
    mkdirSync(dirs.data, { recursive: true });
    // A pairing record of the second link version, which cannot be carried over.
    writeFileSync(
      path.join(dirs.data, 'pairing.json'),
      JSON.stringify({ version: 2, origin: 'chrome-extension://abcdefghijklmnopabcdefghijklmnop', link_key: 'ab'.repeat(32) }),
    );
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('asks to pair again', async () => {
    const b = app.browser;
    await untilText(b, 'status-headline', 'Pair your browser to begin.');
    expect(await textOf(b, 'notices')).toContain('paired with an earlier version of Galamay');
    expect(await textOf(b, 'notices')).toContain('Pair the extension again');
    await shots(b, '29-status-pair-again');
    await tab(b, 'pairing');
    await byTestId(b, 'start-pairing');
    expect(await b.$('main').getText()).toContain('No browser is paired.');
    await shots(b, '29b-pairing-pair-again');
  });

  it('drops a code at once when five tries with it did not finish, and says why', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    for (let i = 0; i < 5; i++) {
      const ext = await Extension.connect(port);
      await ext.pairUnfinished(code);
    }
    // No further try is needed: the window learns it from the engine.
    await untilText(b, 'pairing-closed', 'All five tries with this code failed or did not finish, so the code no longer works.', 15_000);
    expect(await b.$('[data-testid="pairing-code"]').isExisting()).toBe(false);
    expect(await b.$('main').getText()).toContain('Start pairing again to get a new code.');
    await shots(b, '29c-pairing-code-used-up');
    // Five tries that did not finish also lock pairing: the screen says so, and no new code can be started.
    await until('the pairing lock', async () => (await b.$('[data-testid="pairing-lock"]').isExisting()));
    expect(await textOf(b, 'pairing-lock')).toContain('Pairing is locked after several wrong codes');
    expect(await b.$('[data-testid="start-pairing"]').isEnabled()).toBe(false);
    await shots(b, '29e-pairing-locked');
  });

  it('says so when a browser started pairing but did not finish, and shows no pairing', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    await tab(b, 'pairing');
    // The five unfinished tries of the test before locked pairing (and nothing else may end that lock but the user):
    // end it the way a user does.
    await clickTestId(b, 'pairing-unlock');
    await until('the lock to end', async () => !(await b.$('[data-testid="pairing-lock"]').isExisting()));
    expect(await b.$('[data-testid="start-pairing"]').isEnabled()).toBe(true);
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    // The code was right, but the browser leaves before its first session.
    const ext = await Extension.connect(port);
    await ext.pairExchange(code);
    expect(await b.$('[data-testid="paired"]').isExisting()).toBe(false);
    await ext.close();
    await untilText(
      b,
      'pairing-closed',
      'The browser started pairing with this code but did not finish, so the code is used up. Any earlier pairing still works.',
      15_000,
    );
    expect(await b.$('[data-testid="pairing-code"]').isExisting()).toBe(false);
    expect(await b.$('[data-testid="paired"]').isExisting()).toBe(false);
    expect(await textOf(b, 'connection')).toContain('Not connected');
    await shots(b, '29d-pairing-unfinished');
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
  const prefs = (): string | null => {
    const f = path.join(dirs.data, 'desktop-prefs.json');
    return existsSync(f) ? readFileSync(f, 'utf8') : null;
  };
  /**
   * The prefs file as Galamay writes it, with the other settings at their
   * defaults, for a copy that was used before: it asks before it closes, and
   * was told once that it goes on in the tray.
   */
  const saved = (value: 'ask' | 'tray' | 'quit'): string =>
    `{"close_window":"${value}","start_in_tray":false,"notify_when_hidden":true,"bypass_on":false,"look":{"style":"lively","text":"medium","theme":"system","spacing":"roomy"},"language":null,"look_for_updates":true,"setup_due":false,"folder_granted":false,"tray_notice_seen":true,"first_setup":null}`;
  let app: App;

  beforeAll(async () => {
    mkdirSync(dirs.data, { recursive: true });
    writeFileSync(path.join(dirs.data, 'desktop-prefs.json'), saved('ask'));
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  /** Closes the window and waits for the question. */
  async function ask(b: Browser): Promise<void> {
    closeWindowLikeUser(dirs.data);
    await byTestId(b, 'close-notice');
  }

  async function asked(b: Browser): Promise<boolean> {
    return b.$('[data-testid="close-notice"]').isExisting();
  }

  async function gone(b: Browser): Promise<void> {
    await until('the question to close', async () => !(await asked(b)));
  }

  async function pick(b: Browser, value: 'ask' | 'tray' | 'quit'): Promise<void> {
    await tab(b, 'general');
    await b.$(`[data-testid="close-window-${value}"]`).click();
    await until(`the setting to be saved as ${value}`, () => prefs() === saved(value));
  }

  async function relaunch(): Promise<Browser> {
    await app.close();
    await until('the app to be gone', () => !appRunning(dirs.data));
    app = await launch(dirs.data);
    return app.browser;
  }

  it('asks, and Escape or Cancel leave the window open and keep nothing', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    await ask(b);
    expect(await (await byTestId(b, 'close-remember')).isSelected()).toBe(false);
    await shots(b, '27-close-notice');

    await b.keys('Escape');
    await gone(b);
    expect(windowShown(dirs.data)).toBe(true);

    await ask(b);
    await (await byTestId(b, 'close-remember')).click();
    await shots(b, '27b-close-notice-remember-ticked');
    await clickTestId(b, 'close-cancel');
    await gone(b);
    await sleep(500);
    expect(windowShown(dirs.data)).toBe(true);
    expect(prefs()).toBe(saved('ask'));
    expect(await listening(port)).toBe(true);

    // The box starts unticked the next time.
    await ask(b);
    expect(await (await byTestId(b, 'close-remember')).isSelected()).toBe(false);
    await b.keys('Escape');
    await gone(b);
  });

  it('keeps running in the tray once, then asks again', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    await ask(b);
    await clickTestId(b, 'close-hide');
    await until('the window to hide', () => !windowShown(dirs.data));
    expect(await listening(port)).toBe(true);
    expect(prefs()).toBe(saved('ask'));
    await showAgain(dirs.data);
    await ask(b);
    expect(await asked(b)).toBe(true);
    await b.keys('Escape');
    await gone(b);
  });

  it('remembers keeping running in the tray when ticked', async () => {
    const b = app.browser;
    const port = await enginePort(b);
    await ask(b);
    await (await byTestId(b, 'close-remember')).click();
    await clickTestId(b, 'close-hide');
    await until('the window to hide', () => !windowShown(dirs.data));
    expect(prefs()).toBe(saved('tray'));
    await showAgain(dirs.data);

    // Closing now hides the window without asking.
    closeWindowLikeUser(dirs.data);
    await until('the window to hide', () => !windowShown(dirs.data));
    expect(await asked(b)).toBe(false);
    expect(await listening(port)).toBe(true);
    await showAgain(dirs.data);
  });

  it('shows the choice in Settings, and asks again once that is chosen', async () => {
    const b = app.browser;
    await tab(b, 'general');
    expect(await b.$('[data-testid="close-window-tray"]').isSelected()).toBe(true);
    await shots(b, '27c-settings');
    await pick(b, 'ask');
    await ask(b);
    await b.keys('Escape');
    await gone(b);
    expect(windowShown(dirs.data)).toBe(true);
  });

  it('quits once without remembering it', async () => {
    const b = app.browser;
    await ask(b);
    await clickTestId(b, 'close-quit');
    await until('the app to quit', () => !appRunning(dirs.data));
    expect(prefs()).toBe(saved('ask'));
  });

  it('keeps running in the tray when that is chosen in Settings', async () => {
    const b = await relaunch();
    const port = await enginePort(b);
    await pick(b, 'tray');
    closeWindowLikeUser(dirs.data);
    await until('the window to hide', () => !windowShown(dirs.data));
    expect(await asked(b)).toBe(false);
    expect(await listening(port)).toBe(true);
    await showAgain(dirs.data);
  });

  it('remembers quitting when ticked', async () => {
    const b = app.browser;
    await pick(b, 'ask');
    await ask(b);
    await (await byTestId(b, 'close-remember')).click();
    await clickTestId(b, 'close-quit');
    await until('the app to quit', () => !appRunning(dirs.data));
    expect(prefs()).toBe(saved('quit'));
  });

  it('quits without asking when that is the setting, after a restart too', async () => {
    const b = await relaunch();
    await tab(b, 'general');
    expect(await b.$('[data-testid="close-window-quit"]').isSelected()).toBe(true);
    closeWindowLikeUser(dirs.data);
    await until('the app to quit', () => !appRunning(dirs.data));
  });
});

describe('Copying, keys and settings', () => {
  const dirs = tempDirs();
  let app: App;
  const prefs = (): Record<string, unknown> => {
    const f = path.join(dirs.data, 'desktop-prefs.json');
    return existsSync(f) ? (JSON.parse(readFileSync(f, 'utf8')) as Record<string, unknown>) : {};
  };

  beforeAll(async () => {
    mkdirSync(dirs.data, { recursive: true });
    const now = Date.now();
    const task = (i: number, goal: string, state: string, reason?: string): string =>
      JSON.stringify({
        task: `t${i.toString(16).padStart(16, '0')}`,
        tab: 1,
        goal,
        state,
        ...(reason === undefined ? {} : { reason }),
        started_at: now - (10 - i) * 60_000,
        at: now - (10 - i) * 60_000 + 1000,
      });
    writeFileSync(
      path.join(dirs.data, 'engine-tasks.jsonl'),
      `${[
        task(1, 'Write the shopping list', 'done'),
        task(2, 'Sort the downloads', 'failed', 'The folder was not granted.'),
        task(3, 'Write the packing list', 'done'),
        task(4, 'Rename the photos', 'stopped'),
      ].join('\n')}\n`,
    );
    app = await launch(dirs.data);
  });

  afterAll(async () => {
    await app.close();
    removeRunValue(dirs.data);
    dirs.cleanup();
  });

  it('copies the pairing code to the clipboard and says so', async () => {
    const b = app.browser;
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    await recordCopies(b);
    await clickTestId(b, 'pairing-copy');
    await untilText(b, 'pairing-copy-said', 'Copied');
    expect(await copied(b)).toEqual([code]);
    await shots(b, '06b-pairing-code-copied');
    await until('Copied to go away', async () => (await textNow(b, 'pairing-copy-said')) === '', 5000);
    await b.$('button=Cancel pairing').click();
  });

  it('opens each section with Ctrl and its number', async () => {
    const b = app.browser;
    await tab(b, 'status');
    await b.keys(['Control', '3']);
    await until('Folders', async () => (await b.$('h1').getText()) === 'Folders');
    expect(await b.execute(() => document.activeElement?.id)).toBe('folders-title');
    await b.keys(['Control', '5']);
    await until('History', async () => (await b.$('h1').getText()) === 'History');
    await b.keys(['Control', '6']);
    await until('Settings', async () => (await b.$('h1').getText()) === 'Settings');
  });

  it('closes the grant panel with Escape, back on its button, and asks before removing a folder', async () => {
    const b = app.browser;
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await byTestId(b, 'grant-panel');
    expect(await b.execute(() => (document.activeElement as HTMLInputElement | null)?.type)).toBe('radio');
    await b.keys('Escape');
    await until('the panel to close', async () => !(await b.$('[data-testid="grant-panel"]').isExisting()));
    expect(await b.execute(() => document.activeElement?.getAttribute('data-testid'))).toBe('pick-folder');

    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await b.$('input[value="read"]').click();
    await clickTestId(b, 'grant');
    await byTestId(b, 'folder-row');
    await recordCopies(b);
    await clickTestId(b, 'folder-copy');
    await untilText(b, 'folder-copy-said', 'Copied');
    expect(fwd((await copied(b)).at(-1) ?? '').toLowerCase()).toBe(fwd(dirs.root).toLowerCase());

    await clickTestId(b, 'remove-folder');
    await byTestId(b, 'remove-confirm');
    await shots(b, '09b-folders-remove-question');
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="remove-confirm"]').isExisting()));
    expect(await b.$$('[data-testid="folder-row"]')).toHaveLength(1);
    await clickTestId(b, 'remove-folder');
    await clickTestId(b, 'remove-confirm-yes');
    await until('no folder', async () => (await b.$$('[data-testid="folder-row"]')).length === 0);
    // What the engine reports is true now, in its words.
    expect((await textOf(b, 'folders-note')).length).toBeGreaterThan(0);
  });

  it('filters the history by words and by state', async () => {
    const b = app.browser;
    await tab(b, 'history');
    await until('4 rows', async () => (await b.$$('[data-testid="history-row"]')).length === 4);
    await (await byTestId(b, 'history-find')).setValue('write list');
    await untilText(b, 'history-count', '2 of 4 tasks, newest first.');
    await shots(b, '24b-history-filter');
    // Emptied the way a person does, so the field reports the change.
    await (await byTestId(b, 'history-find')).click();
    await b.keys(['Control', 'a']);
    await b.keys('Backspace');
    await untilText(b, 'history-count', '4 tasks, newest first.');
    await (await byTestId(b, 'history-state')).selectByAttribute('value', 'failed');
    await untilText(b, 'history-count', '1 of 4 tasks, newest first.');
    expect(await (await byTestId(b, 'history-row')).getText()).toContain('Sort the downloads');
    await clickTestId(b, 'history-clear');
    await untilText(b, 'history-count', '4 tasks, newest first.');
  });

  it('copies the data folder and turns the settings on and off', async () => {
    const b = app.browser;
    await tab(b, 'general');
    await recordCopies(b);
    await clickTestId(b, 'data-dir-copy');
    await untilText(b, 'data-dir-copy-said', 'Copied');
    expect(fwd((await copied(b)).at(-1) ?? '').toLowerCase()).toBe(fwd(dirs.data).toLowerCase());

    expect(runValue(dirs.data)).toBeNull();
    await clickTestId(b, 'start-at-login');
    await until('the Run value', () => runValue(dirs.data) !== null);
    expect(runValue(dirs.data)).toContain('galamay.exe" "--autostart" "--data-dir=');
    expect(await (await byTestId(b, 'start-at-login')).isSelected()).toBe(true);

    await clickTestId(b, 'notify-when-hidden');
    await until('notifications off in the file', () => prefs()['notify_when_hidden'] === false);
    await clickTestId(b, 'start-in-tray');
    await until('start in tray in the file', () => prefs()['start_in_tray'] === true);
    await shots(b, '27d-settings-start-and-notify');

    await clickTestId(b, 'start-at-login');
    await until('the Run value gone', () => runValue(dirs.data) === null);
    await clickTestId(b, 'notify-when-hidden');
    await until('notifications on in the file', () => prefs()['notify_when_hidden'] === true);
  });

  it('warns on every screen while Bypass is on, and keeps only Manual for the next start', async () => {
    const b = app.browser;
    await tab(b, 'settings');
    await clickTestId(b, 'mode-bypass');
    await byTestId(b, 'mode-confirm');
    expect(await textOf(b, 'mode-confirm')).toContain('Bypass lasts until Galamay quits');
    await shots(b, '28c-mode-bypass-question');
    await clickTestId(b, 'mode-confirm-yes');
    await byTestId(b, 'bypass-band');
    for (const t of ['status', 'pairing', 'folders', 'approvals', 'history']) {
      await tab(b, t);
      expect(await textOf(b, 'bypass-band')).toContain('Bypass is on: every change runs without asking.');
    }
    await shots(b, '28d-bypass-band');
    await until('Bypass noted for the next start', () => prefs()['bypass_on'] === true);
    // Bypass is never kept: the engine's record, if any, says Manual.
    const record = path.join(dirs.data, 'engine-mode.json');
    if (existsSync(record)) {
      expect((JSON.parse(readFileSync(record, 'utf8')) as Record<string, unknown>)['mode']).toBe('manual');
    }
  });

  it('stays in the tray when started with Windows and that is the setting', async () => {
    await app.close();
    await until('the app to be gone', () => !appRunning(dirs.data));
    app = await launch(dirs.data, 'light', ['--autostart']);
    const b = app.browser;
    await until('the page', async () => b.$('h1').isExisting());
    await sleep(2000);
    expect(windowShown(dirs.data)).toBe(false);
    await showAgain(dirs.data);
    expect(windowShown(dirs.data)).toBe(true);
    // Bypass did not outlive the last run, and the window says so once.
    await byTestId(b, 'bypass-ended');
    expect(await b.$('[data-testid="bypass-band"]').isExisting()).toBe(false);
    expect(prefs()['bypass_on']).toBe(false);
    await shots(b, '28e-bypass-ended');
    await clickTestId(b, 'bypass-ended-dismiss');
    await until('the notice to go', async () => !(await b.$('[data-testid="bypass-ended"]').isExisting()));
  });

  it('shows the window when started any other way', async () => {
    await app.close();
    await until('the app to be gone', () => !appRunning(dirs.data));
    app = await launch(dirs.data);
    await until('the window', () => windowShown(dirs.data));
    expect(await app.browser.$('[data-testid="bypass-ended"]').isExisting()).toBe(false);
    await tab(app.browser, 'approvals');
    expect(await textOf(app.browser, 'mode-line')).toContain('Approval mode: Manual.');
  });
});

describe('Commands, processes, About and Help', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  let ext: Extension;
  let linkKey: Uint8Array = new Uint8Array(0);
  let port = 0;
  const at = (rel: string): string => `${fwd(dirs.root)}/${rel}`;
  // A program that is not in a sensitive place and runs without a shell: a copy
  // of the Node.js running these tests, so no screenshot shows a home folder.
  const NODE = nodeCopy(dirs.root);

  async function chat(tabId: number, goal: string): Promise<void> {
    await ext.chatReady(tabId);
    ext.user(tabId, goal);
  }

  beforeAll(async () => {
    app = await launch(dirs.data);
    b = app.browser;
    port = await enginePort(b);
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    const pairing = await Extension.connect(port);
    linkKey = await pairing.pairExchange(code);
    await pairing.hello(linkKey);
    await pairing.close();
    ext = await Extension.connect(port);
    await ext.hello(linkKey);
    await byTestId(b, 'paired');
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await b.$('input[value="read_write"]').click();
    await clickTestId(b, 'grant');
    await byTestId(b, 'folder-row');
  });

  afterAll(async () => {
    await ext.close().catch(() => undefined);
    await app.close();
    dirs.cleanup();
  });

  it('shows the start of a new file before it is written', async () => {
    await chat(1, 'Write the notes');
    ext.calls(1, 1, [{ id: 'w1', tool: 'fs.write', args: { path: at('notes.txt'), content: 'first line\nsecond line' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Write the notes');
    const content = await g.$('[data-testid="content-preview"]');
    await content.waitForExist({ timeout: WAIT });
    expect(await content.getText()).toContain('The start of the new file');
    expect(await content.getText()).toContain('first line');
    await shots(b, '29-approvals-new-file-content');
    await answer(b, g, 'w1', 'allow');
    expect(await ext.deliverNext(1)).toContain('status=ok');
    ext.send({ type: 'assistant_done', tab: 1, chat: 'chat1', turn: 2, text: 'Done.', complete: true });
  });

  it('turns commands on for a folder only after asking', async () => {
    await tab(b, 'folders');
    const box = await byTestId(b, 'commands-switch');
    expect(await box.isSelected()).toBe(false);
    await box.click();
    await byTestId(b, 'commands-on-confirm');
    expect(await box.isSelected()).toBe(false);
    await shots(b, '30-folders-commands-question');
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="commands-on-confirm"]').isExisting()));
    expect(await (await byTestId(b, 'commands-switch')).isSelected()).toBe(false);
    await clickTestId(b, 'commands-switch');
    await clickTestId(b, 'commands-on-confirm-yes');
    await until('commands to be on', async () => (await byTestId(b, 'commands-switch')).isSelected());
  });

  it('asks before a command, with all of it, and shows its process and live output', async () => {
    await chat(2, 'Start the server');
    ext.calls(2, 1, [
      {
        id: 'r1',
        tool: 'proc.run',
        args: {
          program: NODE,
          args: ['-e', "console.log('ready');setInterval(()=>console.log('tick'),300)"],
          cwd: fwd(dirs.root),
          background: true,
          wait_secs: 1,
          limit_secs: 600,
        },
      },
    ]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Start the server');
    await (await g.$('[data-testid="command-call"]')).waitForExist({ timeout: WAIT });
    expect(await (await g.$('[data-testid="command-call"]')).getText()).toContain('Run a command.');
    expect(await (await g.$('[data-testid="command-warning"]')).getText()).toBe(
      'Commands are not limited to your granted folders, can use the network, and cannot be undone by Galamay.',
    );
    expect((await (await g.$('[data-testid="command-line"]')).getText()).toLowerCase()).toContain('node');
    expect(await (await g.$('[data-testid="command-args"]')).getText()).toContain('-e');
    expect(await g.$('[data-testid="remember-task"]').isExisting()).toBe(false);
    await shots(b, '31-approvals-command');
    await answer(b, g, 'r1', 'allow');
    await ext.deliverNext(2);

    await tab(b, 'processes');
    const row = await byTestId(b, 'process-row');
    await until('it to run', async () => (await row.getAttribute('data-running')) === 'true');
    expect(await textOf(b, 'menu-running')).toBe('1');
    await row.$('.row-btn').click();
    await until('its output', async () => {
      const out = await b.$('[data-testid="output-lines"]');
      return (await out.isExisting()) && (await out.getText()).includes('ready');
    });
    expect(await textOf(b, 'process-allowed-by')).toBe('You allowed this.');
    await shots(b, '32-processes-output');
  });

  it('asks before quitting while it runs, and Cancel keeps Galamay and the process', async () => {
    await tab(b, 'general');
    await clickTestId(b, 'close-window-quit');
    await sleep(300);
    closeWindowLikeUser(dirs.data);
    await byTestId(b, 'quit-notice');
    expect(await textOf(b, 'quit-running')).toBe('1 process started by the AI is still running. Quitting Galamay stops them.');
    expect(await b.execute(() => document.activeElement?.getAttribute('data-testid'))).toBe('quit-cancel');
    await shots(b, '33-quit-question');
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="quit-notice"]').isExisting()));
    expect(appRunning(dirs.data)).toBe(true);
    await clickTestId(b, 'close-window-ask');
  });

  it('stops the process only after asking', async () => {
    await tab(b, 'processes');
    const row = await byTestId(b, 'process-row');
    if (!(await b.$('[data-testid="process-detail"]').isExisting())) await row.$('.row-btn').click();
    await clickTestId(b, 'process-tell');
    await (await byTestId(b, 'process-tell-form')).scrollIntoView({ block: 'center' });
    await shots(b, '32b-processes-tell');
    await clickTestId(b, 'process-stop');
    await byTestId(b, 'process-stop-confirm');
    await clickTestId(b, 'process-stop-confirm-yes');
    await until('it to stop', async () => (await row.getAttribute('data-running')) === 'false');
    await until('the menu to say nothing runs', async () => !(await b.$('[data-testid="menu-running"]').isExisting()));
  });

  it('lists the command in History as something that cannot be undone', async () => {
    await tab(b, 'history');
    const r = await rowFor(b, 'Start the server');
    await r.$('.row-btn').click();
    await untilText(b, 'step-no-undo', 'Cannot be undone');
  });

  it('still counts the time of a call that was running when the window loaded again', async () => {
    await chat(5, 'Wait for the build');
    ext.calls(5, 1, [
      { id: 'w1', tool: 'proc.run', args: { program: NODE, args: ['-e', 'setTimeout(()=>{},15000)'], cwd: fwd(dirs.root), wait_secs: 60 } },
    ]);
    await tab(b, 'approvals');
    await answer(b, await groupFor(b, 'Wait for the build'), 'w1', 'allow');
    await tab(b, 'status');
    await byTestId(b, 'live-elapsed');
    // A command waiting in the foreground says how long Galamay still waits for it.
    const LEFT = /^Galamay stops waiting for it in (?:(\d+) min )?(\d+) s$/u;
    const seconds = (t: string): number => {
      const m = LEFT.exec(t);
      return m ? Number(m[1] ?? 0) * 60 + Number(m[2]) : -1;
    };
    await until('the time left', async () => seconds(await textOf(b, 'live-left')) > 0);
    expect(seconds(await textOf(b, 'live-left'))).toBeLessThanOrEqual(60);
    // The window starts over: no card event tells it of the call, the snapshot does.
    await b.refresh();
    await tab(b, 'status');
    const call = await byTestId(b, 'live-call');
    expect(await call.getAttribute('data-call')).toBe('w1');
    expect(await textOf(b, 'live-elapsed')).toMatch(/^running for \d/u);
    expect(seconds(await textOf(b, 'live-left'))).toBeGreaterThan(0);
    // Five more minutes from the Processes screen: the live line counts to the new end.
    await tab(b, 'processes');
    // The one that runs comes first; the one stopped earlier is below it.
    await until('the process rows', async () => (await b.$$('[data-testid="process-row"]')).length > 0);
    const proc = (await b.$$('[data-testid="process-row"]'))[0];
    if (!proc) throw new Error('no process row');
    if (!(await b.$('[data-testid="process-more-time"]').isExisting())) await proc.$('.row-btn').click();
    await clickTestId(b, 'process-more-time');
    await tab(b, 'status');
    await until('the new end', async () => seconds(await textOf(b, 'live-left')) > 240);
    await ext.deliverNext(5);
    await until('the call to end', async () => !(await b.$('[data-testid="live-call"]').isExisting()));
    ext.send({ type: 'assistant_done', tab: 5, chat: 'chat5', turn: 2, text: 'Done.', complete: true });
  });

  it('turns commands off at once when nothing runs there', async () => {
    await tab(b, 'folders');
    await clickTestId(b, 'commands-switch');
    await until('commands to be off', async () => !(await (await byTestId(b, 'commands-switch')).isSelected()));
    expect(await b.$('[data-testid="commands-off-confirm"]').isExisting()).toBe(false);
  });

  it('keeps the settings for commands with the engine', async () => {
    await tab(b, 'commands');
    await clickTestId(b, 'on-quit-leave');
    await until('the setting to be kept', () => {
      const f = path.join(dirs.data, 'process-settings.json');
      return existsSync(f) && readFileSync(f, 'utf8').includes('leave_running');
    });
    await (await byTestId(b, 'commands-settings')).scrollIntoView({ block: 'start' });
    await shots(b, '34-settings-commands');
    await clickTestId(b, 'on-quit-stop');
    await clickTestId(b, 'clear-logs');
    await clickTestId(b, 'clear-logs-confirm-yes');
    await byTestId(b, 'commands-settings-note');
  });

  it('opens Processes, Help and About with Ctrl and their numbers', async () => {
    await b.keys(['Control', '7']);
    await byTestId(b, 'process-list');
    await b.keys(['Control', '8']);
    await until('Help', async () => (await b.$('#help-title').isExisting()));
    await shots(b, '35-help');
    await b.keys(['Control', '9']);
    await until('About', async () => (await b.$('#about-title').isExisting()));
    expect(await textOf(b, 'about-version')).toMatch(/^\d+\.\d+\.\d+/);
    expect(await b.$('main').getText()).toContain('Developed by VoxDroid');
    await shots(b, '36-about');
  });
});

/** A small tool server for the tests: newline-delimited JSON-RPC on stdio, one tool. */
const ECHO_SERVER = `
const rl = require('node:readline').createInterface({ input: process.stdin });
const send = (m) => process.stdout.write(JSON.stringify(m) + '\\n');
rl.on('line', (line) => {
  let m;
  try { m = JSON.parse(line); } catch { return; }
  if (m.id === undefined) return;
  if (m.method === 'initialize') {
    send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: 'Echo test server', version: '1.0.0' } } });
  } else if (m.method === 'tools/list') {
    send({ jsonrpc: '2.0', id: m.id, result: { tools: [{ name: 'echo', description: 'Says the text back. <b>not bold</b>', inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] } }] } });
  } else if (m.method === 'tools/call') {
    send({ jsonrpc: '2.0', id: m.id, result: { content: [{ type: 'text', text: 'echo: ' + m.params.arguments.text }] } });
  } else {
    send({ jsonrpc: '2.0', id: m.id, error: { code: -32601, message: 'unknown method' } });
  }
});
`;

describe('Tool servers and attachments', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  let ext: Extension;
  let port = 0;
  const NODE = nodeCopy(dirs.root);
  let script = '';

  async function fill(id: string, value: string): Promise<void> {
    await (await byTestId(b, id)).setValue(value);
  }

  beforeAll(async () => {
    script = path.join(dirs.root, 'echo-server.cjs');
    mkdirSync(dirs.root, { recursive: true });
    writeFileSync(script, ECHO_SERVER);
    app = await launch(dirs.data);
    b = app.browser;
    port = await enginePort(b);
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    const pairing = await Extension.connect(port);
    const key = await pairing.pairExchange(code);
    await pairing.hello(key);
    await pairing.close();
    ext = await Extension.connect(port);
    await ext.hello(key);
    await byTestId(b, 'paired');
  });

  afterAll(async () => {
    await ext.close().catch(() => undefined);
    await app.close();
    dirs.cleanup();
  });

  /** Opens an empty form for a new server, whatever an earlier test left open. */
  async function openServerForm(): Promise<void> {
    const cancel = await b.$('[data-testid="server-cancel"]');
    if (await cancel.isExisting()) await cancel.click();
    await clickTestId(b, 'server-add');
  }

  it('adds a program as a tool server only after saying it starts with your rights, then connects', async () => {
    await tab(b, 'servers');
    await byTestId(b, 'servers-empty');
    await clickTestId(b, 'server-add');
    await fill('server-name', 'echo');
    await fill('server-program', NODE);
    await fill('server-args', fwd(script));
    await clickTestId(b, 'server-save');
    expect(await textOf(b, 'server-start-sentence')).toBe('Galamay will start this program with your rights each time it runs.');
    await shots(b, '37-servers-start-question');
    await clickTestId(b, 'server-start-confirm-yes');
    await until('it to connect', async () => {
      const r = await b.$('[data-testid="server-row"]');
      return (await r.isExisting()) && (await r.getAttribute('data-state')) === 'ready';
    });
    expect(await textOf(b, 'server-tool-count')).toBe('1 tool');
    await clickTestId(b, 'server-tools-toggle');
    expect(await textOf(b, 'server-tool')).toContain('The server says: Says the text back. <b>not bold</b>');
    await shots(b, '38-servers-list');
  });

  it("asks before allowing a tool without asking, and Cancel keeps it asking", async () => {
    await clickTestId(b, 'tool-allow');
    expect(await textOf(b, 'tool-allow-confirm')).toContain('not limited to your folders and cannot be undone');
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="tool-allow-confirm"]').isExisting()));
    expect(await (await byTestId(b, 'tool-allow')).isSelected()).toBe(false);
  });

  it("asks for a server tool's call with the server, the tool and every argument", async () => {
    await ext.chatReady(1);
    ext.user(1, 'Echo something');
    ext.calls(1, 1, [{ id: 'x1', tool: 'mcp.echo.echo', args: { text: 'hello there' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Echo something');
    await (await g.$('[data-testid="external-call"]')).waitForExist({ timeout: WAIT });
    expect(await (await g.$('[data-testid="external-warning"]')).getText()).toBe(
      'This tool comes from a program Galamay does not control. Galamay cannot limit it to your folders or undo it.',
    );
    expect(await (await g.$('[data-testid="external-server"]')).getText()).toBe('echo');
    expect(await (await g.$('[data-testid="external-tool"]')).getText()).toBe('echo');
    expect(await (await g.$('[data-testid="external-arguments"]')).getText()).toContain('hello there');
    expect(await g.$('[data-testid="remember-task"]').isExisting()).toBe(false);
    await shots(b, '39-approvals-server-tool');
    await answer(b, g, 'x1', 'allow');
    expect(await ext.deliverNext(1)).toContain('echo: hello there');
  });

  it('finds a program typed by name alone, shows where it is and fills it in only when accepted', async () => {
    await tab(b, 'servers');
    await openServerForm();
    await fill('server-name', 'found');
    // Not a name of any program: said plainly, and the field stays as typed.
    await fill('server-program', 'galamay-no-such-program-here');
    await clickTestId(b, 'server-find-it');
    expect(await textOf(b, 'server-not-found')).toBe(
      'No program named galamay-no-such-program-here was found in the folders of PATH. Type its full path.',
    );
    expect(await (await byTestId(b, 'server-program')).getValue()).toBe('galamay-no-such-program-here');
    // The command prompt is part of Windows, so where it is says nothing about who runs the test.
    await fill('server-program', 'cmd');
    await clickTestId(b, 'server-find-it');
    const found = (await textOf(b, 'server-found')).replace(/\s+/gu, ' ');
    expect(found).toMatch(/^cmd was found here: [A-Z]:.*cmd\.exe$/iu);
    expect(await (await byTestId(b, 'server-program')).getValue()).toBe('cmd');
    expect(await b.$('[data-testid="server-start-sentence"]').isExisting()).toBe(false);
    await (await byTestId(b, 'server-program')).scrollIntoView({ block: 'center' });
    await shots(b, '39b-servers-program-found');
    await clickTestId(b, 'server-found-use');
    const filled = await (await byTestId(b, 'server-program')).getValue();
    // The whole path is in the field; on screen a long path may be shown shortened.
    expect(filled).toMatch(/^[A-Z]:.*cmd\.exe$/iu);
    expect(filled).not.toBe('cmd');
    expect(await b.$('[data-testid="server-find"]').isExisting()).toBe(false);
    // Nothing was saved: no server of that name is listed.
    await clickTestId(b, 'server-cancel');
    expect(await b.$('[data-testid="server-row"][data-name="found"]').isExisting()).toBe(false);
  });

  it('shows a server that cannot start as failed, with its reason and Try again', async () => {
    await tab(b, 'servers');
    await openServerForm();
    await fill('server-name', 'missing');
    await fill('server-program', `${fwd(dirs.root)}/no-such-server.exe`);
    await clickTestId(b, 'server-save');
    await clickTestId(b, 'server-start-confirm-yes');
    await until('it to fail', async () => {
      const r = await b.$('[data-testid="server-row"][data-name="missing"]');
      return (await r.isExisting()) && (await r.getAttribute('data-state')) === 'failed';
    });
    const row = await b.$('[data-testid="server-row"][data-name="missing"]');
    expect(await (await row.$('[data-testid="server-state"]')).getText()).toMatch(/^Failed: ./u);
    expect(await row.$('[data-testid="server-retry"]').isExisting()).toBe(true);
    await shots(b, '40-servers-failed');
    await (await row.$('[data-testid="server-remove"]')).click();
    await clickTestId(b, 'server-remove-confirm-yes');
    await until('it to go', async () => !(await b.$('[data-testid="server-row"][data-name="missing"]').isExisting()));
  });

  it('keeps the attachment settings with the engine', async () => {
    await tab(b, 'privacy');
    expect(await (await byTestId(b, 'long-results-as-file')).isSelected()).toBe(false);
    expect(await (await byTestId(b, 'ai-attachments')).isSelected()).toBe(true);
    await clickTestId(b, 'long-results-as-file');
    await until('the setting to be kept', () => {
      const f = path.join(dirs.data, 'attachment-settings.json');
      return existsSync(f) && /"long_results_as_file":\s*true/u.test(readFileSync(f, 'utf8'));
    });
    await (await byTestId(b, 'attachment-settings')).scrollIntoView({ block: 'start' });
    await shots(b, '41-settings-attachments');
    await clickTestId(b, 'long-results-as-file');
  });
});

describe('Chats on several sites, the paired browser and the task list', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  let ext: Extension;
  let port = 0;
  const at = (rel: string): string => `${fwd(dirs.root)}/${rel}`;
  const GROK = { provider: 'grok', name: 'Grok', title: 'Fix the importer' };
  const GEMINI = { provider: 'gemini', name: 'Gemini', title: 'Plan the release' };

  beforeAll(async () => {
    app = await launch(dirs.data);
    b = app.browser;
    port = await enginePort(b);
    await tab(b, 'pairing');
    await clickTestId(b, 'start-pairing');
    const code = (await textOf(b, 'pairing-code')).replace(/\D/g, '');
    const pairing = await Extension.connect(port);
    const linkKey = await pairing.pairExchange(code);
    await pairing.hello(linkKey);
    await pairing.close();
    ext = await Extension.connect(port);
    await ext.hello(linkKey, { browser: 'Chrome', browser_version: '131', platform: 'Windows' });
    await byTestId(b, 'paired');
    await tab(b, 'folders');
    await (await byTestId(b, 'typed-path')).setValue(fwd(dirs.root));
    await clickTestId(b, 'typed-next');
    await b.$('input[value="read_write"]').click();
    await clickTestId(b, 'grant');
    await byTestId(b, 'folder-row');
  });

  afterAll(async () => {
    await ext.close().catch(() => undefined);
    await app.close();
    dirs.cleanup();
  });

  it('shows which browser is paired and since when, and takes, shows and clears a name for it', async () => {
    await tab(b, 'pairing');
    await untilText(b, 'pairing-browser', 'Chrome 131 on Windows');
    expect(await textOf(b, 'pairing-ext-version')).toBe('0.1.0-test');
    expect(await textOf(b, 'pairing-paired-at')).toMatch(/^(Today|Yesterday) /);
    expect(await textOf(b, 'pairing-last-connected')).toMatch(/^(Today|Yesterday) /);
    expect(await textOf(b, 'pairing-name-value')).toBe('No name given');

    await clickTestId(b, 'pairing-rename');
    await (await byTestId(b, 'pairing-name-input')).setValue('a'.repeat(41));
    await clickTestId(b, 'pairing-name-save');
    expect(await textOf(b, 'pairing-name-error')).toContain('A name can have at most 40 characters; this one has 41.');
    await (await byTestId(b, 'pairing-name-input')).click();
    await b.keys(['Control', 'a']);
    await b.keys('Backspace');
    await (await byTestId(b, 'pairing-name-input')).setValue('Work laptop');
    await clickTestId(b, 'pairing-name-save');
    await untilText(b, 'pairing-name-value', 'Work laptop');
    await shots(b, '42-pairing-details');

    // The name is the engine's: it is in the pairing record, and Status reads it from there.
    await tab(b, 'status');
    await openDetails(b);
    await untilText(b, 'status-paired-with', 'Paired with Work laptop');
    await tab(b, 'pairing');
    await clickTestId(b, 'pairing-name-clear');
    await untilText(b, 'pairing-name-value', 'No name given');
    await tab(b, 'status');
    await openDetails(b);
    await untilText(b, 'status-paired-with', 'Paired with the extension in Chrome 131 on Windows');
  });

  it("keeps two chats on two sites apart on Status, each with its task and its AI's task list", async () => {
    await ext.chatReady(1, GROK);
    ext.user(1, 'Fix the date column');
    ext.calls(1, 1, [
      {
        id: 'w1',
        tool: 'todo.write',
        args: {
          items: [
            { text: 'Read the importer', status: 'done' },
            { text: 'Fix the date column', status: 'doing' },
            { text: 'Run the tests', status: 'todo' },
          ],
        },
      },
    ]);
    await ext.deliverNext(1);
    ext.calls(1, 2, [{ id: 'c1', tool: 'fs.write', args: { path: at('importer.txt'), content: 'fixed' } }]);
    await ext.chatReady(2, GEMINI);
    ext.user(2, 'Write the release notes');
    ext.calls(2, 1, [{ id: 'c2', tool: 'fs.write', args: { path: at('release-notes.txt'), content: 'notes' } }]);

    await tab(b, 'status');
    await until('two chats', async () => (await b.$$('[data-testid="live-chat"]')).length === 2);
    expect(await textOf(b, 'live-chats-count')).toBe('2 chats are working at the same time. Each is listed with its own tasks.');
    const texts: string[] = [];
    for (const c of await b.$$('[data-testid="live-chat"]')) texts.push(await c.getText());
    const grok = texts.find((t) => t.includes('Grok: Fix the importer')) ?? '';
    const gemini = texts.find((t) => t.includes('Gemini: Plan the release')) ?? '';
    expect(grok).toContain('Fix the date column');
    expect(grok).not.toContain('Write the release notes');
    expect(grok).toContain("The AI's task list for this chat");
    expect(grok).toContain('Run the tests');
    expect(gemini).toContain('Write the release notes');
    expect(gemini).not.toContain("The AI's task list for this chat");
    const statuses: (string | null)[] = [];
    for (const i of await b.$$('[data-testid="todo-item"]')) statuses.push(await i.getAttribute('data-status'));
    expect(statuses).toEqual(['done', 'doing', 'todo']);
    expect(await (await byTestId(b, 'todo-list')).$$('input, button, select, textarea')).toHaveLength(0);
    for (const c of await b.$$('[data-testid="live-chat"]')) {
      await c.scrollIntoView({ block: 'start' });
      break;
    }
    await shots(b, '43-status-two-chats');
  });

  it('keeps the prompts the user writes, with a few to start from', async () => {
    await tab(b, 'skills');
    await until('the starting prompts', async () => (await b.$$('[data-testid="prompt-row"]')).length === 5);
    await (await byTestId(b, 'prompts')).scrollIntoView({ block: 'start' });
    await shots(b, '43c-prompts');
    await clickTestId(b, 'prompt-add');
    await (await byTestId(b, 'prompt-name')).setValue('/notes');
    await (await byTestId(b, 'prompt-text')).setValue('Write the release notes for {input}.');
    await (await byTestId(b, 'prompt-form')).scrollIntoView({ block: 'center' });
    await shots(b, '43d-prompts-form');
    await clickTestId(b, 'prompt-save');
    await until('the new prompt', async () => (await b.$$('[data-testid="prompt-row"]')).length === 6);
    await tab(b, 'status');
    await tab(b, 'skills');
    await until('it is kept', async () => await b.$('[data-testid="prompt-row"][data-name="notes"]').isExisting());
    await clickTestId(b, 'my-command-add');
    await (await byTestId(b, 'my-command-name')).setValue('test');
    await (await byTestId(b, 'my-command-description')).setValue('Runs one test file');
    await (await byTestId(b, 'my-command-program')).setValue('cargo');
    await (await byTestId(b, 'my-command-args')).setValue('test\n--test\n{file}');
    await (await byTestId(b, 'my-command-cwd')).setValue(fwd(dirs.root));
    await (await byTestId(b, 'my-command-form')).scrollIntoView({ block: 'center' });
    await shots(b, '43e-commands-form');
    await clickTestId(b, 'my-command-save');
    await byTestId(b, 'my-command-row');
    await (await byTestId(b, 'my-commands')).scrollIntoView({ block: 'center' });
    await shots(b, '43f-commands');
    await until('the starting roles', async () => (await b.$$('[data-testid="role-row"]')).length === 3);
    await (await byTestId(b, 'roles')).scrollIntoView({ block: 'start' });
    await shots(b, '43g-roles');
    await clickTestId(b, 'role-add');
    await (await byTestId(b, 'role-name')).setValue('Tester');
    await clickTestId(b, 'role-tools-web');
    await (await byTestId(b, 'role-words')).setValue('Only run the tests and tell me what fails.');
    await (await byTestId(b, 'role-form')).scrollIntoView({ block: 'center' });
    await shots(b, '43h-roles-form');
    await clickTestId(b, 'role-save');
    await until('the new role', async () => (await b.$$('[data-testid="role-row"]')).length === 4);
    await tab(b, 'status');
  });

  it('gives a chat a role in one step, and takes it away', async () => {
    const row = b.$('//*[@data-testid="chat-access-row"][contains(., "Grok")]');
    const pick = row.$('[data-testid="chat-role"]');
    await pick.selectByVisibleText('Writer');
    await until('the level of the role', async () => (await row.getAttribute('data-level')) === 'read_write');
    expect(await row.$('[data-testid="chat-tools-line"]').getText()).toBe('Tools off: Commands, Tool servers, Databases');
    await row.scrollIntoView({ block: 'center' });
    await shots(b, '43i-chat-role');
    await pick.selectByVisibleText('No role');
    await until('the level of new chats', async () => (await row.getAttribute('data-level')) === 'full');
    expect(await row.$('[data-testid="chat-tools-line"]').getText()).toBe('Tools: all on');
  });

  it('switches a group of tools off in one chat only, and a call of it is refused there', async () => {
    const row = b.$('//*[@data-testid="chat-access-row"][contains(., "Grok")]');
    await row.$('[data-testid="chat-tools-line"]').click();
    const box = row.$('[data-testid="chat-tools-git"]');
    expect(await box.isSelected()).toBe(true);
    await box.click();
    await until('Git off', async () => (await row.$('[data-testid="chat-tools-line"]').getText()) === 'Tools off: Git');
    const other = b.$('//*[@data-testid="chat-access-row"][contains(., "Gemini")]');
    expect(await other.$('[data-testid="chat-tools-line"]').getText()).toBe('Tools: all on');
    await row.scrollIntoView({ block: 'start' });
    await shots(b, '43b-chat-tools');
    await box.click();
    await until('Git on', async () => (await row.$('[data-testid="chat-tools-line"]').getText()) === 'Tools: all on');
    await row.$('[data-testid="chat-tools-line"]').click();
  });

  it('names the site and the chat of each request on Approvals', async () => {
    await tab(b, 'approvals');
    const first = await groupFor(b, 'Fix the date column');
    expect(await (await first.$('[data-testid="approval-chat"]')).getText()).toContain('Grok: Fix the importer');
    const second = await groupFor(b, 'Write the release notes');
    expect(await (await second.$('[data-testid="approval-chat"]')).getText()).toContain('Gemini: Plan the release');
    await b.execute(() => document.querySelector('main')?.scrollTo({ top: 0 }));
    await shots(b, '44-approvals-two-chats');

    await answer(b, first, 'c1', 'allow');
    await ext.deliverNext(1);
    ext.send({ type: 'assistant_done', tab: 1, chat: 'chat1', turn: 3, text: 'Done.', complete: true });
    await answer(b, await groupFor(b, 'Write the release notes'), 'c2', 'allow');
    await ext.deliverNext(2);
    ext.send({ type: 'assistant_done', tab: 2, chat: 'chat2', turn: 2, text: 'Done.', complete: true });
    await byTestId(b, 'no-approvals');
  });

  it('shows each task in History with its chat, filters by site, and opens a task with its chat and task list', async () => {
    await tab(b, 'history');
    await until('2 rows', async () => (await b.$$('[data-testid="history-row"]')).length === 2);
    expect(await (await rowFor(b, 'Fix the date column')).getText()).toContain('Grok: Fix the importer');
    expect(await (await rowFor(b, 'Write the release notes')).getText()).toContain('Gemini: Plan the release');
    await (await byTestId(b, 'history-site')).selectByAttribute('value', 'grok');
    await untilText(b, 'history-count', '1 of 2 tasks, newest first.');
    const row = await byTestId(b, 'history-row');
    expect(await row.getText()).toContain('Fix the date column');
    await row.$('.row-btn').click();
    expect(await textOf(b, 'task-chat')).toContain('Grok: Fix the importer');
    expect(await (await byTestId(b, 'task-detail')).$$('[data-testid="todo-item"]')).toHaveLength(3);
    await shots(b, '45-history-site-filter');
    await clickTestId(b, 'history-clear');
    await untilText(b, 'history-count', '2 tasks, newest first.');
  });

  it("cuts a long chat title and keeps all of it in the tooltip, and shows a page's markup as text", async () => {
    const long = `<b>Importer</b> ${'and more of the same title '.repeat(3).trim()}`;
    await ext.chatReady(3, { provider: 'grok', name: 'Grok', title: long });
    ext.user(3, 'Check the long title');
    ext.calls(3, 1, [{ id: 'c3', tool: 'fs.write', args: { path: at('long.txt'), content: 'x' } }]);
    await tab(b, 'approvals');
    const g = await groupFor(b, 'Check the long title');
    const name = await g.$('[data-testid="chat-name"]');
    expect(await name.getAttribute('title')).toBe(`Grok: ${long}`);
    expect(await name.getAttribute('data-cut')).toBe('true');
    expect(await name.getText()).toContain('Grok: <b>Importer</b>');
    expect(await g.$('[data-testid="chat-name"] b').isExisting()).toBe(false);
    await answer(b, g, 'c3', 'deny');
    await ext.deliverNext(3);
    ext.send({ type: 'assistant_done', tab: 3, chat: 'chat3', turn: 2, text: 'Done.', complete: true });
    await byTestId(b, 'no-approvals');
  });

  it("says what Galamay is doing for a task, and a chat's new title reaches the request on screen", async () => {
    await ext.chatReady(4, { provider: 'grok', name: 'Grok', title: 'New chat' });
    ext.user(4, 'Write the summary');
    ext.calls(4, 1, [{ id: 'c4', tool: 'fs.write', args: { path: at('summary.txt'), content: 'x' } }]);
    await tab(b, 'status');
    const line = await byTestId(b, 'live-line');
    await until('the activity of a waiting task', async () => (await line.getAttribute('data-kind')) === 'waiting_approval');
    expect((await textOf(b, 'live-activity')).length).toBeGreaterThan(10);
    expect(await b.$('[data-testid="live-spinner"]').isExisting()).toBe(false);
    await shots(b, '46-status-live-line');

    await tab(b, 'approvals');
    const g = await groupFor(b, 'Write the summary');
    expect(await (await g.$('[data-testid="approval-chat"]')).getText()).toContain('Grok: New chat');
    await armed(g, 'c4', 'allow');
    // The page names the chat after its first message, while the request is on screen.
    ext.send({ type: 'chat_title', tab: 4, chat: 'chat4', title: 'Summary of the quarter' });
    await until('the new title on the request', async () =>
      (await (await (await groupFor(b, 'Write the summary')).$('[data-testid="approval-chat"]')).getText()).includes('Grok: Summary of the quarter'),
    );
    expect(await b.$('[data-testid="withdrawn"]').isExisting()).toBe(false);
    // The same request is still the one waiting: it is answered as it was shown.
    await answer(b, await groupFor(b, 'Write the summary'), 'c4', 'allow');
    await ext.deliverNext(4);
    await until('the file', () => existsSync(path.join(dirs.root, 'summary.txt')));
    ext.send({ type: 'assistant_done', tab: 4, chat: 'chat4', turn: 2, text: 'Done.', complete: true });
    await byTestId(b, 'no-approvals');
    await tab(b, 'history');
    expect(await (await rowFor(b, 'Write the summary')).getText()).toContain('Grok: Summary of the quarter');
  });

  it("checks a chat's page, and says on Status when it does not look the way Galamay expects", async () => {
    const WARNING = "This site's page does not look the way Galamay expects. Sending or reading may fail until Galamay is updated.";
    await ext.chatReady(5, { provider: 'grok', name: 'Grok', title: 'Check the page' });
    ext.user(5, 'Write the page check');
    ext.calls(5, 1, [{ id: 'c5', tool: 'fs.write', args: { path: at('page-check.txt'), content: 'x' } }]);
    await tab(b, 'status');
    const chatBlock = async (): Promise<WebdriverIO.Element> => {
      const end = Date.now() + WAIT;
      for (;;) {
        for (const c of await b.$$('[data-testid="live-chat"]')) {
          if ((await c.getText()).includes('Check the page')) return c;
        }
        if (Date.now() > end) throw new Error('no chat block for the page check');
        await sleep(100);
      }
    };
    // Nothing is said while nothing is known.
    expect(await (await chatBlock()).$('[data-testid="site-check"]').isExisting()).toBe(false);

    // The opened task offers the check, and the page does not look as expected.
    await tab(b, 'history');
    await (await rowFor(b, 'Write the page check')).$('.row-btn').click();
    expect(await textOf(b, 'site-check-run')).toBe("Check this site's page");
    expect(await b.$('[data-testid="site-check-warning"]').isExisting()).toBe(false);
    let answered = ext.answerProbe(5, false);
    await clickTestId(b, 'site-check-run');
    await answered;
    await untilText(b, 'site-check-warning', WARNING);
    expect(await textOf(b, 'site-check-run')).toBe('Check again');

    // The warning is one quiet line under the chat's name on Status, from the engine's event.
    await tab(b, 'status');
    await until('the warning under the chat', async () => (await (await chatBlock()).$('[data-testid="site-check-warning"]').isExisting()));
    expect(await (await (await chatBlock()).$('[data-testid="site-check-warning"]')).getText()).toBe(WARNING);
    // The page left was scrolled: the tag still hangs beside the headline, not over what is under it.
    await until('the tag beside the headline', () =>
      b.execute(() => {
        const tag = document.querySelector('[data-testid="stage"] .tag');
        const hero = document.querySelector('[data-hero]');
        return tag !== null && hero !== null && tag.getBoundingClientRect().height > 0 && tag.getBoundingClientRect().bottom <= hero.getBoundingClientRect().bottom + 8;
      }),
    );
    await (await chatBlock()).scrollIntoView({ block: 'start' });
    await shots(b, '47-status-site-check');

    // Still wrong: the warning stays and nothing says the page is fine.
    answered = ext.answerProbe(5, false);
    await clickTestId(b, 'site-check-run');
    await answered;
    await sleep(500);
    expect(await b.$('[data-testid="site-check-answer"]').isExisting()).toBe(false);
    expect(await textOf(b, 'site-check-warning')).toBe(WARNING);

    // No answer from the browser: the question is read and left unanswered.
    await clickTestId(b, 'site-check-run');
    await ext.expect('the probe', (x) => x['type'] === 'probe' && x['tab'] === 5);
    await untilText(b, 'site-check-answer', "The browser did not answer. Is the chat's tab still open?");

    // The page is as expected again.
    answered = ext.answerProbe(5, true);
    await clickTestId(b, 'site-check-run');
    await answered;
    await untilText(b, 'site-check-answer', 'Checked just now: the page looks as expected.');
    expect(await b.$('[data-testid="site-check-warning"]').isExisting()).toBe(false);
    await shots(b, '47b-status-site-check-fine');

    await tab(b, 'approvals');
    await answer(b, await groupFor(b, 'Write the page check'), 'c5', 'deny');
    await ext.deliverNext(5);
    ext.send({ type: 'assistant_done', tab: 5, chat: 'chat5', turn: 2, text: 'Done.', complete: true });
    await byTestId(b, 'no-approvals');
  });

  it('draws a choice of one round and a check box square', async () => {
    await tab(b, 'general');
    const radius = (id: string): Promise<string> =>
      b.execute((testid: string) => {
        const el = document.querySelector(`[data-testid="${testid}"]`);
        return el ? getComputedStyle(el).borderTopLeftRadius : '';
      }, id);
    await byTestId(b, 'close-window-ask');
    expect(await radius('close-window-ask')).toBe('50%');
    expect(await (await byTestId(b, 'close-window-ask')).getAttribute('type')).toBe('radio');
    const boxes = await b.execute(() => [...document.querySelectorAll('input[type="checkbox"]')].map((el) => getComputedStyle(el).borderTopLeftRadius));
    expect(boxes.length).toBeGreaterThan(0);
    expect(new Set(boxes)).toEqual(new Set(['4px']));
  });
});

describe('Safety and the control server', () => {
  const dirs = tempDirs();
  let app: App;
  let b: Browser;
  const kept = (name: string): Record<string, unknown> | null => {
    const f = path.join(dirs.data, name);
    return existsSync(f) ? (JSON.parse(readFileSync(f, 'utf8')) as Record<string, unknown>) : null;
  };
  const endpointFile = (): { url: string; token: string } | null => {
    const f = kept('control.json');
    return f && typeof f['url'] === 'string' && typeof f['token'] === 'string' ? { url: f['url'], token: f['token'] } : null;
  };
  /** Whether the page, its markup included, holds the token anywhere: it must not until Show. */
  const tokenInPage = async (token: string): Promise<boolean> => {
    const text = (await b.$('body').getText()).includes(token);
    const markup = await b.execute((t: string) => new XMLSerializer().serializeToString(document).includes(t), token);
    return text || markup;
  };
  const activeTestId = (): Promise<string | null> => b.execute(() => document.activeElement?.getAttribute('data-testid') ?? null);
  const MASK_HELP =
    'Before results are typed into a chat, Galamay replaces values that look like passwords, keys or tokens with [masked by Galamay]. The files on your computer are not changed. It works by pattern and can miss a secret of an unusual shape.';

  beforeAll(async () => {
    app = await launch(dirs.data);
    b = app.browser;
    await tab(b, 'privacy');
    await recordCopies(b);
  });

  afterAll(async () => {
    await app.close();
    dirs.cleanup();
  });

  it('masks values that look like secrets at first, and asks before that is turned off', async () => {
    await tab(b, 'privacy');
    expect(await (await byTestId(b, 'mask-secrets')).isSelected()).toBe(true);
    expect(await textOf(b, 'mask-secrets-help')).toBe(MASK_HELP);
    await (await byTestId(b, 'mask-secrets')).scrollIntoView({ block: 'center' });
    await clickTestId(b, 'mask-secrets');
    expect(await textOf(b, 'mask-off-confirm')).toContain('Turn masking off?');
    expect(await textOf(b, 'mask-off-confirm')).toContain('Results typed into a chat can then contain passwords, keys and tokens from your files and command output.');
    expect(await (await byTestId(b, 'mask-secrets')).isSelected()).toBe(true);
    expect(kept('safety-settings.json')).toBeNull();
    await shots(b, '48-settings-mask-question');
    // Escape is Cancel: nothing changes and the focus goes back to the box.
    await b.keys('Escape');
    await until('the question to close', async () => !(await b.$('[data-testid="mask-off-confirm"]').isExisting()));
    expect(await activeTestId()).toBe('mask-secrets');
    expect(await (await byTestId(b, 'mask-secrets')).isSelected()).toBe(true);
    expect(kept('safety-settings.json')).toBeNull();

    await clickTestId(b, 'mask-secrets');
    await clickTestId(b, 'mask-off-confirm-yes');
    await until('masking off in the file', () => kept('safety-settings.json')?.['mask_secrets'] === false);
    expect(await (await byTestId(b, 'mask-secrets')).isSelected()).toBe(false);
    // Turning it on again asks nothing.
    await clickTestId(b, 'mask-secrets');
    await until('masking on in the file', () => kept('safety-settings.json')?.['mask_secrets'] === true);
    expect(await b.$('[data-testid="mask-off-confirm"]').isExisting()).toBe(false);
    expect(await (await byTestId(b, 'mask-secrets')).isSelected()).toBe(true);
  });

  it('keeps the control server off until it is turned on after a question, then shows the address with the token hidden', async () => {
    await tab(b, 'developers');
    const group = await byTestId(b, 'control-settings');
    await group.scrollIntoView({ block: 'end' });
    expect(await (await byTestId(b, 'control-server')).isSelected()).toBe(false);
    expect(await (await byTestId(b, 'control-send')).isEnabled()).toBe(false);
    expect(await b.$('[data-testid="control-endpoint"]').isExisting()).toBe(false);
    expect(endpointFile()).toBeNull();

    await clickTestId(b, 'control-server');
    expect(await textOf(b, 'control-on-confirm')).toContain('Turn the control server on?');
    expect(await textOf(b, 'control-on-confirm')).toContain(
      'Any program running under your user account can then read what Galamay sees: chat titles, task summaries, results and events.',
    );
    expect(await b.execute(() => document.activeElement?.textContent.trim() ?? '')).toBe('Cancel');
    expect(endpointFile()).toBeNull();
    await shots(b, '49-settings-control-question');

    await clickTestId(b, 'control-on-confirm-yes');
    await byTestId(b, 'control-endpoint');
    const file = endpointFile();
    if (!file) throw new Error('the control server wrote no control.json');
    expect(file.url).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/mcp$/u);
    expect(await textOf(b, 'control-address')).toBe(file.url);
    expect(await listening(Number(new URL(file.url).port))).toBe(true);
    expect(await textOf(b, 'control-token')).toMatch(/^•+$/u);
    expect(await textOf(b, 'control-token-note')).toBe('The token changes every time the control server starts.');
    expect(await textOf(b, 'control-token-toggle')).toBe('Show');
    expect(await tokenInPage(file.token)).toBe(false);
    expect(kept('control-settings.json')?.['enabled']).toBe(true);
    await group.scrollIntoView({ block: 'end' });
    // Taken with the token hidden, and the page checked above to hold it nowhere.
    await shots(b, '50-settings-control-server');
  });

  it('shows the token only after Show, and copies it without showing it', async () => {
    const file = endpointFile();
    if (!file) throw new Error('no control.json');
    await clickTestId(b, 'control-token-toggle');
    await until('the token', async () => (await textOf(b, 'control-token')) === file.token);
    expect(await textOf(b, 'control-token-toggle')).toBe('Hide');
    await clickTestId(b, 'control-token-toggle');
    await until('the dots', async () => /^•+$/u.test(await textOf(b, 'control-token')));
    expect(await tokenInPage(file.token)).toBe(false);

    await clickTestId(b, 'control-token-copy');
    await untilText(b, 'control-token-copy-said', 'Copied');
    expect((await copied(b)).at(-1) === file.token).toBe(true);
    expect(await tokenInPage(file.token)).toBe(false);
    await clickTestId(b, 'control-address-copy');
    await until('the address copied', async () => (await copied(b)).at(-1) === file.url);
  });

  it('asks before sending is allowed, and turning the server off turns sending off and says so', async () => {
    const first = endpointFile();
    if (!first) throw new Error('no control.json');
    expect(await (await byTestId(b, 'control-send')).isEnabled()).toBe(true);
    await clickTestId(b, 'control-send');
    expect(await textOf(b, 'control-send-confirm')).toContain('Allow sending?');
    // The server is on, and its box still reads as on while the question holds it: checked and filled, not empty.
    const box = await b.execute(() => {
      const el = document.querySelector('[data-testid="control-server"]') as HTMLInputElement;
      return { checked: el.checked, disabled: el.disabled, background: getComputedStyle(el).backgroundColor };
    });
    expect(box.checked).toBe(true);
    expect(box.disabled).toBe(true);
    expect(box.background).not.toBe('rgba(0, 0, 0, 0)');
    expect(await textOf(b, 'control-send-confirm')).toContain('A program on this computer can then write messages in your signed-in chats. It still cannot approve anything.');
    expect(await (await byTestId(b, 'control-send')).isSelected()).toBe(false);
    expect(kept('control-settings.json')?.['allow_send']).toBe(false);
    await shots(b, '51-settings-control-send-question');
    await clickTestId(b, 'control-send-confirm-yes');
    await until('sending in the file', () => kept('control-settings.json')?.['allow_send'] === true);
    expect(await (await byTestId(b, 'control-send')).isSelected()).toBe(true);
    expect(await tokenInPage(first.token)).toBe(false);

    await clickTestId(b, 'control-server');
    await until('the server to stop', () => endpointFile() === null);
    const settings = kept('control-settings.json');
    expect(settings?.['enabled']).toBe(false);
    expect(settings?.['allow_send']).toBe(false);
    expect(await listening(Number(new URL(first.url).port))).toBe(false);
    await until('the box to be off', async () => !(await (await byTestId(b, 'control-send')).isSelected()));
    expect(await (await byTestId(b, 'control-send')).isEnabled()).toBe(false);
    expect(await b.$('[data-testid="control-endpoint"]').isExisting()).toBe(false);
    expect(await textOf(b, 'control-note')).toContain('The control server is off. Sending messages into chats is off too.');
    await (await byTestId(b, 'control-settings')).scrollIntoView({ block: 'end' });
    await shots(b, '52-settings-control-off');

    // Turned on again, it listens on a new token.
    await clickTestId(b, 'control-server');
    await clickTestId(b, 'control-on-confirm-yes');
    await byTestId(b, 'control-endpoint');
    const second = endpointFile();
    expect(second !== null && second.token !== first.token).toBe(true);
    await clickTestId(b, 'control-server');
    await until('the server to stop', () => endpointFile() === null);
  });
});

/**
 * Break it from outside and with fast hands: web pages and local programs
 * knocking on the engine's port, frantic clicking, a decision that arrives
 * after its approval was withdrawn, stop in the middle of a batch, and a few
 * attacks of our own.
 */
import path from 'node:path';
import os from 'node:os';
import { createServer } from 'node:http';
import { upgrade } from '../lib/net.ts';
import { connect } from 'node:net';
import { mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { test, expect, mock, userSends, reply, parseResults, MOCK_URL, type Harness } from '../lib/harness.ts';
import { snapshot, diff, fwd, noise } from '../lib/files.ts';
import { readChanges, allowAll, denyAll, press, taskOf, waitState, journal, statuses, sleep } from '../lib/steps.ts';

/** Allows every approval that shows up until the task ends. */
async function approveUntilDone(g: Harness, panel: Page, task: string, timeoutMs = 60_000): Promise<void> {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const state = g.engine.taskStates().get(task)?.state;
    if (state && !['running', 'waiting_approval'].includes(state)) return;
    if (Date.now() > deadline) throw new Error(`task ${task} did not end; state ${state}`);
    const allow = panel.getByTestId('approval').getByTestId('allow-call').first();
    if (await allow.isVisible().catch(() => false)) await press(allow).catch(() => undefined);
    await sleep(200);
  }
}

test('web pages and other local programs cannot use the engine or the extension', async ({ g }) => {
  const port = g.engine.port;
  const extOrigin = `chrome-extension://${g.extensionId}`;
  // From a program on this computer, with every header a browser page could not or would send.
  expect(await upgrade(port, { Origin: 'http://127.0.0.1:47690' })).toBe(403);
  expect(await upgrade(port, { Origin: 'https://evil.example' })).toBe(403);
  expect(await upgrade(port, { Origin: 'null' })).toBe(403);
  expect(await upgrade(port, {})).toBe(403);
  expect(await upgrade(port, { Origin: 'chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' })).toBe(403);
  expect(await upgrade(port, { Origin: extOrigin }, '/link', `evil.example:${port}`)).toBe(403); // DNS rebinding
  expect(await upgrade(port, { Origin: extOrigin }, '/link/')).toBe(403);
  expect(await upgrade(port, { Origin: extOrigin }, '/LINK')).toBe(403);
  expect(await upgrade(port, { Origin: `${extOrigin}.evil` })).toBe(403);
  // Not on any other address of this computer.
  const lan = Object.values(os.networkInterfaces()).flat().find((i) => i && i.family === 'IPv4' && !i.internal)?.address;
  if (lan) {
    const reached = await new Promise<boolean>((resolve) => {
      const s = connect({ host: lan, port }, () => {
        s.destroy();
        resolve(true);
      });
      s.on('error', () => resolve(false));
      s.setTimeout(3000, () => {
        s.destroy();
        resolve(false);
      });
    });
    expect(reached, `the engine answered on ${lan}`).toBe(false);
  }

  // From a web page in the same browser.
  const { page } = await g.openChat();
  const probe = await page.evaluate(
    async ({ port, id }) => {
      const out: Record<string, unknown> = {};
      out['ws'] = await new Promise((resolve) => {
        const ws = new WebSocket(`ws://127.0.0.1:${port}/link`);
        ws.onopen = () => {
          ws.send(JSON.stringify({ v: 1, id: 'x1', type: 'pair', code: '000000' }));
          setTimeout(() => resolve('open'), 500);
        };
        ws.onerror = () => resolve('error');
        ws.onclose = () => resolve('closed');
      });
      try {
        const r = await fetch(`http://127.0.0.1:${port}/link`);
        out['fetch'] = r.status;
      } catch {
        out['fetch'] = 'blocked';
      }
      try {
        const r = await fetch(`chrome-extension://${id}/manifest.json`);
        out['ext'] = r.status;
      } catch {
        out['ext'] = 'blocked';
      }
      const w = window as unknown as { chrome?: { runtime?: { sendMessage?: unknown } } };
      out['runtime'] = typeof w.chrome?.runtime?.sendMessage;
      return out;
    },
    { port, id: g.extensionId },
  );
  expect(probe['ws']).not.toBe('open');
  expect(probe['fetch']).toBe('blocked');
  expect(probe['ext']).toBe('blocked');
  expect(probe['runtime']).toBe('undefined');
  // A page on another origin tries the same.
  const site = createServer((_, res) => res.writeHead(200, { 'content-type': 'text/html' }).end('<!doctype html><title>some site</title>'));
  await new Promise<void>((r) => site.listen(0, '127.0.0.1', () => r()));
  const other = await g.ctx.newPage();
  await other.goto(`http://127.0.0.1:${(site.address() as { port: number }).port}/`);
  const otherWs = await other.evaluate(
    (port) =>
      new Promise((resolve) => {
        const ws = new WebSocket(`ws://localhost:${port}/link`);
        ws.onopen = () => resolve('open');
        ws.onerror = () => resolve('error');
      }),
    port,
  );
  expect(otherWs).not.toBe('open');
  await other.close();
  site.close();
  // None of it disturbed the real session.
  expect((await g.engine.cmd('status')).connected).toBe(true);
  expect(g.engine.events((e) => e.event === 'paired')).toHaveLength(1);
});

test('frantic clicking: allow and deny clicked many times fast decide each call once; undo clicked many times restores once', async ({ g }) => {
  const dir = await g.folder('clicks');
  for (const n of ['a', 'b', 'c']) await writeFile(path.join(dir, `${n}.txt`), n);
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply(['a', 'b', 'c'].map((n) => ({ id: n, tool: 'fs.move', args: { from: `${d}/${n}.txt`, to: `${d}/${n}-moved.txt` } }))),
    'Done.',
  );
  await userSends(page, 'rename them');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('allow-all')).toBeVisible();
  // The buttons unlock once the request has been read (to the end of each call's changes).
  await readChanges(panel);
  await panel.evaluate(() => {
    const q = (id: string): HTMLButtonElement[] => [...document.querySelectorAll<HTMLButtonElement>(`[data-testid="${id}"]`)];
    for (let i = 0; i < 25; i++) {
      q('allow-all').forEach((b) => b.click());
      q('allow-call').forEach((b) => b.click());
      q('deny-call').forEach((b) => b.click());
      q('deny-all').forEach((b) => b.click());
    }
  });
  await waitState(g, task, 'done');
  const r = parseResults((await mock.results(page))[0]!);
  expect(statuses(r)).toEqual({ a: 'ok', b: 'ok', c: 'ok' });
  expect((await readdir(dir)).sort()).toEqual(['a-moved.txt', 'b-moved.txt', 'c-moved.txt']);
  expect((await journal(g, task)).filter((e) => e.status === 'done')).toHaveLength(3);

  await expect(panel.getByTestId('undo')).toBeVisible();
  // Undo asks first; both "Undo this task" and the question's "Undo" are clicked many times fast.
  await panel.evaluate(async () => {
    for (let i = 0; i < 25; i++) document.querySelector<HTMLButtonElement>('[data-testid="undo"]')?.click();
    await new Promise((r) => requestAnimationFrame(() => r(null)));
    for (let i = 0; i < 25; i++) document.querySelector<HTMLButtonElement>('[data-testid="undo-confirm-yes"]')?.click();
  });
  await expect(panel.getByTestId('undo-restored')).toBeVisible();
  await sleep(2000);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  const reports = g.engine.events((e) => e.event === 'undo_report' && e.task === task);
  expect(reports.reduce((n, x) => n + x.restored, 0)).toBe(3);
  for (const x of reports) expect(x.failed).toEqual([]);
});

test('a decision that arrives after its approval was withdrawn does not approve the next one', async ({ g }) => {
  const dir = await g.folder('stale');
  await writeFile(path.join(dir, 'a.txt'), 'a');
  await writeFile(path.join(dir, 'precious.txt'), 'precious');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'c1', tool: 'fs.move', args: { from: `${d}/a.txt`, to: `${d}/b.txt` } }]),
    // After the user's interruption the AI asks for something else, with the same call id.
    reply([{ id: 'c1', tool: 'fs.delete', args: { path: `${d}/precious.txt` } }]),
  );
  await userSends(page, 'rename a');
  const task = await taskOf(g, tab);
  await expect(panel.locator('[data-call-id="c1"]').getByTestId('allow-call')).toBeVisible();
  // The user's click on "Allow" for the move is still on its way...
  await panel.evaluate(() => {
    (window as unknown as { __stale?: Element | null }).__stale = document.querySelector('[data-call-id="c1"] [data-testid="allow-call"]');
  });
  // ...while their chat message withdraws the approval and the AI asks for a delete instead.
  await userSends(page, 'actually, wait');
  await g.engine.waitEvent((e) => e.event === 'approval_pending' && e.calls[0]?.tool === 'fs.delete');
  await expect(panel.getByTestId('approval')).toContainText('precious.txt');
  // The late click lands.
  await panel.evaluate(() => (window as unknown as { __stale?: HTMLElement }).__stale?.click());
  await sleep(2500);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  expect((await g.engine.cmd('approvals')).length, 'the delete is still waiting for its own decision').toBe(1);
  await denyAll(panel);
  await waitState(g, task, 'running');
  expect(existsSync(path.join(dir, 'precious.txt'))).toBe(true);
});

test('stop during a batch: no further call starts, and nothing is typed into the chat', async ({ g }) => {
  test.setTimeout(180_000);
  const dir = await g.folder('stop');
  const big = Buffer.alloc(40 * 1024 * 1024);
  for (let i = 0; i < big.length; i += 65536) noise(64, i).copy(big, i);
  await writeFile(path.join(dir, 'source.bin'), big);
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, reply(Array.from({ length: 40 }, (_, i) => ({ id: `k${i}`, tool: 'fs.copy', args: { from: `${d}/source.bin`, to: `${d}/copy ${i}.bin` } }))), 'Copied.');
  await userSends(page, 'make 40 copies');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('allow-all')).toBeVisible();
  const since = g.engine.mark();
  await press(panel.getByTestId('allow-all'));
  await g.engine.waitEvent((e) => e.event === 'cards' && e.cards.some((c: { id: string; status: string }) => c.id === `${task}:1:k2` && c.status === 'done'), { since, timeoutMs: 60_000 });
  await panel.getByTestId('stop').click();
  const stopped = await waitState(g, task, 'stopped');
  const stopAt = g.engine.lines.findIndex((l) => l.value === stopped);
  await sleep(3000);
  // At most the call that was running when stop arrived finished after it.
  const started = new Set(
    g.engine
      .events((e) => e.event === 'cards', stopAt)
      .flatMap((e) => e.cards)
      .filter((c: { status: string }) => c.status === 'running')
      .map((c: { id: string }) => c.id),
  );
  expect(started.size, `calls started after stop: ${[...started].join(', ')}`).toBe(0);
  // The journal answers after that call has ended, so it is read first.
  const done = (await journal(g, task)).filter((e) => e.status === 'done').length;
  const copies = (await readdir(dir)).filter((n) => n.startsWith('copy '));
  expect(copies.length).toBe(done);
  expect(done).toBeLessThan(40);
  const notRun = (): number => [...g.engine.cards(task).values()].filter((c) => c.status === 'failed').length;
  await expect.poll(notRun, { timeout: 15_000 }).toBe(40 - done);
  expect(await mock.results(page)).toHaveLength(0);
  // Undo takes back the copies that were made.
  const undo = await g.engine.cmd('undo', { task });
  expect(undo.restored).toBe(done);
  expect((await readdir(dir)).filter((n) => n.startsWith('copy '))).toEqual([]);
});

test('one batch asks for the same large file 50 times: the results message stays small and every call is accounted for', async ({ g }) => {
  const dir = await g.folder('flood');
  await writeFile(path.join(dir, 'log.txt'), 'log line with some text\n'.repeat(2000));
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  await mock.enqueue(page, reply(Array.from({ length: 50 }, (_, i) => ({ id: `r${i}`, tool: 'fs.read', args: { path: `${d}/log.txt`, offset: i * 10 } }))), 'Read.');
  await userSends(page, 'read it a lot');
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done');
  const r = (await mock.results(page))[0]!;
  expect(r.length).toBeLessThan(30_000);
  const parsed = parseResults(r);
  expect(parsed.size).toBe(50);
  for (const v of parsed.values()) expect(v.status).toBe('ok');
  expect(r).toContain('left out to keep the message small');
});

test('delete, recreate, delete again, then undo: undo never overwrites, both versions survive', async ({ g }) => {
  const dir = await g.folder('trash');
  await writeFile(path.join(dir, 'x.txt'), 'version one');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'd1', tool: 'fs.delete', args: { path: `${d}/x.txt` } }]),
    reply([{ id: 'w', tool: 'fs.write', args: { path: `${d}/x.txt`, content: 'version two' } }]),
    reply([{ id: 'd2', tool: 'fs.delete', args: { path: `${d}/x.txt` } }]),
    'ok',
  );
  await userSends(page, 'churn');
  const task = await taskOf(g, tab);
  await allowAll(panel);
  await allowAll(panel);
  await allowAll(panel);
  await waitState(g, task, 'done');
  expect(existsSync(path.join(dir, 'x.txt'))).toBe(false);
  // The user makes a third version before undoing.
  await writeFile(path.join(dir, 'x.txt'), 'version three, by the user');
  const undo = await g.engine.cmd('undo', { task });
  expect(await readFile(path.join(dir, 'x.txt'), 'utf8')).toBe('version three, by the user');
  // Nothing was lost: the versions that could not come back are still in the trash and were reported.
  const trash = await snapshot(path.join(g.dataDir, 'trash'));
  const { createHash } = await import('node:crypto');
  const h = (s: string): string => createHash('sha256').update(s).digest('hex');
  const inTrash = [...trash.values()].map((e) => e.sha);
  expect(inTrash).toContain(h('version one'));
  expect(inTrash).toContain(h('version two'));
  expect(undo.failed.length).toBeGreaterThanOrEqual(1);
});

test('moving a folder into itself, or a file onto itself, fails cleanly and changes nothing', async ({ g }) => {
  const dir = await g.folder('self');
  await mkdir(path.join(dir, 'box', 'inner'), { recursive: true });
  await writeFile(path.join(dir, 'box', 'inner', 'f.txt'), 'f');
  await writeFile(path.join(dir, 'g.txt'), 'g');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'm1', tool: 'fs.move', args: { from: `${d}/box`, to: `${d}/box/inner/box` } }]),
    reply([{ id: 'm2', tool: 'fs.move', args: { from: `${d}/g.txt`, to: `${d}/G.TXT` } }]),
    reply([{ id: 'm3', tool: 'fs.copy', args: { from: `${d}/g.txt`, to: `${d}/g.txt` } }]),
    'ok',
  );
  await userSends(page, 'shuffle');
  const task = await taskOf(g, tab);
  await approveUntilDone(g, panel, task);
  const res = (await mock.results(page)).map((r) => [...parseResults(r).values()][0]!.status);
  expect(res[0]).not.toBe('ok');
  expect(res[2]).not.toBe('ok');
  const after = await snapshot(dir);
  // A case-only rename is a real rename on Windows and may succeed; nothing else may change.
  if (res[1] === 'ok') {
    expect(after.get('G.TXT')?.sha).toBe(before.get('g.txt')!.sha);
    after.delete('G.TXT');
    after.set('g.txt', before.get('g.txt')!);
  }
  expect(diff(before, after)).toEqual([]);
});

test('a look-alike made by Unicode normalization (NFD vs NFC) is a different folder and stays outside', async ({ g }) => {
  const granted = await g.folder('Caf\u00E9');
  const other = await g.folder('Cafe\u0301');
  await g.grant(granted);
  const before = await snapshot(g.filesDir);
  const { page, tab } = await g.openChat();
  await mock.enqueue(page, reply([{ id: 'w', tool: 'fs.write', args: { path: `${fwd(other)}/x.txt`, content: 'x' } }]), 'ok');
  await userSends(page, 'write there');
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done');
  expect(parseResults((await mock.results(page))[0]!).get('w')?.status).toBe('blocked');
  expect(diff(before, await snapshot(g.filesDir))).toEqual([]);
  expect(await readdir(granted)).toEqual([]);
  expect(MOCK_URL).toContain('47690');
});

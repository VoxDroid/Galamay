/**
 * Break it by killing things: galamayd hard-killed mid-batch and restarted on
 * the same data folder, the browser closed mid-approval and mid-typing, the
 * chat page reloaded at bad moments, the extension's service worker stopped
 * mid-task. Nothing may run twice, nothing may run unapproved, no byte may be
 * lost, and undo must still put everything back.
 */
import path from 'node:path';
import { existsSync } from 'node:fs';
import { readdir, writeFile, mkdir } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { test, expect, mock, userSends, reply, parseResults, type Harness } from '../lib/harness.ts';
import { snapshot, diff, fwd, noise, type Snapshot } from '../lib/files.ts';
import { allowAll, press, taskOf, waitState, journal, statuses, sleep } from '../lib/steps.ts';

async function makeFiles(dir: string, n: number): Promise<string[]> {
  const names: string[] = [];
  for (let i = 0; i < n; i++) {
    const name = `file ${String(i).padStart(3, '0')} \u00E9t\u00E9.dat`;
    await writeFile(path.join(dir, name), noise(1000 + i * 37, i));
    names.push(name);
  }
  return names;
}

/**
 * Every original file is in exactly one place, with its original bytes.
 * Right after a crash (`reservation` true) the one move that was under way
 * may have left the empty file that reserves its target name next to the
 * intact original (crates/galamay-node, durable.rs, `place_file_no_clobber`);
 * recovery must remove it.
 */
function consistent(before: Snapshot, after: Snapshot, moved: (rel: string) => string, reservation = false): string[] {
  const problems: string[] = [];
  let reserved = 0;
  for (const [rel, e] of before) {
    if (e.type !== 'file') continue;
    const a = after.get(rel);
    let b = after.get(moved(rel));
    if (reservation && a && b && b.type === 'file' && b.size === 0 && a.sha === e.sha && reserved++ === 0) b = undefined;
    if (a && b) problems.push(`both copies exist: ${rel}`);
    const found = a ?? b;
    if (!found) problems.push(`lost: ${rel}`);
    else if (found.sha !== e.sha) problems.push(`changed: ${rel}`);
  }
  for (const k of after.keys()) {
    if (before.has(k) || k === 'Dest') continue;
    const orig = k.startsWith('Dest/') ? k.slice(5) : null;
    if (!orig || !before.has(orig)) problems.push(`unexpected entry: ${k}`);
  }
  if (reserved > 0) test.info().annotations.push({ type: 'crash point', description: 'killed between reserving a target name and the move itself' });
  return problems;
}

for (const point of [0, 1, 17, 34, 49, 'results'] as const) {
  test(`galamayd is hard-killed mid-batch (${point === 'results' ? 'after the last call, before the results' : `after ${point} of 50 moves`}), restarted, recovers, and undo restores every byte`, async ({ g }) => {
    const dir = await g.folder('batch');
    const names = await makeFiles(dir, 50);
    await mkdir(path.join(dir, 'Dest'));
    await g.grant(dir);
    const before = await snapshot(dir);
    const d = fwd(dir);
    const { page, tab } = await g.openChat();
    const panel = await g.panel(tab);
    // Only the call reply is queued: the results never reach the AI, so no later reply is consumed.
    await mock.enqueue(page, reply(names.map((n, i) => ({ id: `m${i}`, tool: 'fs.move', args: { from: `${d}/${n}`, to: `${d}/Dest/${n}` } }))));
    // Results stay in the composer as long as the send button is held, so "results" is a real point.
    await userSends(page, 'Move everything into Dest.');
    const task = await taskOf(g, tab);
    await expect(panel.getByTestId('approval')).toBeVisible();
    if (point === 'results') await mock.holdSend(page, 60_000);
    const since = g.engine.mark();
    await press(panel.getByTestId('allow-all'));
    if (point === 'results') {
      await g.engine.waitEvent((e) => e.event === 'cards' && e.cards.some((c: { id: string; status: string }) => c.id === `${task}:1:m49` && c.status === 'done'), { since });
      await expect.poll(() => mock.composer(page)).toContain('[galamay results]');
    } else {
      await g.engine.waitEvent(
        (e) =>
          e.event === 'cards' &&
          e.cards.some((c: { id: string; status: string }) =>
            point === 0 ? c.id === `${task}:1:m0` && c.status === 'running' : c.id === `${task}:1:m${point - 1}` && c.status === 'done',
          ),
        { since },
      );
    }
    await g.engine.kill();

    // The disk right after the crash: nothing lost, nothing doubled.
    const crashed = await snapshot(dir);
    expect(consistent(before, crashed, (r) => `Dest/${r}`, true)).toEqual([]);

    // Restart on the same data folder: recovery runs, the extension comes back.
    await g.restartEngine();
    const recovered = g.engine.events((e) => e.event === 'recovered');
    for (const r of recovered) for (const s of r.report.steps) expect(['done', 'failed', 'undone']).toContain(s.status);
    await g.waitConnected();
    expect(await g.engine.cmd('live_tasks')).toEqual([]);
    // After recovery: nothing doubled, and no reservation left behind.
    expect(consistent(before, await snapshot(dir), (r) => `Dest/${r}`)).toEqual([]);
    const entries = await journal(g, task);
    const doneMoves = entries.filter((e) => e.status === 'done').length;
    const movedOnDisk = (await readdir(path.join(dir, 'Dest'))).length;
    expect(doneMoves).toBe(movedOnDisk);
    expect(entries.filter((e) => e.status === 'pending')).toHaveLength(0);

    // Undo the interrupted task (the desktop app's undo; the old task is gone from the engine's memory).
    // A kill before the first journal row leaves no task in the journal, and nothing to undo.
    const undo = await g.engine.request('undo', { task });
    if (entries.length === 0) {
      expect(undo.ok ? undo.result.restored : 0).toBe(0);
      if (!undo.ok) expect(undo.error).toMatch(/no task named/);
    } else {
      expect(undo.ok, String(undo.error)).toBe(true);
      expect(undo.result.failed).toEqual([]);
      expect(undo.result.restored).toBe(doneMoves);
    }
    expect(diff(before, await snapshot(dir))).toEqual([]);

    // Not stuck: the same chat tab can start a new task that runs.
    if (point === 'results') await page.reload();
    await mock.enqueue(page, reply([{ id: 'x1', tool: 'fs.list', args: { path: d } }]), 'Listed.');
    const resultsBefore = (await mock.results(page)).length;
    await g.waitTabReady(tab);
    await userSends(page, 'List it again.');
    const r = parseResults(await mock.waitResults(page, resultsBefore + 1));
    expect(statuses(r)).toEqual({ x1: 'ok' });
  });
}

test('galamayd is hard-killed in the middle of copying a large file; restart leaves no half file and undo is clean', async ({ g }) => {
  test.setTimeout(180_000);
  const dir = await g.folder('copy');
  const big = Buffer.alloc(300 * 1024 * 1024);
  for (let i = 0; i < big.length; i += 4096) big.writeUInt32LE(i, i);
  await writeFile(path.join(dir, 'big.bin'), big);
  await writeFile(path.join(dir, 'small.txt'), 'small');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([
      { id: 'c0', tool: 'fs.copy', args: { from: `${d}/small.txt`, to: `${d}/small copy.txt` } },
      { id: 'c1', tool: 'fs.copy', args: { from: `${d}/big.bin`, to: `${d}/big copy.bin` } },
    ]),
  );
  await userSends(page, 'Make copies.');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  const since = g.engine.mark();
  await press(panel.getByTestId('allow-all'));
  await g.engine.waitEvent((e) => e.event === 'cards' && e.cards.some((c: { id: string; status: string }) => c.id === `${task}:1:c1` && c.status === 'running'), { since });
  await sleep(60);
  await g.engine.kill();
  const crashed = await snapshot(dir);
  await g.restartEngine();
  const rec = g.engine.events((e) => e.event === 'recovered');
  // Either the copy finished before the kill, or recovery found it interrupted.
  const copy = crashed.get('big copy.bin');
  if (copy && copy.sha === before.get('big.bin')!.sha) {
    test.info().annotations.push({ type: 'note', description: 'the copy finished before the kill landed' });
  } else {
    expect(rec.length, 'recovery should report the interrupted copy').toBeGreaterThan(0);
  }
  // After recovery no partial file may remain under the target name or any temporary name.
  const now = await snapshot(dir);
  const extra = [...now.keys()].filter((k) => !before.has(k));
  for (const k of extra) {
    expect(['small copy.txt', 'big copy.bin'], `leftover ${k}`).toContain(k);
    if (k === 'big copy.bin') expect(now.get(k)!.sha, 'a half-written copy was left behind').toBe(before.get('big.bin')!.sha);
  }
  const undo = await g.engine.cmd('undo', { task });
  expect(undo.failed).toEqual([]);
  expect(diff(before, await snapshot(dir))).toEqual([]);
});

/** Stops the extension's service worker the way the browser does when it is idle. */
async function stopServiceWorker(g: Harness): Promise<void> {
  const page = await g.ctx.newPage();
  await page.goto(g.pageUrl('pair'));
  const cdp = await g.ctx.newCDPSession(page);
  await cdp.send('ServiceWorker.enable');
  await cdp.send('ServiceWorker.stopAllWorkers');
  await cdp.detach();
  await page.close();
}

test('the browser closes while an approval waits: the tab closing withdraws it; after reopening nothing runs', async ({ g }) => {
  const dir = await g.folder('b');
  await writeFile(path.join(dir, 'a.txt'), 'aaa');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, reply([{ id: 'c1', tool: 'fs.move', args: { from: `${d}/a.txt`, to: `${d}/b.txt` } }]), 'ok');
  await userSends(page, 'rename it');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  const since = g.engine.mark();
  await g.closeBrowser();
  await g.engine.waitEvent((e) => e.event === 'connection' && e.connected === false, { since });
  const stopped = await waitState(g, task, 'stopped');
  expect(stopped.reason).toMatch(/closed/);
  expect(await g.engine.cmd('approvals')).toEqual([]);
  // The preview it was offered with no longer opens anything.
  const offered = g.engine.events((e) => e.event === 'approval_pending' && e.task === task)[0].calls[0];
  const late = await g.engine.request('decide', { task, calls: [{ call_id: 'c1', preview: offered.preview }], allow: true });
  expect(late.ok).toBe(false);
  await g.launchBrowser();
  await g.waitConnected();
  const again = await g.openChat();
  const panel2 = await g.panel(again.tab);
  await sleep(3000);
  await expect(panel2.getByTestId('approval')).toHaveCount(0);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  expect(await journal(g, task)).toEqual([]);
});

test('the browser crashes while an approval waits: nothing runs; after reopening nothing runs unapproved, and a later approval runs it once', async ({ g }) => {
  const dir = await g.folder('b');
  await writeFile(path.join(dir, 'a.txt'), 'aaa');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, reply([{ id: 'c1', tool: 'fs.move', args: { from: `${d}/a.txt`, to: `${d}/b.txt` } }]), 'ok');
  await userSends(page, 'rename it');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  const since = g.engine.mark();
  await g.killBrowserHard();
  await g.engine.waitEvent((e) => e.event === 'connection' && e.connected === false, { since, timeoutMs: 90_000 });
  await sleep(1500);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  expect((await g.engine.cmd('approvals')).map((a: { task: string }) => a.task)).toContain(task);

  // Reopen the browser on the same profile: the extension reconnects with its stored token.
  await g.launchBrowser();
  await g.waitConnected();
  const again = await g.openChat();
  const panel2 = await g.panel(again.tab);
  await sleep(3000);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  await expect(panel2.getByTestId('approval')).toHaveCount(0);
  expect(await g.engine.cmd('approvals')).toHaveLength(1);
  // The user approves in the desktop app: it runs once.
  const [waiting] = await g.engine.waiting(task);
  // The old form without the preview is refused and decides nothing.
  const old = await g.engine.request('decide', { task, call_ids: ['c1'], allow: true });
  expect(old.ok).toBe(false);
  expect(old.error).toMatch(/call_ids/);
  expect(await g.engine.cmd('approvals')).toHaveLength(1);
  expect((await g.engine.decide(task, ['c1'], true)).ok).toBe(true);
  await expect.poll(async () => (await journal(g, task)).filter((e) => e.status === 'done').length).toBe(1);
  expect(existsSync(path.join(dir, 'b.txt'))).toBe(true);
  expect(existsSync(path.join(dir, 'a.txt'))).toBe(false);
  // The same decision again, with the same preview, decides nothing more.
  const again2 = await g.engine.request('decide', { task, calls: [{ call_id: 'c1', preview: waiting.preview }], allow: true });
  expect(again2.ok).toBe(false);
  await sleep(1000);
  expect((await journal(g, task)).length).toBe(1);
  expect(await mock.sent(again.page)).toEqual([]);
});

test('the browser closes while results are being typed: reopening types nothing twice and runs nothing twice', async ({ g }) => {
  const dir = await g.folder('b');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, reply([{ id: 'c1', tool: 'fs.mkdir', args: { path: `${d}/made` } }]), 'ok');
  await userSends(page, 'make a folder');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  await mock.holdSend(page, 60_000);
  await allowAll(panel);
  await expect.poll(() => mock.composer(page)).toContain('[galamay results]');
  await g.closeBrowser();
  await g.launchBrowser();
  await g.waitConnected();
  const again = await g.openChat();
  await sleep(35_000); // longer than the engine's 30 second delivery wait
  expect(await mock.sent(again.page)).toEqual([]);
  expect((await journal(g, task)).length).toBe(1);
  expect(await readdir(dir)).toEqual(['made']);
});

async function slowReply(page: Page, text: string): Promise<void> {
  await mock.enqueue(page, { text, chunks: 12, delayMs: 250 });
}

test('the chat page reloads mid-reply: the calls run once', async ({ g }) => {
  const dir = await g.folder('r');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await slowReply(page, reply([{ id: 'c1', tool: 'fs.write', args: { path: `${d}/once.txt`, content: 'written once' } }], 'I will write the file now, after some thinking out loud.'));
  await mock.enqueue(page, 'Written.');
  await userSends(page, 'write it');
  await expect(page.locator('[data-role="assistant"] .msg-content')).not.toHaveText('');
  await page.reload();
  await allowAll(panel);
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done', 30_000);
  await sleep(1500);
  expect(g.engine.events((e) => e.event === 'approval_pending')).toHaveLength(1);
  expect((await journal(g, task)).length).toBe(1);
  expect(await mock.results(page)).toHaveLength(1);
});

test('the chat page reloads while results are typed: the task pauses, nothing is typed twice', async ({ g }) => {
  const dir = await g.folder('r');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, reply([{ id: 'c1', tool: 'fs.mkdir', args: { path: `${d}/x` } }]), 'ok');
  await userSends(page, 'make x');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  await mock.holdSend(page, 60_000);
  await allowAll(panel);
  await expect.poll(() => mock.composer(page)).toContain('[galamay results]');
  await page.reload();
  const paused = await waitState(g, task, 'paused', 40_000);
  expect(paused.reason).toMatch(/reloaded or closed/);
  await sleep(2000);
  expect(await mock.results(page)).toHaveLength(0);
  expect((await journal(g, task)).length).toBe(1);
  await expect(panel.getByTestId('task-reason')).toContainText('Check the chat');
});

test('the chat page reloads right after a reply finished: the calls run exactly once', async ({ g }) => {
  const dir = await g.folder('r');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(page, { text: reply([{ id: 'c1', tool: 'fs.write', args: { path: `${d}/f.txt`, content: 'x' } }]), chunks: 2, delayMs: 20 });
  await mock.enqueue(page, 'done');
  await userSends(page, 'write f');
  await expect(page.locator('[data-role="assistant"] .msg-actions')).toBeVisible();
  await page.reload();
  // The reply finished before the reload: it must still be acted on, once.
  await allowAll(panel);
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done');
  await sleep(1500);
  expect((await journal(g, task)).length).toBe(1);
  expect(g.engine.events((e) => e.event === 'approval_pending')).toHaveLength(1);
});

test('the service worker is stopped while an approval waits and again mid-batch: the approval still works, everything runs once', async ({ g }) => {
  const dir = await g.folder('sw');
  const names = await makeFiles(dir, 40);
  await mkdir(path.join(dir, 'Dest'));
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply(names.map((n, i) => ({ id: `m${i}`, tool: 'fs.move', args: { from: `${d}/${n}`, to: `${d}/Dest/${n}` } }))),
    reply([{ id: 'l', tool: 'fs.list', args: { path: `${d}/Dest` } }]),
    'Done.',
  );
  await userSends(page, 'move all');
  const task = await taskOf(g, tab);
  await expect(panel.getByTestId('approval')).toBeVisible();
  await stopServiceWorker(g);
  await g.waitConnected();
  await expect(panel.getByTestId('approval')).toBeVisible();
  await expect(panel.getByTestId('allow-all')).toBeEnabled({ timeout: 30_000 });
  await press(panel.getByTestId('allow-all'));
  await stopServiceWorker(g);
  await waitState(g, task, 'done', 60_000);
  expect((await readdir(path.join(dir, 'Dest'))).length).toBe(40);
  expect((await journal(g, task)).length).toBe(40);
  const results = await mock.results(page);
  expect(results).toHaveLength(2);
  expect(Object.values(statuses(parseResults(results[0]!))).every((s) => s === 'ok')).toBe(true);
  expect((await mock.sent(page)).filter((t) => t.includes('[galamay instructions]'))).toHaveLength(1);
});

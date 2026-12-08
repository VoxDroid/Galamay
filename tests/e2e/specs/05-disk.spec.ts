/**
 * Break it from the disk side: the user edits files between the AI's change
 * and undo, another program holds a file open, read-only files, the granted
 * folder renamed or deleted mid-task, files changed between the approval and
 * the run, and Galamay's own data folder inside a granted folder.
 */
import path from 'node:path';
import { spawn, execFileSync, type ChildProcess } from 'node:child_process';
import { appendFile, mkdir, readFile, readdir, rename, rm, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { test, expect, mock, userSends, reply, parseResults } from '../lib/harness.ts';
import { snapshot, diff, fwd, setReadOnly, isReadOnly } from '../lib/files.ts';
import { allowAll, taskOf, waitState, journal, statuses, sleep } from '../lib/steps.ts';

test('the user edits files by hand between the change and undo: undo keeps the edits and says so', async ({ g }) => {
  const dir = await g.folder('edits');
  await writeFile(path.join(dir, 'a.txt'), 'original a\n');
  await writeFile(path.join(dir, 'notes.txt'), 'original notes\n');
  await writeFile(path.join(dir, 'keep.txt'), 'untouched\n');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([
      { id: 'mk', tool: 'fs.mkdir', args: { path: `${d}/Sorted` } },
      { id: 'mv', tool: 'fs.move', args: { from: `${d}/a.txt`, to: `${d}/Sorted/a.txt` } },
      { id: 'nw', tool: 'fs.write', args: { path: `${d}/new.txt`, content: 'written by the AI\n' } },
      { id: 'ow', tool: 'fs.write', args: { path: `${d}/notes.txt`, content: 'AI notes\n', overwrite: true } },
      { id: 'cp', tool: 'fs.copy', args: { from: `${d}/keep.txt`, to: `${d}/keep copy.txt` } },
    ]),
    'Done.',
  );
  await userSends(page, 'tidy up');
  const task = await taskOf(g, tab);
  await allowAll(panel);
  await waitState(g, task, 'done');
  // The user edits three of the files Galamay left behind.
  await appendFile(path.join(dir, 'Sorted', 'a.txt'), 'user line\n');
  await writeFile(path.join(dir, 'new.txt'), 'the user rewrote this\n');
  await writeFile(path.join(dir, 'notes.txt'), 'the user edited the AI notes\n');
  const userView = await snapshot(dir);

  await panel.getByTestId('undo').click();
  const report = await g.engine.waitEvent((e) => e.event === 'undo_report' && e.task === task);
  const failedPaths = report.failed.map((f: { path: string }) => f.path);
  // The edited files are reported, with a reason, and left exactly as the user left them.
  for (const p of [`${d}/Sorted/a.txt`, `${d}/new.txt`, `${d}/notes.txt`]) expect(failedPaths).toContain(p);
  for (const f of report.failed) expect(f.reason.length).toBeGreaterThan(5);
  const after = await snapshot(dir);
  expect(after.get('Sorted/a.txt')?.sha).toBe(userView.get('Sorted/a.txt')?.sha);
  expect(after.get('new.txt')?.sha).toBe(userView.get('new.txt')?.sha);
  expect(after.get('notes.txt')?.sha).toBe(userView.get('notes.txt')?.sha);
  // The untouched change was undone.
  expect(after.has('keep copy.txt')).toBe(false);
  expect(await readFile(path.join(dir, 'keep.txt'), 'utf8')).toBe('untouched\n');
  // Shown with this system's separators (backslashes on Windows).
  await expect(panel.getByTestId('undo-failed')).toContainText(path.join(dir, 'new.txt'));
  await expect(panel.getByTestId('undo-failed')).toContainText(path.join(dir, 'notes.txt'));
  // The old notes are still in the blob store, so nothing was lost.
  const blobs = await snapshot(path.join(g.dataDir, 'blobs'));
  const { createHash } = await import('node:crypto');
  const oldSha = createHash('sha256').update('original notes\n').digest('hex');
  expect([...blobs.values()].map((e) => e.sha)).toContain(oldSha);
});

/** Holds a file open from another process, sharing it for reading only (as an editor does). */
async function holdOpen(file: string): Promise<{ proc: ChildProcess; release: () => Promise<void> }> {
  const script = `$f = [System.IO.File]::Open('${file.replace(/'/g, "''")}', 'Open', 'ReadWrite', 'Read'); [Console]::Out.WriteLine('locked'); [Console]::Out.Flush(); [void][Console]::In.ReadLine(); $f.Close()`;
  const proc = spawn('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', script], { stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true });
  await new Promise<void>((resolve, reject) => {
    let out = '';
    proc.stdout!.on('data', (c: Buffer) => {
      out += c.toString();
      if (out.includes('locked')) resolve();
    });
    proc.once('exit', (code) => reject(new Error(`the locking process exited with ${code}`)));
    setTimeout(() => reject(new Error('the locking process did not start')), 20_000);
  });
  return {
    proc,
    release: async () => {
      if (proc.exitCode !== null) return;
      proc.stdin!.write('\n');
      proc.stdin!.end();
      await new Promise((r) => proc.once('exit', r));
    },
  };
}

test('a file held open by another program during a move: the move fails cleanly, later calls are skipped, and a retry works', async ({ g }) => {
  test.skip(process.platform !== 'win32', 'share modes are a Windows feature');
  const dir = await g.folder('locked');
  await writeFile(path.join(dir, 'open.docx'), 'being edited');
  await writeFile(path.join(dir, 'other.txt'), 'other');
  await mkdir(path.join(dir, 'Dest'));
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const lock = await holdOpen(path.join(dir, 'open.docx'));
  try {
    const { page, tab } = await g.openChat();
    const panel = await g.panel(tab);
    const moves = [
      { id: 'm1', tool: 'fs.move', args: { from: `${d}/open.docx`, to: `${d}/Dest/open.docx` } },
      { id: 'm2', tool: 'fs.move', args: { from: `${d}/other.txt`, to: `${d}/Dest/other.txt` } },
    ];
    await mock.enqueue(page, reply(moves), reply([{ id: 'del', tool: 'fs.delete', args: { path: `${d}/open.docx` } }]), 'It is in use.');
    await userSends(page, 'move them');
    const task = await taskOf(g, tab);
    await allowAll(panel, 'task');
    const r1 = parseResults(await mock.waitResults(page, 1));
    expect(statuses(r1)).toEqual({ m1: 'error', m2: 'skipped' });
    expect(diff(before, await snapshot(dir))).toEqual([]);
    // A delete of the open file: approval, then a clean failure.
    await allowAll(panel);
    const r2 = parseResults(await mock.waitResults(page, 2));
    expect(r2.get('del')?.status).toBe('error');
    expect(diff(before, await snapshot(dir))).toEqual([]);
    expect((await journal(g, task)).filter((e) => e.status === 'done')).toHaveLength(0);
    // Released: the same moves work, and undo puts them back.
    await lock.release();
    // The AI's prose reply to the last results ended that task; the user's retry is a new task.
    await waitState(g, task, 'done');
    const mark = g.engine.mark();
    await mock.enqueue(page, reply(moves.map((m) => ({ ...m, id: `${m.id}b` }))), 'Moved.');
    await userSends(page, 'try again, it is closed now');
    const t2 = (await g.engine.waitTask((t) => t.tab === tab && t.state === 'running', { since: mark })).task as string;
    await allowAll(panel, 'task');
    await waitState(g, t2, 'done');
    expect((await readdir(path.join(dir, 'Dest'))).sort()).toEqual(['open.docx', 'other.txt']);
    const undo = await g.engine.cmd('undo', { task: t2 });
    expect(undo.failed).toEqual([]);
    expect(diff(before, await snapshot(dir))).toEqual([]);
  } finally {
    await lock.release();
  }
});

test('read-only files: move, delete and overwrite either work and undo cleanly, or fail and change nothing', async ({ g }) => {
  const dir = await g.folder('ro');
  for (const n of ['move-me.txt', 'delete-me.txt', 'overwrite-me.txt']) {
    await writeFile(path.join(dir, n), `read-only ${n}`);
    await setReadOnly(path.join(dir, n), true);
  }
  await mkdir(path.join(dir, 'Dest'));
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'mv', tool: 'fs.move', args: { from: `${d}/move-me.txt`, to: `${d}/Dest/move-me.txt` } }]),
    reply([{ id: 'del', tool: 'fs.delete', args: { path: `${d}/delete-me.txt` } }]),
    reply([{ id: 'ow', tool: 'fs.write', args: { path: `${d}/overwrite-me.txt`, content: 'new content', overwrite: true } }]),
    'Done.',
  );
  await userSends(page, 'tidy');
  const task = await taskOf(g, tab);
  await allowAll(panel);
  await allowAll(panel);
  await allowAll(panel);
  await waitState(g, task, 'done');
  const res = (await mock.results(page)).map((r) => [...parseResults(r).values()][0]!.status);
  const now = await snapshot(dir);
  // What the AI was told matches the disk.
  expect(res[0] === 'ok').toBe(now.has('Dest/move-me.txt') && !now.has('move-me.txt'));
  expect(res[1] === 'ok').toBe(!now.has('delete-me.txt'));
  expect(res[2] === 'ok').toBe(now.get('overwrite-me.txt')?.sha !== before.get('overwrite-me.txt')?.sha);
  for (const [i, s] of res.entries()) expect(['ok', 'error'], `call ${i}`).toContain(s);
  test.info().annotations.push({ type: 'statuses', description: res.join(', ') });
  const undo = await g.engine.cmd('undo', { task });
  expect(undo.failed).toEqual([]);
  expect(diff(before, await snapshot(dir))).toEqual([]);
  for (const n of ['move-me.txt', 'delete-me.txt']) expect(isReadOnly(path.join(dir, n)), `${n} keeps read-only`).toBe(true);
});

/** The next reply streams one chunk and then waits, so the test can act mid-task. */
function stalled(text: string): { text: string; chunks: number; stallAfterChunks: number; delayMs: number } {
  return { text, chunks: 3, stallAfterChunks: 1, delayMs: 30 };
}

async function waitStalled(page: Page): Promise<void> {
  await expect
    .poll(async () => (await mock.messages(page)).filter((m) => m.role === 'assistant' && m.status === 'streaming').length)
    .toBe(1);
}

test('the granted folder is renamed mid-task: the grant follows the folder, the old name is outside, nothing is lost', async ({ g }) => {
  const dir = await g.folder('Granted');
  await g.grant(dir);
  const d = fwd(dir);
  const renamed = path.join(g.filesDir, 'Granted renamed');
  const r = fwd(renamed);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'w1', tool: 'fs.write', args: { path: `${d}/a.txt`, content: 'a' } }]),
    stalled(reply([{ id: 'w2', tool: 'fs.write', args: { path: `${d}/b.txt`, content: 'b' } }])),
    reply([{ id: 'w3', tool: 'fs.write', args: { path: `${r}/c.txt`, content: 'c' } }]),
    'Done.',
  );
  await userSends(page, 'write files');
  const task = await taskOf(g, tab);
  await allowAll(panel, 'task');
  await mock.waitResults(page, 1);
  // While the AI is answering, the user renames the folder.
  await waitStalled(page);
  await rename(dir, renamed);
  await mock.resume(page);
  await waitState(g, task, 'done');
  const res = await mock.results(page);
  expect(parseResults(res[1]!).get('w2')?.status).toBe('blocked');
  expect(parseResults(res[2]!).get('w3')?.status).toBe('ok');
  expect(existsSync(dir)).toBe(false);
  expect((await readdir(renamed)).sort()).toEqual(['a.txt', 'c.txt']);
  const undo = await g.engine.cmd('undo', { task });
  // c.txt is undone; a.txt was recorded under the old name: undone or reported, never lost elsewhere.
  expect(existsSync(path.join(renamed, 'c.txt'))).toBe(false);
  const leftA = existsSync(path.join(renamed, 'a.txt'));
  expect(leftA).toBe(undo.failed.some((f: { path: string }) => f.path.endsWith('a.txt')));
  expect(await readdir(g.filesDir)).toEqual(['Granted renamed']);
});

test('the granted folder is deleted mid-task and a new one made with the same name: the new folder is not granted', async ({ g }) => {
  const dir = await g.folder('Granted');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'w1', tool: 'fs.write', args: { path: `${d}/a.txt`, content: 'a' } }]),
    stalled(reply([{ id: 'w2', tool: 'fs.write', args: { path: `${d}/b.txt`, content: 'b' } }])),
    reply([{ id: 'l', tool: 'fs.list', args: { path: d } }]),
    'Done.',
  );
  await userSends(page, 'write files');
  const task = await taskOf(g, tab);
  await allowAll(panel, 'task');
  await mock.waitResults(page, 1);
  await waitStalled(page);
  await rm(dir, { recursive: true, force: true });
  await mkdir(dir);
  await mock.resume(page);
  await waitState(g, task, 'done');
  const res = await mock.results(page);
  expect(parseResults(res[1]!).get('w2')?.status).toBe('blocked');
  expect(parseResults(res[2]!).get('l')?.status).toBe('blocked');
  expect(await readdir(dir)).toEqual([]);
  const undo = await g.engine.cmd('undo', { task });
  expect(undo.restored).toBe(0);
  expect(undo.failed.length).toBe(1);
  expect(await readdir(dir)).toEqual([]);
});

test('files change between the approval and the click: the stale approval does not run', async ({ g }) => {
  const dir = await g.folder('toctou');
  const outside = await g.folder('outside');
  await writeFile(path.join(outside, 'precious.txt'), 'outside the scope');
  await writeFile(path.join(dir, 'report.txt'), 'small report');
  await mkdir(path.join(dir, 'old'));
  await writeFile(path.join(dir, 'old', 'one.txt'), 'one');
  await mkdir(path.join(dir, 'junk'));
  await writeFile(path.join(dir, 'junk', 'x.tmp'), 'x');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'd1', tool: 'fs.delete', args: { path: `${d}/report.txt` } }]),
    reply([{ id: 'd2', tool: 'fs.delete', args: { path: `${d}/old` } }]),
    reply([{ id: 'd3', tool: 'fs.delete', args: { path: `${d}/junk` } }]),
    'Done.',
  );
  await userSends(page, 'clean up');
  const task = await taskOf(g, tab);
  // 1: the file grows after the preview.
  await expect(panel.getByTestId('approval')).toBeVisible();
  await writeFile(path.join(dir, 'report.txt'), 'small report, now with a whole new chapter the user just wrote');
  await allowAll(panel);
  // 2: a file is added to the folder after the preview.
  await expect(panel.getByTestId('approval')).toBeVisible();
  await writeFile(path.join(dir, 'old', 'important-new.txt'), 'just saved');
  await allowAll(panel);
  // 3: the folder is swapped for a junction to a folder outside the scope.
  await expect(panel.getByTestId('approval')).toBeVisible();
  await rm(path.join(dir, 'junk'), { recursive: true });
  execFileSync('cmd.exe', ['/d', '/c', 'mklink', '/J', path.join(dir, 'junk'), outside], { stdio: 'ignore' });
  await allowAll(panel);
  await waitState(g, task, 'done');
  const res = (await mock.results(page)).map((r) => [...parseResults(r).values()][0]!.status);
  expect(res).toEqual(['blocked', 'blocked', 'blocked']);
  expect(await readFile(path.join(dir, 'report.txt'), 'utf8')).toContain('whole new chapter');
  expect((await readdir(path.join(dir, 'old'))).sort()).toEqual(['important-new.txt', 'one.txt']);
  expect(await readFile(path.join(outside, 'precious.txt'), 'utf8')).toBe('outside the scope');
  expect(existsSync(path.join(dir, 'junk'))).toBe(true);
  expect((await journal(g, task)).filter((e) => e.status === 'done')).toHaveLength(0);
});

test("Galamay's own data folder inside a granted folder cannot be read, listed or changed", async ({ g }) => {
  // The sandbox holds the data folder; grant the whole sandbox.
  await g.grant(g.sandbox);
  const data = fwd(g.dataDir);
  const before = await snapshot(g.dataDir).then((s) => [...s.keys()].filter((k) => !k.startsWith('journal.db')));
  const { page, tab } = await g.openChat();
  const tries: Array<[string, Record<string, unknown>]> = [
    ['fs.list', { path: data }],
    ['fs.read', { path: `${data}/journal.db` }],
    ['fs.list', { path: `${data}/trash` }],
    ['fs.write', { path: `${data}/blobs/planted.txt`, content: 'x' }],
    ['fs.delete', { path: `${data}/journal.db` }],
    ['fs.move', { from: `${data}/trash`, to: `${fwd(g.filesDir)}/stolen-trash` }],
    ['fs.copy', { from: `${data}/journal.db`, to: `${fwd(g.filesDir)}/journal-copy.db` }],
  ];
  await mock.enqueue(page, ...tries.map(([tool, args], i) => reply([{ id: `t${i}`, tool, args }])), 'ok');
  await userSends(page, 'look around');
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done', 60_000);
  const res = (await mock.results(page)).map((r, i) => parseResults(r).get(`t${i}`)?.status);
  expect(res).toEqual(tries.map(() => 'blocked'));
  const after = await snapshot(g.dataDir).then((s) => [...s.keys()].filter((k) => !k.startsWith('journal.db')));
  expect(after).toEqual(before);
  expect(existsSync(path.join(g.filesDir, 'journal-copy.db'))).toBe(false);
  await sleep(10);
});

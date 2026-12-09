/**
 * Flow 1, the whole story: organize a downloads folder of a few hundred real
 * files over several steps, with approvals in the side panel, results typed
 * into the chat, a prose reply that ends the task, and an undo from the side
 * panel that puts every byte back.
 */
import path from 'node:path';
import { readFile, stat } from 'node:fs/promises';
import { test, expect, mock, userSends, reply, parseResults } from '../lib/harness.ts';
import { makeDownloads, snapshot, diff, fwd, sha256 } from '../lib/files.ts';
import { allowAll, undoTask, taskOf, waitState, statuses } from '../lib/steps.ts';

const CATEGORY: Record<string, string> = {
  '.png': 'Images',
  '.bmp': 'Images',
  '.txt': 'Documents',
  '.csv': 'Documents',
  '.json': 'Documents',
  '.pdf': 'Documents',
  '.md': 'Documents',
  '.zip': 'Archives',
  '.mp3': 'Audio',
  '.bin': 'Other',
};

test('organize a downloads folder of 300 real files, then undo it all from the side panel', async ({ g }) => {
  test.setTimeout(300_000);
  const dl = await g.folder('Downloads');
  const made = await makeDownloads(dl, 300);
  const before = await snapshot(dl);
  expect(before.size).toBeGreaterThan(300);
  await g.grant(dl);
  const d = fwd(dl);

  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);

  // What the AI will do: every top-level entry goes into a category folder.
  const top = [...new Set(made.files.map((f) => f.rel.split('/')[0]!))].sort();
  const sizes = new Map<string, number>();
  for (const f of made.files) if (!f.rel.includes('/')) sizes.set(f.rel, (await stat(path.join(dl, f.rel))).size);
  const target = (name: string): string => {
    if (name === 'old project') return 'Other';
    if (name === 'CaseTest') return 'Documents';
    if (sizes.get(name) === 0) return 'Empty files';
    return CATEGORY[path.extname(name).toLowerCase()] ?? 'Other';
  };
  const folders = [...new Set(top.map(target))].sort();
  const moves = top.map((name) => ({ name, to: `${target(name)}/${name}` }));
  // Moving a whole folder asks every time (protocol section 7 item 7), so the AI moves the files
  // first, in batches of 50, and the folders in a last batch of their own.
  const isFolder = (name: string): boolean => made.files.some((f) => f.rel.startsWith(`${name}/`));
  const fileMoves = moves.filter((m) => !isFolder(m.name));
  const folderMoves = moves.filter((m) => isFolder(m.name));
  expect(folderMoves.map((m) => m.name).sort()).toEqual(['CaseTest', 'old project']);
  const moveBatches: Array<typeof moves> = [];
  for (let i = 0; i < fileMoves.length; i += 50) moveBatches.push(fileMoves.slice(i, i + 50));
  moveBatches.push(folderMoves);
  expect(moveBatches.length).toBeGreaterThanOrEqual(6);

  // The second listing asks for the exact offset the first page names, as a
  // model reading the result would; it is written when the AI starts it.
  const secondPage = [
    "const fence = '\\u0060\\u0060\\u0060';",
    "const first = sent.filter((t) => t.startsWith('[galamay results]')).at(-1) || '';",
    "const m = /call fs\\.list with \"offset\": (\\d+)/.exec(first);",
    "const call = { id: 'list2', tool: 'fs.list', args: { path: ctx.path, offset: m ? Number(m[1]) : -1 } };",
    "return 'There is a second page.\\n\\n' + fence + 'galamay\\n' + JSON.stringify({ calls: [call] }) + '\\n' + fence;",
  ].join('\n');
  const replies = [
    reply([{ id: 'list1', tool: 'fs.list', args: { path: d } }], 'Let me look at your Downloads folder first.'),
    'second page',
    reply(
      folders.map((f, i) => ({ id: `mk${i}`, tool: 'fs.mkdir', args: { path: `${d}/${f}` } })),
      'I will make one folder per kind of file.',
    ),
    ...moveBatches.map((b, k) =>
      reply(
        b.map((m, i) => ({ id: `mv${k}_${i}`, tool: 'fs.move', args: { from: `${d}/${m.name}`, to: `${d}/${m.to}` } })),
        `Moving batch ${k + 1} of ${moveBatches.length}.`,
      ),
    ),
    `Done. I sorted ${top.length} items into ${folders.length} folders: ${folders.join(', ')}.`,
  ];
  await mock.enqueue(page, replies[0]!);
  await mock.enqueueFn(page, 1, secondPage, { path: d });
  await mock.enqueue(page, ...replies.slice(2));
  await userSends(page, 'Please organize my Downloads folder by kind of file.');

  // The instruction block went in front of the user's first message and names the folder.
  const first = (await mock.sent(page))[0] ?? '';
  expect(first.startsWith('[galamay instructions]')).toBe(true);
  expect(first).toContain(d);
  expect(first.endsWith('Please organize my Downloads folder by kind of file.')).toBe(true);

  const task = await taskOf(g, tab);
  // Listing needs no approval; the folders do. "For this task" covers the other mkdirs.
  await allowAll(panel, 'task');
  // The first batch of moves asks again (another tool); later batches of file moves run on the
  // remembered approval. The folders' batch asks once more: a folder move is never remembered.
  await allowAll(panel, 'task');
  await allowAll(panel);
  await waitState(g, task, 'done', 180_000);
  // The extension's own record has the end at once; the side panel should
  // show it within the usual 15 seconds. (Checked softly, so undo below
  // still runs; the panel's delay is recorded.)
  const doneAt = Date.now();
  await expect.poll(async () => (await g.extState())?.tasks?.[task]?.state, { timeout: 15_000 }).toBe('done');
  const extLag = Date.now() - doneAt;
  await expect.soft(panel.getByTestId('task-state'), 'the side panel shows the finished task within 15 s of the extension knowing it').toHaveText('Done', { timeout: 15_000 });
  await expect(panel.getByTestId('task-state')).toHaveText('Done', { timeout: 120_000 });
  test.info().annotations.push({ type: 'side panel delay', description: `extension state after ${extLag} ms, side panel after ${Date.now() - doneAt} ms, ${await panel.getByTestId('card').count()} cards shown` });

  // Only three approvals were asked for: the folders, the first file moves, the folder moves.
  expect(g.engine.events((e) => e.event === 'approval_pending' && e.task === task).length).toBe(3);

  // Every result went back into the chat, all ok.
  const results = await mock.results(page);
  expect(results).toHaveLength(replies.length - 1);
  // The first page named where the second starts, and the second started there.
  const firstOffset = Number(/call fs\.list with "offset": (\d+)/.exec(results[0]!)?.[1] ?? NaN);
  expect(firstOffset).toBeGreaterThan(0);
  expect(results[1]).toContain(`of them, from offset ${firstOffset}.`);
  for (const r of results) {
    const parsed = parseResults(r);
    expect(parsed.size).toBeGreaterThan(0);
    for (const [id, v] of parsed) expect(v.status, `call ${id}`).toBe('ok');
  }
  expect(statuses(parseResults(results.at(-1)!))).toEqual(
    Object.fromEntries(moveBatches.at(-1)!.map((_, i) => [`mv${moveBatches.length - 1}_${i}`, 'ok'])),
  );

  // The bytes on disk: every file is in its folder, unchanged.
  const after = await snapshot(dl);
  for (const [rel, entry] of before) {
    const [head, ...rest] = rel.split('/');
    const moved = [target(head!), head!, ...rest].join('/');
    const now = after.get(moved);
    expect(now, `${rel} should now be at ${moved}`).toBeDefined();
    expect(now!.type).toBe(entry.type);
    expect(now!.sha).toBe(entry.sha);
  }
  for (const name of top) expect(after.has(name), `${name} left at the top`).toBe(false);
  if (made.caseSensitive) {
    const docs = path.join(dl, 'Documents', 'CaseTest');
    expect(sha256(await readFile(path.join(docs, 'Report.txt')))).toBe(before.get('CaseTest/Report.txt')!.sha);
    expect(sha256(await readFile(path.join(docs, 'REPORT.txt')))).toBe(before.get('CaseTest/REPORT.txt')!.sha);
  }

  // Undo the whole task from the side panel.
  await undoTask(panel);
  await expect(panel.getByTestId('undo-restored')).toBeVisible({ timeout: 120_000 });
  const report = await g.engine.waitEvent((e) => e.event === 'undo_report' && e.task === task, { timeoutMs: 120_000 });
  expect(report.failed).toEqual([]);
  expect(report.restored).toBe(top.length + folders.length);
  await expect(panel.getByTestId('undo-restored')).toHaveText(`Restored ${top.length + folders.length} changes.`);
  await expect(panel.getByTestId('undo-failed')).toHaveCount(0);

  // Byte for byte what it was.
  const restored = await snapshot(dl);
  expect(diff(before, restored)).toEqual([]);
});

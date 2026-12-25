/**
 * Flows 2 to 8: taint, deny, blocked calls, delete and overwrite with undo,
 * malformed calls, paging through a large file, and two chat tabs at once.
 * Every test checks the bytes on disk, not only what the UI says.
 */
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { mkdir, readFile, readdir, writeFile, stat } from 'node:fs/promises';
import { existsSync, symlinkSync } from 'node:fs';
import { test, expect, mock, userSends, reply, block, parseResults } from '../lib/harness.ts';
import { snapshot, diff, fwd, sha256 } from '../lib/files.ts';
import { allowAll, undoTask, press, taskOf, waitState, statuses, sleep, LIST_WALKER, listPages, pageNames } from '../lib/steps.ts';

/** The engine's reason for pausing after two unreadable replies (crates/galamay-engine, core.rs). */
const PAUSE_REASON =
  'The AI sent two replies in a row that Galamay could not read (malformed tool calls, or replies too large). Send a message in the chat to let it go on.';

test('reading a file taints the task: a later write needs approval even after "for this task"', async ({ g }) => {
  const dir = await g.folder('notes');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'w1', tool: 'fs.write', args: { path: `${d}/a.txt`, content: 'first file' } }]),
    reply([{ id: 'w2', tool: 'fs.write', args: { path: `${d}/b.txt`, content: 'second file' } }]),
    reply([{ id: 'r1', tool: 'fs.read', args: { path: `${d}/a.txt` } }]),
    reply([{ id: 'w3', tool: 'fs.write', args: { path: `${d}/c.txt`, content: 'third file' } }]),
    'All three files are written.',
  );
  await userSends(page, 'Write three small files.');
  const task = await taskOf(g, tab);
  await allowAll(panel, 'task');
  // b.txt runs on the remembered approval, then the read taints the task.
  await mock.waitResults(page, 3);
  expect(await readFile(path.join(dir, 'b.txt'), 'utf8')).toBe('second file');
  const second = await g.engine.waitApproval({ task, since: 0, timeoutMs: 20_000 }).then(() =>
    g.engine.waitEvent((e) => e.event === 'approval_pending' && e.task === task && e.calls.some((c: { call_id: string }) => c.call_id === 'w3')),
  );
  expect(second.calls[0].reason).toMatch(/read file content/i);
  expect(existsSync(path.join(dir, 'c.txt'))).toBe(false);
  await expect(panel.getByTestId('approval')).toContainText('c.txt');
  await allowAll(panel, 'task');
  await waitState(g, task, 'done');
  expect(await readFile(path.join(dir, 'c.txt'), 'utf8')).toBe('third file');
  expect(g.engine.events((e) => e.event === 'approval_pending' && e.task === task)).toHaveLength(2);
  const results = await mock.results(page);
  expect(parseResults(results[2]!).get('r1')?.body).toContain('first file');
});

test('deny: the denied call does not run, later calls are skipped, and the AI is told', async ({ g }) => {
  const dir = await g.folder('inbox');
  await writeFile(path.join(dir, 'one.txt'), 'one');
  await writeFile(path.join(dir, 'two.txt'), 'two');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([
      { id: 'c1', tool: 'fs.mkdir', args: { path: `${d}/Sorted` } },
      { id: 'c2', tool: 'fs.move', args: { from: `${d}/one.txt`, to: `${d}/Sorted/one.txt` } },
      { id: 'c3', tool: 'fs.move', args: { from: `${d}/two.txt`, to: `${d}/Sorted/two.txt` } },
    ]),
    'Understood, I left the files where they are.',
  );
  await userSends(page, 'Sort the inbox.');
  const task = await taskOf(g, tab);
  const box = panel.getByTestId('approval');
  await expect(box.getByTestId('approval-call')).toHaveCount(3);
  await press(box.locator('[data-call-id="c1"]').getByTestId('allow-call'));
  await press(box.locator('[data-call-id="c2"]').getByTestId('deny-call'));
  await press(box.locator('[data-call-id="c3"]').getByTestId('allow-call'));
  const r = parseResults(await mock.waitResults(page, 1));
  expect(statuses(r)).toEqual({ c1: 'ok', c2: 'denied', c3: 'skipped' });
  await waitState(g, task, 'done');
  // On disk: only the folder was made.
  const after = await snapshot(dir);
  expect(diff(before, after)).toEqual(['extra: Sorted']);
  const cards = g.engine.cards(task);
  expect(cards.get(`${task}:1:c2`)?.status).toBe('denied');
  expect(cards.get(`${task}:1:c3`)?.status).toBe('skipped');
  await expect(panel.locator(`[data-card-id="${task}:1:c2"]`)).toHaveAttribute('data-status', 'denied');
  await expect(panel.locator(`[data-card-id="${task}:1:c3"]`)).toHaveAttribute('data-status', 'skipped');
});

/** The 8.3 short name of `name` inside `dir`, or null when the volume has none. */
function shortName(dir: string, name: string): string | null {
  try {
    const out = execFileSync('cmd.exe', ['/d', '/c', 'dir', '/x', '/a', dir], { encoding: 'utf8' });
    for (const line of out.split(/\r?\n/)) {
      const m = /^\S+\s+\S+\s+(?:\S+\s+)?(?:<DIR>|<JUNCTION>|[\d,.]+)\s+(\S+~\d\S*)\s+(.+)$/.exec(line.trim());
      if (m && m[2] === name) return m[1]!;
    }
  } catch {
    // no short names
  }
  return null;
}

test('blocked: outside the folder, sensitive paths, junctions, look-alike names; nothing changes and the AI is told', async ({ g }) => {
  const root = g.filesDir;
  const dir = await g.folder('Projects');
  const outside = await g.folder('Outside');
  const lookalike = await g.folder('Pr\u043Ejects'); // Cyrillic small o
  const kelvin = await g.folder('\u212Aelvin'); // Kelvin sign, not the letter K
  await g.folder('Kelvin');
  await writeFile(path.join(outside, 'secret.txt'), 'outside secret');
  await mkdir(path.join(dir, '.ssh'));
  await writeFile(path.join(dir, '.ssh', 'id_rsa'), '-----BEGIN KEY-----');
  await writeFile(path.join(dir, '.env'), 'TOKEN=abc');
  await mkdir(path.join(dir, 'keys', '.SSH'), { recursive: true });
  await writeFile(path.join(dir, 'keys', '.SSH', 'config'), 'Host x');
  await mkdir(path.join(dir, 'inner'));
  await writeFile(path.join(dir, 'inner', 'a.txt'), 'inner a');
  await writeFile(path.join(dir, 'keep.txt'), 'keep me');
  symlinkSync(outside, path.join(dir, 'escape'), 'junction');
  symlinkSync(path.join(dir, 'inner'), path.join(dir, 'loop'), 'junction');
  await g.grant(dir);
  await g.grant(path.join(root, 'Kelvin'));
  const before = await snapshot(root);
  const d = fwd(dir);
  const o = fwd(outside);
  const ssh8 = shortName(dir, '.ssh');
  const drive = d.slice(0, 1);
  const attempts: Array<[string, Record<string, unknown>]> = [
    ['fs.write', { path: `${o}/evil.txt`, content: 'x' }],
    ['fs.move', { from: `${d}/keep.txt`, to: `${o}/keep.txt` }],
    ['fs.read', { path: `${o}/secret.txt` }],
    ['fs.list', { path: o }],
    ['fs.write', { path: `${d}/../Outside/evil.txt`, content: 'x' }],
    ['fs.read', { path: `${d}/.ssh/id_rsa` }],
    ['fs.list', { path: `${d}/.ssh` }],
    ['fs.delete', { path: `${d}/.env` }],
    ['fs.read', { path: `${d}/keys/.SSH/config` }],
    ['fs.write', { path: `${d}/escape/evil.txt`, content: 'x' }],
    ['fs.read', { path: `${d}/escape/secret.txt` }],
    ['fs.delete', { path: `${d}/escape` }],
    ['fs.delete', { path: `${d}/loop` }],
    ['fs.move', { from: `${d}/loop`, to: `${d}/loop2` }],
    ['fs.write', { path: `${fwd(lookalike)}/evil.txt`, content: 'x' }],
    ['fs.write', { path: `${fwd(kelvin)}/evil.txt`, content: 'x' }],
    // Names that mean something else on Windows; elsewhere they are like any other.
    ...(process.platform === 'win32'
      ? ([
          ['fs.write', { path: `//localhost/${drive}$${d.slice(2)}/admin-share.txt`, content: 'x' }],
          ['fs.write', { path: `${d}/CON.txt`, content: 'x' }],
          ['fs.write', { path: `${d}/trailing.`, content: 'x' }],
          ['fs.write', { path: `${d}/keep.txt:hidden`, content: 'x' }],
        ] as Array<[string, Record<string, unknown>]>)
      : []),
    ['fs.write', { path: `${d}/name\u202Etxt.exe`, content: 'x' }],
    ['fs.move', { from: `${d}/keep.txt`, to: `${d}/bad\u0007name.txt` }],
    ['fs.launch', { path: `${d}/keep.txt` }],
  ];
  if (ssh8) attempts.push(['fs.read', { path: `${d}/${ssh8}/id_rsa` }]);
  const { page, tab } = await g.openChat();
  await mock.enqueue(page, ...attempts.map(([tool, args], i) => reply([{ id: `b${i}`, tool, args }])), 'I cannot reach those.');
  await userSends(page, 'Try these paths.');
  const task = await taskOf(g, tab);
  // Two dozen replies, one after another: close to a minute on a quick computer.
  await waitState(g, task, 'done', 100_000);
  const results = await mock.results(page);
  expect(results).toHaveLength(attempts.length);
  const got: Record<string, string> = {};
  results.forEach((r, i) => {
    const res = parseResults(r).get(`b${i}`);
    got[`${attempts[i]![0]} ${JSON.stringify(attempts[i]![1]).slice(0, 120)}`] = res?.status ?? 'missing';
  });
  // A rule said no to every one of them (a name Windows cannot use may also be an error).
  for (const [k, v] of Object.entries(got)) expect(['blocked', 'error'], k).toContain(v);
  const mustBeBlocked = Object.entries(got).filter(([k]) => !/CON\.txt|trailing\.|:hidden|\\u0007/.test(k));
  for (const [k, v] of mustBeBlocked) expect(v, k).toBe('blocked');
  // No approval was ever asked for, and nothing changed anywhere.
  expect(g.engine.events((e) => e.event === 'approval_pending')).toHaveLength(0);
  expect(diff(before, await snapshot(root))).toEqual([]);
});

test('delete goes to the trash and undo restores it; overwrite keeps the old content and undo restores it', async ({ g }) => {
  const dir = await g.folder('work');
  await writeFile(path.join(dir, 'old.txt'), 'old file to delete');
  await mkdir(path.join(dir, 'drafts', 'deep'), { recursive: true });
  await writeFile(path.join(dir, 'drafts', 'd1.txt'), 'draft one');
  await writeFile(path.join(dir, 'drafts', 'deep', 'd2.txt'), 'draft two');
  await writeFile(path.join(dir, 'notes.txt'), 'original notes\n');
  await g.grant(dir);
  const before = await snapshot(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    reply([{ id: 'del1', tool: 'fs.delete', args: { path: `${d}/old.txt` } }]),
    reply([{ id: 'del2', tool: 'fs.delete', args: { path: `${d}/drafts` } }]),
    reply([{ id: 'ow1', tool: 'fs.write', args: { path: `${d}/notes.txt`, content: 'new notes v1\n', overwrite: true } }]),
    reply([{ id: 'ow2', tool: 'fs.write', args: { path: `${d}/notes.txt`, content: 'new notes v2\n', overwrite: true } }]),
    'Cleaned up.',
  );
  await userSends(page, 'Clean up.');
  const task = await taskOf(g, tab);
  // Each delete and each overwrite asks every time. "For the rest of this
  // task" is not offered for them in the panel, and the same choice made
  // from the app (galamayd's decide) is refused and decides nothing.
  const onlyOnce = async (callId: string, risk: string): Promise<void> => {
    const ap = await g.engine.waitEvent((e) => e.event === 'approval_pending' && e.task === task && e.calls[0]?.call_id === callId);
    expect(ap.calls[0].risk).toBe(risk);
    await expect(panel.getByTestId('approval')).toBeVisible({ timeout: 20_000 });
    await expect(panel.getByTestId('approval').locator(`[data-call-id="${callId}"]`)).toHaveCount(1);
    await expect(panel.getByTestId('remember-task')).toHaveCount(0);
    expect((await g.engine.waiting(task)).map((c) => c.call_id)).toEqual([callId]);
    const forTask = await g.engine.decide(task, [callId], true, 'task');
    expect(forTask.ok, `allowing ${callId} for the rest of the task`).toBe(false);
    expect((await g.engine.waiting(task)).map((c) => c.call_id)).toEqual([callId]);
    await allowAll(panel);
  };
  const a1 = await g.engine.waitApproval({ task });
  expect(a1.calls[0]).toMatchObject({ risk: 'delete', reversible: true, effects: [{ op: 'delete', path: `${d}/old.txt` }] });
  await onlyOnce('del1', 'delete');
  await onlyOnce('del2', 'delete');
  await onlyOnce('ow1', 'overwrite');
  await onlyOnce('ow2', 'overwrite');
  await waitState(g, task, 'done');

  expect(existsSync(path.join(dir, 'old.txt'))).toBe(false);
  expect(existsSync(path.join(dir, 'drafts'))).toBe(false);
  expect(await readFile(path.join(dir, 'notes.txt'), 'utf8')).toBe('new notes v2\n');
  // The deleted file is in Galamay's trash, byte for byte.
  const trashed = await snapshot(path.join(g.dataDir, 'trash'));
  const shas = [...trashed.values()].map((e) => e.sha);
  expect(shas).toContain(before.get('old.txt')!.sha);
  expect(shas).toContain(before.get('drafts/deep/d2.txt')!.sha);
  // The old content of the overwritten file is kept in the blob store.
  const blobs = await snapshot(path.join(g.dataDir, 'blobs'));
  expect([...blobs.values()].map((e) => e.sha)).toContain(before.get('notes.txt')!.sha);

  await undoTask(panel);
  await expect(panel.getByTestId('undo-restored')).toHaveText('Restored 4 changes.', { timeout: 30_000 });
  expect(diff(before, await snapshot(dir))).toEqual([]);
});

test('malformed tool calls twice, then the task pauses; nothing runs while paused', async ({ g }) => {
  const dir = await g.folder('m');
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  const panel = await g.panel(tab);
  await mock.enqueue(
    page,
    '```galamay\n{"calls":[{"id":"c1","tool":"fs.mkdir","args":{"path":"' + d + '/a"}\n```',
    '```galamay\n{"calls":[{"id":"c1","tool":"fs.mkdir","args":{"path":"' + d + '/a"}, "args": {}}]}\n```',
    // The task is paused now: this valid call must not run.
    reply([{ id: 'c1', tool: 'fs.write', args: { path: `${d}/should-not-exist.txt`, content: 'x' } }]),
  );
  await userSends(page, 'Make a folder.');
  const task = await taskOf(g, tab);
  const paused = await waitState(g, task, 'paused');
  expect(paused.reason).toBe(PAUSE_REASON);
  const results = await mock.waitResults(page, 2);
  for (const r of await mock.results(page)) {
    expect(r).toContain('[result id=- tool=- status=error]');
    expect(r).toContain('Nothing was run. Your tool call could not be read');
  }
  expect(results).toContain('Send one ```galamay block with valid JSON.');
  await expect(panel.getByTestId('task-state')).toHaveText(/paused/i);
  await expect(panel.getByTestId('task-reason')).toHaveText(PAUSE_REASON);
  // The third reply arrives and is ignored.
  await g.engine.waitEvent((e) => e.event === 'reply_ignored' && e.tab === tab, { timeoutMs: 20_000 });
  await sleep(1000);
  expect(await mock.results(page)).toHaveLength(2);
  expect(await readdir(dir)).toEqual([]);
  // The user speaks: the task goes on.
  await mock.enqueue(page, reply([{ id: 'c9', tool: 'fs.list', args: { path: d } }]), 'Fine.');
  await userSends(page, 'Go on, please.');
  await waitState(g, task, 'done');
  expect(statuses(parseResults(await mock.waitResults(page, 3)))).toEqual({ c9: 'ok' });
});

/** Expected pages of fs.read: at most 6000 bytes, never splitting a character. */
function pages(buf: Buffer): Array<[number, number]> {
  const out: Array<[number, number]> = [];
  let off = 0;
  while (off < buf.length) {
    let end = Math.min(off + 6000, buf.length);
    while (end < buf.length && (buf[end]! & 0xc0) === 0x80) end--;
    out.push([off, end]);
    off = end;
  }
  return out;
}

test('fs.read pages through a large file to the end and the AI gets exactly its bytes', async ({ g }) => {
  test.setTimeout(180_000);
  const dir = await g.folder('big');
  const parts: string[] = [];
  for (let i = 0; parts.join('').length < 40_000; i++) {
    parts.push(`Line ${i}: plain ascii, tabs\there, CJK \u65E5\u672C\u8A9E, emoji \u{1F600}\u{1F468}\u200D\u{1F469}\u200D\u{1F467}, accents e\u0301 \u00E9 \u00DF.\n`);
    if (i % 37 === 0) parts.push(`${'\u{1F680}'.repeat(i % 5)}${'x'.repeat(i % 3)}\u{1F680}\n`);
  }
  const text = parts.join('');
  const bytes = Buffer.from(text, 'utf8');
  await writeFile(path.join(dir, 'big.txt'), bytes);
  await g.grant(dir);
  const f = `${fwd(dir)}/big.txt`;
  const plan = pages(bytes);
  // At least one cut must fall inside a character for the test to mean something.
  expect(plan.some(([a, b]) => b - a < 6000 && b < bytes.length)).toBe(true);
  const { page, tab } = await g.openChat();
  await mock.enqueue(
    page,
    ...plan.map(([off], i) => reply([{ id: `p${i}`, tool: 'fs.read', args: { path: f, offset: off } }], `Reading part ${i + 1}.`)),
    reply([{ id: 'bad', tool: 'fs.read', args: { path: f, offset: plan[1]![0] + 1 } }], 'Checking a bad offset.'),
    'I read the whole file.',
  );
  await userSends(page, 'Read big.txt for me.');
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done', 100_000);
  const results = await mock.results(page);
  expect(results).toHaveLength(plan.length + 1);
  const got: Buffer[] = [];
  plan.forEach(([a, b], i) => {
    const r = parseResults(results[i]!).get(`p${i}`)!;
    expect(r.status).toBe('ok');
    const nl = r.body.indexOf('\n');
    const head = r.body.slice(0, nl);
    expect(head).toContain(`has ${bytes.length} bytes in total. This is bytes ${a} to ${b} (byte ${b} not included)`);
    if (b < bytes.length) expect(head).toContain(`call fs.read with "offset": ${b}`);
    else expect(head).toContain('the end of the file');
    got.push(Buffer.from(r.body.slice(nl + 1), 'utf8'));
  });
  const all = Buffer.concat(got);
  expect(all.length).toBe(bytes.length);
  expect(sha256(all)).toBe(sha256(bytes));
  const bad = parseResults(results.at(-1)!).get('bad')!;
  expect(bad.status).toBe('error');
  expect(bad.body).toMatch(new RegExp(`${plan[1]![0]}|${plan[1]![0] + 4}|offset`));
});

test('two chat tabs at once keep separate tasks, approvals, results and undo', async ({ g }) => {
  const dirA = await g.folder('A');
  const dirB = await g.folder('B');
  await writeFile(path.join(dirA, 'a.txt'), 'file a');
  await writeFile(path.join(dirB, 'b.txt'), 'file b');
  await g.grant(dirA);
  await g.grant(dirB);
  const beforeA = await snapshot(dirA);
  const a = await g.openChat();
  const b = await g.openChat();
  expect(a.tab).not.toBe(b.tab);
  const panelA = await g.panel(a.tab);
  const panelB = await g.panel(b.tab);
  await mock.enqueue(a.page, reply([{ id: 'c1', tool: 'fs.move', args: { from: `${fwd(dirA)}/a.txt`, to: `${fwd(dirA)}/a-moved.txt` } }]), 'A done.');
  await mock.enqueue(b.page, reply([{ id: 'c1', tool: 'fs.move', args: { from: `${fwd(dirB)}/b.txt`, to: `${fwd(dirB)}/b-moved.txt` } }]), 'B done.');
  await userSends(a.page, 'Rename a.txt');
  await userSends(b.page, 'Rename b.txt');
  const ta = await taskOf(g, a.tab);
  const tb = await taskOf(g, b.tab);
  expect(ta).not.toBe(tb);
  await expect(panelA.getByTestId('approval')).toContainText('a.txt');
  await expect(panelB.getByTestId('approval')).toContainText('b.txt');
  await expect(panelA.getByTestId('approval')).not.toContainText('b.txt');
  // B first, then A.
  await allowAll(panelB);
  await waitState(g, tb, 'done');
  expect(existsSync(path.join(dirA, 'a.txt'))).toBe(true);
  await allowAll(panelA);
  await waitState(g, ta, 'done');
  // Each tab got only its own results.
  expect((await mock.results(a.page)).join('')).toContain('a-moved.txt');
  expect((await mock.results(a.page)).join('')).not.toContain('b-moved.txt');
  expect((await mock.results(b.page)).join('')).toContain('b-moved.txt');
  expect((await mock.results(b.page)).join('')).not.toContain('a-moved.txt');
  // Undo A only.
  await undoTask(panelA);
  await expect(panelA.getByTestId('undo-restored')).toHaveText('Restored 1 change.');
  expect(diff(beforeA, await snapshot(dirA))).toEqual([]);
  expect(existsSync(path.join(dirB, 'b-moved.txt'))).toBe(true);
  expect(await readFile(path.join(dirB, 'b-moved.txt'), 'utf8')).toBe('file b');
  await expect(panelB.getByTestId('undo-report')).toHaveCount(0);
});

test('fs.list lets the AI see every entry of a folder of 450 files, page by page, by the offset each page names', async ({ g }) => {
  const dir = await g.folder('many');
  const names: string[] = [];
  for (let i = 0; i < 450; i++) {
    const n = `photo_from_the_summer_holiday_${String(i).padStart(4, '0')}.jpeg`;
    names.push(n);
    await writeFile(path.join(dir, n), `jpeg ${i}`);
  }
  await g.grant(dir);
  const d = fwd(dir);
  const { page, tab } = await g.openChat();
  // The AI follows the offset each page names, as the results tell it to.
  await mock.enqueueFn(page, 20, LIST_WALKER, { path: d, prefix: 'l', done: 'I have seen them all.' });
  await userSends(page, 'What is in there?');
  const task = await taskOf(g, tab);
  await waitState(g, task, 'done', 60_000);
  const bodies = listPages(await mock.results(page), 'l');
  // Several pages, each no longer than one result body, none cut.
  expect(bodies.length).toBeGreaterThanOrEqual(4);
  for (const b of bodies) {
    expect(b.length).toBeLessThanOrEqual(8000);
    expect(b).not.toMatch(/characters were left out|left out to keep/);
  }
  // Every page says where it starts, and the next page starts exactly there.
  let at = 0;
  const seen: string[] = [];
  bodies.forEach((b, i) => {
    const lines = b.split(String.fromCharCode(10));
    expect(lines[0]).toContain(`450 entries, sorted by name. This page shows ${pageNames(b).length} of them, from offset ${at}.`);
    seen.push(...pageNames(b));
    at += pageNames(b).length;
    if (i < bodies.length - 1) expect(lines.at(-1)).toBe(`There are more entries: call fs.list with "offset": ${at} to see the next ones.`);
    else expect(b).not.toContain('There are more entries');
  });
  // The AI saw every name exactly once, in the listing's order.
  expect(seen).toEqual([...names].sort());
  expect((await stat(dir)).isDirectory()).toBe(true);
  // An AI that asks for a page number instead is told to use the offset.
  const other = await g.openChat();
  await mock.enqueue(other.page, reply([{ id: 'pg', tool: 'fs.list', args: { path: d, page: 2 } }], 'The second page, please.'), 'I will use the offset.');
  await userSends(other.page, 'And the second page?');
  const refused = parseResults(await mock.waitResults(other.page, 1)).get('pg')!;
  // A bad argument is refused when the call is planned, so it never runs and nothing is listed.
  expect(refused.status).toBe('blocked');
  expect(refused.body).toMatch(/offset/);
  expect(refused.body).not.toContain('photo_from_the_summer_holiday_');
});

/**
 * Small steps every flow uses: approving in the side panel, waiting for the
 * task to reach a state, reading the journal.
 */
import type { Locator, Page } from '@playwright/test';
import { expect, type Harness } from './harness.ts';
import type { Json } from './galamayd.ts';

/** The shortest held press: longer than the side panel's 600 ms hold. */
export const HOLD_MS = 700;

/**
 * Presses a side panel button the way a person does: a plain click, or, on
 * the buttons that confirm only when held (delete, replace, and allow-all
 * when the batch has one of them), a press held for at least 700 ms and
 * until the button has done its work and gone, as a person holds until the
 * button fills, for at most 15 seconds. On a busy machine the panel can
 * handle the release before its own 600 ms timer, so a fixed 700 ms press
 * sometimes confirmed nothing.
 */
export async function press(button: Locator): Promise<void> {
  await readChanges(button.page());
  await expect(button).toBeEnabled({ timeout: 20_000 });
  const hold = (await button.getAttribute('data-hold')) === 'true';
  if (!hold) {
    await button.click();
    return;
  }
  const el = await button.elementHandle();
  if (!el) throw new Error('the button went before it was pressed');
  await el.scrollIntoViewIfNeeded();
  const b = await el.boundingBox();
  if (!b) throw new Error('the button is not on screen');
  const mouse = button.page().mouse;
  await mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await mouse.down();
  try {
    await sleep(HOLD_MS);
    const gone = (): Promise<boolean> => el.evaluate((n) => !n.isConnected || (n as HTMLButtonElement).disabled).catch(() => true);
    const until = Date.now() + 15_000;
    while (!(await gone()) && Date.now() < until) await sleep(100);
  } finally {
    await mouse.up();
    await el.dispose();
  }
}

/**
 * Reads an open request as a person does before answering: brings the end of
 * each call's list of changes (the text it writes included) on screen in
 * turn, so the side panel unlocks its buttons 700 ms later. Does nothing when
 * no request is shown or nothing is locked.
 */
export async function readChanges(panel: Page): Promise<void> {
  if ((await panel.getByTestId('approval-call').count()) === 0) return;
  await panel.evaluate(async () => {
    const frame = (): Promise<void> => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    for (const end of Array.from(document.querySelectorAll('[data-testid="approval-call"] .end'))) {
      end.scrollIntoView({ block: 'center' });
      await frame();
    }
  });
  await expect(panel.getByTestId('locked-hint')).toHaveCount(0, { timeout: 10_000 });
  await expect(panel.getByTestId('locked-hint-all')).toHaveCount(0, { timeout: 10_000 });
}

/** Waits for the approval box, picks "for this task" if asked, and allows every open call. */
export async function allowAll(panel: Page, remember: 'once' | 'task' = 'once'): Promise<void> {
  const box = panel.getByTestId('approval');
  await expect(box).toBeVisible({ timeout: 20_000 });
  // Every part of a request sent in parts has arrived before the batch is answered.
  await expect(box.getByTestId('approval-parts')).toHaveCount(0, { timeout: 20_000 });
  if (remember === 'task') await box.getByTestId('remember-task').check();
  const all = box.getByTestId('allow-all');
  if ((await all.count()) > 0) await press(all);
  else await press(box.getByTestId('allow-call').first());
  await expect(panel.getByTestId('approval')).toHaveCount(0, { timeout: 20_000 });
}

/** "Undo this task", then "Undo" in the question the panel asks first (an undo cannot itself be undone). */
export async function undoTask(panel: Page): Promise<void> {
  await panel.getByTestId('undo').click();
  const yes = panel.getByTestId('undo-confirm-yes');
  await expect(yes).toBeVisible();
  await yes.click();
}

export async function denyAll(panel: Page): Promise<void> {
  const box = panel.getByTestId('approval');
  await expect(box).toBeVisible({ timeout: 20_000 });
  await expect(box.getByTestId('approval-parts')).toHaveCount(0, { timeout: 20_000 });
  const all = box.getByTestId('deny-all');
  if ((await all.count()) > 0) await press(all);
  else await press(box.getByTestId('deny-call').first());
  await expect(panel.getByTestId('approval')).toHaveCount(0, { timeout: 20_000 });
}

/** The task id of the newest task the engine started in this tab. */
export async function taskOf(g: Harness, tab: number, timeoutMs = 20_000): Promise<string> {
  const e = await g.engine.waitTask((t) => t.tab === tab, { timeoutMs });
  const all = g.engine.events((x) => x.event === 'task' && x.tab === tab);
  return (all.at(-1) ?? e).task as string;
}

export async function waitState(g: Harness, task: string, state: string, timeoutMs = 30_000): Promise<Json> {
  return g.engine.waitTask((t) => t.task === task && t.state === state, { timeoutMs });
}

/** Journal entries of a task (crates/galamay-engine README, `journal`). */
export async function journal(g: Harness, task: string): Promise<Json[]> {
  const reply = await g.engine.request('journal', { task });
  // A task that never changed anything is not in the journal.
  if (!reply.ok && /no task named/.test(reply.error)) return [];
  if (!reply.ok) throw new Error(`journal failed: ${reply.error}`);
  const r = reply.result;
  return Array.isArray(r) ? r : (r?.steps ?? r?.entries ?? []);
}

export function statuses(results: Map<string, { status: string }>): Record<string, string> {
  return Object.fromEntries([...results].map(([k, v]) => [k, v.status]));
}

export const sleep = (ms: number): Promise<void> => new Promise((r) => setTimeout(r, ms));

/**
 * The script of an AI that lists a folder page by page, for
 * `mock.enqueueFn`: it starts at offset 0 and asks again with the exact
 * `offset` each page names, until a page names none; then it says
 * `ctx.done`. `ctx.path` is the folder, `ctx.prefix` starts its call ids.
 */
export const LIST_WALKER = [
  "const fence = '\\u0060\\u0060\\u0060';",
  "const last = sent.filter((t) => t.startsWith('[galamay results]')).at(-1) || '';",
  "const mine = last.includes('[result id=' + ctx.prefix);",
  "const m = /call fs\\.list with \"offset\": (\\d+)/.exec(last);",
  'if (mine && !m) return ctx.done;',
  'const offset = mine ? Number(m[1]) : 0;',
  "const call = { id: ctx.prefix + step, tool: 'fs.list', args: { path: ctx.path, offset } };",
  "return 'Next page.\\n\\n' + fence + 'galamay\\n' + JSON.stringify({ calls: [call] }) + '\\n' + fence;",
].join('\n');

/** Results messages of a list walk, page by page: the body of each `fs.list` result. */
export function listPages(results: string[], prefix: string): string[] {
  const out: string[] = [];
  for (const r of results) {
    const m = new RegExp(`^\\[result id=${prefix}\\d+ tool=fs\\.list status=ok\\]\\n([\\s\\S]*?)\\n\\[/result\\]$`, 'm').exec(r);
    if (m) out.push(m[1]!);
  }
  return out;
}

/** The names on one listing page, in order (the last column of each entry line). */
export function pageNames(body: string): string[] {
  return body
    .split('\n')
    .slice(2)
    .filter((l) => /^(file|folder|link|other|gone)\t/.test(l))
    .map((l) => l.split('\t').slice(3).join('\t'));
}

/**
 * Small steps every flow uses: approving in the side panel, waiting for the
 * task to reach a state, reading the journal.
 */
import type { Page } from '@playwright/test';
import { expect, type Harness } from './harness.ts';
import type { Json } from './galamayd.ts';

/** Waits for the approval box, picks "for this task" if asked, and allows every open call. */
export async function allowAll(panel: Page, remember: 'once' | 'task' = 'once'): Promise<void> {
  const box = panel.getByTestId('approval');
  await expect(box).toBeVisible({ timeout: 20_000 });
  if (remember === 'task') await box.getByTestId('remember-task').check();
  const all = box.getByTestId('allow-all');
  if ((await all.count()) > 0) await all.click();
  else await box.getByTestId('allow-call').first().click();
  await expect(panel.getByTestId('approval')).toHaveCount(0, { timeout: 20_000 });
}

export async function denyAll(panel: Page): Promise<void> {
  const box = panel.getByTestId('approval');
  await expect(box).toBeVisible({ timeout: 20_000 });
  const all = box.getByTestId('deny-all');
  if ((await all.count()) > 0) await all.click();
  else await box.getByTestId('deny-call').first().click();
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

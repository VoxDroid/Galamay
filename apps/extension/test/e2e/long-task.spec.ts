/**
 * A long task: the side panel keeps up with the background, and what the
 * extension keeps for a task stays bounded however many steps it has.
 *
 * The background of a development build counts what it does while a test
 * has `galamayTrace.on` set; the numbers are printed so a run can be
 * compared with an earlier one.
 */
import type { CDPSession, Page, Worker } from '@playwright/test';
import { test, expect, pair, openChat, openPanel } from './fixtures.ts';
import type { FakeEngine } from './fake-engine.ts';

interface Trace {
  on: boolean;
  states: Record<string, { state: string; at: number }>;
  engineMessages: number;
  snapshots: number;
  snapshotChars: number;
  maxSnapshotChars: number;
  snapshotMs: number;
  saves: number;
  saveChars: number;
  maxSaveChars: number;
  lastSaveAt: number;
}

const traceOn = (sw: Worker): Promise<void> =>
  sw.evaluate(() => {
    const t = (globalThis as unknown as { galamayTrace: Trace }).galamayTrace;
    Object.assign(t, { on: true, states: {}, engineMessages: 0, snapshots: 0, snapshotChars: 0, maxSnapshotChars: 0, snapshotMs: 0, saves: 0, saveChars: 0, maxSaveChars: 0, lastSaveAt: 0 });
  });

const readTrace = (sw: Worker): Promise<Trace> => sw.evaluate(() => structuredClone((globalThis as unknown as { galamayTrace: Trace }).galamayTrace));

/** The panel page's own main-thread time so far, from the browser's counters, in milliseconds. */
async function pageMetrics(cdp: CDPSession): Promise<Record<string, number>> {
  const { metrics } = await cdp.send('Performance.getMetrics');
  const pick = ['TaskDuration', 'ScriptDuration', 'LayoutDuration', 'RecalcStyleDuration'];
  return Object.fromEntries(metrics.filter((m) => pick.includes(m.name)).map((m) => [m.name, Math.round(m.value * 1000)]));
}

const delta = (a: Record<string, number>, b: Record<string, number>): Record<string, number> =>
  Object.fromEntries(Object.entries(b).map(([k, v]) => [k, v - (a[k] ?? 0)]));

/** Records, in the panel itself, the moment the task first shows `state`. */
async function watchState(panel: Page, state: string): Promise<void> {
  await panel.evaluate((want) => {
    const w = window as unknown as { shownAt?: number };
    delete w.shownAt;
    const check = (): void => {
      const el = document.querySelector<HTMLElement>('[data-testid="task"]');
      if (w.shownAt === undefined && el?.dataset['state'] === want) w.shownAt = Date.now();
    };
    new MutationObserver(check).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-state'] });
    check();
  }, state);
}

const shownAt = (panel: Page): Promise<number | undefined> => panel.evaluate(() => (window as unknown as { shownAt?: number }).shownAt);

/** A step as the engine reports it, with the path its call names, in the form the app writes paths. */
function card(task: string, i: number, status: 'running' | 'done'): Record<string, unknown> {
  const path = `C:/Users/Public/project/src/module${i % 40}/file${i}.ts`;
  return {
    id: `${task}:${i}:c${i}`,
    call_id: `c${i}`,
    tool: 'fs.write',
    summary: `Replace the content of ${path} (1,204 bytes)`,
    status,
    reversible: true,
    paths: [path],
  };
}

async function heapMb(page: Page): Promise<number> {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('HeapProfiler.collectGarbage');
  const { usedSize } = (await cdp.send('Runtime.getHeapUsage')) as { usedSize: number };
  await cdp.detach();
  return Math.round((usedSize / 1024 / 1024) * 10) / 10;
}

async function setUp(
  context: Parameters<typeof openPanel>[0],
  extensionId: string,
  engine: FakeEngine,
  style: 'windows' | 'posix',
): Promise<{ tab: number; panel: Page }> {
  engine.pathStyle = style;
  await pair(context, extensionId, engine);
  const { tab } = await openChat(context, engine);
  const panel = await openPanel(context, extensionId, tab);
  return { tab, panel };
}

/** The most steps the panel shows and the extension keeps for one task (LIMITS.cardsPerTask). */
const KEPT = 200;

test.describe('a long task', () => {
  for (const style of ['windows', 'posix'] as const) {
    test(`500 steps, ${style} paths: the panel shows the end within about 2 seconds of the background having it`, async ({
      context,
      extensionId,
      engine,
      serviceWorker: sw,
    }) => {
      test.setTimeout(180_000);
      const { tab, panel } = await setUp(context, extensionId, engine, style);
      const task = 'long1';
      engine.send({ type: 'task_state', tab, task, state: 'running' });
      await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'running');
      await traceOn(sw);
      await watchState(panel, 'done');
      const cdp = await context.newCDPSession(panel);
      await cdp.send('Performance.enable');
      const before = await pageMetrics(cdp);
      const sentFrom = Date.now();
      // Each step as the engine reports it: running, then done.
      for (let i = 1; i <= 500; i++) {
        engine.send({ type: 'cards', tab, task, cards: [card(task, i, 'running')] });
        engine.send({ type: 'cards', tab, task, cards: [card(task, i, 'done')] });
      }
      engine.send({ type: 'task_state', tab, task, state: 'done' });
      const sentTo = Date.now();

      await expect.poll(async () => (await readTrace(sw)).states[task]?.state, { timeout: 60_000 }).toBe('done');
      await expect.poll(() => shownAt(panel), { timeout: 120_000, intervals: [50] }).toBeGreaterThan(0);
      const panelWork = delta(before, await pageMetrics(cdp));
      await cdp.detach();
      // Storage settles too: a write after the end.
      await expect.poll(async () => {
        const t = await readTrace(sw);
        return t.lastSaveAt >= (t.states[task]?.at ?? Infinity);
      }, { timeout: 120_000 }).toBe(true);
      const t = await readTrace(sw);
      const background = t.states[task]?.at ?? 0;
      const lag = ((await shownAt(panel)) ?? 0) - background;
      const cardsShown = await panel.getByTestId('card').count();
      console.log(
        JSON.stringify({
          measure: `500 steps, ${style} paths`,
          sentMs: sentTo - sentFrom,
          backgroundDoneAfterSendMs: background - sentTo,
          panelLagMs: lag,
          engineMessages: t.engineMessages,
          snapshots: t.snapshots,
          snapshotMbTotal: Math.round(t.snapshotChars / 1e5) / 10,
          snapshotKbMax: Math.round(t.maxSnapshotChars / 100) / 10,
          snapshotPostMs: Math.round(t.snapshotMs),
          saves: t.saves,
          saveMbTotal: Math.round(t.saveChars / 1e5) / 10,
          saveKbMax: Math.round(t.maxSaveChars / 100) / 10,
          storageLagMs: t.lastSaveAt - background,
          panelMs: panelWork,
          cardsShown,
          panelHeapMb: await heapMb(panel),
        }),
      );
      expect(lag).toBeLessThan(2000);
      await expect(panel.getByTestId('task-state')).toContainText('Done');
      // The newest steps are shown; the rest are counted and left to the app's History.
      expect(cardsShown).toBe(KEPT);
      await expect(panel.getByTestId('card').last()).toHaveAttribute('data-card-id', `${task}:500:c500`);
      await expect(panel.getByTestId('earlier-steps')).toHaveText("300 earlier steps are in the app's History, not here.");
    });
  }

  test('2,000 steps: the panel, its memory and the stored state stay bounded', async ({ context, extensionId, engine, serviceWorker: sw }) => {
    test.setTimeout(180_000);
    const { tab, panel } = await setUp(context, extensionId, engine, 'windows');
    const task = 'long2';
    engine.send({ type: 'task_state', tab, task, state: 'running' });
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'running');
    await traceOn(sw);
    const sizes: Array<{ steps: number; storedKb: number; panelHeapMb: number; cardsShown: number }> = [];
    for (let i = 1; i <= 2000; i++) {
      engine.send({ type: 'cards', tab, task, cards: [card(task, i, 'running')] });
      engine.send({ type: 'cards', tab, task, cards: [card(task, i, 'done')] });
      if (i % 500 === 0) {
        await expect(panel.getByTestId('card').last()).toHaveAttribute('data-card-id', `${task}:${i}:c${i}`, { timeout: 30_000 });
        // The panel is told every 100 ms, the state is saved every 250 ms: measure once the save has this step.
        const id = `${task}:${i}:c${i}`;
        await expect
          .poll(() => sw.evaluate(async (want) => JSON.stringify(await chrome.storage.session.get(null)).includes(`"${want}"`), id), { timeout: 10_000 })
          .toBe(true);
        const storedBytes = await sw.evaluate(() => chrome.storage.session.getBytesInUse(null));
        sizes.push({
          steps: i,
          storedKb: Math.round(storedBytes / 1024),
          panelHeapMb: await heapMb(panel),
          cardsShown: await panel.getByTestId('card').count(),
        });
      }
    }
    // A late update to a step that was dropped is not shown again; the app's History has it.
    engine.send({ type: 'cards', tab, task, cards: [{ ...card(task, 3, 'done'), status: 'undone' }] });
    engine.send({ type: 'task_state', tab, task, state: 'done' });
    await expect(panel.getByTestId('task')).toHaveAttribute('data-state', 'done', { timeout: 30_000 });
    const t = await readTrace(sw);
    console.log(JSON.stringify({ measure: '2,000 steps', sizes, snapshotKbMax: Math.round(t.maxSnapshotChars / 100) / 10, saveKbMax: Math.round(t.maxSaveChars / 100) / 10 }));

    await expect(panel.getByTestId('card')).toHaveCount(KEPT);
    await expect(panel.getByTestId('card').first()).toHaveAttribute('data-card-id', `${task}:1801:c1801`);
    await expect(panel.getByTestId('earlier-steps')).toHaveText("1,800 earlier steps are in the app's History, not here.");
    await expect(panel.locator(`[data-card-id="${task}:3:c3"]`)).toHaveCount(0);
    // Bounded: the same at 2,000 steps as at 500, and far below the 10 MB of session storage.
    for (const s of sizes) {
      expect(s.cardsShown).toBe(KEPT);
      expect(s.storedKb).toBeLessThan(1024);
    }
    const first = sizes[0];
    const last = sizes.at(-1);
    expect(first && last && last.storedKb - first.storedKb).toBeLessThan(64);
    expect(first && last && last.panelHeapMb - first.panelHeapMb).toBeLessThan(4);
    expect(t.maxSnapshotChars).toBeLessThan(200_000);
  });
});

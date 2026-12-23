// History: the notice after a crash, its Undo, and what a row says about a
// task that left little behind.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import HistoryScreen from '../../src/screens/HistoryScreen.svelte';
import type { RecoveryReport, Snapshot } from '../../src/lib/types.ts';
import { allByTestId, buttonByText, byTestId, chatLabel, click, render, row, settle, snapshot, started } from './helpers.ts';

const T1 = 't0000000000000001';
const T2 = 't0000000000000002';
const recovery: RecoveryReport = {
  steps: [
    { task: T1, step: 1, tool: 'fs.write', status: 'failed', summary: 'Write a.txt', note: 'It did not finish.' },
    { task: T1, step: 2, tool: 'mcp.notes.save', status: 'done', summary: 'Save a note', note: 'The server answered.' },
  ],
};
const refused = { code: 'failed', message: 'The files could not be put back.' };

async function screen(over: Partial<Snapshot>) {
  const s = await started(snapshot(over));
  return { ...s, ...render(HistoryScreen, { app: s.app }) };
}

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;

async function press(el: Element): Promise<void> {
  await settle();
  click(el);
  await settle();
}

async function undo(target: HTMLElement): Promise<void> {
  await press(byTestId(target, 'recovered-undo'));
  await press(byTestId(target, 'recovered-undo-confirm-yes'));
}

describe('The notice after a crash', () => {
  const history = [row({ task: T1, recovered: true, state: 'failed', chat: chatLabel({ title: 'Tidy up' }), tab: 4 })];

  it('names the chat of the task and shows each step it found', async () => {
    const { target } = await screen({ recovery, history });
    expect(byTestId(target, 'recovery-chat').textContent).toContain('Tidy up');
    const text = byTestId(target, 'recovery').textContent;
    expect(text).toContain('Write a.txt');
    expect(text).toContain('It did not finish.');
    expect(text).toContain('The server answered.');
    expect(byTestId(target, 'history-row').textContent).toContain('interrupted by a crash');
  });

  it('still offers the Undo for a task that left no request behind', async () => {
    const { backend, target } = await screen({ recovery, history: [] });
    expect(byTestId(target, 'recovery').textContent).toContain('A task without a recorded request');
    expect(absent(target, 'recovery-chat')).toBe(true);
    await undo(target);
    expect(backend.undo).toHaveBeenCalledWith(T1, null);
  });

  it('keeps the changes when asked to', async () => {
    const { backend, target } = await screen({ recovery, history });
    await press(byTestId(target, 'recovered-undo'));
    await press(buttonByText(target, 'Keep the changes'));
    expect(backend.undo).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(byTestId(target, 'recovered-undo'));
  });

  it('says why an Undo failed, and does not open the task as if it had worked', async () => {
    const { backend, target } = await screen({ recovery, history });
    backend.undo.mockRejectedValueOnce(refused);
    await undo(target);
    expect(byTestId(target, 'recovery').textContent).toContain(refused.message);
    expect(byTestId(target, 'history-row').querySelector('.row-btn')?.getAttribute('aria-expanded')).toBe('false');
    await press(buttonByText(byTestId(target, 'recovery'), 'Dismiss'));
    expect(byTestId(target, 'recovery').textContent).not.toContain(refused.message);
    await undo(target);
    expect(byTestId(target, 'history-row').querySelector('.row-btn')?.getAttribute('aria-expanded')).toBe('true');
  });

  it('does not report an Undo that already runs as a failure', async () => {
    const { app, backend, target } = await screen({ recovery, history });
    await press(byTestId(target, 'recovered-undo'));
    const yes = byTestId<HTMLButtonElement>(target, 'recovered-undo-confirm-yes');
    app.busy.add(`undo:${T1}`);
    yes.click();
    await settle();
    expect(backend.undo).not.toHaveBeenCalled();
    expect(byTestId(target, 'recovery').querySelector('[role=alert]')).toBeNull();
  });

  it('goes away on Dismiss', async () => {
    const { target } = await screen({ recovery, history });
    // The last button of the notice.
    await press(buttonByText(byTestId(target, 'recovery'), 'Dismiss'));
    expect(absent(target, 'recovery')).toBe(true);
  });
});

describe('A row of the history', () => {
  const history = [
    row({ task: T1, goal: '', chat: chatLabel({ site: 'grok', site_name: 'Grok' }), steps: 3, undone: 1 }),
    row({ task: T2, goal: 'Read the notes', chat: null, tab: 2, steps: 0, state: 'failed', reason: null }),
  ];

  it('says what is not there, and how many steps were undone', async () => {
    const { target } = await screen({ history });
    const [first, second] = allByTestId(target, 'history-row') as [HTMLElement, HTMLElement];
    expect(first.textContent).toContain('No request was recorded');
    expect(first.textContent.replace(/\s+/g, ' ')).toContain('3 steps, 1 undone');
    expect(second.textContent).toContain('no file changes');
    expect(byTestId(second, 'history-chat').textContent).toContain('2');
    expect(absent(second, 'history-reason')).toBe(true);
  });

  it('opens on a press and closes on the next', async () => {
    const { target } = await screen({ history });
    const button = (): Element => allByTestId(target, 'history-row')[0]?.querySelector('.row-btn') as Element;
    await press(button());
    expect(button().getAttribute('aria-expanded')).toBe('true');
    expect(absent(target, 'task-detail')).toBe(false);
    await press(button());
    expect(button().getAttribute('aria-expanded')).toBe('false');
    expect(absent(target, 'task-detail')).toBe(true);
  });

  it('can be narrowed to one site, and cleared again', async () => {
    const { target } = await screen({ history });
    const site = byTestId<HTMLSelectElement>(target, 'history-site');
    expect([...site.options].map((o) => o.textContent.trim())).toEqual(['Any site', 'Grok (1)', expect.stringMatching(/\(1\)$/) as string]);
    site.value = 'grok';
    site.dispatchEvent(new Event('change', { bubbles: true }));
    flushSync();
    expect(allByTestId(target, 'history-row').map((r) => r.dataset['task'])).toEqual([T1]);
    await press(byTestId(target, 'history-clear'));
    expect(allByTestId(target, 'history-row')).toHaveLength(2);
  });
});

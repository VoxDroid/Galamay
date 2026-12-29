// History: a task another page names, the count of the AI's list in a row,
// what an opened task shows and in which order, and the question on quitting.
import { describe, expect, it, vi } from 'vitest';
import HistoryScreen from '../../src/screens/HistoryScreen.svelte';
import QuitNotice from '../../src/screens/QuitNotice.svelte';
import type { HistoryRow } from '../../src/lib/types.ts';
import { allByTestId, byTestId, click, entry, proc, render, row, settle, snapshot, started, todoList } from './helpers.ts';

const absent = (t: ParentNode, id: string): boolean => t.querySelector(`[data-testid="${id}"]`) === null;
const text = (el: Element | null | undefined): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const task = (n: number): string => `t${String(n).padStart(16, '0')}`;
const button = (t: ParentNode, id: string): HTMLButtonElement => t.querySelector(`[data-task="${id}"] .row-btn`) as HTMLButtonElement;

async function screen(history: HistoryRow[]) {
  const s = await started(snapshot({ history }));
  const shown = render(HistoryScreen, { app: s.app });
  await settle();
  return { ...s, ...shown };
}

async function opened(over: Partial<HistoryRow> = {}) {
  const s = await screen([row({ task: task(1), ...over })]);
  click(button(s.target, task(1)));
  await settle();
  return { ...s, detail: byTestId(s.target, 'task-detail') };
}

describe('A task another page names', () => {
  const history = Array.from({ length: 150 }, (_, i) => row({ task: task(i), goal: `Task ${String(i)}` }));

  it('is opened with the focus on it, past the first page and whatever the filter was', async () => {
    const { app, target } = await screen(history);
    const find = byTestId<HTMLInputElement>(target, 'history-find');
    find.value = 'Task 1';
    find.dispatchEvent(new Event('input', { bubbles: true }));
    await settle();
    const scrolled = vi.spyOn(Element.prototype, 'scrollIntoView');
    app.showTask(task(120));
    await settle();
    expect(app.screen).toBe('history');
    expect(app.openedTask).toBeNull();
    expect(find.value).toBe('');
    expect(allByTestId(target, 'history-row')).toHaveLength(150);
    expect(button(target, task(120)).getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement).toBe(button(target, task(120)));
    expect(scrolled).toHaveBeenCalledWith({ block: 'start' });
    scrolled.mockRestore();
  });

  it('is put away when there is no such task', async () => {
    const { app, target } = await screen(history.slice(0, 2));
    app.showTask('t9999999999999999');
    await settle();
    expect(app.openedTask).toBeNull();
    expect(absent(target, 'task-detail')).toBe(true);
  });
});

describe('A row with a list of the AI', () => {
  it('says how far it is', async () => {
    const { target } = await screen([row({ task: task(1), todo: { done: 3, total: 7 } }), row({ task: task(2) })]);
    const [first, second] = allByTestId(target, 'history-row') as [HTMLElement, HTMLElement];
    expect(text(byTestId(first, 'history-todo'))).toBe(', to-do 3 of 7');
    expect(absent(second, 'history-todo')).toBe(true);
  });
});

describe('An opened task', () => {
  it('starts with what can be done and what changed, and repeats nothing of its row', async () => {
    const s = await screen([row({ task: task(1), goal: 'Sort my downloads' })]);
    s.backend.journal.mockResolvedValue([entry()]);
    s.backend.taskTodo.mockResolvedValue(todoList({ task: task(1) }));
    click(button(s.target, task(1)));
    await settle();
    const detail = byTestId(s.target, 'task-detail');
    expect(s.backend.taskTodo).toHaveBeenCalledWith(task(1));
    expect(text(detail)).not.toContain('Sort my downloads');
    expect(text(detail)).not.toContain(task(1));
    expect(text(detail)).not.toContain('This task finished.');
    expect(absent(detail, 'task-goal')).toBe(true);
    expect(detail.firstElementChild?.querySelector('[data-testid="undo-task"]')).not.toBeNull();
    expect(text(detail.querySelector('h3'))).toBe('What changed');
    const order = [...detail.querySelectorAll('[data-testid]')].map((el) => el.getAttribute('data-testid'));
    expect(order.indexOf('undo-task')).toBeLessThan(order.indexOf('step'));
    expect(order.indexOf('step')).toBeLessThan(order.indexOf('todo-list'));
    expect(allByTestId(detail, 'todo-item')).toHaveLength(3);
  });

  it('has no list when the task left none', async () => {
    const empty = await started(snapshot({ history: [row({ task: task(1) })] }));
    empty.backend.taskTodo.mockResolvedValue(todoList({ items: [] }));
    const { target } = render(HistoryScreen, { app: empty.app });
    click(button(target, task(1)));
    await settle();
    expect(absent(target, 'todo-list')).toBe(true);
    const { detail } = await opened();
    expect(absent(detail, 'todo-list')).toBe(true);
  });

  it('shows the whole of a request the row cuts', async () => {
    const long = `Sort ${'very '.repeat(60)}carefully`;
    const { detail } = await opened({ goal: long });
    expect(text(byTestId(detail, 'task-goal'))).toBe(long);
    const lines = await opened({ goal: 'First\nSecond' });
    expect(byTestId(lines.detail, 'task-goal').textContent).toContain('Second');
    const none = await opened({ goal: null });
    expect(absent(none.detail, 'task-goal')).toBe(true);
  });

  it('counts what can be undone from its row until the steps are read', async () => {
    const s = await started(snapshot({ history: [row({ task: task(1), done: 5, undoable: 2 })] }));
    s.backend.journal.mockReturnValue(new Promise(() => {}));
    const { target } = render(HistoryScreen, { app: s.app });
    click(button(target, task(1)));
    await settle();
    expect(text(byTestId(target, 'undo-task'))).toBe('Undo all 2 changes');
  });

  it('says so for a task whose end is not known', async () => {
    const { detail } = await opened({ state: 'unknown' });
    expect(text(detail)).toContain('This task ended before Galamay could record how.');
  });
});

describe('The question on quitting', () => {
  async function asked(detached: boolean[]) {
    const s = await started(snapshot({ processes: detached.map((d, i) => proc({ id: `p${String(i)}`, step: i, detached: d })) }));
    s.app.quitAsked = true;
    const { target } = render(QuitNotice, { app: s.app });
    return text(byTestId(target, 'quit-running'));
  }

  it('says in few words what stops and what keeps running', async () => {
    expect(await asked([false])).toBe('Quitting stops 1 program the AI started.');
    expect(await asked([false, false])).toBe('Quitting stops 2 programs the AI started.');
    expect(await asked([true])).toBe('1 program keeps running, and Galamay can no longer stop it.');
    expect(await asked([true, true, false])).toBe('Quitting stops 1 program the AI started. 2 programs keep running, and Galamay can no longer stop them.');
  });
});

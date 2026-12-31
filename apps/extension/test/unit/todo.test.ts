// @vitest-environment jsdom
/**
 * The AI's to-do list in the extension: what the app sends with a task's
 * state, what the panel shows of it (and which steps it then leaves out), the
 * counts on the chip, and the line of a request that only writes the list.
 */
import { flushSync } from 'svelte';
import { afterEach, describe, expect, it } from 'vitest';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import TodoList from '../../src/ui/components/TodoList.svelte';
import { todoLabel, todoRequest } from '../../src/content/fold.ts';
import { applyTaskState, chipCount, chipWord, emptyState, panelTasks, reviveState } from '../../src/background/state.ts';
import { parseBgToContent, todoCount, type TaskView } from '../../src/shared/internal.ts';
import { validateEngineMessage } from '../../src/shared/validate.ts';
import { TODO_ITEMS_MAX, TODO_TEXT_CHARS, type TaskStateMsg, type TodoItem, type TodoStatus } from '../../src/shared/protocol.ts';
import { SUCKERS_MAX, suckerSpots } from '../../src/ui/lib/suckers.ts';
import { all, clear, one, show, words } from './component-fake.svelte.ts';
import { card, task } from './panel-world.ts';

afterEach(() => clear());

const item = (text: string, status: TodoStatus = 'todo'): TodoItem => ({ text, status });
const noop = (): void => undefined;

const state = (more: Partial<TaskStateMsg> = {}): TaskStateMsg => ({ v: 3, type: 'task_state', id: 'e1', tab: 1, task: 't1', state: 'running', ...more });

describe('the list on the wire', () => {
  const wire = (todo: unknown) => validateEngineMessage({ v: 3, type: 'task_state', id: 'e1', tab: 1, task: 't1', state: 'running', todo });

  it('comes with a task state, each item its words and one of three states', () => {
    const r = wire({ items: [{ text: 'Read', status: 'done', extra: 1 }, { text: 'Fix', status: 'doing' }, { text: 'Test', status: 'todo' }], more: true });
    expect(r.ok && r.value.type === 'task_state' ? r.value.todo : null).toEqual({ items: [item('Read', 'done'), item('Fix', 'doing'), item('Test')] });
    expect(wire({ items: [] }).ok).toBe(true);
    // An older app sends none.
    const none = validateEngineMessage({ v: 3, type: 'task_state', id: 'e1', tab: 1, task: 't1', state: 'running' });
    expect(none.ok && 'todo' in none.value).toBe(false);
  });

  it.each([
    ['no items', {}],
    ['a list that is no list', { items: 'all' }],
    ['an unknown state', { items: [{ text: 'a', status: 'blocked' }] }],
    ['an item without words', { items: [{ status: 'todo' }] }],
    ['too many items', { items: Array.from({ length: TODO_ITEMS_MAX + 1 }, () => item('a')) }],
    ['words too long', { items: [item('a'.repeat(TODO_TEXT_CHARS + 1))] }],
  ])('is left out of the state, which still counts, with %s', (_what, todo) => {
    const r = wire(todo);
    expect(r.ok && r.value.type === 'task_state' ? [r.value.state, 'todo' in r.value] : null).toEqual(['running', false]);
  });
});

describe('the list of a task in the background', () => {
  it('is kept until a new one comes, and goes with an empty one', () => {
    const s = emptyState();
    applyTaskState(s, state({ todo: { items: [item('a', 'doing')] } }), 1, 'S');
    applyTaskState(s, state(), 2, 'S');
    expect(s.tasks['t1']?.todo).toEqual([item('a', 'doing')]);
    applyTaskState(s, state({ todo: { items: [] } }), 3, 'S');
    expect(s.tasks['t1']).not.toHaveProperty('todo');
  });

  it('notes when the task ended, once, and forgets it when the task goes on', () => {
    const s = emptyState();
    applyTaskState(s, state(), 10, 'S');
    expect(s.tasks['t1']).not.toHaveProperty('endedAt');
    applyTaskState(s, state({ state: 'done' }), 20, 'S');
    applyTaskState(s, state({ state: 'done' }), 30, 'S');
    expect(s.tasks['t1']?.endedAt).toBe(20);
    applyTaskState(s, state({ state: 'paused' }), 40, 'S');
    expect(s.tasks['t1']).not.toHaveProperty('endedAt');
  });

  it('goes to the panels with the latest task only', () => {
    const tasks: Record<string, TaskView> = {
      a: task({ task: 'a', startedAt: 2, todo: [item('x')] }),
      b: task({ task: 'b', startedAt: 1, todo: [item('y')], state: 'done' }),
    };
    const [latest, earlier] = panelTasks(tasks);
    expect(latest?.todo).toEqual([item('x')]);
    expect(earlier).not.toHaveProperty('todo');
  });

  it('is dropped from storage that does not hold a list', () => {
    const stored = { tasks: { a: task({ task: 'a', todo: [item('x')] }), b: { ...task({ task: 'b' }), todo: 'x' }, c: { ...task({ task: 'c' }), todo: [{ text: 1 }] } } };
    const s = reviveState(JSON.parse(JSON.stringify(stored)) as unknown);
    expect(s.tasks['a']?.todo).toEqual([item('x')]);
    expect(s.tasks['b']).not.toHaveProperty('todo');
    expect(s.tasks['c']).not.toHaveProperty('todo');
  });

  it('counts done of all, or nothing without a list', () => {
    expect(todoCount([item('a', 'done'), item('b', 'doing'), item('c')])).toEqual({ done: 1, total: 3 });
    expect(todoCount([])).toBeNull();
    expect(todoCount(undefined)).toBeNull();
  });
});

describe('how the chip hears of a task', () => {
  const withTask = (more: Partial<TaskStateMsg>) => {
    const s = emptyState();
    s.tabs['1'] = { tab: 1, provider: 'mock', state: 'ready', chatId: null, session: 'x', chat: 'c1', live: true, instructions: null, delivered: {}, expect: null, reported: {} };
    applyTaskState(s, state(more), 1, 'S');
    return s;
  };
  const items = [item('a', 'done'), item('b', 'doing')];

  it('has the counts while the task goes on or its end is news', () => {
    for (const st of ['running', 'waiting_approval', 'paused', 'done', 'failed'] as const) {
      expect(chipCount(withTask({ state: st, todo: { items } }), 1, 'S')).toEqual({ done: 1, total: 2 });
    }
    expect(chipCount(withTask({ state: 'stopped', todo: { items } }), 1, 'S')).toBeNull();
    expect(chipCount(withTask({}), 1, 'S')).toBeNull();
    expect(chipCount(emptyState(), 1, 'S')).toBeNull();
  });

  it('says done or failed until the user writes again, and only in the chat of the task', () => {
    const s = withTask({ state: 'done' });
    expect(chipWord(s, 1, 'S')).toBe('done');
    expect(chipWord(withTask({ state: 'failed' }), 1, 'S')).toBe('failed');
    const tab = s.tabs['1'];
    if (!tab) throw new Error('no tab');
    tab.chat = 'c2';
    expect(chipWord(s, 1, 'S')).toBe('idle');
    tab.chat = 'c1';
    tab.endSeen = 't1';
    expect(chipWord(s, 1, 'S')).toBe('idle');
    // A task of a tab nothing is known of says nothing of its end.
    delete s.tabs['1'];
    expect(chipWord(s, 1, 'S')).toBe('idle');
  });

  it('takes a chip message with counts, and refuses counts that cannot be', () => {
    expect(parseBgToContent({ k: 'chip', word: 'working', count: { done: 3, total: 7 } })).toEqual({ k: 'chip', word: 'working', count: { done: 3, total: 7 } });
    for (const count of [{ done: 8, total: 7 }, { done: -1, total: 1 }, { done: 1 }, 'x', null]) expect(parseBgToContent({ k: 'chip', word: 'working', count })).toBeNull();
  });
});

describe('the list in the panel', () => {
  const rows = (): string[] => all('todo-item').map((e) => `${e.dataset['status'] ?? ''}:${e.textContent.replace(/\s+/g, ' ').trim()}`);

  it('shows a short list whole, the item being done in strong words', () => {
    show(TodoList, { items: [item('Read the code', 'done'), item('Fix the bug', 'doing'), item('Run the tests')], ended: false });
    expect(words('todo-count')).toBe('1 of 3');
    expect(rows()).toEqual(['done:done: Read the code', 'doing:in progress: Fix the bug', 'todo:to do: Run the tests']);
    expect(all('todo-item')[1]?.className).toContain('strong');
    expect(all('todo-item')[0]?.className).toContain('muted');
    expect(one('todo-done')).toBeNull();
    // The arm: one sucker each, the one being done ringed.
    expect([...document.querySelectorAll('[data-testid="suckers"] .sucker')].map((c) => c.getAttribute('data-status'))).toEqual(['done', 'doing', 'todo']);
  });

  it('marks nothing as being done once the task has ended', () => {
    show(TodoList, { items: [item('a', 'done'), item('b', 'doing')], ended: true });
    expect(rows()).toEqual(['done:done: a', 'todo:to do: b']);
    expect(document.querySelector('.sucker.doing')).toBeNull();
  });

  it('folds a long list: done ones into one line, five open ones, the one being done among them, then the rest', () => {
    const items = [item('one', 'done'), item('two', 'done'), ...['three', 'four', 'five', 'six', 'seven', 'eight'].map((t) => item(t)), item('nine', 'doing')];
    show(TodoList, { items, ended: false });
    expect(words('todo-done')).toContain('2 done');
    expect(words('todo-more')).toContain('2 more');
    const inView = all('todo-item').filter((e) => e.closest('details') === null).map((e) => e.textContent.replace(/\s+/g, ' ').trim());
    expect(inView).toEqual(['to do: three', 'to do: four', 'to do: five', 'to do: six', 'in progress: nine']);
    expect(words('todo-count')).toBe('2 of 9');
  });

  it('folds neither where a long list has nothing done and few open', () => {
    show(TodoList, { items: Array.from({ length: 7 }, (_, i) => item(`n${String(i)}`, i < 3 ? 'todo' : 'done')), ended: false });
    expect(one('todo-more')).toBeNull();
    expect(words('todo-done')).toContain('4 done');
  });

  it('draws at most twelve suckers, each for a run of items', () => {
    const many: TodoStatus[] = [...Array<TodoStatus>(12).fill('done'), 'doing', ...Array<TodoStatus>(11).fill('todo')];
    const spots = suckerSpots(many);
    expect(spots).toHaveLength(SUCKERS_MAX);
    expect(spots.map((s) => s.status)).toEqual([...Array<string>(6).fill('done'), 'doing', ...Array<string>(5).fill('todo')]);
    expect(suckerSpots(['done'])).toEqual([{ status: 'done', x: 8, y: 12, r: 6.5 }]);
    expect(suckerSpots([])).toEqual([]);
    // Thinner toward the tip.
    expect(spots[0]?.r).toBeGreaterThan(spots.at(-1)?.r ?? Number.POSITIVE_INFINITY);
    show(TodoList, { items: [], ended: false });
    expect(one('suckers')).not.toBeNull();
  });

  it('takes the place of the steps that only wrote or read it, never of one that went wrong', () => {
    const cards = [
      card({ id: 't1:1:a', call_id: 'a', tool: 'todo.write' }),
      card({ id: 't1:1:b', call_id: 'b', tool: 'todo.read' }),
      card({ id: 't1:1:c', call_id: 'c', tool: 'todo.write', status: 'failed' }),
      card({ id: 't1:1:d', call_id: 'd', tool: 'todo.write', status: 'skipped' }),
      card({ id: 't1:1:e', call_id: 'e' }),
    ];
    const live = show(TaskPanel, { task: task({ cards }), connected: true, session: 'S', decide: noop, stop: noop, undo: noop });
    // Without a list from the app, every step is shown: an older app sends none.
    expect(all('card')).toHaveLength(5);
    expect(one('todo')).toBeNull();
    live['task'] = task({ cards, todo: [item('a', 'doing')] });
    flushSync();
    expect(one('todo')).not.toBeNull();
    expect(all('card').map((c) => c.dataset['cardId'])).toEqual(['t1:1:c', 't1:1:d', 't1:1:e']);
  });
});

describe('a request that only writes the list, in the chat', () => {
  const request = (items: unknown, more: unknown[] = []) => JSON.stringify({ calls: [{ tool: 'todo.write', args: { items } }, ...more] });

  it('says how far it is and what is being done, in the AI\'s words', () => {
    const t = todoRequest(request([{ text: 'Read', status: 'done' }, { text: 'Fix the\n\u202Edate', status: 'doing' }, { text: 'Test', status: 'todo' }]));
    expect(t).toEqual({ done: 1, total: 3, current: 'Fix the date' });
    expect(t === null ? '' : todoLabel(t)).toBe('To-do list: 1 of 3, Fix the date');
  });

  it('reads the shapes of other tools, and the one-call short form', () => {
    expect(todoRequest(request([{ content: 'a', status: 'completed' }, { title: 'b', status: 'in_progress' }]))).toEqual({ done: 1, total: 2, current: 'b' });
    expect(todoRequest(JSON.stringify({ tool: 'todo.write', args: { items: [{ status: 'doing' }] } }))).toEqual({ done: 0, total: 1, current: '' });
    expect(todoLabel({ done: 0, total: 1, current: '' })).toBe('To-do list: 0 of 1');
  });

  it('cuts a long item', () => {
    expect(todoRequest(request([{ text: 'x'.repeat(100), status: 'doing' }]))?.current).toBe(`${'x'.repeat(80)}…`);
  });

  it.each([
    ['other calls in it', request([{ text: 'a', status: 'todo' }], [{ tool: 'fs.list' }])],
    ['no items', request([])],
    ['items that are no list', request('a')],
    ['no calls', '{"calls": []}'],
    ['text that is no JSON', '{'],
    ['another tool', '{"tool": "fs.list"}'],
    ['JSON that is no object', '[1]'],
  ])('is left as a request with %s', (_what, code) => {
    expect(todoRequest(code)).toBeNull();
  });
});

// The AI's task list: what stands on a line, what is folded, and how far the arm beside it reaches.
import { flushSync } from 'svelte';
import { describe, expect, it } from 'vitest';
import TodoListView from '../../src/lib/components/TodoListView.svelte';
import { AHEAD_SHOWN, curl, markOf, pictureOf, root, through } from '../../src/lib/todo.ts';
import type { TodoItem } from '../../src/lib/types.ts';
import { HOSTILE, allByTestId, byTestId, click, injected, render, todoList } from './helpers.ts';

const items = (...marks: string[]): TodoItem[] => marks.map((status, i) => ({ text: `Item ${String(i + 1)}`, status }));
const arms = (list: TodoItem[], live = true, all = false): string[] => pictureOf(list, live, all).rows.map((r) => r.arm);

describe('What the list shows', () => {
  it('lets the arm pass the finished items and end at the one being done', () => {
    const p = pictureOf(items('done', 'done', 'doing', 'todo'), true);
    expect(p).toMatchObject({ done: 2, total: 4, foldedDone: 0, foldedAhead: 0 });
    expect(p.current?.text).toBe('Item 3');
    expect(p.rows.map((r) => [r.mark, r.arm])).toEqual([
      ['done', 'through'],
      ['done', 'through'],
      ['doing', 'tip'],
      ['todo', 'ahead'],
    ]);
  });

  it('ends at the last finished item when nothing is being done, and is not there before the first', () => {
    expect(arms(items('done', 'done', 'todo'))).toEqual(['through', 'tip', 'ahead']);
    expect(arms(items('done', 'done'))).toEqual(['through', 'tip']);
    expect(arms(items('todo', 'todo'))).toEqual(['ahead', 'ahead']);
    expect(arms([])).toEqual([]);
  });

  it('does not reach an item finished out of turn', () => {
    expect(arms(items('done', 'todo', 'done'))).toEqual(['tip', 'ahead', 'ahead']);
  });

  it('never says of a list nobody works on that something is being done', () => {
    expect(markOf({ text: 'x', status: 'doing' }, true)).toBe('doing');
    expect(markOf({ text: 'x', status: 'doing' }, false)).toBe('todo');
    expect(markOf({ text: 'x', status: 'something new' }, true)).toBe('todo');
    expect(pictureOf(items('done', 'doing'), false).current).toBeNull();
  });

  it('folds many finished items into one line, and what is far ahead into another', () => {
    const long = items('done', 'done', 'done', 'done', 'doing', ...Array.from({ length: 20 }, () => 'todo'));
    const p = pictureOf(long, true);
    expect(p.foldedDone).toBe(4);
    expect(p.rows[0]).toMatchObject({ at: -1, mark: 'done', arm: 'through' });
    expect(p.rows).toHaveLength(1 + AHEAD_SHOWN);
    expect(p.foldedAhead).toBe(25 - 4 - AHEAD_SHOWN);
    const every = pictureOf(long, true, true);
    expect(every).toMatchObject({ foldedDone: 0, foldedAhead: 0 });
    expect(every.rows).toHaveLength(25);
  });

  it('folds a list that is finished whole, with the arm ending on that line', () => {
    const p = pictureOf(items('done', 'done', 'done', 'done', 'done'), false);
    expect(p.rows).toEqual([{ at: -1, text: '', mark: 'done', arm: 'tip' }]);
    expect(p.foldedAhead).toBe(0);
  });
});

describe('The arm', () => {
  const ends = (d: string): string => d.split(/[A-Z]/).filter((x) => x !== '').at(-1) as string;

  it('is drawn in pieces that meet: each begins where the one before it ends', () => {
    const [one, two] = [through(0, 3), through(1, 3)];
    const start = two.edges.slice(1).split('C')[0]?.split(' ')[0];
    expect(ends(one.edges.split('M')[1] as string).trim().split(' ').at(-2)).toBe(start);
    expect(curl(2, 2).edges.startsWith(`M${through(1, 2).edges.split('M')[1]?.trim().split(' ').at(-2) ?? ''} 0`)).toBe(true);
    expect(root(3).edges).toContain(`${start === undefined ? '' : one.edges.slice(1).split(' ')[0] ?? ''} 34`);
  });

  it('grows thinner towards its end, and so do its suckers', () => {
    expect(through(0, 4).at.size).toBeGreaterThan(through(2, 4).at.size);
    expect(through(3, 4).below.size).toBeGreaterThanOrEqual(5);
  });
});

describe('The list on the page', () => {
  it('counts, says each state in a word, and marks the one being done', () => {
    const { target, destroy } = render(TodoListView, { list: todoList(), live: true });
    expect(byTestId(target, 'todo-count').textContent).toContain('1 of 3');
    expect(allByTestId(target, 'todo-item').map((li) => li.textContent.replace(/\s+/g, ' ').trim())).toEqual([
      'Read the importer, done',
      'Fix the date column, in progress',
      'Run the tests, to do',
    ]);
    expect(allByTestId(target, 'todo-item').map((li) => li.dataset['arm'])).toEqual(['through', 'tip', 'ahead']);
    expect(target.querySelectorAll('svg')).toHaveLength(3);
    expect(target.querySelector('[data-testid="todo-show-more"], [data-testid="todo-show-done"]')).toBeNull();
    destroy();
  });

  it('draws no arm before anything is done', () => {
    const { target, destroy } = render(TodoListView, { list: todoList({ items: items('todo', 'todo') }) });
    expect(target.querySelectorAll('svg')).toHaveLength(0);
    destroy();
  });

  it('opens what is folded, from either end', () => {
    const list = todoList({ items: items('done', 'done', 'done', 'done', ...Array.from({ length: 12 }, () => 'todo')) });
    for (const id of ['todo-show-done', 'todo-show-more']) {
      const { target, destroy } = render(TodoListView, { list });
      expect(byTestId(target, 'todo-show-done').textContent).toBe('4 done');
      expect(byTestId(target, 'todo-show-more').textContent).toBe('6 more');
      click(byTestId(target, id));
      flushSync();
      expect(allByTestId(target, 'todo-item')).toHaveLength(16);
      destroy();
    }
  });

  it('shows the words of the AI as text only', () => {
    const { target, destroy } = render(TodoListView, { list: todoList({ items: [{ text: HOSTILE.html, status: 'doing' }] }), live: true });
    expect(injected(target)).toEqual([]);
    expect(target.textContent).toContain('<b>bold</b>');
    destroy();
  });
});

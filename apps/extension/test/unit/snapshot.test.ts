import { describe, expect, it } from 'vitest';
import { keepUnchanged } from '../../src/ui/lib/snapshot.ts';
import type { Snapshot, TaskView } from '../../src/shared/internal.ts';
import type { Card } from '../../src/shared/protocol.ts';

const card = (id: string, summary = id): Card => ({ id, call_id: id, tool: 'fs.list', summary, status: 'done', reversible: false });

const task = (cards: Card[], paths?: string[]): TaskView => ({
  task: 't',
  tab: 1,
  state: 'running',
  reason: null,
  cards,
  approval: null,
  undo: null,
  error: null,
  updatedAt: 1,
  ...(paths ? { paths } : {}),
});

const snap = (tasks: TaskView[]): Snapshot =>
  ({ link: { kind: 'not_paired' }, settings: { mode: 'every', offSites: [], collapse: true, skipCard: true, pacing: {} }, build: 'development', providers: [], tabs: [], tasks, lastError: null, dropped: 0, pathStyle: 'posix', waiting: 0, notices: [], session: null, approvalMode: null, appSettings: null, prompts: [], modePending: false, modeNote: null });

/** A fresh copy, as a message through a runtime port gives. */
const copy = <T>(x: T): T => structuredClone(x);

describe('keepUnchanged', () => {
  it('keeps the steps, the step list and the paths that did not change as the same objects', () => {
    const first = snap([task([card('a'), card('b')], ['C:/x'])]);
    const same = keepUnchanged(first, copy(first));
    expect(same.tasks[0]?.cards).toBe(first.tasks[0]?.cards);
    expect(same.tasks[0]?.paths).toBe(first.tasks[0]?.paths);
  });

  it('gives only a changed or new step a new object', () => {
    const first = snap([task([card('a'), card('b')])]);
    const next = copy(first);
    const t = next.tasks[0];
    if (!t) throw new Error('no task');
    t.cards[1] = card('b', 'changed');
    t.cards.push(card('c'));
    const out = keepUnchanged(first, next);
    const cards = out.tasks[0]?.cards ?? [];
    expect(cards).not.toBe(first.tasks[0]?.cards);
    expect(cards[0]).toBe(first.tasks[0]?.cards[0]);
    expect(cards[1]).not.toBe(first.tasks[0]?.cards[1]);
    expect(cards[1]?.summary).toBe('changed');
    expect(cards.map((c) => c.id)).toEqual(['a', 'b', 'c']);
  });

  it('takes everything else from the new snapshot', () => {
    const first = snap([task([card('a')])]);
    const next = copy(first);
    next.session = 'S2';
    const t = next.tasks[0];
    if (!t) throw new Error('no task');
    t.state = 'done';
    t.paths = ['C:/y'];
    const out = keepUnchanged(first, next);
    expect(out.session).toBe('S2');
    expect(out.tasks[0]?.state).toBe('done');
    expect(out.tasks[0]?.paths).toEqual(['C:/y']);
    expect(keepUnchanged(null, next)).toBe(next);
  });
});

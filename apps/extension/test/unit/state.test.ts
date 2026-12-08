import { describe, expect, it } from 'vitest';
import {
  LIMITS,
  applyApproval,
  applyCards,
  applyDecision,
  applyTaskState,
  applyUndoReport,
  dropExpiredUnreported,
  emptyState,
  recordDelivered,
  reviveState,
  type TabRecord,
} from '../../src/background/state.ts';
import type { Card, CallPreview } from '../../src/shared/protocol.ts';

const card = (id: string, status: Card['status'] = 'running'): Card => ({
  id,
  call_id: id,
  tool: 'fs.list',
  summary: `card ${id}`,
  status,
  reversible: true,
});

const call = (id: string): CallPreview => ({
  call_id: id,
  tool: 'fs.move',
  summary: 's',
  risk: 'write',
  reversible: true,
  reason: 'r',
  effects: [],
});

describe('task state', () => {
  it('creates cards and updates them by id, keeping order', () => {
    const s = emptyState();
    applyCards(s, { v: 1, id: '1', type: 'cards', tab: 1, task: 't', cards: [card('a'), card('b')] }, 1);
    applyCards(s, { v: 1, id: '2', type: 'cards', tab: 1, task: 't', cards: [card('a', 'done'), card('c')] }, 2);
    expect(s.tasks['t']?.cards.map((c) => [c.id, c.status])).toEqual([
      ['a', 'done'],
      ['b', 'running'],
      ['c', 'running'],
    ]);
    expect(s.tasks['t']?.updatedAt).toBe(2);
  });

  it('caps cards per task and the number of tasks', () => {
    const s = emptyState();
    const many = Array.from({ length: 1000 }, (_, i) => card(`x${i}`));
    for (let k = 0; k < 3; k++) {
      applyCards(s, { v: 1, id: 'm', type: 'cards', tab: 1, task: 't', cards: many.map((c) => ({ ...c, id: `${k}-${c.id}` })) }, k);
    }
    expect(s.tasks['t']?.cards).toHaveLength(LIMITS.cardsPerTask);
    for (let i = 0; i < LIMITS.tasks + 5; i++) {
      applyTaskState(s, { v: 1, id: 'x', type: 'task_state', tab: 1, task: `task${i}`, state: 'running' }, 100 + i);
    }
    expect(Object.keys(s.tasks)).toHaveLength(LIMITS.tasks);
    expect(s.tasks['task0']).toBeUndefined();
  });

  it('records decisions only for open calls, once', () => {
    const s = emptyState();
    applyApproval(s, { v: 1, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1'), call('c2')] }, 1);
    expect(applyDecision(s, 't', ['c1'], true)).toBe(true);
    expect(applyDecision(s, 't', ['c1'], false)).toBe(false);
    expect(applyDecision(s, 't', ['nope'], true)).toBe(false);
    expect(applyDecision(s, 'other', ['c2'], true)).toBe(false);
    expect(s.tasks['t']?.approval?.decided).toEqual({ c1: 'allowed' });
  });

  it('clears the approval when the task leaves waiting_approval', () => {
    const s = emptyState();
    applyApproval(s, { v: 1, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1')] }, 1);
    applyTaskState(s, { v: 1, id: '2', type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' }, 2);
    expect(s.tasks['t']?.approval).not.toBeNull();
    applyTaskState(s, { v: 1, id: '3', type: 'task_state', tab: 1, task: 't', state: 'stopped', reason: 'user' }, 3);
    expect(s.tasks['t']?.approval).toBeNull();
    expect(s.tasks['t']?.reason).toBe('user');
  });

  it('stores an undo report for a known task only', () => {
    const s = emptyState();
    applyUndoReport(s, { v: 1, id: '1', type: 'undo_report', re: 'x', task: 'ghost', restored: 1, failed: [] }, 1);
    expect(s.tasks['ghost']).toBeUndefined();
    applyTaskState(s, { v: 1, id: '2', type: 'task_state', tab: 1, task: 't', state: 'done' }, 2);
    applyUndoReport(s, { v: 1, id: '3', type: 'undo_report', re: 'x', task: 't', restored: 2, failed: [{ step: 1, path: 'p', reason: 'r' }] }, 3);
    expect(s.tasks['t']?.undo).toEqual({ pending: false, restored: 2, failed: [{ step: 1, path: 'p', reason: 'r' }] });
  });
});

describe('persistence', () => {
  it('revives stored state, marks tabs not live and drops junk', () => {
    const s = reviveState({
      tabs: { '5': { tab: 5, provider: 'mock', live: true, state: 'ready' }, bad: { tab: 'x' }, n: null },
      tasks: { t: { task: 't', cards: [] }, junk: { cards: 'no' } },
      unreported: { k: { ok: true, at: 1 }, j: { ok: 'yes' } },
    });
    expect(s.tabs['5']?.live).toBe(false);
    expect(Object.keys(s.tabs)).toEqual(['5']);
    expect(Object.keys(s.tasks)).toEqual(['t']);
    expect(Object.keys(s.unreported)).toEqual(['k']);
    for (const raw of [undefined, null, 42, 'x', []]) expect(reviveState(raw)).toEqual(emptyState());
  });

  it('expires unreported deliveries', () => {
    const s = emptyState();
    s.unreported['old'] = { ok: true, at: 0 };
    s.unreported['new'] = { ok: true, at: LIMITS.unreportedMs };
    dropExpiredUnreported(s, LIMITS.unreportedMs + 1);
    expect(Object.keys(s.unreported)).toEqual(['new']);
  });

  it('bounds remembered instruction deliveries per tab', () => {
    const t: TabRecord = {
      tab: 1,
      provider: 'mock',
      state: 'ready',
      chatId: null,
      live: true,
      instructions: null,
      delivered: {},
      expect: null,
      reported: {},
    };
    for (let i = 0; i < LIMITS.deliveredPerTab + 10; i++) recordDelivered(t, `chat${i}`, 'h');
    expect(Object.keys(t.delivered)).toHaveLength(LIMITS.deliveredPerTab);
    expect(t.delivered['chat0']).toBeUndefined();
  });
});

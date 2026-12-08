import { describe, expect, it } from 'vitest';
import {
  LIMITS,
  applyApproval,
  applyCards,
  applyDecision,
  applyTaskState,
  applyUndoReport,
  chipWord,
  emptyState,
  notTyped,
  pruneSendLog,
  recordDelivered,
  reviveState,
  sendKey,
  type TabRecord,
} from '../../src/background/state.ts';
import type { Card, CallPreview, TaskState } from '../../src/shared/protocol.ts';
import { CHIP_WORDS } from '../../src/shared/internal.ts';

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
      sendLog: {
        '1:t': { tab: 5, status: 'done', ok: true, at: 1 },
        '2:t': { tab: 5, status: 'pending', ok: false, at: 2 },
        '3:t': { tab: 5, status: 'sent', ok: true, at: 3 },
        '4:t': { tab: 5, status: 'done', ok: 'yes', at: 4 },
        '5:t': { tab: 5, status: 'done', ok: false, error: 7, at: 5 },
      },
    });
    expect(s.tabs['5']?.live).toBe(false);
    expect(Object.keys(s.tabs)).toEqual(['5']);
    expect(Object.keys(s.tasks)).toEqual(['t']);
    expect(Object.keys(s.sendLog)).toEqual(['1:t', '2:t']);
    for (const raw of [undefined, null, 42, 'x', []]) expect(reviveState(raw)).toEqual(emptyState());
  });
});

describe('send log', () => {
  it('keys a send by task and seq, never by text', () => {
    expect(sendKey('t1', 1)).toBe('1:t1');
    expect(sendKey('t1', 2)).not.toBe(sendKey('t1', 1));
    expect(sendKey('a:1', 2)).not.toBe(sendKey('1', 2));
  });

  it('treats only failures that certainly typed nothing as retryable', () => {
    for (const e of ['provider_busy', 'provider_captcha', 'composer_not_empty', 'composer_changed', 'send_button_unavailable', 'tab_not_available', 'composer_not_found']) {
      expect(notTyped(e)).toBe(true);
    }
    for (const e of [undefined, 'page_left_during_send', 'not_sent', 'something_new']) expect(notTyped(e)).toBe(false);
  });

  it('stays bounded by dropping the oldest finished sends, never a pending one', () => {
    const s = emptyState();
    s.sendLog['0:old'] = { tab: 1, status: 'pending', ok: false, at: 0 };
    for (let i = 1; i <= LIMITS.sendLog + 10; i++) s.sendLog[sendKey('t', i)] = { tab: 1, status: 'done', ok: true, at: i };
    pruneSendLog(s);
    expect(Object.keys(s.sendLog)).toHaveLength(LIMITS.sendLog);
    expect(s.sendLog['0:old']).toMatchObject({ status: 'pending' });
    expect(s.sendLog[sendKey('t', 1)]).toBeUndefined();
    expect(s.sendLog[sendKey('t', LIMITS.sendLog + 10)]).toBeDefined();
  });
});

describe('status chip word', () => {
  const at = (s: ReturnType<typeof emptyState>, task: string, tab: number, state: TaskState, now: number): void =>
    applyTaskState(s, { v: 1, id: 'x', type: 'task_state', tab, task, state }, now);

  it('follows the latest task of the tab', () => {
    const s = emptyState();
    expect(chipWord(s, 1)).toBe('idle');
    at(s, 'a', 1, 'running', 1);
    expect(chipWord(s, 1)).toBe('working');
    at(s, 'a', 1, 'waiting_approval', 2);
    expect(chipWord(s, 1)).toBe('needs approval');
    at(s, 'a', 1, 'paused', 3);
    expect(chipWord(s, 1)).toBe('paused');
    at(s, 'b', 2, 'running', 4);
    expect(chipWord(s, 1)).toBe('paused');
    for (const end of ['done', 'stopped', 'failed'] as const) {
      at(s, 'a', 1, end, 5);
      expect(chipWord(s, 1)).toBe('idle');
    }
  });

  it('only ever yields one of the four words', () => {
    const s = emptyState();
    applyCards(s, { v: 1, id: '1', type: 'cards', tab: 1, task: 'secret-task', cards: [card('a')] }, 1);
    const words = new Set<string>(CHIP_WORDS);
    expect(words.has(chipWord(s, 1))).toBe(true);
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

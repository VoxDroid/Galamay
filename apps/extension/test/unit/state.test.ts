import { describe, expect, it } from 'vitest';
import {
  decisionParts,
  durablePart,
  noteTurn,
  reviveDurable,
  sessionPart,
  settleAfterRestart,
  LIMITS,
  addNotice,
  applyApproval,
  applyCards,
  markSent,
  applyTaskState,
  applyUndoReport,
  canDecide,
  chipWord,
  emptyState,
  notTyped,
  pruneSendLog,
  recordDelivered,
  reviveState,
  sendKey,
  settleUnconfirmed,
  takeBackSent,
  unconfirmed,
  wireChat,
  chatFromId,
  type TabRecord,
} from '../../src/background/state.ts';
import type { ApprovalMsg, Card, CallPreview, TaskState } from '../../src/shared/protocol.ts';
import { CHIP_WORDS, SESSION_PATTERN, chatKey, cutUnits, newSession, partsMissing } from '../../src/shared/internal.ts';
import { CHAT_ID_PATTERN } from '../../src/shared/protocol.ts';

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
  preview: 'P'.repeat(43),
});

describe('task state', () => {
  it('creates cards and updates them by id, keeping order', () => {
    const s = emptyState();
    applyCards(s, { v: 3, id: '1', type: 'cards', tab: 1, task: 't', cards: [card('a'), card('b')] }, 1);
    applyCards(s, { v: 3, id: '2', type: 'cards', tab: 1, task: 't', cards: [card('a', 'done'), card('c')] }, 2);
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
      applyCards(s, { v: 3, id: 'm', type: 'cards', tab: 1, task: 't', cards: many.map((c) => ({ ...c, id: `${k}-${c.id}` })) }, k);
    }
    expect(s.tasks['t']?.cards).toHaveLength(LIMITS.cardsPerTask);
    for (let i = 0; i < LIMITS.tasks + 5; i++) {
      applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: `task${i}`, state: 'running' }, 100 + i);
    }
    expect(Object.keys(s.tasks)).toHaveLength(LIMITS.tasks);
    expect(s.tasks['task0']).toBeUndefined();
  });

  it('records decisions only for open calls, once', () => {
    const s = emptyState();
    applyApproval(s, { v: 3, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1'), call('c2')] }, 1, 'S1');
    expect(markSent(s, 't', ['c1'], true, 'S1')).toBe(true);
    expect(markSent(s, 't', ['c1'], false, 'S1')).toBe(false);
    expect(markSent(s, 't', ['nope'], true, 'S1')).toBe(false);
    expect(markSent(s, 'other', ['c2'], true, 'S1')).toBe(false);
    // Never for a request of another session, nor without a session.
    expect(markSent(s, 't', ['c2'], true, 'S2')).toBe(false);
    expect(markSent(s, 't', ['c2'], true, null)).toBe(false);
    expect(s.tasks['t']?.approval?.sent).toEqual({ c1: 'allow' });
  });

  it('clears the approval when the task leaves waiting_approval', () => {
    const s = emptyState();
    applyApproval(s, { v: 3, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1')] }, 1);
    applyTaskState(s, { v: 3, id: '2', type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' }, 2);
    expect(s.tasks['t']?.approval).not.toBeNull();
    applyTaskState(s, { v: 3, id: '3', type: 'task_state', tab: 1, task: 't', state: 'stopped', reason: 'user' }, 3);
    expect(s.tasks['t']?.approval).toBeNull();
    expect(s.tasks['t']?.reason).toBe('user');
  });

  it('stores an undo report for a known task only', () => {
    const s = emptyState();
    applyUndoReport(s, { v: 3, id: '1', type: 'undo_report', re: 'x', task: 'ghost', restored: 1, failed: [] }, 1);
    expect(s.tasks['ghost']).toBeUndefined();
    applyTaskState(s, { v: 3, id: '2', type: 'task_state', tab: 1, task: 't', state: 'done' }, 2);
    applyUndoReport(s, { v: 3, id: '3', type: 'undo_report', re: 'x', task: 't', restored: 2, failed: [{ step: 1, path: 'p', reason: 'r' }] }, 3);
    expect(s.tasks['t']?.undo).toEqual({ pending: false, restored: 2, failed: [{ step: 1, path: 'p', reason: 'r' }] });
    applyUndoReport(s, { v: 3, id: '4', type: 'undo_report', re: 'x', task: 't', restored: 0, failed: [{ step: 1, path: 'p', reason: 'r' }], more_failed: 148 }, 4);
    expect(s.tasks['t']?.undo?.moreFailed).toBe(148);
  });
});

describe('notices', () => {
  it('keeps the latest notices, numbered, and survives a restart', () => {
    const s = emptyState();
    for (let i = 0; i < LIMITS.notices + 5; i++) addNotice(s, i % 2 === 0 ? 1 : null, 'oversize', `n${i}`, i);
    expect(s.notices).toHaveLength(LIMITS.notices);
    expect(s.notices[0]?.text).toBe('n5');
    expect(s.notices.at(-1)).toMatchObject({ id: LIMITS.notices + 5, tab: 1, kind: 'oversize', text: `n${LIMITS.notices + 4}` });
    const back = reviveState(JSON.parse(JSON.stringify(s)));
    expect(back.notices).toEqual(s.notices);
    expect(back.nextNotice).toBe(s.nextNotice);
  });

  it('keeps "the request changed" next to the new approval until it is answered', () => {
    const s = emptyState();
    applyApproval(s, { v: 3, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1')] }, 1);
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    t.error = 'The request changed';
    t.errorCode = 'preview_mismatch';
    applyApproval(s, { v: 3, id: '2', type: 'approval', tab: 1, task: 't', calls: [{ ...call('c1'), preview: 'Q'.repeat(43) }] }, 2);
    expect(t.errorCode).toBe('preview_mismatch');
    expect(t.approval?.calls[0]?.preview).toBe('Q'.repeat(43));
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'running' }, 3);
    expect(t.errorCode).toBeNull();
    expect(t.error).toBeNull();
    t.error = 'x';
    t.errorCode = 'other';
    applyApproval(s, { v: 3, id: '3', type: 'approval', tab: 1, task: 't', calls: [call('c1')] }, 3);
    expect(t.error).toBeNull();
    expect(t.errorCode).toBeNull();
  });
});

describe('approval in parts', () => {
  const part = (task: string, ids: string[], p?: number, of = 2): ApprovalMsg => ({
    v: 3 as const,
    id: `a${p ?? 0}`,
    type: 'approval' as const,
    tab: 1,
    task,
    calls: ids.map((id) => call(id)),
    ...(p === undefined ? {} : { part: p, parts: of }),
  });

  it('shows the calls of all parts together, in order, and knows when all have arrived', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1', 'c2'], 1, 3), 1);
    expect(partsMissing(s.tasks['t']?.approval ?? { calls: [], sent: {} })).toBe(2);
    applyApproval(s, part('t', ['c3'], 2, 3), 2);
    applyApproval(s, part('t', ['c4', 'c5'], 3, 3), 3);
    const a = s.tasks['t']?.approval;
    expect(a?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2', 'c3', 'c4', 'c5']);
    expect(a && partsMissing(a)).toBe(0);
  });

  it('keeps decisions on earlier parts when a later part arrives', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1, 'S1');
    expect(markSent(s, 't', ['c1'], true, 'S1')).toBe(true);
    applyApproval(s, part('t', ['c2'], 2, 2), 2, 'S1');
    expect(s.tasks['t']?.approval?.sent).toEqual({ c1: 'allow' });
    expect(markSent(s, 't', ['c2'], false, 'S1')).toBe(true);
  });

  it('a new part 1 or a whole approval replaces an older set', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1);
    applyApproval(s, part('t', ['c2'], 2, 2), 2);
    markSent(s, 't', ['c1'], true);
    applyApproval(s, part('t', ['c9'], 1, 2), 3);
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c9']);
    expect(s.tasks['t']?.approval?.sent).toEqual({});
    applyApproval(s, part('t', ['c7']), 4);
    expect(s.tasks['t']?.approval).toEqual({ calls: [call('c7')], sent: {}, session: null });
  });

  describe('the newest approval is the whole offer (section 9, "Approval")', () => {
    const whole = (ids: string[], preview: (id: string) => string = () => 'P'.repeat(43)): ApprovalMsg => ({
      v: 3,
      id: 'a',
      type: 'approval',
      tab: 1,
      task: 't',
      calls: ids.map((id) => ({ ...call(id), preview: preview(id) })),
    });

    it('a call decided in the app is left out of the next approval and is no longer offered', () => {
      const s = emptyState();
      applyApproval(s, whole(['m1', 'mv1', 'd1']), 1, 'S1');
      applyApproval(s, whole(['d1']), 2, 'S1');
      expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['d1']);
      expect(markSent(s, 't', ['m1'], false, 'S1')).toBe(false);
      expect(markSent(s, 't', ['d1'], false, 'S1')).toBe(true);
    });

    it('an answer sent from here stays sent across a replacement while its call is still offered with the same preview', () => {
      const s = emptyState();
      applyApproval(s, whole(['m1', 'mv1', 'd1']), 1, 'S1');
      markSent(s, 't', ['m1', 'd1'], true, 'S1');
      // The app decided mv1 before it read the answer from here: m1 and d1 are still waiting there.
      applyApproval(s, whole(['m1', 'd1'], (id) => (id === 'd1' ? 'Q'.repeat(43) : 'P'.repeat(43))), 2, 'S1');
      // d1 is offered with another preview: the answer sent went with the old one, so d1 is open again.
      expect(s.tasks['t']?.approval?.sent).toEqual({ m1: 'allow' });
      // A request of a new session starts with nothing sent.
      applyApproval(s, whole(['m1', 'd1']), 3, 'S2');
      expect(s.tasks['t']?.approval?.sent).toEqual({});
    });

    it('a refused answer is taken back for the calls still offered, and nothing is ever marked decided', () => {
      const s = emptyState();
      applyApproval(s, whole(['m1', 'd1']), 1, 'S1');
      markSent(s, 't', ['m1', 'd1'], false, 'S1');
      const t = s.tasks['t'];
      if (!t) throw new Error('no task');
      takeBackSent(t, [
        { call_id: 'm1', preview: 'P'.repeat(43) },
        { call_id: 'd1', preview: 'P'.repeat(43) },
      ]);
      expect(t.approval?.sent).toEqual({});
      expect(t.cards).toEqual([]);
    });

    it('the app\'s last answer about a task goes when the app next speaks of its state', () => {
      const s = emptyState();
      applyApproval(s, whole(['m1']), 1, 'S1');
      const t = s.tasks['t'];
      if (!t) throw new Error('no task');
      t.error = 'This was already answered, perhaps in the Galamay app. Nothing was changed.';
      t.errorCode = 'not_waiting';
      applyCards(s, { v: 3, id: 'c', type: 'cards', tab: 1, task: 't', cards: [card('t:1:m1', 'done')] }, 2, 'S1');
      expect(t.errorCode).toBe('not_waiting');
      applyTaskState(s, { v: 3, id: 's', type: 'task_state', tab: 1, task: 't', state: 'done' }, 3, 'S1');
      expect([t.error, t.errorCode]).toEqual([null, null]);
      // "The request changed" stays next to its request while it waits, and goes when it closes.
      t.error = 'changed';
      t.errorCode = 'preview_mismatch';
      applyTaskState(s, { v: 3, id: 's', type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' }, 4, 'S1');
      expect(t.errorCode).toBe('preview_mismatch');
      applyTaskState(s, { v: 3, id: 's', type: 'task_state', tab: 1, task: 't', state: 'running' }, 5, 'S1');
      expect(t.errorCode).toBeNull();
    });
  });

  it('remembers the paths the requests of a task named, newest first, bounded', () => {
    const s = emptyState();
    const named = (id: string, path: string): CallPreview => ({ ...call(id), effects: [{ op: 'write', path }] });
    applyApproval(s, { v: 3, id: '1', type: 'approval', tab: 1, task: 't', calls: [named('c1', 'C:/a')] }, 1);
    applyApproval(s, { v: 3, id: '2', type: 'approval', tab: 1, task: 't', calls: [named('c2', 'C:/b'), { ...call('c3'), effects: [{ op: 'move', from: 'C:/c', to: 'C:/a' }] }] }, 2);
    expect(s.tasks['t']?.paths).toEqual(['C:/b', 'C:/c', 'C:/a']);
    for (let i = 0; i < LIMITS.pathsPerTask + 5; i++) applyApproval(s, { v: 3, id: 'x', type: 'approval', tab: 1, task: 't', calls: [named('c', `C:/p${i}`)] }, 3);
    expect(s.tasks['t']?.paths).toHaveLength(LIMITS.pathsPerTask);
  });

  it('a missing middle part stays missing; a later part without its first is shown on its own', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 3), 1);
    applyApproval(s, part('t', ['c3'], 3, 3), 2);
    const a = s.tasks['t']?.approval;
    expect(a?.calls.map((c) => c.call_id)).toEqual(['c1', 'c3']);
    expect(a && partsMissing(a)).toBe(1);
    // A part of another split (its own part 1 never came) does not mix with this one.
    applyApproval(s, part('t', ['x2'], 2, 2), 3);
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['x2']);
    expect(partsMissing(s.tasks['t']?.approval ?? { calls: [], sent: {} })).toBe(1);
  });

  it('survives a service worker restart between parts', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1);
    const back = reviveState(JSON.parse(JSON.stringify(s)));
    applyApproval(back, part('t', ['c2'], 2, 2), 2);
    const a = back.tasks['t']?.approval;
    expect(a?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2']);
    expect(a && partsMissing(a)).toBe(0);
  });

  it('a task state other than waiting_approval closes all parts', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1);
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'stopped' }, 2);
    expect(s.tasks['t']?.approval).toBeNull();
  });
});

describe('persistence', () => {
  it('revives stored state, marks tabs not live and drops junk', () => {
    const s = reviveState({
      tabs: { '5': { tab: 5, provider: 'mock', live: true, state: 'ready', chat: 'c1', session: 's'.repeat(22) }, old: { tab: 6, provider: 'mock', live: true, state: 'ready' }, bad: { tab: 'x' }, n: null },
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
  it('keys a send by task and seq, never by text, as a hash that holds no task id', () => {
    expect(sendKey('t1', 1)).toBe(sendKey('t1', 1));
    expect(sendKey('t1', 1)).toMatch(/^s[0-9a-z-]+_[0-9a-z-]+$/);
    expect(sendKey('t1', 1)).not.toContain('t1');
    expect(sendKey('t1', 2)).not.toBe(sendKey('t1', 1));
    expect(sendKey('a:1', 2)).not.toBe(sendKey('1', 2));
  });

  it('counts a record that could not be stored as not typed', () => {
    expect(notTyped('not_recorded')).toBe(true);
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

describe('a new link session (after every welcome)', () => {
  const approval = (ids: string[], p?: number, of = 2): ApprovalMsg => ({
    v: 3,
    id: 'a',
    type: 'approval',
    tab: 1,
    task: 't',
    calls: ids.map((id) => call(id)),
    ...(p === undefined ? {} : { part: p, parts: of }),
  });
  const waiting = (s: ReturnType<typeof emptyState>, session: string | null): void => {
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' }, 1, session);
    applyApproval(s, approval(['c1'], 1), 1, session);
    applyApproval(s, approval(['c2'], 2), 1, session);
    expect(markSent(s, 't', ['c1'], true, session)).toBe(true);
  };

  it('does not trust a request or an open state from an earlier session, and allows no answer to it', () => {
    const s = emptyState();
    waiting(s, 'S1');
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    expect(unconfirmed(t, 'S1')).toBe(false);
    expect(canDecide(t, 'S1')).toBe(true);
    // The app reconnected (S2), or no session is open: checking, and no answer goes out.
    for (const now of ['S2', null]) {
      expect(unconfirmed(t, now)).toBe(true);
      expect(canDecide(t, now)).toBe(false);
      expect(markSent(s, 't', ['c2'], true, now)).toBe(false);
    }
    expect(chipWord(s, 1, 'S2')).toBe('idle');
    // An ended task with nothing open needs no confirming.
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 'u', state: 'done' }, 2, 'S1');
    expect(unconfirmed(s.tasks['u'] ?? t, 'S2')).toBe(false);
  });

  it('the app sends the request again: answerable again, with its own previews, earlier answers forgotten', () => {
    const s = emptyState();
    waiting(s, 'S1');
    // A later part from the new session never joins a request of the old one.
    applyApproval(s, approval(['c2'], 2), 2, 'S2');
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c2']);
    applyApproval(s, approval(['c1'], 1), 3, 'S2');
    applyApproval(s, approval(['c2'], 2), 3, 'S2');
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    expect(t.approval?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2']);
    expect(t.approval?.sent).toEqual({});
    expect(t.approval?.session).toBe('S2');
    expect(canDecide(t, 'S2')).toBe(true);
    expect(markSent(s, 't', ['c1', 'c2'], true, 'S2')).toBe(true);
  });

  it('the app reports the task ended: the request is withdrawn with that reason', () => {
    const s = emptyState();
    waiting(s, 'S1');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'failed', reason: 'Galamay stopped before it ended.' }, 2, 'S2');
    const t = s.tasks['t'];
    expect(t?.approval).toBeNull();
    expect(t?.withdrawn).toBe('ended');
    expect(t?.reason).toBe('Galamay stopped before it ended.');
    expect(t && unconfirmed(t, 'S2')).toBe(false);
    // A request closed in its own session is not "withdrawn": it was answered or ended there.
    const n = emptyState();
    waiting(n, 'S1');
    applyTaskState(n, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'running' }, 2, 'S1');
    expect(n.tasks['t']?.withdrawn ?? null).toBeNull();
  });

  it('the app says nothing of the task in the new session: it is gone, and its request withdrawn', () => {
    const s = emptyState();
    waiting(s, 'S1');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 2, task: 'r', state: 'running' }, 2, 'S1');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 3, task: 'kept', state: 'running' }, 3, 'S2');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 4, task: 'old', state: 'done' }, 3, 'S1');
    expect(settleUnconfirmed(s, 'S2')).toBe(true);
    expect(s.tasks['t']).toMatchObject({ gone: true, approval: null, withdrawn: 'unknown' });
    expect(s.tasks['r']?.gone).toBe(true);
    expect(s.tasks['r']?.withdrawn ?? null).toBeNull();
    expect(s.tasks['kept']?.gone).toBe(false);
    expect(s.tasks['old']?.gone).toBe(false);
    expect(chipWord(s, 2, 'S2')).toBe('idle');
    expect(settleUnconfirmed(s, 'S2')).toBe(false);
    // An ended task the app did not name is left as it ended.
    expect(s.tasks['old']?.state).toBe('done');
    // The app speaks of it again later: it is known again.
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 2, task: 'r', state: 'running' }, 4, 'S2');
    expect(s.tasks['r']?.gone).toBe(false);
    expect(chipWord(s, 2, 'S2')).toBe('working');
  });

  it('the app names the task as waiting but does not send its request again: the request is closed on synced', () => {
    const s = emptyState();
    waiting(s, 'S1');
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab: 1, task: 't', state: 'waiting_approval' }, 2, 'S2');
    // Until synced: still shown, being checked, and not answerable.
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    expect(t.approval).not.toBeNull();
    expect(canDecide(t, 'S2')).toBe(false);
    expect(settleUnconfirmed(s, 'S2')).toBe(true);
    expect(t).toMatchObject({ approval: null, withdrawn: 'closed', gone: false, state: 'waiting_approval' });
  });

  it('survives a worker restart: the stored session is not the new one', () => {
    const s = emptyState();
    waiting(s, 'S1');
    const back = reviveState(JSON.parse(JSON.stringify(s)));
    const t = back.tasks['t'];
    if (!t) throw new Error('no task');
    expect(unconfirmed(t, null)).toBe(true);
    expect(unconfirmed(t, 'S2')).toBe(true);
    expect(markSent(back, 't', ['c2'], true, 'S2')).toBe(false);
  });
});

describe('a long task stays bounded', () => {
  const step = (task: string, i: number, status: Card['status'] = 'done'): Card => ({ ...card(`${task}:${i}:c${i}`, status), call_id: `c${i}` });

  it(`keeps the newest ${LIMITS.cardsPerTask} steps, counts the rest, and does not bring back a dropped one`, () => {
    const s = emptyState();
    for (let i = 1; i <= 2000; i++) {
      applyCards(s, { v: 3, id: 'm', type: 'cards', tab: 1, task: 't', cards: [step('t', i, 'running')] }, i);
      applyCards(s, { v: 3, id: 'm', type: 'cards', tab: 1, task: 't', cards: [step('t', i)] }, i);
    }
    const t = s.tasks['t'];
    expect(t?.cards).toHaveLength(LIMITS.cardsPerTask);
    expect(t?.cards[0]?.id).toBe(`t:${2001 - LIMITS.cardsPerTask}:c${2001 - LIMITS.cardsPerTask}`);
    expect(t?.earlier).toBe(2000 - LIMITS.cardsPerTask);
    // Undo marks old steps: those dropped stay in the app's History, the kept ones change.
    applyCards(s, { v: 3, id: 'm', type: 'cards', tab: 1, task: 't', cards: [step('t', 5, 'undone'), step('t', 2000, 'undone')] }, 3000);
    expect(t?.cards).toHaveLength(LIMITS.cardsPerTask);
    expect(t?.cards.some((c) => c.id === 't:5:c5')).toBe(false);
    expect(t?.cards.at(-1)?.status).toBe('undone');
    // A new step after them is still added.
    applyCards(s, { v: 3, id: 'm', type: 'cards', tab: 1, task: 't', cards: [step('t', 2001)] }, 3001);
    expect(t?.cards.at(-1)?.id).toBe('t:2001:c2001');
  });

  it('keeps all tasks together under a size budget, the tasks touched longest ago losing steps first', () => {
    const s = emptyState();
    const big = (task: string, i: number): Card => ({ ...step(task, i), raw: 'x'.repeat(3900), summary: 'y'.repeat(2000) });
    for (let k = 0; k < 20; k++) {
      for (let i = 1; i <= LIMITS.cardsPerTask; i += 50) {
        applyCards(s, { v: 3, id: 'm', type: 'cards', tab: k, task: `t${k}`, cards: Array.from({ length: 50 }, (_, j) => big(`t${k}`, i + j)) }, k * 1000 + i);
      }
    }
    const total = Object.values(s.tasks).reduce((n, t) => n + t.cards.reduce((m, c) => m + JSON.stringify(c).length, 0), 0);
    expect(total).toBeLessThanOrEqual(LIMITS.cardChars);
    // The newest task keeps all its steps; the oldest lost theirs first.
    expect(s.tasks['t19']?.cards).toHaveLength(LIMITS.cardsPerTask);
    expect(s.tasks['t0']?.cards.length ?? 0).toBeLessThan(LIMITS.cardsPerTask);
    expect(s.tasks['t0']?.earlier ?? 0).toBeGreaterThan(0);
  });
});

describe('status chip word', () => {
  const at = (s: ReturnType<typeof emptyState>, task: string, tab: number, state: TaskState, now: number): void =>
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab, task, state }, now, 'S1');

  it('follows the latest task of the tab', () => {
    const s = emptyState();
    expect(chipWord(s, 1, 'S1')).toBe('idle');
    at(s, 'a', 1, 'running', 1);
    expect(chipWord(s, 1, 'S1')).toBe('working');
    at(s, 'a', 1, 'waiting_approval', 2);
    expect(chipWord(s, 1, 'S1')).toBe('needs approval');
    at(s, 'a', 1, 'paused', 3);
    expect(chipWord(s, 1, 'S1')).toBe('paused');
    at(s, 'b', 2, 'running', 4);
    expect(chipWord(s, 1, 'S1')).toBe('paused');
    for (const end of ['done', 'stopped', 'failed'] as const) {
      at(s, 'a', 1, end, 5);
      expect(chipWord(s, 1, 'S1')).toBe('idle');
    }
  });

  it('only ever yields one of the four words', () => {
    const s = emptyState();
    applyCards(s, { v: 3, id: '1', type: 'cards', tab: 1, task: 'secret-task', cards: [card('a')] }, 1);
    const words = new Set<string>(CHIP_WORDS);
    expect(words.has(chipWord(s, 1))).toBe(true);
  });

  it('bounds remembered instruction deliveries per tab', () => {
    const t: TabRecord = {
      tab: 1,
      provider: 'mock',
      state: 'ready',
      chatId: null,
      session: 'S'.repeat(22),
      chat: 'S'.repeat(22),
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

describe('wire chat', () => {
  const tabWith = (over: Partial<TabRecord>): TabRecord => ({
    tab: 1,
    provider: 'mock',
    state: 'ready',
    chatId: null,
    session: 'a'.repeat(22),
    chat: 'a'.repeat(22),
    live: true,
    instructions: null,
    delivered: {},
    expect: null,
    reported: {},
    ...over,
  });

  it('makes session tokens in the wire form', () => {
    const seen = new Set<string>();
    for (let i = 0; i < 200; i++) {
      const s = newSession();
      expect(s).toMatch(SESSION_PATTERN);
      expect(s).toMatch(CHAT_ID_PATTERN);
      seen.add(s);
    }
    expect(seen.size).toBe(200);
  });

  it('derives a stable value from a chat id without sending the address', () => {
    const id = 'f3a9-very/odd?id#with spaces and . dots';
    const a = chatFromId('mock', id);
    expect(a).toMatch(CHAT_ID_PATTERN);
    expect(a).toBe(chatFromId('mock', id));
    expect(a).not.toContain('odd');
    expect(chatFromId('other', id)).not.toBe(a);
    expect(chatFromId('mock', `${id}x`)).not.toBe(a);
    expect(chatFromId('mock', 'x'.repeat(256))).toMatch(CHAT_ID_PATTERN);
  });

  it('uses the session without an id, and a hash of the id for a conversation opened by address', () => {
    const s = emptyState();
    expect(wireChat(s, undefined, 'mock', { chatId: null, session: 'b'.repeat(22) })).toBe('b'.repeat(22));
    expect(wireChat(s, undefined, 'mock', { chatId: 'abc', session: 'b'.repeat(22) })).toBe(chatFromId('mock', 'abc'));
  });

  it('keeps the value of a new chat when it gets its id, and after a reload', () => {
    const s = emptyState();
    const born = tabWith({});
    // The first message gives the chat an id: same conversation, same value.
    expect(wireChat(s, born, 'mock', { chatId: 'abc', session: born.session })).toBe(born.session);
    // Reload: a new session, the same id.
    const reloaded = tabWith({ chatId: 'abc', session: 'z'.repeat(22), chat: born.session });
    expect(wireChat(s, reloaded, 'mock', { chatId: 'abc', session: 'z'.repeat(22) })).toBe(born.session);
    // Another conversation opened by its address is not taken for it.
    expect(wireChat(s, reloaded, 'mock', { chatId: 'def', session: 'z'.repeat(22) })).toBe(chatFromId('mock', 'def'));
  });

  it('keys conversations so an id and a session never collide', () => {
    expect(chatKey({ chatId: 'abc', session: 'x'.repeat(22) })).toBe('abc');
    expect(chatKey({ chatId: null, session: 'x'.repeat(22) })).toBe(`~${'x'.repeat(22)}`);
  });
});
describe('cutting a user message at the limit', () => {
  const MAX = 170_000;
  const EMOJI = '\u{1F600}'; // two code units

  it('keeps a message at or under the limit whole', () => {
    expect(cutUnits('a'.repeat(MAX), MAX)).toHaveLength(MAX);
    expect(cutUnits('short', MAX)).toBe('short');
  });

  it('cuts at the limit when it falls between characters', () => {
    const s = `${'a'.repeat(MAX - 2)}${EMOJI}b`;
    expect(cutUnits(s, MAX)).toBe(`${'a'.repeat(MAX - 2)}${EMOJI}`);
  });

  it('cuts one unit earlier when the limit falls inside a surrogate pair', () => {
    const s = `${'a'.repeat(MAX - 1)}${EMOJI}b`;
    const cut = cutUnits(s, MAX);
    expect(cut).toBe('a'.repeat(MAX - 1));
    expect(cut).toHaveLength(MAX - 1);
    // Still valid text: no lone surrogate at the end.
    expect(/[\uD800-\uDBFF]$/.test(cut)).toBe(false);
  });
});
describe('records that outlive a browser restart', () => {
  it('keeps send records, chat aliases and turns apart from the session state, with no texts or addresses', () => {
    const s = emptyState();
    s.sendLog[sendKey('task-1', 3)] = { tab: 4, status: 'done', ok: true, at: 1 };
    const t = { tab: 4, provider: 'mock', state: 'ready' as const, chatId: null, session: 'S'.repeat(22), chat: 'S'.repeat(22), live: true, instructions: null, delivered: {}, expect: null, reported: {} };
    expect(wireChat(s, t, 'mock', { chatId: 'secret-chat-address', session: 'S'.repeat(22) })).toBe('S'.repeat(22));
    noteTurn(s, 'S'.repeat(22), 5);
    const d = JSON.stringify(durablePart(s));
    expect(d).not.toContain('secret-chat-address');
    expect(d).not.toContain('task-1');
    expect(Object.keys(sessionPart(s))).not.toContain('sendLog');
    expect(Object.keys(sessionPart(s))).not.toContain('chatAliases');
    expect(Object.keys(sessionPart(s))).not.toContain('turns');
    // A browser restart: the session state is gone, the durable part is read back.
    const back = emptyState();
    expect(reviveDurable(back, JSON.parse(d))).toBe(true);
    expect(back.sendLog[sendKey('task-1', 3)]).toMatchObject({ status: 'done', ok: true });
    expect(back.turns['S'.repeat(22)]).toBe(5);
    // The same conversation keeps its name: no second chat value.
    expect(wireChat(back, undefined, 'mock', { chatId: 'secret-chat-address', session: 'T'.repeat(22) })).toBe('S'.repeat(22));
    expect(reviveDurable(emptyState(), undefined)).toBe(false);
    expect(reviveDurable(emptyState(), { v: 2 })).toBe(false);
  });

  it('after a restart, a send left pending is final: possibly sent, never typed again', () => {
    const s = emptyState();
    s.sendLog['a'] = { tab: 1, status: 'pending', ok: false, at: 0 };
    s.sendLog['b'] = { tab: 1, status: 'done', ok: true, at: 0 };
    expect(settleAfterRestart(s, 9)).toBe(true);
    expect(s.sendLog['a']).toEqual({ tab: 1, status: 'done', ok: false, error: 'page_left_during_send', at: 9 });
    expect(notTyped(s.sendLog['a'].error)).toBe(false);
    expect(s.sendLog['b']).toMatchObject({ ok: true });
    expect(settleAfterRestart(s, 10)).toBe(false);
  });

  it('keeps the highest turn per chat, bounded, the chats used longest ago dropped first', () => {
    const s = emptyState();
    expect(noteTurn(s, 'c1', 3)).toBe(true);
    expect(noteTurn(s, 'c1', 2)).toBe(false);
    expect(s.turns['c1']).toBe(3);
    for (let i = 0; i < LIMITS.turns + 5; i++) noteTurn(s, `x${i}`, 1);
    noteTurn(s, 'c1', 4);
    expect(Object.keys(s.turns)).toHaveLength(LIMITS.turns);
    expect(s.turns['c1']).toBe(4);
    expect(s.turns['x0']).toBeUndefined();
  });

  it('stays small: 500 send records, 500 aliases and 500 turns are far under the local storage quota', () => {
    const s = emptyState();
    for (let i = 0; i < LIMITS.sendLog; i++) s.sendLog[sendKey(`task-${i}`, i)] = { tab: 1, status: 'done', ok: false, error: 'page_left_during_send', at: Date.now() };
    for (let i = 0; i < LIMITS.chatAliases; i++) s.chatAliases[`c${'x'.repeat(20)}${i}`] = 'S'.repeat(22);
    for (let i = 0; i < LIMITS.turns; i++) noteTurn(s, `c${'y'.repeat(20)}${i}`, 100_000);
    expect(JSON.stringify(durablePart(s)).length).toBeLessThan(200_000);
  });
});

describe('decisions with a remembered answer', () => {
  it('never sends remember "task" for a call that is not a write', () => {
    const shown = (['write', 'overwrite', 'delete'] as const).map((risk, i) => ({
      call_id: `c${i}`,
      tool: 'fs.write',
      summary: 's',
      risk,
      reversible: true,
      reason: '',
      effects: [],
      preview: `p${i}`,
    }));
    const calls = shown.map((c) => ({ call_id: c.call_id, preview: c.preview }));
    for (const part of decisionParts(calls, shown, true, 'task')) {
      if (part.remember === 'task') expect(part.calls.every((c) => shown.find((x) => x.call_id === c.call_id)?.risk === 'write')).toBe(true);
    }
  });
});

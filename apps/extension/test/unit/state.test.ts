import { describe, expect, it } from 'vitest';
import {
  LIMITS,
  addNotice,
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
    applyApproval(s, { v: 3, id: '1', type: 'approval', tab: 1, task: 't', calls: [call('c1'), call('c2')] }, 1);
    expect(applyDecision(s, 't', ['c1'], true)).toBe(true);
    expect(applyDecision(s, 't', ['c1'], false)).toBe(false);
    expect(applyDecision(s, 't', ['nope'], true)).toBe(false);
    expect(applyDecision(s, 'other', ['c2'], true)).toBe(false);
    expect(s.tasks['t']?.approval?.decided).toEqual({ c1: 'allowed' });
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
    expect(partsMissing(s.tasks['t']?.approval ?? { calls: [], decided: {} })).toBe(2);
    applyApproval(s, part('t', ['c3'], 2, 3), 2);
    applyApproval(s, part('t', ['c4', 'c5'], 3, 3), 3);
    const a = s.tasks['t']?.approval;
    expect(a?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2', 'c3', 'c4', 'c5']);
    expect(a && partsMissing(a)).toBe(0);
  });

  it('keeps decisions on earlier parts when a later part arrives', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1);
    expect(applyDecision(s, 't', ['c1'], true)).toBe(true);
    applyApproval(s, part('t', ['c2'], 2, 2), 2);
    expect(s.tasks['t']?.approval?.decided).toEqual({ c1: 'allowed' });
    expect(applyDecision(s, 't', ['c2'], false)).toBe(true);
  });

  it('a new part 1 or a whole approval replaces an older set', () => {
    const s = emptyState();
    applyApproval(s, part('t', ['c1'], 1, 2), 1);
    applyApproval(s, part('t', ['c2'], 2, 2), 2);
    applyDecision(s, 't', ['c1'], true);
    applyApproval(s, part('t', ['c9'], 1, 2), 3);
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c9']);
    expect(s.tasks['t']?.approval?.decided).toEqual({});
    applyApproval(s, part('t', ['c7']), 4);
    expect(s.tasks['t']?.approval).toEqual({ calls: [call('c7')], decided: {} });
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
    expect(partsMissing(s.tasks['t']?.approval ?? { calls: [], decided: {} })).toBe(1);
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
    applyTaskState(s, { v: 3, id: 'x', type: 'task_state', tab, task, state }, now);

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
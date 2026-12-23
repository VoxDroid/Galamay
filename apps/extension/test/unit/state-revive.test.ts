/**
 * The background's memory read back from a store that an older version wrote,
 * or that is damaged: what is unreadable is left out, what remains still works,
 * and nothing comes back with more rights than it had. Also the few rules of
 * the state that only a long or unusual task reaches.
 */
import { describe, expect, it } from 'vitest';
import {
  LIMITS,
  addNotice,
  applyApproval,
  applyCards,
  applyTaskState,
  canDecide,
  chatFromId,
  emptyState,
  markSent,
  recordDelivered,
  reviveDurable,
  reviveSettings,
  reviveState,
  setChosen,
  tabActivity,
  takeBackSent,
  waitingAnswers,
  wireChat,
  type TabRecord,
} from '../../src/background/state.ts';
import { MAX_CHOSEN, defaultSettings } from '../../src/shared/internal.ts';
import type { CallPreview, Card } from '../../src/shared/protocol.ts';

const card = (id: string, status: Card['status'] = 'running', more: Partial<Card> = {}): Card => ({
  id,
  call_id: id,
  tool: 'fs.list',
  summary: `card ${id}`,
  status,
  reversible: true,
  ...more,
});

const call = (id: string, preview = 'P'.repeat(43)): CallPreview => ({
  call_id: id,
  tool: 'fs.move',
  summary: 's',
  risk: 'write',
  reversible: true,
  reason: 'r',
  effects: [],
  preview,
});

const cards = (task: string, list: Card[]) => ({ v: 3, id: 'm', type: 'cards', tab: 1, task, cards: list }) as const;
const approval = (calls: CallPreview[], more: { part?: number; parts?: number } = {}) =>
  ({ v: 3, id: 'm', type: 'approval', tab: 1, task: 't', calls, ...more }) as const;

describe('a damaged store', () => {
  it('keeps nothing of a value that is no record', () => {
    for (const junk of [undefined, null, 0, 'state', true]) expect(reviveState(junk)).toEqual(emptyState());
  });

  it('keeps the readable parts and leaves out the rest, whatever their type', () => {
    const s = reviveState({
      tabs: 'no',
      tasks: 7,
      sendLog: null,
      chatAliases: 'no',
      turns: 5,
      pathStyle: 'amiga',
      outbox: [null, 'text', {}, { type: 5 }, { type: 'stop', task: 't' }],
      notices: [null, 'x', { id: '1', text: 'a', kind: 'model' }, { id: 1, kind: 'model' }, { id: 2, text: 'b' }, { id: 3, at: 0, tab: null, text: 'kept', kind: 'model' }],
      nextNotice: 1.5,
      chosen: 'no',
    });
    expect(s).toEqual({ ...emptyState(), outbox: [{ type: 'stop', task: 't' }], notices: [{ id: 3, at: 0, tab: null, text: 'kept', kind: 'model' }] });
    expect(reviveState({ outbox: 'no', notices: {}, nextNotice: 'two' })).toEqual(emptyState());
    // A number that can be trusted goes on counting from where it was.
    expect(addNotice(reviveState({ nextNotice: 9 }), null, 'model', 'x', 0).id).toBe(9);
  });

  it('keeps only chat names and turn numbers it can send to the app', () => {
    const s = reviveState({ chatAliases: { a: 'good', b: 'two words', c: 5 }, turns: { good: 3, 'two words': 3, zero: 0, half: 1.5, text: '2' } });
    expect(s.chatAliases).toEqual({ a: 'good' });
    expect(s.turns).toEqual({ good: 3 });
  });

  it('never puts a message of the link exchanges back into the outbox', () => {
    const outbox = ['pair', 'pair_share', 'pair_confirm', 'hello', 'prove', 'welcome'].map((type) => ({ type }));
    expect(reviveState({ outbox }).outbox).toEqual([]);
  });

  it('keeps only chats the user could have chosen', () => {
    const chosen = reviveState({
      chosen: { '': ['a'], ['p'.repeat(65)]: ['a'], claudeai: 'a', gemini: [5, '', 'x'.repeat(257), null], chatgpt: ['a', 'a', 'b', 7] },
    }).chosen;
    expect(chosen).toEqual({ chatgpt: ['a', 'b'] });
  });

  it(`never keeps more than ${MAX_CHOSEN} chosen chats, however many sites hold them`, () => {
    const many = Object.fromEntries(Array.from({ length: MAX_CHOSEN + 3 }, (_, i) => [`site${String(i)}`, ['chat']]));
    const s = reviveState({ chosen: many });
    expect(Object.keys(s.chosen)).toHaveLength(MAX_CHOSEN);
    expect(Object.values(s.chosen).every((ids) => ids.length === 1)).toBe(true);
    // Choosing one more drops another, never grows past the limit.
    expect(setChosen(s, 'new-site', 'chat', true)).toBe(true);
    expect(Object.values(s.chosen).flat()).toHaveLength(MAX_CHOSEN);
  });

  it('drops the oldest chosen chats of the site that has most of them', () => {
    const s = reviveState({ chosen: { small: ['keep'], big: Array.from({ length: MAX_CHOSEN }, (_, i) => `chat${String(i)}`) } });
    expect(s.chosen['small']).toEqual(['keep']);
    expect(s.chosen['big']).toHaveLength(MAX_CHOSEN - 1);
    expect(s.chosen['big']?.[0]).toBe('chat1');
  });

  it('never turns settings on: what cannot be read is the careful default', () => {
    const careful = defaultSettings();
    for (const raw of [null, 'every', 1, { mode: 'always' }, { mode: ['every'] }, { on: 'true' }, { on: 1 }, { offSites: 'none', pacing: 'fast', collapse: 'no', skipCard: 0 }]) {
      expect(reviveSettings(raw), JSON.stringify(raw)).toEqual(careful);
    }
    expect(reviveSettings({ mode: 'off' }).mode).toBe('off');
    expect(reviveSettings({ on: false }).mode).toBe('off');
    // Sites switched off stay off; entries that name no site are left out.
    expect(reviveSettings({ offSites: ['a', 'a', '', 7, 'x'.repeat(65), 'b'] }).offSites).toEqual(['a', 'b']);
    expect(reviveSettings({ pacing: { '': 1, ['p'.repeat(65)]: 1, a: '1', b: -5, c: 9e9 } }).pacing).toEqual({ b: 0, c: 60_000 });
  });

  it('takes nothing from a local record of another version', () => {
    const s = emptyState();
    expect(reviveDurable(s, { v: 2, settings: { mode: 'every' } })).toBe(false);
    expect(reviveDurable(s, 'x')).toBe(false);
    expect(s).toEqual(emptyState());
    // A record of an earlier version without settings means the defaults.
    expect(reviveDurable(s, { v: 1 })).toBe(true);
    expect(s.settings).toEqual(defaultSettings());
  });

  it('a request stored without its sent answers is still not answerable in a new session', () => {
    const s = reviveState({ tasks: { t: { task: 't', tab: 1, cards: [], session: 'old', approval: { calls: [call('c1')], session: 'old' } } } });
    expect(s.tasks['t']?.approval?.sent).toEqual({});
    expect(markSent(s, 't', ['c1'], true, 'new')).toBe(false);
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    expect(canDecide(t, 'new')).toBe(false);
  });

  it('a stored tab record with parts missing takes what its page says next', () => {
    const s = reviveState({ tabs: { '1': { tab: 1, provider: 'p', chat: 'c', session: 's' } } });
    const tab = s.tabs['1'];
    expect(() => tab && recordDelivered(tab, 'chat', 'hash')).not.toThrow();
  });

  it('a stored request without its calls does not break the count for the badge', () => {
    const s = reviveState({ tasks: { t: { task: 't', tab: 1, cards: [], session: 'S', approval: { session: 'S' } } } });
    expect(() => waitingAnswers(s, 'S')).not.toThrow();
  });

  it('a stored step that is no step does not break the steps that follow', () => {
    const s = reviveState({ tasks: { t: { task: 't', tab: 1, cards: [null] } } });
    expect(() => applyCards(s, cards('t', [card('t:1:a')]), 1)).not.toThrow();
  });
});

describe('a task that runs long or changes its mind', () => {
  it('counts dropped steps also when their ids name no step, and keeps the app free to update the others', () => {
    const s = emptyState();
    applyCards(s, cards('t', Array.from({ length: LIMITS.cardsPerTask + 2 }, (_, i) => card(i === 0 ? 'other:1:a' : `t:x${String(i)}`))), 1);
    expect(s.tasks['t']?.earlier).toBe(2);
    expect(s.tasks['t']?.earlierStep).toBeUndefined();
  });

  it('remembers the paths its steps name, each once', () => {
    const s = emptyState();
    applyCards(s, cards('t', [card('a', 'done', { paths: ['C:/x/a', 'C:/x/b'] })]), 1);
    applyCards(s, cards('t', [card('b', 'done', { paths: ['C:/x/b', 'C:/x/c'] })]), 2);
    expect(s.tasks['t']?.paths).toEqual(['C:/x/b', 'C:/x/c', 'C:/x/a']);
  });

  it('keeps the answer on its way when a later part repeats the call unchanged, and forgets it when the call changed', () => {
    for (const [preview, sent] of [
      ['P'.repeat(43), { c1: 'allow' }],
      ['Q'.repeat(43), {}],
    ] as const) {
      const s = emptyState();
      applyApproval(s, approval([call('c1')], { part: 1, parts: 2 }), 1, 'S');
      expect(markSent(s, 't', ['c1'], true, 'S')).toBe(true);
      applyApproval(s, approval([call('c1', preview), call('c2')], { part: 2, parts: 2 }), 2, 'S');
      expect(s.tasks['t']?.approval?.sent).toEqual(sent);
      expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2']);
    }
  });

  it('a later part that arrives twice is counted once', () => {
    const s = emptyState();
    applyApproval(s, approval([call('c1')], { part: 1, parts: 3 }), 1, 'S');
    applyApproval(s, approval([call('c2')], { part: 2, parts: 3 }), 2, 'S');
    applyApproval(s, approval([call('c2')], { part: 2, parts: 3 }), 3, 'S');
    expect(s.tasks['t']?.approval?.parts).toEqual({ of: 3, got: [1, 2] });
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c1', 'c2']);
  });

  it('a step decided for a call that is not offered leaves the request as it is', () => {
    const s = emptyState();
    applyCards(s, cards('t', [card('t:1:other', 'needs_approval')]), 1, 'S');
    applyApproval(s, approval([call('c1')]), 2, 'S');
    applyCards(s, cards('t', [card('t:1:other', 'done')]), 3, 'S');
    expect(s.tasks['t']?.approval?.calls.map((c) => c.call_id)).toEqual(['c1']);
  });

  it('a refused answer never reopens a call that is now offered with another preview', () => {
    const s = emptyState();
    applyApproval(s, approval([call('c1')]), 1, 'S');
    expect(markSent(s, 't', ['c1'], true, 'S')).toBe(true);
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    takeBackSent(t, [{ call_id: 'c1', preview: 'Q'.repeat(43) }]);
    expect(t.approval?.sent).toEqual({ c1: 'allow' });
  });

  it('a refused answer for a request that has closed meanwhile changes nothing', () => {
    const s = emptyState();
    applyTaskState(s, { v: 3, id: 'm', type: 'task_state', tab: 1, task: 't', state: 'running' }, 1, 'S');
    const t = s.tasks['t'];
    if (!t) throw new Error('no task');
    const before = structuredClone(t);
    takeBackSent(t, [{ call_id: 'c1', preview: 'P'.repeat(43) }]);
    expect(t).toEqual(before);
  });

  it("shows the app's own word for what it does only as long as the app says it", () => {
    const s = emptyState();
    applyTaskState(s, { v: 3, id: 'm', type: 'task_state', tab: 1, task: 't', state: 'running', activity: { kind: 'running', text: 'Reading a file' } }, 1, 'S');
    expect(s.tasks['t']?.activity).toEqual({ kind: 'running', text: 'Reading a file' });
    applyTaskState(s, { v: 3, id: 'm', type: 'task_state', tab: 1, task: 't', state: 'running' }, 2, 'S');
    expect(s.tasks['t']).not.toHaveProperty('activity');
  });

  it('counts a step that runs again from its new start', () => {
    const s = emptyState();
    applyTaskState(s, { v: 3, id: 'm', type: 'task_state', tab: 1, task: 't', state: 'running' }, 1, 'S');
    const since = new Map<string, number>();
    const at = (time: number) => tabActivity(s, 1, 'S', { typing: false, held: false, at: time }, since);
    applyCards(s, cards('t', [card('a')]), 2, 'S');
    expect(at(100)).toMatchObject({ kind: 'running', since: 100 });
    expect(at(500)).toMatchObject({ kind: 'running', since: 100 });
    applyCards(s, cards('t', [card('a', 'done')]), 3, 'S');
    at(600);
    expect(since.size).toBe(0);
    applyCards(s, cards('t', [card('a')]), 4, 'S');
    expect(at(900)).toMatchObject({ kind: 'running', since: 900 });
  });

  it('keeps a bounded number of chats that got their id later, the oldest forgotten first', () => {
    const s = emptyState();
    const born = (n: number): string => {
      const c = { chatId: `id-${String(n)}`, session: `session-${String(n).padStart(8, '0')}` };
      const tab: TabRecord = { tab: 1, provider: 'p', state: 'ready', chatId: null, session: c.session, chat: c.session, live: true, instructions: null, delivered: {}, expect: null, reported: {} };
      return wireChat(s, tab, 'p', c);
    };
    for (let n = 0; n <= LIMITS.chatAliases; n++) born(n);
    expect(Object.keys(s.chatAliases)).toHaveLength(LIMITS.chatAliases);
    expect(s.chatAliases[chatFromId('p', 'id-0')]).toBeUndefined();
    expect(s.chatAliases[chatFromId('p', `id-${String(LIMITS.chatAliases)}`)]).toBeDefined();
  });
});

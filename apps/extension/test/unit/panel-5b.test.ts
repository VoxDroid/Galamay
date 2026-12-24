// @vitest-environment jsdom
/**
 * The side panel's second round of fixes: the deny warning, a skipped card
 * naming the call it was skipped after, the tab's earlier tasks with Undo
 * (asked first), the toolbar badge, "Send Galamay's instructions again",
 * and checking shown in words instead of by fading.
 */
import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { render } from './render-body.ts';
import CardItem from '../../src/ui/components/CardItem.svelte';
import EarlierTasks from '../../src/ui/components/EarlierTasks.svelte';
import TaskPanel from '../../src/ui/components/TaskPanel.svelte';
import UndoTask from '../../src/ui/components/UndoTask.svelte';
import Switches from '../../src/ui/components/Switches.svelte';
import type { CallPreview, Card } from '../../src/shared/protocol.ts';
import { EARLIER_TASKS_SHOWN, canUndo, newerFirst, parseBgToContent, parseContentMessage, parsePanelMessage, taskActive, undoableChanges, type ApprovalView, type Settings, type TaskView } from '../../src/shared/internal.ts';
import { changesAfter, denyCascadeText, linkNeedsPairing, skipCause } from '../../src/ui/lib/text.ts';
import LinkStatusLine from '../../src/ui/components/LinkStatusLine.svelte';
import type { LinkStatus } from '../../src/background/link.ts';
import { validateEngineMessage } from '../../src/shared/validate.ts';
import { applyUndoReport, badgeText, emptyState, panelTasks, waitingAnswers } from '../../src/background/state.ts';
import { InstructionGate } from '../../src/content/instructions.ts';

const noop = (): void => undefined;

function task(over: Partial<TaskView> = {}): TaskView {
  return { task: 't1', tab: 1, state: 'done', reason: null, cards: [], approval: null, undo: null, error: null, updatedAt: 0, session: 'S1', ...over };
}

function card(over: Partial<Card> & { call_id: string }): Card {
  return { id: `t1:2:${over.call_id}`, tool: 'fs.write', summary: `Write ${over.call_id}.txt`, status: 'done', reversible: true, ...over };
}

function call(id: string): CallPreview {
  return { call_id: id, tool: 'fs.write', summary: `Write ${id}.txt`, risk: 'write', reversible: true, reason: 'r', effects: [{ op: 'write', path: `C:/${id}.txt` }], preview: 'P'.repeat(43) };
}

describe('skipped_after on the wire', () => {
  const msg = (extra: Record<string, unknown>): unknown => ({
    v: 3,
    id: 'e1',
    type: 'cards',
    tab: 1,
    task: 't1',
    cards: [{ id: 't1:2:c2', call_id: 'c2', tool: 'fs.write', summary: 's', status: 'skipped', reversible: false, ...extra }],
  });

  it('is kept when present, within the call id limit', () => {
    const r = validateEngineMessage(msg({ skipped_after: 'c1' }));
    expect(r.ok).toBe(true);
    if (r.ok && r.value.type === 'cards') expect(r.value.cards[0]?.skipped_after).toBe('c1');
    expect(validateEngineMessage(msg({ skipped_after: 'x'.repeat(32) })).ok).toBe(true);
    // The engine checks the upper limit only; an empty one is valid and names nothing.
    expect(validateEngineMessage(msg({ skipped_after: '' })).ok).toBe(true);
  });

  it('makes the message invalid when too long or not a string', () => {
    expect(validateEngineMessage(msg({ skipped_after: 'x'.repeat(33) })).ok).toBe(false);
    expect(validateEngineMessage(msg({ skipped_after: 7 })).ok).toBe(false);
  });

  it('is absent when the engine does not send it', () => {
    const r = validateEngineMessage(msg({}));
    expect(r.ok).toBe(true);
    if (r.ok && r.value.type === 'cards') expect('skipped_after' in (r.value.cards[0] ?? {})).toBe(false);
  });
});

describe('a skipped card names the call it was skipped after', () => {
  const denied = card({ call_id: 'c1', status: 'denied', summary: 'Delete C:/old.txt' });
  const skipped = card({ call_id: 'c2', status: 'skipped', skipped_after: 'c1', detail: { kind: 'error', text: 'Not run, because call "c1" did not succeed.' } });

  it('with the summary and how that call ended, when the step still holds it', () => {
    expect(skipCause(skipped, [denied, skipped])).toEqual({ words: 'Not run, because an earlier call in this step was denied:', summary: 'Delete C:/old.txt', callId: 'c1' });
    expect(skipCause(skipped, [{ ...denied, status: 'failed' }])?.words).toContain('failed:');
    expect(skipCause(skipped, [{ ...denied, status: 'blocked' }])?.words).toContain('was blocked:');
  });

  it('by its id alone when the call is not among the cards, or is of another step', () => {
    expect(skipCause(skipped, [])).toMatchObject({ summary: null, callId: 'c1' });
    expect(skipCause(skipped, [{ ...denied, id: 't1:1:c1' }])).toMatchObject({ summary: null });
  });

  it('not at all on another status or without a cause', () => {
    expect(skipCause({ ...skipped, status: 'failed' }, [denied])).toBeNull();
    expect(skipCause(card({ call_id: 'c3', status: 'skipped' }), [denied])).toBeNull();
    expect(skipCause({ ...skipped, skipped_after: '' }, [denied])).toBeNull();
  });

  it('on the card, in place of the app note that names only the id', () => {
    const html = render(CardItem, { props: { card: skipped, cards: [denied, skipped] } }).body;
    expect(html).toContain('data-testid="card-skipped-after"');
    expect(html).toContain('data-after="c1"');
    expect(html).toContain('was denied:');
    expect(html).toContain('Delete C:/old.txt');
    expect(html).not.toContain('Not run, because call');
  });

  it('names the id when the cause is not found, once', () => {
    const html = render(CardItem, { props: { card: skipped, cards: [] } }).body;
    expect(html).toContain('Its call id:');
    expect(html).not.toContain('Not run, because call');
  });

  it('leaves any other note of the app alone', () => {
    const other = { ...skipped, detail: { kind: 'error' as const, text: 'The folder is gone.' } };
    expect(render(CardItem, { props: { card: other, cards: [denied] } }).body).toContain('The folder is gone.');
  });
});

describe('Deny warns about the changes after it', () => {
  const approval: ApprovalView = { calls: [call('c1'), call('c2'), call('c3')], sent: {} };

  it('counts the listed changes after the call that are not already denied', () => {
    expect(changesAfter(approval, 'c1')).toBe(2);
    expect(changesAfter(approval, 'c2')).toBe(1);
    expect(changesAfter(approval, 'c3')).toBe(0);
    expect(changesAfter({ ...approval, sent: { c3: 'deny' } }, 'c1')).toBe(1);
    expect(changesAfter({ ...approval, sent: { c3: 'allow' } }, 'c1')).toBe(2);
    expect(changesAfter(approval, 'zz')).toBe(0);
  });

  it('in words that stay true: changes, not reads, and the unlisted ones too', () => {
    expect(denyCascadeText(1)).toBe(
      'Denying this also stops the change listed after it in this step, and any other change after it that would go ahead without asking. They show as skipped, naming this one.',
    );
    expect(denyCascadeText(2)).toContain('the 2 changes listed after it');
    expect(denyCascadeText(2)).not.toMatch(/read/i);
  });

  it('under every call but the last', () => {
    const html = render(TaskPanel, {
      props: { task: task({ state: 'waiting_approval', approval }), connected: true, session: 'S1', decide: noop, stop: noop, undo: noop },
    }).body;
    expect(html.match(/data-testid="deny-cascade"/g)).toHaveLength(2);
    expect(html).toContain('data-after="2"');
    expect(html).toContain('data-after="1"');
  });
});

describe('undo of a task', () => {
  const done = task({ cards: [card({ call_id: 'c1' }), card({ call_id: 'c2' }), card({ call_id: 'c3', reversible: false }), card({ call_id: 'c4', status: 'denied' })] });

  it('counts the steps done that can be undone, and is offered only for an ended task the app still has', () => {
    expect(undoableChanges(done)).toBe(2);
    expect(canUndo(done)).toBe(true);
    expect(canUndo({ ...done, state: 'running' })).toBe(false);
    expect(canUndo({ ...done, state: null })).toBe(false);
    expect(canUndo({ ...done, gone: true })).toBe(false);
    expect(canUndo(task())).toBe(false);
    expect(taskActive({ ...done, state: 'paused' })).toBe(true);
    expect(taskActive({ ...done, state: 'paused', gone: true })).toBe(false);
  });

  it('starts as one button; the confirmation comes only when pressed', () => {
    const html = render(UndoTask, { props: { task: done, connected: true, undo: noop } }).body;
    expect(html).toContain('data-testid="undo"');
    expect(html).toContain('Undo this task');
    expect(html).not.toContain('undo-confirm');
  });

  it('is disabled while not connected or while an undo runs', () => {
    for (const props of [
      { task: done, connected: false, undo: noop },
      { task: { ...done, undo: { pending: true } }, connected: true, undo: noop },
    ]) {
      expect(render(UndoTask, { props }).body).toMatch(/<button(?=[^>]*\sdisabled)(?=[^>]*data-testid="undo")[^>]*>/);
    }
  });

  it('the panel promise is true: here while listed, and in the app History', () => {
    const src = readFileSync('src/ui/components/ApprovalView.svelte', 'utf8');
    expect(src).not.toContain('Can be undone from this panel');
    expect(src).toContain('Can be undone: here while this panel lists the task, and from History in the Galamay app');
  });

  it('the confirmation uses the same words as the desktop app', () => {
    const src = readFileSync('src/ui/components/UndoTask.svelte', 'utf8');
    expect(src).toContain("'Undo all {n} changes this task made?'");
    expect(src).toContain("'Undo {n} changes'");
    expect(src).toContain('An undo cannot itself be undone.');
  });
});

describe('earlier in this tab', () => {
  const older = [
    task({ task: 'a', updatedAt: 2, cards: [card({ call_id: 'c1', id: 'a:1:c1' })] }),
    task({ task: 'b', updatedAt: 1, state: 'stopped' }),
    task({ task: 'c', updatedAt: 0, gone: true, cards: [card({ call_id: 'c1', id: 'c:1:c1' })] }),
  ];

  it('is a collapsed list, each with how it ended, and Undo where it can be undone', () => {
    const html = render(EarlierTasks, { props: { tasks: older, connected: true, undo: noop } }).body;
    expect(html).toMatch(/<details[^>]*data-testid="earlier-tasks"/);
    expect(html).not.toMatch(/<details[^>]*open/);
    expect(html).toContain('Earlier in this tab (3)');
    expect(html.match(/data-testid="earlier-task"/g)).toHaveLength(3);
    expect(html.match(/data-testid="earlier-undo"/g)).toHaveLength(1);
    expect(html).toContain('1 change that can be undone');
    expect(html).toContain('Ended');
  });

  it('shows nothing when the tab has no earlier task', () => {
    expect(render(EarlierTasks, { props: { tasks: [], connected: true, undo: noop } }).body).not.toContain('earlier-tasks');
  });

  it('the panel lists at most five', () => {
    expect(EARLIER_TASKS_SHOWN).toBe(5);
    expect(readFileSync('src/ui/sidepanel/App.svelte', 'utf8')).toContain('tabTasks.slice(1, 1 + EARLIER_TASKS_SHOWN)');
  });

  it("the panels get each tab's latest task whole and at most five earlier ones without their steps", () => {
    const tasks: Record<string, TaskView> = {};
    const done = card({ call_id: 'c1' });
    for (let i = 0; i < 8; i++) tasks[`a${i}`] = task({ task: `a${i}`, tab: 1, startedAt: i, updatedAt: i, cards: [done], paths: ['C:/x.txt'] });
    tasks['b0'] = task({ task: 'b0', tab: 2, startedAt: 1, updatedAt: 1, cards: [done] });
    const out = panelTasks(tasks);
    expect(out.filter((t) => t.tab === 1).map((t) => t.task)).toEqual(['a7', 'a6', 'a5', 'a4', 'a3', 'a2']);
    expect(out.find((t) => t.task === 'a7')?.cards).toHaveLength(1);
    const earlier = out.find((t) => t.task === 'a6');
    expect(earlier?.cards).toEqual([]);
    expect(earlier?.paths).toEqual([]);
    expect(earlier?.undoable).toBe(1);
    expect(earlier && undoableChanges(earlier)).toBe(1);
    expect(tasks['a6']?.cards).toHaveLength(1); // the stored task is left whole
    expect(out.filter((t) => t.tab === 2).map((t) => t.task)).toEqual(['b0']);
  });

  it("an earlier task the app reports on (an undo) stays earlier: a tab's tasks go by when they started", () => {
    const s = emptyState();
    s.tasks['e1'] = task({ task: 'e1', startedAt: 1, updatedAt: 1 });
    s.tasks['e2'] = task({ task: 'e2', state: 'running', startedAt: 2, updatedAt: 2 });
    applyUndoReport(s, { v: 3, id: 'u', type: 'undo_report', re: 'x', task: 'e1', restored: 1, failed: [] }, 3);
    expect(Object.values(s.tasks).sort(newerFirst).map((t) => t.task)).toEqual(['e2', 'e1']);
    // Stored before `startedAt` existed: the time of the last news stands in for it.
    expect([task({ task: 'old', updatedAt: 5 }), task({ task: 'new', startedAt: 6, updatedAt: 6 })].sort(newerFirst).map((t) => t.task)).toEqual(['new', 'old']);
  });
});

describe('the toolbar badge', () => {
  it('counts the open, unanswered calls of tasks confirmed in this session', () => {
    const s = emptyState();
    s.tasks['t1'] = task({ task: 't1', state: 'waiting_approval', approval: { calls: [call('c1'), call('c2')], sent: { c2: 'allow' } } });
    s.tasks['t2'] = task({ task: 't2', state: 'waiting_approval', approval: { calls: [call('c1')], sent: {} } });
    s.tasks['t3'] = task({ task: 't3', state: 'waiting_approval', approval: { calls: [call('c1')], sent: {} }, gone: true });
    expect(waitingAnswers(s, 'S1')).toBe(2);
    // Before the app confirmed its tasks in a new session, nothing counts.
    expect(waitingAnswers(s, 'S2')).toBe(0);
    expect(waitingAnswers(s, null)).toBe(0);
  });

  it('shows the number, and nothing when none waits', () => {
    expect(badgeText(0)).toBe('');
    expect(badgeText(1)).toBe('1');
    expect(badgeText(99)).toBe('99');
    expect(badgeText(100)).toBe('99+');
  });

  it('uses the approval palette and needs no new permission', () => {
    const src = readFileSync('src/background/index.ts', 'utf8');
    expect(src).toContain("const BADGE_BG = '#F5E2B3';");
    expect(src).toContain("const BADGE_FG = '#7A5200';");
    expect(src).toContain("typeof action.setBadgeTextColor === 'function'");
    expect(readFileSync('src/manifest.ts', 'utf8')).not.toMatch(/permissions:[^\]]*'(?:action|tabs)'/);
  });
});

describe("Send Galamay's instructions again", () => {
  it('the gate forgets that the block went into this chat, and only this one', () => {
    const g = new InstructionGate();
    const held = '[galamay instructions]\nUse tools.\n[/galamay instructions]';
    expect(g.hold(held)).toBe(true);
    g.markDelivered('chat-a');
    g.markDelivered('chat-b');
    expect(g.pending('chat-a')).toBeNull();
    g.forget('chat-a');
    expect(g.pending('chat-a')).toBe(held);
    expect(g.pending('chat-b')).toBeNull();
    g.markDelivered(null);
    g.forget(null);
    expect(g.pending(null)).toBe(held);
  });

  it('the messages for it are parsed, and nothing else', () => {
    expect(parsePanelMessage({ k: 'again', tab: 4 })).toEqual({ k: 'again', tab: 4 });
    expect(parsePanelMessage({ k: 'again', tab: -1 })).toBeNull();
    expect(parsePanelMessage({ k: 'again' })).toBeNull();
    expect(parseBgToContent({ k: 'again' })).toEqual({ k: 'again' });
    expect(parseContentMessage({ k: 'instructions_again', chatId: 'abc' })).toEqual({ k: 'instructions_again', chatId: 'abc' });
    expect(parseContentMessage({ k: 'instructions_again', chatId: null })).toBeNull();
  });

  const settings = (mode: Settings['mode'], offSites: string[] = []): Settings => ({ mode, offSites, collapse: true, skipCard: true, pacing: {} });
  const show = (s: Settings, chat: { inUse: boolean } | null): string =>
    render(Switches, {
      props: { settings: s, site: { id: 'grok', name: 'Grok' }, chat, task: null, onmode: noop, onswitch: noop, onuse: noop, oncollapse: noop, onagain: noop },
    }).body;

  it('is offered only where Galamay works in the chat shown', () => {
    expect(show(settings('every'), { inUse: false })).toContain('data-testid="instructions-again"');
    expect(show(settings('ask'), { inUse: true })).toContain('data-testid="instructions-again"');
    expect(show(settings('ask'), { inUse: false })).not.toContain('instructions-again');
    expect(show(settings('off'), { inUse: true })).not.toContain('instructions-again');
    expect(show(settings('every', ['grok']), { inUse: false })).not.toContain('instructions-again');
    expect(show(settings('every'), null)).not.toContain('instructions-again');
  });
});

describe('checking is said in words, not shown by fading', () => {
  it('no opacity on the task or the request', () => {
    for (const f of ['src/ui/components/TaskPanel.svelte', 'src/ui/components/ApprovalView.svelte']) {
      expect(readFileSync(f, 'utf8')).not.toMatch(/opacity:\s*0\.\d/);
    }
  });

  it('a task being checked says so', () => {
    const html = render(TaskPanel, {
      props: { task: task({ state: 'running', session: 'OLD' }), connected: true, session: 'S1', decide: noop, stop: noop, undo: noop },
    }).body;
    expect(html).toContain('data-testid="task-checking"');
  });
});

describe('the Pairing link', () => {
  it('is in the panel header, except while the status line offers "Pair with the app": one Pairing control at a time', () => {
    const src = readFileSync('src/ui/sidepanel/App.svelte', 'utf8');
    const header = src.slice(src.indexOf('<header class="top">'), src.indexOf('</header>'));
    expect(header).toContain('data-testid="open-pairing"');
    expect(header).toContain('{#if snapshot === null || !linkNeedsPairing(snapshot.link)}');
    const kinds: Array<[LinkStatus, boolean]> = [
      [{ kind: 'connected', port: 47615, appVersion: '1', pathStyle: 'posix' }, false],
      [{ kind: 'not_paired' }, true],
      [{ kind: 'old_pairing' }, true],
      [{ kind: 'disconnected', retryInMs: 1000, found: 'other_app' }, true],
      [{ kind: 'disconnected', retryInMs: 1000, found: 'nothing' }, false],
    ];
    for (const [status, needs] of kinds) {
      expect(linkNeedsPairing(status)).toBe(needs);
      const line = render(LinkStatusLine, { props: { status, onPair: noop } }).body;
      expect(line.includes('data-testid="open-pairing"')).toBe(needs);
    }
  });
});

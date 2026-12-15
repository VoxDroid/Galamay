// The live line of an open task: what Galamay is doing, the calls that run
// with their time, progress and limit, stopping one call of a tool server,
// and Continue on a paused task. Also: a chat's new title reaches a request
// that is on screen, and a choice of one is round.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { flushSync } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import ApprovalsScreen from '../../src/screens/ApprovalsScreen.svelte';
import HistoryScreen from '../../src/screens/HistoryScreen.svelte';
import StatusScreen from '../../src/screens/StatusScreen.svelte';
import LiveLine from '../../src/lib/components/LiveLine.svelte';
import { REFRESH_DELAY_MS } from '../../src/lib/state.svelte.ts';
import { duration, isServerTool, progressFraction, progressText } from '../../src/lib/text.ts';
import type { Card, HistoryRow } from '../../src/lib/types.ts';
import { HOSTILE, approval, byTestId, chatLabel, click, injected, preview, render, row, settle, snapshot, started } from './helpers.ts';

const T1 = 't00000000000000a1';
const T2 = 't00000000000000b2';
const NOW = 1_765_180_800_000;
const SRC = path.resolve(import.meta.dirname, '..', '..', 'src');

const live = (over: Partial<HistoryRow> = {}): HistoryRow =>
  row({ task: T1, goal: 'Render the scene', state: 'running', live: true, activity: { kind: 'running', text: 'Running call 1 of 2: Render the scene.' }, ...over });

const running = (over: Partial<Card> = {}): Card => ({
  id: `${T1}:1:c1`,
  call_id: 'c1',
  tool: 'mcp.render.scene',
  status: 'running',
  summary: 'Render the scene',
  started_at: NOW - 12_000,
  ...over,
});

const cards = (task: string, list: Card[]): { kind: 'engine'; event: { event: 'cards'; task: string; tab: number; cards: Card[] } } => ({
  kind: 'engine',
  event: { event: 'cards', task, tab: 1, cards: list },
});

beforeEach(() => {
  vi.useFakeTimers({ now: NOW });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('The words of a live line', () => {
  it('writes a length of time in the largest two units', () => {
    expect(duration(0)).toBe('0 s');
    expect(duration(12_900)).toBe('12 s');
    expect(duration(597_000)).toBe('9 min 57 s');
    expect(duration(7_500_000)).toBe('2 h 5 min');
    expect(duration(-5)).toBe('0 s');
  });

  it('writes progress with a total as a share, and without one as a count', () => {
    expect(progressText({ done: 3, total: 10 })).toBe('3 of 10');
    expect(progressText({ done: 12, total: 10 })).toBe('10 of 10');
    expect(progressText({ done: 1500 })).toBe('1,500 done');
    expect(progressText({ done: 4, total: 0 })).toBe('4 done');
    expect(progressFraction({ done: 3, total: 10 })).toBe(0.3);
    expect(progressFraction({ done: 12, total: 10 })).toBe(1);
    expect(progressFraction({ done: 3 })).toBeNull();
  });

  it("knows a tool server's tool by its name", () => {
    expect(isServerTool('mcp.render.scene')).toBe(true);
    expect(isServerTool('proc.run')).toBe(false);
    expect(isServerTool(undefined)).toBe(false);
  });
});

describe('The calls that run, as the state keeps them', () => {
  it('keeps a call while its card says it runs, with its latest progress, and drops it when it ends', async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.emit(cards(T1, [running()]));
    expect(app.runningCalls[T1]?.map((c) => c.call_id)).toEqual(['c1']);
    backend.emit(cards(T1, [running({ progress: { done: 3, total: 10, message: 'Frame 3' } }), running({ id: `${T1}:1:c2`, call_id: 'c2', status: 'waiting' })]));
    expect(app.runningCalls[T1]).toHaveLength(1);
    expect(app.runningCalls[T1]?.[0]?.progress?.done).toBe(3);
    backend.emit(cards(T1, [running({ status: 'done' })]));
    expect(app.runningCalls[T1]).toBeUndefined();
  });

  it('drops the calls of a task that ended, and all of them when events were missed', async () => {
    const { app, backend } = await started(snapshot({ history: [live(), live({ task: T2 })] }));
    backend.emit(cards(T1, [running()]));
    backend.emit(cards(T2, [running({ id: `${T2}:1:c1` })]));
    backend.emit({ kind: 'engine', event: { event: 'task', task: T1, tab: 1, state: 'stopped', goal: 'x' } });
    expect(Object.keys(app.runningCalls)).toEqual([T2]);
    backend.emit({ kind: 'resync' });
    expect(app.runningCalls).toEqual({});
    await settle();
  });

  it('starts from the calls the snapshot lists, so one already running has its timer and progress', async () => {
    const call = running({ progress: { done: 2, total: 8 } });
    const { app } = await started(snapshot({ history: [live()], running_calls: { [T1]: [call] } }));
    expect(app.runningCalls[T1]).toEqual([call]);
    // A snapshot without the list, as an older app sends, leaves what the events gave.
    const older = await started(snapshot({ history: [live()] }));
    older.backend.emit(cards(T1, [running()]));
    await older.app.reload();
    expect(older.app.runningCalls[T1]).toHaveLength(1);
  });

  it('lists the running calls again after events were missed, and trusts an event over the snapshot it overtook', async () => {
    const snap = snapshot({ history: [live(), live({ task: T2 })] });
    const { app, backend } = await started(snap);
    const second = running({ id: `${T2}:1:c1` });
    backend.snapshot.mockResolvedValue({ ...snap, running_calls: { [T1]: [running({ progress: { done: 5 } })], [T2]: [second] } });
    backend.emit({ kind: 'resync' });
    expect(app.runningCalls).toEqual({});
    await settle();
    expect(app.runningCalls[T1]?.[0]?.progress?.done).toBe(5);
    expect(app.runningCalls[T2]).toEqual([second]);

    // The call of T1 ends and T2 ends while the next snapshot, which still lists both, is on its way.
    let send: (s: typeof snap) => void = () => undefined;
    backend.snapshot.mockReturnValueOnce(new Promise((r) => (send = r)));
    const loading = app.reload();
    backend.emit(cards(T1, [running({ status: 'done' })]));
    backend.emit({ kind: 'engine', event: { event: 'task', task: T2, tab: 1, state: 'done', goal: 'x' } });
    send({ ...snap, running_calls: { [T1]: [running()], [T2]: [second] } });
    await loading;
    expect(app.runningCalls).toEqual({});
  });

  it("takes a task's new activity from the event, without asking the engine", async () => {
    const { app, backend } = await started(snapshot({ history: [live(), live({ task: T2, activity: null })] }));
    backend.history.mockClear();
    backend.emit({ kind: 'engine', event: { event: 'activity', task: T1, tab: 1, activity: { kind: 'typing_results', text: 'Typing the results into the chat.' } } });
    expect(app.task(T1)?.activity?.kind).toBe('typing_results');
    expect(app.task(T2)?.activity).toBeNull();
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    expect(backend.history).not.toHaveBeenCalled();
  });
});

describe('The live line on screen', () => {
  it('says what Galamay is doing, with a spinner while it works and a glyph while it waits', async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-activity').textContent).toBe('Running call 1 of 2: Render the scene.');
    expect(byTestId(target, 'live-line').getAttribute('data-kind')).toBe('running');
    expect(byTestId(target, 'live-spinner').getAttribute('aria-hidden')).toBe('true');
    expect(byTestId(target, 'live-activity').closest('[role="status"]')).not.toBeNull();
    backend.emit({ kind: 'engine', event: { event: 'activity', task: T1, tab: 1, activity: { kind: 'waiting_for_ai', text: "Waiting for the AI's next reply." } } });
    const second = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(second.target, 'live-activity').textContent).toBe("Waiting for the AI's next reply.");
    expect(second.target.querySelector('[data-testid="live-spinner"]')).toBeNull();
    expect(second.target.querySelector('[data-testid="task-continue"]')).toBeNull();
  });

  it('counts the time a call has run and the time left before its limit, here', async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.emit(cards(T1, [running({ ends_at: NOW + 108_000 })]));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-call').textContent).toContain('Render the scene');
    expect(byTestId(target, 'live-elapsed').textContent).toBe('running for 12 s');
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 1 min 48 s');
    vi.advanceTimersByTime(50_000);
    flushSync();
    expect(byTestId(target, 'live-elapsed').textContent).toBe('running for 1 min 2 s');
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 58 s');
    vi.advanceTimersByTime(60_000);
    flushSync();
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it now');
  });

  it('counts the time left of a command waiting in the foreground, and counts again when the user gives it more time', async () => {
    const command = (over: Partial<Card> = {}): Card =>
      running({ id: `${T1}:1:w1`, call_id: 'w1', tool: 'proc.run', summary: 'Run the build', started_at: NOW - 5_000, ...over });
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.emit(cards(T1, [command({ ends_at: NOW + 55_000 })]));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-elapsed').textContent).toBe('running for 5 s');
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 55 s');
    // Galamay's own tool: nothing to stop with a question, the process screen does that.
    expect(target.querySelector('[data-testid="call-stop"]')).toBeNull();
    vi.advanceTimersByTime(20_000);
    flushSync();
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 35 s');

    // "More time" moves the end: the engine sends the card again with the new time.
    backend.emit(cards(T1, [command({ ends_at: NOW + 20_000 + 300_000 })]));
    flushSync();
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 5 min 0 s');
    expect(app.runningCalls[T1]).toHaveLength(1);
    vi.advanceTimersByTime(10_000);
    flushSync();
    expect(byTestId(target, 'live-left').textContent).toBe('Galamay stops waiting for it in 4 min 50 s');

    // A card without an end shows no time left.
    backend.emit(cards(T1, [command({ ends_at: null })]));
    flushSync();
    expect(target.querySelector('[data-testid="live-left"]')).toBeNull();
    expect(byTestId(target, 'live-elapsed').textContent).toBe('running for 35 s');
  });

  it("shows a server's progress as a bar with the count and its message, and as a count alone without a total", async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.emit(cards(T1, [running({ progress: { done: 3, total: 10, message: `Frame 3 ${HOSTILE.html}` } })]));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    const bar = byTestId(target, 'live-bar');
    expect(bar.getAttribute('role')).toBe('progressbar');
    expect(bar.getAttribute('aria-valuenow')).toBe('3');
    expect(bar.getAttribute('aria-valuemax')).toBe('10');
    expect((bar.firstElementChild as HTMLElement).style.transform).toBe('scaleX(0.3)');
    const text = byTestId(target, 'live-progress').textContent.replace(/\s+/g, ' ').trim();
    expect(text.startsWith('3 of 10 The server says: Frame 3 <img src=x')).toBe(true);
    expect(injected(target)).toEqual([]);

    backend.emit(cards(T1, [running({ progress: { done: 1500 } })]));
    const second = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(second.target.querySelector('[data-testid="live-bar"]')).toBeNull();
    expect(byTestId(second.target, 'live-progress').textContent.trim()).toBe('1,500 done');
  });

  it("stops a running call of a tool server only after asking, and offers no stop for Galamay's own tools", async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.emit(cards(T1, [running(), running({ id: `${T1}:1:c2`, call_id: 'c2', tool: 'proc.run', summary: 'Run a command' })]));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(target.querySelectorAll('[data-testid="live-call"]')).toHaveLength(2);
    expect(target.querySelectorAll('[data-testid="call-stop"]')).toHaveLength(1);
    click(byTestId(target, 'call-stop'));
    expect(backend.stopCall).not.toHaveBeenCalled();
    const q = byTestId(target, 'call-stop-confirm');
    expect(q.textContent).toContain('Stop this call?');
    expect(q.textContent).toContain('It may already have done part of the work, which Galamay cannot undo.');
    click(byTestId(target, 'call-stop-confirm-yes'));
    await settle();
    expect(backend.stopCall).toHaveBeenCalledWith(T1, 'c1');
    expect(target.querySelector('[data-testid="call-stop-confirm"]')).toBeNull();
  });

  it('says so when the call had already ended', async () => {
    const { app, backend } = await started(snapshot({ history: [live()] }));
    backend.stopCall.mockRejectedValueOnce({ code: 'changed', message: 'This call is no longer running, so there is nothing to stop.' });
    backend.emit(cards(T1, [running()]));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    click(byTestId(target, 'call-stop'));
    click(byTestId(target, 'call-stop-confirm-yes'));
    await settle();
    expect(byTestId(target, 'live-error').textContent).toContain('This call is no longer running');
  });

  it('shows why a task is paused and lets it go on with Continue', async () => {
    const reason = 'The results could not be typed into the chat. Press Continue, or send a message in the chat, to let the task go on.';
    const { app, backend } = await started(snapshot({ history: [live({ state: 'paused', reason: 'The results could not be typed into the chat.', activity: { kind: 'paused', text: reason } })] }));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-activity').textContent).toBe(reason);
    expect(target.querySelector('[data-testid="live-spinner"]')).toBeNull();
    backend.history.mockResolvedValue([live()]);
    click(byTestId(target, 'task-continue'));
    await settle();
    expect(backend.resumeTask).toHaveBeenCalledWith(T1);
    expect(app.task(T1)?.state).toBe('running');
  });

  it('uses the recorded reason for a paused task without an activity, and says when Continue came too late', async () => {
    const { app, backend } = await started(snapshot({ history: [live({ state: 'paused', reason: 'The task reached 40 steps.', activity: null })] }));
    backend.resumeTask.mockRejectedValueOnce({ code: 'changed', message: 'This task is not paused any more, so there is nothing to continue.' });
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(byTestId(target, 'live-activity').textContent).toBe('The task reached 40 steps.');
    click(byTestId(target, 'task-continue'));
    await settle();
    expect(byTestId(target, 'live-error').textContent).toContain('This task is not paused any more');
  });

  it('shows nothing for a task with no activity and no running call', async () => {
    const { app } = await started(snapshot({ history: [live({ activity: null })] }));
    const { target } = render(LiveLine, { app, row: app.history[0] as HistoryRow });
    expect(target.querySelector('[data-testid="live-line"]')).toBeNull();
  });

  it('is on Status for each running task and in the opened task, where a paused reason is not said twice', async () => {
    const reason = 'The task reached 40 steps. Press Continue, or send a message in the chat, to let the task go on.';
    const { app } = await started(
      snapshot({
        history: [
          live({ chat: chatLabel(), tab: 1 }),
          live({ task: T2, goal: 'Sort the downloads', state: 'paused', reason: 'The task reached 40 steps.', activity: { kind: 'paused', text: reason }, chat: chatLabel(), tab: 1 }),
          row({ task: 't3', goal: 'An ended task', reason: 'Stopped from the Galamay app.', state: 'stopped' }),
        ],
      }),
    );
    const { target } = render(StatusScreen, { app, go: vi.fn() });
    const lines = [...target.querySelectorAll('[data-testid="live-line"]')];
    expect(lines.map((l) => l.getAttribute('data-kind'))).toEqual(['running', 'paused']);
    expect(target.querySelectorAll('[data-testid="task-continue"]')).toHaveLength(1);

    const history = render(HistoryScreen, { app });
    const rows = [...history.target.querySelectorAll('[data-testid="history-row"]')];
    click(rows[1]?.querySelector('.row-btn') as Element);
    await settle();
    const detail = byTestId(history.target, 'task-detail');
    expect(byTestId(detail, 'live-activity').textContent).toBe(reason);
    expect(detail.textContent.split('The task reached 40 steps.')).toHaveLength(2);
    expect(byTestId(detail, 'task-continue')).toBeTruthy();
    click(rows[1]?.querySelector('.row-btn') as Element);
    click(rows[2]?.querySelector('.row-btn') as Element);
    await settle();
    const ended = byTestId(history.target, 'task-detail');
    expect(ended.querySelector('[data-testid="live-line"]')).toBeNull();
    expect(ended.textContent).toContain('Stopped from the Galamay app.');
  });

  it('stands still for people who ask for reduced motion', () => {
    const css = readFileSync(path.join(SRC, 'lib', 'components', 'LiveLine.svelte'), 'utf8');
    expect(css).toMatch(/@media \(prefers-reduced-motion: reduce\) \{\s*\.spinner \{\s*animation: none;/);
  });
});

describe("A chat's new title while its request is on screen", () => {
  it('shows the new title on the request, and the request stays as it was', async () => {
    const p = preview();
    const { app, backend } = await started(
      snapshot({ approvals: [approval(T1, [p], chatLabel({ title: 'New chat' }))], history: [row({ task: T1, state: 'waiting_approval', live: true, chat: chatLabel({ title: 'New chat' }), tab: 1 })] }),
    );
    app.screen = 'approvals';
    const { target } = render(ApprovalsScreen, { app });
    expect(byTestId(target, 'approval-chat').textContent).toContain('Grok: New chat');
    const card = target.querySelector('[data-call="c1"]');

    // The engine says the title changed with a task event; the list it then gives has the new label.
    backend.approvals.mockResolvedValue([approval(T1, [p], chatLabel())]);
    backend.history.mockResolvedValue([row({ task: T1, state: 'waiting_approval', live: true, chat: chatLabel(), tab: 1 })]);
    backend.emit({ kind: 'engine', event: { event: 'task', task: T1, tab: 1, state: 'waiting_approval', goal: 'Sort my downloads', chat: chatLabel() } });
    await vi.advanceTimersByTimeAsync(REFRESH_DELAY_MS + 1);
    flushSync();
    expect(byTestId(target, 'approval-chat').textContent).toContain('Grok: Fix the importer');
    expect(byTestId(target, 'approval-chat').textContent).not.toContain('New chat');
    expect(target.querySelector('[data-call="c1"]')).toBe(card);
    expect(app.withdrawn).toBeNull();
  });
});

describe('Choices of one', () => {
  it('are round, and check boxes stay square', () => {
    const css = readFileSync(path.join(SRC, 'app.css'), 'utf8');
    expect(css).toMatch(/input\[type='radio'\] \{\s*border-radius: 50%;\s*\}/);
    expect(css).toMatch(/input\[type='radio'\]:checked::before \{[^}]*border-radius: 50%;/);
    expect(css).toMatch(/input\[type='checkbox'\],\s*input\[type='radio'\] \{[^}]*border-radius: var\(--gm-radius-sm\);/);
  });
});

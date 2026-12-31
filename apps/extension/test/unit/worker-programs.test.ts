/**
 * Stop from the side panel and the chip, through the background worker as a
 * whole (test/unit/worker-world.ts): a program the AI runs, the task of a tab,
 * the panel opened from a click on the chip, the pairing page after a new
 * install, the to-do counts on the chip and the link line that does not blink.
 */
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { OPEN_PANEL } from '../../src/shared/internal.ts';
import {
  app, connected, conv, endWorker, extension, installed, message, openChat, openPanel, pass, quitApp, removed, resetWorld, running, snapshot, startWorker, tabIn, told, until, world, type Msg, type Port,
} from './worker-world.ts';

beforeEach(async () => {
  vi.useFakeTimers();
  resetWorld();
  await startWorker();
});
afterEach(() => {
  endWorker();
  vi.restoreAllMocks();
  vi.useRealTimers();
});
afterAll(() => vi.unstubAllGlobals());

const PROGRAM = { id: 'p1', command: 'npm run dev', running: true, state: 'running', started_at: 0, running_ms: 10 };
const chatOf = (): string => String(told('chat_ready').at(-1)?.['chat']);
const listed = (chat: string, list: Msg[] = [PROGRAM]): void => void app({ type: 'processes', tab: 1, chat, list });

/** A chat with a running program, and the panel on it. */
async function withProgram(): Promise<{ p: Port; side: Port; chat: string }> {
  const p = await openChat(1);
  const side = await openPanel();
  const chat = chatOf();
  listed(chat);
  await pass(200);
  return { p, side, chat };
}

describe('Stop on a running program', () => {
  it('goes to the app for a running program of the chat shown', async () => {
    const { side } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    expect(told('stop_process')).toEqual([expect.objectContaining({ tab: 1, process: 'p1' })]);
  });

  it('goes for no other: an unknown tab or program, an ended one, one of another chat', async () => {
    const { side, chat } = await withProgram();
    side.say({ k: 'stop_process', tab: 9, process: 'p1' });
    side.say({ k: 'stop_process', tab: 1, process: 'p9' });
    listed(chat, [{ ...PROGRAM, running: false, state: 'ended' }]);
    await pass(50);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    listed('another-chat');
    await pass(50);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    expect(told('stop_process')).toEqual([]);
  });

  it.each([
    ['unknown_type', 'Update the Galamay app to stop it from here.'],
    ['internal', 'It was not stopped. Stop it in the Galamay app.'],
  ])('says under it what an app that answers %s means', async (code, text) => {
    const { side, chat } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    app({ type: 'error', re: told('stop_process')[0]?.['id'], code, message: 'no' });
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toEqual({ process: 'p1', text });
    // Gone once the program has ended.
    listed(chat);
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeDefined();
    listed(chat, [{ ...PROGRAM, running: false, state: 'ended' }]);
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeUndefined();
  });

  it('sends no second one while the first is out, and says which programs are being stopped', async () => {
    const { side, chat } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(200);
    expect(tabIn(side, 1)?.['stopping']).toEqual(['p1']);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    // A list that still has it running does not answer the Stop.
    listed(chat);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(200);
    expect(told('stop_process')).toHaveLength(1);
    listed(chat, [{ ...PROGRAM, running: false, state: 'stopped' }]);
    await pass(200);
    expect(tabIn(side, 1)?.['stopping']).toBeUndefined();
    // The id names a new run: it can be stopped again.
    listed(chat);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(200);
    expect(told('stop_process')).toHaveLength(2);
  });

  it('does not say a program was left running when it has ended by the time of the refusal', async () => {
    const { side, chat } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    listed(chat, [{ ...PROGRAM, running: false, state: 'ended' }]);
    app({ type: 'error', re: told('stop_process')[0]?.['id'], code: 'not_waiting', message: 'No running process p1 in this chat.' });
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeUndefined();
  });

  it('keeps a refusal to the chat it was asked in, when the tab shows another by then', async () => {
    const { p, side, chat } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    p.say({ k: 'state', chatId: 'other', session: 'another-session-01', state: 'ready' });
    p.say({ k: 'in_use', on: true, chatId: 'other', remember: false });
    await pass(200);
    expect(chatOf()).not.toBe(chat);
    // The other chat has a program of the same name.
    listed(chatOf());
    app({ type: 'error', re: told('stop_process')[0]?.['id'], code: 'not_waiting', message: 'no' });
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeUndefined();
    expect(tabIn(side, 1)?.['stopping'] ?? []).toEqual([]);
    expect(snapshot(side)['lastError']).toBeNull();
  });

  it('says nothing of a tab that is gone by then', async () => {
    const { side } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    removed(1);
    await pass(50);
    app({ type: 'error', re: told('stop_process')[0]?.['id'], code: 'unknown_type', message: 'no' });
    await pass(200);
    expect(tabIn(side, 1)).toBeUndefined();
  });

  it('forgets what an app did not do once another session starts, or the program is asked again', async () => {
    const { side } = await withProgram();
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    app({ type: 'error', re: told('stop_process')[0]?.['id'], code: 'unknown_type', message: 'no' });
    await pass(200);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeUndefined();
    app({ type: 'error', re: told('stop_process')[1]?.['id'], code: 'unknown_type', message: 'no' });
    await pass(200);
    quitApp();
    await pass(50);
    world.appRuns = true;
    await until(connected);
    await pass(200);
    expect(tabIn(side, 1)?.['processNote']).toBeUndefined();
  });

  it('says so while the app is away', async () => {
    const { side } = await withProgram();
    quitApp();
    await pass(50);
    side.say({ k: 'stop_process', tab: 1, process: 'p1' });
    await pass(50);
    expect(side.of('refused').at(-1)).toMatchObject({ what: 'stop_process', why: expect.stringContaining('not stopped') as string });
  });
});

describe('Stop on the chip', () => {
  const stops = (): unknown[] => told('stop').map((m) => m['task']);

  it('stops the task of this tab that goes on, and nothing else', async () => {
    const p = await openChat(1);
    await openChat(2);
    app(running(2, 'other'));
    p.say({ k: 'stop' });
    await pass(50);
    expect(stops()).toEqual([]);
    app(running(1, 't1'));
    app({ type: 'task_state', tab: 1, task: 't1', state: 'paused' });
    await pass(50);
    p.say({ k: 'stop' });
    await pass(50);
    expect(stops()).toEqual(['t1']);
    expect(p.of('stop_reply')).toHaveLength(1);
    app({ type: 'task_state', tab: 1, task: 't1', state: 'stopped' });
    await pass(50);
    p.say({ k: 'stop' });
    await pass(50);
    expect(stops()).toEqual(['t1']);
  });
});

describe('the counts and the end on the chip', () => {
  const chips = (p: Port): Msg[] => p.of('chip');

  it('has the to-do counts, then done until the user writes again', async () => {
    const p = await openChat(1);
    app(running(1, 't1', { todo: { items: [{ text: 'a', status: 'done' }, { text: 'b', status: 'doing' }] } }));
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'working', count: { done: 1, total: 2 } });
    app({ type: 'task_state', tab: 1, task: 't1', state: 'done' });
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'done', count: { done: 1, total: 2 } });
    p.say({ k: 'user_message', ...conv(1), text: 'next', turn: 1 });
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'idle' });
  });

  it('keeps a task that still runs when the user writes', async () => {
    const p = await openChat(1);
    app(running(1, 't1'));
    await pass(200);
    p.say({ k: 'user_message', ...conv(1), text: 'more', turn: 1 });
    app({ type: 'task_state', tab: 1, task: 't1', state: 'done' });
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'done' });
  });

  it('says the app is away before how the last task ended', async () => {
    const p = await openChat(1);
    app({ type: 'task_state', tab: 1, task: 't1', state: 'failed' });
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'failed' });
    world.appRuns = false;
    quitApp();
    await pass(4000);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'not connected' });
  });
});

describe('what the chip asks for while there is no app', () => {
  const chips = (p: Port): Msg[] => p.of('chip');

  it('is to pair, on a browser that never was', async () => {
    endWorker();
    resetWorld();
    world.local = new Map();
    await startWorker({ connected: false });
    const p = await openChat(1);
    await pass(5000);
    p.say({ k: 'user_message', ...conv(1), text: 'hello', turn: 1 });
    await pass(200);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'not connected', need: 'pair' });
  });

  it('is an update, where an app of another version answers', async () => {
    endWorker();
    resetWorld();
    world.otherVersion = true;
    await startWorker({ connected: false });
    const p = await openChat(1);
    await pass(20_000);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'not connected', need: 'update' });
  });

  it('is to open the app, on a paired browser that finds none', async () => {
    const p = await openChat(1);
    world.appRuns = false;
    quitApp();
    await pass(20_000);
    expect(chips(p).at(-1)).toEqual({ k: 'chip', word: 'not connected' });
  });
});

describe('a click on the chip', () => {
  const sender = (more: Msg = {}): Msg => ({ id: 'ext', frameId: 0, tab: { id: 7 }, origin: 'https://claude.ai', ...more });

  it('opens the side panel of that tab, from a chat page of this extension only', () => {
    message(OPEN_PANEL, sender());
    expect(extension.openPanel).toHaveBeenCalledExactlyOnceWith({ tabId: 7 });
    for (const [m, from] of [
      ['something else', sender()],
      [OPEN_PANEL, sender({ id: 'other' })],
      [OPEN_PANEL, sender({ frameId: 3 })],
      [OPEN_PANEL, sender({ tab: undefined })],
      [OPEN_PANEL, sender({ origin: 'https://example.com' })],
      [OPEN_PANEL, sender({ origin: undefined })],
    ] as const) {
      message(m, from);
    }
    expect(extension.openPanel).toHaveBeenCalledTimes(1);
    message(OPEN_PANEL, sender({ origin: undefined, url: 'https://claude.ai/chat/1' }));
    message(OPEN_PANEL, sender({ origin: undefined, url: 'not an address' }));
    expect(extension.openPanel).toHaveBeenCalledTimes(2);
  });
});

describe('a new install', () => {
  it('opens the pairing page by itself; an update does not', () => {
    installed('update');
    expect(extension.openOptionsPage).not.toHaveBeenCalled();
    installed('install');
    expect(extension.openOptionsPage).toHaveBeenCalledTimes(1);
  });

  it('works in every chat', async () => {
    const side = await openPanel();
    expect(snapshot(side)['settings']).toMatchObject({ mode: 'every' });
  });
});

describe('the sites and the link line', () => {
  it('names where a new chat of each site is opened', async () => {
    const side = await openPanel();
    const providers = snapshot(side)['providers'] as Array<{ id: string; url?: string }>;
    expect(providers.find((p) => p.id === 'claudeai')?.url).toBe('https://claude.ai/new');
  });

  it('keeps the last failed try while the app is looked for again', async () => {
    const side = await openPanel();
    world.appRuns = false;
    quitApp();
    await pass(20_000);
    const kinds = side.of('snapshot').map((m) => (m['snapshot'] as { link: { kind: string } }).link.kind);
    const first = kinds.findIndex((k) => k === 'disconnected' || k === 'app_not_found');
    expect(first).toBeGreaterThanOrEqual(0);
    expect(kinds.slice(first)).not.toContain('connecting');
    world.appRuns = true;
    await until(connected);
    await pass(200);
    expect((snapshot(side)['link'] as { kind: string }).kind).toBe('connected');
  });
});

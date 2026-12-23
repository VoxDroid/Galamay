/**
 * The background worker when things happen in a bad order (test/unit/
 * worker-world.ts): slow or failing storage, a connection that breaks or is
 * replaced between a question and its answer, a tab that closes while a
 * message is typed, and sessions long enough that old notes are dropped.
 */
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  answerTo, app, call, connected, conv, endWorker, notices, only, openChat, openPanel, pass, previewOf, quitApp, removed, resetWorld, running, snapshot, startWorker,
  tabIn, taskIn, told, until, world, type Msg, type Port,
} from './worker-world.ts';

const TEXT = '[galamay results]\nok';
const send = (tab: number, seq = 1): string => app({ type: 'send_text', tab, task: 't1', seq, text: TEXT });
const appAgain = async (): Promise<void> => {
  quitApp();
  world.appRuns = true;
  await until(connected);
  await pass(50);
};
const done = (turn: number, text = 'hi'): Msg => ({ k: 'assistant_done', ...conv(1), turn, text, chars: text.length, complete: true });
/** Writes to the local store wait until the returned function is called. */
const slowStore = (): (() => void) => {
  let go = (): void => undefined;
  world.slowWrite = new Promise((r) => (go = r));
  return () => {
    world.slowWrite = null;
    go();
  };
};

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

describe('a tab that closes while a message is typed in it', () => {
  it.each(['the tab first', 'the page first'])('settles the message as possibly sent, whichever the browser reports first (%s)', async (order) => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    const say = app({ type: 'say', tab: 1, text: 'hello' });
    await pass(5000);
    expect(p.of('send_text')).toHaveLength(1);
    expect(p.of('say')).toHaveLength(1);
    if (order === 'the tab first') {
      removed(1);
      await pass();
      p.close();
    } else {
      p.close();
      removed(1);
    }
    await pass(10_000);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    expect(answerTo(say)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    expect(told('chat_closed')).toHaveLength(1);
    // The same result for the chat in a new tab: answered, not left waiting for a page that is gone.
    const next = await openChat(2);
    const again = send(2);
    await pass(5000);
    expect(answerTo(again)).toMatchObject({ ok: false, error: 'page_left_during_send' });
    expect(next.of('send_text')).toEqual([]);
  });
});

describe('slow storage', () => {
  it('holds the text until its record is stored, and a page left meanwhile gets nothing', async () => {
    const p = await openChat(1);
    const go = slowStore();
    const id = send(1);
    await pass(500);
    expect(p.of('send_text')).toEqual([]);
    p.close();
    await pass(50);
    const back = await openChat(1);
    go();
    await pass(5000);
    expect(back.of('send_text')).toEqual([]);
    expect(answerTo(id)).toMatchObject({ ok: false, error: 'page_left_during_send' });
  });

  it('holds the answer until the result is stored; an app that started again asks again', async () => {
    const p = await openChat(1);
    const id = send(1);
    await pass(50);
    const go = slowStore();
    const m = p.of('send_text')[0];
    p.say({ k: 'delivery', rid: m?.['rid'], key: m?.['key'], ok: true });
    // The page says it once more, otherwise: the first word stands.
    p.say({ k: 'delivery', rid: m?.['rid'], key: m?.['key'], ok: false, error: 'not_sent' });
    await pass(50);
    const repeat = send(1);
    await pass(50);
    expect([answerTo(id), answerTo(repeat)]).toEqual([undefined, undefined]);
    await appAgain();
    go();
    await pass(50);
    expect([answerTo(id), answerTo(repeat)]).toEqual([undefined, undefined]);
    const after = send(1);
    await pass(50);
    expect(answerTo(after)).toMatchObject({ ok: true });
  });
});

describe('an app that started again between its question and the answer', () => {
  it('is not given the answer to the old question', async () => {
    const p = await openChat(1);
    const other = await openChat(2);
    const says = [app({ type: 'say', tab: 1, text: 'hello' }), app({ type: 'say', tab: 2, text: 'hello' })];
    await pass(5000);
    expect([p.of('say'), other.of('say')].map((l) => l.length)).toEqual([1, 1]);
    const others = [app({ type: 'probe', tab: 1 }), app({ type: 'set_page_mode', tab: 1, mode: 'task' }), app({ type: 'set_page_mode', tab: 2, mode: 'task' })];
    await pass(50);
    await appAgain();
    p.say({ k: 'say_result', rid: p.of('say')[0]?.['rid'], ok: true });
    p.say({ k: 'probe_result', rid: p.of('probe')[0]?.['rid'], ok: true, checks: [], busy: false, composerChars: 0 });
    p.say({ k: 'mode_result', rid: p.of('set_mode')[0]?.['rid'], result: 'ok', mode: 'task' });
    other.close();
    await pass(50);
    for (const id of [...says, ...others]) expect(answerTo(id)).toBeUndefined();
  });

  it('only the page that left is answered for: the other goes on', async () => {
    const p = await openChat(1);
    const other = await openChat(2);
    const mode = app({ type: 'set_page_mode', tab: 1, mode: 'task' });
    const say = app({ type: 'say', tab: 1, text: 'hello' });
    await pass(50);
    other.close();
    await pass(50);
    expect([answerTo(mode), answerTo(say)]).toEqual([undefined, undefined]);
    p.say({ k: 'say_result', rid: p.of('say')[0]?.['rid'], ok: true });
    p.say({ k: 'mode_result', rid: p.of('set_mode')[0]?.['rid'], result: 'ok', mode: 'task' });
    await pass(50);
    expect(answerTo(mode)).toMatchObject({ ok: true });
    expect(answerTo(say)).toMatchObject({ ok: true });
  });
});

describe('a connection that breaks without a word', () => {
  it('ends a send whose file can no longer be asked for', async () => {
    const p = await openChat(1);
    const go = slowStore();
    app({ type: 'send_text', tab: 1, task: 't1', seq: 1, text: TEXT, attachments: [{ id: 'a1', name: 'a.txt', mime: 'text/plain', bytes: 3, sha256: '0'.repeat(64) }] });
    await pass(50);
    world.linkBroken = true;
    go();
    await pass(200);
    world.linkBroken = false;
    expect(told('get_attachment')).toEqual([]);
    expect(p.of('send_text')).toEqual([]);
    // Nothing was typed, so the same text can still be sent.
    send(1);
    await pass(5000);
    expect(p.of('send_text')).toHaveLength(1);
  });

  it('says that nothing was approved, undone or changed', async () => {
    await openChat(1);
    const side = await openPanel();
    const A = call('a');
    app({ type: 'mode', mode: 'auto' });
    app(running(1, 't1', { state: 'waiting_approval' }));
    app({ type: 'approval', tab: 1, task: 't1', calls: [A] });
    await pass(200);
    world.linkBroken = true;
    side.say({ k: 'decision', task: 't1', calls: [previewOf(A)], allow: true, remember: 'once' });
    side.say({ k: 'undo', task: 't1' });
    side.say({ k: 'set_mode', mode: 'manual' });
    await pass(200);
    expect(side.of('refused').map((r) => [r['what'], r['why']])).toEqual([
      ['decision', 'The Galamay app is not connected. Nothing was approved or denied.'],
      ['undo', 'The Galamay app is not connected.'],
    ]);
    expect(taskIn(side, 't1')).toMatchObject({ approval: { sent: {} }, undo: null });
    expect(snapshot(side)).toMatchObject({ approvalMode: 'auto', modePending: false });
  });
});

describe('storage that fails', () => {
  it('at the start: the worker says so in its log and works on', async () => {
    endWorker();
    world.sessionFails = true;
    world.localReadFails = true;
    await startWorker({ connected: false });
    expect(world.log).toContainEqual(expect.stringContaining('could not read the send records'));
    expect(world.log).toContainEqual(expect.stringContaining('could not mark the start'));
    // The pairing could not be read, which is not the same as none: it is tried again by itself.
    expect(world.log).toContainEqual(expect.stringContaining('could not read the pairing'));
    world.localReadFails = false;
    world.sessionFails = false;
    await until(connected);
  });

  it('while a chat page asks for the app: the search goes on by itself', async () => {
    quitApp();
    await pass(5000);
    world.localReadFails = true;
    world.appRuns = true;
    await openChat(1);
    await pass(3000);
    expect(connected()).toBe(false);
    world.localReadFails = false;
    await until(connected);
  });
});

describe('a long time', () => {
  it('with the app away: every kind of message that no longer fits is named', async () => {
    const p = await openChat(1);
    await openChat(2);
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(200);
    quitApp();
    await pass(50);
    removed(2);
    side.say({ k: 'stop', task: 't1' });
    await pass(50);
    p.say({ k: 'user_message', ...conv(1), text: 'one', turn: 1 });
    for (let turn = 1; turn < 210; turn++) p.say(done(turn));
    await pass(300);
    const texts = notices(side).map((n) => n.text);
    for (const start of ['A message was not passed', 'Your stop was not passed', 'A message you wrote', 'A reply from the AI']) expect(texts.filter((t) => t.startsWith(start)).length).toBeGreaterThan(0);
  });

  it('a stop too large for a frame is said', async () => {
    const side = await openPanel();
    // A task id of the app is short; the panel takes no longer one either.
    side.say({ k: 'stop', task: 'x'.repeat(2_000_000) });
    await pass(200);
    expect(told('stop')).toEqual([]);
  });

  it('with many replies and stops: an error is still matched to the newest, and an old one is only a general one', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(50);
    for (let i = 0; i < 510; i++) side.say({ k: 'stop', task: 't1' });
    for (let turn = 1; turn <= 310; turn++) p.say(done(turn));
    await pass(300);
    const stops = told('stop');
    expect(stops).toHaveLength(510);
    app({ type: 'error', re: stops[0]?.['id'], code: 'unknown_task', message: 'old' });
    await pass(200);
    expect(taskIn(side, 't1')?.['error']).toBeNull();
    expect(snapshot(side)['lastError']).toEqual(expect.any(String));
    app({ type: 'error', re: stops.at(-1)?.['id'], code: 'unknown_task', message: 'new' });
    await pass(200);
    expect(taskIn(side, 't1')?.['error']).toEqual(expect.any(String));
    const replies = told('assistant_done');
    app({ type: 'error', re: replies[0]?.['id'], code: 'turn_used', message: 'old' });
    app({ type: 'error', re: replies.at(-1)?.['id'], code: 'turn_used', message: 'new' });
    await pass(200);
    expect(notices(side).slice(-2).map((n) => n.tab)).toEqual([null, 1]);
  });
});

describe('small things a page or the panel says', () => {
  it('its own look at itself, a held text and one waiting twice for its tab', async () => {
    const p = await openChat(1);
    const side = await openPanel();
    p.say({ k: 'probe_result', rid: null, ok: false, checks: [], busy: false, composerChars: 0 });
    side.say({ k: 'probe', tab: 1 });
    await pass(200);
    expect(tabIn(side, 1)).toMatchObject({ probeFailed: true });
    p.say({ k: 'probe_result', rid: p.of('probe')[0]?.['rid'], ok: true, checks: [], busy: false, composerChars: 0 });
    await pass(200);
    expect(tabIn(side, 1)).not.toHaveProperty('probeFailed');
    expect(told('probe_result')).toEqual([]);

    const id = send(1);
    await pass(50);
    const key = p.of('send_text')[0]?.['key'];
    p.say({ k: 'held', key, on: true });
    await pass(200);
    const now = app({ type: 'say', tab: 1, text: 'hello', now: true });
    await pass(50);
    expect(answerTo(now)).toMatchObject({ error: 'chat_busy' });
    p.say({ k: 'held', key, on: false });
    p.say({ k: 'parked', key, on: true });
    p.say({ k: 'parked', key, on: true });
    await pass(50);
    expect(world.sent.filter((m) => m['re'] === id)).toHaveLength(1);
  });

  it('a chat that gets its id after its first message stays the same chat for the app, also after a browser start', async () => {
    const p = await openChat(1);
    p.say({ k: 'user_message', ...conv(1), text: 'hi', turn: 1 });
    await pass();
    const first = told('chat_ready').at(-1)?.['chat'];
    p.say({ k: 'assistant_done', ...conv(1, 'abc'), turn: 1, text: 'hi', chars: 2, complete: true });
    await pass(500);
    expect(only(told('assistant_done'))).toMatchObject({ chat: first });
    endWorker();
    world.session.clear();
    world.sent = [];
    await startWorker();
    const again = await openChat(1, { chatId: 'abc' });
    expect(told('chat_ready').at(-1)?.['chat']).toBe(first);
    expect(Object.values(only(again.of('init'))['turns'] as Msg)).toEqual([1]);
  });

  it('a message of the user closes the requests of that tab only', async () => {
    const p = await openChat(1);
    await openChat(2);
    const side = await openPanel();
    for (const [tab, task] of [[1, 't1'], [2, 't2']] as const) {
      app(running(tab, task, { state: 'waiting_approval' }));
      app({ type: 'approval', tab, task, calls: [call('a')] });
    }
    await pass(50);
    p.say({ k: 'user_message', ...conv(1), text: 'x', turn: 1 });
    await pass(200);
    expect(taskIn(side, 't1')?.['approval']).toBeNull();
    expect(taskIn(side, 't2')?.['approval']).not.toBeNull();
  });

  it('a page is not attached while a task runs in its chat', async () => {
    const p: Port = await openChat(1);
    const side = await openPanel();
    app(running(1, 't1'));
    await pass(50);
    side.say({ k: 'attach_page', req: 1, tab: 1, name: 'page.txt', text: 'hello' });
    app(running(1, 't1', { state: 'waiting_approval' }));
    await pass(50);
    side.say({ k: 'attach_page', req: 2, tab: 1, name: 'page.txt', text: 'hello' });
    side.say({ k: 'attach_page', req: 3, tab: 9, name: 'page.txt', text: 'hello' });
    await pass(200);
    expect(p.of('attach')).toEqual([]);
    expect(side.of('attach_result').map((r) => [r['req'], typeof r['error']])).toEqual([[1, 'string'], [2, 'string'], [3, 'string']]);
  });

  it('a page whose tab the worker knows only from before is not told of settings, nor announced', async () => {
    await openChat(1);
    await pass(500);
    endWorker();
    await startWorker();
    const side = await openPanel();
    world.sent = [];
    side.say({ k: 'mode', mode: 'every' });
    await pass(200);
    expect(told('chat_ready')).toEqual([]);
    expect(tabIn(side, 1)).toMatchObject({ live: false, activity: null, problems: [], limits: null });
  });
});

describe('the measurements of the development build', () => {
  it('count only when switched on', async () => {
    const t = (globalThis as unknown as { galamayTrace: Msg & { states: Record<string, { state: string }> } }).galamayTrace;
    await openChat(1);
    const side = await openPanel();
    expect(t).toMatchObject({ on: false, engineMessages: 0, snapshots: 0, saves: 0 });
    t['on'] = true;
    app(running(1, 't1'));
    await pass(500);
    expect(t.states['t1']).toMatchObject({ state: 'running' });
    expect(t).toMatchObject({ engineMessages: 1 });
    for (const k of ['saves', 'saveChars', 'maxSaveChars', 'lastSaveAt', 'snapshots', 'snapshotChars', 'maxSnapshotChars']) expect(t[k]).toBeGreaterThan(0);
    app(running(1, 't1', { state: 'done' }));
    await pass(500);
    expect(snapshot(side)['tasks']).toHaveLength(1);
  });

  it('are not in the build people get', async () => {
    endWorker();
    delete (globalThis as Msg)['galamayTrace'];
    vi.doMock('../../src/providers/registry.dev.ts', () => import('../../src/providers/registry.prod.ts'));
    try {
      await startWorker();
      const side = await openPanel();
      expect((globalThis as Msg)['galamayTrace']).toBeUndefined();
      expect(snapshot(side)['build']).toBe('production');
    } finally {
      vi.doUnmock('../../src/providers/registry.dev.ts');
    }
  });
});
